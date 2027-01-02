use crate::config::{ConfigUpdatePatch, ExecutionMode, SpeechConfig, apply_config_patch_raw};
use crate::engine::executor::{SkyGlideEngine, TaskParams};
use crate::engine::orca_bridge::{AgentHandoffRequest, AgentReadRequest};
use crate::engine::realtime::handle_realtime_websocket;
use crate::engine::safety::ApprovalDecision;
use crate::engine::voice_bridge::{VoiceSayRequest, VoiceStartRequest};
use crate::engine::voice_presets::{is_loopback_url, parse_asr_response_text};
use crate::mcp::handle_mcp_http;
use crate::platform::TargetSelector;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{delete, get, post},
};
use futures_util::Stream;
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

const MAX_AUDIO_UPLOAD_BYTES: usize = 15 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StopRequest {
    pub reason: Option<String>,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    #[serde(default)]
    pub all: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct WarmPlannerRequest {
    #[serde(default)]
    pub reset: bool,
    #[serde(default)]
    pub wait: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OverlayTestRequest {
    pub clear_delay_ms: Option<u64>,
    pub mode: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceDispatchRequest {
    pub text: String,
    #[serde(alias = "targetApp")]
    pub app: Option<String>,
    pub window_id: Option<u32>,
    pub mode: Option<ExecutionMode>,
    pub until: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStateUpdateRequest {
    pub open: bool,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub partial_text: Option<String>,
    #[serde(default)]
    pub final_text: Option<String>,
    #[serde(default)]
    pub preset_label: Option<String>,
    #[serde(default)]
    pub barge_in_count: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OverlayVoiceCommandRequest {
    #[serde(default)]
    pub locale: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStateQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
pub struct VoiceTranscribeQuery {
    pub language: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct RealtimeWsQuery {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct VoicePresetsQuery {
    #[serde(default)]
    pub refresh: bool,
    pub lang: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePresetDownloadRequest {
    #[serde(default = "default_auto_activate")]
    pub auto_activate: bool,
}

fn default_auto_activate() -> bool {
    true
}

impl Default for VoicePresetDownloadRequest {
    fn default() -> Self {
        Self {
            auto_activate: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRespondRequest {
    pub approval_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentListQuery {
    pub workspace: Option<String>,
    pub state: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentReadQuery {
    #[serde(alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(alias = "session_query")]
    pub session_query: Option<String>,
    pub limit: Option<usize>,
}

pub fn build_router(engine: Arc<SkyGlideEngine>) -> Router {
    Router::new()
        .route("/mcp", post(handle_mcp_http))
        .route("/mcp/tasks", post(crate::mcp::tasks::http))
        .with_state(engine.clone())
        .merge(console_routes(engine))
}

// This router is mounted only behind a separate local console capability in
// managed mode. Never give the overlay an unrestricted MCP endpoint.
pub(crate) fn console_routes(engine: Arc<SkyGlideEngine>) -> Router {
    let transcribe_route = Router::new()
        .route("/voice/transcribe", post(voice_transcribe_handler))
        .layer(DefaultBodyLimit::max(MAX_AUDIO_UPLOAD_BYTES + 1024));

    Router::new()
        .route("/health", get(health_handler))
        .route("/status", get(status_handler))
        .route("/lanes", get(lanes_handler))
        .route("/config", get(get_config_handler).post(post_config_handler))
        .route("/accounts", get(get_accounts_handler))
        .route("/accounts/refresh", post(refresh_accounts_handler))
        .route("/planner/warm", post(warm_planner_handler))
        .route("/overlay/test", post(overlay_test_handler))
        .route("/overlay/voice/toggle", post(overlay_voice_toggle_handler))
        .route("/overlay/voice/open", post(overlay_voice_open_handler))
        .route("/overlay/voice/close", post(overlay_voice_close_handler))
        .route("/approval/respond", post(approval_respond_handler))
        .route(
            "/voice/state",
            get(get_voice_state_handler).post(voice_state_handler),
        )
        .route("/voice/start", post(voice_start_handler))
        .route("/voice/stop", post(voice_stop_handler))
        .route("/voice/say", post(voice_say_handler))
        .route("/voice/dispatch", post(voice_dispatch_handler))
        .route("/voice/realtime/ws", get(voice_realtime_ws_handler))
        .route("/agent/list", get(agent_list_handler))
        .route("/agent/handoff", post(agent_handoff_handler))
        .route("/agent/read", get(agent_read_handler))
        .route("/voice/presets", get(list_voice_presets_handler))
        .route(
            "/voice/presets/{id}/download",
            post(download_voice_preset_handler),
        )
        .route(
            "/voice/presets/{id}/cancel",
            post(cancel_voice_download_handler),
        )
        .route(
            "/voice/presets/{id}/activate",
            post(activate_voice_preset_handler),
        )
        .route("/voice/presets/{id}", delete(delete_voice_preset_handler))
        .merge(transcribe_route)
        .route("/stop", post(stop_handler))
        .route("/history", get(history_handler))
        .route("/events", get(events_sse_handler))
        .with_state(engine)
}

async fn check_control_auth(
    engine: &SkyGlideEngine,
    headers: &HeaderMap,
) -> Result<(), StatusCode> {
    check_control_auth_with_query(engine, headers, None).await
}

async fn check_control_auth_with_query(
    engine: &SkyGlideEngine,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> Result<(), StatusCode> {
    let expected = engine.config.read().await.control_token.clone();
    let Some(token) = expected else {
        return Ok(());
    };
    let provided = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| {
            headers
                .get("x-skyglide-token")
                .and_then(|v| v.to_str().ok())
        })
        .or(query_token);
    if provided == Some(token.as_str()) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn is_loopback_host_header(headers: &HeaderMap) -> bool {
    if let Some(host_val) = headers.get("host").and_then(|v| v.to_str().ok()) {
        let host_lower = host_val.trim().to_ascii_lowercase();
        let host_only = if host_lower.starts_with('[') {
            host_lower
                .split(']')
                .next()
                .map(|s| format!("{s}]"))
                .unwrap_or_default()
        } else {
            host_lower.split(':').next().unwrap_or("").to_string()
        };
        if !matches!(host_only.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
            return false;
        }
    }
    if let Some(origin_val) = headers.get("origin").and_then(|v| v.to_str().ok()) {
        let lower = origin_val.trim().to_ascii_lowercase();
        let ok = lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("http://[::1]")
            || lower.starts_with("https://127.0.0.1")
            || lower.starts_with("https://localhost");
        if !ok {
            return false;
        }
    }
    true
}

async fn voice_realtime_ws_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(query): Query<RealtimeWsQuery>,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    if !is_loopback_host_header(&headers) {
        return Err(StatusCode::FORBIDDEN);
    }
    check_control_auth_with_query(&engine, &headers, query.token.as_deref()).await?;
    #[cfg(unix)]
    let activity = crate::engine::shared::Activity::begin();
    Ok(ws.on_upgrade(move |socket| async move {
        #[cfg(unix)]
        let _activity = activity;
        handle_realtime_websocket(engine, socket).await
    }))
}

async fn health_handler(State(engine): State<Arc<SkyGlideEngine>>) -> impl IntoResponse {
    let busy =
        !engine.list_active_lanes().await.is_empty() || engine.voice_session_state().await.open;
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "service": "skyglide-daemon",
            "standalone": crate::config::is_standalone(),
            "busy": busy,
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id()
        })),
    )
}

async fn status_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    Ok(Json(engine.status().await))
}

async fn lanes_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let lanes = engine.list_active_lanes().await;
    let active_background_lanes = lanes
        .iter()
        .filter(|l| l.mode == ExecutionMode::Background)
        .count();
    Ok(Json(json!({
        "lanes": lanes,
        "count": lanes.len(),
        "activeBackgroundLanes": active_background_lanes
    })))
}

async fn get_config_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    Ok(Json(engine.public_config().await))
}

async fn post_config_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(patch): Json<ConfigUpdatePatch>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    if crate::engine::journal::managed()
        && (patch
            .agent_default_mode
            .is_some_and(|m| m != ExecutionMode::Background)
            || patch.block_sensitive_actions == Some(false)
            || patch.interactive_approval == Some(false)
            || patch.yield_on_mouse_move == Some(false))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let _ = apply_config_patch_raw(&engine.config, patch).await;
    let updated = engine.on_config_changed().await;
    Ok(Json(updated))
}

async fn get_accounts_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let accounts = engine.get_accounts().await;
    let config = engine.public_config().await;
    Ok(Json(json!({
        "accounts": accounts,
        "config": config
    })))
}

async fn refresh_accounts_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let accounts = engine.refresh_accounts().await;
    let config = engine.on_config_changed().await;
    Ok(Json(json!({
        "accounts": accounts,
        "config": config
    })))
}

async fn warm_planner_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<WarmPlannerRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let config = engine.warm_planner(req.reset, req.wait).await;
    Ok(Json(json!({
        "ok": true,
        "config": config,
        "resolvedPlannerProvider": config.resolved_planner_provider,
        "plannerModel": config.planner_model,
        "warmSessionState": config.warm_session_state,
        "warmSessionTurns": config.warm_session_turns,
        "accountLabel": config.account_label
    })))
}

async fn overlay_test_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<OverlayTestRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let test_mode = req.mode.as_deref().unwrap_or("tour");
    engine
        .trigger_overlay_test_with_mode(req.clear_delay_ms, Some(test_mode))
        .await;
    Ok(Json(
        json!({ "ok": true, "emitted": true, "mode": test_mode }),
    ))
}

async fn overlay_voice_toggle_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<OverlayVoiceCommandRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    engine.emit_overlay_voice_command("voice_panel_toggle", req.locale.as_deref());
    let session = engine.voice_session_state().await;
    Ok(Json(json!({
        "ok": true,
        "command": "voice_panel_toggle",
        "sseSubscribers": engine.sse_subscriber_count(),
        "voiceSession": session
    })))
}

async fn overlay_voice_open_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<OverlayVoiceCommandRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    engine.emit_overlay_voice_command("voice_panel_open", req.locale.as_deref());
    let session = engine.voice_session_state().await;
    Ok(Json(json!({
        "ok": true,
        "command": "voice_panel_open",
        "sseSubscribers": engine.sse_subscriber_count(),
        "voiceSession": session
    })))
}

