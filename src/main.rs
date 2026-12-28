#[cfg(test)]
mod clockify_fixture;
mod vault;
mod portal;
mod sessions;
mod client_registration;
mod clockify;
mod mailer;

use axum::{
    body::{to_bytes, Body},
    extract::{Path, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get},
    Json, Router,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::{collections::HashMap, env, fs, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};
use vault::Vault;
use zeroize::Zeroizing;

type Error = Box<dyn std::error::Error + Send + Sync>;
const MAX_BODY: usize = 2 * 1024 * 1024;
const REQUEST_HEADERS: &[&str] = &["accept", "content-type", "mcp-protocol-version", "mcp-method", "mcp-name"];
const RESPONSE_HEADERS: &[&str] = &["content-type", "content-encoding", "mcp-protocol-version", "retry-after"];

struct Integration {
    resource: Url,
    upstream: Url,
    scope: String,
    credential_scope: String,
    api_header: HeaderName,
    challenge: HeaderValue,
    name: String,
    allowed_tools: Option<Vec<String>>,
    /// A private single-profile integration may be used only by its pinned subject.
    owner_subject: Option<String>,
    /// Built-in tools on the provider REST API instead of proxying a remote MCP server.
    native: Option<clockify::Endpoints>,
    instructions: String,
}

struct Config {
    public_base: Url,
    issuer: Url,
    introspection: Url,
    client_id: String,
    client_secret: Zeroizing<String>,
    portal_resource: Url,
    integrations: HashMap<String, Integration>,
    origin: Option<HeaderValue>,
    bundled: bool,
}

#[derive(Deserialize)]
struct Manifest {
    integration: IntegrationEntry,
    upstream: Upstream,
}

#[derive(Deserialize)]
struct IntegrationEntry {
    id: String,
    name: String,
    enabled: bool,
    allowed_tools: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Upstream {
    url: String,
    header: String,
    /// "clockify": serve the built-in Clockify tools; `url` is then the Clockify API base.
    native: Option<String>,
    reports: Option<String>,
}

fn required(name: &str) -> Result<String, Error> {
    let v = env::var(name).map_err(|_| format!("Missing {name}"))?;
    if v.trim().is_empty() { return Err(format!("Empty {name}").into()); }
    Ok(v)
}

fn secret(name: &str) -> Result<Zeroizing<String>, Error> {
    let file = format!("{name}_FILE");
    let value = match (env::var(name), env::var(&file)) {
        (Ok(v), Err(env::VarError::NotPresent)) => v,
        (Err(env::VarError::NotPresent), Ok(path)) =>
            fs::read_to_string(path).map_err(|_| format!("Unable to read {file}"))?
                .trim_end_matches(['\r', '\n']).to_owned(),
        _ => return Err(format!("Set exactly one of {name} or {file}").into()),
    };
    if value.trim().is_empty() { return Err(format!("Empty {name}").into()); }
    Ok(Zeroizing::new(value))
}

fn checked_https(value: &str) -> Result<Url, Error> {
    let u = Url::parse(value).map_err(|_| "Invalid HTTPS URL")?;
    if u.scheme() != "https" || u.host_str().is_none() || !u.username().is_empty()
        || u.password().is_some() || u.fragment().is_some() || u.query().is_some()
    {
        return Err("Expected HTTPS URL without userinfo, query or fragment".into());
    }
    Ok(u)
}

fn https_url(name: &str) -> Result<Url, Error> {
    checked_https(&required(name)?)
}

fn identity_endpoint(name: &str, issuer: &Url, bundled: bool, internal_path: &str) -> Result<Url, Error> {
    if bundled {
        let expected = format!("http://keycloak:8080{internal_path}");
        if required(name)? != expected { return Err("Invalid bundled identity endpoint".into()); }
        Ok(Url::parse(&expected)?)
    } else {
        let url = https_url(name)?;
        if url.origin() != issuer.origin() { return Err("Identity endpoint must share issuer origin".into()); }
        Ok(url)
    }
}

fn subject_allowed(owner: Option<&str>, actual: &str) -> bool {
    owner.is_none_or(|expected| expected == actual)
}

fn nmbrs_worker_key_valid(value: &str) -> bool {
    value.len() == 43 && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'-'|b'_'))
}

