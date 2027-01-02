use skyglide_daemon::config::RuntimeConfig;
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::executor::SkyGlideEngine;
use skyglide_daemon::mcp::run_stdio_server;
use skyglide_daemon::platform::PlatformDriver;
use skyglide_daemon::platform::macos_ax::MacOsPlatformDriver;
use skyglide_daemon::platform::mock::MockPlatformDriver;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    entry(
        std::env::args().collect(),
        MacOsPlatformDriver::accessibility_trusted,
        run,
    )
}

// Keep the diagnostic outside Tokio, CLI forwarding and all service setup.
fn entry(
    args: Vec<String>,
    check_ax: impl FnOnce() -> bool,
    normal: impl FnOnce(Vec<String>) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    const FLAG: &str = "--p0-check-ax";
    if args
        .iter()
        .skip(1)
        .any(|arg| arg == FLAG || arg.starts_with("--p0-check-ax="))
    {
        anyhow::ensure!(
            args.len() == 2 && args[1] == FLAG,
            "{FLAG} must be used alone"
        );
        anyhow::ensure!(cfg!(debug_assertions), "{FLAG} requires a debug build");
        println!("{{\"accessibilityTrusted\":{}}}", check_ax());
        return Ok(());
    }
    #[cfg(unix)]
    if args.get(1).is_some_and(|s| s == "--shared-service") {
        anyhow::ensure!(args.len() == 2, "shared service takes no other flags");
        // Keep the same main-thread AX admission contract as isolated stdio.
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(skyglide_daemon::engine::shared::start());
    }
    normal(args)
}

