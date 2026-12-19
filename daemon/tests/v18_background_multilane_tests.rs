use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use skyglide_daemon::cli::{DEFAULT_MCP_URL, parse_cli_args};
use skyglide_daemon::config::{ExecutionMode, PlannerProvider, RuntimeConfig};
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::executor::{
    ActParams, EngineEvent, LaunchParams, ObserveParams, SkyGlideEngine,
};
use skyglide_daemon::engine::frame_cache::MAX_CACHED_FRAMES;
use skyglide_daemon::engine::orca_bridge::{AgentHandoffRequest, OrcaBridge, OrcaBridgeConfig};
use skyglide_daemon::engine::realtime::execute_realtime_tool;
use skyglide_daemon::mcp::tools::dispatch_tool_call;
use skyglide_daemon::platform::mock::{MockPlatformDriver, MockWindowState};
use skyglide_daemon::platform::{
    AppInfo, AxNode, PlatformDriver, Rect, TargetSelector, WindowInfo,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tower::ServiceExt;

fn make_engine(
    driver: Arc<MockPlatformDriver>,
    default_mode: ExecutionMode,
    agent_default_mode: ExecutionMode,
) -> Arc<SkyGlideEngine> {
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = default_mode;
    cfg.safety.agent_default_mode = agent_default_mode;
    cfg.safety.interactive_approval = false;
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.planner.auto_prewarm = false;
    Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))))
}

#[tokio::test]
async fn v18_dual_track_defaults_mcp_background_vs_active_voice_drive() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    // Active Mode = Drive (Voice/Panel), Agent Mode = Background (MCP/CLI)
    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );
    let app = build_router(Arc::clone(&engine));

    // 1. Public config exposes both `defaultMode` and `agentDefaultMode`
    let cfg = engine.public_config().await;
    assert_eq!(cfg.default_mode, ExecutionMode::Drive);
    assert_eq!(cfg.agent_default_mode, ExecutionMode::Background);

    // 2. MCP call omitting `mode` resolves to `agentDefaultMode` ("background")
    let mcp_bg = dispatch_tool_call(
        &engine,
        json!({
            "op": "act",
            "app": "Notes",
            "plan": "wait 10",
            "session": "agent-1",
            "observeAfter": false
        }),
    )
    .await
    .unwrap();
    assert_eq!(mcp_bg["status"], "ok");
    assert_eq!(mcp_bg["mode"], "background");
    assert_eq!(mcp_bg["session"], "agent-1");
    assert_eq!(mcp_bg["focusPreserved"], true);

    // 3. Explicit `mode: "drive"` on MCP still overrides to `"drive"`
    let mcp_drive = dispatch_tool_call(
        &engine,
        json!({
            "op": "act",
            "app": "Acme Settings",
            "plan": "wait 10",
            "mode": "drive",
            "observeAfter": false
        }),
    )
    .await
    .unwrap();
    assert_eq!(mcp_drive["status"], "ok");
    assert_eq!(mcp_drive["mode"], "drive");

    // 4. Active Voice / Realtime tool omitting `mode` resolves to `defaultMode` ("drive")!
    let (ok, _summary, rt_res) = execute_realtime_tool(
        &engine,
        "skyglide_act",
        json!({
            "app": "Acme Settings",
            "plan": "wait 10",
            "observeAfter": false
        }),
    )
    .await;
    assert!(ok);
    assert_eq!(rt_res["mode"], "drive");

    // 5. POST /config can override `agentDefaultMode` cleanly
    let patch_req = Request::builder()
        .method("POST")
        .uri("/config")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "agentDefaultMode": "preview" }).to_string(),
        ))
        .unwrap();
    let patch_resp = app.clone().oneshot(patch_req).await.unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);
    let patched: Value = serde_json::from_slice(
        &axum::body::to_bytes(patch_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(patched["agentDefaultMode"], "preview");
    assert_eq!(patched["defaultMode"], "drive");
}

#[tokio::test]
async fn v18_multilane_parallel_across_windows_and_serialized_on_same_window() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );

    // Warm account discovery cache once (just like a booted daemon) so mid-flight `status()` is <1ms.
    let _ = engine.public_config().await;

    // 1. Spawn 3 concurrent background `act` tasks on 3 DISTINCT windows:
    //    (1001, 5001) Acme Settings, (1002, 5002) Notes, (1003, 5003) Inventory.
    //    Each sleeps 150ms -> total wall time MUST be < 300ms (proving true parallelism!).
    let t0 = Instant::now();
    let e1 = Arc::clone(&engine);
    let e2 = Arc::clone(&engine);
    let e3 = Arc::clone(&engine);
    let e_inspect = Arc::clone(&engine);

    let inspect_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(55)).await;
        let lanes_val = dispatch_tool_call(&e_inspect, json!({ "op": "lanes" }))
            .await
            .unwrap();
        let status = e_inspect.status().await;
        (lanes_val, status)
    });

    let (r1, r2, r3, inspect_res) = tokio::join!(
        e1.act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                window_id: Some(5001),
                ..TargetSelector::default()
            },
            session: Some("lane-a".to_string()),
            plan: vec!["wait 150".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        }),
        e2.act(ActParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                window_id: Some(5002),
                ..TargetSelector::default()
            },
            session: Some("lane-b".to_string()),
            plan: vec!["wait 150".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        }),
        e3.act(ActParams {
            selector: TargetSelector {
                app: Some("Inventory".to_string()),
                window_id: Some(5003),
                ..TargetSelector::default()
            },
            session: Some("lane-c".to_string()),
            plan: vec!["wait 150".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        }),
        inspect_task,
    );
    let (lanes_val, live_status) = inspect_res.unwrap();
    let parallel_elapsed = t0.elapsed();

    let r1 = r1.unwrap();
    let r2 = r2.unwrap();
    let r3 = r3.unwrap();
    assert_eq!(r1.status, "ok");
    assert_eq!(r2.status, "ok");
    assert_eq!(r3.status, "ok");
    assert_eq!(r1.focus_preserved, Some(true));
    assert_eq!(r2.focus_preserved, Some(true));
    assert_eq!(r3.focus_preserved, Some(true));
    assert!(
        parallel_elapsed < Duration::from_millis(300),
        "3 distinct background windows MUST run in parallel (<300ms), took {:?}",
        parallel_elapsed
    );

    // Mid-flight `op: "lanes"` and `GET /status` observed all 3 background lanes active!
    assert_eq!(lanes_val["activeBackgroundLanes"], 3);
    assert_eq!(live_status.active_background_lanes, 3);
    assert_eq!(live_status.active_lanes.len(), 3);

    // 2. Spawn 2 concurrent background `act` tasks on the EXACT SAME window (1001, 5001).
    //    Each sleeps 150ms -> per-window lock MUST serialize them (>= 280ms total!).
    let t1 = Instant::now();
    let (s1, s2) = tokio::join!(
        engine.act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                window_id: Some(5001),
                ..TargetSelector::default()
            },
            session: Some("same-win-1".to_string()),
            plan: vec!["wait 150".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        }),
        engine.act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                window_id: Some(5001),
                ..TargetSelector::default()
            },
            session: Some("same-win-2".to_string()),
            plan: vec!["wait 150".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        })
    );
    let serialized_elapsed = t1.elapsed();
    assert_eq!(s1.unwrap().status, "ok");
    assert_eq!(s2.unwrap().status, "ok");
    assert!(
        serialized_elapsed >= Duration::from_millis(280),
        "2 concurrent tasks on the SAME (pid, window_id) MUST serialize cleanly (>=280ms), took {:?}",
        serialized_elapsed
    );
}