fn private_owner(value: &str) -> Result<String, Error> {
    if value.len() != 36 || !value.bytes().enumerate().all(|(i,b)| match i {
        8|13|18|23 => b == b'-', _ => b.is_ascii_hexdigit(),
    }) { return Err("Nmbrs requires the verified Keycloak subject UUID".into()); }
    Ok(value.to_owned())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.as_bytes()[0].is_ascii_lowercase()
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(id, "account" | "healthz" | "integrations")
}

fn api_header_allowed(name: &str) -> bool {
    (name == "authorization" || name == "api-key" || name.starts_with("x-"))
        && !name.starts_with("x-forwarded-")
        && !matches!(name, "x-real-ip" | "x-http-method-override" | "x-original-url" | "x-rewrite-url" | "x-vault-token")
}

impl Config {
    fn load() -> Result<Self, Error> {
        let public_base = https_url("PUBLIC_BASE_URL")?;
        if public_base.path() != "/" { return Err("PUBLIC_BASE_URL must have no path".into()); }
        let issuer = https_url("OAUTH_ISSUER")?;
        let bundled = env::var("BUNDLED_STACK").as_deref() == Ok("true");
        let introspection = identity_endpoint("OAUTH_INTROSPECTION_URL", &issuer, bundled, "/auth/realms/mcp/protocol/openid-connect/token/introspect")?;
        if !bundled && issuer.origin() != introspection.origin() {
            return Err("Introspection URL must share the issuer origin".into());
        }
        let portal_resource = public_base.join("/account")?;
        let root = env::var("INTEGRATIONS_DIR").unwrap_or_else(|_| "integrations".into());
        let mut integrations = HashMap::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() { continue; }
            let manifest: Manifest = toml::from_str(&fs::read_to_string(entry.path().join("manifest.toml"))?)?;
            let id = manifest.integration.id;
            if !valid_id(&id) || entry.file_name().to_str() != Some(id.as_str()) {
                return Err("Invalid integration ID or directory".into());
            }
            if !manifest.integration.enabled { continue; }
            let api_header = HeaderName::from_bytes(manifest.upstream.header.as_bytes())?;
            if !api_header_allowed(api_header.as_str()) { return Err("Invalid credential header".into()); }
            let resource = public_base.join(&format!("/{id}"))?;
            let metadata = public_base.join(&format!("/.well-known/oauth-protected-resource/{id}"))?;
            let challenge = HeaderValue::from_str(&format!("Bearer resource_metadata=\"{metadata}\""))?;
            let (upstream, owner_subject) = if id == "nmbrs" {
                // Closed pilot: require an explicitly configured verified worker and owner.
                let worker = https_url("NMBRS_WORKER_URL")?;
                if worker.path() != "/mcp" || worker.host_str().is_some_and(|h| h.ends_with(".invalid"))
                    || api_header.as_str() != "x-nmbrs-worker-key" || manifest.upstream.native.is_some()
                    || !manifest.integration.allowed_tools.as_ref().is_some_and(|a| !a.is_empty()) {
                    return Err("Invalid private Nmbrs worker configuration".into());
                }
                (worker, Some(private_owner(&required("NMBRS_GATEWAY_SUBJECT")?)?))
            } else { (checked_https(&manifest.upstream.url)?, None) };
            let native = match manifest.upstream.native.as_deref() {
                None => None,
                Some("clockify") => {
                    let reports = manifest.upstream.reports.as_deref().ok_or("Native Clockify needs a reports URL")?;
                    Some(clockify::Endpoints { api: upstream.clone(), reports: checked_https(reports)? })
                }
                Some(_) => return Err("Unknown native integration".into()),
            };
            let instructions = fs::read_to_string(entry.path().join("instructions.md")).unwrap_or_default()
                .chars().take(8192).collect();
            let integration = Integration {
                resource, challenge, api_header, upstream, native, instructions,
                scope: format!("{id}:invoke"), credential_scope: format!("{id}:credentials"),
                name: manifest.integration.name,
                owner_subject,
                allowed_tools: manifest.integration.allowed_tools,
            };
            if integrations.insert(id, integration).is_some() { return Err("Duplicate integration".into()); }
        }
        if integrations.is_empty() { return Err("No enabled integrations".into()); }
        let origin = env::var("ALLOWED_ORIGIN").ok().filter(|v| !v.is_empty())
            .map(|v| HeaderValue::from_str(&v)).transpose()?;
        Ok(Self {
            public_base, issuer, introspection, portal_resource, integrations, origin, bundled,
            client_id: required("OAUTH_INTROSPECTION_CLIENT_ID")?,
            client_secret: secret("OAUTH_INTROSPECTION_CLIENT_SECRET")?,
        })
    }
}