async fn overlay_voice_close_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<OverlayVoiceCommandRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    engine.emit_overlay_voice_command("voice_panel_close", req.locale.as_deref());
    let session = engine.voice_session_state().await;
    Ok(Json(json!({
        "ok": true,
        "command": "voice_panel_close",
        "sseSubscribers": engine.sse_subscriber_count(),
        "voiceSession": session
    })))
}

async fn get_voice_state_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(query): Query<VoiceStateQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let payload = engine.voice_status(query.limit).await;
    Ok((StatusCode::OK, Json(payload)))
}

async fn voice_state_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<VoiceStateUpdateRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let updated = engine
        .update_voice_session_state(
            req.open,
            req.phase,
            req.partial_text,
            req.final_text,
            req.preset_label,
            req.barge_in_count,
        )
        .await;
    Ok((
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "voiceSession": updated
        })),
    ))
}

async fn voice_start_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<VoiceStartRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let res = engine.voice_start(req).await;
    Ok((StatusCode::OK, Json(res)))
}

async fn voice_stop_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let res = engine.voice_stop().await;
    Ok((StatusCode::OK, Json(res)))
}

async fn voice_say_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<VoiceSayRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine.voice_say(req).await {
        Ok(res) => Ok((
            StatusCode::OK,
            Json(serde_json::to_value(res).unwrap_or_else(|_| json!({ "ok": true }))),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn approval_respond_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<ApprovalRespondRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine
        .respond_approval(&req.approval_id, req.decision)
        .await
    {
        Ok(info) => Ok((
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "approvalId": info.approval_id,
                "runId": info.run_id,
                "decision": req.decision
            })),
        )),
        Err(err) => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn voice_dispatch_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<VoiceDispatchRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let mode = if crate::engine::journal::managed() {
        let selected = engine.config.read().await.safety.default_mode;
        if req.mode == Some(ExecutionMode::Drive) && selected != ExecutionMode::Drive {
            return Err(StatusCode::FORBIDDEN);
        }
        Some(req.mode.unwrap_or(ExecutionMode::Background))
    } else {
        req.mode
    };
    let trimmed = req.text.trim();
    if trimmed.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "`text` must be non-empty" })),
        ));
    }

    engine
        .voice_bridge
        .record_transcript("user", trimmed, "local_vad");

    let selector =
        if req.app.as_deref().is_some_and(|a| !a.trim().is_empty()) || req.window_id.is_some() {
            TargetSelector {
                app: req
                    .app
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string),
                window_id: req.window_id,
                ..TargetSelector::default()
            }
        } else {
            // Leave empty so `run_task` can fast-path app launches or auto-infer Dock/Desktop
            // from the utterance before falling back to the frontmost app window.
            TargetSelector::default()
        };

    match engine
        .run_task(TaskParams {
            selector,
            goal: trimmed.to_string(),
            session: Some("voice-local".into()),
            until: req.until,
            mode,
            ..TaskParams::default()
        })
        .await
    {
        Ok(result) => {
            let value =
                serde_json::to_value(result).unwrap_or_else(|_| json!({ "status": "unverified" }));
            Ok((StatusCode::OK, Json(value)))
        }
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )),
    }
}