#[tokio::test]
async fn v18_per_session_frame_cache_isolation_and_64_capacity() {
    assert_eq!(MAX_CACHED_FRAMES, 64);

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );

    // Lane A observes Acme Settings (initial state: Project Name = "Alpha")
    let a1 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            session: Some("lane-a".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(a1.session.as_deref(), Some("lane-a"));

    // Mutate Project Name -> "Beta"
    engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            session: Some("lane-mutator".to_string()),
            plan: vec!["fill \"Project Name\" \"Beta\"".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        })
        .await
        .unwrap();

    // Lane B observes Acme Settings for the FIRST time (sees "Beta")
    let b1 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            session: Some("lane-b".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(b1.session.as_deref(), Some("lane-b"));
    assert_ne!(a1.frame, b1.frame);

    // Lane B repeats with `since: "latest"` -> MUST be NO_CHANGE against `b1`!
    let b2 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            session: Some("lane-b".to_string()),
            since: Some("latest".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(b2.diff_mode, Some(true));
    assert_eq!(b2.baseline_frame.as_deref(), Some(b1.frame.as_str()));
    assert!(b2.compact_text.contains("NO_CHANGE"));

    // Lane A repeats with `since: "latest"` -> MUST diff against `a1` (NOT clobbered by Lane B!)
    // so Lane A sees the "Alpha" -> "Beta" change!
    let a2 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            session: Some("lane-a".to_string()),
            since: Some("latest".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(a2.baseline_frame.as_deref(), Some(a1.frame.as_str()));
    assert!(
        !a2.compact_text.contains("NO_CHANGE"),
        "lane-a baseline must NOT be clobbered by lane-b; got: {}",
        a2.compact_text
    );
    assert!(a2.compact_text.contains("Beta"));
}

#[tokio::test]
async fn v18_scoped_stop_cancels_only_target_session() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );

    let e_a = Arc::clone(&engine);
    let e_b = Arc::clone(&engine);
    let e_stop = Arc::clone(&engine);

    let task_a = tokio::spawn(async move {
        e_a.act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                window_id: Some(5001),
                ..TargetSelector::default()
            },
            session: Some("lane-a".to_string()),
            plan: vec!["wait 1000".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        })
        .await
        .unwrap()
    });

    let task_b = tokio::spawn(async move {
        e_b.act(ActParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                window_id: Some(5002),
                ..TargetSelector::default()
            },
            session: Some("lane-b".to_string()),
            plan: vec!["wait 220".to_string()],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        })
        .await
        .unwrap()
    });

    // Wait briefly for both lanes to register, then stop ONLY `lane-a`
    tokio::time::sleep(Duration::from_millis(60)).await;
    let stop_res = dispatch_tool_call(
        &e_stop,
        json!({
            "op": "stop",
            "session": "lane-a",
            "reason": "cancel only lane-a"
        }),
    )
    .await
    .unwrap();
    assert_eq!(stop_res["stopped"], true);
    assert_eq!(stop_res["session"], "lane-a");
    assert_eq!(stop_res["cancelledRunIds"].as_array().unwrap().len(), 1);

    let res_a = task_a.await.unwrap();
    let res_b = task_b.await.unwrap();
    assert_eq!(res_a.status, "aborted");
    assert_eq!(res_b.status, "ok");
}