struct App {
    cfg: Config,
    client: Client,
    vault: Vault,
    portal: Option<portal::Portal>,
    sessions: sessions::Sessions,
}

#[derive(Deserialize)]
struct Claims {
    active: bool,
    #[serde(default)]
    iss: String,
    #[serde(default)]
    sub: String,
    #[serde(default)]
    aud: serde_json::Value,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    exp: u64,
    #[serde(default)]
    nbf: u64,
    #[serde(default)]
    token_type: String,
    /// Current details of the portal user; only present for tokens of the portal client.
    #[serde(default)]
    gateway_account: Option<portal::Account>,
}

fn audience_matches(aud: &serde_json::Value, resource: &str) -> bool {
    // Reject multi-audience tokens: account credentials and MCP invocation are separate.
    aud.as_str() == Some(resource)
        || aud.as_array().is_some_and(|a| a.len() == 1 && a[0].as_str() == Some(resource))
}

fn claim_rejection(c: &Claims, issuer: &str, resource: &str, scope: &str, now: u64) -> Option<&'static str> {
    if !c.active { Some("inactive") }
    else if c.iss != issuer { Some("issuer") }
    else if c.sub.is_empty() || c.sub.len() > 256 || c.sub.chars().any(char::is_control) { Some("subject") }
    else if c.exp <= now || c.nbf > now { Some("time") }
    else if !c.token_type.eq_ignore_ascii_case("bearer") { Some("type") }
    else if !audience_matches(&c.aud, resource) { Some("audience") }
    else if !c.scope.split_ascii_whitespace().any(|s| s == scope) { Some("scope") }
    else { None }
}

fn validate_claims(c: &Claims, issuer: &str, resource: &str, scope: &str, now: u64) -> bool {
    claim_rejection(c, issuer, resource, scope, now).is_none()
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() { return None; }
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty()
        || token.len() > 16384 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(token)
}

fn origin_allowed(headers: &HeaderMap, allowed: Option<&HeaderValue>) -> bool {
    let mut values = headers.get_all(header::ORIGIN).iter();
    match values.next() {
        None => true,
        Some(value) => values.next().is_none() && allowed == Some(value),
    }
}

async fn introspect(app: &App, token: &str) -> Result<Claims, StatusCode> {
    let cfg = &app.cfg;
    let response = app.client.post(cfg.introspection.clone())
        .basic_auth(&cfg.client_id, Some(cfg.client_secret.as_str()))
        .form(&[("token", token), ("token_type_hint", "access_token")])
        .timeout(Duration::from_secs(8))
        .send().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !response.status().is_success() { return Err(StatusCode::SERVICE_UNAVAILABLE); }
    let mut claims = response.json::<Claims>().await.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    // Keycloak requires the introspection client itself to be an audience.
    // Strip only this exact, fixed additional audience in bundled mode; resource validation remains strict.
    if cfg.bundled && cfg.client_id == "gateway-resource" {
        if let Some(aud) = claims.aud.as_array_mut() {
            if aud.len() == 2 && aud.iter().any(|a| a.as_str() == Some("gateway-resource")) {
                aud.retain(|a| a.as_str() != Some("gateway-resource"));
            }
        }
    }
    Ok(claims)
}

