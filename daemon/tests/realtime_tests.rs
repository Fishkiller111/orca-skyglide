use axum::Router;
use axum::extract::Query;
use axum::extract::ws::{Message as AxumWsMessage, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::routing::get;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use skyglide_daemon::config::{ExecutionMode, RuntimeConfig, SpeechConfig};
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::executor::SkyGlideEngine;
use skyglide_daemon::engine::realtime::{
    AUDIBLE_PCM16_PEAK_THRESHOLD, LiveOutputAudioTracker, RealtimeDialect, RealtimeProvider,
    RealtimeSessionConfig, WireDialect, build_wire_response_cancel, classify_pcm16_le_audible,
    execute_realtime_tool, normalize_realtime_ws_url,
};
use skyglide_daemon::platform::mock::MockPlatformDriver;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as TungMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

fn test_engine(driver: Arc<MockPlatformDriver>, mut cfg: RuntimeConfig) -> Arc<SkyGlideEngine> {
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.safety.interactive_approval = false;
    cfg.planner.auto_prewarm = false;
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
async fn openai_and_qwen_realtime_mock_ws_roundtrip() {
    let upstream_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_headers: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_log = Arc::clone(&upstream_events);
    let hdr_log = Arc::clone(&upstream_headers);

    let mock_upstream = Router::new().route(
        "/v1/realtime",
        get(move |headers: HeaderMap, ws: WebSocketUpgrade| {
            let ev_log = Arc::clone(&ev_log);
            let hdr_log = Arc::clone(&hdr_log);
            async move {
                {
                    let mut h = hdr_log.lock().await;
                    for (k, v) in headers.iter() {
                        if let Ok(s) = v.to_str() {
                            h.push((k.as_str().to_ascii_lowercase(), s.to_string()));
                        }
                    }
                }
                ws.on_upgrade(move |mut socket| async move {
                    let mut sent_tool_call = false;
                    while let Some(Ok(frame)) = socket.recv().await {
                        if let AxumWsMessage::Text(raw) = frame
                            && let Ok(val) = serde_json::from_str::<Value>(&raw)
                        {
                            let t = val
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            ev_log.lock().await.push(val.clone());

                            if t == "input_audio_buffer.append" && !sent_tool_call {
                                sent_tool_call = true;
                                // 1. Server-side speech_started (barge-in clear)
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "type": "input_audio_buffer.speech_started" })
                                            .to_string()
                                            .into(),
                                    ))
                                    .await;
                                // 2. User transcription completed
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "conversation.item.input_audio_transcription.completed",
                                            "transcript": "打开 Unity"
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                // 3. Function call to skyglide_launch
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.function_call_arguments.done",
                                            "call_id": "call_launch_1",
                                            "name": "skyglide_launch",
                                            "arguments": json!({ "app": "Unity", "mode": "preview" }).to_string()
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            } else if t == "response.create" {
                                // Emit assistant transcript delta + audio delta
                                let pcm_b64 = base64::engine::general_purpose::STANDARD
                                    .encode([0u8, 16, 0, 16, 0, 16, 0, 16]);
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.audio_transcript.delta",
                                            "delta": "好的，正在预览打开 Unity。"
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.audio.delta",
                                            "delta": pcm_b64
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.audio_transcript.done",
                                            "transcript": "好的，正在预览打开 Unity。"
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "type": "response.done" }).to_string().into(),
                                    ))
                                    .await;
                            }
                        }
                    }
                })
            }
        }),
    );

    let (upstream_port, upstream_handle) = spawn_axum(mock_upstream).await;

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig {
        control_token: Some("secret-control-tok".to_string()),
        ..RuntimeConfig::default()
    };
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.voice_preset_id = Some("realtime-openai".to_string());
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{upstream_port}/v1/realtime"));
    cfg.speech.realtime_model = Some("gpt-realtime-mini".to_string());
    cfg.speech.realtime_voice = Some("marin".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("sk-test-secret-never-leak".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;

    // Verify GET /status never leaks plaintext realtimeApiKey
    let http_client = reqwest::Client::builder().no_proxy().build().unwrap();
    let status_text = http_client
        .get(format!("http://127.0.0.1:{daemon_port}/status"))
        .bearer_auth("secret-control-tok")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        !status_text.contains("sk-test-secret-never-leak"),
        "realtimeApiKey must never be serialized in GET /status"
    );
    let status_json: Value = serde_json::from_str(&status_text).unwrap();
    assert_eq!(status_json["config"]["realtimeHasApiKey"], json!(true));
    assert_eq!(
        status_json["config"]["voiceEngine"],
        json!("cloud-realtime")
    );

    // Verify unauthorized WS upgrade fails
    let unauth_res = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws")).await;
    assert!(unauth_res.is_err(), "WS without token must be rejected");

    // Verify non-loopback Host header is rejected
    let mut bad_host_req =
        format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws?token=secret-control-tok")
            .into_client_request()
            .unwrap();
    bad_host_req
        .headers_mut()
        .insert("Host", HeaderValue::from_static("evil.example.com:17420"));
    assert!(
        connect_async(bad_host_req).await.is_err(),
        "Non-loopback Host must be rejected"
    );

    // Connect authorized loopback client
    let (ws, _) = connect_async(format!(
        "ws://127.0.0.1:{daemon_port}/voice/realtime/ws?token=secret-control-tok"
    ))
    .await
    .expect("connect to daemon realtime ws");
    let (mut sink, mut stream) = ws.split();

    // Expect connecting -> session_ready -> listening
    let mut got_ready = false;
    let mut got_listening = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["provider"], json!("openai"));
            assert_eq!(ev["model"], json!("gpt-realtime-mini"));
            assert_eq!(ev["voice"], json!("marin"));
            assert_eq!(ev["sampleRateOut"], json!(24000));
            assert_eq!(ev["continuousAudio"], json!(false));
            got_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            got_listening = true;
            break;
        }
    }
    assert!(
        got_ready && got_listening,
        "expected session_ready + listening"
    );

    // Stream binary PCM16 audio chunk
    sink.send(TungMessage::Binary(vec![1u8, 2, 3, 4, 5, 6].into()))
        .await
        .unwrap();

    // Collect events until assistant audio_delta + tool_status(ok) + final transcript arrive
    let mut saw_audio_clear = false;
    let mut saw_user_transcript = false;
    let mut saw_tool_running = false;
    let mut saw_tool_ok = false;
    let mut saw_assistant_transcript = false;
    let mut saw_audio_delta = false;

    for _ in 0..20 {
        let ev = recv_json_timeout(&mut stream).await;
        match ev["type"].as_str().unwrap_or("") {
            "audio_clear" => saw_audio_clear = true,
            "user_transcript" => {
                if ev["text"] == "打开 Unity" && ev["isFinal"] == json!(true) {
                    saw_user_transcript = true;
                }
            }
            "tool_status" => {
                if ev["tool"] == "skyglide_launch" && ev["status"] == "running" {
                    saw_tool_running = true;
                }
                if ev["tool"] == "skyglide_launch" && ev["status"] == "ok" {
                    saw_tool_ok = true;
                }
            }
            "assistant_transcript" => {
                if ev["isFinal"] == json!(true) {
                    saw_assistant_transcript = true;
                }
            }
            "audio_delta" => {
                assert_eq!(ev["sampleRate"], json!(24000));
                saw_audio_delta = true;
            }
            "phase"
                if ev["phase"] == "listening" && saw_audio_delta && saw_assistant_transcript =>
            {
                break;
            }
            _ => {}
        }
    }

    assert!(saw_audio_clear, "expected audio_clear on speech_started");
    assert!(saw_user_transcript, "expected user_transcript");
    assert!(saw_tool_running, "expected tool_status running");
    assert!(saw_tool_ok, "expected tool_status ok for skyglide_launch");
    assert!(saw_assistant_transcript, "expected assistant_transcript");
    assert!(saw_audio_delta, "expected audio_delta");

    // Trigger barge_in -> expect audio_clear & upstream response.cancel
    sink.send(TungMessage::Text(
        json!({ "type": "barge_in" }).to_string().into(),
    ))
    .await
    .unwrap();
    let barge_ev = recv_json_timeout(&mut stream).await;
    assert_eq!(barge_ev["type"], json!("audio_clear"));

    // Close cleanly
    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Inspect upstream logs
    let recorded = upstream_events.lock().await.clone();
    assert!(
        recorded.iter().any(|e| e["type"] == "session.update"
            && e["session"]["tools"]
                .as_array()
                .is_some_and(|a| a.len() == 10)),
        "upstream must receive session.update with 10 SkyGlide tools"
    );
    assert!(
        recorded
            .iter()
            .any(|e| e["type"] == "input_audio_buffer.append"),
        "upstream must receive input_audio_buffer.append"
    );
    assert!(
        recorded
            .iter()
            .any(|e| e["type"] == "conversation.item.create"
                && e["item"]["type"] == "function_call_output"
                && e["item"]["call_id"] == "call_launch_1"),
        "upstream must receive function_call_output for call_launch_1"
    );
    assert!(
        recorded.iter().any(|e| e["type"] == "response.cancel"),
        "upstream must receive response.cancel on barge_in"
    );

    let hdrs = upstream_headers.lock().await.clone();
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer sk-test-secret-never-leak"),
        "upstream must receive Authorization Bearer header"
    );
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "openai-beta" && v == "realtime=v1"),
        "OpenAI upstream must receive OpenAI-Beta header"
    );

    daemon_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gemini_live_mock_ws_roundtrip_and_goaway_resumption() {
    let connection_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recorded_setups: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_tool_resps: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_media: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded_headers: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));

    let conn_c = Arc::clone(&connection_count);
    let setups_c = Arc::clone(&recorded_setups);
    let tools_c = Arc::clone(&recorded_tool_resps);
    let media_c = Arc::clone(&recorded_media);
    let hdrs_c = Arc::clone(&recorded_headers);

    let mock_gemini = Router::new().route(
        "/ws/gemini",
        get(move |headers: HeaderMap, ws: WebSocketUpgrade| {
            let conn_c = Arc::clone(&conn_c);
            let setups_c = Arc::clone(&setups_c);
            let tools_c = Arc::clone(&tools_c);
            let media_c = Arc::clone(&media_c);
            let hdrs_c = Arc::clone(&hdrs_c);
            async move {
                let conn_num = conn_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                {
                    let mut h = hdrs_c.lock().await;
                    for (k, v) in headers.iter() {
                        if let Ok(s) = v.to_str() {
                            h.push((k.as_str().to_ascii_lowercase(), s.to_string()));
                        }
                    }
                }
                ws.on_upgrade(move |mut socket| async move {
                    while let Some(Ok(frame)) = socket.recv().await {
                        if let AxumWsMessage::Text(raw) = frame
                            && let Ok(val) = serde_json::from_str::<Value>(&raw)
                        {
                            if val.get("setup").is_some() {
                                setups_c.lock().await.push(val.clone());
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "setupComplete": {} }).to_string().into(),
                                    ))
                                    .await;
                                if conn_num == 1 {
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "sessionResumptionUpdate": {
                                                    "newHandle": "resume-handle-gemini-99",
                                                    "resumable": true
                                                }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else {
                                    // On resumed connection, emit a confirming transcript
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "serverContent": {
                                                    "outputTranscription": {
                                                        "text": "Resumed session ready.",
                                                        "finished": true
                                                    },
                                                    "turnComplete": true
                                                }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                }
                            } else if val.get("realtimeInput").is_some() {
                                media_c.lock().await.push(val.clone());
                                // Invoke toolCall for skyglide_apps
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "toolCall": {
                                                "functionCalls": [{
                                                    "id": "gem_call_1",
                                                    "name": "skyglide_apps",
                                                    "args": { "query": "Acme" }
                                                }]
                                            }
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            } else if val.get("toolResponse").is_some() {
                                tools_c.lock().await.push(val.clone());
                                // Emit serverContent.interrupted == true -> audio_clear
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "serverContent": {
                                                "interrupted": true
                                            }
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                // Emit goAway to trigger transparent session resumption!
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "goAway": { "timeLeft": "1s" } })
                                            .to_string()
                                            .into(),
                                    ))
                                    .await;
                                let _ = socket.close().await;
                                break;
                            }
                        }
                    }
                })
            }
        }),
    );

    let (gemini_port, gemini_handle) = spawn_axum(mock_gemini).await;

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.voice_preset_id = Some("realtime-gemini-live".to_string());
    cfg.speech.realtime_provider = Some("gemini-live".to_string());
    cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{gemini_port}/ws/gemini"));
    cfg.speech.realtime_model =
        Some("models/gemini-2.5-flash-native-audio-preview-12-2025".to_string());
    cfg.speech.realtime_voice = Some("Aoede".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("AIza-test-gemini-key".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(engine)).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect gemini bridge");
    let (mut sink, mut stream) = ws.split();

    // Wait for session_ready + listening
    let mut got_ready = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["provider"], json!("gemini-live"));
            assert_eq!(ev["sampleRateIn"], json!(16000));
            assert_eq!(ev["continuousAudio"], json!(false));
            got_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            break;
        }
    }
    assert!(got_ready);

    // Send PCM16 audio chunk
    let b64 = base64::engine::general_purpose::STANDARD.encode([10u8, 20, 30, 40]);
    sink.send(TungMessage::Text(
        json!({ "type": "audio_chunk", "pcm16Base64": b64, "sampleRate": 16000 })
            .to_string()
            .into(),
    ))
    .await
    .unwrap();

    // Expect tool_status ok, audio_clear on interrupted, and resumed transcript after goAway!
    let mut saw_tool_ok = false;
    let mut saw_audio_clear = false;
    let mut saw_resumed_transcript = false;
    for _ in 0..20 {
        let ev = recv_json_timeout(&mut stream).await;
        match ev["type"].as_str().unwrap_or("") {
            "tool_status" if ev["tool"] == "skyglide_apps" && ev["status"] == "ok" => {
                saw_tool_ok = true;
            }
            "audio_clear" => saw_audio_clear = true,
            "assistant_transcript" if ev["text"] == "Resumed session ready." => {
                saw_resumed_transcript = true;
                break;
            }
            _ => {}
        }
    }

    assert!(saw_tool_ok, "expected skyglide_apps tool_status ok");
    assert!(
        saw_audio_clear,
        "expected audio_clear from serverContent.interrupted"
    );
    assert!(
        saw_resumed_transcript,
        "expected transparent reconnect + resumed message after goAway"
    );

    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();

    let setups = recorded_setups.lock().await.clone();
    assert_eq!(
        setups.len(),
        2,
        "expected initial setup + resumed setup after goAway"
    );
    assert_eq!(
        setups[0]["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]
            ["voiceName"],
        json!("Aoede")
    );
    assert_eq!(
        setups[0]["setup"]["tools"][0]["functionDeclarations"]
            .as_array()
            .map(|a| a.len()),
        Some(10)
    );
    assert_eq!(
        setups[1]["setup"]["sessionResumption"]["handle"],
        json!("resume-handle-gemini-99")
    );

    let media = recorded_media.lock().await.clone();
    assert!(!media.is_empty(), "expected realtimeInput.mediaChunks");
    assert_eq!(
        media[0]["realtimeInput"]["mediaChunks"][0]["mimeType"],
        json!("audio/pcm;rate=16000")
    );

    let tool_resps = recorded_tool_resps.lock().await.clone();
    assert_eq!(tool_resps.len(), 1);
    assert_eq!(
        tool_resps[0]["toolResponse"]["functionResponses"][0]["id"],
        json!("gem_call_1")
    );

    let hdrs = recorded_headers.lock().await.clone();
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "x-goog-api-key" && v == "AIza-test-gemini-key"),
        "Gemini upstream must receive x-goog-api-key header"
    );

    daemon_handle.abort();
    gemini_handle.abort();
}

