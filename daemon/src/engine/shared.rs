//! Per-user service. Only authenticated MCP is mounted on a private Unix socket.
//! In particular the legacy HTTP control router, account bootstrap and parent
//! watchdog are never installed here.
use super::{
    executor::SkyGlideEngine,
    frame_cache::parse_frame_node_ref,
    journal::{self, Journal},
};
use crate::{
    config::RuntimeConfig,
    mcp::{self, JsonRpcRequest, JsonRpcResponse},
    platform::macos_ax::MacOsPlatformDriver,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt},
    net::UnixListener,
    sync::RwLock,
};

const URL: &str = "http://localhost/mcp";
fn root() -> Result<PathBuf> {
    let path =
        PathBuf::from(std::env::var_os("HOME").context("HOME required")?).join(".skyglide-service");
    let meta = fs::symlink_metadata(&path)?;
    // SAFETY: getuid has no arguments and no side effects.
    ensure!(
        path.is_absolute()
            && meta.is_dir()
            && meta.uid() == unsafe { getuid() }
            && meta.mode() & 0o077 == 0,
        "unsafe service directory"
    );
    Ok(path)
}
unsafe extern "C" {
    fn getuid() -> u32;
}
fn client_path(name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && name.len() <= 32
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
        "invalid client name"
    );
    Ok(root()?.join(format!("client-{name}.json")))
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    owner: String,
    scope: String,
}
fn grant(name: &str) -> Result<Grant> {
    let p = client_path(name)?;
    let m = fs::symlink_metadata(&p)?;
    ensure!(
        m.is_file() && m.nlink() == 1 && m.uid() == unsafe { getuid() } && m.mode() & 0o077 == 0,
        "unsafe grant"
    );
    let g: Grant = serde_json::from_slice(&fs::read(p)?)?;
    ensure!(
        uuid::Uuid::parse_str(&g.owner).is_ok()
            && matches!(
                g.scope.as_str(),
                "tasks" | "background" | "interactive" | "console"
            ),
        "invalid grant"
    );
    Ok(g)
}
pub fn provision(name: &str, scope: &str) -> Result<()> {
    ensure!(
        matches!(scope, "tasks" | "background" | "interactive" | "console"),
        "invalid scope"
    );
    let path = client_path(name)?;
    journal::use_service_dir(root()?.join("tasks"))?;
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    let g = Grant {
        owner: Journal::issue()?,
        scope: scope.to_string(),
    };
    f.write_all(&serde_json::to_vec(&g)?)?;
    f.sync_all()?;
    Ok(())
}
struct Service {
    engine: Arc<SkyGlideEngine>,
    instance: String,
    mock: bool,
    console: std::sync::Mutex<Option<(uuid::Uuid, std::time::Instant)>>,
    #[cfg(debug_assertions)]
    focus_checked: std::sync::OnceLock<()>,
}
async fn legacy_listener() -> bool {
    // Probe ownership only. Never send a request to, or stop, another daemon.
    for port in [17420, 17441] {
        match tokio::time::timeout(
            Duration::from_millis(100),
            tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)),
        )
        .await
        {
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {}
            _ => return true,
        }
    }
    false
}
fn error(id: Value, message: &str) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(mcp::JsonRpcError {
            code: -32602,
            message: message.to_string(),
        }),
    }
}
fn envelope(id: Value, v: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(
            json!({"structuredContent":v,"content":[{"type":"text","text":v.to_string()}],"isError":false}),
        ),
        error: None,
    }
}
async fn handle(
    State(s): State<Arc<Service>>,
    h: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    if h.contains_key("origin")
        || h.get_all("authorization").iter().count() != 1
        || h.get_all("x-skyglide-client").iter().count() != 1
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let name = h["x-skyglide-client"].to_str().unwrap_or_default();
    let Ok(g) = grant(name) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if g.scope == "console" || h["authorization"] != format!("Bearer {}", g.owner) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(id) = req.id.clone() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let _activity = Activity::begin();
    let answer = match dispatch(&s, name, &g, req, id.clone()).await {
        Ok(v) => v,
        Err(e) => error(id, &e),
    };
    Json(answer).into_response()
}
async fn dispatch(
    s: &Service,
    name: &str,
    g: &Grant,
    req: JsonRpcRequest,
    id: Value,
) -> Result<JsonRpcResponse, String> {
    if req.jsonrpc.as_deref() != Some("2.0") {
        return Err("invalid_rpc".into());
    }
    if req.method == "tools/call" {
        let tool = req.params["name"].as_str().ok_or("missing_tool")?;
        let args = &req.params["arguments"];
        let busy = !s.mock && legacy_listener().await;
        let enabled = s.mock || root().is_ok_and(|r| r.join("active").is_file());

        let trusted = s.mock || MacOsPlatformDriver::accessibility_trusted();
        #[cfg(debug_assertions)]
        if tool == "skyglide"
            && g.scope == "interactive"
            && !s.mock
            && let Some(session) = args["session"]
                .as_str()
                .filter(|s| s.starts_with("m4-panel-") && s.len() > 10 && s.len() < 128)
            && args
                == &json!({"op":"status","mode":"background","session":session,"checkFocus":true})
        {
            s.focus_checked.set(()).map_err(|_| "already_checked")?;
            if !trusted {
                return Err("ax_denied".into());
            }
            super::p0_stdio::panel_focus_only(&s.engine, session).await?;
            return Ok(envelope(
                id,
                json!({"instance":s.instance,"focusConfirmed":true,"mode":"background"}),
            ));
        }
        if tool == "skyglide" && args == &json!({"op":"status"}) {
            return Ok(envelope(
                id,
                json!({"service":"skyglide-shared","instance":s.instance,"client":name,"scope":g.scope,
                "version":env!("CARGO_PKG_VERSION"),"transport":"unix","mode":"background","legacyListener":busy,"enabled":enabled,"acceptingActions":enabled && !busy && trusted,
                "mock":s.mock,"accessibilityTrusted":trusted}),
            ));
        }
        if !enabled && !matches!(tool, "skyglide_status" | "skyglide_cancel") {
            return Err("service_standby".into());
        }
        if busy && !matches!(tool, "skyglide_status" | "skyglide_cancel") {
            return Err("legacy_daemon_active".into());
        }
        if !trusted && !matches!(tool, "skyglide_status" | "skyglide_cancel") {
            return Err("ax_denied".into());
        }
        if tool == "skyglide" {
            return operation(s, g, args.clone(), id).await;
        }
    }
    let mut r = mcp::tasks::rpc(s.engine.clone(), &g.owner, req)
        .await
        .ok_or("missing_response")?;
    if let Some(result) = r.result.as_mut() {
        if let Some(tools) = result.get_mut("tools").and_then(Value::as_array_mut) {
            let ops = if g.scope == "tasks" {
                json!(["status"])
            } else {
                json!(["status", "observe", "act"])
            };
            let modes = if g.scope == "interactive" {
                json!(["background", "drive"])
            } else {
                json!(["background"])
            };
            tools.push(json!({"name":"skyglide","description":"Local service status. If authorized: observe a bound window, then act only with click frame:<id>:#N and stable request_id. Default background. Drive requires explicit user request.",
                "inputSchema":{"type":"object","required":["op"],"additionalProperties":false,"properties":{
                    "op":{"enum":ops},"mode":{"enum":modes},"app":{"type":"string"},"pid":{"type":"integer","minimum":1},
                    "windowId":{"type":"integer","minimum":1},"session":{"type":"string"},"query":{"type":"string"},
                    "maxNodes":{"type":"integer"},"plan":{"type":"string"},"request_id":{"type":"string"}}}}))
        }
        #[cfg(debug_assertions)]
        if g.scope == "interactive" && result.get("tools").is_some() {
            result["tools"][5]["inputSchema"]["properties"]["checkFocus"] = json!({"type":"boolean","description":"One-shot read-only synthetic panel readiness, background only"});
        }
        if result.get("serverInfo").is_some() {
            result["serverInfo"]["name"] = json!("skyglide-shared");
            result["instructions"] = json!(
                "Use a private session per conversation. Bind pid and windowId. Default background. Stop on failure or takeover. Never resend uncertain actions. Draft tools never send."
            );
        }
        result["_meta"] = json!({"instance":s.instance,"client":name});
    }
    Ok(r)
}
async fn operation(
    s: &Service,
    g: &Grant,
    mut a: Value,
    id: Value,
) -> Result<JsonRpcResponse, String> {
    let act = a["op"] == "act";
    if g.scope == "tasks" || (!act && a["op"] != "observe") {
        return Err("scope_denied".into());
    }
    let obj = a.as_object().ok_or("invalid_arguments")?;
    if obj.keys().any(|k| {
        !(matches!(
            k.as_str(),
            "op" | "app" | "pid" | "windowId" | "session" | "mode"
        ) || (act && matches!(k.as_str(), "plan" | "request_id"))
            || (!act && matches!(k.as_str(), "query" | "maxNodes")))
    }) {
        return Err("unsupported_field".into());
    }
    let drive = a["mode"] == "drive";
    if obj.contains_key("mode")
        && a["mode"] != "background"
        && !(drive && act && g.scope == "interactive")
    {
        return Err("mode_denied".into());
    }
    let pid = a["pid"]
        .as_i64()
        .and_then(|x| i32::try_from(x).ok())
        .filter(|x| *x > 0)
        .ok_or("pid_required")?;
    let wid = a["windowId"]
        .as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .filter(|x| *x > 0)
        .ok_or("window_required")?;
    let app = a["app"]
        .as_str()
        .filter(|x| !x.trim().is_empty())
        .ok_or("app_required")?
        .to_owned();
    if crate::platform::VirtualSurface::from_app_str(&app).is_some() {
        return Err("surface_denied".into());
    }
    let lane = a["session"]
        .as_str()
        .filter(|x| !x.trim().is_empty() && x.len() <= 128)
        .ok_or("session_required")?;
    let lane = journal::digest(&format!("{}:{}", g.owner, lane));
    a["session"] = json!(lane);
    if act {
        a["mode"] = json!(if drive { "drive" } else { "background" });
        let key = a
            .as_object_mut()
            .unwrap()
            .remove("request_id")
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|x| !x.trim().is_empty() && x.len() <= 128)
            .ok_or("request_id_required")?;
        let plan = a["plan"].as_str().ok_or("plan_required")?;
        let (fid, index) = plan
            .strip_prefix("click ")
            .and_then(parse_frame_node_ref)
            .ok_or("only_single_frame_click")?;
        if plan != format!("click frame:{fid}:#{index}") {
            return Err("only_single_frame_click".into());
        }
        {
            let mut cache = s.engine.frame_cache.write().await;
            let f = cache
                .get_latest_for_session_window(&lane, pid, wid)
                .filter(|f| f.frame_id == fid && f.app_name == app)
                .ok_or("unbound_frame")?;
            let n = f.find_node(index).ok_or("missing_node")?;
            if n.secure
                || n.is_ocr
                || !n.enabled
                || n.role != "AXButton"
                || n.label.is_empty()
                || !n.actions.iter().any(|x| x == "AXPress")
                || !n
                    .bounds
                    .is_some_and(|b| super::page::within(b, f.window_bounds))
                || f.nodes
                    .iter()
                    .filter(|x| x.role == n.role && x.label == n.label)
                    .count()
                    != 1
            {
                return Err("unsafe_or_ambiguous".into());
            }
            if !cache.claim(&lane, &fid, drive) {
                return Err("unbound_frame".into());
            }
        }
        if !journal::reserve_send(&format!("shared:{}:{key}", g.owner)).map_err(journal::ioerr)? {
            return Err("already_attempted_check_result".into());
        }
    } else {
        a.as_object_mut().unwrap().remove("mode");
    }
    let v = mcp::tools::dispatch_tool_call(&s.engine, a).await?;
    Ok(envelope(id, v))
}

