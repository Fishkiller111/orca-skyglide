use serde_json::{Value, json};
use skyglide_daemon::config::{ExecutionMode, RuntimeConfig};
use skyglide_daemon::engine::batch::ApplySpec;
use skyglide_daemon::engine::dsl::{ClickSpec, DslCommand, parse_dsl_line};
use skyglide_daemon::engine::executor::{
    ActParams, ApplyParams, LaunchParams, ObserveParams, SkyGlideEngine,
};
use skyglide_daemon::engine::frame_cache::{
    CachedFrameNode, FrameCache, MAX_CACHED_FRAMES, ObserveFrame, compute_frame_diff,
    parse_frame_node_ref,
};
use skyglide_daemon::engine::workflow::{WorkflowParams, WorkflowSpec, WorkflowStep};
use skyglide_daemon::mcp::{JsonRpcRequest, handle_jsonrpc};
use skyglide_daemon::platform::mock::{MockPlatformDriver, MockWindowState};
use skyglide_daemon::platform::{
    AppInfo, AxNode, Rect, TargetSelector, WindowInfo, is_browser_app, validate_launch_url,
};
use std::sync::Arc;
use tokio::sync::RwLock;

fn make_engine(driver: Arc<MockPlatformDriver>, mode: ExecutionMode) -> SkyGlideEngine {
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = mode;
    SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg)))
}

async fn add_mock_chrome_window(
    driver: &MockPlatformDriver,
    url: Option<&str>,
    address_bar_val: Option<&str>,
    title: &str,
    items: &[(&str, &str, Option<&str>)],
) {
    let win_bounds = Rect {
        x: 0.0,
        y: 38.0,
        width: 1440.0,
        height: 862.0,
    };
    let mut children = Vec::new();
    if let Some(addr) = address_bar_val {
        children.push(AxNode {
            path: "0.0".to_string(),
            role: "AXTextField".to_string(),
            label: Some("地址和搜索栏".to_string()),
            value: Some(addr.to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 200.0,
                y: 52.0,
                width: 600.0,
                height: 28.0,
            }),
            actions: vec!["AXPress".to_string()],
            ..AxNode::default()
        });
    }
    let mut web_children = Vec::new();
    for (i, (role, label, val)) in items.iter().enumerate() {
        web_children.push(AxNode {
            path: format!("0.1.{i}"),
            role: (*role).to_string(),
            title: Some((*label).to_string()),
            label: Some((*label).to_string()),
            value: val.map(ToString::to_string),
            enabled: true,
            bounds: Some(Rect {
                x: 120.0,
                y: 160.0 + (i as f64) * 44.0,
                width: 240.0,
                height: 36.0,
            }),
            actions: vec!["AXPress".to_string()],
            ..AxNode::default()
        });
    }
    children.push(AxNode {
        path: "0.1".to_string(),
        role: "AXWebArea".to_string(),
        title: Some(title.to_string()),
        enabled: true,
        bounds: Some(Rect {
            x: 0.0,
            y: 110.0,
            width: 1440.0,
            height: 790.0,
        }),
        children: web_children,
        ..AxNode::default()
    });

    let mut st = driver.state.write().await;
    st.windows.retain(|w| w.window.window_id != 7701);
    st.windows.push(MockWindowState {
        app: AppInfo {
            pid: 7701,
            name: "Google Chrome".to_string(),
            bundle_id: Some("com.google.Chrome".to_string()),
            is_active: true,
        },
        window: WindowInfo {
            window_id: 7701,
            pid: 7701,
            app_name: "Google Chrome".to_string(),
            title: title.to_string(),
            bounds: win_bounds,
            is_on_screen: true,
            is_focused: true,
            url: url.map(ToString::to_string),
            ..WindowInfo::default()
        },
        root: AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some(title.to_string()),
            enabled: true,
            bounds: Some(win_bounds),
            children,
            ..AxNode::default()
        },
        menu_bar: None,
    });
    if !st
        .installed_apps
        .iter()
        .any(|(name, _)| name == "Google Chrome")
    {
        st.installed_apps.push((
            "Google Chrome".to_string(),
            "/Applications/Google Chrome.app".to_string(),
        ));
    }
}

