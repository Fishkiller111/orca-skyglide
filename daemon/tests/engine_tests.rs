use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    response::sse::{Event, Sse},
    routing::post,
};
use futures_util::Stream;
use serde_json::{Value, json};
use skyglide_daemon::config::{ExecutionMode, PlannerProvider, RuntimeConfig, WarmSessionState};
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::accounts::{parse_agy_login_email, parse_agy_models_output};
use skyglide_daemon::engine::batch::ApplySpec;
use skyglide_daemon::engine::dsl::{
    ClickSpec, DslCommand, DslError, parse_dsl_line, try_parse_local_shortcut,
};
use skyglide_daemon::engine::executor::{ApplyParams, ObserveParams, SkyGlideEngine, TaskParams};
use skyglide_daemon::engine::planner::sanitize_stream_line;
use skyglide_daemon::platform::mock::MockPlatformDriver;
use skyglide_daemon::platform::{AxNode, TargetSelector};
use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};
use tower::ServiceExt;

fn test_engine(driver: Arc<MockPlatformDriver>, mut cfg: RuntimeConfig) -> Arc<SkyGlideEngine> {
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.planner.auto_prewarm = false;
    Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))))
}

#[test]
fn dsl_grammar_and_edge_cases() {
    assert_eq!(
        parse_dsl_line(r#"fill "Project Name" "SkyGlide v0.1""#).unwrap(),
        DslCommand::Fill {
            target: "Project Name".to_string(),
            value: "SkyGlide v0.1".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"check "Auto Sync""#).unwrap(),
        DslCommand::Check {
            target: "Auto Sync".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"uncheck "Telemetry""#).unwrap(),
        DslCommand::Uncheck {
            target: "Telemetry".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"menu "File" "Export Diagnostics""#).unwrap(),
        DslCommand::Menu {
            path: vec!["File".to_string(), "Export Diagnostics".to_string()]
        }
    );
    assert_eq!(
        parse_dsl_line("click 500 250 double").unwrap(),
        DslCommand::Click {
            x: 500,
            y: 250,
            kind: ClickSpec::Double
        }
    );
    assert_eq!(
        parse_dsl_line("drag 100 100 800 600").unwrap(),
        DslCommand::Drag {
            x1: 100,
            y1: 100,
            x2: 800,
            y2: 600
        }
    );
    assert_eq!(
        parse_dsl_line("scroll 0 -4").unwrap(),
        DslCommand::Scroll {
            x: 500,
            y: 500,
            dx: 0,
            dy: -4
        }
    );
    assert_eq!(
        parse_dsl_line(r#"paste-json "{\"ok\":true}""#).unwrap(),
        DslCommand::PasteJson {
            json: r#"{"ok":true}"#.to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"replace-lines "Status: draft" "Status: shipped""#).unwrap(),
        DslCommand::ReplaceLines {
            old_line: "Status: draft".to_string(),
            new_line: "Status: shipped".to_string()
        }
    );
    assert_eq!(parse_dsl_line("vision").unwrap(), DslCommand::Vision);
    assert_eq!(parse_dsl_line("refresh").unwrap(), DslCommand::Refresh);
    assert_eq!(
        parse_dsl_line(r#"done "all set""#).unwrap(),
        DslCommand::Done {
            summary: Some("all set".to_string())
        }
    );

    // Edge-case errors
    assert!(matches!(
        parse_dsl_line("click 1000 50"),
        Err(DslError::InvalidArgs { .. })
    ));
    assert!(matches!(
        parse_dsl_line(r#"paste-json "{not-json""#),
        Err(DslError::InvalidArgs { .. })
    ));
    assert!(matches!(
        parse_dsl_line(r#"fill "unterminated"#),
        Err(DslError::UnterminatedQuote)
    ));
    assert!(matches!(
        parse_dsl_line("teleport 1 2"),
        Err(DslError::UnknownVerb(_))
    ));
    assert_eq!(parse_dsl_line("   ").unwrap_err(), DslError::Empty);

    // Local fast-path Chinese & English shortcuts (0ms LLM)
    let zh_scroll = try_parse_local_shortcut("向下滚动 3 行").unwrap();
    assert_eq!(
        zh_scroll[0],
        DslCommand::Scroll {
            x: 500,
            y: 500,
            dx: 0,
            dy: -3
        }
    );
    let zh_key = try_parse_local_shortcut("按 cmd+t").unwrap();
    assert_eq!(
        zh_key[0],
        DslCommand::Key {
            chord: "cmd+t".to_string()
        }
    );
    let zh_edit = try_parse_local_shortcut("把 Project Name 改为 SkyGlide 并保存").unwrap();
    assert_eq!(
        zh_edit[0],
        DslCommand::Fill {
            target: "Project Name".to_string(),
            value: "SkyGlide".to_string()
        }
    );
}

#[tokio::test]
async fn batch_apply_forms_checkboxes_submit_and_repeat_blocked() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    let res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                path: vec!["Network".to_string()],
                enable: vec!["Auto Sync".to_string()],
                disable: vec!["Telemetry".to_string()],
                fields: vec![
                    ["Project Name".to_string(), "SkyGlide Core".to_string()],
                    ["Endpoint URL".to_string(), "https://fast.local".to_string()],
                ],
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "ok");
    assert_eq!(res.telemetry.planner_rounds, 0);
    assert!(res.telemetry.local_fast_path);
    assert!(res.steps.iter().all(|s| s.status == "ok"));

    // Verify repeat-blocked on identical submit with unchanged frame
    let dup = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(dup.status, "repeat-blocked");
}

#[tokio::test]
async fn batch_apply_value_mismatch_stops_immediately() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    driver.state.write().await.mismatch_field_label =
        Some(("Project Name".to_string(), "LOCKED_VALUE".to_string()));
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    let res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                fields: vec![
                    ["Project Name".to_string(), "Desired".to_string()],
                    [
                        "Endpoint URL".to_string(),
                        "https://never-reached".to_string(),
                    ],
                ],
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "value-mismatch");
    // Must stop immediately before setting second field or submitting
    assert!(!res.steps.iter().any(|s| s.target == "Endpoint URL"));
    assert!(!res.steps.iter().any(|s| s.target == "Apply Changes"));
}

#[tokio::test]
async fn batch_apply_plain_text_replace_and_multi_item_menu_and_rename_guard() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    // 1. Plain-text line replacement in Notes
    let notes_res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                replacements: vec![["Status: draft".to_string(), "Status: released".to_string()]],
                until: Some("Status: released".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(notes_res.status, "ok");

    // 2. Table extraction + multi-item context menu batch in Inventory
    let obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Inventory".to_string()),
                ..TargetSelector::default()
            },
            table: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs.tables.len(), 1);
    assert_eq!(obs.tables[0].rows.len(), 2);
    assert_eq!(obs.tables[0].rows[0][0], "Alice");

    let batch_menu = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Inventory".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                items: vec![
                    skyglide_daemon::engine::batch::BatchItemSpec {
                        target: "More for Alice".to_string(),
                        menu: vec!["Promote".to_string()],
                        until: Some("Promote applied".to_string()),
                        ..Default::default()
                    },
                    skyglide_daemon::engine::batch::BatchItemSpec {
                        target: "More for Bob".to_string(),
                        menu: vec!["Archive".to_string()],
                        until: Some("Archive applied".to_string()),
                        ..Default::default()
                    },
                ],
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(batch_menu.status, "ok");
    assert_eq!(batch_menu.steps.len(), 2);

    // 3. Rename-mismatch cross-row guard (trying to rename a field to existing row key "Bob")
    let guarded = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Inventory".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                fields: vec![["Member Name".to_string(), "Bob".to_string()]],
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(guarded.status, "rename-mismatch");
}

#[tokio::test]
async fn streaming_planner_executes_mid_stream_and_interrupts_on_unexpected_modal() {
    #[derive(Clone)]
    struct MockSseState {
        round: Arc<AtomicUsize>,
        stream_finish_times: Arc<Mutex<Vec<Instant>>>,
        saw_vision_image: Arc<AtomicUsize>,
    }

    async fn mock_chat_completions(
        State(st): State<MockSseState>,
        Json(body): Json<Value>,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let round = st.round.fetch_add(1, Ordering::SeqCst) + 1;
        if body.to_string().contains("data:image/png;base64,") {
            st.saw_vision_image.fetch_add(1, Ordering::SeqCst);
        }
        let finish_times = Arc::clone(&st.stream_finish_times);

        let stream = async_stream::stream! {
            if round == 1 {
                // Chunk 1 arrives immediately: fill Project Name (newline triggers immediate dispatch!)
                let c1 = json!({
                    "choices": [{"delta": {"content": "fill \"Project Name\" \"Pipelined\"\n"}}]
                });
                yield Ok(Event::default().data(c1.to_string()));

                // Deliberate 180ms delay before next command so we can PROVE fill ran BEFORE stream finished!
                tokio::time::sleep(Duration::from_millis(180)).await;

                // Chunk 2 triggers the unexpected modal dialog!
                let c2 = json!({
                    "choices": [{"delta": {"content": "invoke \"Apply Changes\"\n"}}]
                });
                yield Ok(Event::default().data(c2.to_string()));

                // Chunk 3 would happen 300ms later if NOT interrupted by modal dialog detection
                tokio::time::sleep(Duration::from_millis(300)).await;
                let c3 = json!({
                    "choices": [{"delta": {"content": "check \"Auto Sync\"\ndone \"should be interrupted\"\n"}}]
                });
                yield Ok(Event::default().data(c3.to_string()));
                finish_times.lock().await.push(Instant::now());
            } else {
                // Round 2 replan sees the modal dialog and dismisses it cleanly!
                let c1 = json!({
                    "choices": [{"delta": {"content": "invoke \"Dismiss\"\ndone \"handled modal and saved\"\n"}}]
                });
                yield Ok(Event::default().data(c1.to_string()));
                finish_times.lock().await.push(Instant::now());
            }
        };

        Sse::new(stream)
    }

    // Also test Responses API SSE format on /responses
    async fn mock_responses_api(
        State(_st): State<MockSseState>,
        Json(_body): Json<Value>,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let stream = async_stream::stream! {
            let e1 = json!({"type": "response.output_text.delta", "delta": "check \"Auto Sync\"\n"});
            yield Ok(Event::default().data(e1.to_string()));
            let e2 = json!({"type": "response.output_text.delta", "delta": "done \"responses api ok\"\n"});
            yield Ok(Event::default().data(e2.to_string()));
        };
        Sse::new(stream)
    }

    let sse_state = MockSseState {
        round: Arc::new(AtomicUsize::new(0)),
        stream_finish_times: Arc::new(Mutex::new(Vec::new())),
        saw_vision_image: Arc::new(AtomicUsize::new(0)),
    };

    let app = Router::new()
        .route("/chat/completions", post(mock_chat_completions))
        .route("/responses", post(mock_responses_api))
        .with_state(sse_state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    // Configure mock desktop so pressing "Apply Changes" pops an unexpected AXDialog mid-stream!
    driver.state.write().await.dialog_on_press_label = Some((
        "Apply Changes".to_string(),
        AxNode {
            path: "0.modal".to_string(),
            role: "AXDialog".to_string(),
            title: Some("Confirm Unsaved Network Change".to_string()),
            enabled: true,
            children: vec![AxNode {
                path: "0.modal.0".to_string(),
                role: "AXButton".to_string(),
                title: Some("Dismiss".to_string()),
                enabled: true,
                actions: vec!["AXPress".to_string()],
                ..AxNode::default()
            }],
            ..AxNode::default()
        },
    ));

    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.planner.base_url = format!("http://{addr}");
    cfg.planner.model = "mock-fast-stream".to_string();
    let engine = test_engine(Arc::clone(&driver), cfg);

    let start = Instant::now();
    let res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Update Project Name to Pipelined and apply changes".to_string(),
            mode: Some(ExecutionMode::Background),
            rounds: Some(4),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "ok");
    assert_eq!(res.summary.as_deref(), Some("handled modal and saved"));
    assert_eq!(res.telemetry.planner_rounds, 2);

    // Proof 1: First action ran mid-stream (well before the 180ms+300ms round 1 stream tail)!
    let actions = driver.recorded_actions().await;
    let fill_action = actions
        .iter()
        .find(|a| a.kind == "set_value" && a.target == "Project Name")
        .expect("fill action must have run");
    let press_apply = actions
        .iter()
        .find(|a| a.kind == "press" && a.target == "Apply Changes")
        .expect("apply button must have run");
    let delta_ms = press_apply
        .at
        .saturating_duration_since(fill_action.at)
        .as_millis();
    assert!(
        delta_ms >= 120,
        "Expected fill to execute immediately upon chunk 1 (at least 120ms before chunk 2), got delta={delta_ms}ms"
    );
    assert!(
        res.telemetry.first_input_ms.unwrap_or(9999) < 150,
        "firstInputMs should be <150ms (mid-stream), got {:?} (total {:?})",
        res.telemetry.first_input_ms,
        start.elapsed()
    );

    // Proof 2: Round 1 stream was interrupted upon modal appearance, so "Auto Sync" was NEVER checked!
    assert!(
        !actions.iter().any(|a| a.target == "Auto Sync"),
        "Round 1 tail command should have been cancelled on unexpected modal"
    );
    // Proof 3: Round 2 dismissed the modal!
    assert!(actions.iter().any(|a| a.target == "Dismiss"));

    // Proof 4: Responses API SSE works too
    let resp_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Enable Auto Sync via responses api".to_string(),
            mode: Some(ExecutionMode::Background),
            use_responses_api: true,
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(resp_res.status, "ok");
    assert_eq!(resp_res.summary.as_deref(), Some("responses api ok"));
}

#[tokio::test]
async fn automatic_vision_fallback_triggers_on_empty_ax_canvas() {
    let saw_image = Arc::new(AtomicUsize::new(0));
    let saw_image_clone = Arc::clone(&saw_image);

    let app = Router::new().route(
        "/chat/completions",
        post(move |Json(body): Json<Value>| {
            let counter = Arc::clone(&saw_image_clone);
            async move {
                if body.to_string().contains("data:image/jpeg;base64,") {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
                let stream = async_stream::stream! {
                    let c = json!({
                        "choices": [{"delta": {"content": "click 500 500\ndone \"clicked canvas center\"\n"}}]
                    });
                    yield Ok::<Event, Infallible>(Event::default().data(c.to_string()));
                };
                Sse::new(stream)
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.planner.base_url = format!("http://{addr}");
    let engine = test_engine(Arc::clone(&driver), cfg);

    let res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("CanvasStudio".to_string()),
                ..TargetSelector::default()
            },
            goal: "Click the center of the design canvas".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "ok");
    assert_eq!(res.telemetry.vision_upgrades, 1);
    assert_eq!(saw_image.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn safety_guardrails_and_human_takeover_yield() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    // 1. Default preview mode dispatches zero mutations
    let preview = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            spec: ApplySpec {
                fields: vec![["Project Name".to_string(), "PreviewOnly".to_string()]],
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(preview.status, "preview");
    assert!(driver.recorded_actions().await.is_empty());

    // 2. Secure password field is refused
    let secure_res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                fields: vec![["Master Password".to_string(), "secret123".to_string()]],
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(secure_res.status, "secure-field-refused");

    // 3. Risky destructive button blocked without allowRisky
    let risky_res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                submit: Some("Delete Account".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(risky_res.status, "risky-action-blocked");

    // 4. Dangerous hotkey blocked via task shortcut
    let hotkey_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "key cmd+q".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(hotkey_res.status, "risky-hotkey-blocked");

    // 5. Human physical mouse movement triggers immediate yield!
    // Move cursor far (>28px) right before second step by simulating physical movement during apply
    // Start with cursor at (200, 200), then simulate human moving cursor before the run checks
    let driver2 = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg2 = RuntimeConfig::default();
    cfg2.safety.mouse_takeover_threshold_px = 20.0;
    let engine2 = test_engine(Arc::clone(&driver2), cfg2);

    // Move mouse via background task right as apply starts? Even cleaner: test HumanTakeoverGuard directly + full engine!
    let mut guard = skyglide_daemon::engine::safety::HumanTakeoverGuard::new();
    guard.prime(&*driver2).await;
    driver2.simulate_human_mouse_move(420.0, 380.0).await;
    let cfg_ref = engine2.config.read().await;
    let yield_msg = guard.check_human_takeover(&*driver2, &cfg_ref.safety).await;
    assert!(
        yield_msg.is_some(),
        "Expected physical mouse movement to trigger human takeover yield"
    );
}

#[tokio::test]
async fn streamable_http_mcp_and_control_api_end_to_end() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let cfg = RuntimeConfig {
        control_token: Some("test-loopback-secret".to_string()),
        ..RuntimeConfig::default()
    };
    let engine = test_engine(driver, cfg);
    let app = build_router(engine);

    // 1. MCP initialize
    let init_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(init_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let init_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(init_json["result"]["serverInfo"]["name"], "skyglide-daemon");

    // 2. MCP tools/list
    let list_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }).to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(list_req).await.unwrap();
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let list_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(list_json["result"]["tools"][0]["name"], "skyglide");

    // 3. MCP tools/call -> observe
    let call_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "observe", "app": "Acme Settings", "includeMenus": true }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(call_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 128)
        .await
        .unwrap();
    let call_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(call_json["result"]["isError"], false);
    let compact = call_json["result"]["structuredContent"]["compactText"]
        .as_str()
        .unwrap();
    assert!(compact.contains("Project Name"));
    assert!(compact.contains("Export Diagnostics"));

    // 4. Control API requires bearer token; rejects unauthorized, accepts authorized
    let unauth = Request::builder()
        .method("GET")
        .uri("/status")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(unauth).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    let auth_cfg = Request::builder()
        .method("POST")
        .uri("/config")
        .header("authorization", "Bearer test-loopback-secret")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "defaultMode": "background",
                "plannerModel": "gemini-2.5-flash",
                "plannerApiKey": "sk-secret-never-echoed"
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(auth_cfg).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let cfg_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let cfg_str = String::from_utf8(cfg_bytes.to_vec()).unwrap();
    assert!(!cfg_str.contains("sk-secret-never-echoed"));
    let cfg_json: Value = serde_json::from_str(&cfg_str).unwrap();
    assert_eq!(cfg_json["defaultMode"], "background");
    assert_eq!(cfg_json["plannerModel"], "gemini-2.5-flash");
    assert_eq!(cfg_json["plannerReady"], true);
}

#[cfg(unix)]
fn write_mock_agy_script(name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!(
        "skyglide-mock-agy-{name}-{}.py",
        uuid::Uuid::new_v4()
    ));
    let script = r#"#!/usr/bin/env python3
import json, os, sys, time

args = sys.argv[1:]
if len(args) >= 2 and args[0] == "login" and args[1] == "--status":
    print("Signed in as mock-orca@example.com (Google OAuth).", flush=True)
    sys.exit(0)

if len(args) >= 1 and args[0] == "models":
    print("Fetching available models...", flush=True)
    print("gemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)", flush=True)
    print("gemini-4-neon-low\tGemini 4 Neon (Low)", flush=True)
    sys.exit(0)

model = "gemini-4-hydrogen-low"
if "--model" in args:
    idx = args.index("--model")
    if idx + 1 < len(args):
        model = args[idx + 1]

pid = os.getpid()
conv_id = f"conv-{pid}"
print(json.dumps({
    "event": "init",
    "conversation_id": conv_id,
    "init": {"model": model, "pid": pid}
}), flush=True)

turn = 0
for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    try:
        msg = json.loads(raw)
    except Exception:
        continue
    if msg.get("event") != "user":
        continue
    turn += 1
    content = msg.get("message", {}).get("content", "")

    if "reconnect-before-action" in content and "Round: 1/" in content:
        sys.exit(12)

    def emit_delta(text):
        print(json.dumps({
            "event": "step_update",
            "step_update": {
                "conversation_id": conv_id,
                "step_index": turn,
                "state": "ACTIVE",
                "step_type": "agent_response",
                "text_delta": text
            }
        }), flush=True)

    def emit_result(resp):
        print(json.dumps({
            "event": "result",
            "result": {
                "conversation_id": conv_id,
                "status": "SUCCESS",
                "response": resp,
                "num_turns": turn
            }
        }), flush=True)

    if "interrupt-modal-test" in content and "Confirm Unsaved Network Change" in content:
        emit_delta('invoke "Dismiss"\ndone "recovered modal on fresh warm agy"\n')
        emit_result('invoke "Dismiss"\ndone "recovered modal on fresh warm agy"\n')
    elif "interrupt-modal-test" in content:
        emit_delta('fill "Project Name" "WarmMidStream"\n')
        time.sleep(0.18)
        emit_delta('invoke "Apply Changes"\n')
        time.sleep(0.60)
        emit_delta('check "Auto Sync"\ndone "should have been killed"\n')
        emit_result('done "should have been killed"\n')
    elif "Window geometry / vision note:" in content:
        emit_delta('click 500 500\ndone "geometry text fallback ok"\n')
        emit_result('click 500 500\ndone "geometry text fallback ok"\n')
    elif turn == 1:
        emit_delta('```dsl\nfill "Project Name" "TurnOneWarm"\n')
        time.sleep(0.18)
        emit_delta('done "turn 1 completed"\n```\n')
        emit_result('fill "Project Name" "TurnOneWarm"\ndone "turn 1 completed"\n')
    else:
        emit_delta('check "Auto Sync"\ndone "turn 2 reused warm pid"\n')
        emit_result('check "Auto Sync"\ndone "turn 2 reused warm pid"\n')
"#;
    std::fs::write(&path, script).expect("write mock agy script");
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

#[test]
fn parses_agy_cli_outputs_and_strips_markdown_fences() {
    assert_eq!(
        parse_agy_login_email("Signed in as user@example.com (Google OAuth)."),
        Some("user@example.com".to_string())
    );
    let models = parse_agy_models_output(
        "Fetching available models...\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\ngemini-4-neon-low\tGemini 4 Neon (Low)\n",
    );
    assert_eq!(
        models,
        vec![
            "gemini-4-hydrogen-low".to_string(),
            "gemini-4-neon-low".to_string()
        ]
    );
    assert_eq!(sanitize_stream_line("```dsl"), None);
    assert_eq!(sanitize_stream_line("```"), None);
    assert_eq!(
        sanitize_stream_line(r#"`find "Search"`"#),
        Some(r#"find "Search""#.to_string())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn agy_auto_provider_warm_multiturn_reuse_and_midstream_execution() {
    let mock_agy = write_mock_agy_script("multiturn");
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::Auto;
    cfg.planner.api_key = None;
    cfg.planner.agy_bin = Some(mock_agy.to_string_lossy().to_string());
    cfg.planner.orca_bin = Some("/nonexistent/orca-cli".to_string());
    cfg.planner.auto_prewarm = true;

    let engine = Arc::new(SkyGlideEngine::new(
        Arc::clone(&driver) as _,
        Arc::new(RwLock::new(cfg)),
    ));
    engine.bootstrap().await;
    let warmed_cfg = engine.warm_planner(false, true).await;

    assert_eq!(
        warmed_cfg.resolved_planner_provider,
        PlannerProvider::AntigravityCli
    );
    assert!(warmed_cfg.planner_ready);
    assert_eq!(warmed_cfg.planner_model, "gemini-4-hydrogen-low");
    assert_eq!(
        warmed_cfg.account_label.as_deref(),
        Some("Antigravity CLI (mock-orca@example.com)")
    );
    assert!(
        warmed_cfg
            .available_models
            .contains(&"gemini-4-hydrogen-low".to_string())
    );
    assert_eq!(warmed_cfg.warm_session_state, WarmSessionState::Warm);
    assert_eq!(warmed_cfg.warm_session_turns, 0);

    let pid_before = engine
        .planner
        .agy_session
        .snapshot()
        .await
        .pid
        .expect("warm agy pid must exist");

    // Turn 1: proves mid-stream execution BEFORE `result` arrives (180ms sleep before `done`)
    let res1 = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Update Project Name to TurnOneWarm".to_string(),
            mode: Some(ExecutionMode::Background),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res1.status, "ok");
    assert_eq!(res1.summary.as_deref(), Some("turn 1 completed"));
    assert_eq!(res1.planner_provider.as_deref(), Some("antigravity-cli"));
    assert!(
        res1.telemetry.first_input_ms.unwrap_or(9999) < 140,
        "Expected first DSL line to execute mid-stream before the 180ms tail, got firstInputMs={:?}",
        res1.telemetry.first_input_ms
    );

    // Give brief drain for `result` event to finalize turn 1 on warm session
    tokio::time::sleep(Duration::from_millis(60)).await;
    let snap_after_t1 = engine.planner.agy_session.snapshot().await;
    assert_eq!(snap_after_t1.state, WarmSessionState::Warm);
    assert_eq!(snap_after_t1.turns, 1);
    assert_eq!(
        snap_after_t1.pid,
        Some(pid_before),
        "Turn 1 must keep the exact warm agy subprocess alive"
    );

    // Turn 2: reuses the EXACT SAME warm subprocess PID!
    let res2 = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Enable Auto Sync in Acme Settings".to_string(),
            mode: Some(ExecutionMode::Background),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res2.status, "ok");
    assert_eq!(res2.summary.as_deref(), Some("turn 2 reused warm pid"));

    tokio::time::sleep(Duration::from_millis(60)).await;
    let snap_after_t2 = engine.planner.agy_session.snapshot().await;
    assert_eq!(snap_after_t2.state, WarmSessionState::Warm);
    assert_eq!(snap_after_t2.turns, 2);
    assert_eq!(
        snap_after_t2.pid,
        Some(pid_before),
        "Turn 2 must reuse the exact same warm agy subprocess PID"
    );

    // Clean up warm process and temp script
    engine.planner.agy_session.mark_disabled().await;
    let _ = std::fs::remove_file(&mock_agy);
}

#[cfg(unix)]
#[tokio::test]
async fn agy_midstream_interrupt_kills_hung_process_and_rewarms_replacement() {
    let mock_agy = write_mock_agy_script("interrupt");
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    driver.state.write().await.dialog_on_press_label = Some((
        "Apply Changes".to_string(),
        AxNode {
            path: "0.modal".to_string(),
            role: "AXDialog".to_string(),
            title: Some("Confirm Unsaved Network Change".to_string()),
            enabled: true,
            children: vec![AxNode {
                path: "0.modal.0".to_string(),
                role: "AXButton".to_string(),
                title: Some("Dismiss".to_string()),
                enabled: true,
                actions: vec!["AXPress".to_string()],
                ..AxNode::default()
            }],
            ..AxNode::default()
        },
    ));

    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::AntigravityCli;
    cfg.planner.agy_bin = Some(mock_agy.to_string_lossy().to_string());
    cfg.planner.orca_bin = Some("/nonexistent/orca-cli".to_string());
    cfg.planner.auto_prewarm = true;

    let engine = Arc::new(SkyGlideEngine::new(
        Arc::clone(&driver) as _,
        Arc::new(RwLock::new(cfg)),
    ));
    engine.bootstrap().await;
    engine.warm_planner(false, true).await;
    let pid_initial = engine
        .planner
        .agy_session
        .snapshot()
        .await
        .pid
        .expect("initial warm pid");

    let res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "interrupt-modal-test update Project Name and apply".to_string(),
            mode: Some(ExecutionMode::Background),
            rounds: Some(4),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "ok");
    assert_eq!(
        res.summary.as_deref(),
        Some("recovered modal on fresh warm agy")
    );
    assert_eq!(res.telemetry.planner_rounds, 2);

    let actions = driver.recorded_actions().await;
    assert!(
        !actions.iter().any(|a| a.target == "Auto Sync"),
        "Killed stream tail must never execute Auto Sync"
    );
    assert!(actions.iter().any(|a| a.target == "Dismiss"));

    // Wait briefly for replacement process to reach warm state
    tokio::time::sleep(Duration::from_millis(80)).await;
    let snap_after = engine.planner.agy_session.snapshot().await;
    assert_eq!(snap_after.state, WarmSessionState::Warm);
    assert_ne!(
        snap_after.pid,
        Some(pid_initial),
        "Interrupted agy process must be killed and replaced by a new PID"
    );

    engine.planner.agy_session.mark_disabled().await;
    let _ = std::fs::remove_file(&mock_agy);
}

#[cfg(unix)]
#[tokio::test]
async fn agy_vision_fallback_without_openai_key_and_control_endpoints() {
    let mock_agy = write_mock_agy_script("vision");
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::Auto;
    cfg.planner.api_key = None;
    cfg.planner.agy_bin = Some(mock_agy.to_string_lossy().to_string());
    cfg.planner.orca_bin = Some("/nonexistent/orca-cli".to_string());
    cfg.planner.auto_prewarm = true;

    let engine = Arc::new(SkyGlideEngine::new(
        Arc::clone(&driver) as _,
        Arc::new(RwLock::new(cfg)),
    ));
    let app = build_router(Arc::clone(&engine));

    // Control API: GET /accounts & POST /planner/warm (wait=true)
    let acc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/accounts")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(acc_resp.status(), StatusCode::OK);
    let acc_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(acc_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        acc_json["config"]["resolvedPlannerProvider"],
        "antigravity-cli"
    );
    assert_eq!(acc_json["config"]["plannerReady"], true);

    let warm_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/planner/warm")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "reset": true, "wait": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(warm_resp.status(), StatusCode::OK);
    let warm_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(warm_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(warm_json["warmSessionState"], "warm");

    // Sparse AX canvas with Antigravity CLI and no OpenAI key should gracefully provide geometry note
    let res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("CanvasStudio".to_string()),
                ..TargetSelector::default()
            },
            goal: "Click canvas center".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(res.status, "ok");
    assert_eq!(res.summary.as_deref(), Some("geometry text fallback ok"));
    assert!(
        res.vision_note
            .as_deref()
            .is_some_and(|n| n.contains("multimodal API")),
        "Expected clear vision fallback note, got {:?}",
        res.vision_note
    );

    engine.planner.agy_session.mark_disabled().await;
    let _ = std::fs::remove_file(&mock_agy);
}

#[tokio::test]
async fn overlay_hint_events_emitted_for_apply_test_and_stop() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let cfg = RuntimeConfig {
        control_token: Some("overlay-secret".to_string()),
        ..RuntimeConfig::default()
    };
    let engine = test_engine(Arc::clone(&driver), cfg);
    let mut rx = engine.subscribe_events();
    let app = build_router(Arc::clone(&engine));

    // 1. Trigger POST /overlay/test with immediate clear
    let test_req = Request::builder()
        .method("POST")
        .uri("/overlay/test")
        .header("authorization", "Bearer overlay-secret")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "clearDelayMs": 0 }).to_string()))
        .unwrap();
    let resp = app.clone().oneshot(test_req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let mut test_kinds = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" {
            test_kinds.push(v["kind"].as_str().unwrap().to_string());
        }
    }
    assert!(test_kinds.contains(&"window_frame".to_string()));
    assert!(test_kinds.contains(&"target_highlight".to_string()));
    assert!(test_kinds.contains(&"pointer_move".to_string()));
    assert!(test_kinds.contains(&"click_ripple".to_string()));
    assert!(test_kinds.contains(&"hud_status".to_string()));
    assert!(test_kinds.contains(&"overlay_clear".to_string()));

    // 2. Run apply in Active Foreground (`drive`) mode -> emits window_frame, hud_status, overlay_clear
    //    (whereas v1.8 `background` mode strictly emits ZERO foreground overlay events!)
    let res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Drive),
            spec: ApplySpec {
                enable: vec!["Auto Sync".to_string()],
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(res.status, "ok");

    let mut apply_kinds = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" {
            apply_kinds.push(v["kind"].as_str().unwrap().to_string());
        }
    }
    assert!(apply_kinds.contains(&"window_frame".to_string()));
    assert!(apply_kinds.contains(&"hud_status".to_string()));
    assert!(apply_kinds.contains(&"overlay_clear".to_string()));

    // 3. POST /stop broadcasts hud_status(stopped) + overlay_clear
    let stop_req = Request::builder()
        .method("POST")
        .uri("/stop")
        .header("authorization", "Bearer overlay-secret")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "reason": "double Esc" }).to_string()))
        .unwrap();
    let stop_resp = app.clone().oneshot(stop_req).await.unwrap();
    assert_eq!(stop_resp.status(), StatusCode::OK);

    let mut saw_stopped_hud = false;
    let mut saw_clear = false;
    while let Ok(ev) = rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" && v["kind"] == "hud_status" && v["state"] == "stopped" {
            saw_stopped_hud = true;
        }
        if v["type"] == "overlay_hint" && v["kind"] == "overlay_clear" {
            saw_clear = true;
        }
    }
    assert!(saw_stopped_hud);
    assert!(saw_clear);
}