#[tokio::test]
async fn v18_strict_no_foreground_guardrails_and_background_delivery_ladder() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    // Add Google Chrome window + a React-like AXLink wrapping AXStaticText to test ancestor click & newWindow
    {
        let mut st = driver.state.write().await;
        st.installed_apps.push((
            "Google Chrome".to_string(),
            "/Applications/Google Chrome.app".to_string(),
        ));
        st.windows.push(MockWindowState {
            app: AppInfo {
                pid: 2200,
                name: "Google Chrome".to_string(),
                bundle_id: Some("com.google.Chrome".to_string()),
                is_active: false,
            },
            window: WindowInfo {
                window_id: 7200,
                pid: 2200,
                app_name: "Google Chrome".to_string(),
                title: "Initial Tab".to_string(),
                bounds: Rect {
                    x: 100.0,
                    y: 60.0,
                    width: 1200.0,
                    height: 800.0,
                },
                is_on_screen: true,
                is_focused: false,
                url: Some("https://initial.example".to_string()),
                ..WindowInfo::default()
            },
            root: AxNode {
                path: "0".to_string(),
                role: "AXWindow".to_string(),
                title: Some("Initial Tab".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 100.0,
                    y: 60.0,
                    width: 1200.0,
                    height: 800.0,
                }),
                children: vec![AxNode {
                    path: "0.0".to_string(),
                    role: "AXLink".to_string(),
                    title: Some("Docs Link".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 200.0,
                        y: 160.0,
                        width: 140.0,
                        height: 30.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    children: vec![AxNode {
                        path: "0.0.0".to_string(),
                        role: "AXStaticText".to_string(),
                        value: Some("Open Docs".to_string()),
                        enabled: true,
                        bounds: Some(Rect {
                            x: 210.0,
                            y: 165.0,
                            width: 110.0,
                            height: 20.0,
                        }),
                        ..AxNode::default()
                    }],
                    ..AxNode::default()
                }],
                ..AxNode::default()
            },
            menu_bar: None,
        });
    }

    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );
    let mut events_rx = engine.subscribe_events();
    let initial_cursor = driver.cursor_position().await.unwrap();
    let initial_frontmost = driver.frontmost_pid().await;
    assert_eq!(initial_frontmost, Some(1001)); // Acme Settings is user's frontmost app

    // 1. Focus-stealing shortcuts (`cmd+l`, `cmd+shift+g`, `cmd+tab`, `cmd+space`) refused cleanly
    for (chord, expected_hint_sub) in [
        ("cmd+l", "open_url"),
        ("cmd+shift+g", "cmd+shift+g"),
        ("cmd+tab", "No-Foreground"),
        ("cmd+space", "Spotlight"),
    ] {
        let res = engine
            .act(ActParams {
                selector: TargetSelector {
                    app: Some("Google Chrome".to_string()),
                    window_id: Some(7200),
                    ..TargetSelector::default()
                },
                session: Some("guard-lane".to_string()),
                plan: vec![format!("shortcut \"{chord}\"")],
                mode: Some(ExecutionMode::Background),
                observe_after: Some(false),
                ..ActParams::default()
            })
            .await
            .unwrap();
        assert_eq!(
            res.status, "background_unavailable",
            "chord {chord} must be refused in background mode"
        );
        assert_eq!(res.background_unavailable, Some(true));
        assert_eq!(res.mode, ExecutionMode::Background);
        assert!(
            res.hint
                .as_deref()
                .is_some_and(|h| h.contains(expected_hint_sub)),
            "hint for {chord} should mention `{expected_hint_sub}`, got {:?}",
            res.hint
        );
    }

    // 2. Physical mouse movement MUST NOT trigger `yielded_to_human` in `background` mode!
    driver.simulate_human_mouse_move(950.0, 620.0).await;
    let after_mouse_cursor = driver.cursor_position().await.unwrap();
    assert_ne!(after_mouse_cursor, initial_cursor);

    let bg_click_and_scroll = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                window_id: Some(7200),
                ..TargetSelector::default()
            },
            session: Some("bg-worker".to_string()),
            plan: vec![
                "invoke \"Open Docs\"".to_string(),
                "scroll 500 500 0 -4".to_string(),
                "key \"return\"".to_string(),
            ],
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(bg_click_and_scroll.status, "ok");
    assert_eq!(bg_click_and_scroll.focus_preserved, Some(true));
    // Tier 1 ancestor press on AXStaticText -> walked up to AXLink (`0.0`)!
    assert_eq!(
        bg_click_and_scroll.steps[0].route.as_deref(),
        Some("background_ax")
    );
    assert!(
        bg_click_and_scroll.steps[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("ax_press_ancestor(0.0)")),
        "expected AXStaticText ancestor walk to AXLink 0.0, got {:?}",
        bg_click_and_scroll.steps[0].detail
    );
    // Scroll & key went via `background_pid_event` and NEVER moved physical cursor!
    assert_eq!(
        bg_click_and_scroll.steps[1].route.as_deref(),
        Some("background_pid_event")
    );
    assert_eq!(
        driver.cursor_position().await.unwrap(),
        after_mouse_cursor,
        "background scroll/click MUST NEVER warp user's physical cursor"
    );

    // 3. Background `launch` with `newWindow: true` opens a dedicated background window without activating!
    let bg_launch = engine
        .launch(LaunchParams {
            app: "Google Chrome".to_string(),
            url: Some("https://docs.example.org/v18".to_string()),
            session: Some("bg-chrome".to_string()),
            new_window: Some(true),
            mode: Some(ExecutionMode::Background),
            ..LaunchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(bg_launch.status, "ok");
    assert_eq!(bg_launch.dedicated_window, Some(true));
    assert_eq!(bg_launch.focus_preserved, Some(true));
    assert_eq!(bg_launch.launched_via, "background_new_window");
    assert_ne!(bg_launch.window_id, Some(7200));
    assert_eq!(
        bg_launch.window.as_ref().and_then(|w| w.url.as_deref()),
        Some("https://docs.example.org/v18")
    );
    // Frontmost app is STILL Acme Settings (pid 1001)!
    assert_eq!(driver.frontmost_pid().await, initial_frontmost);

    // 4. Verify ZERO foreground virtual pointer / ripple / HUD overlay events were emitted during background ops!
    let mut overlay_pointer_events = 0usize;
    while let Ok(ev) = events_rx.try_recv() {
        if let EngineEvent::OverlayHint { kind, .. } = ev
            && matches!(
                kind.as_str(),
                "pointer_move" | "click_ripple" | "hud_status" | "target_highlight"
            )
        {
            overlay_pointer_events += 1;
        }
    }
    assert_eq!(
        overlay_pointer_events, 0,
        "background mode MUST NEVER draw foreground pointer/ripple/HUD overlay"
    );
}

#[tokio::test]
async fn v18_cli_lanes_session_new_window_and_handoff_auto_lane() {
    // 1. CLI parsing for `lanes`, `--session`, `--new-window`, `--all`, `--window-id`
    let lanes_inv = parse_cli_args(&["lanes".to_string()], DEFAULT_MCP_URL).unwrap();
    assert_eq!(lanes_inv.tool_args.unwrap(), json!({ "op": "lanes" }));

    let launch_inv = parse_cli_args(
        &[
            "launch".to_string(),
            "Google Chrome".to_string(),
            "--url".to_string(),
            "https://example.com".to_string(),
            "--new-window".to_string(),
            "--session".to_string(),
            "lane-chrome".to_string(),
        ],
        DEFAULT_MCP_URL,
    )
    .unwrap();
    let la = launch_inv.tool_args.unwrap();
    assert_eq!(la["op"], "launch");
    assert_eq!(la["app"], "Google Chrome");
    assert_eq!(la["url"], "https://example.com");
    assert_eq!(la["newWindow"], true);
    assert_eq!(la["session"], "lane-chrome");

    let act_inv = parse_cli_args(
        &[
            "act".to_string(),
            "Notes".to_string(),
            "wait 50".to_string(),
            "--session=lane-notes".to_string(),
            "--window-id".to_string(),
            "5002".to_string(),
        ],
        DEFAULT_MCP_URL,
    )
    .unwrap();
    let aa = act_inv.tool_args.unwrap();
    assert_eq!(aa["op"], "act");
    assert_eq!(aa["session"], "lane-notes");
    assert_eq!(aa["windowId"], 5002);

    let stop_lane = parse_cli_args(
        &[
            "stop".to_string(),
            "--session".to_string(),
            "lane-notes".to_string(),
        ],
        DEFAULT_MCP_URL,
    )
    .unwrap();
    assert_eq!(stop_lane.tool_args.unwrap()["session"], "lane-notes");

    let stop_all =
        parse_cli_args(&["stop".to_string(), "--all".to_string()], DEFAULT_MCP_URL).unwrap();
    assert_eq!(stop_all.tool_args.unwrap()["all"], true);

    // 2. HTTP GET /lanes endpoint works cleanly
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = make_engine(
        Arc::clone(&driver),
        ExecutionMode::Drive,
        ExecutionMode::Background,
    );
    let app = build_router(Arc::clone(&engine));
    let req = Request::builder()
        .method("GET")
        .uri("/lanes")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["count"], 0);
    assert_eq!(body["activeBackgroundLanes"], 0);

    // 3. Handoff prompt auto-assigns a unique `handoff-<id>` background lane!
    let tmp_dir = std::env::temp_dir().join(format!("skyglide-v18-handoff-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let captured_prompt_file = tmp_dir.join("captured_prompt.txt");
    let fake_orca = tmp_dir.join("fake-orca.sh");
    std::fs::write(
        &fake_orca,
        format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"agent\" ] && [ \"$2\" = \"installed\" ]; then\n\
               echo '{{\"agents\":[{{\"id\":\"antigravity\",\"installed\":true}}]}}'\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = \"worktree\" ] && [ \"$2\" = \"show\" ]; then\n\
               echo '{{\"worktree\":{{\"path\":\"/tmp/demo\",\"repo\":\"demo\",\"branch\":\"main\",\"botOwned\":false}}}}'\n\
               exit 0\n\
             fi\n\
             if [ \"$1\" = \"agent\" ] && [ \"$2\" = \"launch\" ]; then\n\
               while [ $# -gt 0 ]; do\n\
                 if [ \"$1\" = \"--prompt\" ]; then\n\
                   printf '%s' \"$2\" > \"{}\"\n\
                 fi\n\
                 shift\n\
               done\n\
               echo '{{\"sessionId\":\"sess-v18-001\",\"agent\":\"antigravity\",\"title\":\"Background Research\"}}'\n\
               exit 0\n\
             fi\n\
             echo '{{}}'\n",
            captured_prompt_file.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&fake_orca).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&fake_orca, perms).unwrap();
    }

    let bridge = OrcaBridge::new(OrcaBridgeConfig {
        orca_bin_override: Some(fake_orca),
        handoffs_dir_override: Some(tmp_dir.join("handoffs")),
        ..OrcaBridgeConfig::default()
    });
    let mut cfg = RuntimeConfig::default();
    cfg.planner.auto_prewarm = false;
    let engine_h = SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))).with_orca_bridge(bridge);

    let handoff_res = engine_h
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "后台去查竞品首页并整理成表格".to_string(),
            delivery: Some("new_chat".to_string()),
            attach_screen: false,
            include_ocr: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert!(handoff_res.ok);

    let sent_prompt = std::fs::read_to_string(&captured_prompt_file).unwrap();
    assert!(
        sent_prompt.contains("session: \"handoff-"),
        "handoff prompt must auto-assign unique handoff-<id> session lane; got: {sent_prompt}"
    );
    assert!(
        sent_prompt.contains("newWindow:true") && sent_prompt.contains("background"),
        "handoff prompt must include background multi-lane & newWindow guidance; got: {sent_prompt}"
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