#[test]
fn dsl_v17_parsing_and_url_safety_validation() {
    assert_eq!(
        parse_dsl_line(r#"launch "Google Chrome""#).unwrap(),
        DslCommand::Launch {
            app: "Google Chrome".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"open_url "https://creator.douyin.com/creator-micro/home""#).unwrap(),
        DslCommand::OpenUrl {
            app: None,
            url: "https://creator.douyin.com/creator-micro/home".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"open_url "Google Chrome" "https://example.com""#).unwrap(),
        DslCommand::OpenUrl {
            app: Some("Google Chrome".to_string()),
            url: "https://example.com".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"wait_for "作品|推荐" 3000"#).unwrap(),
        DslCommand::WaitFor {
            pattern: "作品|推荐".to_string(),
            timeout_ms: 3000
        }
    );
    // Default timeout 5000ms and clamp bounds 200..=15000
    assert_eq!(
        parse_dsl_line(r#"wait_for "Ready""#).unwrap(),
        DslCommand::WaitFor {
            pattern: "Ready".to_string(),
            timeout_ms: 5000
        }
    );
    assert_eq!(
        parse_dsl_line(r#"wait_for "Ready" 50"#).unwrap(),
        DslCommand::WaitFor {
            pattern: "Ready".to_string(),
            timeout_ms: 200
        }
    );
    assert_eq!(
        parse_dsl_line(r#"wait_for "Ready" 99999"#).unwrap(),
        DslCommand::WaitFor {
            pattern: "Ready".to_string(),
            timeout_ms: 15000
        }
    );
    assert_eq!(
        parse_dsl_line("click #9").unwrap(),
        DslCommand::ClickMark {
            mark_id: 9,
            kind: ClickSpec::Single
        }
    );
    assert_eq!(
        parse_dsl_line("click frame:abc123:#9").unwrap(),
        DslCommand::ClickFrameNode {
            frame_id: "abc123".to_string(),
            node_id: 9,
            kind: ClickSpec::Single
        }
    );
    assert_eq!(
        parse_dsl_line("click frame:abc123:#9 double").unwrap(),
        DslCommand::ClickFrameNode {
            frame_id: "abc123".to_string(),
            node_id: 9,
            kind: ClickSpec::Double
        }
    );
    assert_eq!(
        parse_dsl_line("hover frame:abc123:#5").unwrap(),
        DslCommand::MoveFrameNode {
            frame_id: "abc123".to_string(),
            node_id: 5
        }
    );
    assert_eq!(
        parse_dsl_line(r#"type #3 "hi""#).unwrap(),
        DslCommand::TypeTarget {
            target: "#3".to_string(),
            text: "hi".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"type frame:abc123:#3 "hi""#).unwrap(),
        DslCommand::TypeTarget {
            target: "frame:abc123:#3".to_string(),
            text: "hi".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"shortcut "cmd+l""#).unwrap(),
        DslCommand::Key {
            chord: "cmd+l".to_string()
        }
    );

    // URL scheme safety checks
    assert!(validate_launch_url("https://example.com/a?b=1").is_ok());
    assert!(validate_launch_url("http://127.0.0.1:8080").is_ok());
    assert!(validate_launch_url("file:///tmp/demo.html").is_ok());
    assert!(validate_launch_url("mailto:test@example.com").is_ok());
    assert!(validate_launch_url("orca://workspace/demo").is_ok());

    assert!(validate_launch_url("-a Calculator").is_err());
    assert!(validate_launch_url("--args").is_err());
    assert!(validate_launch_url("https://example.com\n--evil").is_err());
    assert!(validate_launch_url("https://example.com\0null").is_err());
    assert!(validate_launch_url("javascript:alert(1)").is_err());
    assert!(parse_dsl_line(r#"open_url "-a Calculator""#).is_err());
    assert!(parse_dsl_line(r#"open_url "javascript:alert(1)""#).is_err());
    assert!(parse_dsl_line(r#"open_url "-flag" "https://example.com""#).is_err());

    // Frame reference parsing
    assert_eq!(
        parse_frame_node_ref("frame:a1b2c3d4:#9"),
        Some(("a1b2c3d4".to_string(), 9))
    );
    assert_eq!(parse_frame_node_ref("frame:a1b2:#0"), None);
    assert_eq!(parse_frame_node_ref("#9"), None);

    // Browser detection
    assert!(is_browser_app("Google Chrome", None));
    assert!(is_browser_app("Safari", Some("com.apple.Safari")));
    assert!(is_browser_app("Arc", Some("company.thebrowser.Browser")));
    assert!(!is_browser_app("Notes", Some("com.apple.Notes")));
}

#[test]
fn frame_cache_lru_eviction_and_diff_thresholds() {
    let mut cache = FrameCache::new();
    let mk_node = |idx: usize, label: &str| CachedFrameNode {
        index: idx,
        path: format!("0.{idx}"),
        role: "AXButton".to_string(),
        short_role: "btn".to_string(),
        label: label.to_string(),
        value: None,
        bounds: Some(Rect {
            x: 10.0,
            y: 10.0 + idx as f64 * 20.0,
            width: 80.0,
            height: 20.0,
        }),
        actions: vec!["AXPress".to_string()],
        enabled: true,
        focused: false,
        selected: false,
        secure: false,
        is_ocr: false,
        compact_line: format!("#{idx} btn \"{label}\""),
    };

    // LRU cap = 16
    for i in 0..(MAX_CACHED_FRAMES + 4) {
        cache.insert(ObserveFrame {
            frame_id: format!("f{i:02}"),
            session: "default".to_string(),
            app_name: "Google Chrome".to_string(),
            pid: 7701,
            window_id: 7701,
            window_title: "Page".to_string(),
            url: Some("https://example.com".to_string()),
            window_bounds: Rect::default(),
            ts_ms: 1000 + i as u64,
            nodes: vec![mk_node(1, "Save")],
        });
    }
    assert_eq!(cache.len(), MAX_CACHED_FRAMES);
    assert!(cache.get("f00").is_none(), "oldest frames must be evicted");
    assert!(cache.get("f03").is_none());
    assert!(cache.get("f04").is_some());
    assert_eq!(
        cache.get_latest_for_window(7701, 7701).unwrap().frame_id,
        format!("f{:02}", MAX_CACHED_FRAMES + 3)
    );

    // 1. NO_CHANGE diff
    let base_nodes: Vec<CachedFrameNode> =
        (1..=10).map(|i| mk_node(i, &format!("Item {i}"))).collect();
    let base = ObserveFrame {
        frame_id: "base0001".to_string(),
        session: "default".to_string(),
        app_name: "Google Chrome".to_string(),
        pid: 7701,
        window_id: 7701,
        window_title: "Douyin Creator".to_string(),
        url: Some("https://creator.douyin.com".to_string()),
        window_bounds: Rect::default(),
        ts_ms: 100,
        nodes: base_nodes.clone(),
    };
    let full_header = "APP \"Google Chrome\" [pid=7701] WIN \"Douyin Creator\" [id=7701 1440x862] URL \"https://creator.douyin.com\"";
    let no_change = compute_frame_diff(&base, &base, &format!("{full_header}\n#1 btn \"Item 1\""));
    assert!(no_change.diff_mode);
    assert_eq!(no_change.unchanged_count, 10);
    assert_eq!(no_change.added_count, 0);
    assert_eq!(no_change.removed_count, 0);
    assert!(no_change.compact_text.contains("NO_CHANGE"));

    // 2. Small incremental diff (2 of 10 changed = 20% <= 65%)
    let mut small_nodes = base_nodes.clone();
    small_nodes[8] = mk_node(9, "发布作品");
    small_nodes.push(mk_node(11, "草稿箱"));
    let next_small = ObserveFrame {
        frame_id: "next0002".to_string(),
        nodes: small_nodes,
        ..base.clone()
    };
    let full_small = format!(
        "{full_header}\n{}",
        next_small
            .nodes
            .iter()
            .map(|n| n.compact_line.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let inc = compute_frame_diff(&base, &next_small, &full_small);
    assert!(inc.diff_mode, "20% change should emit incremental diff");
    assert_eq!(inc.unchanged_count, 9);
    assert_eq!(inc.added_count, 2);
    assert_eq!(inc.removed_count, 1);
    assert!(inc.compact_text.contains("+ #9 btn \"发布作品\""));
    assert!(inc.compact_text.contains("+ #11 btn \"草稿箱\""));
    assert!(inc.compact_text.contains("- btn \"Item 9\""));

    // 3. >65% changed (8 of 10 replaced = 80% > 65%) -> falls back to full snapshot
    let mut big_nodes = base_nodes.clone();
    for (i, slot) in big_nodes.iter_mut().enumerate().take(8) {
        *slot = mk_node(i + 1, &format!("Completely New {i}"));
    }
    let next_big = ObserveFrame {
        frame_id: "next0003".to_string(),
        nodes: big_nodes,
        ..base.clone()
    };
    let full_big = format!(
        "{full_header}\n{}",
        next_big
            .nodes
            .iter()
            .map(|n| n.compact_line.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let fallback = compute_frame_diff(&base, &next_big, &full_big);
    assert!(
        !fallback.diff_mode,
        ">65% change must fall back to full snapshot"
    );
    assert_eq!(fallback.compact_text, full_big);
}

#[tokio::test]
async fn browser_url_extraction_since_diff_and_frame_handles_end_to_end() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    // Address-bar fallback extraction when WindowInfo.url is None
    add_mock_chrome_window(
        &driver,
        None,
        Some("creator.douyin.com/creator-micro/home"),
        "抖音创作者中心",
        &[
            ("AXButton", "高清发布", None),
            ("AXButton", "内容管理", None),
            ("AXTextField", "标题输入", Some("")),
            ("AXButton", "数据中心", None),
            ("AXButton", "评论管理", None),
        ],
    )
    .await;

    let engine = make_engine(Arc::clone(&driver), ExecutionMode::Drive);

    // 1. First observe extracts URL automatically and puts URL "..." in compactText header
    let obs1 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        obs1.url.as_deref(),
        Some("https://creator.douyin.com/creator-micro/home")
    );
    assert_eq!(
        obs1.window.url.as_deref(),
        Some("https://creator.douyin.com/creator-micro/home")
    );
    assert!(
        obs1.compact_text
            .contains("URL \"https://creator.douyin.com/creator-micro/home\""),
        "compactText header must contain URL: {}",
        obs1.compact_text
    );
    let frame1 = obs1.frame.clone();

    // 2. Repeat observe with since: "latest" returns NO_CHANGE diff
    let obs2 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            since: Some("latest".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs2.diff_mode, Some(true));
    assert_eq!(obs2.baseline_frame.as_deref(), Some(frame1.as_str()));
    assert_eq!(obs2.added_count, Some(0));
    assert_eq!(obs2.removed_count, Some(0));
    assert!(obs2.compact_text.contains("NO_CHANGE"));
    assert!(obs2.compact_text.len() < obs1.compact_text.len());

    // 3. Find the #N index of "标题输入" and "高清发布" in obs1.compact_text
    let find_idx = |needle: &str| -> usize {
        obs1.compact_text
            .lines()
            .find(|l| l.contains(needle))
            .and_then(|l| l.trim_start().strip_prefix('#'))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .expect("node index present")
    };
    let publish_idx = find_idx("高清发布");
    let title_idx = find_idx("标题输入");

    // 4. Click frame:<frame1>:#<idx> and type #<title_idx> "Hello" in ONE act call
    //    (allowRisky=true because "发布" is a sensitive action keyword — proves safety still gates!)
    let blocked = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec![format!("click frame:{frame1}:#{publish_idx}")],
            mode: Some(ExecutionMode::Drive),
            allow_risky: false,
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        blocked.status, "risky-action-blocked",
        "frame handle clicks must preserve sensitive-keyword safety gate"
    );

    let act_ok = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec![
                format!("hover frame:{frame1}:#{publish_idx}"),
                format!("click frame:{frame1}:#{publish_idx}"),
                format!("type #{title_idx} \"v1.7 speed\""),
            ],
            mode: Some(ExecutionMode::Drive),
            allow_risky: true,
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(act_ok.status, "ok", "act failed: {:?}", act_ok.reason);
    assert_eq!(act_ok.steps.len(), 3);
    assert!(
        act_ok.after_observation.is_some(),
        "observeAfter must be ON by default for non-preview act"
    );
    assert!(act_ok.window.is_some());

    // 5. Expired/missing frame returns actionable hint instead of clicking stale coords
    let expired = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click frame:deadbeef:#1".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(expired.status, "error");
    assert!(
        expired
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("not found or expired; re-observe"),
        "expected expired-frame hint, got: {:?}",
        expired.reason
    );

    // 6. Opt-out with observeAfter: false omits afterObservation
    let no_obs = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["hover #1".to_string()],
            mode: Some(ExecutionMode::Drive),
            observe_after: Some(false),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(no_obs.status, "ok");
    assert!(no_obs.after_observation.is_none());

    // 7. Preview mode with explicit observeAfter: true performs read-only observation
    let preview_obs = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec![r#"wait_for "抖音|Chrome" 2000"#.to_string()],
            mode: Some(ExecutionMode::Preview),
            observe_after: Some(true),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(preview_obs.status, "preview");
    let ao = preview_obs
        .after_observation
        .expect("preview with observeAfter=true must return afterObservation");
    assert_eq!(
        ao.url.as_deref(),
        Some("https://creator.douyin.com/creator-micro/home")
    );
}

#[tokio::test]
async fn launch_with_url_single_turn_dsl_flow_and_observe_after_across_ops() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    add_mock_chrome_window(
        &driver,
        Some("https://www.google.com"),
        None,
        "Google",
        &[("AXButton", "作品管理", None), ("AXButton", "首页", None)],
    )
    .await;

    let engine = make_engine(Arc::clone(&driver), ExecutionMode::Drive);

    // 1. launch(url) directly opens URL and returns window + afterObservation in ONE call
    let lres = engine
        .launch(LaunchParams {
            app: "Google Chrome".to_string(),
            url: Some("https://creator.douyin.com/creator-micro/home".to_string()),
            mode: Some(ExecutionMode::Drive),
            ..LaunchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(lres.status, "ok");
    assert_eq!(lres.launched_via, "open_url");
    assert_eq!(
        lres.url.as_deref(),
        Some("https://creator.douyin.com/creator-micro/home")
    );
    assert_eq!(
        lres.window.as_ref().and_then(|w| w.url.as_deref()),
        Some("https://creator.douyin.com/creator-micro/home")
    );
    let lao = lres
        .after_observation
        .expect("launch in drive mode must return afterObservation by default");
    assert_eq!(
        lao.url.as_deref(),
        Some("https://creator.douyin.com/creator-micro/home")
    );

    // launch with observeAfter: false omits afterObservation
    let lres_opt_out = engine
        .launch(LaunchParams {
            app: "Google Chrome".to_string(),
            url: Some("https://example.com".to_string()),
            mode: Some(ExecutionMode::Drive),
            observe_after: Some(false),
            ..LaunchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(lres_opt_out.status, "ok");
    assert!(lres_opt_out.after_observation.is_none());

    // 2. Single-turn act DSL: open_url + wait_for (matches URL/element) + click, with empty initial selector!
    let act_flow = engine
        .act(ActParams {
            selector: TargetSelector::default(),
            plan: vec![
                r#"open_url "Google Chrome" "https://creator.douyin.com/creator-micro/content/manage""#
                    .to_string(),
                r#"wait_for "作品管理|creator-micro" 2000"#.to_string(),
                r#"click "作品管理""#.to_string(),
            ],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        act_flow.status, "ok",
        "single-turn open_url + wait_for + click failed: {:?}",
        act_flow.reason
    );
    assert_eq!(act_flow.steps.len(), 3);
    assert_eq!(act_flow.steps[0].verb, "open_url");
    assert_eq!(act_flow.steps[1].verb, "wait_for");
    assert!(
        act_flow.steps[1]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("waitedMs="),
        "wait_for must report waitedMs: {:?}",
        act_flow.steps[1].detail
    );
    assert_eq!(
        act_flow
            .after_observation
            .as_ref()
            .and_then(|a| a.url.as_deref()),
        Some("https://creator.douyin.com/creator-micro/content/manage")
    );

    // 3. wait_for timeout reports clear window title + URL
    let wait_timeout = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec![r#"wait_for "NonExistentBannerXYZ" 250"#.to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(wait_timeout.status, "error");
    let timeout_msg = wait_timeout.reason.as_deref().unwrap_or("");
    assert!(
        timeout_msg.contains("timed out")
            && timeout_msg.contains("window=\"Google\"")
            && timeout_msg.contains("creator-micro/content/manage"),
        "wait_for timeout must report current window title & URL, got: {timeout_msg}"
    );

    // 4. apply returns afterObservation by default in non-preview and omits when observeAfter=false
    let apply_on = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                enable: vec!["Enable Telemetry".to_string()],
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(apply_on.status, "ok");
    assert!(apply_on.after_observation.is_some());
    assert!(apply_on.window.is_some());

    let apply_off = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            observe_after: Some(false),
            spec: ApplySpec {
                disable: vec!["Enable Telemetry".to_string()],
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(apply_off.status, "ok");
    assert!(apply_off.after_observation.is_none());

    // 5. workflow returns afterObservation by default and omits when observeAfter=false
    let wf_on = engine
        .run_workflow(WorkflowParams {
            workflow: WorkflowSpec {
                name: Some("v17 wf".to_string()),
                stop_on_error: true,
                mode: Some(ExecutionMode::Drive),
                allow_risky: None,
                steps: vec![WorkflowStep {
                    id: Some("open".to_string()),
                    app: "Google Chrome".to_string(),
                    op: "launch".to_string(),
                    url: Some("https://example.org".to_string()),
                    ..WorkflowStep::default()
                }],
            },
            session: None,
            mode: Some(ExecutionMode::Drive),
            allow_risky: None,
            observe_after: None,
            observe_query: None,
            observe_max_nodes: None,
            observe_diff: None,
        })
        .await
        .unwrap();
    assert_eq!(wf_on.status, "ok");
    assert!(wf_on.after_observation.is_some());
    assert_eq!(
        wf_on.window.as_ref().and_then(|w| w.url.as_deref()),
        Some("https://example.org")
    );

    let wf_off = engine
        .run_workflow(WorkflowParams {
            workflow: WorkflowSpec {
                name: Some("v17 wf off".to_string()),
                stop_on_error: true,
                mode: Some(ExecutionMode::Drive),
                allow_risky: None,
                steps: vec![WorkflowStep {
                    id: Some("obs".to_string()),
                    app: "Google Chrome".to_string(),
                    op: "observe".to_string(),
                    ..WorkflowStep::default()
                }],
            },
            session: None,
            mode: Some(ExecutionMode::Drive),
            allow_risky: None,
            observe_after: Some(false),
            observe_query: None,
            observe_max_nodes: None,
            observe_diff: None,
        })
        .await
        .unwrap();
    assert_eq!(wf_off.status, "ok");
    assert!(wf_off.after_observation.is_none());
}

#[tokio::test]
async fn mcp_schema_and_instructions_expose_v17_primitives() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = make_engine(driver, ExecutionMode::Preview);

    let init = handle_jsonrpc(
        &engine,
        JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(1)),
            method: "initialize".to_string(),
            params: json!({}),
        },
    )
    .await
    .unwrap();
    let instr = init.result.unwrap()["instructions"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(instr.contains("observeAfter"));
    assert!(instr.contains("open_url"));
    assert!(instr.contains("wait_for"));
    assert!(instr.contains("since: \"latest\""));

    let list = handle_jsonrpc(
        &engine,
        JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(2)),
            method: "tools/list".to_string(),
            params: json!({}),
        },
    )
    .await
    .unwrap();
    let props: &Value = &list.result.unwrap()["tools"][0]["inputSchema"]["properties"];
    for key in [
        "url",
        "since",
        "observeAfter",
        "observeQuery",
        "observeMaxNodes",
        "observeDiff",
    ] {
        assert!(
            props.get(key).is_some(),
            "MCP inputSchema missing v1.7 property `{key}`"
        );
    }
}