#[tokio::test]
async fn realtime_tool_safety_guardrails_enforced() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Drive;
    cfg.safety.block_sensitive_actions = true;
    cfg.safety.block_secure_fields = true;
    cfg.safety.interactive_approval = false;
    cfg.planner.auto_prewarm = false;
    let engine = Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))));

    // Attempt destructive action even if model injects allowRisky: true — MUST be blocked!
    let (ok, summary, result) = execute_realtime_tool(
        &engine,
        "skyglide_act",
        json!({
            "app": "Acme Settings",
            "plan": "invoke \"Delete Account\"",
            "mode": "drive",
            "allowRisky": true
        }),
    )
    .await;

    assert!(
        !ok,
        "sensitive action via realtime tool must be blocked, got summary={summary}"
    );
    assert_eq!(result["status"], json!("risky-action-blocked"));

    // Attempt typing into AXSecureTextField — MUST be blocked!
    let (ok_pw, _, result_pw) = execute_realtime_tool(
        &engine,
        "skyglide_act",
        json!({
            "app": "Acme Settings",
            "plan": "fill \"Master Password\" \"hunter2\"",
            "mode": "drive",
            "allowRisky": true
        }),
    )
    .await;

    assert!(
        !ok_pw,
        "AXSecureTextField fill via realtime tool must be blocked"
    );
    assert_eq!(result_pw["status"], json!("secure-field-refused"));
}

#[tokio::test]
async fn voice_presets_include_all_three_cloud_realtime_providers() {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(driver, RuntimeConfig::default());

    let presets = engine.list_voice_presets(false, Some("zh-CN")).await;
    let rt_ids: Vec<&str> = presets
        .presets
        .iter()
        .filter(|p| p.kind == "cloud-realtime")
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(
        rt_ids,
        vec![
            "realtime-qwen-omni",
            "realtime-gemini-live",
            "realtime-openai"
        ]
    );

    for (preset_id, expected_provider) in [
        ("realtime-qwen-omni", "qwen-omni"),
        ("realtime-gemini-live", "gemini-live"),
        ("realtime-openai", "openai"),
    ] {
        let updated = engine
            .activate_voice_preset(preset_id)
            .await
            .expect("activate realtime preset");
        assert_eq!(updated.voice_engine, "cloud-realtime");
        assert_eq!(updated.voice_preset_id.as_deref(), Some(preset_id));
        assert_eq!(
            updated.realtime_provider.as_deref(),
            Some(expected_provider)
        );
    }
}