#[tokio::main]
async fn run(args: Vec<String>) -> anyhow::Result<()> {
    if args
        .iter()
        .skip(1)
        .any(|a| a.starts_with("--p0-doubao-stdio") || a.starts_with("--p0-panel-stdio"))
    {
        #[cfg(debug_assertions)]
        return skyglide_daemon::engine::p0_stdio::start(&args).await;
        #[cfg(not(debug_assertions))]
        anyhow::bail!("P0 stdio requires a debug build");
    }
    #[cfg(unix)]
    if args.get(1).is_some_and(|s| s.starts_with("--shared")) {
        use skyglide_daemon::engine::shared;
        return match args.as_slice() {
            [_, flag, name] if flag == "--shared-mcp" => shared::stdio(name).await,
            [_, flag, name, scope] if flag == "--shared-grant" => shared::provision(name, scope),
            _ => anyhow::bail!("invalid shared service arguments"),
        };
    }
    // The managed copy cannot accidentally start a legacy TCP server or
    // silently route an unqualified CLI call to an old plug-in.
    if std::env::current_exe()?
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n == ".skyglide-service")
    {
        anyhow::ensure!(
            args.get(1).is_some_and(|x| x == "cli") && args.get(2).is_some_and(|x| x == "--shared"),
            "use cli --shared CLIENT or --shared-mcp CLIENT"
        );
    }
    if let Some(cli_args) = skyglide_daemon::cli::cli_args_from_argv(&args) {
        let code = skyglide_daemon::cli::run_cli(&cli_args).await;
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }

    let stdio_mode = args.iter().any(|a| a == "--stdio");
    let tasks_only = args.iter().any(|a| a == "--tasks-only");
    if tasks_only && !skyglide_daemon::mcp::tasks::enabled() {
        anyhow::bail!("tasks-only requires SKYGLIDE_TASKS=1")
    }
    let mock_mode = args.iter().any(|a| a == "--mock");

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("skyglide-daemon {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let mut cfg = RuntimeConfig::from_env();
    // Allow optional --port <PORT> CLI override (never accept secrets via argv!)
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--port"
            && let Some(p) = args.get(i + 1)
            && let Ok(parsed) = p.parse::<u16>()
        {
            cfg.port = parsed;
            i += 2;
            continue;
        }
        i += 1;
    }

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    let shared_cfg = Arc::new(RwLock::new(cfg));

    let driver: Arc<dyn PlatformDriver> = if mock_mode {
        Arc::new(MockPlatformDriver::with_demo_desktop())
    } else {
        Arc::new(MacOsPlatformDriver::new())
    };

    let engine = Arc::new(SkyGlideEngine::new(driver, shared_cfg));
    if tasks_only {
        if stdio_mode {
            return run_stdio_server(engine).await;
        }
        if !addr.ip().is_loopback() {
            anyhow::bail!("local tasks require loopback")
        }
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let app = axum::Router::new()
            .route(
                "/mcp/tasks",
                axum::routing::post(skyglide_daemon::mcp::tasks::http),
            )
            .with_state(engine);
        axum::serve(listener, app).await?;
        return Ok(());
    }

    if stdio_mode {
        // Discover Orca/CLI accounts & pre-warm persistent Antigravity CLI session in background
        {
            let boot_engine = Arc::clone(&engine);
            tokio::spawn(async move {
                boot_engine.bootstrap().await;
            });
        }
        tracing::info!("skyglide-daemon starting in stdio MCP mode");
        let res = run_stdio_server(Arc::clone(&engine)).await;
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(1000), engine.shutdown()).await;
        return res;
    }

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(err) => {
            let reason = if err.kind() == std::io::ErrorKind::AddrInUse {
                "Address already in use".to_string()
            } else {
                err.to_string()
            };
            eprintln!("Failed to bind {addr}: {reason}");
            std::process::exit(1);
        }
    };

    // Discover Orca/CLI accounts & pre-warm persistent Antigravity CLI session in background
    // so `/health` answers immediately while warmup overlaps daemon startup!
    {
        let boot_engine = Arc::clone(&engine);
        tokio::spawn(async move {
            boot_engine.bootstrap().await;
        });
    }

    install_signal_handlers(Arc::clone(&engine));
    if should_watch_parent() {
        spawn_parent_death_watchdog(Arc::clone(&engine));
    }

    let app = build_router(Arc::clone(&engine));
    tracing::info!(%addr, "skyglide-daemon listening (MCP at /mcp, control API at /health /status /config /accounts /planner/warm /stop /history /events)");

    let shutdown_token = engine.shutdown_token();
    let server_shutdown = shutdown_token.clone();
    let mut serve_task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(server_shutdown.cancelled_owned())
            .await
    });

    let mut server_finished = false;
    tokio::select! {
        _ = shutdown_token.cancelled() => {
            tracing::info!("skyglide-daemon shutting down gracefully");
        }
        res = &mut serve_task => {
            server_finished = true;
            match res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::error!(error = %err, "HTTP server exited unexpectedly");
                }
                Err(join_err) => {
                    tracing::error!(error = %join_err, "HTTP server task join error");
                }
            }
        }
    }

    if !server_finished {
        match tokio::time::timeout(std::time::Duration::from_millis(800), &mut serve_task).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(err))) => {
                tracing::warn!(error = %err, "HTTP server exited with error during shutdown");
            }
            Ok(Err(join_err)) => {
                tracing::warn!(error = %join_err, "HTTP server task join error during shutdown");
            }
            Err(_) => {
                tracing::warn!("HTTP server drain exceeded 800ms; aborting remaining connections");
                serve_task.abort();
            }
        }
    }

    let _ = tokio::time::timeout(std::time::Duration::from_millis(1000), engine.shutdown()).await;
    Ok(())
}

fn should_watch_parent() -> bool {
    matches!(
        std::env::var("SKYGLIDE_WATCH_PARENT")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("1") | Some("true") | Some("TRUE") | Some("yes") | Some("YES")
    )
}

#[cfg(unix)]
fn parse_parent_pid() -> Option<i32> {
    std::env::var("SKYGLIDE_PARENT_PID")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|&pid| pid > 1)
}