#[tokio::test]
async fn voice_dispatch_and_transcribe_end_to_end() {
    // 1. Start local mock OpenAI-compatible ASR server (/v1/audio/transcriptions)
    let captured_auth = Arc::new(Mutex::new(None::<String>));
    let captured_body = Arc::new(Mutex::new(Vec::<u8>::new()));
    let auth_clone = Arc::clone(&captured_auth);
    let body_clone = Arc::clone(&captured_body);

    let mock_asr = Router::new().route(
        "/v1/audio/transcriptions",
        post(
            move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let auth_slot = Arc::clone(&auth_clone);
                let body_slot = Arc::clone(&body_clone);
                async move {
                    if let Some(a) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
                        *auth_slot.lock().await = Some(a.to_string());
                    }
                    *body_slot.lock().await = body.to_vec();
                    Json(json!({ "text": "把 Project Name 改为 VoiceDemo 并保存" }))
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let asr_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_asr).await;
    });

    // 2. Build daemon router with bearer auth + speech settings pointing to mock ASR
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig {
        control_token: Some("voice-secret".to_string()),
        ..RuntimeConfig::default()
    };
    cfg.speech.voice_engine = "openai-compatible".to_string();
    cfg.speech.speech_base_url = format!("http://{asr_addr}/v1");
    cfg.speech.speech_model = "Qwen3-ASR-0.6B".to_string();
    cfg.speech.speech_api_key = Some("sk-speech-secret-123".to_string());

    let engine = test_engine(Arc::clone(&driver), cfg);
    let app = build_router(Arc::clone(&engine));

    // Verify /status exposes speechHasApiKey=true and never leaks speechApiKey
    let status_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/status")
                .header("authorization", "Bearer voice-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);
    let status_text = String::from_utf8(
        axum::body::to_bytes(status_resp.into_body(), 65536)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!status_text.contains("sk-speech-secret-123"));
    let status_json: Value = serde_json::from_str(&status_text).unwrap();
    assert_eq!(status_json["config"]["speechHasApiKey"], true);
    assert_eq!(status_json["config"]["speechModel"], "Qwen3-ASR-0.6B");

    // 3. Test POST /voice/transcribe?language=zh
    let fake_wav = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00";
    let transcribe_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/transcribe?language=zh")
                .header("authorization", "Bearer voice-secret")
                .header("content-type", "audio/wav")
                .body(Body::from(fake_wav.as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(transcribe_resp.status(), StatusCode::OK);
    let tr_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(transcribe_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(tr_json["text"], "把 Project Name 改为 VoiceDemo 并保存");
    assert_eq!(tr_json["engine"], "openai-compatible");
    assert_eq!(tr_json["model"], "Qwen3-ASR-0.6B");
    assert!(tr_json["durationMs"].is_u64());

    assert_eq!(
        captured_auth.lock().await.as_deref(),
        Some("Bearer sk-speech-secret-123")
    );
    let mp_str = String::from_utf8_lossy(&captured_body.lock().await).to_string();
    assert!(mp_str.contains("name=\"file\"; filename=\"recording.wav\""));
    assert!(mp_str.contains("name=\"model\"\r\n\r\nQwen3-ASR-0.6B"));
    assert!(mp_str.contains("name=\"language\"\r\n\r\nzh"));

    // 4. Test POST /voice/dispatch with omitted `app` (auto-selects frontmost app) in preview mode
    let dispatch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/dispatch")
                .header("authorization", "Bearer voice-secret")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "text": "把 Project Name 改为 VoiceDemo 并保存",
                        "mode": "preview"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dispatch_resp.status(), StatusCode::OK);
    let disp_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(dispatch_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(disp_json["status"], "preview");
    assert_eq!(disp_json["telemetry"]["localFastPath"], true);
    assert!(!disp_json["steps"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn som_annotation_tile_diff_and_click_mark_dsl() {
    use base64::Engine as _;
    use skyglide_daemon::engine::som::encode_png_rgba;

    // 1. DSL grammar for click #N, double #N, right #N, move #N, hover #N
    assert_eq!(
        parse_dsl_line("click #3").unwrap(),
        DslCommand::ClickMark {
            mark_id: 3,
            kind: ClickSpec::Single
        }
    );
    assert_eq!(
        parse_dsl_line("click #2 double").unwrap(),
        DslCommand::ClickMark {
            mark_id: 2,
            kind: ClickSpec::Double
        }
    );
    assert_eq!(
        parse_dsl_line("right #4").unwrap(),
        DslCommand::ClickMark {
            mark_id: 4,
            kind: ClickSpec::Right
        }
    );
    assert_eq!(
        parse_dsl_line("move #1").unwrap(),
        DslCommand::MoveMark { mark_id: 1 }
    );
    assert_eq!(
        parse_dsl_line("hover #5").unwrap(),
        DslCommand::MoveMark { mark_id: 5 }
    );

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    // 2. First SoM observe on Acme Settings: valid PNG, marks populated, frameChanged=true
    let obs1 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            som: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert!(
        !obs1.som_marks.is_empty(),
        "expected AX interactive SoM marks"
    );
    assert!(obs1.som_image_base64.is_some());
    assert_eq!(obs1.som_grid_drawn, Some(false));
    let diff1 = obs1.pixel_diff.expect("pixelDiff should be present");
    assert!(diff1.frame_changed);
    assert_eq!(diff1.changed_ratio, 1.0);

    let som_img = base64::engine::general_purpose::STANDARD
        .decode(obs1.som_image_base64.as_ref().unwrap())
        .unwrap();
    assert_eq!(obs1.image_mime_type.as_deref(), Some("image/jpeg"));
    assert_eq!(obs1.image_width, Some(160));
    assert_eq!(obs1.image_height, Some(120));
    assert!(
        som_img.starts_with(&[0xFF, 0xD8, 0xFF]),
        "expected compact JPEG SOI header for SoM screenshot"
    );
    for mark in &obs1.som_marks {
        assert!(mark.center_x <= 999);
        assert!(mark.center_y <= 999);
        assert!(mark.width >= 1.0 && mark.height >= 1.0);
    }

    // 3. Second SoM observe on unchanged window -> frameChanged=false, changedRatio=0.0
    let obs2 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            som: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    let diff2 = obs2.pixel_diff.expect("pixelDiff should be present");
    assert!(!diff2.frame_changed);
    assert_eq!(diff2.changed_ratio, 0.0);
    assert!(diff2.changed_tiles.is_empty());

    // 4. Modify top-left 10x10 patch of window PNG -> partial tile change detected
    let mut patched = vec![0u8; 160 * 120 * 4];
    for px in patched.as_chunks_mut::<4>().0 {
        *px = [24, 30, 44, 255];
    }
    for y in 0..10 {
        for x in 0..10 {
            let idx = (y * 160 + x) * 4;
            patched[idx..idx + 4].copy_from_slice(&[255, 200, 40, 255]);
        }
    }
    let patched_png = encode_png_rgba(160, 120, &patched).unwrap();
    driver
        .state
        .write()
        .await
        .custom_png_by_window
        .insert(5001, patched_png);

    let obs3 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            som: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    let diff3 = obs3.pixel_diff.expect("pixelDiff should be present");
    assert!(diff3.frame_changed);
    assert!(diff3.changed_ratio > 0.0 && diff3.changed_ratio < 0.25);
    assert_eq!(diff3.changed_tile_count, 1);

    // 5. Sparse canvas surface automatically draws 10x10 normalized coordinate grid
    let canvas_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("CanvasStudio".to_string()),
                ..TargetSelector::default()
            },
            som: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert!(canvas_obs.som_marks.is_empty());
    assert_eq!(canvas_obs.som_grid_drawn, Some(true));
    assert!(canvas_obs.som_image_base64.is_some());

    // 6. Execute `click #1` and `hover #2` via local DSL task fast-path in drive mode
    let click_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "click #1".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(click_res.status, "ok");
    let hover_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "hover #2".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(hover_res.status, "ok");

    let actions = driver.recorded_actions().await;
    assert!(actions.iter().any(|a| a.kind.starts_with("click")));
    assert!(actions.iter().any(|a| a.kind == "move"));
}

#[tokio::test]
async fn interactive_approval_allow_deny_timeout_and_no_overlay_fallback() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig {
        control_token: Some("approval-token".to_string()),
        ..RuntimeConfig::default()
    };
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.safety.interactive_approval = true;
    cfg.safety.approval_timeout_ms = 5_000;
    let engine = test_engine(Arc::clone(&driver), cfg);
    // Prime accounts cache once before timing-sensitive approval assertions
    let _ = engine.status().await;

    // 1. No SSE overlay connected -> fail-closed safe refusal!
    assert_eq!(engine.sse_subscriber_count(), 0);
    let fallback_res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                submit: Some("Delete Account".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(fallback_res.status, "risky-action-blocked");

    // 2. Start real HTTP router & connect a real SSE subscriber on GET /events
    let app = build_router(Arc::clone(&engine));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let http_client = reqwest::Client::new();
    let sse_resp = http_client
        .get(format!("http://{addr}/events"))
        .bearer_auth("approval-token")
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    // Wait briefly for subscriber counter to register
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert_eq!(engine.sse_subscriber_count(), 1);

    // 3. interactiveApproval == false still fails closed even with SSE connected
    {
        engine.config.write().await.safety.interactive_approval = false;
    }
    let disabled_res = engine
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                submit: Some("Delete Account".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(disabled_res.status, "risky-action-blocked");

    // Re-enable interactiveApproval
    {
        engine.config.write().await.safety.interactive_approval = true;
    }

    // 4. Interactive DENY flow
    let mut events_rx = engine.subscribe_events();
    let engine_deny = Arc::clone(&engine);
    let deny_task = tokio::spawn(async move {
        engine_deny
            .apply(ApplyParams {
                selector: TargetSelector {
                    app: Some("Acme Settings".to_string()),
                    ..TargetSelector::default()
                },
                mode: Some(ExecutionMode::Background),
                spec: ApplySpec {
                    submit: Some("Delete Account".to_string()),
                    ..ApplySpec::default()
                },
                ..ApplyParams::default()
            })
            .await
            .unwrap()
    });

    // Wait for pendingApproval via GET /status
    let mut approval_id_deny = None;
    for _ in 0..40 {
        let st: Value = http_client
            .get(format!("http://{addr}/status"))
            .bearer_auth("approval-token")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(aid) = st["pendingApproval"]["approvalId"].as_str() {
            approval_id_deny = Some(aid.to_string());
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let aid_deny = approval_id_deny.expect("pendingApproval should appear in /status");

    let resp_deny = http_client
        .post(format!("http://{addr}/approval/respond"))
        .bearer_auth("approval-token")
        .json(&json!({ "approvalId": aid_deny, "decision": "deny" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp_deny.status(), StatusCode::OK);

    let deny_result = deny_task.await.unwrap();
    assert_eq!(deny_result.status, "approval_denied");
    assert!(
        !driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.target == "Delete Account")
    );

    // 5. Interactive ALLOW flow
    let engine_allow = Arc::clone(&engine);
    let allow_task = tokio::spawn(async move {
        engine_allow
            .apply(ApplyParams {
                selector: TargetSelector {
                    app: Some("Acme Settings".to_string()),
                    ..TargetSelector::default()
                },
                mode: Some(ExecutionMode::Background),
                spec: ApplySpec {
                    submit: Some("Delete Account".to_string()),
                    ..ApplySpec::default()
                },
                ..ApplyParams::default()
            })
            .await
            .unwrap()
    });

    let mut approval_id_allow = None;
    for _ in 0..40 {
        if let Some(info) = engine.pending_approval_info().await {
            approval_id_allow = Some(info.approval_id);
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let aid_allow = approval_id_allow.expect("pendingApproval should appear for allow test");
    let resp_allow = http_client
        .post(format!("http://{addr}/approval/respond"))
        .bearer_auth("approval-token")
        .json(&json!({ "approvalId": aid_allow, "decision": "allow" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp_allow.status(), StatusCode::OK);

    let allow_result = allow_task.await.unwrap();
    assert_eq!(allow_result.status, "ok");
    assert!(
        driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.target == "Delete Account")
    );

    // Verify SSE emitted both approval_request and approval_resolved
    let mut saw_req = false;
    let mut saw_res = false;
    while let Ok(ev) = events_rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" && v["kind"] == "approval_request" {
            saw_req = true;
        }
        if v["type"] == "overlay_hint" && v["kind"] == "approval_resolved" {
            saw_res = true;
        }
    }
    assert!(saw_req, "expected approval_request overlay hint");
    assert!(saw_res, "expected approval_resolved overlay hint");

    // 6. Timeout flow (using short timeout directly in config)
    {
        engine.config.write().await.safety.approval_timeout_ms = 120;
    }
    let timeout_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "key cmd+q".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(timeout_res.status, "approval_timeout");

    // 7. Dropping SSE client decrements subscriber count cleanly
    drop(sse_resp);
    for _ in 0..40 {
        if engine.sse_subscriber_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(engine.sse_subscriber_count(), 0);
}

#[tokio::test]
async fn cross_window_workflow_extract_interpolate_assert_and_stop_on_error() {
    use skyglide_daemon::engine::workflow::substitute_vars;
    use std::collections::HashMap;

    // 1. Verify single-pass literal substitution safety (no recursive re-expansion)
    let mut vars = HashMap::new();
    vars.insert("a".to_string(), "{{b}}".to_string());
    vars.insert("b".to_string(), "SHOULD_NOT_EXPAND".to_string());
    assert_eq!(substitute_vars("val={{a}}", &vars), "val={{b}}");

    // 2. Multi-window workflow via MCP `tools/call` (`op: "workflow"`)
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let app = build_router(Arc::clone(&engine));

    let wf_call = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 42,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "workflow",
                        "mode": "background",
                        "workflow": {
                            "name": "Copy member from Inventory to Acme Settings and Notes",
                            "stopOnError": true,
                            "steps": [
                                {
                                    "id": "read_inventory",
                                    "app": "Inventory",
                                    "op": "observe",
                                    "table": true,
                                    "extract": [
                                        { "var": "member", "from": "table_cell", "row": 0, "column": 0 },
                                        { "var": "role", "from": "table_cell", "row": 0, "column": "1" },
                                        { "var": "invFrame", "from": "frame" }
                                    ],
                                    "assert": {
                                        "contains": "Alice",
                                        "varEquals": ["member", "Alice"]
                                    }
                                },
                                {
                                    "id": "update_settings",
                                    "app": "Acme Settings",
                                    "op": "apply",
                                    "fields": [
                                        ["Project Name", "{{member}}-{{role}}"]
                                    ],
                                    "submit": "Apply Changes",
                                    "extract": [
                                        { "var": "savedName", "from": "field_value", "field": "Project Name" },
                                        { "var": "regexHit", "from": "tree_regex", "pattern": "Project Name\" = \"([^\"]+)\"" }
                                    ],
                                    "assert": {
                                        "contains": "{{member}}-{{role}}",
                                        "varEquals": ["savedName", "Alice-Admin"]
                                    }
                                },
                                {
                                    "id": "update_notes",
                                    "app": "Notes",
                                    "op": "act",
                                    "plan": [
                                        "replace-lines \"Status: draft\" \"Status: {{savedName}}\""
                                    ],
                                    "assert": {
                                        "contains": "Status: Alice-Admin",
                                        "notContains": "Status: draft"
                                    }
                                }
                            ]
                        }
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.clone().oneshot(wf_call).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 128)
        .await
        .unwrap();
    let rpc: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(rpc["result"]["isError"], false);
    let sc = &rpc["result"]["structuredContent"];
    assert_eq!(sc["status"], "ok");
    assert_eq!(sc["completedSteps"], 3);
    assert_eq!(sc["failedSteps"], 0);
    assert_eq!(sc["vars"]["member"], "Alice");
    assert_eq!(sc["vars"]["role"], "Admin");
    assert_eq!(sc["vars"]["savedName"], "Alice-Admin");
    assert_eq!(sc["vars"]["regexHit"], "Alice-Admin");
    assert!(!sc["vars"]["invFrame"].as_str().unwrap().is_empty());

    // 3. stopOnError=true halts on failing assertion before reaching step 2
    let fail_call = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 43,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "workflow",
                        "mode": "background",
                        "workflow": {
                            "name": "Stop on failed assertion",
                            "stopOnError": true,
                            "steps": [
                                {
                                    "id": "bad_assert",
                                    "app": "Inventory",
                                    "op": "observe",
                                    "assert": { "contains": "NON_EXISTENT_NEEDLE" }
                                },
                                {
                                    "id": "never_runs",
                                    "app": "Acme Settings",
                                    "op": "apply",
                                    "fields": [["Project Name", "SHOULD_NOT_RUN"]]
                                }
                            ]
                        }
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let fail_resp = app.clone().oneshot(fail_call).await.unwrap();
    assert_eq!(fail_resp.status(), StatusCode::OK);
    let fail_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(fail_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    let fsc = &fail_rpc["result"]["structuredContent"];
    assert_eq!(fsc["status"], "assertion-failed");
    assert_eq!(fsc["steps"].as_array().unwrap().len(), 1);
    assert_eq!(fsc["failedSteps"], 1);
}

#[tokio::test]
async fn human_takeover_guard_ignores_llm_wait_and_background_but_yields_during_drive_loop() {
    // 1. Moving mouse while mock SSE planner is thinking (BEFORE step 0 arrives) must NOT yield!
    let thinking_app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let stream = async_stream::stream! {
                tokio::time::sleep(Duration::from_millis(120)).await;
                let c1 = json!({
                    "choices": [{"delta": {"content": "click 500 500\ndone \"clicked after wait\"\n"}}]
                });
                yield Ok::<Event, Infallible>(Event::default().data(c1.to_string()));
            };
            Sse::new(stream)
        }),
    );
    let listener1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener1, thinking_app).await;
    });

    let driver1 = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg1 = RuntimeConfig::default();
    cfg1.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg1.planner.base_url = format!("http://{addr1}");
    cfg1.safety.mouse_takeover_threshold_px = 20.0;
    let engine1 = test_engine(Arc::clone(&driver1), cfg1);

    let mover1 = Arc::clone(&driver1);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        mover1.simulate_human_mouse_move(750.0, 620.0).await;
    });

    let res1 = engine1
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Inspect and click settings body".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        res1.status, "ok",
        "mouse movement during LLM planning wait must NOT trigger yielded_to_human: {:?}",
        res1.reason
    );
    assert_eq!(res1.telemetry.steps_dispatched, 1);

    // 2. Moving mouse AFTER step 0 dispatches (between step 0 and step 1) in `drive` mode DOES yield!
    let burst_app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let stream = async_stream::stream! {
                let c1 = json!({
                    "choices": [{"delta": {"content": "click 200 200\n"}}]
                });
                yield Ok::<Event, Infallible>(Event::default().data(c1.to_string()));
                tokio::time::sleep(Duration::from_millis(140)).await;
                let c2 = json!({
                    "choices": [{"delta": {"content": "click 800 800\ndone \"second step\"\n"}}]
                });
                yield Ok::<Event, Infallible>(Event::default().data(c2.to_string()));
            };
            Sse::new(stream)
        }),
    );
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener2, burst_app).await;
    });

    let driver2 = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg2 = RuntimeConfig::default();
    cfg2.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg2.planner.base_url = format!("http://{addr2}");
    cfg2.safety.mouse_takeover_threshold_px = 20.0;
    let engine2 = test_engine(Arc::clone(&driver2), cfg2);

    let mover2 = Arc::clone(&driver2);
    tokio::spawn(async move {
        // Wait until step 0 has executed, then simulate human grabbing the mouse!
        for _ in 0..40 {
            if !mover2.recorded_actions().await.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        mover2.simulate_human_mouse_move(1100.0, 820.0).await;
    });

    let res2 = engine2
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "Perform two sequential clicks".to_string(),
            mode: Some(ExecutionMode::Drive),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(res2.status, "yielded_to_human");
    assert_eq!(res2.telemetry.steps_dispatched, 1);

    // 3. Moving mouse during `background` AX mode must NEVER abort background AX automation!
    let driver3 = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg3 = RuntimeConfig::default();
    cfg3.safety.mouse_takeover_threshold_px = 10.0;
    let engine3 = test_engine(Arc::clone(&driver3), cfg3);
    driver3.simulate_human_mouse_move(950.0, 750.0).await;

    let bg_res = engine3
        .apply(ApplyParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            mode: Some(ExecutionMode::Background),
            spec: ApplySpec {
                enable: vec!["Auto Sync".to_string()],
                fields: vec![["Project Name".to_string(), "BgUndisturbed".to_string()]],
                submit: Some("Apply Changes".to_string()),
                ..ApplySpec::default()
            },
            ..ApplyParams::default()
        })
        .await
        .unwrap();
    assert_eq!(bg_res.status, "ok");
    assert_eq!(bg_res.telemetry.steps_dispatched, 3);
}