#[test]
fn normalize_realtime_ws_url_handles_relays_loopback_wss_and_official_google() {
    // 1. CheaperInference / OpenAI-compatible HTTP(S) base URL for OpenAI Realtime
    let (url, dialect) = normalize_realtime_ws_url(
        RealtimeProvider::OpenAi,
        "https://api.cheaperinference.com/v1",
    )
    .expect("normalize openai relay");
    assert_eq!(url, "wss://api.cheaperinference.com/v1/realtime");
    assert_eq!(dialect, RealtimeDialect::OpenAiRealtime);

    // Trailing slash stripped
    let (url_slash, dialect_slash) = normalize_realtime_ws_url(
        RealtimeProvider::OpenAi,
        "https://api.cheaperinference.com/v1/",
    )
    .expect("normalize trailing slash");
    assert_eq!(url_slash, "wss://api.cheaperinference.com/v1/realtime");
    assert_eq!(dialect_slash, RealtimeDialect::OpenAiRealtime);

    // 2. CheaperInference / custom relay for Gemini Live routes through OpenAiRealtime (Bearer)
    let (gem_relay_url, gem_relay_dialect) = normalize_realtime_ws_url(
        RealtimeProvider::GeminiLive,
        "https://api.cheaperinference.com/v1",
    )
    .expect("normalize gemini relay");
    assert_eq!(gem_relay_url, "wss://api.cheaperinference.com/v1/realtime");
    assert_eq!(gem_relay_dialect, RealtimeDialect::OpenAiRealtime);

    // Verify full upstream URL construction with model query param
    let gem_speech = SpeechConfig {
        voice_engine: "cloud-realtime".to_string(),
        realtime_provider: Some("gemini-live".to_string()),
        realtime_base_url: Some("https://api.cheaperinference.com/v1".to_string()),
        realtime_model: Some("gemini-3.8-live".to_string()),
        realtime_api_key: Some("sk-relay-test".to_string()),
        ..SpeechConfig::default()
    };
    let gem_cfg = RealtimeSessionConfig::from_speech(&gem_speech).expect("gemini relay config");
    assert_eq!(gem_cfg.dialect, RealtimeDialect::OpenAiRealtime);
    assert_eq!(
        gem_cfg.build_upstream_url(),
        "wss://api.cheaperinference.com/v1/realtime?model=gemini-3.8-live"
    );

    // 3. Loopback HTTP base URL -> ws://127.0.0.1:8787/v1/realtime
    let (loop_oai, loop_oai_dialect) =
        normalize_realtime_ws_url(RealtimeProvider::OpenAi, "http://127.0.0.1:8787/v1")
            .expect("normalize loopback openai");
    assert_eq!(loop_oai, "ws://127.0.0.1:8787/v1/realtime");
    assert_eq!(loop_oai_dialect, RealtimeDialect::OpenAiRealtime);

    let (loop_gem, loop_gem_dialect) =
        normalize_realtime_ws_url(RealtimeProvider::GeminiLive, "http://127.0.0.1:8787/v1")
            .expect("normalize loopback gemini relay");
    assert_eq!(loop_gem, "ws://127.0.0.1:8787/v1/realtime");
    assert_eq!(loop_gem_dialect, RealtimeDialect::OpenAiRealtime);

    // 4. Explicit wss:// URLs (already ending in /realtime or with query params)
    let (oai_wss, oai_wss_d) =
        normalize_realtime_ws_url(RealtimeProvider::OpenAi, "wss://api.openai.com/v1/realtime")
            .expect("normalize explicit openai wss");
    assert_eq!(oai_wss, "wss://api.openai.com/v1/realtime");
    assert_eq!(oai_wss_d, RealtimeDialect::OpenAiRealtime);

    let (qwen_wss, qwen_wss_d) = normalize_realtime_ws_url(
        RealtimeProvider::QwenOmni,
        "wss://dashscope.aliyuncs.com/api-ws/v1/realtime",
    )
    .expect("normalize explicit dashscope wss");
    assert_eq!(qwen_wss, "wss://dashscope.aliyuncs.com/api-ws/v1/realtime");
    assert_eq!(qwen_wss_d, RealtimeDialect::OpenAiRealtime);

    let (qwen_relay, qwen_relay_d) = normalize_realtime_ws_url(
        RealtimeProvider::QwenOmni,
        "https://api.cheaperinference.com/v1",
    )
    .expect("normalize qwen relay");
    assert_eq!(qwen_relay, "wss://api.cheaperinference.com/v1/realtime");
    assert_eq!(qwen_relay_d, RealtimeDialect::OpenAiRealtime);

    // 5. Official Google Gemini Live (full BidiGenerateContent path + bare host + proxy with BidiGenerateContent)
    let official_gem = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
    let (g_url, g_dialect) = normalize_realtime_ws_url(RealtimeProvider::GeminiLive, official_gem)
        .expect("normalize official google");
    assert_eq!(g_url, official_gem);
    assert_eq!(g_dialect, RealtimeDialect::GeminiLive);

    let (g_bare_url, g_bare_dialect) = normalize_realtime_ws_url(
        RealtimeProvider::GeminiLive,
        "https://generativelanguage.googleapis.com",
    )
    .expect("normalize bare official google");
    assert_eq!(g_bare_url, official_gem);
    assert_eq!(g_bare_dialect, RealtimeDialect::GeminiLive);

    let custom_bidi = "wss://google-proxy.example.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
    let (g_proxy_url, g_proxy_dialect) =
        normalize_realtime_ws_url(RealtimeProvider::GeminiLive, custom_bidi)
            .expect("normalize bidi proxy");
    assert_eq!(g_proxy_url, custom_bidi);
    assert_eq!(g_proxy_dialect, RealtimeDialect::GeminiLive);

    // 6. Reject non-loopback insecure http:// and invalid schemes
    assert!(
        normalize_realtime_ws_url(RealtimeProvider::OpenAi, "http://insecure.example.com/v1")
            .is_err()
    );
    assert!(normalize_realtime_ws_url(RealtimeProvider::OpenAi, "ftp://example.com/v1").is_err());
}

#[tokio::test]
async fn hyphenated_relay_gpt_realtime_mini_mock_ws_roundtrip() {
    let upstream_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_headers: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_query: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));

    let ev_log = Arc::clone(&upstream_events);
    let hdr_log = Arc::clone(&upstream_headers);
    let q_log = Arc::clone(&upstream_query);

    let mock_relay = Router::new().route(
        "/v1/realtime",
        get(
            move |headers: HeaderMap,
                  Query(params): Query<HashMap<String, String>>,
                  ws: WebSocketUpgrade| {
                let ev_log = Arc::clone(&ev_log);
                let hdr_log = Arc::clone(&hdr_log);
                let q_log = Arc::clone(&q_log);
                async move {
                    {
                        let mut h = hdr_log.lock().await;
                        for (k, v) in headers.iter() {
                            if let Ok(s) = v.to_str() {
                                h.push((k.as_str().to_ascii_lowercase(), s.to_string()));
                            }
                        }
                        *q_log.lock().await = params;
                    }
                    ws.on_upgrade(move |mut socket| async move {
                        // Emit CheaperInference normalized greeting immediately
                        let _ = socket
                            .send(AxumWsMessage::Text(
                                json!({
                                    "type": "custom",
                                    "rawType": "cheaper-inference.request",
                                    "requestId": "req_gpt_mini_001"
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                        let _ = socket
                            .send(AxumWsMessage::Text(
                                json!({
                                    "type": "session-created",
                                    "session": { "id": "sess_gpt_mini_001" }
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;

                        let mut saw_tool_output = false;
                        while let Some(Ok(frame)) = socket.recv().await {
                            if let AxumWsMessage::Text(raw) = frame
                                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                            {
                                let t = val
                                    .get("type")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                ev_log.lock().await.push(val.clone());

                                if t == "session-update" {
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "session-updated" }).to_string().into(),
                                        ))
                                        .await;
                                } else if t == "conversation-item-create"
                                    && val["item"]["type"] == "text-message"
                                {
                                    // Emit speech-started + informational custom frame + tool call
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "speech-started" }).to_string().into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "custom",
                                                "rawType": "rate_limits.updated",
                                                "rateLimits": []
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "function-call-arguments-done",
                                                "callId": "call_relay_launch_1",
                                                "name": "skyglide_launch",
                                                "arguments": json!({ "app": "Unity", "mode": "preview" }).to_string()
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else if t == "conversation-item-create"
                                    && val["item"]["type"] == "function-call-output"
                                {
                                    saw_tool_output = true;
                                } else if t == "response-create" && saw_tool_output {
                                    saw_tool_output = false;
                                    let pcm_b64 = base64::engine::general_purpose::STANDARD
                                        .encode([2u8, 4, 6, 8, 10, 12, 14, 16]);
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "audio-delta",
                                                "delta": pcm_b64
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "audio-transcript-delta",
                                                "delta": "Unity preview launched."
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "audio-transcript-done",
                                                "transcript": "Unity preview launched."
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "response-done" }).to_string().into(),
                                        ))
                                        .await;
                                }
                            }
                        }
                    })
                }
            },
        ),
    );

    let (relay_port, relay_handle) = spawn_axum(mock_relay).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.voice_preset_id = Some("realtime-openai".to_string());
    cfg.speech.realtime_provider = Some("openai".to_string());
    // Intentionally supply HTTP base URL (without /realtime) to exercise full normalizer
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{relay_port}/v1"));
    cfg.speech.realtime_model = Some("gpt-realtime-mini".to_string());
    cfg.speech.realtime_voice = Some("marin".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("sk-cheaper-relay-key".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(engine)).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect to daemon ws");
    let (mut sink, mut stream) = ws.split();

    // Expect connecting -> session_ready -> listening
    let mut got_ready = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["provider"], json!("openai"));
            assert_eq!(ev["model"], json!("gpt-realtime-mini"));
            assert_eq!(ev["continuousAudio"], json!(false));
            got_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            break;
        }
    }
    assert!(got_ready);

    // Send PCM16 audio chunk + text input
    sink.send(TungMessage::Binary(vec![9u8, 8, 7, 6].into()))
        .await
        .unwrap();
    sink.send(TungMessage::Text(
        json!({ "type": "text_input", "text": "Open Unity" })
            .to_string()
            .into(),
    ))
    .await
    .unwrap();

    let mut saw_audio_clear = false;
    let mut saw_tool_ok = false;
    let mut saw_audio_delta = false;
    let mut saw_final_transcript = false;

    for _ in 0..25 {
        let ev = recv_json_timeout(&mut stream).await;
        match ev["type"].as_str().unwrap_or("") {
            "audio_clear" => saw_audio_clear = true,
            "tool_status" if ev["tool"] == "skyglide_launch" && ev["status"] == "ok" => {
                saw_tool_ok = true;
            }
            "audio_delta" => saw_audio_delta = true,
            "assistant_transcript"
                if ev["isFinal"] == json!(true) && ev["text"] == "Unity preview launched." =>
            {
                saw_final_transcript = true;
            }
            "phase" if ev["phase"] == "listening" && saw_audio_delta && saw_final_transcript => {
                break;
            }
            "error" => panic!("unexpected error from relay bridge: {ev}"),
            _ => {}
        }
    }

    assert!(saw_audio_clear, "expected audio_clear on speech-started");
    assert!(saw_tool_ok, "expected skyglide_launch ok");
    assert!(saw_audio_delta, "expected audio_delta on audio-delta");
    assert!(
        saw_final_transcript,
        "expected final assistant transcript on audio-transcript-done"
    );

    // Send barge_in -> expect hyphenated response-cancel
    sink.send(TungMessage::Text(
        json!({ "type": "barge_in" }).to_string().into(),
    ))
    .await
    .unwrap();
    let barge_ev = recv_json_timeout(&mut stream).await;
    assert_eq!(barge_ev["type"], json!("audio_clear"));

    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let recorded = upstream_events.lock().await.clone();
    let session_upd = recorded
        .iter()
        .find(|e| e["type"] == "session-update")
        .expect("upstream must receive hyphenated session-update");
    assert!(
        session_upd["config"].get("modalities").is_none(),
        "hyphenated session-update config must NOT include unsupported modalities key"
    );
    assert_eq!(
        session_upd["config"]["tools"].as_array().map(|a| a.len()),
        Some(10)
    );
    assert!(
        recorded.iter().any(|e| e["type"] == "input-audio-append"),
        "upstream must receive input-audio-append"
    );
    assert!(
        recorded
            .iter()
            .any(|e| e["type"] == "conversation-item-create"
                && e["item"]["type"] == "text-message"
                && e["item"]["role"] == "user"
                && e["item"]["text"] == "Open Unity"),
        "upstream must receive hyphenated text-message"
    );
    let tool_out_idx = recorded
        .iter()
        .position(|e| {
            e["type"] == "conversation-item-create"
                && e["item"]["type"] == "function-call-output"
                && e["item"]["callId"] == "call_relay_launch_1"
                && e["item"]["name"] == "skyglide_launch"
        })
        .expect("upstream must receive hyphenated function-call-output with callId and name");
    assert!(
        recorded[tool_out_idx + 1..]
            .iter()
            .any(|e| e["type"] == "response-create"),
        "non-Gemini relay model must send trailing response-create after function-call-output"
    );
    assert!(
        recorded.iter().any(|e| e["type"] == "response-cancel"),
        "barge_in must send hyphenated response-cancel"
    );

    let q = upstream_query.lock().await.clone();
    assert_eq!(
        q.get("model").map(String::as_str),
        Some("gpt-realtime-mini")
    );
    let hdrs = upstream_headers.lock().await.clone();
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer sk-cheaper-relay-key"),
        "relay must receive Authorization Bearer header"
    );

    daemon_handle.abort();
    relay_handle.abort();
}