async fn list_voice_presets_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(query): Query<VoicePresetsQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let resp = engine
        .list_voice_presets(query.refresh, query.lang.as_deref())
        .await;
    Ok((StatusCode::OK, Json(resp)))
}

async fn download_voice_preset_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    AxumPath(preset_id): AxumPath<String>,
    body: Option<Json<VoicePresetDownloadRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    match engine
        .download_voice_preset(&preset_id, req.auto_activate)
        .await
    {
        Ok(progress) => Ok((
            StatusCode::ACCEPTED,
            Json(json!({
                "ok": true,
                "progress": progress
            })),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn cancel_voice_download_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    AxumPath(preset_id): AxumPath<String>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine.cancel_voice_download(&preset_id).await {
        Ok(cancelled) => Ok((
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "presetId": preset_id,
                "cancelled": cancelled
            })),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn activate_voice_preset_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    AxumPath(preset_id): AxumPath<String>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine.activate_voice_preset(&preset_id).await {
        Ok(config) => Ok((
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "presetId": config.voice_preset_id,
                "config": config
            })),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn delete_voice_preset_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    AxumPath(preset_id): AxumPath<String>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine.delete_voice_preset(&preset_id).await {
        Ok((deleted, config)) => Ok((
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "presetId": preset_id,
                "deleted": deleted,
                "config": config
            })),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn voice_transcribe_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(query): Query<VoiceTranscribeQuery>,
    body: Bytes,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;

    if body.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "empty audio payload" })),
        ));
    }
    if body.len() > MAX_AUDIO_UPLOAD_BYTES {
        return Ok((
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "ok": false, "error": "audio payload exceeds 15 MiB limit" })),
        ));
    }

    let speech = {
        let cfg = engine.config.read().await;
        cfg.speech.clone()
    };

    let effective_lang = query
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(SpeechConfig::normalize_speech_language)
        .unwrap_or_else(|| speech.speech_language.clone());
    let preset_id = speech.effective_preset_id();

    if speech.voice_engine == "local-whisper" {
        let resolved_path = speech
            .speech_model_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                engine
                    .voice_presets
                    .resolve_model_path_for_preset(&preset_id)
            });

        let Some(model_path) = resolved_path else {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "error": format!("local Whisper model for `{preset_id}` is not downloaded")
                })),
            ));
        };

        match engine
            .voice_presets
            .transcribe_local_whisper(&model_path, &body, &effective_lang)
            .await
        {
            Ok(res) => {
                if !res.text.trim().is_empty() {
                    engine
                        .voice_bridge
                        .record_transcript("user", res.text.trim(), "local_vad");
                }
                return Ok((
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "text": res.text,
                        "language": res.language,
                        "elapsedMs": res.elapsed_ms,
                        "durationMs": res.elapsed_ms,
                        "engine": "local-whisper",
                        "presetId": preset_id,
                        "model": speech.speech_model
                    })),
                ));
            }
            Err(err) => {
                return Ok((
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "error": err
                    })),
                ));
            }
        }
    }

    let base_url = speech.speech_base_url.trim_end_matches('/').to_string();
    let model = speech.speech_model.clone();
    let api_key = speech.speech_api_key.clone();

    let api_language = match effective_lang.as_str() {
        "zh-CN" | "zh-TW" => Some("zh"),
        "en" => Some("en"),
        "es" => Some("es"),
        "ru" => Some("ru"),
        _ => None,
    };

    let boundary = format!("skyglide-asr-{}", uuid::Uuid::new_v4().simple());
    let multipart_body = build_asr_multipart_body(&boundary, &body, &model, api_language);

    let url = format!("{base_url}/audio/transcriptions");
    let mut client_builder = reqwest::Client::builder().timeout(Duration::from_secs(60));
    if is_loopback_url(&base_url) {
        client_builder = client_builder.no_proxy();
    }
    let client = client_builder.build().unwrap_or_default();

    let t0 = Instant::now();
    let mut req_builder = client
        .post(&url)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(multipart_body);

    if let Some(key) = api_key.as_deref().filter(|k| !k.trim().is_empty()) {
        req_builder = req_builder.bearer_auth(key);
    }

    let resp = match req_builder.send().await {
        Ok(r) => r,
        Err(err) => {
            return Ok((
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "ok": false,
                    "error": format!("ASR upstream request failed ({url}): {err}")
                })),
            ));
        }
    };

    let upstream_status = resp.status();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let raw_text = resp.text().await.unwrap_or_default();
    if !upstream_status.is_success() {
        return Ok((
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "ok": false,
                "error": format!("ASR upstream returned {}: {}", upstream_status.as_u16(), raw_text)
            })),
        ));
    }

    let transcript = parse_asr_response_text(&raw_text, content_type.as_deref());
    let elapsed_ms = t0.elapsed().as_millis() as u64;
    if !transcript.trim().is_empty() {
        engine
            .voice_bridge
            .record_transcript("user", transcript.trim(), "local_vad");
    }

    Ok((
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "text": transcript.trim(),
            "language": api_language,
            "elapsedMs": elapsed_ms,
            "durationMs": elapsed_ms,
            "engine": "openai-compatible",
            "presetId": preset_id,
            "model": model
        })),
    ))
}