#[tokio::test]
async fn dock_desktop_menubar_virtual_surfaces_and_move_label() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let app = build_router(Arc::clone(&engine));

    // 1. Observe Dock via English and Chinese alias ("程序坞")
    for dock_alias in ["Dock", "程序坞"] {
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 101,
                    "method": "tools/call",
                    "params": {
                        "name": "skyglide",
                        "arguments": { "op": "observe", "app": dock_alias, "query": "Unity" }
                    }
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let rpc: Value = serde_json::from_slice(
            &axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rpc["result"]["isError"], false);
        let text = rpc["result"]["structuredContent"]["compactText"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("Unity"),
            "expected Unity in Dock observe: {text}"
        );
    }

    // 2. Observe Desktop and MenuBar
    for surface in ["Desktop", "桌面", "MenuBar", "菜单栏"] {
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 102,
                    "method": "tools/call",
                    "params": {
                        "name": "skyglide",
                        "arguments": { "op": "observe", "app": surface }
                    }
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let rpc: Value = serde_json::from_slice(
            &axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rpc["result"]["isError"], false, "surface {surface} failed");
    }

    // 3. `op: "act"` with `plan: "move Unity"` in preview, background, and drive modes
    let preview_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 103,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "act", "app": "Dock", "mode": "preview", "plan": "move Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let preview_resp = app.clone().oneshot(preview_req).await.unwrap();
    let preview_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(preview_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(preview_rpc["result"]["isError"], false);
    let step_detail = preview_rpc["result"]["structuredContent"]["steps"][0]["detail"]
        .as_str()
        .unwrap();
    assert!(
        step_detail.contains("652,872"),
        "expected Unity center (652,872) in preview detail, got: {step_detail}"
    );

    // Background mode (v1.8 Strict No-Foreground Contract) NEVER warps physical cursor
    // and NEVER draws foreground virtual pointer / highlight overlays; it routes via PID hover!
    let mut events_rx = engine.subscribe_events();
    let bg_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 104,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "act", "app": "Dock", "mode": "background", "plan": "move Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let bg_resp = app.clone().oneshot(bg_req).await.unwrap();
    let bg_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(bg_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bg_rpc["result"]["structuredContent"]["status"], "ok");
    assert!(
        !driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.kind == "move"),
        "background move Unity MUST NOT warp physical cursor"
    );
    let mut bg_overlay_pointer = false;
    while let Ok(ev) = events_rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint"
            && matches!(
                v["kind"].as_str(),
                Some("target_highlight" | "pointer_move")
            )
        {
            bg_overlay_pointer = true;
        }
    }
    assert!(
        !bg_overlay_pointer,
        "v1.8 background mode MUST NOT emit foreground pointer/highlight overlay hints"
    );

    // Drive mode glides virtual pointer overlay AND moves physical cursor to (652, 872)
    let drive_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 105,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "act", "app": "Dock", "mode": "drive", "plan": "move Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let drive_resp = app.clone().oneshot(drive_req).await.unwrap();
    let drive_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(drive_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(drive_rpc["result"]["structuredContent"]["status"], "ok");
    let mut saw_highlight = false;
    let mut saw_pointer = false;
    while let Ok(ev) = events_rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" && v["kind"] == "target_highlight" && v["label"] == "Unity" {
            saw_highlight = true;
        }
        if v["type"] == "overlay_hint"
            && v["kind"] == "pointer_move"
            && v["x"] == 652.0
            && v["y"] == 872.0
        {
            saw_pointer = true;
        }
    }
    assert!(
        saw_highlight,
        "expected target_highlight for Unity in drive mode"
    );
    assert!(
        saw_pointer,
        "expected pointer_move to Unity center (652, 872) in drive mode"
    );
    assert!(
        driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.kind == "move" && a.target == "652,872")
    );
}

