use axum::Router;
use axum::extract::ws::{Message as AxumWsMessage, WebSocketUpgrade};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use skyglide_daemon::config::{ExecutionMode, RuntimeConfig};
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::executor::{EngineEvent, SkyGlideEngine};
use skyglide_daemon::engine::voice_bridge::{MAX_VOICE_TRANSCRIPTS, VoiceBridge};
use skyglide_daemon::platform::mock::MockPlatformDriver;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as TungMessage;

fn test_engine(mut cfg: RuntimeConfig) -> Arc<SkyGlideEngine> {
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.safety.interactive_approval = false;
    cfg.planner.auto_prewarm = false;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))))
}

async fn spawn_axum(router: Router) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (port, handle)
}

async fn recv_json_timeout(
    stream: &mut (
             impl StreamExt<Item = Result<TungMessage, tokio_tungstenite::tungstenite::Error>> + Unpin
         ),
) -> Value {
    let msg = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("timed out waiting for ws frame")
        .expect("ws stream ended unexpectedly")
        .expect("ws error");
    match msg {
        TungMessage::Text(t) => serde_json::from_str(&t).expect("valid json"),
        other => panic!("expected JSON text frame, got {other:?}"),
    }
}

#[tokio::test]
async fn voice_bridge_transcript_ring_buffer_cap_and_voice_state_endpoint() {
    let bridge = VoiceBridge::new();
    for i in 0..30 {
        bridge.record_transcript("user", &format!("utterance-{i}"), "local_vad");
    }
    let all = bridge.recent_transcripts(50);
    assert_eq!(all.len(), MAX_VOICE_TRANSCRIPTS);
    assert_eq!(all.first().unwrap().text, "utterance-6");
    assert_eq!(all.last().unwrap().text, "utterance-29");

    let last_5 = bridge.recent_transcripts(5);
    assert_eq!(last_5.len(), 5);
    assert_eq!(last_5[0].text, "utterance-25");
    assert_eq!(last_5[4].text, "utterance-29");

    // Verify long text clipping (<= 1200 chars)
    let huge = "a".repeat(2_000);
    bridge.record_transcript("agent", &huge, "agent_bridge");
    let latest = bridge.recent_transcripts(1);
    assert_eq!(latest.len(), 1);
    assert!(latest[0].text.chars().count() <= 1_200);
    assert!(latest[0].text.ends_with('…'));

    // Verify GET /voice/state & POST /voice/state islandOpen tracking
    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "apple".to_string();
    let engine = test_engine(cfg);
    let (port, handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let st0: Value = client
        .get(format!("http://127.0.0.1:{port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st0["ok"], json!(true));
    assert_eq!(st0["islandOpen"], json!(false));
    assert_eq!(st0["realtimeConnected"], json!(false));
    assert_eq!(st0["voiceEngine"], json!("apple"));
    assert_eq!(st0["recentTranscripts"], json!([]));

    // Simulate Swift overlay posting island open
    client
        .post(format!("http://127.0.0.1:{port}/voice/state"))
        .json(&json!({
            "open": true,
            "phase": "listening",
            "presetLabel": "Apple SpeechAnalyzer"
        }))
        .send()
        .await
        .unwrap();

    // Record transcripts via voice_say (while local island open -> local_island_subtitle)
    let say_res: Value = client
        .post(format!("http://127.0.0.1:{port}/voice/say"))
        .json(&json!({ "text": "Build completed cleanly" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(say_res["ok"], json!(true));
    assert_eq!(say_res["voiceActive"], json!(true));
    assert_eq!(say_res["islandOpen"], json!(true));
    assert_eq!(say_res["realtimeConnected"], json!(false));
    assert_eq!(say_res["deliveredVia"], json!("local_island_subtitle"));
    assert_eq!(say_res["spoken"], json!(false));

    let st1: Value = client
        .get(format!("http://127.0.0.1:{port}/voice/state?limit=5"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st1["islandOpen"], json!(true));
    assert_eq!(st1["phase"], json!("listening"));
    let transcripts = st1["recentTranscripts"].as_array().unwrap();
    assert_eq!(transcripts.len(), 1);
    assert_eq!(transcripts[0]["role"], json!("agent"));
    assert_eq!(transcripts[0]["source"], json!("agent_bridge"));
    assert_eq!(transcripts[0]["text"], json!("Build completed cleanly"));

    handle.abort();
}

#[tokio::test]
async fn voice_say_privacy_guardrail_buffered_only_and_explicit_auto_open() {
    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "apple".to_string();
    let engine = test_engine(cfg);
    let mut rx = engine.subscribe_events();
    let (port, handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. Default `autoOpen: false` when island is closed MUST NOT emit voice_panel_open!
    let offline_res: Value = client
        .post(format!("http://127.0.0.1:{port}/voice/say"))
        .json(&json!({ "text": "Background job done" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(offline_res["ok"], json!(true));
    assert_eq!(offline_res["voiceActive"], json!(false));
    assert_eq!(offline_res["islandOpen"], json!(false));
    assert_eq!(offline_res["deliveredVia"], json!("buffered_only"));
    assert_eq!(offline_res["spoken"], json!(false));

    let mut saw_agent_say = false;
    let mut saw_voice_open = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            EngineEvent::AgentVoiceSay { text, speak, .. } => {
                assert_eq!(text, "Background job done");
                assert!(speak);
                saw_agent_say = true;
            }
            EngineEvent::OverlayHint { kind, .. } if kind == "voice_panel_open" => {
                saw_voice_open = true;
            }
            _ => {}
        }
    }
    assert!(saw_agent_say, "expected AgentVoiceSay SSE broadcast");
    assert!(
        !saw_voice_open,
        "voice_say(autoOpen=false) MUST NEVER emit voice_panel_open!"
    );

    // 2. Explicit `autoOpen: true` emits `voice_panel_open` and awaits readiness cleanly!
    let eng_for_sim = Arc::clone(&engine);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        let _ = eng_for_sim
            .update_voice_session_state(true, Some("listening".to_string()), None, None, None, None)
            .await;
    });

    let open_res: Value = client
        .post(format!("http://127.0.0.1:{port}/voice/say"))
        .json(&json!({
            "text": "Opening voice per user request",
            "autoOpen": true,
            "waitReadyMs": 1500
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(open_res["ok"], json!(true));
    assert_eq!(open_res["islandOpen"], json!(true));
    assert_eq!(open_res["voiceActive"], json!(true));
    assert_eq!(open_res["deliveredVia"], json!("local_island_subtitle"));

    let mut saw_voice_open_after = false;
    while let Ok(ev) = rx.try_recv() {
        if let EngineEvent::OverlayHint { kind, .. } = ev
            && kind == "voice_panel_open"
        {
            saw_voice_open_after = true;
        }
    }
    assert!(
        saw_voice_open_after,
        "voice_say(autoOpen=true) must emit voice_panel_open"
    );

    // 3. POST /voice/stop emits voice_panel_close and marks islandOpen=false
    let stop_res: Value = client
        .post(format!("http://127.0.0.1:{port}/voice/stop"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stop_res["ok"], json!(true));
    assert_eq!(stop_res["islandOpen"], json!(false));

    let mut saw_voice_close = false;
    while let Ok(ev) = rx.try_recv() {
        if let EngineEvent::OverlayHint { kind, .. } = ev
            && kind == "voice_panel_close"
        {
            saw_voice_close = true;
        }
    }
    assert!(
        saw_voice_close,
        "POST /voice/stop must emit voice_panel_close"
    );

    let st_after: Value = client
        .get(format!("http://127.0.0.1:{port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st_after["islandOpen"], json!(false));

    handle.abort();
}

#[tokio::test]
async fn voice_say_dot_notation_live_ws_and_response_in_progress_queuing() {
    let upstream_received: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let (ctrl_tx, ctrl_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let ctrl_rx = Arc::new(Mutex::new(Some(ctrl_rx)));

    let recv_log = Arc::clone(&upstream_received);
    let ctrl_rx_slot = Arc::clone(&ctrl_rx);
    let mock_upstream = Router::new().route(
        "/v1/realtime",
        get(move |ws: WebSocketUpgrade| {
            let recv_log = Arc::clone(&recv_log);
            let ctrl_rx_slot = Arc::clone(&ctrl_rx_slot);
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    let mut rx = ctrl_rx_slot.lock().await.take().expect("single conn");
                    let _ = socket
                        .send(AxumWsMessage::Text(
                            json!({ "type": "session.created" }).to_string().into(),
                        ))
                        .await;
                    loop {
                        tokio::select! {
                            frame = socket.recv() => {
                                let Some(Ok(AxumWsMessage::Text(raw))) = frame else { break; };
                                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                                    recv_log.lock().await.push(v);
                                }
                            }
                            Some(push) = rx.recv() => {
                                if socket.send(AxumWsMessage::Text(push.to_string().into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                })
            }
        }),
    );

    let (up_port, up_handle) = spawn_axum(mock_upstream).await;

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{up_port}/v1/realtime"));
    cfg.speech.realtime_model = Some("gpt-realtime-mini".to_string());
    cfg.speech.realtime_api_key = Some("sk-test-dot".to_string());

    let engine = test_engine(cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // Connect Swift Overlay mock WS
    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect ws");
    let (mut sink, mut stream) = ws.split();

    // Wait for session_ready
    loop {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            break;
        }
    }
    // Wait briefly for ActiveRealtimeHandle registration
    tokio::time::sleep(Duration::from_millis(50)).await;

    let st: Value = client
        .get(format!("http://127.0.0.1:{daemon_port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["realtimeConnected"], json!(true));
    assert_eq!(st["realtimeProvider"], json!("openai"));
    assert_eq!(st["realtimeModel"], json!("gpt-realtime-mini"));
    assert_eq!(st["realtimeDialect"], json!("dot_notation"));

    // Simulate AI currently speaking (`response.created`)
    ctrl_tx.send(json!({ "type": "response.created" })).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Agent calls POST /voice/say while AI is mid-sentence!
    let say_res: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "报告已写完，3项优化点", "speak": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(say_res["ok"], json!(true));
    assert_eq!(say_res["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(say_res["spoken"], json!(true));
    assert_eq!(say_res["dialect"], json!("dot_notation"));

    // Swift Overlay WS MUST receive `agent_voice_say` immediately even while queued!
    let mut got_ws_subtitle = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "agent_voice_say" {
            assert_eq!(ev["text"], json!("报告已写完，3项优化点"));
            assert_eq!(ev["speak"], json!(true));
            got_ws_subtitle = true;
            break;
        }
    }
    assert!(
        got_ws_subtitle,
        "Swift WS must receive immediate agent_voice_say subtitle"
    );

    // Upstream MUST NOT have received conversation.item.create or response.create yet (still in_progress!)
    tokio::time::sleep(Duration::from_millis(80)).await;
    {
        let log = upstream_received.lock().await;
        assert!(
            !log.iter()
                .any(|v| v["type"] == "conversation.item.create" || v["type"] == "response.create"),
            "Queued injection must wait while response_in_progress is true, got: {log:?}"
        );
    }

    // Now upstream finishes its turn (`response.done`) -> queued injection MUST flush immediately!
    ctrl_tx.send(json!({ "type": "response.done" })).unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;
    {
        let log = upstream_received.lock().await;
        let item_idx = log
            .iter()
            .position(|v| v["type"] == "conversation.item.create")
            .expect("expected conversation.item.create after response.done");
        let resp_idx = log
            .iter()
            .position(|v| v["type"] == "response.create")
            .expect("expected response.create after response.done");
        assert!(item_idx < resp_idx);
        let text = log[item_idx]["item"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("报告已写完，3项优化点"));
    }

    // Finish that response too, then test silent injection (`speak: false`) -> NO response.create!
    ctrl_tx.send(json!({ "type": "response.done" })).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    let count_before = upstream_received.lock().await.len();

    let silent_res: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "Silent context note", "speak": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(silent_res["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(silent_res["spoken"], json!(false));

    tokio::time::sleep(Duration::from_millis(100)).await;
    {
        let log = upstream_received.lock().await;
        let tail = &log[count_before..];
        assert!(
            tail.iter().any(|v| v["type"] == "conversation.item.create"),
            "expected conversation.item.create for silent inject"
        );
        assert!(
            !tail.iter().any(|v| v["type"] == "response.create"),
            "silent inject (speak=false) must NOT send response.create"
        );
    }

    // Close WS -> ActiveRealtimeHandle MUST deterministically unregister via Drop guard!
    let _ = sink.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let st_closed: Value = client
        .get(format!("http://127.0.0.1:{daemon_port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st_closed["realtimeConnected"], json!(false));

    daemon_handle.abort();
    up_handle.abort();
}

#[tokio::test]
async fn voice_say_hyphenated_relay_openai_and_gemini_models() {
    for (model_name, expect_response_create) in
        [("gpt-realtime-mini", true), ("gemini-3.8-live", false)]
    {
        let upstream_received: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_log = Arc::clone(&upstream_received);

        let mock_upstream = Router::new().route(
            "/v1/realtime",
            get(move |ws: WebSocketUpgrade| {
                let recv_log = Arc::clone(&recv_log);
                async move {
                    ws.on_upgrade(move |mut socket| async move {
                        let _ = socket
                            .send(AxumWsMessage::Text(
                                json!({ "type": "session-created" }).to_string().into(),
                            ))
                            .await;
                        while let Some(Ok(AxumWsMessage::Text(raw))) = socket.recv().await {
                            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                                recv_log.lock().await.push(v);
                            }
                        }
                    })
                }
            }),
        );

        let (up_port, up_handle) = spawn_axum(mock_upstream).await;

        let mut cfg = RuntimeConfig::default();
        cfg.speech.voice_engine = "cloud-realtime".to_string();
        cfg.speech.realtime_provider = Some("openai".to_string());
        cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{up_port}/v1/realtime"));
        cfg.speech.realtime_model = Some(model_name.to_string());
        cfg.speech.realtime_api_key = Some("sk-test-relay".to_string());

        let engine = test_engine(cfg);
        let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
            .await
            .expect("connect ws");
        let (mut sink, mut stream) = ws.split();

        loop {
            let ev = recv_json_timeout(&mut stream).await;
            if ev["type"] == "session_ready" {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;

        let res: Value = client
            .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
            .json(&json!({ "text": "Relay update ready", "speak": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["deliveredVia"], json!("cloud_realtime"));
        assert_eq!(res["dialect"], json!("hyphenated_relay"));

        tokio::time::sleep(Duration::from_millis(120)).await;
        {
            let log = upstream_received.lock().await;
            let item = log
                .iter()
                .find(|v| v["type"] == "conversation-item-create")
                .expect("expected hyphenated conversation-item-create");
            assert_eq!(item["item"]["type"], json!("text-message"));
            assert!(
                item["item"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("Relay update ready")
            );
            let has_resp_create = log.iter().any(|v| v["type"] == "response-create");
            assert_eq!(
                has_resp_create, expect_response_create,
                "model={model_name} response-create expectation mismatch"
            );
        }

        let _ = sink.close().await;
        daemon_handle.abort();
        up_handle.abort();
    }
}

#[tokio::test]
async fn voice_say_gemini_live_native_dialect_speak_and_silent() {
    let upstream_received: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recv_log = Arc::clone(&upstream_received);

    let mock_upstream = Router::new().route(
        "/ws/gemini-live",
        get(move |ws: WebSocketUpgrade| {
            let recv_log = Arc::clone(&recv_log);
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    while let Some(Ok(AxumWsMessage::Text(raw))) = socket.recv().await {
                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                            let is_setup = v.get("setup").is_some();
                            recv_log.lock().await.push(v);
                            if is_setup {
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "setupComplete": {} }).to_string().into(),
                                    ))
                                    .await;
                            } else {
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "serverContent": { "turnComplete": true } })
                                            .to_string()
                                            .into(),
                                    ))
                                    .await;
                            }
                        }
                    }
                })
            }
        }),
    );

    let (up_port, up_handle) = spawn_axum(mock_upstream).await;

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("gemini-live".to_string());
    cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{up_port}/ws/gemini-live"));
    cfg.speech.realtime_model = Some("models/gemini-2.5-flash-native-audio".to_string());
    cfg.speech.realtime_api_key = Some("AIza-test-gemini".to_string());

    let engine = test_engine(cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect ws");
    let (mut sink, mut stream) = ws.split();

    loop {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    // 1. speak: true -> turnComplete: true
    let res1: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "Gemini spoken briefing", "speak": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(res1["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(res1["dialect"], json!("gemini_live"));
    assert_eq!(res1["spoken"], json!(true));

    tokio::time::sleep(Duration::from_millis(120)).await;

    // 2. speak: false -> turnComplete: false
    let res2: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "Gemini silent memory", "speak": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(res2["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(res2["spoken"], json!(false));

    tokio::time::sleep(Duration::from_millis(120)).await;

    let log = upstream_received.lock().await;
    let client_contents: Vec<&Value> = log
        .iter()
        .filter(|v| v.get("clientContent").is_some())
        .collect();
    assert_eq!(client_contents.len(), 2);
    assert_eq!(
        client_contents[0]["clientContent"]["turnComplete"],
        json!(true)
    );
    assert!(
        client_contents[0]["clientContent"]["turns"][0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Gemini spoken briefing")
    );
    assert_eq!(
        client_contents[1]["clientContent"]["turnComplete"],
        json!(false)
    );
    assert!(
        client_contents[1]["clientContent"]["turns"][0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Gemini silent memory")
    );

    let _ = sink.close().await;
    daemon_handle.abort();
    up_handle.abort();
}

#[tokio::test]
async fn voice_start_idempotent_open_and_mcp_voice_ops_and_apply_actions() {
    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "apple".to_string();
    let engine = test_engine(cfg);
    let (port, handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. Verify MCP tools/list exposes all 4 new voice ops
    let list_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ops = list_resp["result"]["tools"][0]["inputSchema"]["properties"]["op"]["enum"]
        .as_array()
        .unwrap();
    for expected in ["voice_status", "voice_start", "voice_stop", "voice_say"] {
        assert!(
            ops.iter().any(|v| v.as_str() == Some(expected)),
            "missing MCP op `{expected}`"
        );
    }

    // 2. Simulate overlay opening shortly after voice_start
    let eng_sim = Arc::clone(&engine);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = eng_sim
            .update_voice_session_state(true, Some("listening".to_string()), None, None, None, None)
            .await;
    });

    let start_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "skyglide",
                "arguments": {
                    "op": "voice_start",
                    "context": "Workspace: orca-skyglide",
                    "say": "Ready to assist",
                    "waitReadyMs": 1500
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(start_resp["result"]["isError"], json!(false));
    let sc = &start_resp["result"]["structuredContent"];
    assert_eq!(sc["ok"], json!(true));
    assert_eq!(sc["islandOpen"], json!(true));
    assert_eq!(sc["deliveredVia"], json!("local_island_subtitle"));

    // 3. MCP voice_status sees both injected entries
    let status_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "skyglide",
                "arguments": { "op": "voice_status", "limit": 10 }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let st_sc = &status_resp["result"]["structuredContent"];
    assert_eq!(st_sc["islandOpen"], json!(true));
    let trs = st_sc["recentTranscripts"].as_array().unwrap();
    assert_eq!(trs.len(), 2);
    assert_eq!(trs[0]["text"], json!("Workspace: orca-skyglide"));
    assert_eq!(trs[1]["text"], json!("Ready to assist"));

    // 4. MCP voice_stop closes cleanly
    let stop_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "skyglide",
                "arguments": { "op": "voice_stop" }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stop_resp["result"]["structuredContent"]["ok"], json!(true));
    assert_eq!(
        stop_resp["result"]["structuredContent"]["islandOpen"],
        json!(false)
    );

    // 5. MCP voice_say while closed defaults to buffered_only
    let say_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "skyglide",
                "arguments": { "op": "voice_say", "text": "Silent offline summary" }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        say_resp["result"]["structuredContent"]["deliveredVia"],
        json!("buffered_only")
    );
    assert_eq!(
        say_resp["result"]["structuredContent"]["spoken"],
        json!(false)
    );

    // 6. MCP apply with ordered action objects (preview mode)
    let apply_resp: Value = client
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "skyglide",
                "arguments": {
                    "op": "apply",
                    "app": "Acme",
                    "actions": [{ "action": "wait", "ms": 10 }],
                    "mode": "preview"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(apply_resp["result"]["isError"], json!(false));
    assert_eq!(
        apply_resp["result"]["structuredContent"]["status"],
        json!("preview")
    );

    handle.abort();
}

#[tokio::test]
async fn voice_say_openai_live_sessions_dialect_speak_and_silent() {
    let upstream_received: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recv_log = Arc::clone(&upstream_received);

    let mock_upstream = Router::new().route(
        "/v1/live/sessions",
        get(move |ws: WebSocketUpgrade| {
            let recv_log = Arc::clone(&recv_log);
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    while let Some(Ok(AxumWsMessage::Text(raw))) = socket.recv().await {
                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                            let t = v
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            recv_log.lock().await.push(v);
                            if t == "session.start" {
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "session.started",
                                            "session": { "id": "live_say_sess" }
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            } else if t == "session.close" {
                                break;
                            }
                        }
                    }
                })
            }
        }),
    );

    let (up_port, up_handle) = spawn_axum(mock_upstream).await;

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{up_port}/v1"));
    cfg.speech.realtime_model = Some("gpt-live-1.1".to_string());
    cfg.speech.realtime_api_key = Some("sk-live-say".to_string());

    let engine = test_engine(cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect ws");
    let (mut sink, mut stream) = ws.split();

    loop {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Verify GET /voice/state exposes openai_live_sessions dialect
    let st: Value = client
        .get(format!("http://127.0.0.1:{daemon_port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["realtimeConnected"], json!(true));
    assert_eq!(st["realtimeModel"], json!("gpt-live-1.1"));
    assert_eq!(st["realtimeDialect"], json!("openai_live_sessions"));

    // 1. speak: true -> session.commentary.append with spoken update prefix
    let res1: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "编译和测试已全部通过", "speak": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(res1["ok"], json!(true));
    assert_eq!(res1["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(res1["dialect"], json!("openai_live_sessions"));
    assert_eq!(res1["spoken"], json!(true));

    // Swift WS receives immediate agent_voice_say subtitle
    let mut got_ws_say = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "agent_voice_say" && ev["text"] == "编译和测试已全部通过" {
            got_ws_say = true;
            break;
        }
    }
    assert!(got_ws_say, "expected immediate agent_voice_say on Swift WS");

    // 2. speak: false -> session.commentary.append with silent context prefix
    let res2: Value = client
        .post(format!("http://127.0.0.1:{daemon_port}/voice/say"))
        .json(&json!({ "text": "当前分支是 feat-v192", "speak": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(res2["ok"], json!(true));
    assert_eq!(res2["deliveredVia"], json!("cloud_realtime"));
    assert_eq!(res2["spoken"], json!(false));

    tokio::time::sleep(Duration::from_millis(120)).await;

    {
        let log = upstream_received.lock().await;
        let comms: Vec<&Value> = log
            .iter()
            .filter(|v| v["type"] == "session.commentary.append")
            .collect();
        assert_eq!(
            comms.len(),
            2,
            "expected two session.commentary.append events, got {comms:?}"
        );
        let c1 = comms[0]["content"].as_str().unwrap();
        assert!(
            c1.contains("[Orca Agent Update — briefly tell the user aloud]:")
                && c1.contains("编译和测试已全部通过"),
            "unexpected spoken commentary: {c1}"
        );
        let c2 = comms[1]["content"].as_str().unwrap();
        assert!(
            c2.contains("[Background Context — remember, no need to speak right now]:")
                && c2.contains("当前分支是 feat-v192"),
            "unexpected silent commentary: {c2}"
        );
    }

    // Close Swift WS -> session.close sent + realtimeConnected flips false
    let _ = sink.close().await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        upstream_received
            .lock()
            .await
            .iter()
            .any(|v| v["type"] == "session.close"),
        "expected session.close on WS disconnect"
    );
    let st_closed: Value = client
        .get(format!("http://127.0.0.1:{daemon_port}/voice/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st_closed["realtimeConnected"], json!(false));

    daemon_handle.abort();
    up_handle.abort();
}