fn build_asr_multipart_body(
    boundary: &str,
    wav_bytes: &[u8],
    model: &str,
    language: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(wav_bytes.len() + 512);
    // File part
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"recording.wav\"\r\n",
    );
    out.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    out.extend_from_slice(wav_bytes);
    out.extend_from_slice(b"\r\n");

    // Model part
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(b"Content-Disposition: form-data; name=\"model\"\r\n\r\n");
    out.extend_from_slice(model.as_bytes());
    out.extend_from_slice(b"\r\n");

    // Optional language part
    if let Some(lang) = language {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        out.extend_from_slice(b"Content-Disposition: form-data; name=\"language\"\r\n\r\n");
        out.extend_from_slice(lang.as_bytes());
        out.extend_from_slice(b"\r\n");
    }

    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

async fn stop_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    body: Option<Json<StopRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let reason = req
        .reason
        .unwrap_or_else(|| "emergency stop via control API".to_string());
    let outcome = engine
        .stop_scoped(req.session.as_deref(), req.all.unwrap_or(false), &reason)
        .await;
    Ok(Json(outcome))
}

async fn history_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(q): Query<HistoryQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let items = engine.history(q.limit.unwrap_or(20)).await;
    Ok(Json(json!({ "runs": items })))
}

async fn agent_list_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(q): Query<AgentListQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine
        .list_orca_agents(q.workspace.as_deref(), q.state.as_deref(), q.limit)
        .await
    {
        Ok(res) => Ok((
            StatusCode::OK,
            Json(serde_json::to_value(res).unwrap_or_else(|_| json!({ "ok": true }))),
        )),
        Err(err) => Ok((
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn agent_handoff_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Json(req): Json<AgentHandoffRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    match engine.handoff_to_orca_agent(req).await {
        Ok(res) => Ok((
            StatusCode::OK,
            Json(serde_json::to_value(res).unwrap_or_else(|_| json!({ "ok": true }))),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

async fn agent_read_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
    Query(q): Query<AgentReadQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let req = AgentReadRequest {
        session_id: q.session_id,
        session_query: q.session_query,
        limit: q.limit,
    };
    match engine.read_orca_agent(req).await {
        Ok(res) => Ok((
            StatusCode::OK,
            Json(serde_json::to_value(res).unwrap_or_else(|_| json!({ "ok": true }))),
        )),
        Err(err) => Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )),
    }
}

struct TrackedSseStream<S> {
    inner: Pin<Box<S>>,
    shutdown: Pin<Box<tokio_util::sync::WaitForCancellationFutureOwned>>,
    counter: Arc<AtomicUsize>,
}

impl<S> TrackedSseStream<S> {
    fn new(
        stream: S,
        shutdown_token: tokio_util::sync::CancellationToken,
        counter: Arc<AtomicUsize>,
    ) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self {
            inner: Box::pin(stream),
            shutdown: Box::pin(shutdown_token.cancelled_owned()),
            counter,
        }
    }
}

impl<S: Stream<Item = Result<Event, Infallible>>> Stream for TrackedSseStream<S> {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if std::future::Future::poll(self.shutdown.as_mut(), cx).is_ready() {
            return Poll::Ready(None);
        }
        self.inner.as_mut().poll_next(cx)
    }
}

impl<S> Drop for TrackedSseStream<S> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn events_sse_handler(
    State(engine): State<Arc<SkyGlideEngine>>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    check_control_auth(&engine, &headers).await?;
    let rx = engine.subscribe_events();
    let initial = tokio_stream::once(Ok(Event::default().comment("connected")));
    let updates = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => {
            let payload = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".to_string());
            Some(Ok(Event::default().event("skyglide").data(payload)))
        }
        Err(_) => None,
    });
    let stream = TrackedSseStream::new(
        initial.chain(updates),
        engine.shutdown_token(),
        engine.sse_subscriber_counter(),
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