#[tokio::test]
async fn drive_mode_and_global_shortcuts_route_via_hid_not_pid() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let app = build_router(Arc::clone(&engine));

    // 1. In `drive` mode, key + type + click all pass pid=None (kCGHIDEventTap)
    let drive_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 201,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "act",
                        "app": "Acme Settings",
                        "mode": "drive",
                        "plan": ["key cmd+space", "type \"Unity\"", "key return"]
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let resp = app.clone().oneshot(drive_req).await.unwrap();
    let rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(rpc["result"]["structuredContent"]["status"], "ok");

    let actions = driver.recorded_actions().await;
    let cmd_space = actions
        .iter()
        .find(|a| a.kind == "key" && a.target == "cmd+space")
        .expect("cmd+space recorded");
    assert_eq!(cmd_space.detail, "pid=None");
    let typed = actions
        .iter()
        .find(|a| a.kind == "type")
        .expect("type recorded");
    assert!(
        typed.detail.contains("pid=None"),
        "drive type must use pid=None: {}",
        typed.detail
    );
    let ret = actions
        .iter()
        .find(|a| a.kind == "key" && a.target == "return")
        .expect("return recorded");
    assert_eq!(ret.detail, "pid=None");

    // 2. In v1.8 `background` mode, focus-stealing global shortcut `cmd+space` is refused with
    //    `background_unavailable` (never stealing Spotlight focus), while app shortcut `cmd+k`
    //    routes cleanly via `CGEventPostToPid` (`pid=Some(1001)`).
    driver.state.write().await.actions.clear();
    let bg_guard_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 202,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "act",
                        "app": "Acme Settings",
                        "mode": "background",
                        "plan": ["key cmd+space"]
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let bg_guard_resp = app.clone().oneshot(bg_guard_req).await.unwrap();
    let bg_guard_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(bg_guard_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        bg_guard_rpc["result"]["structuredContent"]["status"],
        "background_unavailable"
    );
    assert_eq!(
        bg_guard_rpc["result"]["structuredContent"]["backgroundUnavailable"],
        true
    );

    let bg_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 203,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "act",
                        "app": "Acme Settings",
                        "mode": "background",
                        "plan": ["key cmd+k"]
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let bg_resp = app.clone().oneshot(bg_req).await.unwrap();
    let bg_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(bg_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(bg_rpc["result"]["structuredContent"]["status"], "ok");

    let bg_actions = driver.recorded_actions().await;
    let bg_cmd_k = bg_actions
        .iter()
        .find(|a| a.kind == "key" && a.target == "cmd+k")
        .unwrap();
    assert_eq!(bg_cmd_k.detail, "pid=Some(1001)");
}