/// One engine and one owner of the socket, even during manual restarts.
pub async fn serve(engine: Arc<SkyGlideEngine>) -> Result<()> {
    let base = root()?;
    journal::use_service_dir(base.join("tasks"))?;
    let lock = journal::private_file(&base.join("service.lock"))?;
    lock.try_lock().context("shared service already running")?;
    let path = base.join("rpc.sock");
    if let Ok(meta) = fs::symlink_metadata(&path) {
        ensure!(
            meta.file_type().is_socket(),
            "unexpected object at socket path"
        );
        fs::remove_file(&path)?;
    }
    let socket = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let mock = engine.driver.permissions().await.platform == "mock-macos";
    let state = Arc::new(Service {
        engine,
        instance: uuid::Uuid::new_v4().to_string(),
        mock,
        console: std::sync::Mutex::new(None),
        #[cfg(debug_assertions)]
        focus_checked: std::sync::OnceLock::new(),
    });
    let console = crate::control::console_routes(state.engine.clone())
        .route("/attach", post(|| async { StatusCode::NO_CONTENT }))
        .route("/detach", post(|| async { StatusCode::NO_CONTENT }))
        .route("/apps", post(console_apps).with_state(state.clone()))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            console_gate,
        ));
    let app = Router::new()
        .route("/mcp", post(handle))
        .layer(DefaultBodyLimit::max(65536))
        .with_state(state)
        .nest("/console", console);
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let result = axum::serve(socket, app)
        .with_graceful_shutdown(async move {
            term.recv().await;
        })
        .await;
    fs::remove_file(&path)?;
    drop(lock);
    Ok(result?)
}
pub async fn start() -> Result<()> {
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = crate::config::ExecutionMode::Background;
    cfg.planner.auto_prewarm = false;
    cfg.planner.enable_vision_fallback = false;
    serve(Arc::new(SkyGlideEngine::new(
        Arc::new(MacOsPlatformDriver::new()),
        Arc::new(RwLock::new(cfg)),
    )))
    .await
}
pub(crate) fn client(name: &str) -> Result<(reqwest::Client, String)> {
    let g = grant(name)?;
    let socket = root()?.join("rpc.sock");
    let meta = fs::symlink_metadata(&socket)?;
    ensure!(
        meta.file_type().is_socket()
            && meta.mode() & 0o077 == 0
            && meta.uid() == unsafe { getuid() },
        "unsafe socket"
    );
    let mut h = HeaderMap::new();
    let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", g.owner))?;
    auth.set_sensitive(true);
    h.insert("authorization", auth);
    h.insert("x-skyglide-client", name.parse()?);
    let c = reqwest::Client::builder()
        .unix_socket(socket)
        .no_proxy()
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::none())
        .default_headers(h)
        .timeout(Duration::from_secs(60))
        .build()?;
    Ok((c, g.owner))
}
/// A host owns this stateless adapter only. EOF cannot stop the service.
pub async fn stdio(name: &str) -> Result<()> {
    let mut input = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let mut output = tokio::io::stdout();
    while let Some(line) = input.next_line().await? {
        ensure!(line.len() <= 65536, "oversized request");
        let request: Value = serde_json::from_str(&line)?;
        if request.get("id").is_none() {
            continue;
        }
        let r = async {
            let (client, _) = client(name)?;
            let v = client
                .post(URL)
                .json(&request)
                .send()
                .await?
                .error_for_status()?
                .json::<Value>()
                .await?;
            Ok::<_, anyhow::Error>(v)
        }
        .await
        .unwrap_or_else(|_| {
            json!(error(
                request["id"].clone(),
                "service_unavailable_or_unknown_do_not_resend",
            ))
        });
        output.write_all(&serde_json::to_vec(&r)?).await?;
        output.write_all(b"\n").await?;
        output.flush().await?;
    }
    Ok(())
}