#[tokio::test]
async fn hyphenated_relay_gemini_3_8_live_skips_redundant_response_create() {
    let upstream_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_headers: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_query: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));

    let ev_log = Arc::clone(&upstream_events);
    let hdr_log = Arc::clone(&upstream_headers);
    let q_log = Arc::clone(&upstream_query);

    let mock_relay = Router::new().route(
        "/v1/realtime",
        get(
            move |headers: HeaderMap,
                  Query(params): Query<HashMap<String, String>>,
                  ws: WebSocketUpgrade| {
                let ev_log = Arc::clone(&ev_log);
                let hdr_log = Arc::clone(&hdr_log);
                let q_log = Arc::clone(&q_log);
                async move {
                    {
                        let mut h = hdr_log.lock().await;
                        for (k, v) in headers.iter() {
                            if let Ok(s) = v.to_str() {
                                h.push((k.as_str().to_ascii_lowercase(), s.to_string()));
                            }
                        }
                        *q_log.lock().await = params;
                    }
                    ws.on_upgrade(move |mut socket| async move {
                        // On CheaperInference gemini-3.8-live, server emits cheaper-inference.request
                        // and waits for client session-update before emitting session-created.
                        let _ = socket
                            .send(AxumWsMessage::Text(
                                json!({
                                    "type": "custom",
                                    "rawType": "cheaper-inference.request",
                                    "requestId": "req_gem_38_001"
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;

                        let mut sent_tool_call = false;
                        let mut after_tool_output = false;
                        while let Some(Ok(frame)) = socket.recv().await {
                            if let AxumWsMessage::Text(raw) = frame
                                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                            {
                                let t = val
                                    .get("type")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                ev_log.lock().await.push(val.clone());

                                if t == "session-update" {
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "session-created" }).to_string().into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "custom",
                                                "rawType": "sessionResumptionUpdate",
                                                "sessionResumptionUpdate": {
                                                    "newHandle": "handle_relay_gem_42",
                                                    "resumable": true
                                                }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else if t == "input-audio-append" && !sent_tool_call {
                                    sent_tool_call = true;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "function-call-arguments-done",
                                                "callId": "gem_relay_call_7",
                                                "name": "skyglide_apps",
                                                "arguments": json!({ "query": "Acme" }).to_string()
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else if t == "conversation-item-create"
                                    && val["item"]["type"] == "function-call-output"
                                {
                                    after_tool_output = true;
                                    // Gemini Live over relay auto-triggers reply right after function-call-output!
                                    let pcm_b64 = base64::engine::general_purpose::STANDARD
                                        .encode([1u8, 3, 5, 7, 9, 11, 13, 15]);
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "audio-delta",
                                                "delta": pcm_b64
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "audio-transcript-delta",
                                                "delta": "Found Acme apps."
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "custom",
                                                "rawType": "generationComplete"
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "response-done" }).to_string().into(),
                                        ))
                                        .await;
                                } else if t == "response-create" && after_tool_output {
                                    // Simulate CheaperInference rejecting redundant response-create on Gemini!
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "error",
                                                "error": {
                                                    "code": "upstream_refused_event",
                                                    "message": "upstream_refused_event: response-create not allowed after function-call-output"
                                                }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                }
                            }
                        }
                    })
                }
            },
        ),
    );

    let (relay_port, relay_handle) = spawn_axum(mock_relay).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.voice_preset_id = Some("realtime-gemini-live".to_string());
    cfg.speech.realtime_provider = Some("gemini-live".to_string());
    // Custom HTTP relay URL on Gemini Live card -> normalized to /v1/realtime + Bearer auth!
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{relay_port}/v1"));
    cfg.speech.realtime_model = Some("gemini-3.8-live".to_string());
    cfg.speech.realtime_voice = Some("Aoede".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("sk-cheaper-gemini-key".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(engine)).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect gemini relay ws");
    let (mut sink, mut stream) = ws.split();

    let mut got_ready = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["provider"], json!("gemini-live"));
            assert_eq!(ev["model"], json!("gemini-3.8-live"));
            got_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            break;
        }
    }
    assert!(got_ready);

    // Send audio chunk to trigger tool call
    let b64 = base64::engine::general_purpose::STANDARD.encode([4u8, 5, 6, 7]);
    sink.send(TungMessage::Text(
        json!({ "type": "audio_chunk", "pcm16Base64": b64, "sampleRate": 16000 })
            .to_string()
            .into(),
    ))
    .await
    .unwrap();

    let mut saw_tool_ok = false;
    let mut saw_audio_delta = false;
    let mut saw_transcript_delta = false;
    let mut saw_transcript_final = false;

    for _ in 0..25 {
        let ev = recv_json_timeout(&mut stream).await;
        match ev["type"].as_str().unwrap_or("") {
            "tool_status" if ev["tool"] == "skyglide_apps" && ev["status"] == "ok" => {
                saw_tool_ok = true;
            }
            "audio_delta" => saw_audio_delta = true,
            "assistant_transcript" if ev["text"] == "Found Acme apps." => {
                if ev["isFinal"] == json!(true) {
                    saw_transcript_final = true;
                } else {
                    saw_transcript_delta = true;
                }
            }
            "phase" if ev["phase"] == "listening" && saw_audio_delta && saw_transcript_final => {
                break;
            }
            "error" => panic!("Gemini relay must not receive error, got: {ev}"),
            _ => {}
        }
    }

    assert!(saw_tool_ok, "expected skyglide_apps ok");
    assert!(saw_audio_delta, "expected audio_delta from gemini relay");
    assert!(
        saw_transcript_delta && saw_transcript_final,
        "expected delta and final assistant transcript flushed on response-done"
    );

    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let recorded = upstream_events.lock().await.clone();
    assert!(
        recorded
            .iter()
            .any(|e| e["type"] == "session-update" && e["config"].get("modalities").is_none()),
        "gemini relay must send session-update without modalities"
    );
    let tool_out_idx = recorded
        .iter()
        .position(|e| {
            e["type"] == "conversation-item-create"
                && e["item"]["type"] == "function-call-output"
                && e["item"]["callId"] == "gem_relay_call_7"
                && e["item"]["name"] == "skyglide_apps"
        })
        .expect("gemini relay must send function-call-output with callId and name");
    assert!(
        !recorded[tool_out_idx + 1..]
            .iter()
            .any(|e| e["type"] == "response-create" || e["type"] == "response.create"),
        "gemini-* over relay must NOT send redundant response-create after function-call-output!"
    );

    let q = upstream_query.lock().await.clone();
    assert_eq!(q.get("model").map(String::as_str), Some("gemini-3.8-live"));
    let hdrs = upstream_headers.lock().await.clone();
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer sk-cheaper-gemini-key"),
        "gemini relay must authenticate with Authorization Bearer header"
    );
    assert!(
        !hdrs.iter().any(|(k, _)| k == "x-goog-api-key"),
        "gemini relay must NOT send x-goog-api-key header"
    );

    daemon_handle.abort();
    relay_handle.abort();
}

#[test]
fn realtime_prompt_and_tools_document_deep_web_ax_and_vision_ocr() {
    use skyglide_daemon::engine::realtime::{
        build_openai_realtime_tools, realtime_system_instructions,
    };

    let prompt = realtime_system_instructions("zh-CN");
    assert!(
        prompt.contains("作品") && prompt.contains("OCR") && prompt.contains("skyglide_observe"),
        "realtime prompt must guide agent to use skyglide_observe / skyglide_act with deep web DOM + OCR fallback: {prompt}"
    );

    let tools = build_openai_realtime_tools();
    let observe_tool = tools
        .iter()
        .find(|t| t["name"] == "skyglide_observe")
        .expect("skyglide_observe tool must exist");
    assert_eq!(
        observe_tool["parameters"]["properties"]["ocr"]["type"],
        json!("boolean"),
        "skyglide_observe must expose optional boolean `ocr` parameter"
    );
    assert_eq!(
        observe_tool["parameters"]["properties"]["vision"]["type"],
        json!("boolean"),
        "skyglide_observe must expose optional boolean `vision` parameter"
    );
    assert!(
        prompt.contains("Screen")
            && prompt.contains("scrollInfo")
            && prompt.contains("postActionDelta")
            && prompt.contains("vision=true"),
        "realtime prompt must document Screen, vision/som, scrollInfo, and postActionDelta: {prompt}"
    );
}