async fn identity(app: &App, headers: &HeaderMap, resource: &Url, scope: &str) -> Result<String, StatusCode> {
    let token = bearer(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let claims = introspect(app, token).await?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?.as_secs();
    if !validate_claims(&claims, app.cfg.issuer.as_str(), resource.as_str(), scope, now) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(claims.sub)
}

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn unauthorized(challenge: &HeaderValue) -> Response {
    no_store((StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, challenge.clone())],
        "Authorization required").into_response())
}

// The bundled ingress intentionally blocks Keycloak's dynamic registration API.
async fn bundled_oauth_metadata(State(app): State<Arc<App>>) -> Response {
    if !app.cfg.bundled {
        return StatusCode::NOT_FOUND.into_response();
    }
    let issuer = app.cfg.issuer.as_str();
    let base = issuer.trim_end_matches('/');
    let mut discovery = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{base}/protocol/openid-connect/auth"),
        "token_endpoint": format!("{base}/protocol/openid-connect/token"),
        "jwks_uri": format!("{base}/protocol/openid-connect/certs"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
        "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"]
    });
    if client_registration::available(&app) {
        let public = app.cfg.public_base.as_str().trim_end_matches('/');
        let registration = format!("{public}/oauth/register");
        discovery["registration_endpoint"] = json!(registration);
        if app.portal.is_some() {
            // Connect wizard: sign in, require a saved integration key, then
            // forward the unchanged request to Keycloak (see portal::authorize).
            discovery["authorization_endpoint"] = json!(format!("{public}/oauth/authorize"));
        }
        discovery["token_endpoint_auth_methods_supported"] = json!(["none", "client_secret_basic", "client_secret_post"]);
    }
    no_store(Json(discovery).into_response())
}