// Include detached draft jobs in the drain barrier. The lifecycle command
// removes the active flag BEFORE sampling the counter, and never kills jobs.
static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(crate) struct Activity;
impl Activity {
    pub(crate) fn begin() -> Self {
        ACTIVE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}
impl Drop for Activity {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn console_apps(State(s): State<Arc<Service>>) -> Response {
    match mcp::tools::dispatch_tool_call(&s.engine, json!({"op":"apps"})).await {
        Ok(v) => Json(v).into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
async fn console_gate(
    State(s): State<Arc<Service>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let auth = req.headers();
    let Ok(g) = grant("console") else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if g.scope != "console"
        || auth.contains_key("origin")
        || auth.get_all("authorization").iter().count() != 1
        || auth["authorization"] != format!("Bearer {}", g.owner)
        || auth.contains_key("x-skyglide-client")
        || auth.contains_key("x-skyglide-token")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = req.uri().path();
    let health = req.method() == axum::http::Method::GET && path == "/health";
    let session = auth
        .get("x-skyglide-console")
        .and_then(|x| x.to_str().ok())
        .and_then(|x| uuid::Uuid::parse_str(x).ok());
    // Start tracking before the first await to close the readiness/drain race.
    let _guard =
        (!health && !matches!(path, "/events" | "/attach" | "/detach")).then(Activity::begin);
    let ready = s.mock || real_ready().await;
    let lanes = s.engine.list_active_lanes().await;
    let voice = s.engine.voice_session_state().await;
    let approval = s.engine.pending_approval_info().await.is_some();
    let active = ACTIVE.load(std::sync::atomic::Ordering::SeqCst);
    let busy = active != 0 || !lanes.is_empty() || voice.open || approval;
    {
        let Ok(mut lease) = s.console.lock() else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let attached = lease.is_some_and(|(_, last)| last.elapsed() < Duration::from_secs(20));
        if health {
            return Json(
                json!({"service":"skyglide-shared","version":env!("CARGO_PKG_VERSION"),
                "instance":s.instance,"ready":ready,"busy":busy,"attached":attached,
                "inFlight":active,"lanes":lanes.len(),"voiceOpen":voice.open,"approval":approval}),
            )
            .into_response();
        }
        let Some(id) = session else {
            return StatusCode::FORBIDDEN.into_response();
        };
        if path == "/attach" {
            if !ready
                || busy
                || (attached && lease.is_none_or(|(owner, _)| owner != id))
                || auth
                    .get("x-skyglide-instance")
                    .is_none_or(|x| x != s.instance.as_str())
            {
                return StatusCode::CONFLICT.into_response();
            }
            *lease = Some((id, std::time::Instant::now()));
            return StatusCode::OK.into_response();
        }
        if !attached || lease.is_none_or(|(owner, _)| owner != id) {
            return StatusCode::CONFLICT.into_response();
        }
        if path == "/detach" {
            *lease = None;
            return StatusCode::OK.into_response();
        }
        *lease = Some((id, std::time::Instant::now()));
    }
    if !ready
        && !matches!(
            path,
            "/stop" | "/overlay/voice/close" | "/voice/stop" | "/voice/state"
        )
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    if path == "/voice/dispatch" {
        let Some(key) = auth
            .get("x-skyglide-request")
            .and_then(|h| h.to_str().ok())
            .filter(|v| uuid::Uuid::parse_str(v).is_ok())
        else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if !matches!(journal::reserve_send(&format!("console:{key}")), Ok(true)) {
            return StatusCode::CONFLICT.into_response();
        }
    }
    next.run(req).await
}
pub(crate) async fn real_ready() -> bool {
    root().is_ok_and(|p| p.join("active").is_file())
        && MacOsPlatformDriver::accessibility_trusted()
        && !legacy_listener().await
}
