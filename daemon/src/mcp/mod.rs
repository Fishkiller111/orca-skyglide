use crate::engine::executor::SkyGlideEngine;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub mod tasks;
pub mod tools;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    #[allow(dead_code)]
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

pub async fn handle_mcp_http(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    let session_id = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("sg-{}", &uuid::Uuid::new_v4().to_string()[..8]));

    match handle_jsonrpc(&engine, req).await {
        Some(resp) => {
            let mut response = (StatusCode::OK, Json(resp)).into_response();
            if let Ok(val) = session_id.parse() {
                response.headers_mut().insert("mcp-session-id", val);
            }
            response
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

pub async fn handle_jsonrpc(
    engine: &SkyGlideEngine,
    req: JsonRpcRequest,
) -> Option<JsonRpcResponse> {
    // Notifications (no `id`) receive no JSON-RPC body.
    let id = req.id?;

    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "skyglide-daemon",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": "Use the `skyglide` tool for Dual-Track Skydive-edition macOS CUA and Live Realtime Voice bridge. DUAL-TRACK DEFAULT = `background` (Strict No-Foreground Contract: zero screen stealing, zero window raising, zero cursor warping, multi-lane concurrent across windows!). RULES: (1) Always pass a unique `session` ID per agent/chat (e.g. `session: \"task-1\"`) so `since: \"latest\"` diffs and scoped `stop({ session })` stay strictly isolated across concurrent Orca Agents. (2) Bind exact `windowId` — for a dedicated background browser window, call `launch({ app: \"Google Chrome\", url: \"https://...\", newWindow: true, session })`. (3) NEVER escalate to `mode: \"drive\"` unless the user explicitly requested visible foreground control (or authorized foreground after `backgroundUnavailable: true`). (4) TURN-MINIMIZATION: NEVER pre-poll `windows`/`apps` when you know the app name, NEVER follow `act`/`apply`/`launch`/`workflow` with a separate `observe` (`observeAfter` is ON by default and returns `window`, browser `url`, `focusPreserved`, `route`, and compact `afterObservation`), and batch steps into ONE `act` plan (`open_url`, `launch`, `wait_for`, `click`, `type`, `key`, `scroll`). (5) Use `lanes` to inspect active concurrent lanes, `since: \"latest\"` on repeat `observe`, and `#N` / `frame:<id>:#N` handles. Avoid nesting `task`. Use `voice_status`/`voice_start`/`voice_say` (`autoOpen: false` default)/`voice_stop` for Live Voice."
            })),
            error: None,
        },
        "notifications/initialized" => return None,
        "ping" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({})),
            error: None,
        },
        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "tools": [tools::tool_definition()]
            })),
            error: None,
        },
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name != tools::TOOL_NAME {
                JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32602,
                        message: format!("unknown tool: {name}"),
                    }),
                }
            } else {
                let args = req
                    .params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match tools::dispatch_tool_call(engine, args).await {
                    Ok(mut payload) => {
                        let content = tools::build_mcp_content_parts(&mut payload);
                        JsonRpcResponse {
                            jsonrpc: "2.0",
                            id,
                            result: Some(json!({
                                "content": content,
                                "structuredContent": payload,
                                "isError": false
                            })),
                            error: None,
                        }
                    }
                    Err(err) => JsonRpcResponse {
                        jsonrpc: "2.0",
                        id,
                        result: Some(json!({
                            "content": [{ "type": "text", "text": err }],
                            "isError": true
                        })),
                        error: None,
                    },
                }
            }
        }
        other => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: format!("method not found: {other}"),
            }),
        },
    };

    Some(response)
}

/// Optional `--stdio` MCP transport for CLI / stdio hosts.
pub async fn run_stdio_server(engine: Arc<SkyGlideEngine>) -> anyhow::Result<()> {
    let owner = if tasks::enabled() && std::env::args().any(|s| s == "--tasks-only") {
        Some(crate::engine::journal::Journal::issue()?)
    } else {
        None
    };
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("parse error: {e}"),
                    }),
                };
                let s = serde_json::to_string(&err_resp)?;
                stdout.write_all(s.as_bytes()).await?;
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
                continue;
            }
        };
        let result = if let Some(o) = &owner {
            tasks::rpc(engine.clone(), o, req).await
        } else {
            handle_jsonrpc(&engine, req).await
        };
        if let Some(resp) = result {
            let s = serde_json::to_string(&resp)?;
            stdout.write_all(s.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}
