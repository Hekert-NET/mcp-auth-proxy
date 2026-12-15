use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get},
    Json, Router,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;
use std::{env, fs, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};

type Error = Box<dyn std::error::Error + Send + Sync>;

const MAX_BODY: usize = 2 * 1024 * 1024;
const REQUEST_HEADERS: &[&str] = &[
    "accept", "content-type", "mcp-protocol-version", "mcp-session-id",
    "last-event-id", "mcp-method", "mcp-name",
];
const RESPONSE_HEADERS: &[&str] = &[
    "content-type", "content-encoding", "mcp-session-id", "mcp-protocol-version",
    "retry-after", "cache-control",
];

struct Config {
    resource: Url,
    issuer: Url,
    introspection: Url,
    upstream: Url,
    client_id: String,
    client_secret: String,
    subject: String,
    scope: String,
    api_header: HeaderName,
    api_value: HeaderValue,
    origin: Option<HeaderValue>,
    challenge: HeaderValue,
}

fn required(name: &str) -> Result<String, Error> {
    let v = env::var(name).map_err(|_| format!("Missing {name}"))?;
    if v.trim().is_empty() { return Err(format!("Empty {name}").into()); }
    Ok(v)
}

fn secret(name: &str) -> Result<String, Error> {
    let file = format!("{name}_FILE");
    let value = match (env::var(name), env::var(&file)) {
        (Ok(v), Err(env::VarError::NotPresent)) => v,
        (Err(env::VarError::NotPresent), Ok(path)) =>
            fs::read_to_string(path).map_err(|_| format!("Unable to read {file}"))?
                .trim_end_matches(['\r', '\n']).to_owned(),
        _ => return Err(format!("Set exactly one of {name} or {file}").into()),
    };
    if value.trim().is_empty() { return Err(format!("Empty {name}").into()); }
    Ok(value)
}

fn https_url(name: &str) -> Result<Url, Error> {
    let u = Url::parse(&required(name)?).map_err(|_| format!("Invalid {name}"))?;
    if u.scheme() != "https" || u.host_str().is_none() || !u.username().is_empty()
        || u.password().is_some() || u.fragment().is_some() || u.query().is_some()
    {
        return Err(format!("{name} must be an HTTPS URL without userinfo, query or fragment").into());
    }
    Ok(u)
}

fn api_header_allowed(name: &str) -> bool {
    (name == "authorization" || name == "api-key" || name.starts_with("x-"))
        && !name.starts_with("x-forwarded-")
        && !matches!(name, "x-real-ip" | "x-http-method-override" | "x-original-url" | "x-rewrite-url")
}

impl Config {
    fn load() -> Result<Self, Error> {
        let resource = https_url("PUBLIC_RESOURCE_URL")?;
        if resource.path() != "/mcp" {
            return Err("PUBLIC_RESOURCE_URL must end in /mcp".into());
        }
        let issuer = https_url("OAUTH_ISSUER")?;
        let introspection = https_url("OAUTH_INTROSPECTION_URL")?;
        if issuer.origin() != introspection.origin() {
            return Err("Introspection URL must share the issuer origin".into());
        }
        let upstream = https_url("UPSTREAM_URL")?;
        let api_header = HeaderName::from_bytes(required("UPSTREAM_HEADER_NAME")?.as_bytes())?;
        if !api_header_allowed(api_header.as_str()) {
            return Err("Unsupported upstream credential header".into());
        }
        let mut api_value = HeaderValue::from_str(&secret("UPSTREAM_HEADER_VALUE")?)?;
        api_value.set_sensitive(true);
        let scope = required("OAUTH_REQUIRED_SCOPE")?;
        if !scope.bytes().all(|b| b == 0x21 || (0x23..=0x5b).contains(&b) || (0x5d..=0x7e).contains(&b)) {
            return Err("OAUTH_REQUIRED_SCOPE must be one OAuth scope token".into());
        }
        let metadata = resource.join("/.well-known/oauth-protected-resource/mcp")?;
        let challenge = HeaderValue::from_str(&format!("Bearer resource_metadata=\"{metadata}\""))?;
        let origin = env::var("ALLOWED_ORIGIN").ok().filter(|v| !v.is_empty())
            .map(|v| HeaderValue::from_str(&v)).transpose()?;
        Ok(Self {
            resource, issuer, introspection, upstream, api_header, api_value,
            client_id: required("OAUTH_INTROSPECTION_CLIENT_ID")?,
            client_secret: secret("OAUTH_INTROSPECTION_CLIENT_SECRET")?,
            subject: required("OAUTH_ALLOWED_SUBJECT")?,
            scope, origin, challenge,
        })
    }
}

struct App {
    cfg: Config,
    client: Client,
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
}

fn audience_matches(aud: &serde_json::Value, resource: &str) -> bool {
    aud.as_str() == Some(resource)
        || aud.as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(resource)))
}

