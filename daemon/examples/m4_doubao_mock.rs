//! Loopback test fixture. No native driver, generic MCP, voice or control routes.
//! The parent supplies synthetic trees and exact request allowlists over stdin.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};
use skyglide_daemon::{
    config::RuntimeConfig,
    engine::executor::SkyGlideEngine,
    mcp::{JsonRpcRequest, tasks},
    platform::mock::MockPlatformDriver,
};
use std::{path::PathBuf, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::RwLock,
    time::{Duration, sleep},
};

async fn synthetic(
    State(fixture): State<Arc<Value>>,
    headers: HeaderMap,
    Json(rpc): Json<JsonRpcRequest>,
) -> Response {
    let args = &rpc.params["arguments"];
    // Only fixed categories. Never log headers, client identity or request bodies.
    let mut label = match rpc.method.as_str() {
        "initialize" if rpc.id.is_some() => "initialize",
        "notifications/initialized" => "initialized",
        "tools/list" if rpc.id.is_some() => "list",
        _ => "protocol",
    };
    if rpc.method == "tools/call" {
        label = match rpc.params["name"].as_str() {
            Some("skyglide_task") if fixture["allowed"].as_array().unwrap().contains(args) => {
                args["request_id"].as_str().unwrap()
            }
            Some("skyglide_observe") if args == &json!({"windowId":5002}) => "observe",
            Some("skyglide_status")
                if args.as_object().is_some_and(|fields| fields.len() == 1)
                    && args["task_id"].as_str().is_some_and(|id| {
                        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
                    }) =>
            {
                "status"
            }
            // No continuation or mutation of ambiguous results in this round.
            _ => {
                println!(r#"{{"case":"denied","http":403,"actions":[],"windows":[]}}"#);
                return StatusCode::FORBIDDEN.into_response();
            }
        };
    }
    let label = label.to_owned();
    // One fresh synthetic page per call. The production journal, scoped to the
    // temporary HOME, retains receipts and rejects repeated submissions.
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    {
        let mut s = driver.state.write().await;
        s.windows.truncate(2);
        let w = &mut s.windows[1];
        assert_eq!(w.window.window_id, 5002);
        w.app.name = "Google Chrome".into();
        w.window.app_name = w.app.name.clone();
        w.app.bundle_id = Some("com.google.Chrome".into());
        w.window.url = Some("https://www.douyin.com/user/self".into());
        w.root = serde_json::from_value(fixture["home"].clone()).unwrap();
    }
    let d = driver.clone();
    let advance = async move {
        while d.recorded_actions().await.is_empty() {
            sleep(Duration::from_millis(1)).await;
        }
        let mut state = d.state.write().await;
        let w = &mut state.windows[1];
        w.window.url = Some(format!(
            "https://www.douyin.com/user/self?modal_id={}",
            fixture["actual"].as_str().unwrap()
        ));
        w.root = serde_json::from_value(fixture["panel"].clone()).unwrap();
        drop(state);
        std::future::pending::<()>().await
    };
    let mut cfg = RuntimeConfig::default();
    cfg.planner.auto_prewarm = false;
    let engine = Arc::new(SkyGlideEngine::new(
        driver.clone(),
        Arc::new(RwLock::new(cfg)),
    ));
    let response = tokio::select! {
        r = tasks::http(State(engine), headers, Json(rpc)) => r,
        _ = advance => unreachable!(),
    };
    let s = driver.state.read().await;
    let actions: Vec<_> = s.actions.iter().map(|a| (&a.kind, &a.target)).collect();
    println!(
        "{}",
        json!({"case":label,"http":response.status().as_u16(),"actions":actions,"windows":s.navigation_windows,
        "unchanged":s.cursor==(200.,200.) && s.clipboard.is_empty() && s.windows[0].window.is_focused})
    );
    response
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    assert!(tasks::enabled());
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert_eq!(
        PathBuf::from(std::env::var_os("SKYGLIDE_TASK_DIR").unwrap()),
        home.join("journal")
    );
    assert!(!home.join("journal").exists());
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let data: Value = serde_json::from_str(&input.next_line().await.unwrap().unwrap()).unwrap();
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // No socket, file arguments, general CLI dispatch or device driver.
        assert_eq!(args[0], "draft");
        let inv = skyglide_daemon::cli::parse_short_draft(&args[1..]).unwrap();
        assert_eq!(inv["request"]["mode"], "background");
        let fixture = Arc::new(data);
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:0".parse().unwrap());
        for (id, method, params) in [
            (1, "initialize", json!({})),
            (
                2,
                "tools/call",
                json!({"name":inv["tool"],"arguments":inv["request"]}),
            ),
        ] {
            let req = JsonRpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(id)),
                method: method.into(),
                params,
            };
            let res = synthetic(State(fixture.clone()), headers.clone(), Json(req)).await;
            assert_eq!(res.status(), StatusCode::OK);
            if id == 1 {
                headers.insert("mcp-session-id", res.headers()["mcp-session-id"].clone());
            } else {
                let buf = axum::body::to_bytes(res.into_body(), 65536).await.unwrap();
                let reply: Value = serde_json::from_slice(&buf).unwrap();
                assert_eq!(reply["result"]["isError"], false);
                println!("{}", reply["result"]["structuredContent"]);
            }
        }
        return;
    }
    let app = Router::new()
        .route("/mcp/tasks", post(synthetic))
        .layer(DefaultBodyLimit::max(16384))
        .with_state(Arc::new(data));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    println!("{}", socket.local_addr().unwrap());
    tokio::select! {
        result = axum::serve(socket, app).into_future() => result.unwrap(),
        _ = input.next_line() => (),
        _ = sleep(Duration::from_secs(600)) => (),
    }
}
