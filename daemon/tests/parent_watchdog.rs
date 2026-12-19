use std::net::TcpListener;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::Command;

fn pick_ephemeral_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    port
}

async fn wait_for_health(port: u16, timeout: Duration) -> serde_json::Value {
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/health");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(resp) = client
            .get(&url)
            .timeout(Duration::from_millis(300))
            .send()
            .await
            && resp.status().is_success()
            && let Ok(val) = resp.json::<serde_json::Value>().await
        {
            return val;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("skyglide-daemon did not answer /health on port {port} within {timeout:?}");
}

#[tokio::test]
async fn daemon_exits_and_frees_port_when_parent_closes_stdin() {
    let port = pick_ephemeral_port();
    let bin = env!("CARGO_BIN_EXE_skyglide-daemon");

    let mut child = Command::new(bin)
        .args(["--mock", "--port", &port.to_string()])
        .env("SKYGLIDE_WATCH_PARENT", "1")
        .env("SKYGLIDE_PARENT_PID", std::process::id().to_string())
        .env("SKYGLIDE_CONTROL_TOKEN", "watchdog-test-token")
        .env("SKYGLIDE_AUTO_PREWARM", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn skyglide-daemon");

    let stdin = child.stdin.take().expect("piped stdin");

    let health = wait_for_health(port, Duration::from_secs(5)).await;
    assert_eq!(health["ok"], true);
    assert_eq!(health["service"], "skyglide-daemon");
    assert_eq!(health["pid"].as_u64(), child.id().map(u64::from));

    // Confirm port is actively held before closing stdin
    assert!(
        TcpListener::bind(("127.0.0.1", port)).is_err(),
        "port {port} should be bound by daemon"
    );

    // Also open an active /events SSE connection to verify graceful shutdown doesn't hang on SSE!
    let sse_client = reqwest::Client::new();
    let sse_resp = sse_client
        .get(format!("http://127.0.0.1:{port}/events"))
        .header("Authorization", "Bearer watchdog-test-token")
        .send()
        .await
        .expect("connect /events SSE");
    assert!(sse_resp.status().is_success());

    // Simulate parent worker exit / crash by closing stdin pipe
    let t0 = Instant::now();
    drop(stdin);

    let status = tokio::time::timeout(Duration::from_millis(1500), child.wait())
        .await
        .expect("daemon must exit within 1.5s after stdin EOF")
        .expect("wait on child");
    let elapsed = t0.elapsed();

    assert!(
        status.success(),
        "daemon should exit cleanly (code 0), got {status:?} in {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(1500),
        "daemon shutdown took too long: {elapsed:?}"
    );

    // Drop the SSE handle and verify port is immediately reusable
    drop(sse_resp);
    let rebound = TcpListener::bind(("127.0.0.1", port))
        .expect("port must be immediately free after daemon exits");
    drop(rebound);
}

#[tokio::test]
async fn daemon_standalone_survives_stdin_eof_when_watchdog_off() {
    let port = pick_ephemeral_port();
    let bin = env!("CARGO_BIN_EXE_skyglide-daemon");

    let mut child = Command::new(bin)
        .args(["--mock", "--port", &port.to_string()])
        .env_remove("SKYGLIDE_WATCH_PARENT")
        .env_remove("SKYGLIDE_PARENT_PID")
        .env("SKYGLIDE_AUTO_PREWARM", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn standalone skyglide-daemon");

    let health = wait_for_health(port, Duration::from_secs(5)).await;
    assert_eq!(health["service"], "skyglide-daemon");

    // Standalone daemon (stdin=/dev/null, SKYGLIDE_WATCH_PARENT unset) must stay alive
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "standalone daemon should not exit when SKYGLIDE_WATCH_PARENT is unset"
    );

    let _ = child.start_kill();
    let _ = child.wait().await;
}

#[tokio::test]
async fn daemon_reports_clear_bind_error_when_port_occupied() {
    let holder = TcpListener::bind("127.0.0.1:0").expect("bind holder");
    let port = holder.local_addr().expect("holder addr").port();
    let bin = env!("CARGO_BIN_EXE_skyglide-daemon");

    let output = Command::new(bin)
        .args(["--mock", "--port", &port.to_string()])
        .env("SKYGLIDE_AUTO_PREWARM", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .expect("run skyglide-daemon against occupied port");

    drop(holder);

    assert!(
        !output.status.success(),
        "daemon must exit non-zero when port is occupied"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = format!("Failed to bind 127.0.0.1:{port}: Address already in use");
    assert!(
        stderr.contains(&expected),
        "expected stderr to contain `{expected}`, got:\n{stderr}"
    );
}