fn validate_claims(c: &Claims, issuer: &str, subject: &str, resource: &str, scope: &str, now: u64) -> bool {
    c.active && c.iss == issuer && c.sub == subject && c.exp > now && c.nbf <= now
        && c.token_type.eq_ignore_ascii_case("bearer")
        && audience_matches(&c.aud, resource)
        && c.scope.split_ascii_whitespace().any(|s| s == scope)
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

async fn authorized(app: &App, token: &str) -> Result<bool, ()> {
    let cfg = &app.cfg;
    let response = app.client.post(cfg.introspection.clone())
        .basic_auth(&cfg.client_id, Some(&cfg.client_secret))
        .form(&[("token", token), ("token_type_hint", "access_token")])
        .timeout(Duration::from_secs(8))
        .send().await.map_err(|_| ())?;
    if !response.status().is_success() { return Err(()); }
    let claims = response.json::<Claims>().await.map_err(|_| ())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| ())?.as_secs();
    Ok(validate_claims(&claims, cfg.issuer.as_str(), &cfg.subject,
        cfg.resource.as_str(), &cfg.scope, now))
}

fn unauthorized(cfg: &Config) -> Response {
    (StatusCode::UNAUTHORIZED, [
        (header::WWW_AUTHENTICATE, cfg.challenge.clone()),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ], "Authorization required").into_response()
}

async fn metadata(State(app): State<Arc<App>>) -> impl IntoResponse {
    ([ (header::CACHE_CONTROL, "no-store") ], Json(json!({
        "resource": app.cfg.resource.as_str(),
        "authorization_servers": [app.cfg.issuer.as_str()],
        "scopes_supported": [app.cfg.scope.as_str()],
        "bearer_methods_supported": ["header"]
    })))
}

async fn proxy(State(app): State<Arc<App>>, request: Request) -> Response {
    let cfg = &app.cfg;
    if !origin_allowed(request.headers(), cfg.origin.as_ref()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::POST | Method::DELETE) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if request.uri().query().is_some() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(token) = bearer(request.headers()) else { return unauthorized(cfg); };
    match authorized(&app, token).await {
        Ok(true) => {},
        Ok(false) => return unauthorized(cfg),
        Err(()) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }

    let (parts, body) = request.into_parts();
    let mut outbound = app.client.request(parts.method.clone(), cfg.upstream.clone())
        .header(cfg.api_header.clone(), cfg.api_value.clone())
        .header(header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(600));
    for name in REQUEST_HEADERS {
        for value in parts.headers.get_all(*name).iter() {
            outbound = outbound.header(*name, value.clone());
        }
    }
    if parts.method == Method::POST {
        let bytes = match to_bytes(body, MAX_BODY).await {
            Ok(b) => b,
            Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        };
        outbound = outbound.body(bytes);
    }
    let upstream = match outbound.send().await {
        Ok(r) => r,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let status = upstream.status();
    // Never relay redirects or upstream authentication challenges.
    if status.is_redirection() || status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN
        || status.is_server_error() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut response_headers = HeaderMap::new();
    for name in RESPONSE_HEADERS {
        for value in upstream.headers().get_all(*name).iter() {
            response_headers.append(HeaderName::from_static(*name), value.clone());
        }
    }
    response_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    *response.headers_mut() = response_headers;
    response
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let cfg = Config::load()?;
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .build()?;
    let state = Arc::new(App { cfg, client });
    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/.well-known/oauth-protected-resource", get(metadata))
        .route("/.well-known/oauth-protected-resource/mcp", get(metadata))
        .route("/mcp", any(proxy))
        .with_state(state);
    let bind = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    eprintln!("MCP auth proxy listening");
    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims() -> Claims {
        serde_json::from_value(json!({
            "active": true, "iss": "https://id.example/realms/mcp",
            "sub": "owner", "aud": ["https://proxy.example/mcp"],
            "scope": "openid mcp:invoke", "exp": 200, "token_type": "Bearer"
        })).unwrap()
    }

    fn valid(c: &Claims) -> bool {
        validate_claims(c, "https://id.example/realms/mcp", "owner",
            "https://proxy.example/mcp", "mcp:invoke", 100)
    }

    #[test]
    fn rejects_wrong_subject_audience_scope_issuer_expiry_and_type() {
        assert!(valid(&claims()));
        let mut c = claims(); c.active = false; assert!(!valid(&c));
        let mut c = claims(); c.sub = "other".into(); assert!(!valid(&c));
        let mut c = claims(); c.aud = json!("https://other.example/mcp"); assert!(!valid(&c));
        let mut c = claims(); c.scope = "mcp:invoke-extra".into(); assert!(!valid(&c));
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
        let allowed = HeaderValue::from_static("https://evil.example");
        assert!(origin_allowed(&h, Some(&allowed)));
    }

    #[test]
    fn credential_header_policy() {
        assert!(api_header_allowed("x-api-key"));
        assert!(api_header_allowed("authorization"));
        assert!(!api_header_allowed("host"));
        assert!(!api_header_allowed("mcp-session-id"));
        assert!(!api_header_allowed("x-forwarded-host"));
    }
}
