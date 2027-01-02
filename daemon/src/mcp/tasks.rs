//! A separate allow-list, not a filtered description of the general-purpose tool.
use super::*;
use crate::engine::{draft, journal::Journal};
pub fn enabled() -> bool {
    std::env::var("SKYGLIDE_TASKS").as_deref() == Ok("1")
}
const NAMES: [&str; 5] = [
    "skyglide_task",
    "skyglide_status",
    "skyglide_observe",
    "skyglide_continue",
    "skyglide_cancel",
];
fn definitions() -> Value {
    let request = json!({"type":"object","additionalProperties":false,"required":["request_id","windowId"],
        "properties":{"request_id":{"type":"string"},"windowId":{"type":"integer","minimum":1},"app":{"enum":["Google Chrome"]},
        "mode":{"enum":["background"]},"goal":{"type":"string"},"skill":{"enum":["douyin.prepare_reply_draft"]},
        "params":{"type":"object","required":["author","comment_hint","position"],"additionalProperties":false,"properties":{"author":{"type":"string"},"comment_hint":{"type":"string"},
            "position":{"type":"integer","minimum":1,"maximum":40},"order":{"enum":["visual"]},"include_pinned":{"type":"boolean"}}}}});
    let by_id = json!({"type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"],"additionalProperties":false});
    let mut cancel = by_id.clone();
    cancel["properties"]["version"] = json!({"type":"integer"});
    cancel["required"] = json!(["task_id", "version"]);
    let mut resume = cancel.clone();
    resume["properties"]["comment_ref"] = json!({"type":"string"});
    resume["properties"]["request"] = request.clone();
    resume["required"] = json!(["task_id", "version", "comment_ref", "request"]);
    let observe = json!({"type":"object","properties":{"windowId":{"type":"integer","minimum":1}},"required":["windowId"],"additionalProperties":false});
    let descriptions = [
        "后台核对本人作品和可见主评论，生成本地草稿，未发送。仅传 goal 或同时传 skill 和 params，同一请求保留 request_id。",
        "只查询任务，不重试。",
        "只读作品候选，不返回截图。",
        "仅在同一任务中选择已列出的留言，附原请求。",
        "停止未执行步骤，已发生的操作不能撤回。",
    ];
    Value::Array([request,by_id,observe,resume,cancel].into_iter().enumerate().map(|(i,schema)|json!({"name":NAMES[i],"description":descriptions[i],"inputSchema":schema})).collect())
}
pub(super) async fn rpc(
    engine: Arc<SkyGlideEngine>,
    owner: &str,
    req: JsonRpcRequest,
) -> Option<JsonRpcResponse> {
    let id = req.id.clone()?;
    let result = match req.method.as_str() {
        "initialize" => {
            json!({"protocolVersion":MCP_PROTOCOL_VERSION,"capabilities":{"tools":{"listChanged":false}},
            "serverInfo":{"name":"skyglide-draft","version":env!("CARGO_PKG_VERSION")},"instructions":"仅后台草稿。仅 verified 表示草稿完成，明确说明未发送。unknown 只核查，不重发。"})
        }
        "tools/list" => json!({"tools":definitions()}),
        "tools/call" => {
            let name = req.params["name"].as_str().unwrap_or_default();
            let outcome = if NAMES.contains(&name) {
                draft::dispatch(engine, owner, name, req.params["arguments"].clone()).await
            } else {
                Err("unsupported_tool".into())
            };
            match outcome {
                Ok(payload) => {
                    json!({"isError":false,"content":[{"type":"text","text":payload.to_string()}],"structuredContent":payload})
                }
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e}]}),
            }
        }
        "ping" => json!({}),
        _ => {
            return Some(JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: "unsupported method".into(),
                }),
            });
        }
    };
    Some(JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    })
}
pub async fn http(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    if !enabled() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if engine.config.read().await.host != "127.0.0.1" {
        return StatusCode::FORBIDDEN.into_response();
    }
    if headers.contains_key("origin")
        || !headers
            .get("host")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|v| v.starts_with("127.0.0.1:") || v.starts_with("localhost:"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let owner = if req.method == "initialize" {
        let Ok(owner) = Journal::issue() else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        owner
    } else {
        let Some(owner) = headers
            .get("mcp-session-id")
            .and_then(|h| h.to_str().ok())
            .filter(|s| Journal::authorize(s).is_ok())
        else {
            return StatusCode::UNAUTHORIZED.into_response();
        };
        owner.to_owned()
    };
    let Some(resp) = rpc(engine, &owner, req).await else {
        return StatusCode::ACCEPTED.into_response();
    };
    let mut res = Json(resp).into_response();
    res.headers_mut()
        .insert("mcp-session-id", owner.parse().unwrap());
    res
}
