//! Exercises the production proxy, identity validation and encrypted credential
//! read against real disposable PostgreSQL/OpenBao and local fake peers.
//! Only the test manually constructs Config with loopback HTTP URLs.
use super::*;
use axum::{routing::post, Form};

const ISSUER: &str = "https://id.example.invalid/realms/mcp";
const RESOURCE: &str = "https://proxy.example.invalid/clockify";
const FAKE_KEY: &str = "clockify-ci-placeholder";
const FAKE_BEARER: &str = "clockify-fixture-user-token";

async fn identity_fixture(Form(form): Form<HashMap<String, String>>) -> Json<serde_json::Value> {
    assert_eq!(form.get("token").map(String::as_str), Some(FAKE_BEARER));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    Json(json!({"active":true,"iss":ISSUER,"sub":"clockify-ci-subject",
        "aud":[RESOURCE,"gateway-resource"],"scope":"openid clockify:invoke",
        "exp":now+120,"token_type":"Bearer"}))
}

async fn clockify_fixture(headers: HeaderMap, Json(msg): Json<serde_json::Value>) -> Response {
    assert_eq!(headers.get("x-api-key").unwrap(), FAKE_KEY);
    assert!(!headers.contains_key(header::AUTHORIZATION));
    assert_eq!(headers.get("mcp-method").unwrap().to_str().unwrap(), msg["method"].as_str().unwrap());
    if msg["method"] == "initialize" {
        assert!(!headers.contains_key("mcp-session-id"));
        return ([("mcp-session-id", "fixture-provider-session")], Json(json!({
            "jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":"2025-03-26",
            "capabilities":{"tools":{}},"serverInfo":{"name":"Clockify fixture","version":"1"}}
        }))).into_response();
    }
    assert_eq!(headers.get("mcp-session-id").unwrap(), "fixture-provider-session");
    assert_eq!(headers.get("mcp-protocol-version").unwrap(), "2025-03-26");
    if msg["method"] == "notifications/initialized" { return StatusCode::ACCEPTED.into_response(); }
    assert_eq!(msg["method"], "tools/list");
    let payload = json!({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[
        {"name":"clockify_fixture_list","description":"Fake tool","inputSchema":{"type":"object"}}
    ]}});
    ([(header::CONTENT_TYPE, "text/event-stream")], format!("event: message\ndata: {payload}\n\n")).into_response()
}

async fn start_fixture(router: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (address, task)
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and OpenBao via tests/credential-isolation.sh"]
async fn authorized_clockify_gateway_to_mock() {
    let db = PgPoolOptions::new().connect(&env::var("CI_TEST_DATABASE_URL").unwrap()).await.unwrap();
    let client = Client::builder().no_proxy().timeout(Duration::from_secs(8)).build().unwrap();
    let vault = Vault::new(db, client.clone(), Url::parse(&env::var("CI_TEST_BAO_URL").unwrap()).unwrap(),
        Zeroizing::new(env::var("CI_TEST_BAO_TOKEN").unwrap())).unwrap();
    vault.put(ISSUER, "clockify-ci-subject", "clockify", FAKE_KEY.as_bytes()).await.unwrap();

    let (peers, peer_task) = start_fixture(Router::new()
        .route("/introspect", post(identity_fixture)).route("/clockify", post(clockify_fixture))).await;
    let integration = Integration {
        resource: Url::parse(RESOURCE).unwrap(),
        upstream: Url::parse(&format!("{peers}/clockify")).unwrap(),
        scope: "clockify:invoke".into(), credential_scope: "clockify:credentials".into(),
        api_header: HeaderName::from_static("x-api-key"),
        native: None, instructions: String::new(),
        challenge: HeaderValue::from_static("Bearer"), name: "Clockify".into(), allowed_tools: None, owner_subject: None,
    };
    let app = Arc::new(App {
        cfg: Config {
            public_base: Url::parse("https://proxy.example.invalid").unwrap(),
            issuer: Url::parse(ISSUER).unwrap(),
            introspection: Url::parse(&format!("{peers}/introspect")).unwrap(),
            client_id: "gateway-resource".into(), client_secret: Zeroizing::new("fixture-only".into()),
            portal_resource: Url::parse("https://proxy.example.invalid/account").unwrap(),
            integrations: HashMap::from([("clockify".into(), integration)]),
            origin: None, bundled: true,
        },
        client: client.clone(), vault, portal: None, sessions: sessions::Sessions::default(),
    });
    let (gateway, gateway_task) = start_fixture(Router::new().route("/{id}", any(proxy)).with_state(app)).await;
    let send = |payload: serde_json::Value| client.post(format!("{gateway}/clockify"))
        .bearer_auth(FAKE_BEARER).header("accept", "application/json, text/event-stream").json(&payload);
    let response = send(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}
    }})).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session = response.headers().get("mcp-session-id").unwrap().clone();
    assert_ne!(session, "fixture-provider-session");
    assert_eq!(response.json::<serde_json::Value>().await.unwrap()["result"]["protocolVersion"], "2025-03-26");

    let notify = send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .header("mcp-session-id", session.clone()).header("mcp-protocol-version", "2025-03-26")
        .send().await.unwrap();
    assert_eq!(notify.status(), StatusCode::ACCEPTED);

    let listed = send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}))
        .header("mcp-session-id", session).header("mcp-protocol-version", "2025-03-26").send().await.unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    assert_eq!(listed.headers().get(header::CONTENT_TYPE).unwrap(), "text/event-stream");
    let body = listed.text().await.unwrap();
    let event = body.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
    let payload: serde_json::Value = serde_json::from_str(event).unwrap();
    assert_eq!(payload["id"], 2);
    assert_eq!(payload["result"]["tools"][0]["name"], "clockify_fixture_list");
    gateway_task.abort();
    peer_task.abort();
}