#[tokio::test]
async fn v14_realtime_multimodal_vision_injection_and_safe_relay_guard() {
    use skyglide_daemon::engine::realtime::{
        WireDialect, build_gemini_realtime_image_input,
        build_wire_function_call_output_events_with_image, execute_realtime_tool_with_media,
    };

    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let engine = test_engine(Arc::clone(&driver), RuntimeConfig::default());

    let exec = execute_realtime_tool_with_media(
        &engine,
        "skyglide_observe",
        json!({ "app": "Screen", "vision": true }),
    )
    .await;
    assert!(exec.ok, "Screen observe must succeed: {}", exec.summary);
    assert_eq!(exec.result["imageIncluded"], json!(true));
    assert!(
        exec.result.get("screenshotBase64").is_none()
            && exec.result.get("somImageBase64").is_none(),
        "realtime tool JSON output must NEVER include raw base64"
    );
    let b64 = exec
        .image_jpeg_b64
        .as_deref()
        .expect("compact JPEG base64 must be returned out-of-band");
    let raw_bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .expect("valid base64");
    assert!(raw_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));

    // 1. Official OpenAI Realtime (`DotNotation`) injects input_image user item before response.create
    let result_json = serde_json::to_string(&exec.result).unwrap();
    let openai_events = build_wire_function_call_output_events_with_image(
        WireDialect::DotNotation,
        "gpt-realtime-2.1",
        "call_v14",
        "skyglide_observe",
        &result_json,
        Some(b64),
    );
    assert_eq!(openai_events.len(), 3);
    assert_eq!(openai_events[0]["item"]["type"], "function_call_output");
    assert_eq!(openai_events[1]["type"], "conversation.item.create");
    assert_eq!(openai_events[1]["item"]["role"], "user");
    assert_eq!(
        openai_events[1]["item"]["content"][0]["type"],
        "input_image"
    );
    assert!(
        openai_events[1]["item"]["content"][0]["image_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    assert_eq!(openai_events[2]["type"], "response.create");

    // 2. Hyphenated Relay guards safely (no unsupported input_image item that would crash voice session!)
    let relay_events = build_wire_function_call_output_events_with_image(
        WireDialect::HyphenatedRelay,
        "gemini-3.8-live",
        "call_v14_relay",
        "skyglide_observe",
        &result_json,
        Some(b64),
    );
    assert_eq!(relay_events.len(), 1);
    assert_eq!(relay_events[0]["item"]["type"], "function-call-output");

    // 3. Official Gemini Live injects `realtimeInput.mediaChunks` with `image/jpeg`
    let gemini_media = build_gemini_realtime_image_input(b64);
    assert_eq!(
        gemini_media["realtimeInput"]["mediaChunks"][0]["mimeType"],
        "image/jpeg"
    );
    assert_eq!(gemini_media["realtimeInput"]["mediaChunks"][0]["data"], b64);
}

#[test]
fn v142_dot_notation_turn_detection_defaults_and_lean_hyphenated_relay() {
    use skyglide_daemon::engine::realtime::{
        RealtimeSessionConfig, build_hyphenated_session_update, build_openai_session_update,
    };

    let mut cfg = RuntimeConfig::default();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_api_key = Some("sk-test".to_string());
    cfg.speech.realtime_model = Some("gpt-realtime-2.1".to_string());

    let session_cfg = RealtimeSessionConfig::from_speech(&cfg.speech).expect("valid openai cfg");
    let dot_update = build_openai_session_update(&session_cfg);
    assert_eq!(dot_update["type"], json!("session.update"));
    assert_eq!(
        dot_update["session"]["turn_detection"]["type"],
        json!("server_vad")
    );
    assert_eq!(
        dot_update["session"]["turn_detection"]["threshold"],
        json!(0.65)
    );
    assert_eq!(
        dot_update["session"]["turn_detection"]["prefix_padding_ms"],
        json!(300)
    );
    assert_eq!(
        dot_update["session"]["turn_detection"]["silence_duration_ms"],
        json!(650)
    );

    let relay_update = build_hyphenated_session_update(&session_cfg);
    assert_eq!(relay_update["type"], json!("session-update"));
    assert!(
        relay_update["config"].get("turn_detection").is_none(),
        "hyphenated session-update must stay lean without unsupported turn_detection key"
    );
}

#[test]
fn v15_all_ten_tools_register_cleanly_with_flat_primitive_agent_schemas() {
    use skyglide_daemon::engine::realtime::{
        RealtimeSessionConfig, build_gemini_live_tools, build_hyphenated_session_update,
        build_openai_realtime_tools, build_openai_session_update, realtime_system_instructions,
    };

    let mut cfg = RuntimeConfig::default();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_api_key = Some("sk-test".to_string());
    let session_cfg = RealtimeSessionConfig::from_speech(&cfg.speech).expect("valid cfg");

    let dot = build_openai_session_update(&session_cfg);
    let relay = build_hyphenated_session_update(&session_cfg);
    let gemini = build_gemini_live_tools();
    let openai_tools = build_openai_realtime_tools();

    assert_eq!(dot["session"]["tools"].as_array().unwrap().len(), 10);
    assert_eq!(relay["config"]["tools"].as_array().unwrap().len(), 10);
    assert_eq!(
        gemini[0]["functionDeclarations"].as_array().unwrap().len(),
        10
    );

    let required_new = [
        "skyglide_agent_handoff",
        "skyglide_agent_list",
        "skyglide_agent_read",
    ];
    for name in required_new {
        let tool = openai_tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        let schema_str = tool["parameters"].to_string();
        assert!(
            !schema_str.contains("oneOf")
                && !schema_str.contains("anyOf")
                && !schema_str.contains("$ref"),
            "tool {name} schema must remain strictly flat and primitive: {schema_str}"
        );
        let props = tool["parameters"]["properties"]
            .as_object()
            .expect("properties object");
        for (prop_name, prop_def) in props {
            let ptype = prop_def["type"].as_str().unwrap_or("");
            assert!(
                matches!(ptype, "string" | "boolean" | "integer"),
                "tool {name}.{prop_name} must be primitive, got {ptype}"
            );
        }
    }

    let prompt = realtime_system_instructions("zh-CN");
    assert!(prompt.contains("skyglide_agent_handoff"));
    assert!(prompt.contains("skyglide_agent_read"));
    assert!(prompt.contains("new_chat"));
    assert!(prompt.contains("active_chat"));
}

#[tokio::test]
async fn v15_realtime_mock_ws_executes_agent_handoff_and_agent_read_roundtrip() {
    use skyglide_daemon::engine::orca_bridge::{OrcaBridge, OrcaBridgeConfig};
    use std::os::unix::fs::PermissionsExt;

    let tmp_dir =
        std::env::temp_dir().join(format!("skyglide-rt-v15-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mock_orca_path = tmp_dir.join("mock-orca");
    let mock_script = r#"#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
if args[:2] == ["agent", "installed"]:
    print(json.dumps({"ok": True, "result": {"agents": [{"id": "antigravity", "name": "Antigravity", "default": True}]}}))
elif args[:2] == ["worktree", "show"]:
    print(json.dumps({"ok": True, "result": {"worktree": {"id": "wt::/tmp/demo", "displayName": "demo-repo", "path": "/tmp/demo"}, "botOwned": False}}))
elif args[:2] == ["agent", "launch"]:
    print(json.dumps({"ok": True, "result": {"orcaSessionId": "sess-rt-777"}}))
elif args[:2] == ["agent", "read"]:
    print(json.dumps({"ok": True, "result": {"orcaSessionId": args[2], "kind": "chat", "agent": "antigravity", "state": "done", "limited": False, "entries": [{"kind": "message", "role": "assistant", "text": "Report saved to analytics.md"}]}}))
else:
    print(json.dumps({"ok": True, "result": {"agents": []}}))
"#;
    std::fs::write(&mock_orca_path, mock_script).unwrap();
    let mut perms = std::fs::metadata(&mock_orca_path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&mock_orca_path, perms).unwrap();

    let recorded_outputs: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let out_log = Arc::clone(&recorded_outputs);

    let mock_upstream = Router::new().route(
        "/v1/realtime",
        get(move |ws: WebSocketUpgrade| {
            let out_log = Arc::clone(&out_log);
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    let mut stage = 0u8;
                    while let Some(Ok(frame)) = socket.recv().await {
                        if let AxumWsMessage::Text(raw) = frame
                            && let Ok(val) = serde_json::from_str::<Value>(&raw)
                        {
                            let t = val.get("type").and_then(Value::as_str).unwrap_or("");
                            if t == "conversation.item.create"
                                && val["item"]["type"] == "function_call_output"
                            {
                                out_log.lock().await.push(val["item"].clone());
                            }
                            if t == "response.create" && stage == 0 {
                                stage = 1;
                                // Trigger skyglide_agent_handoff
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.function_call_arguments.done",
                                            "call_id": "call_handoff_1",
                                            "name": "skyglide_agent_handoff",
                                            "arguments": json!({
                                                "prompt": "Write analytics.md from this screen",
                                                "attachScreen": true
                                            }).to_string()
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            } else if t == "response.create" && stage == 1 {
                                stage = 2;
                                // Then trigger skyglide_agent_read (defaults to lastHandoffSessionId)
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.function_call_arguments.done",
                                            "call_id": "call_read_1",
                                            "name": "skyglide_agent_read",
                                            "arguments": "{}".to_string()
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            } else if t == "response.create" && stage == 2 {
                                stage = 3;
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "response.audio_transcript.done",
                                            "transcript": "报告已经写入 analytics.md。"
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({ "type": "response.done" }).to_string().into(),
                                    ))
                                    .await;
                            }
                        }
                    }
                })
            }
        }),
    );

    let (upstream_port, upstream_handle) = spawn_axum(mock_upstream).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.planner.auto_prewarm = false;
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("ws://127.0.0.1:{upstream_port}/v1/realtime"));
    cfg.speech.realtime_model = Some("gpt-realtime-2.1".to_string());
    cfg.speech.realtime_api_key = Some("sk-test".to_string());

    let bridge = OrcaBridge::new(OrcaBridgeConfig {
        orca_bin_override: Some(mock_orca_path),
        handoffs_dir_override: Some(tmp_dir.join("handoffs")),
        ..OrcaBridgeConfig::default()
    });
    let engine =
        Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))).with_orca_bridge(bridge));
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;

    let (mut client_ws, _) =
        connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
            .await
            .expect("connect client ws");

    // Wait for session_ready & listening
    let _ = recv_json_timeout(&mut client_ws).await; // phase connecting
    let _ = recv_json_timeout(&mut client_ws).await; // session_ready
    let _ = recv_json_timeout(&mut client_ws).await; // phase listening

    // Send user text input to trigger handoff -> read roundtrip
    client_ws
        .send(TungMessage::Text(
            json!({ "type": "text_input", "text": "帮我把图表写成 analytics.md" })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();

    let mut saw_handoff_status = false;
    let mut saw_read_status = false;
    let mut saw_final_reply = false;
    for _ in 0..25 {
        let msg = recv_json_timeout(&mut client_ws).await;
        if msg["type"] == "tool_status"
            && msg["tool"] == "skyglide_agent_handoff"
            && msg["status"] == "ok"
        {
            saw_handoff_status = true;
        }
        if msg["type"] == "tool_status"
            && msg["tool"] == "skyglide_agent_read"
            && msg["status"] == "ok"
        {
            saw_read_status = true;
        }
        if msg["type"] == "assistant_transcript"
            && msg["isFinal"] == true
            && msg["text"]
                .as_str()
                .is_some_and(|t| t.contains("analytics.md"))
        {
            saw_final_reply = true;
            break;
        }
    }

    assert!(
        saw_handoff_status,
        "expected skyglide_agent_handoff ok tool_status"
    );
    assert!(
        saw_read_status,
        "expected skyglide_agent_read ok tool_status"
    );
    assert!(saw_final_reply, "expected final assistant transcript");

    let outs = recorded_outputs.lock().await.clone();
    assert_eq!(outs.len(), 2);
    let handoff_out: Value = serde_json::from_str(outs[0]["output"].as_str().unwrap()).unwrap();
    assert_eq!(handoff_out["sessionId"], json!("sess-rt-777"));
    assert_eq!(handoff_out["screenshotAttached"], json!(true));

    let read_out: Value = serde_json::from_str(outs[1]["output"].as_str().unwrap()).unwrap();
    assert_eq!(read_out["sessionId"], json!("sess-rt-777"));
    assert_eq!(read_out["state"], json!("done"));
    assert!(
        read_out["latestAssistantMessage"]
            .as_str()
            .unwrap_or("")
            .contains("analytics.md")
    );

    let _ = client_ws.close(None).await;
    daemon_handle.abort();
    upstream_handle.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn v192_openai_live_sessions_model_detection_and_url_derivation() {
    use skyglide_daemon::engine::realtime::{
        LiveDelegationIntent, UnknownEventTracker, WireDialect, classify_live_delegation_intent,
        is_openai_live_sessions_model, normalize_realtime_ws_url_for_model,
    };

    for live_model in [
        "gpt-live-1.1",
        "gpt-live-1",
        "GPT-LIVE-1.1",
        "openai/gpt-live-1.1",
    ] {
        assert!(
            is_openai_live_sessions_model(live_model),
            "expected `{live_model}` to select OpenAiLiveSessions"
        );
    }
    for non_live_model in [
        "gpt-realtime-2.1",
        "gpt-realtime-mini",
        "gemini-3.8-live",
        "qwen3-omni-flash-realtime",
    ] {
        assert!(
            !is_openai_live_sessions_model(non_live_model),
            "expected `{non_live_model}` NOT to select OpenAiLiveSessions"
        );
    }
    assert_eq!(
        WireDialect::OpenAiLiveSessions.as_str(),
        "openai_live_sessions"
    );

    // 1. CheaperInference /v1 + gpt-live-1.1 -> wss://api.cheaperinference.com/v1/live/sessions?model=gpt-live-1.1
    let ci_speech = SpeechConfig {
        voice_engine: "cloud-realtime".to_string(),
        realtime_provider: Some("openai".to_string()),
        realtime_base_url: Some("https://api.cheaperinference.com/v1".to_string()),
        realtime_model: Some("gpt-live-1.1".to_string()),
        realtime_voice: Some("marin".to_string()),
        realtime_api_key: Some("sk-ci-live".to_string()),
        ..SpeechConfig::default()
    };
    let ci_cfg = RealtimeSessionConfig::from_speech(&ci_speech).expect("ci live config");
    assert_eq!(ci_cfg.dialect, RealtimeDialect::OpenAiLiveSessions);
    assert_eq!(ci_cfg.sample_rate_in, 24_000);
    assert_eq!(ci_cfg.sample_rate_out, 24_000);
    assert_eq!(
        ci_cfg.build_upstream_url(),
        "wss://api.cheaperinference.com/v1/live/sessions?model=gpt-live-1.1"
    );

    // 2. CheaperInference bare host (no /v1) + gpt-live-1 -> /v1/live/sessions?model=gpt-live-1
    let (ci_bare, ci_bare_d) = normalize_realtime_ws_url_for_model(
        RealtimeProvider::OpenAi,
        "https://api.cheaperinference.com",
        "gpt-live-1",
    )
    .expect("ci bare live url");
    assert_eq!(ci_bare, "wss://api.cheaperinference.com/v1/live/sessions");
    assert_eq!(ci_bare_d, RealtimeDialect::OpenAiLiveSessions);

    // 3. Official api.openai.com/v1 + gpt-live-1.1 -> wss://api.openai.com/v1/live/sessions
    let oai_speech = SpeechConfig {
        voice_engine: "cloud-realtime".to_string(),
        realtime_provider: Some("openai".to_string()),
        realtime_base_url: Some("https://api.openai.com/v1".to_string()),
        realtime_model: Some("gpt-live-1.1".to_string()),
        realtime_api_key: Some("sk-oai-live".to_string()),
        ..SpeechConfig::default()
    };
    let oai_cfg = RealtimeSessionConfig::from_speech(&oai_speech).expect("oai live config");
    assert_eq!(oai_cfg.dialect, RealtimeDialect::OpenAiLiveSessions);
    assert_eq!(
        oai_cfg.build_upstream_url(),
        "wss://api.openai.com/v1/live/sessions"
    );

    // 4. Default wss://api.openai.com/v1/realtime + openai/gpt-live-1.1 -> /v1/live/sessions
    let oai_alias = SpeechConfig {
        voice_engine: "cloud-realtime".to_string(),
        realtime_provider: Some("openai".to_string()),
        realtime_base_url: Some("wss://api.openai.com/v1/realtime".to_string()),
        realtime_model: Some("openai/gpt-live-1.1".to_string()),
        realtime_api_key: Some("sk-oai-alias".to_string()),
        ..SpeechConfig::default()
    };
    let alias_cfg = RealtimeSessionConfig::from_speech(&oai_alias).expect("alias live config");
    assert_eq!(alias_cfg.dialect, RealtimeDialect::OpenAiLiveSessions);
    assert_eq!(
        alias_cfg.build_upstream_url(),
        "wss://api.openai.com/v1/live/sessions"
    );

    // 5. gpt-realtime-2.1 stays on /v1/realtime OpenAiRealtime on BOTH hosts!
    for host_url in [
        "https://api.cheaperinference.com/v1",
        "https://api.openai.com/v1",
    ] {
        let rt_speech = SpeechConfig {
            voice_engine: "cloud-realtime".to_string(),
            realtime_provider: Some("openai".to_string()),
            realtime_base_url: Some(host_url.to_string()),
            realtime_model: Some("gpt-realtime-2.1".to_string()),
            realtime_api_key: Some("sk-rt-keep".to_string()),
            ..SpeechConfig::default()
        };
        let rt_cfg = RealtimeSessionConfig::from_speech(&rt_speech).expect("rt config");
        assert_eq!(rt_cfg.dialect, RealtimeDialect::OpenAiRealtime);
        assert!(
            rt_cfg
                .build_upstream_url()
                .contains("/v1/realtime?model=gpt-realtime-2.1"),
            "gpt-realtime-2.1 must remain on /v1/realtime, got {}",
            rt_cfg.build_upstream_url()
        );
    }

    // 6. Delegation intent routing
    assert_eq!(
        classify_live_delegation_intent("看一下刚才那个 Orca Agent 进度怎么样了"),
        LiveDelegationIntent::ReadAgent
    );
    assert_eq!(
        classify_live_delegation_intent("帮我把页面分析写成 report.md"),
        LiveDelegationIntent::HandoffToAgent {
            delivery: "new_chat".to_string()
        }
    );
    assert_eq!(
        classify_live_delegation_intent("把这个分析报告发到当前对话"),
        LiveDelegationIntent::HandoffToAgent {
            delivery: "active_chat".to_string()
        }
    );
    assert_eq!(
        classify_live_delegation_intent("看看屏幕上有什么"),
        LiveDelegationIntent::ObserveScreen
    );
    assert_eq!(
        classify_live_delegation_intent("打开 Safari"),
        LiveDelegationIntent::DesktopTask
    );

    // 7. Unknown event tracker logs first-seen keys once per session
    let mut tracker = UnknownEventTracker::default();
    let sample = json!({ "type": "session.future_event", "z": 1, "a": 2 });
    assert_eq!(
        tracker.record_if_new("session.future_event", &sample),
        Some(vec!["a".to_string(), "type".to_string(), "z".to_string()])
    );
    assert_eq!(tracker.record_if_new("session.future_event", &sample), None);
}

#[tokio::test]
async fn v192_openai_live_sessions_mock_ws_full_roundtrip() {
    let upstream_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_headers: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let upstream_query: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));

    let ev_log = Arc::clone(&upstream_events);
    let hdr_log = Arc::clone(&upstream_headers);
    let q_log = Arc::clone(&upstream_query);

    let mock_live_upstream = Router::new().route(
        "/v1/live/sessions",
        get(
            move |headers: HeaderMap,
                  Query(params): Query<HashMap<String, String>>,
                  ws: WebSocketUpgrade| {
                let ev_log = Arc::clone(&ev_log);
                let hdr_log = Arc::clone(&hdr_log);
                let q_log = Arc::clone(&q_log);
                async move {
                    {
                        let mut h = hdr_log.lock().await;
                        for (k, v) in headers.iter() {
                            if let Ok(s) = v.to_str() {
                                h.push((k.as_str().to_ascii_lowercase(), s.to_string()));
                            }
                        }
                        *q_log.lock().await = params;
                    }
                    ws.on_upgrade(move |mut socket| async move {
                        let mut handled_audio = false;
                        while let Some(Ok(frame)) = socket.recv().await {
                            if let AxumWsMessage::Text(raw) = frame
                                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                            {
                                let t = val
                                    .get("type")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string();
                                ev_log.lock().await.push(val.clone());

                                if t == "session.start" {
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.started",
                                                "session": { "id": "live_sess_v192" }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else if t == "session.input_audio.append" && !handled_audio {
                                    handled_audio = true;
                                    // 1. Speech started -> audio_clear
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "session.input_audio.speech_started" })
                                                .to_string()
                                                .into(),
                                        ))
                                        .await;
                                    // 2. Unrecognized event type -> must be logged safely & ignored without crashing
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.telemetry.heartbeat",
                                                "seq": 1,
                                                "ok": true
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.telemetry.heartbeat",
                                                "seq": 2,
                                                "ok": true
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    // 3. Input transcript delta + done
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.input_transcript.delta",
                                                "delta": "看看屏幕"
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.input_transcript.done",
                                                "transcript": "看看屏幕上有什么"
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    // 4. Client delegation!
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.delegation.created",
                                                "delegation": {
                                                    "id": "del_screen_001"
                                                }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                } else if t == "session.commentary.append"
                                    && val.get("delegation_id").and_then(Value::as_str)
                                        == Some("del_screen_001")
                                {
                                    // Emit BOTH `delta` and `audio` field variants of session.output_audio.delta
                                    let pcm1 = base64::engine::general_purpose::STANDARD
                                        .encode([1u8, 2, 3, 4, 5, 6, 7, 8]);
                                    let pcm2 = base64::engine::general_purpose::STANDARD
                                        .encode([9u8, 10, 11, 12, 13, 14, 15, 16]);
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.output_audio.delta",
                                                "delta": pcm1
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.output_audio.delta",
                                                "audio": pcm2
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.output_transcript.delta",
                                                "delta": "当前屏幕显示 "
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.output_transcript.done",
                                                "transcript": "当前屏幕显示 Acme Settings 窗口。"
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({ "type": "session.output_audio.done" })
                                                .to_string()
                                                .into(),
                                        ))
                                        .await;
                                } else if t == "session.close" {
                                    let _ = socket
                                        .send(AxumWsMessage::Text(
                                            json!({
                                                "type": "session.closed",
                                                "usage": { "seconds": 3.5 }
                                            })
                                            .to_string()
                                            .into(),
                                        ))
                                        .await;
                                    break;
                                }
                            }
                        }
                    })
                }
            },
        ),
    );

    let (up_port, up_handle) = spawn_axum(mock_live_upstream).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.voice_preset_id = Some("realtime-openai".to_string());
    cfg.speech.realtime_provider = Some("openai".to_string());
    // Intentionally pass HTTP `/v1` base URL so URL normalizer derives `/v1/live/sessions`
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{up_port}/v1"));
    cfg.speech.realtime_model = Some("gpt-live-1.1".to_string());
    cfg.speech.realtime_voice = Some("marin".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("sk-live-secret-key".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(Arc::clone(&engine))).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect live sessions bridge");
    let (mut sink, mut stream) = ws.split();

    // Expect connecting -> session_ready (24kHz/24kHz) -> listening ONLY AFTER session.started
    let mut got_ready = false;
    let mut got_listening = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["provider"], json!("openai"));
            assert_eq!(ev["model"], json!("gpt-live-1.1"));
            assert_eq!(ev["voice"], json!("marin"));
            assert_eq!(ev["sampleRateIn"], json!(24000));
            assert_eq!(ev["sampleRateOut"], json!(24000));
            assert_eq!(ev["continuousAudio"], json!(true));
            got_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            got_listening = true;
            break;
        }
    }
    assert!(
        got_ready && got_listening,
        "expected session_ready + listening after session.started"
    );

    // Send 24kHz PCM16 binary audio chunk
    let mic_pcm = vec![12u8, 34, 56, 78, 90, 12];
    sink.send(TungMessage::Binary(mic_pcm.clone().into()))
        .await
        .unwrap();

    let mut saw_audio_clear = false;
    let mut saw_user_delta = false;
    let mut saw_user_final = false;
    let mut saw_delegation_running = false;
    let mut saw_delegation_ok = false;
    let mut audio_deltas: Vec<String> = Vec::new();
    let mut saw_asst_delta = false;
    let mut saw_asst_final = false;

    for _ in 0..30 {
        let ev = recv_json_timeout(&mut stream).await;
        match ev["type"].as_str().unwrap_or("") {
            "audio_clear" => saw_audio_clear = true,
            "user_transcript" => {
                if ev["isFinal"] == json!(false) && ev["text"] == "看看屏幕" {
                    saw_user_delta = true;
                }
                if ev["isFinal"] == json!(true) && ev["text"] == "看看屏幕上有什么" {
                    saw_user_final = true;
                }
            }
            "tool_status" => {
                if ev["status"] == "running" {
                    saw_delegation_running = true;
                }
                if ev["status"] == "ok" && ev["tool"] == "skyglide_observe" {
                    saw_delegation_ok = true;
                }
            }
            "audio_delta" => {
                assert_eq!(ev["sampleRate"], json!(24000));
                audio_deltas.push(ev["pcm16Base64"].as_str().unwrap().to_string());
            }
            "assistant_transcript" => {
                if ev["isFinal"] == json!(false) {
                    saw_asst_delta = true;
                }
                if ev["isFinal"] == json!(true) && ev["text"] == "当前屏幕显示 Acme Settings 窗口。"
                {
                    saw_asst_final = true;
                }
            }
            "phase" if ev["phase"] == "listening" && audio_deltas.len() == 2 && saw_asst_final => {
                break;
            }
            "error" => panic!("unexpected error in live sessions roundtrip: {ev}"),
            _ => {}
        }
    }

    assert!(saw_audio_clear, "expected audio_clear on speech_started");
    assert!(
        saw_user_delta && saw_user_final,
        "expected user transcripts"
    );
    assert!(
        saw_delegation_running && saw_delegation_ok,
        "expected delegation tool_status running + ok"
    );
    assert_eq!(
        audio_deltas.len(),
        2,
        "expected both delta & audio field variants of session.output_audio.delta"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&audio_deltas[0])
            .unwrap(),
        vec![1u8, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&audio_deltas[1])
            .unwrap(),
        vec![9u8, 10, 11, 12, 13, 14, 15, 16]
    );
    assert!(
        saw_asst_delta && saw_asst_final,
        "expected assistant delta + final transcript"
    );

    // Verify VoiceBridge ring buffer captured both user & assistant transcripts
    let recent = engine.voice_bridge.recent_transcripts(10);
    assert!(
        recent
            .iter()
            .any(|t| t.role == "user" && t.text == "看看屏幕上有什么"),
        "VoiceBridge must record user transcript, got {recent:?}"
    );
    assert!(
        recent
            .iter()
            .any(|t| t.role == "assistant" && t.text == "当前屏幕显示 Acme Settings 窗口。"),
        "VoiceBridge must record assistant transcript, got {recent:?}"
    );

    // Graceful client close -> MUST send session.close upstream
    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;

    let recorded = upstream_events.lock().await.clone();
    assert!(
        !recorded.is_empty(),
        "upstream must have recorded client events"
    );
    // 1st event MUST be session.start!
    assert_eq!(recorded[0]["type"], json!("session.start"));
    assert_eq!(recorded[0]["session"]["model"], json!("gpt-live-1.1"));
    assert_eq!(
        recorded[0]["session"]["audio"]["format"]["type"],
        json!("audio/pcm")
    );
    assert_eq!(
        recorded[0]["session"]["audio"]["format"]["rate"],
        json!(24000)
    );
    assert_eq!(
        recorded[0]["session"]["audio"]["output"]["voice"],
        json!("marin")
    );
    assert_eq!(
        recorded[0]["session"]["delegation"]["type"],
        json!("client")
    );

    // Audio append MUST appear AFTER session.start
    let audio_idx = recorded
        .iter()
        .position(|e| e["type"] == "session.input_audio.append")
        .expect("expected session.input_audio.append");
    assert!(audio_idx > 0);
    assert_eq!(
        recorded[audio_idx]["audio"],
        json!(base64::engine::general_purpose::STANDARD.encode(&mic_pcm))
    );

    // Delegation MUST send thinking.append + commentary.append with matching delegation_id
    assert!(
        recorded
            .iter()
            .any(|e| e["type"] == "session.thinking.append"
                && e["delegation_id"] == json!("del_screen_001")),
        "expected session.thinking.append with delegation_id=del_screen_001"
    );
    let commentary = recorded
        .iter()
        .find(|e| {
            e["type"] == "session.commentary.append"
                && e["delegation_id"] == json!("del_screen_001")
        })
        .expect("expected session.commentary.append with delegation_id=del_screen_001");
    assert!(
        commentary["content"]
            .as_str()
            .is_some_and(|c| c.contains("Acme Settings")),
        "commentary must include grounded observation, got {commentary}"
    );

    // Graceful close MUST send session.close
    assert!(
        recorded.iter().any(|e| e["type"] == "session.close"),
        "expected session.close on graceful client disconnect, got {recorded:?}"
    );

    // Verify headers & query params
    let q = upstream_query.lock().await.clone();
    assert_eq!(q.get("model").map(String::as_str), Some("gpt-live-1.1"));
    let hdrs = upstream_headers.lock().await.clone();
    assert!(
        hdrs.iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer sk-live-secret-key"),
        "Live Sessions upstream must receive Authorization Bearer header"
    );
    assert!(
        !hdrs.iter().any(|(k, _)| k == "openai-beta"),
        "Live Sessions upstream must NOT send legacy OpenAI-Beta: realtime=v1 header"
    );

    daemon_handle.abort();
    up_handle.abort();
}

