//! Private loopback, one synthetic desktop per process. No bootstrap or real driver.
use serde_json::{Value, json};
use skyglide_daemon::{
    config::RuntimeConfig,
    control::build_router,
    engine::executor::SkyGlideEngine,
    platform::{AxNode, PlatformDriver, mock::MockPlatformDriver},
};
use std::sync::Arc;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::RwLock,
    time::{Duration, sleep},
};

fn scale(n: &mut AxNode) {
    if let Some(r) = &mut n.bounds {
        r.x *= 1.125;
        r.y *= 1.125;
        r.width *= 1.125;
        r.height *= 1.125;
    }
    for c in &mut n.children {
        scale(c);
    }
}
#[tokio::main(worker_threads = 2)]
async fn main() {
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let data: Value = serde_json::from_str(&input.next_line().await.unwrap().unwrap()).unwrap();
    let kind = data["kind"].as_str().unwrap().to_string();
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    {
        let mut s = driver.state.write().await;
        s.windows.truncate(2);
        s.deny_accessibility = kind == "denied";
        s.simulated_memory_pressure = kind == "pressure";
        s.fail_reads_after_action = kind == "read_failure";
        let w = &mut s.windows[1];
        w.root = serde_json::from_value(data["home"].clone()).unwrap();
        w.app.name = "Google Chrome".into();
        w.window.app_name = w.app.name.clone();
        w.app.bundle_id = Some("com.google.Chrome".into());
        w.window.url = Some("https://www.douyin.com/user/self".into());
        if kind == "scaled" {
            scale(&mut w.root);
            w.window.bounds = w.root.children[0].bounds.unwrap();
        }
        let mut twin = w.clone();
        twin.window.window_id = 9002;
        if kind == "other_pid" {
            twin.window.pid = 3002;
            twin.app.pid = 3002;
        }
        twin.root.children.clear();
        s.windows.insert(1, twin);
    }
    let d = driver.clone();
    let handle = tokio::spawn(async move {
        for step in 1..=2 {
            while d.recorded_actions().await.len() < step {
                sleep(Duration::from_millis(1)).await;
            }
            if kind == "no_change" || (kind == "old_panel" && step == 2) {
                return;
            }
            if kind == "delayed" {
                sleep(Duration::from_millis(95)).await;
            }
            let mut s = d.state.write().await;
            if kind == "takeover" {
                s.windows[0].app.is_active = false;
                s.windows[1].app.is_active = true;
                s.windows[1].window.is_focused = true;
            }
            let w = &mut s.windows[2];
            let tree: AxNode =
                serde_json::from_value(data[if step == 1 { "detail" } else { "panel" }].clone())
                    .unwrap();
            w.root = tree;
            w.window.url = Some(format!(
                "https://www.douyin.com/user/self?modal_id={}",
                data["actual"].as_str().unwrap()
            ));
        }
    });
    let mut cfg = RuntimeConfig::default();
    cfg.planner.auto_prewarm = false;
    let engine = Arc::new(SkyGlideEngine::new(
        driver.clone(),
        Arc::new(RwLock::new(cfg)),
    ));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    println!("{}", socket.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(socket, build_router(engine)).await.unwrap() });
    let _ = input.next_line().await;
    handle.abort();
    let actions: Vec<_> = driver
        .recorded_actions()
        .await
        .into_iter()
        .map(|a| a.target)
        .collect();
    let foreground = driver.frontmost_pid().await;
    let s = driver.state.read().await;
    println!(
        "{}",
        json!({"actions":actions,"foreground":foreground,"wrong_window":s.navigation_windows.iter().any(|&id|id!=5002),"navigation_windows":s.navigation_windows,"cursor":s.cursor})
    );
}
