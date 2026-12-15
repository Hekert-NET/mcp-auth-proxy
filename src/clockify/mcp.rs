//! Stateless MCP (Streamable HTTP, JSON responses) for the native Clockify tools.
use super::*;

const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub enum Reply {
    /// JSON-RPC response for a request.
    Message(Value),
    /// Notification or client response: 202 Accepted without body.
    Accepted,
}

fn error(id: &Value, code: i64, message: &str) -> Reply {
    Reply::Message(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
}

/// Handle one validated JSON-RPC message. The caller already enforced auth,
/// the credential and the tool allow-list.
pub async fn respond(http: &Client, key: &HeaderValue, ep: &Endpoints, instructions: &str, msg: &Value) -> Reply {
    let Some(method) = msg.get("method").and_then(Value::as_str) else { return Reply::Accepted };
    let Some(id) = msg.get("id").filter(|v| v.is_string() || v.is_number()) else { return Reply::Accepted };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked.filter(|v| VERSIONS.contains(v)).unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "MCP Gateway Clockify", "version": env!("CARGO_PKG_VERSION")},
                "instructions": instructions,
            })
        }
        "ping" => json!({}),
        "tools/list" => tools::list(),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else { return error(id, -32602, "Missing tool name") };
            if !tools::known(name) { return error(id, -32602, "Unknown tool"); }
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            let outcome = match Clockify::connect(http, key, ep).await {
                Ok(c) => tools::call(&c, name, &args).await,
                Err(f) => Err(f),
            };
            match outcome {
                Ok(v) => json!({
                    "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                    "structuredContent": v, "isError": false,
                }),
                Err(f) => json!({"content": [{"type": "text", "text": f.message}], "isError": true}),
            }
        }
        "resources/list" => json!({"resources": []}),
        "prompts/list" => json!({"prompts": []}),
        _ => return error(id, -32601, "Method not found"),
    };
    Reply::Message(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}