#[tokio::test]
async fn v192_openai_live_sessions_pre_start_error_propagates_cleanly() {
    let mock_live_err = Router::new().route(
        "/v1/live/sessions",
        get(|ws: WebSocketUpgrade| async move {
            ws.on_upgrade(|mut socket| async move {
                if let Some(Ok(AxumWsMessage::Text(_))) = socket.recv().await {
                    let _ = socket
                        .send(AxumWsMessage::Text(
                            json!({
                                "type": "error",
                                "error": {
                                    "code": "model_unavailable",
                                    "message": "Model 'gpt-live-1.1' is not currently available."
                                }
                            })
                            .to_string()
                            .into(),
                        ))
                        .await;
                }
            })
        }),
    );

    let (up_port, up_handle) = spawn_axum(mock_live_err).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{up_port}/v1"));
    cfg.speech.realtime_model = Some("gpt-live-1.1".to_string());
    cfg.speech.realtime_api_key = Some("sk-live-err".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(engine)).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect ws");
    let (_, mut stream) = ws.split();

    let mut saw_error_phase = false;
    let mut saw_error_msg = false;
    for _ in 0..6 {
        let ev = recv_json_timeout(&mut stream).await;
        assert_ne!(
            ev["type"],
            json!("session_ready"),
            "must NOT send session_ready when session.start returns error"
        );
        if ev["type"] == "phase" && ev["phase"] == "error" {
            saw_error_phase = true;
        }
        if ev["type"] == "error" {
            assert_eq!(
                ev["message"],
                json!("Model 'gpt-live-1.1' is not currently available.")
            );
            assert_eq!(ev["recoverable"], json!(false));
            saw_error_msg = true;
            break;
        }
    }
    assert!(
        saw_error_phase && saw_error_msg,
        "expected phase=error + exact upstream error message"
    );

    daemon_handle.abort();
    up_handle.abort();
}