async fn metadata(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let (resource, scopes) = if id == "account" {
        (&app.cfg.portal_resource, app.cfg.integrations.values().map(|i| i.credential_scope.as_str()).collect::<Vec<_>>())
    } else if let Some(i) = app.cfg.integrations.get(&id) {
        (&i.resource, vec![i.scope.as_str()])
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    no_store(Json(json!({
        "resource": resource.as_str(),
        "authorization_servers": [app.cfg.issuer.as_str()],
        "scopes_supported": scopes,
        "bearer_methods_supported": ["header"]
    })).into_response())
}

async fn catalog(State(app): State<Arc<App>>) -> Response {
    let mut items: Vec<_> = app.cfg.integrations.iter().map(|(id, i)| json!({
        "id": id, "name": i.name, "url": i.resource.as_str(),
        "invoke_scope": i.scope, "credential_scope": i.credential_scope
    })).collect();
    items.sort_by(|a,b| a["id"].as_str().cmp(&b["id"].as_str()));
    Json(items).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialInput {
    value: String,
}

async fn credentials(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Response {
    let Some(i) = app.cfg.integrations.get(&id) else { return StatusCode::NOT_FOUND.into_response(); };
    if !origin_allowed(request.headers(), app.cfg.origin.as_ref()) || request.uri().query().is_some() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let sub = match identity(&app, request.headers(), &app.cfg.portal_resource, &i.credential_scope).await {
        Ok(s) => s,
        Err(StatusCode::UNAUTHORIZED) => {
            let Ok(url) = app.cfg.public_base.join("/.well-known/oauth-protected-resource/account") else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            let Ok(value) = HeaderValue::from_str(&format!("Bearer resource_metadata=\"{url}\"")) else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            return unauthorized(&value);
        },
        Err(s) => return s.into_response(),
    };
    if !subject_allowed(i.owner_subject.as_deref(), &sub) { return no_store(StatusCode::FORBIDDEN.into_response()); }
    let issuer = app.cfg.issuer.as_str();
    let result = match *request.method() {
        Method::GET => app.vault.exists(issuer, &sub, &id).await
            .map(|connected| Json(json!({"connected":connected})).into_response()),
        Method::PUT => {
            if request.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next()) != Some("application/json") {
                return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
            }
            let Ok(bytes) = to_bytes(request.into_body(), 16384).await else {
                return StatusCode::PAYLOAD_TOO_LARGE.into_response();
            };
            let Ok(input) = serde_json::from_slice::<CredentialInput>(&bytes) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let value = Zeroizing::new(input.value);
            if value.is_empty() || value.len() > 4096 || HeaderValue::from_str(&value).is_err() || (id == "nmbrs" && !nmbrs_worker_key_valid(&value)) {
                return StatusCode::BAD_REQUEST.into_response();
            }
            app.vault.put(issuer, &sub, &id, value.as_bytes()).await
                .map(|_| StatusCode::NO_CONTENT.into_response())
        },
        Method::DELETE => app.vault.delete(issuer, &sub, &id).await
            .map(|_| StatusCode::NO_CONTENT.into_response()),
        _ => return StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    let response = result.unwrap_or_else(|_| StatusCode::SERVICE_UNAVAILABLE.into_response());
    no_store(response)
}

// Only integration ID, fixed action category and numeric status enter audit logs.
// No subject, tool name, credentials, arguments or upstream response body.
fn audit(integration:&str, action:&str, status:StatusCode) {
    eprintln!("audit integration={} action={} status={}",integration,action,status.as_u16());
}

fn parse_rpc(bytes:&[u8], allowed:Option<&[String]>)->Result<serde_json::Value,StatusCode>{
    let v:serde_json::Value=serde_json::from_slice(bytes).map_err(|_|StatusCode::BAD_REQUEST)?;
    if !v.is_object() || v.get("jsonrpc").and_then(serde_json::Value::as_str)!=Some("2.0"){
        return Err(StatusCode::BAD_REQUEST);
    }
    if let Some(method)=v.get("method"){
        let method=method.as_str().ok_or(StatusCode::BAD_REQUEST)?;
        if method=="tools/call"{
            let name=v.get("params").and_then(|p|p.get("name")).and_then(serde_json::Value::as_str)
                .filter(|s|!s.is_empty()).ok_or(StatusCode::BAD_REQUEST)?;
            if allowed.is_some_and(|a|!a.iter().any(|x|x==name)){return Err(StatusCode::FORBIDDEN);}
        }
    }
    Ok(v)
}

async fn proxy(State(app): State<Arc<App>>, Path(id): Path<String>, request: Request) -> Response {
    let Some(i) = app.cfg.integrations.get(&id) else { return StatusCode::NOT_FOUND.into_response(); };
    if !origin_allowed(request.headers(), app.cfg.origin.as_ref()) { return StatusCode::FORBIDDEN.into_response(); }
    if !matches!(*request.method(), Method::GET | Method::POST | Method::DELETE) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if request.uri().query().is_some() { return StatusCode::BAD_REQUEST.into_response(); }
    let sub = match identity(&app, request.headers(), &i.resource, &i.scope).await {
        Ok(s) => s,
        Err(StatusCode::UNAUTHORIZED) => return unauthorized(&i.challenge),
        Err(s) => return s.into_response(),
    };
    if !subject_allowed(i.owner_subject.as_deref(), &sub) { return no_store(StatusCode::FORBIDDEN.into_response()); }
    if request.headers().contains_key("last-event-id") {
        return (StatusCode::BAD_REQUEST, "Stream resumption is not supported").into_response();
    }
    let public_id = match sessions::read_id(request.headers()) {
        Ok(Some(v)) => match v.to_str() {
            Ok(id) => Some(id.to_owned()),
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        },
        Ok(None) => None,
        Err(s) => return s.into_response(),
    };
    let credential = match app.vault.get(app.cfg.issuer.as_str(), &sub, &id).await {
        Ok(Some(v)) => v,
        Ok(None) => return no_store((StatusCode::FORBIDDEN, "Configure your integration credential first").into_response()),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    if let Some(endpoints) = &i.native {
        return native(&app, &id, i, endpoints, &credential.value, request).await;
    }
    let owner = sessions::Owner { subject: sub, integration: id.clone(), revision: credential.revision };
    let private_id = match public_id.as_deref() {
        Some(id) => match app.sessions.resolve(id, &owner) {
            Ok(v) => Some(v),
            Err(s) => return no_store(s.into_response()),
        },
        None => None,
    };
    if request.method() == Method::DELETE && private_id.is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(mut value) = HeaderValue::from_bytes(&credential.value) else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    value.set_sensitive(true);
    let (parts, body) = request.into_parts();
    let mut outbound = app.client.request(parts.method.clone(), i.upstream.clone())
        .header(i.api_header.clone(), value)
        .header(header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(600));
    // Protocol routing hints are rebuilt from the parsed JSON below, not trusted from the caller.
    for name in REQUEST_HEADERS {
        if matches!(*name, "mcp-method" | "mcp-name" | "content-type") { continue; }
        for value in parts.headers.get_all(*name).iter() {
            outbound = outbound.header(*name, value.clone());
        }
    }
    if let Some(v) = &private_id { outbound = outbound.header(sessions::HEADER, v.clone()); }
    let mut initializing = false;
    let mut action = if parts.method == Method::DELETE { "terminate" } else { "stream" };
    if parts.method == Method::POST {
        let bytes = match to_bytes(body, MAX_BODY).await {
            Ok(b) => b,
            Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        };
        let payload = match parse_rpc(&bytes, i.allowed_tools.as_deref()) {
            Ok(v) => v,
            Err(s) => { audit(&id,"rejected",s); return s.into_response(); }
        };
        let rpc_method = payload.get("method").and_then(serde_json::Value::as_str);
        initializing = rpc_method == Some("initialize");
        if initializing && private_id.is_some() { return StatusCode::BAD_REQUEST.into_response(); }
        action = match rpc_method {
            Some("initialize") => "initialize", Some("tools/list") => "tools_list",
            Some("tools/call") => "tool_call", _ => "rpc",
        };
        if let Some(method) = rpc_method {
            let Ok(h) = HeaderValue::from_str(method) else { return StatusCode::BAD_REQUEST.into_response(); };
            outbound = outbound.header("mcp-method", h);
        }
        if matches!(rpc_method, Some("tools/call" | "resources/read" | "prompts/get")) {
            if let Some(name) = payload.get("params").and_then(|v|v.get(if rpc_method==Some("resources/read") {"uri"} else {"name"})).and_then(serde_json::Value::as_str) {
                let Ok(h) = HeaderValue::from_str(name) else { return StatusCode::BAD_REQUEST.into_response(); };
                outbound = outbound.header("mcp-name", h);
            }
        }
        // Canonical JSON prevents parser ambiguity in tool allow-list enforcement.
        outbound = outbound.json(&payload);
    }
    let upstream = match outbound.send().await {
        Ok(r) => r,
        Err(_) => { audit(&id,action,StatusCode::BAD_GATEWAY); return StatusCode::BAD_GATEWAY.into_response(); }
    };
    let status = upstream.status();
    audit(&id,action,status);
    if let Some(id) = public_id.as_deref() {
        if status == StatusCode::NOT_FOUND || (parts.method==Method::DELETE && status.is_success()) {
            app.sessions.remove(id,&owner);
        }
    }
    if status.is_redirection() || status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN
        || status.is_server_error() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let returned = match sessions::read_id(upstream.headers()) {
        Ok(v) => v,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let mut new_id = None;
    if let Some(returned) = returned {
        if let Some(expected) = &private_id {
            if expected != returned { return StatusCode::BAD_GATEWAY.into_response(); }
        } else {
            if !initializing || !status.is_success() { return StatusCode::BAD_GATEWAY.into_response(); }
            match app.sessions.create(owner,returned.clone()) {
                Ok(v) => new_id=Some(v),
                Err(s) => return s.into_response(),
            }
        }
    }
    let mut response_headers = HeaderMap::new();
    for name in RESPONSE_HEADERS {
        for value in upstream.headers().get_all(*name).iter() {
            response_headers.append(HeaderName::from_static(name), value.clone());
        }
    }
    if let Some(v) = new_id { response_headers.insert(sessions::HEADER,v); }
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    *response.headers_mut() = response_headers;
    no_store(response)
}

/// Built-in tools: stateless MCP with JSON responses; no upstream MCP server or session.
async fn native(app: &App, id: &str, i: &Integration, endpoints: &clockify::Endpoints, key: &[u8], request: Request) -> Response {
    if request.method() != Method::POST {
        return no_store((StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response());
    }
    let Ok(mut key) = HeaderValue::from_bytes(key) else { return StatusCode::SERVICE_UNAVAILABLE.into_response(); };
    key.set_sensitive(true);
    let bytes = match to_bytes(request.into_body(), MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
    };
    let payload = match parse_rpc(&bytes, i.allowed_tools.as_deref()) {
        Ok(v) => v,
        Err(s) => { audit(id, "rejected", s); return s.into_response(); }
    };
    let action = match payload.get("method").and_then(serde_json::Value::as_str) {
        Some("initialize") => "initialize", Some("tools/list") => "tools_list", Some("tools/call") => "tool_call", _ => "rpc",
    };
    let reply = clockify::mcp::respond(&app.client, &key, endpoints, &i.instructions, &payload).await;
    let response = match reply {
        clockify::mcp::Reply::Accepted => StatusCode::ACCEPTED.into_response(),
        clockify::mcp::Reply::Message(v) => Json(v).into_response(),
    };
    audit(id, action, response.status());
    no_store(response)
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    if env::args().nth(1).as_deref() == Some("mailer") { return mailer::run().await; }
    let cfg = Config::load()?;
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .build()?;
    let db_url = secret("DATABASE_URL")?;
    let pool = PgPoolOptions::new().max_connections(10).acquire_timeout(Duration::from_secs(5))
        .connect(db_url.as_str()).await.map_err(|_| "Database connection failed")?;
    sqlx::query("SELECT issuer, subject, integration, ciphertext FROM credentials LIMIT 0")
        .execute(&pool).await.map_err(|_| "Credential schema unavailable")?;
    let bao = if cfg.bundled {
        if required("BAO_URL")? != "http://openbao:8200" { return Err("Invalid bundled vault endpoint".into()); }
        Url::parse("http://openbao:8200")?
    } else { https_url("BAO_URL")? };
    let vault = Vault::new(pool, client.clone(), bao, secret("BAO_TOKEN")?)?;
    let portal = portal::Portal::load(&cfg)?;
    let state = Arc::new(App { cfg, client, vault, portal, sessions: sessions::Sessions::default() });
    let router = Router::new()
        .route("/account", get(portal::index))
        .route("/account/assets/{asset}", get(portal::asset))
        .route("/account/login", get(portal::login))
        .route("/account/callback", get(portal::callback))
        .route("/account/session", get(portal::session))
        .route("/account/logout", axum::routing::post(portal::logout))
        .route("/account/portal/integrations/{id}/credential", any(portal::credential))
        .route("/account/connect", get(portal::index))
        .route("/account/profile", get(portal::index))
        .route("/account/connect/state", get(portal::connect_state))
        .route("/oauth/authorize", get(portal::authorize))
        .route("/oauth/continue", get(portal::resume))
        .route("/oauth/cancel", axum::routing::post(portal::cancel))
        .route("/oauth/register", axum::routing::post(client_registration::register).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/healthz", get(|| async { "ok" }))
        .route("/integrations", get(catalog))
        .route("/.well-known/oauth-authorization-server/auth/realms/mcp", get(bundled_oauth_metadata))
        .route("/.well-known/openid-configuration/auth/realms/mcp", get(bundled_oauth_metadata))
        .route("/.well-known/oauth-protected-resource/{id}", get(metadata))
        .route("/account/integrations/{id}/credential", any(credentials))
        .route("/{id}", any(proxy))
        .with_state(state);
    let bind = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    eprintln!("MCP gateway listening");
    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn claims() -> Claims {
        serde_json::from_value(json!({
            "active": true, "iss": "https://id.example/realms/mcp",
            "sub": "alice", "aud": ["https://proxy.example/clockify"],
            "scope": "openid clockify:invoke", "exp": 200, "token_type": "Bearer"
        })).unwrap()
    }
    fn valid(c: &Claims) -> bool {
        validate_claims(c, "https://id.example/realms/mcp",
            "https://proxy.example/clockify", "clockify:invoke", 100)
    }
    #[test]
    fn rejects_wrong_audience_scope_issuer_expiry_and_type() {
        assert!(valid(&claims()));
        let mut c = claims(); c.active = false; assert!(!valid(&c));
        let mut c = claims(); c.sub = "".into(); assert!(!valid(&c));
        let mut c = claims(); c.aud = json!("https://proxy.example/account"); assert!(!valid(&c));
        let mut c = claims(); c.aud = json!(["https://proxy.example/clockify","https://proxy.example/account"]); assert!(!valid(&c));
        let mut c = claims(); c.scope = "clockify:credentials".into(); assert!(!valid(&c));
        let mut c = claims(); c.iss = "https://other.example".into(); assert!(!valid(&c));
        let mut c = claims(); c.exp = 100; assert!(!valid(&c));
        let mut c = claims(); c.nbf = 101; assert!(!valid(&c));
        let mut c = claims(); c.token_type = "Refresh".into(); assert!(!valid(&c));
    }
    #[test]
    fn bearer_and_origin_validation() {
        let mut h = HeaderMap::new();
        assert_eq!(bearer(&h), None);
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer abc"));
        assert_eq!(bearer(&h), Some("abc"));
        h.append(header::AUTHORIZATION, HeaderValue::from_static("Bearer def"));
        assert_eq!(bearer(&h), None);
        assert!(origin_allowed(&h, None));
        h.insert(header::ORIGIN, HeaderValue::from_static("https://evil.example"));
        assert!(!origin_allowed(&h, None));
    }
    #[test]
    fn checks_explicit_tool_allowlist_and_rejects_batch(){
        let allowed=vec!["read".to_owned()];
        assert!(parse_rpc(br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"read"}}"#,Some(&allowed)).is_ok());
        assert_eq!(parse_rpc(br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"write"}}"#,Some(&allowed)).unwrap_err(),StatusCode::FORBIDDEN);
        assert_eq!(parse_rpc(br#"[{"jsonrpc":"2.0","method":"tools/call","params":{"name":"write"}}]"#,Some(&allowed)).unwrap_err(),StatusCode::BAD_REQUEST);
        assert_eq!(parse_rpc(br#"{"jsonrpc":"2.0","method":"tools/call","params":{}}"#,None).unwrap_err(),StatusCode::BAD_REQUEST);
    }
    #[test]
    fn private_integration_requires_exact_verified_subject() {
        let owner = "99999999-1111-2222-3333-444444444444";
        assert_eq!(private_owner(owner).unwrap(), owner);
        assert!(private_owner("kevin@example.invalid").is_err());
        assert!(private_owner("").is_err());
        assert!(subject_allowed(None, "other"));
        assert!(subject_allowed(Some(owner), owner));
        assert!(!subject_allowed(Some(owner), "other"));
        assert!(nmbrs_worker_key_valid(&"A".repeat(43)));
        assert!(!nmbrs_worker_key_valid("example-password"));
    }
    #[test]
    fn validates_integration_configuration() {
        assert!(valid_id("clockify"));
        assert!(!valid_id("account"));
        assert!(!valid_id("../foo"));
        assert!(api_header_allowed("x-api-key"));
        assert!(api_header_allowed("authorization"));
        assert!(!api_header_allowed("host"));
        assert!(!api_header_allowed("mcp-session-id"));
        assert!(!api_header_allowed("x-forwarded-host"));
        assert!(!api_header_allowed("x-vault-token"));
    }
}