#[tokio::test]
async fn apps_discovery_first_class_launch_and_layer0_fast_paths() {
    // 1. DSL parsing for `open`, `launch`, `move <label>`, `hover <label>`
    assert_eq!(
        parse_dsl_line("open Safari").unwrap(),
        DslCommand::Launch {
            app: "Safari".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line("launch Unity").unwrap(),
        DslCommand::Launch {
            app: "Unity".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line("move Unity").unwrap(),
        DslCommand::MoveTarget {
            target: "Unity".to_string()
        }
    );
    assert_eq!(
        parse_dsl_line(r#"hover "Auto Sync""#).unwrap(),
        DslCommand::MoveTarget {
            target: "Auto Sync".to_string()
        }
    );

    // 2. Layer 0 natural-language fast-path (Chinese & English)
    assert_eq!(
        try_parse_local_shortcut("打开 Unity").unwrap()[0],
        DslCommand::Launch {
            app: "Unity".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("启动 Unity 3D").unwrap()[0],
        DslCommand::Launch {
            app: "Unity 3D".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("帮我打开我电脑底部程序坞的 Unity 3D").unwrap()[0],
        DslCommand::Launch {
            app: "Unity 3D".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("打开程序坞里的 Unity").unwrap()[0],
        DslCommand::Launch {
            app: "Unity".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("移动到程序坞的 Unity 图标上").unwrap()[0],
        DslCommand::MoveTarget {
            target: "Unity".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("hover Unity on Dock").unwrap()[0],
        DslCommand::MoveTarget {
            target: "Unity".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("点击 Apply Changes").unwrap()[0],
        DslCommand::Invoke {
            target: "Apply Changes".to_string()
        }
    );

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let app = build_router(Arc::clone(&engine));

    // 3. `op: "apps"` with query finds Dock item `Unity` (`onDock: true`, `dockBounds` present)
    let apps_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 301,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "apps", "query": "Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let apps_resp = app.clone().oneshot(apps_req).await.unwrap();
    let apps_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(apps_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(apps_rpc["result"]["isError"], false);
    let found_apps = apps_rpc["result"]["structuredContent"]["apps"]
        .as_array()
        .unwrap();
    let unity = found_apps
        .iter()
        .find(|a| a["name"] == "Unity")
        .expect("Unity must be discovered via Dock");
    assert_eq!(unity["onDock"], true);
    assert!(unity["dockBounds"]["width"].as_f64().unwrap() > 0.0);

    // 4. `op: "launch"` preview on Dock item Unity resolves `dock_ax` cleanly
    let launch_preview = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 302,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "launch", "app": "Unity", "mode": "preview" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let lp_resp = app.clone().oneshot(launch_preview).await.unwrap();
    let lp_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(lp_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(lp_rpc["result"]["isError"], false);
    let lsc = &lp_rpc["result"]["structuredContent"];
    assert_eq!(lsc["status"], "preview");
    assert_eq!(lsc["launchedVia"], "dock_ax");
    assert_eq!(lsc["resolvedName"], "Unity");
    assert!(driver.recorded_actions().await.is_empty());

    // 5. `op: "launch"` in Active Foreground (`drive`) mode on "Unity 3D" presses Dock item "Unity" via AXPress!
    let launch_drive = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 303,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "launch", "app": "Unity 3D", "mode": "drive" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let lb_resp = app.clone().oneshot(launch_drive).await.unwrap();
    let lb_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(lb_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(lb_rpc["result"]["structuredContent"]["status"], "ok");
    assert_eq!(
        lb_rpc["result"]["structuredContent"]["launchedVia"],
        "dock_ax"
    );
    assert!(
        driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.kind == "press" && a.target == "Unity")
    );

    // 6. `op: "launch"` for non-Dock installed app Calculator uses `open_app` in `drive` mode
    //    and non-interfering `background_launch` in `background` mode!
    let launch_calc = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 304,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "launch", "app": "Calculator", "mode": "drive" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let lc_resp = app.clone().oneshot(launch_calc).await.unwrap();
    let lc_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(lc_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(lc_rpc["result"]["structuredContent"]["status"], "ok");
    assert_eq!(
        lc_rpc["result"]["structuredContent"]["launchedVia"],
        "open_app"
    );

    let launch_calc_bg = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 305,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "launch", "app": "Calculator", "mode": "background" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let lcb_resp = app.clone().oneshot(launch_calc_bg).await.unwrap();
    let lcb_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(lcb_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(lcb_rpc["result"]["structuredContent"]["status"], "ok");
    assert_eq!(
        lcb_rpc["result"]["structuredContent"]["launchedVia"],
        "background_launch"
    );

    // 7. Layer 0 `op: "task"` fast-path with omitted `app`: launch & hover Dock run with 0 LLM calls!
    let task_launch = engine
        .run_task(TaskParams {
            goal: "打开程序坞里的 Unity".to_string(),
            mode: Some(ExecutionMode::Preview),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(task_launch.status, "preview");
    assert!(task_launch.telemetry.local_fast_path);
    assert_eq!(task_launch.telemetry.planner_rounds, 0);

    let task_hover = engine
        .run_task(TaskParams {
            goal: "移动到程序坞的 Unity 图标上".to_string(),
            mode: Some(ExecutionMode::Preview),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(task_hover.status, "preview");
    assert!(task_hover.telemetry.local_fast_path);
    assert_eq!(task_hover.telemetry.planner_rounds, 0);
    assert!(
        task_hover.steps[0]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("652,872")
    );
}

#[tokio::test]
async fn mcp_forgiving_normalization_workflow_mode_inheritance_and_default_mode() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let app = build_router(Arc::clone(&engine));

    // 1. `pid` as integer, string, or numeric `app` string
    for args in [
        json!({ "op": "observe", "pid": 1001 }),
        json!({ "op": "observe", "pid": "1001" }),
        json!({ "op": "observe", "app": "1001" }),
    ] {
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 401,
                    "method": "tools/call",
                    "params": { "name": "skyglide", "arguments": args }
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let rpc: Value = serde_json::from_slice(
            &axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rpc["result"]["isError"], false);
        assert_eq!(rpc["result"]["structuredContent"]["app"]["pid"], 1001);
    }

    // 2. Workflow as JSON string of bare step array + top-level `mode: "drive"` inherited into `act` step!
    let wf_str_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 402,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": {
                        "op": "workflow",
                        "mode": "drive",
                        "workflow": "[{\"app\":\"Dock\",\"op\":\"act\",\"plan\":\"move Unity\"}]"
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let wf_resp = app.clone().oneshot(wf_str_req).await.unwrap();
    let wf_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(wf_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(wf_rpc["result"]["isError"], false);
    let wf_sc = &wf_rpc["result"]["structuredContent"];
    assert_eq!(wf_sc["status"], "ok");
    assert_eq!(wf_sc["mode"], "drive");
    assert_eq!(wf_sc["steps"][0]["status"], "ok");
    assert_eq!(wf_sc["steps"][0]["output"]["mode"], "drive");
    assert!(
        driver
            .recorded_actions()
            .await
            .iter()
            .any(|a| a.kind == "move" && a.target == "652,872"),
        "top-level mode=drive must be inherited by act step and actually move cursor"
    );

    // 3. Workflow as bare array and as top-level `steps`
    for args in [
        json!({ "op": "workflow", "mode": "background", "workflow": [{ "app": "Dock", "op": "observe", "query": "Unity" }] }),
        json!({ "op": "workflow", "mode": "background", "steps": [{ "app": "Dock", "op": "observe", "query": "Unity" }] }),
    ] {
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 403,
                    "method": "tools/call",
                    "params": { "name": "skyglide", "arguments": args }
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let rpc: Value = serde_json::from_slice(
            &axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rpc["result"]["isError"], false);
        assert_eq!(rpc["result"]["structuredContent"]["status"], "ok");
    }

    // 4. Omitting `mode` respects daemon `defaultMode`, while explicit `mode` overrides it
    engine.config.write().await.safety.default_mode = ExecutionMode::Background;
    let default_mode_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 404,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "act", "app": "Dock", "plan": "move Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let dm_resp = app.clone().oneshot(default_mode_req).await.unwrap();
    let dm_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(dm_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(dm_rpc["result"]["structuredContent"]["mode"], "background");
    assert_eq!(dm_rpc["result"]["structuredContent"]["status"], "ok");

    let override_req = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0",
                "id": 405,
                "method": "tools/call",
                "params": {
                    "name": "skyglide",
                    "arguments": { "op": "act", "app": "Dock", "mode": "preview", "plan": "move Unity" }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let ov_resp = app.clone().oneshot(override_req).await.unwrap();
    let ov_rpc: Value = serde_json::from_slice(
        &axum::body::to_bytes(ov_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(ov_rpc["result"]["structuredContent"]["mode"], "preview");
    assert_eq!(ov_rpc["result"]["structuredContent"]["status"], "preview");
}

fn make_test_wav(
    sample_rate: u32,
    channels: u16,
    pcm16_samples: &[i16],
    extra_fllr: bool,
) -> Vec<u8> {
    let data_bytes = (pcm16_samples.len() * 2) as u32;
    let fllr_bytes: u32 = if extra_fllr { 16 } else { 0 };
    let riff_size = 36 + data_bytes + if extra_fllr { 8 + fllr_bytes } else { 0 };
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity((riff_size + 8) as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    if extra_fllr {
        out.extend_from_slice(b"FLLR");
        out.extend_from_slice(&fllr_bytes.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in pcm16_samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[test]
fn voice_wav_decoder_handles_mono_stereo_resample_and_fllr_chunks() {
    use skyglide_daemon::engine::voice_presets::decode_wav_to_16k_mono_f32;

    // 1. 16kHz mono with afconvert-style FLLR chunk
    let mono_wav = make_test_wav(16_000, 1, &[0, 16_384, -16_384, 32_767], true);
    let decoded = decode_wav_to_16k_mono_f32(&mono_wav).unwrap();
    assert_eq!(decoded.len(), 4);
    assert!((decoded[0] - 0.0).abs() < 1e-4);
    assert!((decoded[1] - 0.5).abs() < 1e-4);
    assert!((decoded[2] + 0.5).abs() < 1e-4);

    // 2. 32kHz stereo -> downmixed mono and resampled to 16kHz (~half frame count)
    let mut stereo_samples = Vec::new();
    for _ in 0..320 {
        stereo_samples.push(16_384i16); // L = +0.5
        stereo_samples.push(0i16); // R = 0.0 -> mono avg = +0.25
    }
    let stereo_wav = make_test_wav(32_000, 2, &stereo_samples, false);
    let resampled = decode_wav_to_16k_mono_f32(&stereo_wav).unwrap();
    assert_eq!(resampled.len(), 160);
    assert!((resampled[10] - 0.25).abs() < 1e-3);

    // 3. Invalid WAV fails cleanly
    assert!(decode_wav_to_16k_mono_f32(b"not a wav").is_err());
}

#[test]
fn voice_asr_response_parser_supports_json_single_and_multiline_ndjson_and_plain() {
    use skyglide_daemon::engine::voice_presets::parse_asr_response_text;

    // Standard OpenAI JSON
    assert_eq!(
        parse_asr_response_text(r#"{"text": "open Unity"}"#, Some("application/json")),
        "open Unity"
    );

    // Single-line mlx_audio.server NDJSON
    assert_eq!(
        parse_asr_response_text(
            "{\"text\":\"打开 Unity。\",\"segments\":[{\"text\":\"打开 Unity。\"}]}\n",
            Some("application/x-ndjson")
        ),
        "打开 Unity。"
    );

    // Multi-line incremental NDJSON
    assert_eq!(
        parse_asr_response_text(
            "{\"text\":\"open\"}\n{\"text\":\"Unity\"}\n",
            Some("application/x-ndjson")
        ),
        "open Unity"
    );

    // Multi-line cumulative NDJSON (final frame includes accumulated text)
    assert_eq!(
        parse_asr_response_text(
            "{\"text\":\"打开\"}\n{\"text\":\"打开 Unity\"}\n",
            Some("application/x-ndjson")
        ),
        "打开 Unity"
    );

    // Plain text fallback
    assert_eq!(
        parse_asr_response_text("  hello world  ", Some("text/plain")),
        "hello world"
    );
}

#[test]
fn voice_preset_catalog_quality_and_url_security() {
    use skyglide_daemon::config::SpeechConfig;
    use skyglide_daemon::engine::voice_presets::{
        WHISPER_CATALOG, discovered_preset_id, evaluate_discovered_quality,
        evaluate_whisper_quality, validate_download_url,
    };

    assert_eq!(
        SpeechConfig::normalize_voice_engine("local-whisper"),
        "local-whisper"
    );
    assert_eq!(SpeechConfig::normalize_speech_language("zh"), "zh-CN");
    assert_eq!(
        SpeechConfig::normalize_speech_language("zh-Hant-TW"),
        "zh-TW"
    );
    assert_eq!(SpeechConfig::normalize_speech_language("ru-RU"), "ru");

    assert_eq!(
        discovered_preset_id(17861, "mlx-community/Qwen3-ASR-0.6B-8bit"),
        "discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit"
    );

    // Language-aware quality scoring for discovered Qwen3-ASR vs Whisper tiers
    assert_eq!(
        evaluate_discovered_quality("mlx-community/Qwen3-ASR-0.6B-8bit", "zh-CN"),
        "excellent"
    );
    assert_eq!(
        evaluate_discovered_quality("mlx-community/Qwen3-ASR-0.6B-8bit", "ru"),
        "good"
    );
    assert_eq!(
        evaluate_whisper_quality(&WHISPER_CATALOG[0], "ru"),
        "excellent"
    );
    assert_eq!(evaluate_whisper_quality(&WHISPER_CATALOG[1], "en"), "good");
    assert_eq!(evaluate_whisper_quality(&WHISPER_CATALOG[2], "en"), "basic");

    // Strict HTTPS enforcement unless loopback test override
    assert!(
        validate_download_url(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
            false
        )
        .is_ok()
    );
    assert!(validate_download_url("http://example.com/model.bin", false).is_err());
    assert!(validate_download_url("http://127.0.0.1:9999/model.bin", false).is_err());
    assert!(validate_download_url("http://127.0.0.1:9999/model.bin", true).is_ok());
}

#[tokio::test]
async fn voice_presets_discovery_activation_ndjson_transcribe_download_and_delete() {
    use axum::routing::get;
    use skyglide_daemon::engine::voice_presets::VoicePresetManager;

    let auth_header_seen = Arc::new(AtomicUsize::new(0));
    let auth_flag = Arc::clone(&auth_header_seen);

    // Mock local mlx_audio.server + mock Whisper file server
    let mock_server = Router::new()
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "object": "list",
                    "data": [{ "id": "mlx-community/Qwen3-ASR-0.6B-8bit", "object": "model" }]
                }))
            }),
        )
        .route(
            "/v1/audio/transcriptions",
            post(move |headers: axum::http::HeaderMap, _body: axum::body::Bytes| {
                let auth_flag = Arc::clone(&auth_flag);
                async move {
                    if headers.contains_key("authorization") {
                        auth_flag.fetch_add(1, Ordering::SeqCst);
                    }
                    (
                        StatusCode::OK,
                        [("content-type", "application/x-ndjson")],
                        "{\"text\":\"打开 Unity。\",\"segments\":[{\"text\":\"打开 Unity。\"}]}\n",
                    )
                }
            }),
        )
        .route(
            "/models/ggml-tiny-q5_1.bin",
            get(|| async {
                (
                    StatusCode::OK,
                    [("content-type", "application/octet-stream")],
                    vec![0x42u8; 4096],
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_server).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "skyglide-voice-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let discovery_url = format!("http://{}/v1", mock_addr);
    let download_base = format!("http://{}/models", mock_addr);

    let manager = Arc::new(VoicePresetManager::with_test_overrides(
        tmp_dir.clone(),
        Some(vec![discovery_url.clone()]),
        Some(download_base),
    ));

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.planner.auto_prewarm = false;
    let engine = Arc::new(SkyGlideEngine::with_voice_presets(
        driver,
        Arc::new(RwLock::new(cfg)),
        manager,
    ));
    let app = build_router(Arc::clone(&engine));

    // 1. Auto-discover local service via GET /voice/presets?refresh=true&lang=zh-CN
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/voice/presets?refresh=true&lang=zh-CN")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let presets_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1024 * 128)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(presets_json["discoveredCount"], 1);
    let presets_arr = presets_json["presets"].as_array().unwrap();
    let discovered = presets_arr
        .iter()
        .find(|p| p["kind"] == "discovered-local")
        .expect("discovered local preset missing");
    assert_eq!(discovered["quality"], "excellent");
    assert_eq!(discovered["modelId"], "mlx-community/Qwen3-ASR-0.6B-8bit");
    let discovered_id = discovered["id"].as_str().unwrap().to_string();

    // 2. Activate discovered preset
    let act_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/voice/presets/{discovered_id}/activate"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(act_resp.status(), StatusCode::OK);
    let act_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(act_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(act_json["ok"], true);
    assert_eq!(act_json["config"]["voiceEngine"], "openai-compatible");
    assert_eq!(act_json["config"]["speechBaseUrl"], discovery_url);

    // 3. Transcribe WAV via POST /voice/transcribe -> NDJSON parsed & Authorization omitted
    let wav = make_test_wav(16_000, 1, &[0i16; 1600], false);
    let tr_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/transcribe?language=zh")
                .header("content-type", "audio/wav")
                .body(Body::from(wav))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tr_resp.status(), StatusCode::OK);
    let tr_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(tr_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(tr_json["ok"], true);
    assert_eq!(tr_json["text"], "打开 Unity。");
    assert_eq!(tr_json["engine"], "openai-compatible");
    assert_eq!(auth_header_seen.load(Ordering::SeqCst), 0);

    // 4. Download mock Whisper Tiny preset -> wait until ready & auto-activated
    let dl_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/presets/whisper-tiny-q5_1/download")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"autoActivate":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_resp.status(), StatusCode::ACCEPTED);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ready = false;
    while Instant::now() < deadline {
        let state = engine.list_voice_presets(false, None).await;
        if let Some(p) = state.presets.iter().find(|p| p.id == "whisper-tiny-q5_1")
            && p.status == "ready"
            && p.active
        {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert!(
        ready,
        "mock whisper-tiny-q5_1 download did not reach ready+active"
    );
    assert!(tmp_dir.join("ggml-tiny-q5_1.bin").is_file());

    // 5. Delete downloaded preset -> removes file and falls back to apple-speech
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/voice/presets/whisper-tiny-q5_1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    let del_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(del_resp.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(del_json["deleted"], true);
    assert_eq!(del_json["config"]["voiceEngine"], "apple");
    assert_eq!(del_json["config"]["voicePresetId"], "apple-speech");
    assert!(!tmp_dir.join("ggml-tiny-q5_1.bin").exists());

    // 6. Activating an undownloaded local-whisper preset returns 400
    let missing_act = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/presets/whisper-tiny-q5_1/activate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_act.status(), StatusCode::BAD_REQUEST);

    server_handle.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn voice_config_sync_preserves_activated_discovered_and_cloud_presets() {
    use skyglide_daemon::engine::voice_presets::VoicePresetManager;

    let tmp_dir = std::env::temp_dir().join(format!(
        "skyglide-voice-reconcile-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let manager = Arc::new(VoicePresetManager::with_test_overrides(
        tmp_dir.clone(),
        Some(vec![]),
        None,
    ));

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.planner.auto_prewarm = false;
    let engine = Arc::new(SkyGlideEngine::with_voice_presets(
        driver,
        Arc::new(RwLock::new(cfg)),
        manager,
    ));
    let app = build_router(Arc::clone(&engine));

    // 1. Stale POST /config with discovered:17861 preset ID + default 8000 URL/model
    //    must reconcile cleanly to 17861 + mlx-community/Qwen3-ASR-0.6B-8bit.
    let resp1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/config")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "voiceEngine": "openai-compatible",
                        "voicePresetId": "discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit",
                        "speechBaseUrl": "http://127.0.0.1:8000/v1",
                        "speechModel": "Qwen3-ASR-0.6B"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp1.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body1["voiceEngine"], "openai-compatible");
    assert_eq!(
        body1["voicePresetId"],
        "discovered:17861:mlx-community--Qwen3-ASR-0.6B-8bit"
    );
    assert_eq!(body1["speechBaseUrl"], "http://127.0.0.1:17861/v1");
    assert_eq!(body1["speechModel"], "mlx-community/Qwen3-ASR-0.6B-8bit");
    assert_eq!(body1["activeVoiceLabel"], "Qwen3-ASR-0.6B (17861)");

    // 2. Fixed cloud preset reconciles to Groq URL & model even if stale defaults were posted.
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/config")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "voiceEngine": "openai-compatible",
                        "voicePresetId": "cloud-groq-whisper-v3-turbo",
                        "speechBaseUrl": "http://127.0.0.1:8000/v1",
                        "speechModel": "Qwen3-ASR-0.6B"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp2.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body2["speechBaseUrl"], "https://api.groq.com/openai/v1");
    assert_eq!(body2["speechModel"], "whisper-large-v3-turbo");

    // 3. cloud-custom preserves explicit user baseUrl and model untouched.
    let resp3 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/config")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "voiceEngine": "openai-compatible",
                        "voicePresetId": "cloud-custom",
                        "speechBaseUrl": "https://asr.example.com/v1",
                        "speechModel": "my-custom-asr"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
    let body3: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp3.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body3["speechBaseUrl"], "https://asr.example.com/v1");
    assert_eq!(body3["speechModel"], "my-custom-asr");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn nl_target_cleaning_spatial_hints_bilingual_aliases_and_disambiguation() {
    use skyglide_daemon::engine::dsl::{
        SpatialHint, clean_target_with_hint, extract_spatial_hint, infer_surface_from_goal,
    };
    use skyglide_daemon::engine::executor::{EngineEvent, LaunchParams};
    use skyglide_daemon::platform::{PlatformDriver, Rect, canonical_open_name};

    // 1. Natural-language target cleaning & spatial hint extraction
    let c_unity = clean_target_with_hint("菜单底部的Unity 3D软件。");
    assert_eq!(c_unity.target, "Unity 3D");
    assert_eq!(c_unity.hint, SpatialHint::PreferDock);

    let c_en_dock = clean_target_with_hint("Unity 3D from the bottom dock");
    assert_eq!(c_en_dock.target, "Unity 3D");
    assert_eq!(c_en_dock.hint, SpatialHint::PreferDock);

    let c_desktop = clean_target_with_hint("桌面的备忘录图标");
    assert_eq!(c_desktop.target, "备忘录");
    assert_eq!(c_desktop.hint, SpatialHint::PreferDesktop);

    // Protect brand names starting with `dock` or `app `
    assert_eq!(clean_target_with_hint("Docker").target, "Docker");
    assert_eq!(clean_target_with_hint("App Store").target, "App Store");

    // 2. Layer 0 shortcut parsing for real voice utterances (Chinese & English)
    assert_eq!(
        try_parse_local_shortcut("帮我打开菜单底部的Unity 3D软件。").unwrap()[0],
        DslCommand::Launch {
            app: "Unity 3D".to_string()
        }
    );
    assert_eq!(
        extract_spatial_hint("帮我打开菜单底部的Unity 3D软件。"),
        SpatialHint::PreferDock
    );
    assert_eq!(
        try_parse_local_shortcut("打开程序坞的微信").unwrap()[0],
        DslCommand::Launch {
            app: "微信".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("打开谷歌浏览器").unwrap()[0],
        DslCommand::Launch {
            app: "谷歌浏览器".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("启动终端").unwrap()[0],
        DslCommand::Launch {
            app: "终端".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("打开系统设置").unwrap()[0],
        DslCommand::Launch {
            app: "系统设置".to_string()
        }
    );
    assert_eq!(
        try_parse_local_shortcut("移动到下面程序坞的 Unity3D 图标").unwrap()[0],
        DslCommand::MoveTarget {
            target: "Unity3D".to_string()
        }
    );
    assert_eq!(
        infer_surface_from_goal("移动到下面程序坞的 Unity3D 图标"),
        Some("Dock")
    );
    assert_eq!(
        try_parse_local_shortcut("移动到菜单底部的Unity 3D图标").unwrap()[0],
        DslCommand::MoveTarget {
            target: "Unity 3D".to_string()
        }
    );
    assert_eq!(
        infer_surface_from_goal("移动到菜单底部的Unity 3D图标"),
        Some("Dock")
    );
    assert_eq!(
        try_parse_local_shortcut("open Unity 3D from the bottom dock").unwrap()[0],
        DslCommand::Launch {
            app: "Unity 3D".to_string()
        }
    );
    assert_eq!(
        extract_spatial_hint("open Unity 3D from the bottom dock"),
        SpatialHint::PreferDock
    );

    // Canonical open -a fallback never passes raw NL modifiers
    assert_eq!(canonical_open_name("菜单底部的Unity 3D"), "Unity 3D");
    assert_eq!(canonical_open_name("谷歌浏览器"), "Google Chrome");
    assert_eq!(canonical_open_name("系统设置"), "System Settings");
    assert_eq!(canonical_open_name("终端"), "Terminal");

    // 3. Ranked fuzzy resolver + bilingual aliases + disambiguation ("Unity Hub" vs "Unity")
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    {
        let mut st = driver.state.write().await;
        st.installed_apps.extend([
            (
                "Unity Hub".to_string(),
                "/Applications/Unity Hub.app".to_string(),
            ),
            (
                "Google Chrome".to_string(),
                "/Applications/Google Chrome.app".to_string(),
            ),
            (
                "Terminal".to_string(),
                "/System/Applications/Utilities/Terminal.app".to_string(),
            ),
            (
                "System Settings".to_string(),
                "/System/Applications/System Settings.app".to_string(),
            ),
            ("WeChat".to_string(), "/Applications/WeChat.app".to_string()),
            ("WeCom".to_string(), "/Applications/WeCom.app".to_string()),
        ]);
        // Also place WeChat on Dock to verify PreferDock + bilingual alias
        if let Some(dock_win) = st.windows.iter_mut().find(|w| w.app.name == "Dock") {
            dock_win.root.children[0].children.push(AxNode {
                path: "dock.0.3".to_string(),
                role: "AXDockItem".to_string(),
                subrole: Some("AXApplicationDockItem".to_string()),
                title: Some("WeChat".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 700.0,
                    y: 848.0,
                    width: 48.0,
                    height: 48.0,
                }),
                actions: vec!["AXPress".to_string()],
                ..AxNode::default()
            });
        }
    }

    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());
    let mut events_rx = engine.subscribe_events();

    // 3a. Reproduced live voice failure: "帮我打开菜单底部的Unity 3D软件。" -> resolves Dock "Unity"!
    let task_unity = engine
        .run_task(TaskParams {
            goal: "帮我打开菜单底部的Unity 3D软件。".to_string(),
            mode: Some(ExecutionMode::Preview),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(task_unity.status, "preview");
    assert!(task_unity.telemetry.local_fast_path);
    assert_eq!(task_unity.telemetry.planner_rounds, 0);
    assert_eq!(task_unity.steps[0].target, "Unity");
    assert!(
        task_unity.steps[0]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("Dock item \"Unity\"")
    );

    // Verify RunStarted -> Step -> RunFinished events were all emitted cleanly for Layer 0 launch!
    let mut saw_run_started = false;
    let mut saw_step = false;
    let mut saw_run_finished = false;
    while let Ok(ev) = events_rx.try_recv() {
        match ev {
            EngineEvent::RunStarted { run_id, .. } if run_id == task_unity.run_id => {
                saw_run_started = true;
            }
            EngineEvent::Step { run_id, step, .. } if run_id == task_unity.run_id => {
                assert_eq!(step.index, 0);
                saw_step = true;
            }
            EngineEvent::RunFinished { record } if record.run_id == task_unity.run_id => {
                saw_run_finished = true;
            }
            _ => {}
        }
    }
    assert!(
        saw_run_started && saw_step && saw_run_finished,
        "Layer 0 launch must emit RunStarted, Step, and RunFinished so UI liveSteps resets cleanly"
    );

    // 3b. Direct op: "launch" with raw spatial phrase cleans & resolves Dock "Unity"
    let launch_dirty = engine
        .launch(LaunchParams {
            app: "菜单底部的Unity 3D".to_string(),
            mode: Some(ExecutionMode::Preview),
            via_dock: None,
            ..LaunchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(launch_dirty.status, "preview");
    assert_eq!(launch_dirty.resolved_name, "Unity");
    assert_eq!(launch_dirty.launched_via, "dock_ax");

    // 3c. Disambiguation: "Unity Hub" MUST beat Dock "Unity"!
    let launch_hub = engine
        .launch(LaunchParams {
            app: "Unity Hub".to_string(),
            mode: Some(ExecutionMode::Background),
            via_dock: None,
            ..LaunchParams::default()
        })
        .await
        .unwrap();
    assert_eq!(launch_hub.status, "ok");
    assert_eq!(launch_hub.resolved_name, "Unity Hub");
    assert_eq!(launch_hub.launched_via, "background_launch");

    // 3d. Bilingual aliases via Layer 0 task
    for (goal, expected_name, expected_via) in [
        ("打开程序坞的微信", "WeChat", "dock_ax"),
        ("打开谷歌浏览器", "Google Chrome", "open_app"),
        ("启动终端", "Terminal", "open_app"),
        ("打开系统设置", "System Settings", "open_app"),
        ("open Unity 3D from the bottom dock", "Unity", "dock_ax"),
    ] {
        let res = engine
            .run_task(TaskParams {
                goal: goal.to_string(),
                mode: Some(ExecutionMode::Preview),
                ..TaskParams::default()
            })
            .await
            .unwrap();
        assert_eq!(res.status, "preview", "goal `{goal}` failed");
        assert!(res.telemetry.local_fast_path, "goal `{goal}` skipped L0");
        assert_eq!(res.telemetry.planner_rounds, 0);
        assert_eq!(
            res.steps[0].target, expected_name,
            "goal `{goal}` resolved wrong app"
        );
        assert!(
            res.summary.as_deref().unwrap_or("").contains(expected_via),
            "goal `{goal}` expected via {expected_via}, got {:?}",
            res.summary
        );
    }

    // 3e. Hover Dock item with spatial cue & edition suffix
    for hover_goal in [
        "移动到下面程序坞的 Unity3D 图标",
        "移动到菜单底部的Unity 3D图标",
    ] {
        let hres = engine
            .run_task(TaskParams {
                goal: hover_goal.to_string(),
                mode: Some(ExecutionMode::Preview),
                ..TaskParams::default()
            })
            .await
            .unwrap();
        assert_eq!(hres.status, "preview");
        assert!(hres.telemetry.local_fast_path);
        assert_eq!(hres.telemetry.planner_rounds, 0);
        assert!(
            hres.steps[0]
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("652,872"),
            "hover `{hover_goal}` did not resolve Dock Unity bounds: {:?}",
            hres.steps[0].detail
        );
    }

    // 3f. op: "apps" with dirty NL query and Chinese alias
    let apps_unity = driver
        .discover_apps(Some("菜单底部的Unity 3D"), true)
        .await
        .unwrap();
    assert_eq!(apps_unity.first().map(|a| a.name.as_str()), Some("Unity"));
    let apps_chrome = driver
        .discover_apps(Some("谷歌浏览器"), true)
        .await
        .unwrap();
    assert_eq!(
        apps_chrome.first().map(|a| a.name.as_str()),
        Some("Google Chrome")
    );
}

#[tokio::test]
async fn layer0_miss_escalates_to_layer1_with_apps_context_and_self_corrects() {
    #[derive(Clone)]
    struct MockAgentFallbackState {
        round: Arc<AtomicUsize>,
        prompts: Arc<Mutex<Vec<String>>>,
    }

    async fn mock_chat_completions(
        State(st): State<MockAgentFallbackState>,
        Json(body): Json<Value>,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let user_prompt = body["messages"]
            .as_array()
            .and_then(|arr| arr.iter().rfind(|m| m["role"] == "user"))
            .and_then(|m| m["content"].as_str())
            .unwrap_or("")
            .to_string();
        st.prompts.lock().await.push(user_prompt.clone());
        let r = st.round.fetch_add(1, Ordering::SeqCst) + 1;

        let stream = async_stream::stream! {
            if user_prompt.contains("不存在的神秘按钮") {
                let c = json!({
                    "choices": [{"delta": {"content": "invoke \"Apply Changes\"\ndone \"resolved button via layer1\"\n"}}]
                });
                yield Ok(Event::default().data(c.to_string()));
            } else if r == 1 {
                // Round 1 intentionally emits a wrong app name followed by `done` to verify
                // Layer 1 catches the error, cancels trailing `done`, and self-corrects on Round 2!
                let c = json!({
                    "choices": [{"delta": {"content": "launch \"UnrealEngine3D\"\ndone \"should not stop on error\"\n"}}]
                });
                yield Ok(Event::default().data(c.to_string()));
            } else {
                // Round 2 sees the error + Dock items and launches the exact Dock item "Unity"!
                let c = json!({
                    "choices": [{"delta": {"content": "launch \"Unity\"\ndone \"launched Unity via agent self-correction\"\n"}}]
                });
                yield Ok(Event::default().data(c.to_string()));
            }
        };
        Sse::new(stream)
    }

    let state = MockAgentFallbackState {
        round: Arc::new(AtomicUsize::new(0)),
        prompts: Arc::new(Mutex::new(Vec::new())),
    };
    let mock_app = Router::new()
        .route("/chat/completions", post(mock_chat_completions))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.planner.base_url = format!("http://{addr}");
    cfg.planner.model = "mock-agent-self-correct".to_string();
    let engine = test_engine(Arc::clone(&driver), cfg);

    // 1. Colloquial description with NO hardcoded alias:
    //    Layer 0 MUST NOT fail-fast with `open -a`; it escalates to Layer 1 with Dock/Apps context,
    //    and Layer 1 self-corrects from Round 1 error to Round 2 `launch "Unity"`.
    let res = engine
        .run_task(TaskParams {
            goal: "帮我打开那个做3D游戏开发的引擎".to_string(),
            mode: Some(ExecutionMode::Drive),
            rounds: Some(4),
            ..TaskParams::default()
        })
        .await
        .unwrap();

    assert_eq!(res.status, "ok");
    assert!(!res.telemetry.local_fast_path);
    assert_eq!(res.telemetry.planner_rounds, 2);
    assert_eq!(
        res.summary.as_deref(),
        Some("launched Unity via agent self-correction")
    );

    // Verify Layer 0 NEVER called `open -a` on the raw Chinese description!
    let actions = driver.recorded_actions().await;
    assert!(
        !actions.iter().any(|a| a.kind == "launch_open"),
        "Layer 0 must never shell out `open -a` on unverified NL descriptions when planner is ready"
    );
    assert!(
        actions
            .iter()
            .any(|a| a.kind == "press" && a.target == "Unity"),
        "Layer 1 Round 2 must launch Dock item Unity via AXPress"
    );

    // Verify prompts received by Layer 1 Round 1 & Round 2
    let prompts = state.prompts.lock().await.clone();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[0].contains("Available Dock / Running / Installed Apps:")
            && prompts[0].contains("Dock items: Finder, Unity, Safari"),
        "Round 1 prompt must include real Dock items, got:\n{}",
        prompts[0]
    );
    assert!(
        prompts[1].contains("Unable to find application named `UnrealEngine3D`")
            && prompts[1].contains("Dock items: Finder, Unity, Safari"),
        "Round 2 self-correction prompt must include exact Round 1 error + refreshed Dock items, got:\n{}",
        prompts[1]
    );

    // 2. Layer 0 non-launch target miss ("点击不存在的神秘按钮") silently discards Layer 0 miss
    //    and escalates cleanly to Layer 1 with ZERO bogus error steps from Layer 0!
    let btn_res = engine
        .run_task(TaskParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            goal: "点击不存在的神秘按钮".to_string(),
            mode: Some(ExecutionMode::Background),
            rounds: Some(3),
            ..TaskParams::default()
        })
        .await
        .unwrap();
    assert_eq!(btn_res.status, "ok");
    assert!(!btn_res.telemetry.local_fast_path);
    assert_eq!(btn_res.telemetry.planner_rounds, 1);
    assert_eq!(btn_res.steps.len(), 1);
    assert_eq!(btn_res.steps[0].verb, "invoke");
    assert_eq!(btn_res.steps[0].target, "Apply Changes");
    assert_eq!(btn_res.steps[0].status, "ok");
}

#[tokio::test]
async fn live_voice_state_and_overlay_toggle_routes_sync_and_broadcast() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig {
        control_token: Some("voice-island-token".to_string()),
        ..RuntimeConfig::default()
    };
    cfg.safety.default_mode = ExecutionMode::Preview;
    let engine = test_engine(Arc::clone(&driver), cfg);
    let mut events_rx = engine.subscribe_events();
    let app = build_router(Arc::clone(&engine));

    // 1. Unauthorized POST /voice/state should be rejected
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/state")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "open": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Authorized POST /voice/state updates GET /status and emits voice_session_state SSE event
    let state_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/state")
                .header("authorization", "Bearer voice-island-token")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "open": true,
                        "phase": "speaking",
                        "partialText": "帮我打开 Unity",
                        "finalText": null,
                        "presetLabel": "Qwen3-ASR-0.6B (17861)",
                        "bargeInCount": 2
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(state_resp.status(), StatusCode::OK);
    let state_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(state_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(state_json["ok"], true);
    assert_eq!(state_json["voiceSession"]["open"], true);
    assert_eq!(state_json["voiceSession"]["phase"], "speaking");
    assert_eq!(state_json["voiceSession"]["partialText"], "帮我打开 Unity");
    assert_eq!(
        state_json["voiceSession"]["presetLabel"],
        "Qwen3-ASR-0.6B (17861)"
    );
    assert_eq!(state_json["voiceSession"]["bargeInCount"], 2);

    // Verify SSE event payload shape
    let ev = events_rx
        .try_recv()
        .expect("expected voice_session_state event");
    let ev_json = serde_json::to_value(&ev).unwrap();
    assert_eq!(ev_json["type"], "voice_session_state");
    assert_eq!(ev_json["open"], true);
    assert_eq!(ev_json["phase"], "speaking");
    assert_eq!(ev_json["partialText"], "帮我打开 Unity");
    assert_eq!(ev_json["bargeInCount"], 2);

    // Verify GET /status mirrors voiceSession
    let status_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/status")
                .header("authorization", "Bearer voice-island-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);
    let status_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(status_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(status_json["voiceSession"]["open"], true);
    assert_eq!(status_json["voiceSession"]["phase"], "speaking");
    assert_eq!(status_json["voiceSession"]["bargeInCount"], 2);

    // 3. POST /overlay/voice/toggle & POST /overlay/voice/close emit overlay_hint commands
    let toggle_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/overlay/voice/toggle")
                .header("authorization", "Bearer voice-island-token")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "locale": "zh-CN" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(toggle_resp.status(), StatusCode::OK);
    let toggle_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(toggle_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(toggle_json["ok"], true);
    assert_eq!(toggle_json["command"], "voice_panel_toggle");

    let toggle_ev = events_rx
        .try_recv()
        .expect("expected voice_panel_toggle hint");
    let toggle_ev_json = serde_json::to_value(&toggle_ev).unwrap();
    assert_eq!(toggle_ev_json["type"], "overlay_hint");
    assert_eq!(toggle_ev_json["kind"], "voice_panel_toggle");
    assert_eq!(toggle_ev_json["label"], "zh-CN");

    let close_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/overlay/voice/close")
                .header("authorization", "Bearer voice-island-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(close_resp.status(), StatusCode::OK);
    let close_ev = events_rx
        .try_recv()
        .expect("expected voice_panel_close hint");
    let close_ev_json = serde_json::to_value(&close_ev).unwrap();
    assert_eq!(close_ev_json["type"], "overlay_hint");
    assert_eq!(close_ev_json["kind"], "voice_panel_close");

    // 4. POST /voice/dispatch works cleanly with targetApp: null & omitted mode (inherits defaultMode)
    let dispatch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/voice/dispatch")
                .header("authorization", "Bearer voice-island-token")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "text": "打开程序坞里的 Unity",
                        "targetApp": null
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dispatch_resp.status(), StatusCode::OK);
    let dispatch_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(dispatch_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(dispatch_json["mode"], "preview");
    assert_eq!(dispatch_json["status"], "preview");
}

#[tokio::test]
async fn web_ax_deep_wrapper_compression_viewport_pruning_and_query_before_truncate() {
    use skyglide_daemon::engine::executor::ActParams;
    use skyglide_daemon::platform::mock::MockWindowState;
    use skyglide_daemon::platform::{AppInfo, AxNode, Rect, WindowInfo};

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let win_bounds = Rect {
        x: 100.0,
        y: 60.0,
        width: 1200.0,
        height: 800.0,
    };

    // Build a realistic Chrome Douyin-like window:
    // 1. 90 Chrome toolbar / extension / bookmark buttons BEFORE AXWebArea
    let mut toolbar_children = Vec::new();
    for i in 0..90 {
        toolbar_children.push(AxNode {
            path: format!("0.0.{i}"),
            role: "AXButton".to_string(),
            title: Some(format!("Bookmark Ext {i}")),
            enabled: true,
            bounds: Some(Rect {
                x: 110.0 + (i % 20) as f64 * 40.0,
                y: 95.0,
                width: 32.0,
                height: 24.0,
            }),
            actions: vec!["AXPress".to_string()],
            ..AxNode::default()
        });
    }
    let toolbar = AxNode {
        path: "0.0".to_string(),
        role: "AXToolbar".to_string(),
        enabled: true,
        bounds: Some(Rect {
            x: 100.0,
            y: 90.0,
            width: 1200.0,
            height: 44.0,
        }),
        children: toolbar_children,
        ..AxNode::default()
    };

    // 2. Inside AXWebArea:
    //    - 150 hidden off-screen / zero-size SEO links BEFORE visible profile tabs
    //    - 24 levels of empty React AXGroup/AXGenericElement wrappers (depth > 18!)
    //      including an ancestor with bounds=None (must NOT be pruned!)
    //    - Visible AXStaticText tabs: "作品 18", "推荐", "喜欢", "收藏" (stored in AXValue, no AXPress)
    let mut web_children = Vec::new();
    for i in 0..150 {
        let b = if i % 2 == 0 {
            // Off-screen SEO link farm far below/left of viewport
            Rect {
                x: -2000.0,
                y: 2500.0,
                width: 120.0,
                height: 20.0,
            }
        } else {
            // Zero-size hidden sr-only link
            Rect {
                x: 120.0,
                y: 150.0,
                width: 0.0,
                height: 0.0,
            }
        };
        web_children.push(AxNode {
            path: format!("0.1.0.{i}"),
            role: "AXLink".to_string(),
            title: Some(format!("Hidden SEO Link {i}")),
            enabled: true,
            bounds: Some(b),
            actions: vec!["AXPress".to_string()],
            ..AxNode::default()
        });
    }

    // Build 24 nested empty wrappers leading down to visible tabs
    let tab_nodes = vec![
        AxNode {
            path: "0.1.0.150.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0".to_string(),
            role: "AXStaticText".to_string(),
            value: Some("作品 18".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 310.0,
                y: 480.0,
                width: 72.0,
                height: 28.0,
            }),
            ..AxNode::default()
        },
        AxNode {
            path: "0.1.0.150.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.1".to_string(),
            role: "AXStaticText".to_string(),
            value: Some("推荐".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 400.0,
                y: 480.0,
                width: 48.0,
                height: 28.0,
            }),
            ..AxNode::default()
        },
        AxNode {
            path: "0.1.0.150.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.2".to_string(),
            role: "AXButton".to_string(),
            title: Some("喜欢".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 470.0,
                y: 480.0,
                width: 48.0,
                height: 28.0,
            }),
            actions: vec!["AXPress".to_string()],
            ..AxNode::default()
        },
    ];
    let mut nested = AxNode {
        path: "0.1.0.150.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0".to_string(),
        role: "AXGroup".to_string(),
        enabled: true,
        bounds: None, // Missing bounds on container must NOT prune visible children!
        children: tab_nodes,
        ..AxNode::default()
    };
    for lvl in (0..23).rev() {
        let role = if lvl % 2 == 0 {
            "AXGroup"
        } else {
            "AXGenericElement"
        };
        let suffix = ".0".repeat(lvl);
        nested = AxNode {
            path: format!("0.1.0.150{suffix}"),
            role: role.to_string(),
            enabled: true,
            bounds: if lvl == 10 { None } else { Some(win_bounds) },
            actions: vec!["AXScrollToVisible".to_string(), "AXShowMenu".to_string()],
            children: vec![nested],
            ..AxNode::default()
        };
    }
    web_children.push(nested);

    let web_area = AxNode {
        path: "0.1.0".to_string(),
        role: "AXWebArea".to_string(),
        title: Some("Demo Creator Studio".to_string()),
        enabled: true,
        bounds: Some(win_bounds),
        children: web_children,
        ..AxNode::default()
    };
    let chrome_root = AxNode {
        path: "0".to_string(),
        role: "AXWindow".to_string(),
        title: Some("Demo Creator Studio".to_string()),
        enabled: true,
        bounds: Some(win_bounds),
        children: vec![
            toolbar,
            AxNode {
                path: "0.1".to_string(),
                role: "AXGroup".to_string(),
                enabled: true,
                bounds: Some(win_bounds),
                children: vec![web_area],
                ..AxNode::default()
            },
        ],
        ..AxNode::default()
    };

    driver.state.write().await.windows.push(MockWindowState {
        app: AppInfo {
            pid: 9901,
            name: "Google Chrome".to_string(),
            bundle_id: Some("com.google.Chrome".to_string()),
            is_active: true,
        },
        window: WindowInfo {
            window_id: 9901,
            pid: 9901,
            app_name: "Google Chrome".to_string(),
            title: "Demo Creator Studio".to_string(),
            bounds: win_bounds,
            is_on_screen: true,
            is_focused: true,
            ..WindowInfo::default()
        },
        root: chrome_root,
        menu_bar: None,
    });

    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Drive;
    let engine = test_engine(Arc::clone(&driver), cfg);

    // 1. observe(query="作品", maxNodes=120) must find deep nested AXStaticText "作品 18"
    //    despite 90 toolbar buttons + 150 off-screen SEO links + 24 wrapper levels!
    let obs_q = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            query: Some("作品".to_string()),
            max_nodes: Some(120),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert!(
        obs_q.compact_text.contains("作品 18"),
        "deep query must find 作品 18 inside 24-level React DOM: {}",
        obs_q.compact_text
    );
    assert!(
        !obs_q.compact_text.contains("Hidden SEO Link"),
        "off-screen/zero-size SEO links must be pruned"
    );

    // 2. observe(no query, maxNodes=40) must prioritize AXWebArea visible content over Chrome's 90 toolbar buttons!
    let obs_no_q = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            max_nodes: Some(40),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert!(
        obs_no_q.compact_text.contains("作品 18") && obs_no_q.compact_text.contains("推荐"),
        "AXWebArea-first prioritization must surface visible webpage tabs even under tight maxNodes: {}",
        obs_no_q.compact_text
    );
    assert!(
        !obs_no_q.compact_text.contains("Hidden SEO Link"),
        "off-screen/zero-size SEO links must not appear in unfiltered web observe"
    );

    // 3. act(click "作品", mode="drive") on non-AXPress AXStaticText must glide & click exact center (346, 494)!
    let act_res = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Google Chrome".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click \"作品\"".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(act_res.status, "ok", "act failed: {:?}", act_res.reason);
    let actions = driver.state.read().await.actions.clone();
    assert!(
        actions
            .iter()
            .any(|a| a.kind == "move" && a.target == "346,494")
            && actions
                .iter()
                .any(|a| a.kind == "click_single" && a.target == "346,494"),
        "expected smooth move + CGEvent mouse_click at AXStaticText center (346,494), got: {:?}",
        actions
    );

    // 4. Verify interactive roles (AXButton/AXTab/AXLink) outrank AXStaticText when both match equally
    let mixed_raw = skyglide_daemon::platform::RawAxTree {
        app: AppInfo {
            pid: 9901,
            name: "Google Chrome".to_string(),
            bundle_id: None,
            is_active: true,
        },
        window: WindowInfo {
            window_id: 9901,
            pid: 9901,
            app_name: "Google Chrome".to_string(),
            title: "Rank Test".to_string(),
            bounds: win_bounds,
            is_on_screen: true,
            is_focused: true,
            ..WindowInfo::default()
        },
        root: AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            enabled: true,
            bounds: Some(win_bounds),
            children: vec![
                AxNode {
                    path: "0.0".to_string(),
                    role: "AXStaticText".to_string(),
                    value: Some("作品".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 200.0,
                        y: 200.0,
                        width: 40.0,
                        height: 20.0,
                    }),
                    ..AxNode::default()
                },
                AxNode {
                    path: "0.1".to_string(),
                    role: "AXTab".to_string(),
                    title: Some("作品".to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 300.0,
                        y: 200.0,
                        width: 40.0,
                        height: 20.0,
                    }),
                    actions: vec!["AXPress".to_string()],
                    ..AxNode::default()
                },
            ],
            ..AxNode::default()
        },
        node_count: 3,
        truncated: false,
        scroll_info: None,
        menus: Vec::new(),
        other_windows_count: None,
    };
    let mixed_snap = skyglide_daemon::engine::snapshot::Snapshot::from_raw(&mixed_raw, None);
    let chosen = mixed_snap
        .find_by_label_or_id("作品")
        .expect("should match 作品");
    assert_eq!(
        chosen.role, "AXTab",
        "interactive AXTab must outrank AXStaticText when both match equally"
    );
}

#[test]
fn ocr_sub_range_box_resolves_zuopin_left_of_tuijian_and_maps_logical_points() {
    use skyglide_daemon::platform::Rect;
    use skyglide_daemon::platform::macos_ocr::{
        NormalizedVisionBox, OcrCharBox, OcrObservation, find_ocr_matches,
    };

    // Simulate Apple Vision grouping adjacent horizontal tabs "作品 18 推荐" into ONE observation!
    // Full line spans x=[0.16, 0.34] (width 0.18), y=[0.56, 0.60] (bottom-left Vision coords).
    let text = "作品 18 推荐";
    let mut chars = Vec::new();
    let xs = [0.16, 0.185, 0.21, 0.22, 0.24, 0.26, 0.275, 0.305];
    let ws = [0.025, 0.025, 0.01, 0.02, 0.02, 0.015, 0.03, 0.035];
    for ((byte_idx, ch), (&cx, &cw)) in text.char_indices().zip(xs.iter().zip(ws.iter())) {
        chars.push(OcrCharBox {
            byte_start: byte_idx,
            byte_end: byte_idx + ch.len_utf8(),
            bbox: NormalizedVisionBox {
                x: cx,
                y: 0.56,
                width: cw,
                height: 0.04,
            },
        });
    }
    let obs = vec![OcrObservation {
        text: text.to_string(),
        confidence: 0.99,
        bbox: NormalizedVisionBox {
            x: 0.16,
            y: 0.56,
            width: 0.18,
            height: 0.04,
        },
        chars,
    }];

    let win = Rect {
        x: 100.0,
        y: 50.0,
        width: 1000.0,
        height: 800.0,
    };

    let zuopin_matches = find_ocr_matches(&obs, win, "作品");
    assert_eq!(zuopin_matches.len(), 1);
    let zp = &zuopin_matches[0];
    // "作品" spans nx=[0.16, 0.21] -> screen x=[260, 310], center_x = 285.0
    // Full line center would have been 100 + 0.25*1000 = 350.0 (way right of "作品"!)
    assert!(
        (zp.center_x - 285.0).abs() < 1.0,
        "作品 sub-box center_x must be ~285 (NOT full-line center 350!), got {}",
        zp.center_x
    );
    // Vision ny=0.56, nh=0.04 -> screen y = 50 + (1 - 0.56 - 0.04)*800 = 50 + 320 = 370, h=32 -> center_y = 386
    assert!(
        (zp.center_y - 386.0).abs() < 1.0,
        "作品 center_y must be ~386, got {}",
        zp.center_y
    );

    let tuijian_matches = find_ocr_matches(&obs, win, "推荐");
    assert_eq!(tuijian_matches.len(), 1);
    let tj = &tuijian_matches[0];
    // "推荐" spans nx=[0.275, 0.34] -> screen x=[375, 440], center_x = 407.5
    assert!(
        (tj.center_x - 407.5).abs() < 1.0,
        "推荐 sub-box center_x must be ~407.5, got {}",
        tj.center_x
    );
    assert!(
        zp.center_x + 80.0 < tj.center_x,
        "作品 must resolve strictly left of 推荐"
    );

    // Also verify whitespace-collapsed matching ("作品18" inside "作品 18 推荐" AND "作品 18" inside "作品18推荐")
    let compact_obs = vec![OcrObservation {
        text: "作品18推荐".to_string(),
        confidence: 0.98,
        bbox: NormalizedVisionBox {
            x: 0.16,
            y: 0.56,
            width: 0.12,
            height: 0.04,
        },
        chars: vec![
            OcrCharBox {
                byte_start: 0,
                byte_end: 3,
                bbox: NormalizedVisionBox {
                    x: 0.16,
                    y: 0.56,
                    width: 0.02,
                    height: 0.04,
                },
            },
            OcrCharBox {
                byte_start: 3,
                byte_end: 6,
                bbox: NormalizedVisionBox {
                    x: 0.18,
                    y: 0.56,
                    width: 0.02,
                    height: 0.04,
                },
            },
            OcrCharBox {
                byte_start: 6,
                byte_end: 7,
                bbox: NormalizedVisionBox {
                    x: 0.20,
                    y: 0.56,
                    width: 0.015,
                    height: 0.04,
                },
            },
            OcrCharBox {
                byte_start: 7,
                byte_end: 8,
                bbox: NormalizedVisionBox {
                    x: 0.215,
                    y: 0.56,
                    width: 0.015,
                    height: 0.04,
                },
            },
            OcrCharBox {
                byte_start: 8,
                byte_end: 11,
                bbox: NormalizedVisionBox {
                    x: 0.24,
                    y: 0.56,
                    width: 0.02,
                    height: 0.04,
                },
            },
            OcrCharBox {
                byte_start: 11,
                byte_end: 14,
                bbox: NormalizedVisionBox {
                    x: 0.26,
                    y: 0.56,
                    width: 0.02,
                    height: 0.04,
                },
            },
        ],
    }];
    let spaced_q = find_ocr_matches(&compact_obs, win, "作品 18");
    assert_eq!(spaced_q.len(), 1);
    // "作品18" spans nx=[0.16, 0.23] -> screen x=[260, 330], center_x = 295.0
    assert!((spaced_q[0].center_x - 295.0).abs() < 1.0);
}

#[tokio::test]
async fn observe_and_act_automatic_ocr_fallback_caching_and_invalidation() {
    use skyglide_daemon::engine::executor::ActParams;
    use skyglide_daemon::platform::macos_ocr::{NormalizedVisionBox, OcrCharBox, OcrObservation};
    use skyglide_daemon::platform::mock::MockWindowState;
    use skyglide_daemon::platform::{AppInfo, AxNode, Rect, WindowInfo};

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let win_bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };

    // Canvas / opaque web window where AX exposes ZERO text nodes
    driver.state.write().await.windows.push(MockWindowState {
        app: AppInfo {
            pid: 9902,
            name: "CanvasBrowser".to_string(),
            bundle_id: Some("com.example.canvas".to_string()),
            is_active: true,
        },
        window: WindowInfo {
            window_id: 9902,
            pid: 9902,
            app_name: "CanvasBrowser".to_string(),
            title: "Douyin Canvas".to_string(),
            bounds: win_bounds,
            is_on_screen: true,
            is_focused: true,
            ..WindowInfo::default()
        },
        root: AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            title: Some("Douyin Canvas".to_string()),
            enabled: true,
            bounds: Some(win_bounds),
            ..AxNode::default()
        },
        menu_bar: None,
    });

    // Inject mock Apple Vision OCR observation with per-char boxes for "作品18推荐" and "删除"
    let obs = vec![
        OcrObservation {
            text: "作品18推荐".to_string(),
            confidence: 0.99,
            bbox: NormalizedVisionBox {
                x: 0.16,
                y: 0.56,
                width: 0.12,
                height: 0.04,
            },
            chars: vec![
                OcrCharBox {
                    byte_start: 0,
                    byte_end: 3,
                    bbox: NormalizedVisionBox {
                        x: 0.16,
                        y: 0.56,
                        width: 0.02,
                        height: 0.04,
                    },
                },
                OcrCharBox {
                    byte_start: 3,
                    byte_end: 6,
                    bbox: NormalizedVisionBox {
                        x: 0.18,
                        y: 0.56,
                        width: 0.02,
                        height: 0.04,
                    },
                },
                OcrCharBox {
                    byte_start: 6,
                    byte_end: 7,
                    bbox: NormalizedVisionBox {
                        x: 0.20,
                        y: 0.56,
                        width: 0.015,
                        height: 0.04,
                    },
                },
                OcrCharBox {
                    byte_start: 7,
                    byte_end: 8,
                    bbox: NormalizedVisionBox {
                        x: 0.215,
                        y: 0.56,
                        width: 0.015,
                        height: 0.04,
                    },
                },
                OcrCharBox {
                    byte_start: 8,
                    byte_end: 11,
                    bbox: NormalizedVisionBox {
                        x: 0.24,
                        y: 0.56,
                        width: 0.02,
                        height: 0.04,
                    },
                },
                OcrCharBox {
                    byte_start: 11,
                    byte_end: 14,
                    bbox: NormalizedVisionBox {
                        x: 0.26,
                        y: 0.56,
                        width: 0.02,
                        height: 0.04,
                    },
                },
            ],
        },
        OcrObservation {
            text: "删除".to_string(),
            confidence: 0.97,
            bbox: NormalizedVisionBox {
                x: 0.80,
                y: 0.10,
                width: 0.06,
                height: 0.04,
            },
            chars: Vec::new(),
        },
    ];
    driver
        .state
        .write()
        .await
        .mock_ocr_by_window
        .insert(9902, obs);

    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Drive;
    cfg.planner.enable_vision_fallback = true;
    let engine = test_engine(Arc::clone(&driver), cfg);

    // 1. observe(query="作品") automatically triggers OCR fallback and formats `#ocr1 text "作品" [ocr @(180,336)]`
    let obs1 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            query: Some("作品".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs1.ocr_matches.len(), 1);
    assert!((obs1.ocr_matches[0].center_x - 180.0).abs() < 1.0);
    assert!((obs1.ocr_matches[0].center_y - 336.0).abs() < 1.0);
    assert!(
        obs1.compact_text
            .contains("#ocr1 text \"作品\" [ocr @(180,336)]"),
        "expected formatted OCR line, got: {}",
        obs1.compact_text
    );
    assert_eq!(driver.state.read().await.ocr_calls, 1);

    // 2. Second observe(query="推荐") within 1200ms hits OCR cache (no second OCR call!)
    let obs2 = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            query: Some("推荐".to_string()),
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(driver.state.read().await.ocr_calls, 1);
    assert_eq!(obs2.ocr_matches.len(), 1);
    assert!((obs2.ocr_matches[0].center_x - 260.0).abs() < 1.0);

    // 3. act(click "作品", mode="preview") resolves via OCR with exact center coordinates
    let preview_res = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click \"作品\"".to_string()],
            mode: Some(ExecutionMode::Preview),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(preview_res.status, "preview");
    let preview_detail = preview_res.steps[0].detail.as_deref().unwrap_or("");
    assert!(
        preview_detail.contains("via ocr -> (180,336)"),
        "preview must report exact OCR coordinates: {preview_detail}"
    );

    // 4. Safety guardrail STILL blocks sensitive OCR label ("删除") unless allowRisky=true!
    let blocked_res = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click \"删除\"".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(blocked_res.status, "risky-action-blocked");

    // 5. act(click "作品", mode="drive") clicks exact sub-box center (180,336) AND invalidates OCR cache!
    let drive_res = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click \"作品\"".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        drive_res.status, "ok",
        "drive OCR click failed: {:?}",
        drive_res.reason
    );
    let actions = driver.state.read().await.actions.clone();
    assert!(
        actions
            .iter()
            .any(|a| a.kind == "move" && a.target == "180,336")
            && actions
                .iter()
                .any(|a| a.kind == "click_single" && a.target == "180,336"),
        "expected smooth move + mouse_click at exact OCR center (180,336), got: {:?}",
        actions
    );

    // 6. Explicit observe(ocr: true) after mutating click re-runs OCR (cache was invalidated!)
    let obs_all = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("CanvasBrowser".to_string()),
                ..TargetSelector::default()
            },
            ocr: true,
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(
        driver.state.read().await.ocr_calls,
        2,
        "mutating act click must invalidate the 1200ms OCR cache"
    );
    assert_eq!(obs_all.ocr_matches.len(), 2);
    assert!(obs_all.compact_text.contains("#ocr1 text \"作品18推荐\""));
}

#[tokio::test]
async fn v14_compact_jpeg_resize_and_mcp_multipart_image_blocks() {
    use base64::Engine as _;
    use skyglide_daemon::engine::som::{
        DEFAULT_VISION_JPEG_QUALITY, DecodedRgbaImage, MAX_VISION_IMAGE_WIDTH, encode_png_rgba,
        prepare_compact_jpeg,
    };
    use skyglide_daemon::mcp::{JsonRpcRequest, handle_jsonrpc};

    // 1. Synthetic 2560x1440 Retina frame -> downscales to 1280x720 compact JPEG (< 200 KB)
    let w = 2560u32;
    let h = 1440u32;
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            rgba[idx] = ((x * 255) / w) as u8;
            rgba[idx + 1] = ((y * 255) / h) as u8;
            rgba[idx + 2] = if (x / 160 + y / 160).is_multiple_of(2) {
                210
            } else {
                45
            };
            rgba[idx + 3] = 255;
        }
    }
    let decoded = DecodedRgbaImage {
        width: w,
        height: h,
        data: rgba.clone(),
    };
    let encoded = prepare_compact_jpeg(
        &decoded,
        MAX_VISION_IMAGE_WIDTH,
        DEFAULT_VISION_JPEG_QUALITY,
    )
    .expect("compact JPEG encode");
    assert_eq!(encoded.mime_type, "image/jpeg");
    assert_eq!(encoded.width, 1280);
    assert_eq!(encoded.height, 720);
    assert!(encoded.bytes.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(
        encoded.bytes.len() < 200_000,
        "compact 1280px JPEG must be < 200 KB, got {} bytes",
        encoded.bytes.len()
    );

    // 2. MCP observe(som=true) emits [text, image] with lean text JSON (< 15 KB, NO raw base64)
    let big_png = encode_png_rgba(w, h, &rgba).expect("encode test PNG");
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    driver
        .state
        .write()
        .await
        .custom_png_by_window
        .insert(5001, big_png);
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    let resp = handle_jsonrpc(
        &engine,
        JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(41)),
            method: "tools/call".to_string(),
            params: json!({
                "name": "skyglide",
                "arguments": { "op": "observe", "app": "Acme Settings", "som": true }
            }),
        },
    )
    .await
    .expect("jsonrpc response");
    let result = resp.result.expect("result");
    assert_eq!(result["isError"], false);

    let content = result["content"].as_array().expect("content array");
    assert_eq!(content.len(), 2, "expected [text, image] MCP content parts");
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["mimeType"], "image/jpeg");

    let text_json = content[0]["text"].as_str().expect("text string");
    assert!(
        text_json.len() < 15_000,
        "MCP text block must stay lean (< 15 KB), got {} bytes",
        text_json.len()
    );
    assert!(
        !text_json.contains("somImageBase64") && !text_json.contains("screenshotBase64"),
        "raw base64 fields must be stripped from MCP text JSON"
    );
    let parsed_text: serde_json::Value = serde_json::from_str(text_json).unwrap();
    assert_eq!(parsed_text["imageIncluded"], true);
    assert_eq!(parsed_text["imageMimeType"], "image/jpeg");
    assert_eq!(parsed_text["imageWidth"], 1280);
    assert_eq!(parsed_text["imageHeight"], 720);
    assert!(parsed_text["imageBytes"].as_u64().unwrap_or(0) < 200_000);
    assert!(parsed_text["somMarksCount"].as_u64().unwrap_or(0) >= 1);

    let img_b64 = content[1]["data"].as_str().expect("image base64");
    let img_bytes = base64::engine::general_purpose::STANDARD
        .decode(img_b64)
        .expect("valid base64");
    assert!(img_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(img_bytes.len() < 200_000);
}

#[tokio::test]
async fn v14_screen_system_surfaces_menus_and_modal_first_ordering() {
    use skyglide_daemon::platform::{AppInfo, AxNode, Rect, WindowInfo};

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    // Attach a modal sheet AFTER regular controls on Acme Settings to verify modal-first surfacing
    {
        let mut st = driver.state.write().await;
        let acme = st
            .windows
            .iter_mut()
            .find(|w| w.window.window_id == 5001)
            .unwrap();
        acme.root.children.push(AxNode {
            path: "sheet.0".to_string(),
            role: "AXSheet".to_string(),
            title: Some("Confirm Deployment".to_string()),
            enabled: true,
            bounds: Some(Rect {
                x: 240.0,
                y: 160.0,
                width: 420.0,
                height: 200.0,
            }),
            children: vec![AxNode {
                path: "sheet.0.0".to_string(),
                role: "AXButton".to_string(),
                title: Some("Confirm Now".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 480.0,
                    y: 300.0,
                    width: 120.0,
                    height: 32.0,
                }),
                actions: vec!["AXPress".to_string()],
                ..AxNode::default()
            }],
            ..AxNode::default()
        });
    }

    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    // 1. Whole-screen view (`Screen` & Chinese alias `全屏`) lists visible windows & produces JPEG + SoM marks
    let screen_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Screen".to_string()),
                ..TargetSelector::default()
            },
            vision: true,
            som: true,
            ..ObserveParams::default()
        })
        .await
        .expect("Screen observe must succeed");
    assert_eq!(screen_obs.app.name, "Screen");
    assert!(screen_obs.compact_text.contains("Acme Settings"));
    assert!(screen_obs.compact_text.contains("Notes"));
    assert_eq!(screen_obs.image_mime_type.as_deref(), Some("image/jpeg"));
    assert!(
        !screen_obs.som_marks.is_empty(),
        "Screen som=true should mark visible windows"
    );

    let cn_screen = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("全屏".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .expect("Chinese alias 全屏 must resolve to Screen");
    assert_eq!(cn_screen.app.name, "Screen");

    // 2. MenuBar includes right-side tray extras; ControlCenter & NotificationCenter succeed cleanly
    let menubar_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("MenuBar".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .expect("MenuBar observe");
    assert!(
        menubar_obs.compact_text.contains("Wi-Fi") && menubar_obs.compact_text.contains("Battery"),
        "MenuBar must expose right-side tray extras: {}",
        menubar_obs.compact_text
    );

    let cc_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("ControlCenter".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .expect("ControlCenter observe must not fail");
    assert_eq!(cc_obs.app.name, "ControlCenter");
    assert!(cc_obs.compact_text.contains("Wi-Fi"));

    let nc_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("NotificationCenter".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .expect("NotificationCenter observe must not fail");
    assert_eq!(nc_obs.app.name, "NotificationCenter");

    // 3. includeMenus=true populates `menus` AND modal sheet surfaces FIRST in compactText!
    let acme_obs = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            include_menus: true,
            ..ObserveParams::default()
        })
        .await
        .expect("Acme observe");
    assert!(acme_obs.has_modal_dialog);
    assert!(
        !acme_obs.menus.is_empty(),
        "includeMenus=true must populate structured `menus`"
    );
    let modal_pos = acme_obs
        .compact_text
        .find("Confirm Deployment")
        .expect("modal title present");
    let regular_pos = acme_obs
        .compact_text
        .find("Project Name")
        .expect("regular field present");
    assert!(
        modal_pos < regular_pos,
        "attached modal sheet must surface BEFORE regular window controls:\n{}",
        acme_obs.compact_text
    );
    let _ = (
        AppInfo {
            pid: 1,
            name: String::new(),
            bundle_id: None,
            is_active: false,
        },
        WindowInfo::default(),
    );
}

#[tokio::test]
async fn v14_background_window_raise_and_post_action_delta() {
    use skyglide_daemon::engine::executor::ActParams;
    use skyglide_daemon::engine::som::make_solid_png;
    use skyglide_daemon::platform::{AxNode, Rect};

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Drive;
    let engine = test_engine(Arc::clone(&driver), cfg);

    // 1. Preview mode must NOT emit postActionDelta and must NOT raise background windows
    let preview_res = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click 500 500".to_string()],
            mode: Some(ExecutionMode::Preview),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(preview_res.status, "preview");
    assert!(preview_res.post_action_delta.is_none());

    // 2. Drive click on UNFOCUSED background window (`Notes`, is_focused=false) MUST call
    //    `focus_window` BEFORE `mouse_click`, and detect unchanged UI warning when pixels/title don't change!
    driver.state.write().await.actions.clear();
    let bg_click = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click 500 500".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(bg_click.status, "ok");
    let actions = driver.state.read().await.actions.clone();
    let focus_idx = actions
        .iter()
        .position(|a| a.kind == "focus" && a.detail == "wid=5002")
        .expect("unfocused target window must be raised before drive click");
    let click_idx = actions
        .iter()
        .position(|a| a.kind == "click_single")
        .expect("click_single must execute");
    assert!(
        focus_idx < click_idx,
        "focus_window must occur BEFORE physical mouse_click: {actions:?}"
    );
    let delta_unchanged = bg_click
        .post_action_delta
        .expect("drive mutating act must return postActionDelta");
    assert!(!delta_unchanged.title_changed);
    assert!(!delta_unchanged.modal_appeared);
    assert!(!delta_unchanged.ui_changed);
    assert_eq!(delta_unchanged.pixel_change_pct, Some(0.0));
    assert!(
        delta_unchanged.hint.contains("no visible change detected"),
        "expected unchanged hint, got: {}",
        delta_unchanged.hint
    );

    // 3. Drive click on ALREADY-FOCUSED window (`Notes` is now focused!) skips redundant focus_window (0ms overhead)!
    driver.state.write().await.actions.clear();
    let fg_click = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Notes".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["click 500 500".to_string()],
            mode: Some(ExecutionMode::Drive),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(fg_click.status, "ok");
    let actions2 = driver.state.read().await.actions.clone();
    assert!(
        !actions2.iter().any(|a| a.kind == "focus"),
        "already-focused window must NOT invoke focus_window redundantly: {actions2:?}"
    );

    // 4. Modal appeared during `act` -> `postActionDelta.modalAppeared == true`, `uiChanged == true`!
    {
        let mut st = driver.state.write().await;
        st.dialog_on_press_label = Some((
            "Apply Changes".to_string(),
            AxNode {
                path: "0.99".to_string(),
                role: "AXDialog".to_string(),
                title: Some("Saved Successfully".to_string()),
                enabled: true,
                bounds: Some(Rect {
                    x: 200.0,
                    y: 200.0,
                    width: 300.0,
                    height: 140.0,
                }),
                ..AxNode::default()
            },
        ));
        // Also swap PNG pixel buffer to verify pixel diff path
        st.custom_png_by_window
            .insert(5001, make_solid_png(160, 120, [10, 20, 30, 255]).unwrap());
    }
    let modal_act = engine
        .act(ActParams {
            selector: TargetSelector {
                app: Some("Acme Settings".to_string()),
                ..TargetSelector::default()
            },
            plan: vec!["invoke \"Apply Changes\"".to_string()],
            mode: Some(ExecutionMode::Background),
            ..ActParams::default()
        })
        .await
        .unwrap();
    assert_eq!(modal_act.status, "ok");
    let delta_modal = modal_act
        .post_action_delta
        .expect("mutating background act must return postActionDelta");
    assert!(delta_modal.modal_appeared);
    assert!(delta_modal.ui_changed);
    assert_eq!(
        delta_modal.modal_title.as_deref(),
        Some("Saved Successfully")
    );
    assert!(delta_modal.hint.contains("modal"));
}

#[tokio::test]
async fn v14_scroll_info_and_multi_window_disambiguation() {
    use skyglide_daemon::platform::mock::MockWindowState;
    use skyglide_daemon::platform::{AppInfo, AxNode, Rect, WindowInfo};

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    {
        let mut st = driver.state.write().await;
        // Add 3 windows for `BrowserApp`:
        // - wid 8101: huge unfocused window
        // - wid 8102: medium FOCUSED window with vertical AXScrollBar at 0.0
        // - wid 8103: small unfocused window
        let mk_scroll_root = |scroll_val: &str| AxNode {
            path: "0".to_string(),
            role: "AXWindow".to_string(),
            enabled: true,
            bounds: Some(Rect {
                x: 0.0,
                y: 30.0,
                width: 1200.0,
                height: 800.0,
            }),
            children: vec![AxNode {
                path: "0.0".to_string(),
                role: "AXScrollArea".to_string(),
                enabled: true,
                children: vec![AxNode {
                    path: "0.0.0".to_string(),
                    role: "AXScrollBar".to_string(),
                    subrole: Some("AXVerticalOrientation".to_string()),
                    value: Some(scroll_val.to_string()),
                    enabled: true,
                    bounds: Some(Rect {
                        x: 1185.0,
                        y: 30.0,
                        width: 15.0,
                        height: 800.0,
                    }),
                    ..AxNode::default()
                }],
                ..AxNode::default()
            }],
            ..AxNode::default()
        };

        st.windows.push(MockWindowState {
            app: AppInfo {
                pid: 8100,
                name: "BrowserApp".to_string(),
                bundle_id: Some("com.example.browser".to_string()),
                is_active: true,
            },
            window: WindowInfo {
                window_id: 8101,
                pid: 8100,
                app_name: "BrowserApp".to_string(),
                title: "Background Large Tab".to_string(),
                bounds: Rect {
                    x: 0.0,
                    y: 30.0,
                    width: 1920.0,
                    height: 1000.0,
                },
                is_on_screen: true,
                is_focused: false,
                ..WindowInfo::default()
            },
            root: mk_scroll_root("0.5"),
            menu_bar: None,
        });
        st.windows.push(MockWindowState {
            app: AppInfo {
                pid: 8100,
                name: "BrowserApp".to_string(),
                bundle_id: Some("com.example.browser".to_string()),
                is_active: true,
            },
            window: WindowInfo {
                window_id: 8102,
                pid: 8100,
                app_name: "BrowserApp".to_string(),
                title: "Active Research Tab".to_string(),
                bounds: Rect {
                    x: 50.0,
                    y: 40.0,
                    width: 1200.0,
                    height: 800.0,
                },
                is_on_screen: true,
                is_focused: true,
                ..WindowInfo::default()
            },
            root: mk_scroll_root("0.0"),
            menu_bar: None,
        });
        st.windows.push(MockWindowState {
            app: AppInfo {
                pid: 8100,
                name: "BrowserApp".to_string(),
                bundle_id: Some("com.example.browser".to_string()),
                is_active: true,
            },
            window: WindowInfo {
                window_id: 8103,
                pid: 8100,
                app_name: "BrowserApp".to_string(),
                title: "Mini Player".to_string(),
                bounds: Rect {
                    x: 1200.0,
                    y: 600.0,
                    width: 400.0,
                    height: 300.0,
                },
                is_on_screen: true,
                is_focused: false,
                ..WindowInfo::default()
            },
            root: mk_scroll_root("1.0"),
            menu_bar: None,
        });
    }

    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    // 1. Default observe prefers FOCUSED window (8102), reports otherWindowsCount=2, and extracts scrollInfo!
    let obs_focused = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("BrowserApp".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs_focused.window.window_id, 8102);
    assert_eq!(obs_focused.other_windows_count, Some(2));
    assert!(obs_focused.compact_text.contains("(+2 other windows)"));
    let scroll = obs_focused.scroll_info.expect("scrollInfo must be present");
    assert!(scroll.vertical_scrollable);
    assert_eq!(scroll.vertical_pct, Some(0));
    assert!(scroll.can_scroll_down);
    assert!(!scroll.can_scroll_up);
    assert!(
        obs_focused
            .compact_text
            .contains("SCROLL vertical=0% (canScrollDown=true, canScrollUp=false)"),
        "expected SCROLL summary line in compactText: {}",
        obs_focused.compact_text
    );

    // 2. Exact `windowId` overrides focused preference
    let obs_exact = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("BrowserApp".to_string()),
                window_id: Some(8103),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs_exact.window.window_id, 8103);
    let scroll_bottom = obs_exact.scroll_info.expect("scrollInfo on bottom window");
    assert_eq!(scroll_bottom.vertical_pct, Some(100));
    assert!(scroll_bottom.can_scroll_up);
    assert!(!scroll_bottom.can_scroll_down);

    // 3. When NO window is focused, largest on-screen window (8101) wins!
    {
        let mut st = driver.state.write().await;
        for mw in &mut st.windows {
            if mw.window.pid == 8100 {
                mw.window.is_focused = false;
            }
        }
    }
    let obs_largest = engine
        .observe(ObserveParams {
            selector: TargetSelector {
                app: Some("BrowserApp".to_string()),
                ..TargetSelector::default()
            },
            ..ObserveParams::default()
        })
        .await
        .unwrap();
    assert_eq!(obs_largest.window.window_id, 8101);
    assert_eq!(obs_largest.other_windows_count, Some(2));
}

#[tokio::test]
async fn v19_window_glow_states_and_background_suppression() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let cfg = RuntimeConfig {
        control_token: Some("glow-secret".to_string()),
        ..RuntimeConfig::default()
    };
    let engine = test_engine(Arc::clone(&driver), cfg);
    let mut rx = engine.subscribe_events();
    let app = build_router(Arc::clone(&engine));

    let bounds = skyglide_daemon::platform::Rect {
        x: 100.0,
        y: 80.0,
        width: 900.0,
        height: 600.0,
    };

    // 1. Background mode MUST NEVER emit window_frame glow events.
    engine.emit_overlay_window_frame_with_state(
        "Google Chrome",
        "Docs",
        42,
        bounds,
        "background",
        "acting",
    );
    assert!(
        rx.try_recv().is_err(),
        "background mode must not emit any window_frame overlay hint"
    );

    // 2. Active drive mode emits window_frame with explicit semantic state.
    engine.emit_overlay_window_frame_with_state(
        "Google Chrome",
        "Docs",
        42,
        bounds,
        "drive",
        "acting",
    );
    let ev = rx.try_recv().expect("expected drive window_frame hint");
    let v = serde_json::to_value(&ev).unwrap();
    assert_eq!(v["kind"], "window_frame");
    assert_eq!(v["mode"], "drive");
    assert_eq!(v["state"], "acting");

    // 3. POST /overlay/test with mode="glow" emits observing -> acting -> approval -> success -> clear.
    let req = Request::builder()
        .method("POST")
        .uri("/overlay/test")
        .header("authorization", "Bearer glow-secret")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "mode": "glow", "clearDelayMs": 0 }).to_string(),
        ))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let mut glow_states = Vec::new();
    let mut saw_clear = false;
    while let Ok(ev) = rx.try_recv() {
        let v = serde_json::to_value(&ev).unwrap();
        if v["type"] == "overlay_hint" {
            if v["kind"] == "window_frame" {
                glow_states.push(v["state"].as_str().unwrap_or("").to_string());
            } else if v["kind"] == "overlay_clear" {
                saw_clear = true;
            }
        }
    }
    assert_eq!(
        glow_states,
        vec!["observing", "acting", "approval", "success"]
    );
    assert!(saw_clear, "glow test mode must finish with overlay_clear");
}

#[tokio::test]
async fn session_scoped_planner_reconnects_only_before_first_action() {
    let mock = write_mock_agy_script("isolated-reconnect");
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::AntigravityCli;
    cfg.planner.agy_bin = Some(mock.to_string_lossy().into_owned());
    cfg.planner.orca_bin = Some("/nonexistent/orca-cli".into());
    cfg.planner.auto_prewarm = false;
    let engine = test_engine(driver.clone(), cfg);
    let run = |session: &str, goal: &str| {
        engine.run_task(TaskParams {
            session: Some(session.into()),
            mode: Some(ExecutionMode::Background),
            goal: goal.into(),
            selector: TargetSelector {
                app: Some("Acme Settings".into()),
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let r = run("isolation-A", "reconnect-before-action").await.unwrap();
    assert_eq!(r.status, "ok", "{:?}", r.reason);
    assert_eq!(r.telemetry.planner_rounds, 2);
    assert_eq!(
        driver
            .recorded_actions()
            .await
            .iter()
            .filter(|a| a.kind == "set_value")
            .count(),
        1
    );
    let a = engine.planner.session_for("isolation-A");
    let b = engine.planner.session_for("isolation-B");
    let pid = a.snapshot().await.pid.unwrap();
    assert_eq!(b.snapshot().await.pid, None);
    let r2 = run("isolation-B", "set project title through planner")
        .await
        .unwrap();
    assert_eq!(r2.status, "ok", "{:?}", r2.reason);
    assert_ne!(pid, b.snapshot().await.pid.unwrap());
    assert!(r2.telemetry.startup_ms > 0);
    let r3 = run("isolation-A", "Enable Auto Sync via planner")
        .await
        .unwrap();
    assert_eq!(r3.status, "ok");
    assert_eq!(a.snapshot().await.pid, Some(pid));
    assert!(engine.list_active_lanes().await.is_empty());
    a.shutdown().await;
    b.shutdown().await;
    std::fs::remove_file(mock).unwrap();
}