#[test]
fn v193_live_output_audio_tracker_and_wire_cancel_contract() {
    assert_eq!(AUDIBLE_PCM16_PEAK_THRESHOLD, 96);

    // Cancel contract: turn-based dialects send response.cancel / response-cancel;
    // OpenAiLiveSessions NEVER sends a bogus cancel or session.close event on barge-in.
    assert_eq!(
        build_wire_response_cancel(WireDialect::DotNotation),
        Some(json!({ "type": "response.cancel" }))
    );
    assert_eq!(
        build_wire_response_cancel(WireDialect::HyphenatedRelay),
        Some(json!({ "type": "response-cancel" }))
    );
    assert_eq!(
        build_wire_response_cancel(WireDialect::OpenAiLiveSessions),
        None
    );

    let all_zero = vec![0u8; 64];
    let quiet_95 = [95i16.to_le_bytes(), (-40i16).to_le_bytes()].concat();
    let audible_96 = [96i16.to_le_bytes(), 0i16.to_le_bytes()].concat();
    let audible_neg = [(-4200i16).to_le_bytes(), 120i16.to_le_bytes()].concat();

    assert_eq!(classify_pcm16_le_audible(&all_zero), (false, 0));
    assert_eq!(classify_pcm16_le_audible(&quiet_95), (false, 95));
    assert_eq!(classify_pcm16_le_audible(&audible_96), (true, 96));
    assert_eq!(classify_pcm16_le_audible(&audible_neg), (true, 4200));

    let mut tracker = LiveOutputAudioTracker::default();
    assert_eq!(tracker.observe_pcm16_le(&all_zero), None);
    assert_eq!(tracker.observe_pcm16_le(&quiet_95), None);
    assert_eq!(tracker.silent_out_frames, 2);
    assert_eq!(tracker.audible_out_frames, 0);
    assert_eq!(tracker.first_audible_out_peak, None);

    // First audible frame triggers the one-time (peak, silent_prefix_frames) notification
    assert_eq!(tracker.observe_pcm16_le(&audible_96), Some((96, 2)));
    assert_eq!(tracker.audible_out_frames, 1);
    assert_eq!(tracker.first_audible_out_peak, Some(96));

    // Subsequent audible frames increment count without re-firing first-audible alert
    assert_eq!(tracker.observe_pcm16_le(&audible_neg), None);
    assert_eq!(tracker.audible_out_frames, 2);
    assert_eq!(tracker.silent_out_frames, 2);
    assert_eq!(tracker.first_audible_out_peak, Some(96));
}