#[cfg(unix)]
fn is_parent_dead(expected_ppid: Option<i32>) -> bool {
    unsafe extern "C" {
        fn getppid() -> i32;
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // ESRCH is 3 on macOS (Darwin) and Linux
    const ESRCH: i32 = 3;

    let current_ppid = unsafe { getppid() };
    if current_ppid <= 1 {
        return true;
    }
    if let Some(ppid) = expected_ppid {
        let res = unsafe { kill(ppid, 0) };
        if res == -1 {
            let errno = std::io::Error::last_os_error().raw_os_error();
            if errno == Some(ESRCH) {
                return true;
            }
        }
    }
    false
}

fn spawn_parent_death_watchdog(engine: Arc<SkyGlideEngine>) {
    let stdin_engine = Arc::clone(&engine);
    let _ = std::thread::Builder::new()
        .name("skyglide-parent-stdin".to_string())
        .spawn(move || {
            use std::io::Read;
            let mut stdin = std::io::stdin().lock();
            let mut buf = [0u8; 64];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            if !stdin_engine.shutdown_token().is_cancelled() {
                tracing::info!("parent stdin pipe closed (EOF); triggering daemon shutdown");
                stdin_engine.request_shutdown();
            }
        });

    #[cfg(unix)]
    {
        let ppid_engine = Arc::clone(&engine);
        let ppid_shutdown = ppid_engine.shutdown_token();
        let expected_ppid = parse_parent_pid();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            interval.tick().await;
            loop {
                tokio::select! {
                    _ = ppid_shutdown.cancelled() => break,
                    _ = interval.tick() => {
                        if is_parent_dead(expected_ppid) {
                            tracing::info!(
                                expected_ppid = ?expected_ppid,
                                "parent process exited; triggering daemon shutdown"
                            );
                            ppid_engine.request_shutdown();
                            break;
                        }
                    }
                }
            }
        });
    }
}

fn install_signal_handlers(engine: Arc<SkyGlideEngine>) {
    tokio::spawn(async move {
        let ctrl_c = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        #[cfg(unix)]
        let terminate = async {
            if let Ok(mut sig) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            {
                sig.recv().await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        #[cfg(not(unix))]
        let terminate = std::future::pending::<()>();

        let shutdown = engine.shutdown_token();
        tokio::select! {
            _ = shutdown.cancelled() => return,
            _ = ctrl_c => {},
            _ = terminate => {},
        }
        engine.request_shutdown();
    });
}

#[cfg(test)]
mod tests {
    use super::entry;

    fn argv(flags: &[&str]) -> Vec<String> {
        std::iter::once("skyglide-daemon")
            .chain(flags.iter().copied())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    #[cfg(debug_assertions)]
    fn ax_true_and_false_exit_before_runtime_or_service_start() {
        for trusted in [false, true] {
            let mut calls = 0;
            entry(
                argv(&["--p0-check-ax"]),
                || {
                    assert!(tokio::runtime::Handle::try_current().is_err());
                    calls += 1;
                    trusted
                },
                |_| panic!("unexpected normal startup"),
            )
            .unwrap();
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn mixed_preflight_neither_checks_nor_starts() {
        for flags in [
            &["--p0-check-ax", "--stdio"][..],
            &["--mock", "--p0-check-ax"],
            &["--port", "0", "--p0-check-ax"],
            &["cli", "--p0-check-ax"],
            &["--p0-check-ax=true"],
        ] {
            assert!(
                entry(
                    argv(flags),
                    || panic!("unexpected check"),
                    |_| panic!("unexpected startup")
                )
                .is_err()
            );
        }
    }

    #[test]
    fn ordinary_args_are_forwarded_unchanged_without_preflight() {
        for flags in [
            &[][..],
            &["cli", "status"],
            &["--version"],
            &["--stdio"],
            &["--tasks-only", "--mock", "--stdio"],
            &["--port", "12345"],
        ] {
            let mut started = false;
            entry(
                argv(flags),
                || panic!("unexpected check"),
                |args| {
                    assert_eq!(args, argv(flags));
                    started = true;
                    Ok(())
                },
            )
            .unwrap();
            assert!(started);
        }
    }
}