#[tokio::test]
async fn v193_openai_live_sessions_continuous_audio_and_safe_barge_in() {
    let upstream_events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_log = Arc::clone(&upstream_events);

    let mock_live_upstream = Router::new().route(
        "/v1/live/sessions",
        get(move |ws: WebSocketUpgrade| {
            let ev_log = Arc::clone(&ev_log);
            async move {
                ws.on_upgrade(move |mut socket| async move {
                    let mut audio_appends = 0usize;
                    while let Some(Ok(frame)) = socket.recv().await {
                        let AxumWsMessage::Text(txt) = frame else {
                            continue;
                        };
                        let Ok(ev) = serde_json::from_str::<Value>(&txt) else {
                            continue;
                        };
                        let ev_type = ev["type"].as_str().unwrap_or("").to_string();
                        ev_log.lock().await.push(ev);

                        if ev_type == "session.start" {
                            let _ = socket
                                .send(AxumWsMessage::Text(
                                    json!({
                                        "type": "session.started",
                                        "session": { "id": "live_v193_test" }
                                    })
                                    .to_string()
                                    .into(),
                                ))
                                .await;
                            // Immediately stream 2 continuous idle all-zero silence frames
                            let silent_b64 =
                                base64::engine::general_purpose::STANDARD.encode(vec![0u8; 64]);
                            for _ in 0..2 {
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "session.output_audio.delta",
                                            "delta": silent_b64
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            }
                        } else if ev_type == "session.input_audio.append" {
                            audio_appends += 1;
                            if audio_appends == 2 {
                                // Emit an audible reply frame once user speech arrives
                                let audible_pcm: Vec<u8> = [3200i16, -3200i16, 4000i16, -4000i16]
                                    .into_iter()
                                    .flat_map(i16::to_le_bytes)
                                    .collect();
                                let audible_b64 =
                                    base64::engine::general_purpose::STANDARD.encode(&audible_pcm);
                                let _ = socket
                                    .send(AxumWsMessage::Text(
                                        json!({
                                            "type": "session.output_audio.delta",
                                            "delta": audible_b64
                                        })
                                        .to_string()
                                        .into(),
                                    ))
                                    .await;
                            }
                        } else if ev_type == "session.close" {
                            break;
                        }
                    }
                })
            }
        }),
    );

    let (up_port, up_handle) = spawn_axum(mock_live_upstream).await;
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());

    let mut cfg = RuntimeConfig::default();
    cfg.speech.voice_engine = "cloud-realtime".to_string();
    cfg.speech.realtime_provider = Some("openai".to_string());
    cfg.speech.realtime_base_url = Some(format!("http://127.0.0.1:{up_port}/v1"));
    cfg.speech.realtime_model = Some("gpt-live-1.1".to_string());
    cfg.speech.realtime_voice = Some("marin".to_string());
    cfg.speech.realtime_audio_output = true;
    cfg.speech.realtime_api_key = Some("sk-live-v193".to_string());

    let engine = test_engine(driver, cfg);
    let (daemon_port, daemon_handle) = spawn_axum(build_router(engine)).await;

    let (ws, _) = connect_async(format!("ws://127.0.0.1:{daemon_port}/voice/realtime/ws"))
        .await
        .expect("connect live ws");
    let (mut sink, mut stream) = ws.split();

    let mut saw_continuous_ready = false;
    for _ in 0..4 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "session_ready" {
            assert_eq!(ev["continuousAudio"], json!(true));
            saw_continuous_ready = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            break;
        }
    }
    assert!(
        saw_continuous_ready,
        "OpenAiLiveSessions must advertise continuousAudio=true"
    );

    // 1. Send 1 digital-zero continuous silence frame + 1 audible voice frame
    let silence_chunk = vec![0u8; 64];
    let voice_chunk: Vec<u8> = [1200i16, -1200i16, 2400i16, -2400i16]
        .into_iter()
        .flat_map(i16::to_le_bytes)
        .collect();
    sink.send(TungMessage::Binary(silence_chunk.into()))
        .await
        .unwrap();
    sink.send(TungMessage::Binary(voice_chunk.into()))
        .await
        .unwrap();

    // Receive the 2 silent prefix deltas + 1 audible delta
    let mut received_deltas = 0usize;
    while received_deltas < 3 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "audio_delta" {
            received_deltas += 1;
        }
    }

    // 2. Send client barge_in -> daemon clears local playback but MUST NOT send response.cancel or session.close!
    sink.send(TungMessage::Text(
        json!({ "type": "barge_in" }).to_string().into(),
    ))
    .await
    .unwrap();

    let mut saw_local_clear = false;
    let mut saw_listening_after_barge_in = false;
    for _ in 0..6 {
        let ev = recv_json_timeout(&mut stream).await;
        if ev["type"] == "audio_clear" {
            saw_local_clear = true;
        }
        if ev["type"] == "phase" && ev["phase"] == "listening" {
            saw_listening_after_barge_in = true;
            break;
        }
    }
    assert!(
        saw_local_clear && saw_listening_after_barge_in,
        "barge_in must emit local audio_clear + listening phase"
    );

    // 3. Session must STILL be alive after barge_in -> send another live audio chunk before closing
    sink.send(TungMessage::Binary(vec![0u8; 64].into()))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let recorded_before_close = upstream_events.lock().await.clone();
    assert!(
        !recorded_before_close.iter().any(|e| matches!(
            e["type"].as_str(),
            Some("response.cancel" | "response-cancel" | "session.close")
        )),
        "OpenAiLiveSessions barge_in MUST NEVER send response.cancel or session.close upstream, got {recorded_before_close:?}"
    );
    let append_count = recorded_before_close
        .iter()
        .filter(|e| e["type"] == "session.input_audio.append")
        .count();
    assert_eq!(
        append_count, 3,
        "expected all 3 continuous audio frames (including zero-filled silence & post-barge-in frame) to reach upstream"
    );

    // 4. Clean close sends session.close
    sink.send(TungMessage::Text(
        json!({ "type": "close" }).to_string().into(),
    ))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let recorded_final = upstream_events.lock().await.clone();
    assert!(
        recorded_final.iter().any(|e| e["type"] == "session.close"),
        "expected session.close on explicit close"
    );

    daemon_handle.abort();
    up_handle.abort();
}
