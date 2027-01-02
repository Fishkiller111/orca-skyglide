use crate::config::SpeechConfig;
use crate::engine::executor::{ObserveParams, SkyGlideEngine, TaskParams, now_ms};
use crate::engine::orca_bridge::{AgentHandoffRequest, AgentReadRequest};
use crate::engine::voice_bridge::{
    ActiveRealtimeHandle, RealtimeInjectCommand, RealtimeRegistrationGuard,
};
use crate::engine::voice_presets::VoicePresetManager;
use crate::mcp::tools::dispatch_tool_call_with_default_mode;
use crate::platform::TargetSelector;
use axum::extract::ws::{Message as AxumWsMessage, WebSocket};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as TungMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

const MAX_TOOL_OUTPUT_CHARS: usize = 6_000;
const OPENAI_OFFICIAL_HOST: &str = "api.openai.com";
const GOOGLE_GEMINI_OFFICIAL_HOST: &str = "generativelanguage.googleapis.com";
const GOOGLE_GEMINI_DEFAULT_BIDI_PATH: &str =
    "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const HANDSHAKE_DIALECT_PEEK_MS: u64 = 350;
const RESPONSE_IN_PROGRESS_SAFETY_TIMEOUT_SECS: u64 = 4;
const LIVE_SESSIONS_START_TIMEOUT_SECS: u64 = 15;
const MAX_UNKNOWN_EVENT_TYPES_PER_SESSION: usize = 64;
const MAX_LIVE_PRE_START_AUDIO_CHUNKS: usize = 16;
const MAX_LIVE_COMMENTARY_CHARS: usize = 1_800;
pub const AUDIBLE_PCM16_PEAK_THRESHOLD: u16 = 96;

static LIVE_EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_live_event_id(prefix: &str) -> String {
    let seq = LIVE_EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("evt_{prefix}_{seq:04}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimeProvider {
    QwenOmni,
    GeminiLive,
    OpenAi,
}

impl RealtimeProvider {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::QwenOmni => "qwen-omni",
            Self::GeminiLive => "gemini-live",
            Self::OpenAi => "openai",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Option<Self> {
        match SpeechConfig::normalize_realtime_provider(raw)?.as_str() {
            "qwen-omni" => Some(Self::QwenOmni),
            "gemini-live" => Some(Self::GeminiLive),
            "openai" => Some(Self::OpenAi),
            _ => None,
        }
    }

    pub fn dialect(&self) -> RealtimeDialect {
        match self {
            Self::QwenOmni | Self::OpenAi => RealtimeDialect::OpenAiRealtime,
            Self::GeminiLive => RealtimeDialect::GeminiLive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimeDialect {
    OpenAiRealtime,
    GeminiLive,
    OpenAiLiveSessions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireDialect {
    DotNotation,
    HyphenatedRelay,
    OpenAiLiveSessions,
}

impl WireDialect {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DotNotation => "dot_notation",
            Self::HyphenatedRelay => "hyphenated_relay",
            Self::OpenAiLiveSessions => "openai_live_sessions",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RealtimeSessionConfig {
    pub provider: RealtimeProvider,
    pub dialect: RealtimeDialect,
    pub preset_id: String,
    pub preset_label: String,
    pub base_url: String,
    pub model: String,
    pub voice: String,
    pub audio_output: bool,
    pub api_key: Option<String>,
    pub sample_rate_in: u32,
    pub sample_rate_out: u32,
    pub speech_language: String,
}

impl RealtimeSessionConfig {
    pub fn from_speech(speech: &SpeechConfig) -> Result<Self, String> {
        let provider = speech
            .realtime_provider
            .as_deref()
            .and_then(RealtimeProvider::from_str_lossy)
            .or_else(|| {
                speech
                    .voice_preset_id
                    .as_deref()
                    .and_then(RealtimeProvider::from_str_lossy)
            })
            .unwrap_or(RealtimeProvider::QwenOmni);

        let spec = VoicePresetManager::realtime_preset_spec(provider.as_str())
            .ok_or_else(|| format!("unknown realtime provider `{}`", provider.as_str()))?;

        let raw_base_url = speech
            .realtime_base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(spec.default_url);

        let model = speech
            .realtime_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(spec.default_model)
            .to_string();

        let (base_url, dialect) =
            normalize_realtime_ws_url_for_model(provider, raw_base_url, &model)?;

        let voice = speech
            .realtime_voice
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(spec.default_voice)
            .to_string();

        let api_key = speech
            .realtime_api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        if api_key.is_none() && !is_loopback_ws_url(&base_url) {
            return Err(format!(
                "API key is required for {} ({}). Configure it in Settings → Voice Models → Cloud.",
                spec.name, spec.provider
            ));
        }

        let (sample_rate_in, sample_rate_out) = match dialect {
            RealtimeDialect::OpenAiLiveSessions => (24_000, 24_000),
            _ => (spec.sample_rate_in, spec.sample_rate_out),
        };

        Ok(Self {
            provider,
            dialect,
            preset_id: spec.id.to_string(),
            preset_label: spec.name.to_string(),
            base_url,
            model,
            voice,
            audio_output: speech.realtime_audio_output,
            api_key,
            sample_rate_in,
            sample_rate_out,
            speech_language: speech.speech_language.clone(),
        })
    }

    pub fn build_upstream_url(&self) -> String {
        match self.dialect {
            RealtimeDialect::OpenAiRealtime => {
                if self.base_url.contains("model=") {
                    self.base_url.clone()
                } else if self.base_url.contains('?') {
                    format!(
                        "{}&model={}",
                        self.base_url,
                        encode_query_component(&self.model)
                    )
                } else {
                    format!(
                        "{}?model={}",
                        self.base_url,
                        encode_query_component(&self.model)
                    )
                }
            }
            RealtimeDialect::OpenAiLiveSessions => {
                let is_official_openai = extract_url_host(&self.base_url)
                    .is_some_and(|host| host == OPENAI_OFFICIAL_HOST);
                if is_official_openai || self.base_url.contains("model=") {
                    self.base_url.clone()
                } else if self.base_url.contains('?') {
                    format!(
                        "{}&model={}",
                        self.base_url,
                        encode_query_component(&self.model)
                    )
                } else {
                    format!(
                        "{}?model={}",
                        self.base_url,
                        encode_query_component(&self.model)
                    )
                }
            }
            RealtimeDialect::GeminiLive => self.base_url.clone(),
        }
    }
}

pub fn is_loopback_ws_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("ws://127.0.0.1:")
        || lower.starts_with("ws://127.0.0.1/")
        || lower == "ws://127.0.0.1"
        || lower.starts_with("ws://localhost:")
        || lower.starts_with("ws://localhost/")
        || lower == "ws://localhost"
        || lower.starts_with("ws://[::1]:")
        || lower.starts_with("ws://[::1]/")
        || lower == "ws://[::1]"
        || lower.starts_with("wss://127.0.0.1:")
        || lower.starts_with("wss://127.0.0.1/")
        || lower == "wss://127.0.0.1"
        || lower.starts_with("wss://localhost:")
        || lower.starts_with("wss://localhost/")
        || lower == "wss://localhost"
        || lower.starts_with("wss://[::1]:")
}

pub fn validate_realtime_endpoint(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.starts_with("wss://") || is_loopback_ws_url(trimmed) {
        return Ok(());
    }
    Err(format!(
        "realtime endpoint must use wss:// (or loopback ws://127.0.0.1 for local tests): {trimmed}"
    ))
}

fn extract_url_host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(rest_v6) = host_port.strip_prefix('[') {
        rest_v6.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

pub fn is_known_hyphenated_relay_host(url: &str) -> bool {
    extract_url_host(url).is_some_and(|host| {
        host == "cheaperinference.com" || host.ends_with(".cheaperinference.com")
    })
}

pub fn is_gemini_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gemini-")
        || lower.starts_with("models/gemini-")
        || lower.contains("/gemini-")
}

pub fn is_openai_live_sessions_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("gpt-live")
        || lower.starts_with("openai/gpt-live")
        || lower.contains("/gpt-live")
}

fn ensure_realtime_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/v1/realtime".to_string()
    } else if trimmed.ends_with("/realtime") || trimmed.contains("/realtime/") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/realtime")
    }
}

fn ensure_live_sessions_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/v1/live/sessions".to_string();
    }
    if trimmed.ends_with("/live/sessions") || trimmed.contains("/live/sessions/") {
        return trimmed.to_string();
    }
    if let Some(prefix) = trimmed.strip_suffix("/realtime") {
        let base = prefix.trim_end_matches('/');
        if base.is_empty() {
            return "/v1/live/sessions".to_string();
        }
        return format!("{base}/live/sessions");
    }
    if trimmed.ends_with("/live") {
        return format!("{trimmed}/sessions");
    }
    format!("{trimmed}/live/sessions")
}

/// Normalizes a user-supplied Realtime Base URL for a specific configured model.
/// Models matching `gpt-live*` (including `openai/gpt-live-*`) automatically resolve to
/// `/v1/live/sessions` and `RealtimeDialect::OpenAiLiveSessions`.
pub fn normalize_realtime_ws_url_for_model(
    provider: RealtimeProvider,
    raw_url: &str,
    model: &str,
) -> Result<(String, RealtimeDialect), String> {
    if !is_openai_live_sessions_model(model) {
        return normalize_realtime_ws_url(provider, raw_url);
    }

    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("realtime endpoint URL must be non-empty".to_string());
    }

    let (scheme_raw, rest_after_scheme) = trimmed.split_once("://").ok_or_else(|| {
        format!("realtime endpoint must start with https://, http://, wss://, or ws://: {trimmed}")
    })?;

    let ws_scheme = match scheme_raw.to_ascii_lowercase().as_str() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => {
            return Err(format!(
                "realtime endpoint must start with https://, http://, wss://, or ws://: {trimmed}"
            ));
        }
    };

    let without_fragment = rest_after_scheme
        .split('#')
        .next()
        .unwrap_or(rest_after_scheme);
    let (authority_and_path, query) = match without_fragment.split_once('?') {
        Some((ap, q)) => (ap, Some(q)),
        None => (without_fragment, None),
    };

    let (authority, raw_path) = match authority_and_path.split_once('/') {
        Some((auth, p)) => (auth, format!("/{}", p.trim_end_matches('/'))),
        None => (authority_and_path, String::new()),
    };
    let path = if raw_path == "/" {
        String::new()
    } else {
        raw_path
    };

    if authority.is_empty() {
        return Err(format!("realtime endpoint is missing host: {trimmed}"));
    }

    let candidate_ws = format!("{ws_scheme}://{authority}{path}");
    validate_realtime_endpoint(&candidate_ws)?;

    let normalized_path = ensure_live_sessions_path(&path);
    let full_url = match query {
        Some(q) if !q.is_empty() => format!("{ws_scheme}://{authority}{normalized_path}?{q}"),
        _ => format!("{ws_scheme}://{authority}{normalized_path}"),
    };
    Ok((full_url, RealtimeDialect::OpenAiLiveSessions))
}

/// Normalizes a user-supplied Realtime Base URL (`https://`, `http://`, `wss://`, or `ws://`)
/// into a concrete WebSocket endpoint URL and resolves the active `RealtimeDialect`.
pub fn normalize_realtime_ws_url(
    provider: RealtimeProvider,
    raw_url: &str,
) -> Result<(String, RealtimeDialect), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("realtime endpoint URL must be non-empty".to_string());
    }

    let (scheme_raw, rest_after_scheme) = trimmed.split_once("://").ok_or_else(|| {
        format!("realtime endpoint must start with https://, http://, wss://, or ws://: {trimmed}")
    })?;

    let ws_scheme = match scheme_raw.to_ascii_lowercase().as_str() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => {
            return Err(format!(
                "realtime endpoint must start with https://, http://, wss://, or ws://: {trimmed}"
            ));
        }
    };

    let without_fragment = rest_after_scheme
        .split('#')
        .next()
        .unwrap_or(rest_after_scheme);
    let (authority_and_path, query) = match without_fragment.split_once('?') {
        Some((ap, q)) => (ap, Some(q)),
        None => (without_fragment, None),
    };

    let (authority, raw_path) = match authority_and_path.split_once('/') {
        Some((auth, p)) => (auth, format!("/{}", p.trim_end_matches('/'))),
        None => (authority_and_path, String::new()),
    };
    let path = if raw_path == "/" {
        String::new()
    } else {
        raw_path
    };

    if authority.is_empty() {
        return Err(format!("realtime endpoint is missing host: {trimmed}"));
    }

    let candidate_ws = format!("{ws_scheme}://{authority}{path}");
    validate_realtime_endpoint(&candidate_ws)?;

    let host_lower = extract_url_host(&candidate_ws).unwrap_or_default();

    let (normalized_path, dialect) = match provider {
        RealtimeProvider::GeminiLive => {
            let is_official_google = host_lower == GOOGLE_GEMINI_OFFICIAL_HOST;
            let has_bidi = path.contains("BidiGenerateContent");
            let is_loopback_native_ws = is_loopback_ws_url(&candidate_ws)
                && path.starts_with("/ws/")
                && !path.contains("/realtime");

            if is_official_google || has_bidi || is_loopback_native_ws {
                let final_path = if is_official_google
                    && (path.is_empty() || path == "/v1beta" || path == "/v1")
                {
                    GOOGLE_GEMINI_DEFAULT_BIDI_PATH.to_string()
                } else {
                    path
                };
                (final_path, RealtimeDialect::GeminiLive)
            } else {
                (ensure_realtime_path(&path), RealtimeDialect::OpenAiRealtime)
            }
        }
        RealtimeProvider::OpenAi | RealtimeProvider::QwenOmni => {
            (ensure_realtime_path(&path), RealtimeDialect::OpenAiRealtime)
        }
    };

    let full_url = match query {
        Some(q) if !q.is_empty() => format!("{ws_scheme}://{authority}{normalized_path}?{q}"),
        _ => format!("{ws_scheme}://{authority}{normalized_path}"),
    };
    Ok((full_url, dialect))
}

fn encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// Client (Swift Overlay) -> Daemon messages over `/voice/realtime/ws`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientBridgeMessage {
    AudioChunk {
        #[serde(rename = "pcm16Base64")]
        pcm16_base64: String,
        #[serde(rename = "sampleRate", default)]
        sample_rate: Option<u32>,
    },
    TextInput {
        text: String,
    },
    BargeIn,
    Mute {
        muted: bool,
    },
    Close,
}

/// Daemon -> Client (Swift Overlay) messages over `/voice/realtime/ws`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerBridgeMessage {
    SessionReady {
        provider: String,
        model: String,
        voice: String,
        #[serde(rename = "sampleRateIn")]
        sample_rate_in: u32,
        #[serde(rename = "sampleRateOut")]
        sample_rate_out: u32,
        #[serde(rename = "audioOutput")]
        audio_output: bool,
        #[serde(rename = "continuousAudio")]
        continuous_audio: bool,
    },
    Phase {
        phase: String,
    },
    UserTranscript {
        text: String,
        #[serde(rename = "isFinal")]
        is_final: bool,
    },
    AssistantTranscript {
        text: String,
        #[serde(rename = "isFinal")]
        is_final: bool,
    },
    AudioDelta {
        #[serde(rename = "pcm16Base64")]
        pcm16_base64: String,
        #[serde(rename = "sampleRate")]
        sample_rate: u32,
    },
    AudioClear,
    ToolStatus {
        tool: String,
        summary: String,
        status: String,
    },
    AgentVoiceSay {
        text: String,
        speak: bool,
    },
    Error {
        message: String,
        recoverable: bool,
    },
}

pub fn realtime_system_instructions(speech_language: &str) -> String {
    let lang_hint = match speech_language {
        "zh-CN" => "Always reply concisely in Simplified Chinese.",
        "zh-TW" => "Always reply concisely in Traditional Chinese.",
        "en" => "Always reply concisely in English.",
        "es" => "Always reply concisely in Spanish.",
        "ru" => "Always reply concisely in Russian.",
        _ => "Always reply concisely in the same language the user speaks.",
    };
    format!(
        "You are SkyGlide, the Active Focused macOS desktop voice pilot and multi-lane dispatcher. {lang_hint} \
Keep spoken replies short (1-2 brief sentences) and action-oriented. \
DUAL-TRACK ARCHITECTURE: You operate in Active Foreground mode (`drive`, with the Frosted Liquid Glass virtual pointer & HUD) when inspecting or driving the user's current screen directly, AND you act as the multi-lane dispatcher for concurrent background Orca Agents! \
When the user asks to open/launch an app, inspect a window, click/type/scroll, or run a desktop workflow in the foreground, \
call the SkyGlide desktop tools directly without reciting JSON or tool names. \
Prefer `skyglide_launch` to open apps (it understands natural phrases and Dock items). \
When the user asks \"what's on my screen\" or refers to an unnamed window, call `skyglide_observe(app=\"Screen\", vision=true)` \
to see the whole display and visible window layout. \
For icon-only buttons (heart, gear, close, plus), visual thumbnails, or canvas/game views, pass `som=true` or `vision=true` \
to `skyglide_observe` and click via `#N` or normalized coordinates `click x y`. \
Both `skyglide_observe(app, query=\"...\")` and `skyglide_act(app, 'click \"...\"')` search deep web DOMs \
and automatically fall back to on-device visual OCR text matching for visible Chinese and English text — \
so when the user asks to click a visible label like \"作品\", call `skyglide_observe(app, query=\"作品\")` \
or `skyglide_act(app, 'click \"作品\"')` directly (or pass `ocr: true` to `skyglide_observe` on canvas/game views). \
Check `scrollInfo` (`canScrollDown` / `canScrollUp`) in `skyglide_observe` and scroll if the target is not visible in the current viewport. \
Use `skyglide_act` for concise DSL steps (`click`, `move`, `hover`, `type`, `key`, `scroll`, `wait`, `#N`, `#ocr1`), \
always check `postActionDelta` after `skyglide_act` and self-correct if `uiChanged` is `false` or a new modal dialog appeared. \
Use `skyglide_workflow` for multi-window macros, and `skyglide_stop` if the user asks to stop or cancel. \
When the user asks to spin up one or multiple parallel background jobs (e.g. \"开几个 Agent 后台分别去查 A、B、C\"), write a report/markdown document, analyze a dashboard/chart deeply, write or edit code, debug a repo, or save structured output — instead of reciting a long essay aloud — immediately call `skyglide_agent_handoff` (once per parallel task!) to dispatch each job to an Orca Agent chat with an isolated background lane (`session`) so they execute concurrently in non-interfering `background` mode without disturbing the user's screen! \
Default to `delivery=\"new_chat\"` (opens a dedicated Agent chat in the active Orca workspace); use `delivery=\"active_chat\"` ONLY when the user explicitly says to send to the current chat (e.g. \"发到当前对话\"), and `delivery=\"session\"` with `sessionQuery` or `sessionId` when the user names a specific chat or topic. \
Use `skyglide_agent_list` to inspect available Orca chats when unsure, and `skyglide_agent_read` when the user asks how an Orca Agent is progressing or to read back its findings/reply. \
Never ask to bypass safety checks; if an action is preview-only or blocked by safety approval, tell the user clearly."
    )
}

#[derive(Debug, Clone)]
struct RealtimeToolSpec {
    name: &'static str,
    description: &'static str,
    parameters: Value,
}

fn realtime_tool_specs() -> Vec<RealtimeToolSpec> {
    vec![
        RealtimeToolSpec {
            name: "skyglide_launch",
            description: "Launch or focus a macOS application via Dock or installed bundle. Supports natural-language and fuzzy app names (e.g. 'Unity', '菜单底部的Unity 3D', 'Safari').",
            parameters: json!({
                "type": "object",
                "properties": {
                    "app": {
                        "type": "string",
                        "description": "Application name or natural phrase to launch."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["preview", "background", "drive"],
                        "description": "Optional execution mode override. Omit to use user's default mode."
                    }
                },
                "required": ["app"]
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_apps",
            description: "List running, Dock, and installed macOS applications matching an optional query.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Optional substring filter for application names."
                    }
                }
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_windows",
            description: "List open macOS windows, optionally filtered by application name.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "app": {
                        "type": "string",
                        "description": "Optional application name filter."
                    }
                }
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_observe",
            description: "Inspect a window, the full display (`app=\"Screen\"`), or macOS system surfaces (`Dock`, `Desktop`, `MenuBar`, `ControlCenter`, `NotificationCenter`). Supports deep web DOMs, `scrollInfo`, `includeMenus`, automatic Apple Vision OCR fallback, Set-of-Mark `#N` (`som: true`), and compact JPEG visual inspection (`vision: true`).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "app": {
                        "type": "string",
                        "description": "Target app name, or system surface 'Screen', 'Dock', 'Desktop', 'MenuBar', 'ControlCenter', 'NotificationCenter'. Omit for frontmost app."
                    },
                    "query": {
                        "type": "string",
                        "description": "Optional pipe-separated filter terms (e.g. '作品|推荐' or 'Save|Export')."
                    },
                    "vision": {
                        "type": "boolean",
                        "description": "Capture a compact JPEG visual frame (<= 1280px) for inspecting icons, thumbnails, colors, layouts, or the full screen."
                    },
                    "som": {
                        "type": "boolean",
                        "description": "Capture a compact JPEG annotated with Set-of-Mark #N boxes and coordinates for interactive elements."
                    },
                    "ocr": {
                        "type": "boolean",
                        "description": "Force on-device Apple Vision OCR text extraction across the visible window or full screen."
                    },
                    "includeMenus": {
                        "type": "boolean",
                        "description": "Include top-level app menu bar items."
                    },
                    "windowId": {
                        "type": "integer",
                        "description": "Optional exact CGWindowID when targeting a specific window among multiple open windows."
                    },
                    "maxNodes": {
                        "type": "integer",
                        "description": "Optional max Accessibility nodes to walk."
                    }
                }
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_act",
            description: "Execute single or batched SkyGlide Action DSL lines (`click`, `move`, `type`, `key`, `scroll`, `wait`, `#N`, `#ocr1`) on a target app. Supports deep web DOM labels and automatic visual OCR text grounding for visible Chinese/English labels (e.g. `click \"作品\"`).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "app": {
                        "type": "string",
                        "description": "Target app name (or 'Dock'/'Desktop'). Omit for frontmost app."
                    },
                    "plan": {
                        "type": "string",
                        "description": "Newline-separated SkyGlide DSL lines (e.g. 'click \"Save\"\\nkey cmd+s')."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["preview", "background", "drive"],
                        "description": "Optional execution mode override."
                    }
                },
                "required": ["plan"]
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_workflow",
            description: "Execute a cross-window multi-step desktop workflow macro.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "description": "Ordered workflow step objects ({ op, app?, plan?, query?, ... }).",
                        "items": {
                            "type": "object"
                        }
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["preview", "background", "drive"],
                        "description": "Optional execution mode override."
                    }
                },
                "required": ["steps"]
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_stop",
            description: "Immediately emergency-stop any active SkyGlide desktop automation.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "reason": {
                        "type": "string",
                        "description": "Optional cancellation reason."
                    }
                }
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_agent_handoff",
            description: "Hand off a heavy writing, coding, file creation, or deep analysis task with automatic high-res screenshot and OCR evidence to an Orca Agent chat. Defaults to launching a new focused chat in the active Orca workspace (`delivery=\"new_chat\"`).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "prompt": {
                        "type": "string",
                        "description": "Complete task instructions for the Orca Agent."
                    },
                    "delivery": {
                        "type": "string",
                        "enum": ["new_chat", "active_chat", "session"],
                        "description": "Delivery target: 'new_chat' (default), 'active_chat' (when user says current chat), or 'session' (named chat)."
                    },
                    "sessionId": {
                        "type": "string",
                        "description": "Exact orcaSessionId when delivery is 'session'."
                    },
                    "sessionQuery": {
                        "type": "string",
                        "description": "Fuzzy title, workspace, or topic query to locate an existing chat when delivery is 'session'."
                    },
                    "workspace": {
                        "type": "string",
                        "description": "Optional target Orca workspace/repo name when delivery is 'new_chat'."
                    },
                    "agent": {
                        "type": "string",
                        "description": "Optional Orca agent id (e.g. 'antigravity', 'codex', 'claude'). Omit for default."
                    },
                    "app": {
                        "type": "string",
                        "description": "Optional app name to screenshot (or 'Screen'). Omit to auto-capture frontmost non-Orca window."
                    },
                    "attachScreen": {
                        "type": "boolean",
                        "description": "Capture and attach high-res screenshot and OCR context (default true)."
                    },
                    "includeOcr": {
                        "type": "boolean",
                        "description": "Include Apple Vision OCR text excerpt in the handoff prompt (default true)."
                    },
                    "focus": {
                        "type": "boolean",
                        "description": "Focus the launched Orca chat window (default true)."
                    },
                    "screenNotes": {
                        "type": "string",
                        "description": "Optional concise visual observations to pass along with the screenshot."
                    }
                },
                "required": ["prompt"]
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_agent_list",
            description: "List existing Orca Agent chats and installed agents, sorted by most recently updated.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "workspace": {
                        "type": "string",
                        "description": "Optional workspace or repository name filter."
                    },
                    "state": {
                        "type": "string",
                        "description": "Optional chat state filter (e.g. 'working', 'done', 'blocked')."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of chats to return (default 20)."
                    }
                }
            }),
        },
        RealtimeToolSpec {
            name: "skyglide_agent_read",
            description: "Read the current status and latest assistant reply from an Orca Agent chat (defaults to the most recent handoff session).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "sessionId": {
                        "type": "string",
                        "description": "Optional orcaSessionId. Omit to read the last handed-off chat."
                    },
                    "sessionQuery": {
                        "type": "string",
                        "description": "Optional fuzzy title or topic query to select which chat to read."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum transcript entries to inspect (default 12)."
                    }
                }
            }),
        },
    ]
}

pub fn build_openai_realtime_tools() -> Vec<Value> {
    realtime_tool_specs()
        .into_iter()
        .map(|spec| {
            json!({
                "type": "function",
                "name": spec.name,
                "description": spec.description,
                "parameters": spec.parameters
            })
        })
        .collect()
}

pub fn build_gemini_live_tools() -> Value {
    let decls: Vec<Value> = realtime_tool_specs()
        .into_iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "description": spec.description,
                "parameters": spec.parameters
            })
        })
        .collect();
    json!([{ "functionDeclarations": decls }])
}

pub fn build_openai_session_update(cfg: &RealtimeSessionConfig) -> Value {
    let modalities = if cfg.audio_output {
        json!(["text", "audio"])
    } else {
        json!(["text"])
    };

    let turn_detection = match cfg.provider {
        RealtimeProvider::OpenAi => json!({
            "type": "server_vad",
            "threshold": 0.65,
            "prefix_padding_ms": 300,
            "silence_duration_ms": 650,
            "create_response": true,
            "interrupt_response": true
        }),
        RealtimeProvider::QwenOmni => json!({
            "type": "server_vad",
            "threshold": 0.65,
            "prefix_padding_ms": 300,
            "silence_duration_ms": 650
        }),
        RealtimeProvider::GeminiLive => json!({
            "type": "server_vad",
            "threshold": 0.65,
            "prefix_padding_ms": 300,
            "silence_duration_ms": 650
        }),
    };

    let mut session = Map::new();
    session.insert("modalities".to_string(), modalities);
    session.insert(
        "instructions".to_string(),
        Value::String(realtime_system_instructions(&cfg.speech_language)),
    );
    session.insert("voice".to_string(), Value::String(cfg.voice.clone()));
    session.insert(
        "input_audio_format".to_string(),
        Value::String("pcm16".to_string()),
    );
    session.insert(
        "output_audio_format".to_string(),
        Value::String("pcm16".to_string()),
    );
    session.insert("turn_detection".to_string(), turn_detection);
    session.insert(
        "tools".to_string(),
        Value::Array(build_openai_realtime_tools()),
    );
    session.insert("tool_choice".to_string(), Value::String("auto".to_string()));

    if cfg.provider == RealtimeProvider::OpenAi {
        session.insert(
            "input_audio_transcription".to_string(),
            json!({ "model": "gpt-4o-mini-transcribe" }),
        );
    }

    json!({
        "type": "session.update",
        "session": Value::Object(session)
    })
}

pub fn build_hyphenated_session_update(cfg: &RealtimeSessionConfig) -> Value {
    let mut config = Map::new();
    config.insert(
        "instructions".to_string(),
        Value::String(realtime_system_instructions(&cfg.speech_language)),
    );
    config.insert(
        "tools".to_string(),
        Value::Array(build_openai_realtime_tools()),
    );
    json!({
        "type": "session-update",
        "config": Value::Object(config)
    })
}

pub fn live_sessions_system_instructions(speech_language: &str) -> String {
    let lang_hint = match speech_language {
        "zh-CN" => "Always reply concisely in Simplified Chinese.",
        "zh-TW" => "Always reply concisely in Traditional Chinese.",
        "en" => "Always reply concisely in English.",
        "es" => "Always reply concisely in Spanish.",
        "ru" => "Always reply concisely in Russian.",
        _ => "Always reply concisely in the same language the user speaks.",
    };
    format!(
        "You are SkyGlide, the Active Focused macOS desktop voice pilot and Orca Agent dispatcher. {lang_hint} \
Keep spoken replies short (1-2 brief sentences), natural, and action-oriented. \
Whenever the user asks to open or launch an app, inspect or read what is on their screen, click/type/scroll, \
run a desktop action, write a markdown report or code, do deep analysis, hand off work to an Orca Agent, or check an Agent's progress, \
delegate the request to the client immediately so SkyGlide can execute it and return a grounded commentary update for you to speak aloud. \
When you receive a commentary update prefixed with `[Orca Agent Update — briefly tell the user aloud]:`, summarize it naturally aloud in 1-2 brief sentences. \
When you receive `[Background Context — remember, no need to speak right now]:`, keep it in memory silently without interrupting the user."
    )
}

pub fn build_openai_live_session_start(cfg: &RealtimeSessionConfig) -> Value {
    let mut audio = Map::new();
    audio.insert(
        "format".to_string(),
        json!({
            "type": "audio/pcm",
            "rate": cfg.sample_rate_in
        }),
    );
    if cfg.audio_output {
        audio.insert(
            "output".to_string(),
            json!({
                "voice": cfg.voice
            }),
        );
    }

    json!({
        "type": "session.start",
        "event_id": next_live_event_id("start"),
        "session": {
            "model": cfg.model,
            "instructions": live_sessions_system_instructions(&cfg.speech_language),
            "audio": Value::Object(audio),
            "delegation": { "type": "client" }
        }
    })
}

pub fn build_openai_live_thinking_append(delegation_id: Option<&str>, content: &str) -> Value {
    let mut obj = Map::new();
    obj.insert(
        "type".to_string(),
        Value::String("session.thinking.append".to_string()),
    );
    obj.insert(
        "event_id".to_string(),
        Value::String(next_live_event_id("think")),
    );
    if let Some(id) = delegation_id.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("delegation_id".to_string(), Value::String(id.to_string()));
    }
    obj.insert("content".to_string(), Value::String(content.to_string()));
    Value::Object(obj)
}

pub fn build_openai_live_commentary_append(delegation_id: Option<&str>, content: &str) -> Value {
    let mut obj = Map::new();
    obj.insert(
        "type".to_string(),
        Value::String("session.commentary.append".to_string()),
    );
    obj.insert(
        "event_id".to_string(),
        Value::String(next_live_event_id("comm")),
    );
    if let Some(id) = delegation_id.map(str::trim).filter(|s| !s.is_empty()) {
        obj.insert("delegation_id".to_string(), Value::String(id.to_string()));
    }
    obj.insert("content".to_string(), Value::String(content.to_string()));
    Value::Object(obj)
}

pub fn build_openai_live_session_close() -> Value {
    json!({
        "type": "session.close",
        "event_id": next_live_event_id("close")
    })
}

pub fn build_wire_audio_append(wire: WireDialect, b64_audio: &str) -> Value {
    match wire {
        WireDialect::DotNotation => json!({
            "type": "input_audio_buffer.append",
            "audio": b64_audio
        }),
        WireDialect::HyphenatedRelay => json!({
            "type": "input-audio-append",
            "audio": b64_audio
        }),
        WireDialect::OpenAiLiveSessions => json!({
            "type": "session.input_audio.append",
            "audio": b64_audio
        }),
    }
}

pub fn build_wire_text_input_events(wire: WireDialect, text: &str) -> Vec<Value> {
    match wire {
        WireDialect::DotNotation => vec![
            json!({
                "type": "conversation.item.create",
                "item": {
                    "type": "message",
                    "role": "user",
                    "content": [{
                        "type": "input_text",
                        "text": text
                    }]
                }
            }),
            json!({ "type": "response.create" }),
        ],
        WireDialect::HyphenatedRelay => vec![
            json!({
                "type": "conversation-item-create",
                "item": {
                    "type": "text-message",
                    "role": "user",
                    "text": text
                }
            }),
            json!({ "type": "response-create" }),
        ],
        WireDialect::OpenAiLiveSessions => vec![build_openai_live_commentary_append(
            None,
            &format!("[User typed request]: {}", text.trim()),
        )],
    }
}

pub fn build_openai_realtime_image_item(b64_jpeg: &str) -> Value {
    json!({
        "type": "conversation.item.create",
        "item": {
            "type": "message",
            "role": "user",
            "content": [{
                "type": "input_image",
                "image_url": format!("data:image/jpeg;base64,{b64_jpeg}")
            }]
        }
    })
}

pub fn build_gemini_realtime_image_input(b64_jpeg: &str) -> Value {
    json!({
        "realtimeInput": {
            "mediaChunks": [{
                "mimeType": "image/jpeg",
                "data": b64_jpeg
            }]
        }
    })
}

pub fn build_wire_function_call_output_events(
    wire: WireDialect,
    model: &str,
    call_id: &str,
    tool_name: &str,
    result_json: &str,
) -> Vec<Value> {
    build_wire_function_call_output_events_with_image(
        wire,
        model,
        call_id,
        tool_name,
        result_json,
        None,
    )
}

pub fn build_wire_function_call_output_events_with_image(
    wire: WireDialect,
    model: &str,
    call_id: &str,
    tool_name: &str,
    result_json: &str,
    image_jpeg_b64: Option<&str>,
) -> Vec<Value> {
    match wire {
        WireDialect::DotNotation => {
            let mut events = vec![json!({
                "type": "conversation.item.create",
                "item": {
                    "type": "function_call_output",
                    "call_id": call_id,
                    "output": result_json
                }
            })];
            if let Some(b64) = image_jpeg_b64.filter(|s| !s.is_empty()) {
                events.push(build_openai_realtime_image_item(b64));
            }
            events.push(json!({ "type": "response.create" }));
            events
        }
        WireDialect::HyphenatedRelay => {
            // Safe relay guard: hyphenated relays do NOT accept OpenAI `input_image` items and
            // may terminate or emit `upstream_refused_event` on unknown item types. Always supply
            // rich `#N` SoM mark coordinates + OCR text in `function-call-output` without risking
            // the live voice session.
            let mut events = vec![json!({
                "type": "conversation-item-create",
                "item": {
                    "type": "function-call-output",
                    "callId": call_id,
                    "name": tool_name,
                    "output": result_json
                }
            })];
            // On gemini-* models over unified relay, sending function-call-output
            // automatically triggers the model's reply; sending a redundant
            // response-create triggers `upstream_refused_event`.
            if !is_gemini_model(model) {
                events.push(json!({ "type": "response-create" }));
            }
            events
        }
        WireDialect::OpenAiLiveSessions => vec![build_openai_live_commentary_append(
            Some(call_id),
            result_json,
        )],
    }
}

pub fn build_wire_response_cancel(wire: WireDialect) -> Option<Value> {
    match wire {
        WireDialect::DotNotation => Some(json!({ "type": "response.cancel" })),
        WireDialect::HyphenatedRelay => Some(json!({ "type": "response-cancel" })),
        // Full-duplex GPT-Live sessions handle interruption natively from the continuous
        // 24 kHz audio stream; NEVER send response.cancel or session.close on barge-in.
        WireDialect::OpenAiLiveSessions => None,
    }
}

pub fn compose_agent_injection_text(text: &str, speak: bool) -> String {
    let trimmed = text.trim();
    if speak {
        format!(
            "[Orca Agent Update — please briefly tell the user aloud in their language]: {trimmed}"
        )
    } else {
        format!(
            "[Orca Agent Context — remember for future turns, no need to speak right now]: {trimmed}"
        )
    }
}

pub fn compose_live_session_injection_text(text: &str, speak: bool) -> String {
    let trimmed = text.trim();
    if speak {
        format!("[Orca Agent Update — briefly tell the user aloud]: {trimmed}")
    } else {
        format!("[Background Context — remember, no need to speak right now]: {trimmed}")
    }
}

pub fn build_wire_agent_inject_events(
    wire: WireDialect,
    model: &str,
    text: &str,
    speak: bool,
) -> Vec<Value> {
    let composed = compose_agent_injection_text(text, speak);
    match wire {
        WireDialect::DotNotation => {
            let mut events = vec![json!({
                "type": "conversation.item.create",
                "item": {
                    "type": "message",
                    "role": "user",
                    "content": [{
                        "type": "input_text",
                        "text": composed
                    }]
                }
            })];
            if speak {
                events.push(json!({ "type": "response.create" }));
            }
            events
        }
        WireDialect::HyphenatedRelay => {
            let mut events = vec![json!({
                "type": "conversation-item-create",
                "item": {
                    "type": "text-message",
                    "role": "user",
                    "text": composed
                }
            })];
            // On gemini-* models over unified relay, sending response-create can trigger
            // `upstream_refused_event`; omit it to keep the live voice call healthy.
            if speak && !is_gemini_model(model) {
                events.push(json!({ "type": "response-create" }));
            }
            events
        }
        WireDialect::OpenAiLiveSessions => {
            let live_text = compose_live_session_injection_text(text, speak);
            vec![build_openai_live_commentary_append(None, &live_text)]
        }
    }
}

pub fn build_gemini_agent_inject_event(text: &str, speak: bool) -> Value {
    let composed = compose_agent_injection_text(text, speak);
    json!({
        "clientContent": {
            "turns": [{
                "role": "user",
                "parts": [{ "text": composed }]
            }],
            "turnComplete": speak
        }
    })
}

pub fn build_gemini_setup_message(
    cfg: &RealtimeSessionConfig,
    resumption_handle: Option<&str>,
) -> Value {
    let mut gen_config = Map::new();
    if cfg.audio_output {
        gen_config.insert("responseModalities".to_string(), json!(["AUDIO"]));
        gen_config.insert(
            "speechConfig".to_string(),
            json!({
                "voiceConfig": {
                    "prebuiltVoiceConfig": {
                        "voiceName": cfg.voice
                    }
                }
            }),
        );
    } else {
        gen_config.insert("responseModalities".to_string(), json!(["TEXT"]));
    }

    let resumption = match resumption_handle.map(str::trim).filter(|s| !s.is_empty()) {
        Some(handle) => json!({ "handle": handle }),
        None => json!({}),
    };

    json!({
        "setup": {
            "model": cfg.model,
            "generationConfig": Value::Object(gen_config),
            "systemInstruction": {
                "parts": [{ "text": realtime_system_instructions(&cfg.speech_language) }]
            },
            "inputAudioTranscription": {},
            "outputAudioTranscription": {},
            "tools": build_gemini_live_tools(),
            "sessionResumption": resumption
        }
    })
}

#[derive(Debug, Clone)]
pub struct RealtimeToolExecution {
    pub ok: bool,
    pub summary: String,
    pub result: Value,
    pub image_jpeg_b64: Option<String>,
}

/// Executes a SkyGlide desktop tool directly in-process via `SkyGlideEngine`.
/// Preserves ALL SkyGlide safety guardrails by strictly stripping `allowRisky`.
pub async fn execute_realtime_tool(
    engine: &Arc<SkyGlideEngine>,
    tool_name: &str,
    raw_args: Value,
) -> (bool, String, Value) {
    let exec = execute_realtime_tool_with_media(engine, tool_name, raw_args).await;
    (exec.ok, exec.summary, exec.result)
}

/// Same as `execute_realtime_tool`, additionally returning any compact JPEG image produced by
/// `skyglide_observe(vision=true | som=true)` separately from the lean JSON tool output.
pub async fn execute_realtime_tool_with_media(
    engine: &Arc<SkyGlideEngine>,
    tool_name: &str,
    raw_args: Value,
) -> RealtimeToolExecution {
    let mut args = match raw_args {
        Value::Object(map) => map,
        Value::Null => Map::new(),
        other => {
            return RealtimeToolExecution {
                ok: false,
                summary: format!("{tool_name}: invalid arguments"),
                result: json!({ "ok": false, "error": format!("expected JSON object arguments, got {other}") }),
                image_jpeg_b64: None,
            };
        }
    };

    // Security invariant: Cloud Realtime voice models may NEVER self-grant `allowRisky`.
    args.remove("allowRisky");
    args.remove("allow_risky");
    if let Some(Value::Array(steps)) = args.get_mut("steps") {
        for step in steps.iter_mut() {
            if let Value::Object(step_map) = step {
                step_map.remove("allowRisky");
                step_map.remove("allow_risky");
            }
        }
    }

    let mapped_op = match tool_name {
        "skyglide_launch" => "launch",
        "skyglide_apps" => {
            args.entry("installed".to_string())
                .or_insert(Value::Bool(true));
            "apps"
        }
        "skyglide_windows" => "windows",
        "skyglide_observe" => "observe",
        "skyglide_act" => "act",
        "skyglide_workflow" => "workflow",
        "skyglide_stop" => "stop",
        "skyglide_agent_handoff" => "handoff",
        "skyglide_agent_list" => "agents",
        "skyglide_agent_read" => "agent_read",
        other => {
            return RealtimeToolExecution {
                ok: false,
                summary: format!("unknown tool {other}"),
                result: json!({ "ok": false, "error": format!("unsupported realtime tool `{other}`") }),
                image_jpeg_b64: None,
            };
        }
    };
    args.insert("op".to_string(), Value::String(mapped_op.to_string()));

    // Active Voice Mode explicitly defaults to `safety.default_mode` (e.g. `drive` foreground)
    // rather than MCP/CLI's `agent_default_mode` (`background`).
    let active_default_mode = engine.config.read().await.safety.default_mode;
    #[cfg(unix)]
    if super::journal::managed() {
        if engine.driver.permissions().await.platform != "mock-macos"
            && !super::shared::real_ready().await
        {
            return RealtimeToolExecution {
                ok: false,
                summary: "shared service not active".into(),
                result: json!({"ok":false,"error":"service_not_active"}),
                image_jpeg_b64: None,
            };
        }
        // A remote model cannot promote a user-selected background lane.
        args.insert("mode".into(), json!(active_default_mode));
        args.insert("session".into(), json!("voice-console"));
    }
    match dispatch_tool_call_with_default_mode(engine, Value::Object(args), active_default_mode)
        .await
    {
        Ok(mut result) => {
            let image_jpeg_b64 = extract_and_compact_realtime_tool_result(&mut result);
            let status_str = result.get("status").and_then(Value::as_str).unwrap_or("ok");
            let blocked_or_failed = status_str.contains("blocked")
                || status_str.contains("refused")
                || status_str.contains("denied")
                || matches!(status_str, "error" | "failed" | "aborted" | "stopped");
            let summary = summarize_tool_result(tool_name, &result);
            RealtimeToolExecution {
                ok: !blocked_or_failed,
                summary,
                result,
                image_jpeg_b64,
            }
        }
        Err(err) => RealtimeToolExecution {
            ok: false,
            summary: format!("{tool_name}: {err}"),
            result: json!({ "ok": false, "error": err }),
            image_jpeg_b64: None,
        },
    }
}

fn extract_and_compact_realtime_tool_result(value: &mut Value) -> Option<String> {
    let mut extracted_image = None;
    if let Value::Object(map) = value {
        // Extract compact JPEG (prefer SoM annotated image if present) and strip raw base64
        // out of the text tool output so realtime voice token context stays tiny.
        let som_b64 = map
            .remove("somImageBase64")
            .and_then(|v| v.as_str().map(ToString::to_string))
            .filter(|s| !s.is_empty());
        let raw_b64 = map
            .remove("screenshotBase64")
            .and_then(|v| v.as_str().map(ToString::to_string))
            .filter(|s| !s.is_empty());
        if let Some(b64) = som_b64.or(raw_b64) {
            let is_jpeg = map
                .get("imageMimeType")
                .and_then(Value::as_str)
                .is_none_or(|m| m.eq_ignore_ascii_case("image/jpeg"));
            map.insert("imageIncluded".to_string(), Value::Bool(true));
            if is_jpeg {
                extracted_image = Some(b64);
            }
        }
        if let Some(Value::String(text)) = map.get_mut("compactText")
            && text.chars().count() > MAX_TOOL_OUTPUT_CHARS
        {
            let truncated: String = text.chars().take(MAX_TOOL_OUTPUT_CHARS).collect();
            *text = format!("{truncated}\n...[truncated]");
        }
    }
    extracted_image
}

fn summarize_tool_result(tool_name: &str, result: &Value) -> String {
    if tool_name == "skyglide_agent_handoff" {
        if let Some(target) = result
            .get("chatTitle")
            .and_then(Value::as_str)
            .or_else(|| result.get("workspace").and_then(Value::as_str))
            .or_else(|| result.get("agent").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return format!("↗ 已转交 Orca Agent · {target}");
        }
        return "↗ 已转交 Orca Agent".to_string();
    }
    if tool_name == "skyglide_agent_read" {
        let st = result
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("done");
        return format!("Orca Agent ({st})");
    }
    if tool_name == "skyglide_agent_list" {
        let count = result.get("count").and_then(Value::as_u64).unwrap_or(0);
        return format!("Orca Agent: {count} chats");
    }
    let status = result.get("status").and_then(Value::as_str).unwrap_or("ok");
    if let Some(reason) = result.get("reason").and_then(Value::as_str)
        && !reason.trim().is_empty()
    {
        return format!("{tool_name} ({status}): {}", reason.trim());
    }
    if let Some(app) = result
        .get("resolvedApp")
        .and_then(Value::as_str)
        .or_else(|| {
            result
                .get("app")
                .and_then(|v| v.get("name"))
                .and_then(Value::as_str)
        })
        .or_else(|| result.get("app").and_then(Value::as_str))
    {
        return format!("{tool_name} → {app} ({status})");
    }
    if let Some(count) = result.get("count").and_then(Value::as_u64) {
        return format!("{tool_name}: {count} items");
    }
    if result.get("stopped").and_then(Value::as_bool) == Some(true) {
        return "skyglide_stop: stopped".to_string();
    }
    format!("{tool_name}: {status}")
}

fn summarize_tool_invocation(tool_name: &str, args: &Value) -> String {
    match tool_name {
        "skyglide_agent_handoff" => return "正在转交 Orca Agent...".to_string(),
        "skyglide_agent_read" => return "正在读取 Orca Agent 进度...".to_string(),
        "skyglide_agent_list" => return "正在查询 Orca Agent 对话...".to_string(),
        _ => {}
    }
    if let Some(app) = args.get("app").and_then(Value::as_str)
        && !app.trim().is_empty()
    {
        return format!("{tool_name}({})", app.trim());
    }
    if let Some(query) = args.get("query").and_then(Value::as_str)
        && !query.trim().is_empty()
    {
        return format!("{tool_name}({})", query.trim());
    }
    tool_name.to_string()
}

/// Entrypoint for `GET /voice/realtime/ws`.
pub async fn handle_realtime_websocket(engine: Arc<SkyGlideEngine>, mut client_ws: WebSocket) {
    let speech = {
        let cfg = engine.config.read().await;
        cfg.speech.clone()
    };

    let session_cfg = match RealtimeSessionConfig::from_speech(&speech) {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::warn!(error = %err, "realtime WS rejected due to invalid speech config");
            let _ = send_client_msg(
                &mut client_ws,
                &ServerBridgeMessage::Phase {
                    phase: "error".to_string(),
                },
            )
            .await;
            let _ = send_client_msg(
                &mut client_ws,
                &ServerBridgeMessage::Error {
                    message: err,
                    recoverable: false,
                },
            )
            .await;
            let _ = client_ws.close().await;
            return;
        }
    };

    tracing::info!(
        provider = session_cfg.provider.as_str(),
        model = %session_cfg.model,
        dialect = ?session_cfg.dialect,
        sample_rate_in = session_cfg.sample_rate_in,
        sample_rate_out = session_cfg.sample_rate_out,
        audio_output = session_cfg.audio_output,
        "realtime WS client connected"
    );

    let _ = engine
        .update_voice_session_state(
            true,
            Some("connecting".to_string()),
            None,
            None,
            Some(session_cfg.preset_label.clone()),
            Some(0),
        )
        .await;
    let _ = send_client_msg(
        &mut client_ws,
        &ServerBridgeMessage::Phase {
            phase: "connecting".to_string(),
        },
    )
    .await;

    let res = match session_cfg.dialect {
        RealtimeDialect::OpenAiRealtime => {
            run_openai_realtime_bridge(Arc::clone(&engine), &session_cfg, &mut client_ws).await
        }
        RealtimeDialect::OpenAiLiveSessions => {
            run_openai_live_sessions_bridge(Arc::clone(&engine), &session_cfg, &mut client_ws).await
        }
        RealtimeDialect::GeminiLive => {
            run_gemini_live_bridge(Arc::clone(&engine), &session_cfg, &mut client_ws).await
        }
    };

    if let Err(err) = res {
        tracing::warn!(
            provider = session_cfg.provider.as_str(),
            model = %session_cfg.model,
            error = %err,
            "realtime WS bridge ended with error"
        );
        let _ = send_client_msg(
            &mut client_ws,
            &ServerBridgeMessage::Phase {
                phase: "error".to_string(),
            },
        )
        .await;
        let _ = send_client_msg(
            &mut client_ws,
            &ServerBridgeMessage::Error {
                message: err,
                recoverable: false,
            },
        )
        .await;
    } else {
        tracing::info!(
            provider = session_cfg.provider.as_str(),
            model = %session_cfg.model,
            "realtime WS bridge closed cleanly"
        );
    }

    let _ = engine
        .update_voice_session_state(
            false,
            Some("closed".to_string()),
            None,
            None,
            Some(session_cfg.preset_label.clone()),
            None,
        )
        .await;
    let _ = client_ws.close().await;
}

async fn send_client_msg(ws: &mut WebSocket, msg: &ServerBridgeMessage) -> Result<(), String> {
    let text = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    ws.send(AxumWsMessage::Text(text.into()))
        .await
        .map_err(|e| e.to_string())
}

fn build_upstream_request(
    cfg: &RealtimeSessionConfig,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, String> {
    let url = cfg.build_upstream_url();
    let mut req = url
        .into_client_request()
        .map_err(|e| format!("invalid realtime WebSocket URL: {e}"))?;

    match cfg.dialect {
        RealtimeDialect::OpenAiRealtime => {
            if let Some(key) = cfg.api_key.as_deref() {
                let auth_val = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|e| format!("invalid API key header: {e}"))?;
                req.headers_mut().insert("Authorization", auth_val);
            }
            if cfg.provider == RealtimeProvider::OpenAi {
                req.headers_mut()
                    .insert("OpenAI-Beta", HeaderValue::from_static("realtime=v1"));
            }
        }
        RealtimeDialect::OpenAiLiveSessions => {
            if let Some(key) = cfg.api_key.as_deref() {
                let auth_val = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|e| format!("invalid API key header: {e}"))?;
                req.headers_mut().insert("Authorization", auth_val);
            }
        }
        RealtimeDialect::GeminiLive => {
            if let Some(key) = cfg.api_key.as_deref() {
                let key_val = HeaderValue::from_str(key)
                    .map_err(|e| format!("invalid Gemini API key header: {e}"))?;
                req.headers_mut().insert("x-goog-api-key", key_val);
            }
        }
    }

    Ok(req)
}

struct OpenAiToolCompletion {
    call_id: String,
    tool_name: String,
    ok: bool,
    summary: String,
    result_json: String,
    image_jpeg_b64: Option<String>,
}

async fn detect_wire_dialect<S, R>(
    cfg: &RealtimeSessionConfig,
    up_sink: &mut S,
    up_stream: &mut R,
) -> Result<(WireDialect, Vec<Value>), String>
where
    S: SinkExt<TungMessage, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
    R: StreamExt<Item = Result<TungMessage, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let known_hyphenated = is_known_hyphenated_relay_host(&cfg.base_url);
    let deadline =
        tokio::time::Instant::now() + std::time::Duration::from_millis(HANDSHAKE_DIALECT_PEEK_MS);
    let mut buffered_events = Vec::new();

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok((
                if known_hyphenated {
                    WireDialect::HyphenatedRelay
                } else {
                    WireDialect::DotNotation
                },
                buffered_events,
            ));
        }

        match tokio::time::timeout(remaining, up_stream.next()).await {
            Err(_) => {
                return Ok((
                    if known_hyphenated {
                        WireDialect::HyphenatedRelay
                    } else {
                        WireDialect::DotNotation
                    },
                    buffered_events,
                ));
            }
            Ok(None) => {
                return Err(format!(
                    "{} realtime stream closed during handshake",
                    cfg.preset_label
                ));
            }
            Ok(Some(Err(e))) => {
                return Err(format!("upstream realtime handshake error: {e}"));
            }
            Ok(Some(Ok(TungMessage::Ping(p)))) => {
                let _ = up_sink.send(TungMessage::Pong(p)).await;
            }
            Ok(Some(Ok(TungMessage::Pong(_)))) => {}
            Ok(Some(Ok(TungMessage::Close(_)))) => {
                return Err(format!(
                    "{} realtime connection closed during handshake",
                    cfg.preset_label
                ));
            }
            Ok(Some(Ok(TungMessage::Text(raw_text)))) => {
                let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                    continue;
                };
                let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
                let raw_type = ev.get("rawType").and_then(Value::as_str).unwrap_or("");
                let detected = if known_hyphenated
                    || ev_type == "session-created"
                    || (ev_type == "custom"
                        && (raw_type == "cheaper-inference.request" || !raw_type.is_empty()))
                    || ev_type == "custom"
                {
                    WireDialect::HyphenatedRelay
                } else {
                    WireDialect::DotNotation
                };
                buffered_events.push(ev);
                return Ok((detected, buffered_events));
            }
            Ok(Some(Ok(TungMessage::Binary(raw_bytes)))) => {
                let Ok(raw_text) = String::from_utf8(raw_bytes.to_vec()) else {
                    continue;
                };
                let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                    continue;
                };
                let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
                let detected =
                    if known_hyphenated || ev_type == "session-created" || ev_type == "custom" {
                        WireDialect::HyphenatedRelay
                    } else {
                        WireDialect::DotNotation
                    };
                buffered_events.push(ev);
                return Ok((detected, buffered_events));
            }
            Ok(Some(Ok(_))) => {}
        }
    }
}

#[derive(Debug, Default)]
pub struct UnknownEventTracker {
    seen: HashSet<String>,
}

impl UnknownEventTracker {
    pub fn record_if_new(&mut self, event_key: &str, ev: &Value) -> Option<Vec<String>> {
        if self.seen.len() >= MAX_UNKNOWN_EVENT_TYPES_PER_SESSION
            || !self.seen.insert(event_key.to_string())
        {
            return None;
        }
        let mut keys: Vec<String> = ev
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        keys.sort();
        Some(keys)
    }
}

fn log_unrecognized_upstream_event(
    tracker: &mut UnknownEventTracker,
    dialect: &str,
    cfg: &RealtimeSessionConfig,
    event_key: &str,
    ev: &Value,
) {
    let key = if event_key.trim().is_empty() {
        "<missing_type>"
    } else {
        event_key.trim()
    };
    if let Some(top_keys) = tracker.record_if_new(key, ev) {
        tracing::info!(
            dialect,
            provider = cfg.provider.as_str(),
            model = %cfg.model,
            event_type = key,
            keys = ?top_keys,
            "realtime upstream emitted unrecognized event type (first seen in session)"
        );
    }
}

fn extract_upstream_error_message(ev: &Value) -> String {
    ev.get("error")
        .and_then(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str())
        })
        .or_else(|| ev.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("realtime upstream error")
        .to_string()
}

fn is_fatal_upstream_error(ev: &Value, msg: &str) -> bool {
    let code = ev
        .get("error")
        .and_then(|e| e.get("code").or_else(|| e.get("type")))
        .or_else(|| ev.get("code"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let lower = msg.to_ascii_lowercase();
    lower.contains("not currently available")
        || lower.contains("model_not_found")
        || lower.contains("does not exist")
        || lower.contains("invalid api key")
        || lower.contains("incorrect api key")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("insufficient_quota")
        || matches!(
            code.as_str(),
            "model_not_found"
                | "model_unavailable"
                | "invalid_api_key"
                | "authentication_error"
                | "unauthorized"
                | "permission_error"
                | "insufficient_quota"
        )
}

struct OpenAiBridgeState {
    wire_dialect: WireDialect,
    muted: bool,
    barge_in_count: u64,
    assistant_transcript_buf: String,
    user_transcript_buf: String,
    resumption_handle: Option<String>,
    active_tool_handles: Vec<tokio::task::JoinHandle<()>>,
    response_in_progress: bool,
    response_started_at: Option<tokio::time::Instant>,
    pending_injects: VecDeque<RealtimeInjectCommand>,
    unknown_events: UnknownEventTracker,
}

async fn flush_openai_pending_injects<S>(
    wire_dialect: WireDialect,
    model: &str,
    up_sink: &mut S,
    state: &mut OpenAiBridgeState,
) -> Result<(), ()>
where
    S: SinkExt<TungMessage, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    if state.response_in_progress
        && state.response_started_at.is_some_and(|t| {
            t.elapsed() < std::time::Duration::from_secs(RESPONSE_IN_PROGRESS_SAFETY_TIMEOUT_SECS)
        })
    {
        return Ok(());
    }
    state.response_in_progress = false;
    state.response_started_at = None;

    while let Some(cmd) = state.pending_injects.pop_front() {
        let events = build_wire_agent_inject_events(wire_dialect, model, &cmd.text, cmd.speak);
        for ev in events {
            if up_sink
                .send(TungMessage::Text(ev.to_string().into()))
                .await
                .is_err()
            {
                return Err(());
            }
        }
        if cmd.speak {
            state.response_in_progress = true;
            state.response_started_at = Some(tokio::time::Instant::now());
            break;
        }
    }
    Ok(())
}

async fn flush_gemini_pending_injects<S>(
    up_sink: &mut S,
    response_in_progress: &mut bool,
    response_started_at: &mut Option<tokio::time::Instant>,
    pending_injects: &mut VecDeque<RealtimeInjectCommand>,
) -> Result<(), ()>
where
    S: SinkExt<TungMessage, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    if *response_in_progress
        && response_started_at.is_some_and(|t| {
            t.elapsed() < std::time::Duration::from_secs(RESPONSE_IN_PROGRESS_SAFETY_TIMEOUT_SECS)
        })
    {
        return Ok(());
    }
    *response_in_progress = false;
    *response_started_at = None;

    while let Some(cmd) = pending_injects.pop_front() {
        let ev = build_gemini_agent_inject_event(&cmd.text, cmd.speak);
        if up_sink
            .send(TungMessage::Text(ev.to_string().into()))
            .await
            .is_err()
        {
            return Err(());
        }
        if cmd.speak {
            *response_in_progress = true;
            *response_started_at = Some(tokio::time::Instant::now());
            break;
        }
    }
    Ok(())
}

async fn handle_openai_upstream_event(
    engine: &Arc<SkyGlideEngine>,
    cfg: &RealtimeSessionConfig,
    client_ws: &mut WebSocket,
    tool_tx: &mpsc::UnboundedSender<OpenAiToolCompletion>,
    state: &mut OpenAiBridgeState,
    ev: &Value,
) {
    let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
    match ev_type {
        "session.created" | "session-created" | "session.updated" | "session-updated" => {}
        "response.created" | "response-created" => {
            state.response_in_progress = true;
            state.response_started_at = Some(tokio::time::Instant::now());
        }
        "custom" => {
            if let Some(handle) = ev
                .get("sessionResumptionUpdate")
                .or_else(|| {
                    ev.get("data")
                        .and_then(|d| d.get("sessionResumptionUpdate"))
                })
                .or_else(|| {
                    ev.get("payload")
                        .and_then(|p| p.get("sessionResumptionUpdate"))
                })
                .and_then(|u| u.get("newHandle"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                state.resumption_handle = Some(handle.to_string());
            }
        }
        "input_audio_buffer.speech_started" | "speech-started" => {
            state.assistant_transcript_buf.clear();
            state.user_transcript_buf.clear();
            state.response_in_progress = false;
            state.response_started_at = None;
            let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
            if !state.muted {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: "speaking".to_string(),
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        None,
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "input_audio_buffer.speech_stopped" | "speech-stopped" => {
            if !state.muted {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: "thinking".to_string(),
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("thinking".to_string()),
                        None,
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "conversation.item.input_audio_transcription.delta" | "input-audio-transcription-delta" => {
            if let Some(delta) = ev.get("delta").and_then(Value::as_str)
                && !delta.is_empty()
            {
                state.user_transcript_buf.push_str(delta);
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::UserTranscript {
                        text: state.user_transcript_buf.clone(),
                        is_final: false,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        Some(state.user_transcript_buf.clone()),
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "conversation.item.input_audio_transcription.completed"
        | "input-audio-transcription-completed"
        | "input-audio-transcription-done" => {
            let transcript = ev
                .get("transcript")
                .or_else(|| ev.get("text"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| state.user_transcript_buf.trim().to_string());
            state.user_transcript_buf.clear();
            if !transcript.is_empty() {
                engine
                    .voice_bridge
                    .record_transcript("user", &transcript, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::UserTranscript {
                        text: transcript.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("thinking".to_string()),
                        None,
                        Some(transcript),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "response.audio_transcript.delta"
        | "response.output_audio_transcript.delta"
        | "response.text.delta"
        | "response.output_text.delta"
        | "audio-transcript-delta"
        | "text-delta" => {
            if !state.response_in_progress {
                state.response_in_progress = true;
                state.response_started_at = Some(tokio::time::Instant::now());
            }
            if let Some(delta) = ev.get("delta").and_then(Value::as_str)
                && !delta.is_empty()
            {
                state.assistant_transcript_buf.push_str(delta);
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: state.assistant_transcript_buf.clone(),
                        is_final: false,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        Some(state.assistant_transcript_buf.clone()),
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "response.audio_transcript.done"
        | "response.output_audio_transcript.done"
        | "response.text.done"
        | "response.output_text.done"
        | "audio-transcript-done"
        | "text-done" => {
            let final_text = ev
                .get("transcript")
                .or_else(|| ev.get("text"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| state.assistant_transcript_buf.trim().to_string());
            state.assistant_transcript_buf.clear();
            if !final_text.is_empty() {
                engine
                    .voice_bridge
                    .record_transcript("assistant", &final_text, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: final_text.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("listening".to_string()),
                        None,
                        Some(final_text),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }
        "response.audio.delta" | "response.output_audio.delta" | "audio-delta" => {
            if !state.response_in_progress {
                state.response_in_progress = true;
                state.response_started_at = Some(tokio::time::Instant::now());
            }
            if cfg.audio_output
                && let Some(delta) = ev
                    .get("delta")
                    .or_else(|| ev.get("audio"))
                    .and_then(Value::as_str)
                && !delta.is_empty()
            {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AudioDelta {
                        pcm16_base64: delta.to_string(),
                        sample_rate: cfg.sample_rate_out,
                    },
                )
                .await;
            }
        }
        "response.function_call_arguments.done" | "function-call-arguments-done" => {
            let call_id = ev
                .get("call_id")
                .or_else(|| ev.get("callId"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let tool_name = ev
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let raw_args = match ev.get("arguments") {
                Some(Value::String(s)) => {
                    serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({}))
                }
                Some(v) => v.clone(),
                None => json!({}),
            };
            let running_summary = summarize_tool_invocation(&tool_name, &raw_args);
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::Phase {
                    phase: "executing".to_string(),
                },
            )
            .await;
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::ToolStatus {
                    tool: tool_name.clone(),
                    summary: running_summary.clone(),
                    status: "running".to_string(),
                },
            )
            .await;
            let _ = engine
                .update_voice_session_state(
                    true,
                    Some("executing".to_string()),
                    Some(running_summary),
                    None,
                    Some(cfg.preset_label.clone()),
                    Some(state.barge_in_count),
                )
                .await;

            let eng_clone = Arc::clone(engine);
            let tx_clone = tool_tx.clone();
            let handle = tokio::spawn(async move {
                let exec = execute_realtime_tool_with_media(&eng_clone, &tool_name, raw_args).await;
                let result_json =
                    serde_json::to_string(&exec.result).unwrap_or_else(|_| "{}".to_string());
                let _ = tx_clone.send(OpenAiToolCompletion {
                    call_id,
                    tool_name,
                    ok: exec.ok,
                    summary: exec.summary,
                    result_json,
                    image_jpeg_b64: exec.image_jpeg_b64,
                });
            });
            state.active_tool_handles.push(handle);
        }
        "response.done" | "response-done" | "response.cancelled" | "response-cancelled" => {
            state.response_in_progress = false;
            state.response_started_at = None;
            let pending_text = state.assistant_transcript_buf.trim().to_string();
            state.assistant_transcript_buf.clear();
            if !pending_text.is_empty() {
                engine
                    .voice_bridge
                    .record_transcript("assistant", &pending_text, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: pending_text.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some(if state.muted { "muted" } else { "listening" }.to_string()),
                        None,
                        Some(pending_text),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
            state.active_tool_handles.retain(|h| !h.is_finished());
            if state.active_tool_handles.is_empty() {
                let next_phase = if state.muted { "muted" } else { "listening" };
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: next_phase.to_string(),
                    },
                )
                .await;
            }
        }
        "error" => {
            state.response_in_progress = false;
            state.response_started_at = None;
            let msg = extract_upstream_error_message(ev);
            let recoverable = !is_fatal_upstream_error(ev, &msg);
            tracing::warn!(
                provider = cfg.provider.as_str(),
                model = %cfg.model,
                recoverable,
                error = %msg,
                "realtime upstream emitted error event"
            );
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::Error {
                    message: msg,
                    recoverable,
                },
            )
            .await;
        }
        other => {
            log_unrecognized_upstream_event(
                &mut state.unknown_events,
                state.wire_dialect.as_str(),
                cfg,
                other,
                ev,
            );
        }
    }
}

async fn run_openai_realtime_bridge(
    engine: Arc<SkyGlideEngine>,
    cfg: &RealtimeSessionConfig,
    client_ws: &mut WebSocket,
) -> Result<(), String> {
    let req = build_upstream_request(cfg)?;
    let (upstream_ws, _resp) = connect_async(req).await.map_err(|e| {
        format!(
            "failed connecting to {} realtime API: {e}",
            cfg.preset_label
        )
    })?;

    let (mut up_sink, mut up_stream) = upstream_ws.split();

    let (wire_dialect, initial_events) =
        detect_wire_dialect(cfg, &mut up_sink, &mut up_stream).await?;

    tracing::info!(
        provider = cfg.provider.as_str(),
        model = %cfg.model,
        wire_dialect = ?wire_dialect,
        initial_events = initial_events.len(),
        "realtime upstream connected"
    );

    let session_update = match wire_dialect {
        WireDialect::DotNotation => build_openai_session_update(cfg),
        WireDialect::HyphenatedRelay => build_hyphenated_session_update(cfg),
        WireDialect::OpenAiLiveSessions => build_openai_live_session_start(cfg),
    };
    up_sink
        .send(TungMessage::Text(session_update.to_string().into()))
        .await
        .map_err(|e| format!("failed sending session update: {e}"))?;

    send_client_msg(
        client_ws,
        &ServerBridgeMessage::SessionReady {
            provider: cfg.provider.as_str().to_string(),
            model: cfg.model.clone(),
            voice: cfg.voice.clone(),
            sample_rate_in: cfg.sample_rate_in,
            sample_rate_out: cfg.sample_rate_out,
            audio_output: cfg.audio_output,
            continuous_audio: wire_dialect == WireDialect::OpenAiLiveSessions,
        },
    )
    .await?;

    send_client_msg(
        client_ws,
        &ServerBridgeMessage::Phase {
            phase: "listening".to_string(),
        },
    )
    .await?;
    let _ = engine
        .update_voice_session_state(
            true,
            Some("listening".to_string()),
            None,
            None,
            Some(cfg.preset_label.clone()),
            Some(0),
        )
        .await;

    let (tool_tx, mut tool_rx) = mpsc::unbounded_channel::<OpenAiToolCompletion>();
    let (inject_tx, mut inject_rx) = mpsc::unbounded_channel::<RealtimeInjectCommand>();
    let dialect_name = wire_dialect.as_str();
    let _rt_guard = engine.voice_bridge.register_realtime(ActiveRealtimeHandle {
        session_id: format!("rt_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        provider: cfg.provider.as_str().to_string(),
        model: cfg.model.clone(),
        dialect: dialect_name.to_string(),
        connected_at_ms: now_ms(),
        cmd_tx: inject_tx,
    });

    let mut state = OpenAiBridgeState {
        wire_dialect,
        muted: false,
        barge_in_count: 0,
        assistant_transcript_buf: String::new(),
        user_transcript_buf: String::new(),
        resumption_handle: None,
        active_tool_handles: Vec::new(),
        response_in_progress: false,
        response_started_at: None,
        pending_injects: VecDeque::new(),
        unknown_events: UnknownEventTracker::default(),
    };
    let mut audio_frames_in: u64 = 0;
    let mut audio_bytes_in: u64 = 0;

    for ev in &initial_events {
        handle_openai_upstream_event(&engine, cfg, client_ws, &tool_tx, &mut state, ev).await;
    }

    loop {
        tokio::select! {
            client_frame = client_ws.recv() => {
                let Some(frame_res) = client_frame else {
                    break;
                };
                let frame = match frame_res {
                    Ok(m) => m,
                    Err(_) => break,
                };
                match frame {
                    AxumWsMessage::Binary(pcm_bytes) => {
                        if !state.muted && !pcm_bytes.is_empty() {
                            audio_frames_in += 1;
                            audio_bytes_in += pcm_bytes.len() as u64;
                            let peak = pcm16_le_peak(&pcm_bytes);
                            if audio_frames_in == 1 {
                                tracing::info!(
                                    bytes = pcm_bytes.len(),
                                    sample_rate = cfg.sample_rate_in,
                                    peak_pcm16 = peak,
                                    wire_dialect = ?wire_dialect,
                                    "realtime bridge received first binary audio frame"
                                );
                            } else if audio_frames_in.is_multiple_of(50) {
                                tracing::debug!(
                                    frames = audio_frames_in,
                                    total_bytes = audio_bytes_in,
                                    last_bytes = pcm_bytes.len(),
                                    last_peak_pcm16 = peak,
                                    "realtime bridge audio frame heartbeat"
                                );
                            }
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&pcm_bytes);
                            let msg = build_wire_audio_append(wire_dialect, &b64);
                            if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    AxumWsMessage::Text(text) => {
                        let Ok(cmd) = serde_json::from_str::<ClientBridgeMessage>(&text) else {
                            continue;
                        };
                        match cmd {
                            ClientBridgeMessage::AudioChunk { pcm16_base64, sample_rate } => {
                                if !state.muted && !pcm16_base64.is_empty() {
                                    audio_frames_in += 1;
                                    let approx_bytes = (pcm16_base64.len() * 3) / 4;
                                    audio_bytes_in += approx_bytes as u64;
                                    if audio_frames_in == 1 {
                                        let decoded = base64::engine::general_purpose::STANDARD
                                            .decode(&pcm16_base64)
                                            .unwrap_or_default();
                                        tracing::info!(
                                            bytes = decoded.len(),
                                            sample_rate = sample_rate.unwrap_or(cfg.sample_rate_in),
                                            peak_pcm16 = pcm16_le_peak(&decoded),
                                            wire_dialect = ?wire_dialect,
                                            "realtime bridge received first JSON audio_chunk frame"
                                        );
                                    } else if audio_frames_in.is_multiple_of(50) {
                                        tracing::debug!(
                                            frames = audio_frames_in,
                                            total_bytes = audio_bytes_in,
                                            "realtime bridge JSON audio_chunk heartbeat"
                                        );
                                    }
                                    let msg = build_wire_audio_append(wire_dialect, &pcm16_base64);
                                    if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            ClientBridgeMessage::TextInput { text: input_text } => {
                                let trimmed = input_text.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                engine
                                    .voice_bridge
                                    .record_transcript("user", trimmed, "cloud_realtime");
                                let _ = send_client_msg(
                                    client_ws,
                                    &ServerBridgeMessage::UserTranscript {
                                        text: trimmed.to_string(),
                                        is_final: true,
                                    },
                                ).await;
                                let _ = send_client_msg(
                                    client_ws,
                                    &ServerBridgeMessage::Phase {
                                        phase: "thinking".to_string(),
                                    },
                                ).await;
                                let _ = engine
                                    .update_voice_session_state(
                                        true,
                                        Some("thinking".to_string()),
                                        None,
                                        Some(trimmed.to_string()),
                                        Some(cfg.preset_label.clone()),
                                        Some(state.barge_in_count),
                                    )
                                    .await;

                                let mut send_failed = false;
                                for msg in build_wire_text_input_events(wire_dialect, trimmed) {
                                    if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                        send_failed = true;
                                        break;
                                    }
                                }
                                if send_failed {
                                    break;
                                }
                            }
                            ClientBridgeMessage::BargeIn => {
                                state.barge_in_count += 1;
                                state.response_in_progress = false;
                                state.response_started_at = None;
                                for h in state.active_tool_handles.drain(..) {
                                    h.abort();
                                }
                                let _ = engine.emergency_stop("realtime voice barge-in").await;
                                if let Some(cancel_msg) = build_wire_response_cancel(wire_dialect) {
                                    let _ = up_sink
                                        .send(TungMessage::Text(cancel_msg.to_string().into()))
                                        .await;
                                }
                                let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                let next_phase = if state.muted { "muted" } else { "listening" };
                                let _ = send_client_msg(
                                    client_ws,
                                    &ServerBridgeMessage::Phase {
                                        phase: next_phase.to_string(),
                                    },
                                ).await;
                                let _ = engine
                                    .update_voice_session_state(
                                        true,
                                        Some(next_phase.to_string()),
                                        None,
                                        None,
                                        Some(cfg.preset_label.clone()),
                                        Some(state.barge_in_count),
                                    )
                                    .await;
                            }
                            ClientBridgeMessage::Mute { muted: next_muted } => {
                                state.muted = next_muted;
                                if state.muted {
                                    let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                }
                                let next_phase = if state.muted { "muted" } else { "listening" };
                                let _ = send_client_msg(
                                    client_ws,
                                    &ServerBridgeMessage::Phase {
                                        phase: next_phase.to_string(),
                                    },
                                ).await;
                                let _ = engine
                                    .update_voice_session_state(
                                        true,
                                        Some(next_phase.to_string()),
                                        None,
                                        None,
                                        Some(cfg.preset_label.clone()),
                                        Some(state.barge_in_count),
                                    )
                                    .await;
                            }
                            ClientBridgeMessage::Close => {
                                break;
                            }
                        }
                    }
                    AxumWsMessage::Close(_) => break,
                    AxumWsMessage::Ping(p) => {
                        let _ = client_ws.send(AxumWsMessage::Pong(p)).await;
                    }
                    AxumWsMessage::Pong(_) => {}
                }
            }

            upstream_frame = up_stream.next() => {
                let Some(frame_res) = upstream_frame else {
                    break;
                };
                let frame = match frame_res {
                    Ok(f) => f,
                    Err(e) => {
                        return Err(format!("upstream realtime stream error: {e}"));
                    }
                };
                match frame {
                    TungMessage::Text(raw_text) => {
                        let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                            continue;
                        };
                        handle_openai_upstream_event(&engine, cfg, client_ws, &tool_tx, &mut state, &ev).await;
                        if flush_openai_pending_injects(wire_dialect, &cfg.model, &mut up_sink, &mut state)
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    TungMessage::Binary(raw_bytes) => {
                        let Ok(raw_text) = String::from_utf8(raw_bytes.to_vec()) else {
                            continue;
                        };
                        let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                            continue;
                        };
                        handle_openai_upstream_event(&engine, cfg, client_ws, &tool_tx, &mut state, &ev).await;
                        if flush_openai_pending_injects(wire_dialect, &cfg.model, &mut up_sink, &mut state)
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    TungMessage::Ping(p) => {
                        let _ = up_sink.send(TungMessage::Pong(p)).await;
                    }
                    TungMessage::Close(_) => break,
                    _ => {}
                }
            }

            Some(done) = tool_rx.recv() => {
                state.active_tool_handles.retain(|h| !h.is_finished());
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::ToolStatus {
                        tool: done.tool_name.clone(),
                        summary: done.summary,
                        status: if done.ok { "ok".to_string() } else { "error".to_string() },
                    },
                ).await;

                let mut send_failed = false;
                for msg in build_wire_function_call_output_events_with_image(
                    wire_dialect,
                    &cfg.model,
                    &done.call_id,
                    &done.tool_name,
                    &done.result_json,
                    done.image_jpeg_b64.as_deref(),
                ) {
                    if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                        send_failed = true;
                        break;
                    }
                }
                if send_failed {
                    break;
                }
            }

            Some(cmd) = inject_rx.recv() => {
                // Immediately notify connected Swift Overlay WS so Floating Island subtitle updates in <5ms.
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AgentVoiceSay {
                        text: cmd.text.clone(),
                        speak: cmd.speak,
                    },
                )
                .await;
                state.pending_injects.push_back(cmd);
                if flush_openai_pending_injects(wire_dialect, &cfg.model, &mut up_sink, &mut state)
                    .await
                    .is_err()
                {
                    break;
                }
            }

            _ = async {
                if let Some(started) = state.response_started_at {
                    let deadline = started
                        + std::time::Duration::from_secs(RESPONSE_IN_PROGRESS_SAFETY_TIMEOUT_SECS);
                    tokio::time::sleep_until(deadline).await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if !state.pending_injects.is_empty() && state.response_in_progress => {
                state.response_in_progress = false;
                state.response_started_at = None;
                if flush_openai_pending_injects(wire_dialect, &cfg.model, &mut up_sink, &mut state)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }

    for h in state.active_tool_handles.drain(..) {
        h.abort();
    }
    let _ = up_sink.close().await;
    Ok(())
}

struct GeminiToolCompletion {
    id: String,
    tool_name: String,
    ok: bool,
    summary: String,
    result_val: Value,
    image_jpeg_b64: Option<String>,
}

async fn run_gemini_live_bridge(
    engine: Arc<SkyGlideEngine>,
    cfg: &RealtimeSessionConfig,
    client_ws: &mut WebSocket,
) -> Result<(), String> {
    let mut resumption_handle: Option<String> = None;
    let mut sent_session_ready = false;
    let mut muted = false;
    let mut barge_in_count: u64 = 0;
    let mut audio_frames_in: u64 = 0;
    let mut audio_bytes_in: u64 = 0;
    let (inject_tx, mut inject_rx) = mpsc::unbounded_channel::<RealtimeInjectCommand>();
    let mut pending_injects: VecDeque<RealtimeInjectCommand> = VecDeque::new();
    let mut _rt_guard: Option<RealtimeRegistrationGuard> = None;

    'reconnect: loop {
        let req = build_upstream_request(cfg)?;
        let (upstream_ws, _resp) = connect_async(req)
            .await
            .map_err(|e| format!("failed connecting to Gemini Live API: {e}"))?;
        let (mut up_sink, mut up_stream) = upstream_ws.split();

        let setup_msg = build_gemini_setup_message(cfg, resumption_handle.as_deref());
        up_sink
            .send(TungMessage::Text(setup_msg.to_string().into()))
            .await
            .map_err(|e| format!("failed sending Gemini Live setup: {e}"))?;

        let (tool_tx, mut tool_rx) = mpsc::unbounded_channel::<GeminiToolCompletion>();
        let mut assistant_transcript_buf = String::new();
        let mut user_transcript_buf = String::new();
        let mut active_tool_handles: Vec<(String, tokio::task::JoinHandle<()>)> = Vec::new();
        let mut pending_batch_responses: Vec<Value> = Vec::new();
        let mut expected_batch_count: usize = 0;
        let mut response_in_progress = false;
        let mut response_started_at: Option<tokio::time::Instant> = None;
        let mut unknown_events = UnknownEventTracker::default();

        loop {
            tokio::select! {
                client_frame = client_ws.recv() => {
                    let Some(frame_res) = client_frame else {
                        for (_, h) in active_tool_handles.drain(..) { h.abort(); }
                        let _ = up_sink.close().await;
                        break 'reconnect;
                    };
                    let frame = match frame_res {
                        Ok(m) => m,
                        Err(_) => {
                            for (_, h) in active_tool_handles.drain(..) { h.abort(); }
                            break 'reconnect;
                        }
                    };
                    match frame {
                        AxumWsMessage::Binary(pcm_bytes) => {
                            if !muted && !pcm_bytes.is_empty() {
                                audio_frames_in += 1;
                                audio_bytes_in += pcm_bytes.len() as u64;
                                if audio_frames_in == 1 {
                                    tracing::info!(
                                        bytes = pcm_bytes.len(),
                                        sample_rate = cfg.sample_rate_in,
                                        peak_pcm16 = pcm16_le_peak(&pcm_bytes),
                                        "gemini live bridge received first binary audio frame"
                                    );
                                } else if audio_frames_in.is_multiple_of(50) {
                                    tracing::debug!(
                                        frames = audio_frames_in,
                                        total_bytes = audio_bytes_in,
                                        "gemini live bridge audio frame heartbeat"
                                    );
                                }
                                let b64 = base64::engine::general_purpose::STANDARD.encode(&pcm_bytes);
                                let msg = json!({
                                    "realtimeInput": {
                                        "mediaChunks": [{
                                            "mimeType": format!("audio/pcm;rate={}", cfg.sample_rate_in),
                                            "data": b64
                                        }]
                                    }
                                });
                                if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                    break 'reconnect;
                                }
                            }
                        }
                        AxumWsMessage::Text(text) => {
                            let Ok(cmd) = serde_json::from_str::<ClientBridgeMessage>(&text) else {
                                continue;
                            };
                            match cmd {
                                ClientBridgeMessage::AudioChunk { pcm16_base64, sample_rate } => {
                                    if !muted && !pcm16_base64.is_empty() {
                                        audio_frames_in += 1;
                                        let approx_bytes = (pcm16_base64.len() * 3) / 4;
                                        audio_bytes_in += approx_bytes as u64;
                                        let rate = sample_rate.unwrap_or(cfg.sample_rate_in);
                                        if audio_frames_in == 1 {
                                            let decoded = base64::engine::general_purpose::STANDARD
                                                .decode(&pcm16_base64)
                                                .unwrap_or_default();
                                            tracing::info!(
                                                bytes = decoded.len(),
                                                sample_rate = rate,
                                                peak_pcm16 = pcm16_le_peak(&decoded),
                                                "gemini live bridge received first JSON audio_chunk frame"
                                            );
                                        } else if audio_frames_in.is_multiple_of(50) {
                                            tracing::debug!(
                                                frames = audio_frames_in,
                                                total_bytes = audio_bytes_in,
                                                "gemini live bridge JSON audio_chunk heartbeat"
                                            );
                                        }
                                        let msg = json!({
                                            "realtimeInput": {
                                                "mediaChunks": [{
                                                    "mimeType": format!("audio/pcm;rate={rate}"),
                                                    "data": pcm16_base64
                                                }]
                                            }
                                        });
                                        if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                            break 'reconnect;
                                        }
                                    }
                                }
                                ClientBridgeMessage::TextInput { text: input_text } => {
                                    let trimmed = input_text.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    engine
                                        .voice_bridge
                                        .record_transcript("user", trimmed, "cloud_realtime");
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::UserTranscript {
                                            text: trimmed.to_string(),
                                            is_final: true,
                                        },
                                    ).await;
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: "thinking".to_string(),
                                        },
                                    ).await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some("thinking".to_string()),
                                            None,
                                            Some(trimmed.to_string()),
                                            Some(cfg.preset_label.clone()),
                                            Some(barge_in_count),
                                        )
                                        .await;

                                    let msg = json!({
                                        "clientContent": {
                                            "turns": [{
                                                "role": "user",
                                                "parts": [{ "text": trimmed }]
                                            }],
                                            "turnComplete": true
                                        }
                                    });
                                    if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                        break 'reconnect;
                                    }
                                }
                                ClientBridgeMessage::BargeIn => {
                                    barge_in_count += 1;
                                    response_in_progress = false;
                                    response_started_at = None;
                                    for (_, h) in active_tool_handles.drain(..) {
                                        h.abort();
                                    }
                                    pending_batch_responses.clear();
                                    expected_batch_count = 0;
                                    let _ = engine.emergency_stop("realtime voice barge-in").await;
                                    let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                    let next_phase = if muted { "muted" } else { "listening" };
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: next_phase.to_string(),
                                        },
                                    ).await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some(next_phase.to_string()),
                                            None,
                                            None,
                                            Some(cfg.preset_label.clone()),
                                            Some(barge_in_count),
                                        )
                                        .await;
                                }
                                ClientBridgeMessage::Mute { muted: next_muted } => {
                                    muted = next_muted;
                                    if muted {
                                        let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                    }
                                    let next_phase = if muted { "muted" } else { "listening" };
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: next_phase.to_string(),
                                        },
                                    ).await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some(next_phase.to_string()),
                                            None,
                                            None,
                                            Some(cfg.preset_label.clone()),
                                            Some(barge_in_count),
                                        )
                                        .await;
                                }
                                ClientBridgeMessage::Close => {
                                    for (_, h) in active_tool_handles.drain(..) { h.abort(); }
                                    let _ = up_sink.close().await;
                                    break 'reconnect;
                                }
                            }
                        }
                        AxumWsMessage::Close(_) => {
                            for (_, h) in active_tool_handles.drain(..) { h.abort(); }
                            let _ = up_sink.close().await;
                            break 'reconnect;
                        }
                        AxumWsMessage::Ping(p) => {
                            let _ = client_ws.send(AxumWsMessage::Pong(p)).await;
                        }
                        AxumWsMessage::Pong(_) => {}
                    }
                }

                upstream_frame = up_stream.next() => {
                    let Some(frame_res) = upstream_frame else {
                        if resumption_handle.is_some() {
                            continue 'reconnect;
                        }
                        break 'reconnect;
                    };
                    let frame = match frame_res {
                        Ok(f) => f,
                        Err(e) => {
                            return Err(format!("Gemini Live upstream error: {e}"));
                        }
                    };
                    let raw_text = match frame {
                        TungMessage::Text(t) => t.to_string(),
                        TungMessage::Binary(b) => match String::from_utf8(b.to_vec()) {
                            Ok(s) => s,
                            Err(_) => continue,
                        },
                        TungMessage::Ping(p) => {
                            let _ = up_sink.send(TungMessage::Pong(p)).await;
                            continue;
                        }
                        TungMessage::Close(_) => {
                            if resumption_handle.is_some() {
                                continue 'reconnect;
                            }
                            break 'reconnect;
                        }
                        _ => continue,
                    };

                    let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                        continue;
                    };

                    let mut handled_gemini_key = false;

                    if ev.get("error").is_some() {
                        handled_gemini_key = true;
                        let msg = extract_upstream_error_message(&ev);
                        let recoverable = !is_fatal_upstream_error(&ev, &msg);
                        tracing::warn!(
                            provider = cfg.provider.as_str(),
                            model = %cfg.model,
                            recoverable,
                            error = %msg,
                            "Gemini Live upstream emitted error event"
                        );
                        let _ = send_client_msg(
                            client_ws,
                            &ServerBridgeMessage::Error {
                                message: msg,
                                recoverable,
                            },
                        )
                        .await;
                    }

                    if ev.get("setupComplete").is_some() {
                        handled_gemini_key = true;
                        if !sent_session_ready {
                            sent_session_ready = true;
                            send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::SessionReady {
                                    provider: cfg.provider.as_str().to_string(),
                                    model: cfg.model.clone(),
                                    voice: cfg.voice.clone(),
                                    sample_rate_in: cfg.sample_rate_in,
                                    sample_rate_out: cfg.sample_rate_out,
                                    audio_output: cfg.audio_output,
                                    continuous_audio: false,
                                },
                            )
                            .await?;
                            let next_phase = if muted { "muted" } else { "listening" };
                            send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::Phase {
                                    phase: next_phase.to_string(),
                                },
                            )
                            .await?;
                            let _ = engine
                                .update_voice_session_state(
                                    true,
                                    Some(next_phase.to_string()),
                                    None,
                                    None,
                                    Some(cfg.preset_label.clone()),
                                    Some(barge_in_count),
                                )
                                .await;
                        }
                        if _rt_guard.is_none() {
                            _rt_guard = Some(engine.voice_bridge.register_realtime(
                                ActiveRealtimeHandle {
                                    session_id: format!(
                                        "rt_{}",
                                        &uuid::Uuid::new_v4().simple().to_string()[..12]
                                    ),
                                    provider: cfg.provider.as_str().to_string(),
                                    model: cfg.model.clone(),
                                    dialect: "gemini_live".to_string(),
                                    connected_at_ms: now_ms(),
                                    cmd_tx: inject_tx.clone(),
                                },
                            ));
                        }
                        if flush_gemini_pending_injects(
                            &mut up_sink,
                            &mut response_in_progress,
                            &mut response_started_at,
                            &mut pending_injects,
                        )
                        .await
                        .is_err()
                        {
                            break 'reconnect;
                        }
                    }

                    if let Some(update) = ev.get("sessionResumptionUpdate")
                        && update.get("resumable").and_then(Value::as_bool) != Some(false)
                        && let Some(handle) = update.get("newHandle").and_then(Value::as_str)
                        && !handle.trim().is_empty()
                    {
                        handled_gemini_key = true;
                        resumption_handle = Some(handle.trim().to_string());
                    }

                    if ev.get("sessionResumptionUpdate").is_some()
                        || ev.get("usageMetadata").is_some()
                    {
                        handled_gemini_key = true;
                    }

                    if ev.get("goAway").is_some() {
                        tracing::info!(
                            has_handle = resumption_handle.is_some(),
                            "Gemini Live issued goAway; transparently reconnecting"
                        );
                        let _ = up_sink.close().await;
                        continue 'reconnect;
                    }

                    if let Some(cancel) = ev.get("toolCallCancellation")
                        && let Some(ids) = cancel.get("ids").and_then(Value::as_array)
                    {
                        handled_gemini_key = true;
                        let cancel_ids: Vec<&str> = ids.iter().filter_map(Value::as_str).collect();
                        active_tool_handles.retain(|(id, h)| {
                            if cancel_ids.contains(&id.as_str()) {
                                h.abort();
                                false
                            } else {
                                true
                            }
                        });
                        if !cancel_ids.is_empty() {
                            let _ = engine.emergency_stop("gemini toolCallCancellation").await;
                        }
                    }

                    if let Some(tool_call) = ev.get("toolCall")
                        && let Some(calls) = tool_call.get("functionCalls").and_then(Value::as_array)
                        && !calls.is_empty()
                    {
                        handled_gemini_key = true;
                        pending_batch_responses.clear();
                        expected_batch_count = calls.len();
                        let _ = send_client_msg(
                            client_ws,
                            &ServerBridgeMessage::Phase {
                                phase: "executing".to_string(),
                            },
                        ).await;

                        for call in calls {
                            let id = call
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let name = call
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                            let running_summary = summarize_tool_invocation(&name, &args);
                            let _ = send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::ToolStatus {
                                    tool: name.clone(),
                                    summary: running_summary.clone(),
                                    status: "running".to_string(),
                                },
                            ).await;
                            let _ = engine
                                .update_voice_session_state(
                                    true,
                                    Some("executing".to_string()),
                                    Some(running_summary),
                                    None,
                                    Some(cfg.preset_label.clone()),
                                    Some(barge_in_count),
                                )
                                .await;

                            let eng_clone = Arc::clone(&engine);
                            let tx_clone = tool_tx.clone();
                            let call_id_clone = id.clone();
                            let handle = tokio::spawn(async move {
                                let exec =
                                    execute_realtime_tool_with_media(&eng_clone, &name, args).await;
                                let _ = tx_clone.send(GeminiToolCompletion {
                                    id: call_id_clone,
                                    tool_name: name,
                                    ok: exec.ok,
                                    summary: exec.summary,
                                    result_val: exec.result,
                                    image_jpeg_b64: exec.image_jpeg_b64,
                                });
                            });
                            active_tool_handles.push((id, handle));
                        }
                    }

                    if let Some(sc) = ev.get("serverContent") {
                        handled_gemini_key = true;
                        if sc.get("interrupted").and_then(Value::as_bool) == Some(true) {
                            assistant_transcript_buf.clear();
                            response_in_progress = false;
                            response_started_at = None;
                            let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                            let next_phase = if muted { "muted" } else { "listening" };
                            let _ = send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::Phase {
                                    phase: next_phase.to_string(),
                                },
                            ).await;
                            if flush_gemini_pending_injects(
                                &mut up_sink,
                                &mut response_in_progress,
                                &mut response_started_at,
                                &mut pending_injects,
                            )
                            .await
                            .is_err()
                            {
                                break 'reconnect;
                            }
                        }

                        if let Some(in_tr) = sc.get("inputTranscription")
                            && let Some(text) = in_tr.get("text").and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            user_transcript_buf.push_str(text);
                            let is_fin = in_tr.get("finished").and_then(Value::as_bool).unwrap_or(false);
                            if is_fin {
                                engine.voice_bridge.record_transcript(
                                    "user",
                                    &user_transcript_buf,
                                    "cloud_realtime",
                                );
                            }
                            let _ = send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::UserTranscript {
                                    text: user_transcript_buf.clone(),
                                    is_final: is_fin,
                                },
                            ).await;
                            let _ = engine
                                .update_voice_session_state(
                                    true,
                                    Some("speaking".to_string()),
                                    if is_fin { None } else { Some(user_transcript_buf.clone()) },
                                    if is_fin { Some(user_transcript_buf.clone()) } else { None },
                                    Some(cfg.preset_label.clone()),
                                    Some(barge_in_count),
                                )
                                .await;
                            if is_fin {
                                user_transcript_buf.clear();
                            }
                        }

                        if let Some(out_tr) = sc.get("outputTranscription")
                            && let Some(text) = out_tr.get("text").and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            assistant_transcript_buf.push_str(text);
                            let is_fin = out_tr.get("finished").and_then(Value::as_bool).unwrap_or(false);
                            if !is_fin && !response_in_progress {
                                response_in_progress = true;
                                response_started_at = Some(tokio::time::Instant::now());
                            }
                            if is_fin {
                                engine.voice_bridge.record_transcript(
                                    "assistant",
                                    &assistant_transcript_buf,
                                    "cloud_realtime",
                                );
                            }
                            let _ = send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::AssistantTranscript {
                                    text: assistant_transcript_buf.clone(),
                                    is_final: is_fin,
                                },
                            ).await;
                            let _ = engine
                                .update_voice_session_state(
                                    true,
                                    Some("speaking".to_string()),
                                    if is_fin { None } else { Some(assistant_transcript_buf.clone()) },
                                    if is_fin { Some(assistant_transcript_buf.clone()) } else { None },
                                    Some(cfg.preset_label.clone()),
                                    Some(barge_in_count),
                                )
                                .await;
                            if is_fin {
                                assistant_transcript_buf.clear();
                            }
                        }

                        if let Some(parts) = sc
                            .get("modelTurn")
                            .and_then(|mt| mt.get("parts"))
                            .and_then(Value::as_array)
                        {
                            if !parts.is_empty() && !response_in_progress {
                                response_in_progress = true;
                                response_started_at = Some(tokio::time::Instant::now());
                            }
                            for part in parts {
                                if let Some(inline) = part.get("inlineData")
                                    && let Some(mime) = inline.get("mimeType").and_then(Value::as_str)
                                    && mime.starts_with("audio/pcm")
                                    && let Some(data) = inline.get("data").and_then(Value::as_str)
                                    && !data.is_empty()
                                    && cfg.audio_output
                                {
                                    let rate = parse_pcm_mime_rate(mime).unwrap_or(cfg.sample_rate_out);
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::AudioDelta {
                                            pcm16_base64: data.to_string(),
                                            sample_rate: rate,
                                        },
                                    ).await;
                                }
                                if let Some(text) = part.get("text").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    assistant_transcript_buf.push_str(text);
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::AssistantTranscript {
                                            text: assistant_transcript_buf.clone(),
                                            is_final: false,
                                        },
                                    ).await;
                                }
                            }
                        }

                        if sc.get("turnComplete").and_then(Value::as_bool) == Some(true) {
                            response_in_progress = false;
                            response_started_at = None;
                            if !assistant_transcript_buf.trim().is_empty() {
                                let final_text = assistant_transcript_buf.trim().to_string();
                                assistant_transcript_buf.clear();
                                engine.voice_bridge.record_transcript(
                                    "assistant",
                                    &final_text,
                                    "cloud_realtime",
                                );
                                let _ = send_client_msg(
                                    client_ws,
                                    &ServerBridgeMessage::AssistantTranscript {
                                        text: final_text.clone(),
                                        is_final: true,
                                    },
                                ).await;
                                let _ = engine
                                    .update_voice_session_state(
                                        true,
                                        Some(if muted { "muted" } else { "listening" }.to_string()),
                                        None,
                                        Some(final_text),
                                        Some(cfg.preset_label.clone()),
                                        Some(barge_in_count),
                                    )
                                    .await;
                            }
                            let next_phase = if muted { "muted" } else { "listening" };
                            let _ = send_client_msg(
                                client_ws,
                                &ServerBridgeMessage::Phase {
                                    phase: next_phase.to_string(),
                                },
                            ).await;
                            if flush_gemini_pending_injects(
                                &mut up_sink,
                                &mut response_in_progress,
                                &mut response_started_at,
                                &mut pending_injects,
                            )
                            .await
                            .is_err()
                            {
                                break 'reconnect;
                            }
                        }
                    }

                    if !handled_gemini_key {
                        let event_key = ev
                            .get("type")
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                            .unwrap_or_else(|| {
                                let mut keys: Vec<&str> = ev
                                    .as_object()
                                    .map(|m| m.keys().map(String::as_str).collect())
                                    .unwrap_or_default();
                                keys.sort_unstable();
                                if keys.is_empty() {
                                    "<empty>".to_string()
                                } else {
                                    keys.join(",")
                                }
                            });
                        log_unrecognized_upstream_event(
                            &mut unknown_events,
                            "gemini_live",
                            cfg,
                            &event_key,
                            &ev,
                        );
                    }
                }

                Some(done) = tool_rx.recv() => {
                    active_tool_handles.retain(|(id, h)| id != &done.id && !h.is_finished());
                    let _ = send_client_msg(
                        client_ws,
                        &ServerBridgeMessage::ToolStatus {
                            tool: done.tool_name.clone(),
                            summary: done.summary,
                            status: if done.ok { "ok".to_string() } else { "error".to_string() },
                        },
                    ).await;

                    if let Some(ref b64_jpeg) = done.image_jpeg_b64
                        && !b64_jpeg.is_empty()
                    {
                        let media_msg = build_gemini_realtime_image_input(b64_jpeg);
                        if up_sink
                            .send(TungMessage::Text(media_msg.to_string().into()))
                            .await
                            .is_err()
                        {
                            break 'reconnect;
                        }
                    }

                    pending_batch_responses.push(json!({
                        "id": done.id,
                        "name": done.tool_name,
                        "response": {
                            "output": done.result_val
                        }
                    }));

                    if pending_batch_responses.len() >= expected_batch_count.max(1) {
                        let resp_msg = json!({
                            "toolResponse": {
                                "functionResponses": pending_batch_responses
                            }
                        });
                        pending_batch_responses = Vec::new();
                        expected_batch_count = 0;
                        if up_sink.send(TungMessage::Text(resp_msg.to_string().into())).await.is_err() {
                            break 'reconnect;
                        }
                    }
                }

                Some(cmd) = inject_rx.recv() => {
                    let _ = send_client_msg(
                        client_ws,
                        &ServerBridgeMessage::AgentVoiceSay {
                            text: cmd.text.clone(),
                            speak: cmd.speak,
                        },
                    )
                    .await;
                    pending_injects.push_back(cmd);
                    if sent_session_ready
                        && flush_gemini_pending_injects(
                            &mut up_sink,
                            &mut response_in_progress,
                            &mut response_started_at,
                            &mut pending_injects,
                        )
                        .await
                        .is_err()
                    {
                        break 'reconnect;
                    }
                }

                _ = async {
                    if let Some(started) = response_started_at {
                        let deadline = started
                            + std::time::Duration::from_secs(RESPONSE_IN_PROGRESS_SAFETY_TIMEOUT_SECS);
                        tokio::time::sleep_until(deadline).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                }, if sent_session_ready && !pending_injects.is_empty() && response_in_progress => {
                    response_in_progress = false;
                    response_started_at = None;
                    if flush_gemini_pending_injects(
                        &mut up_sink,
                        &mut response_in_progress,
                        &mut response_started_at,
                        &mut pending_injects,
                    )
                    .await
                    .is_err()
                    {
                        break 'reconnect;
                    }
                }
            }
        }
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveDelegationIntent {
    ReadAgent,
    HandoffToAgent { delivery: String },
    ObserveScreen,
    DesktopTask,
}

pub fn classify_live_delegation_intent(prompt: &str) -> LiveDelegationIntent {
    let trimmed = prompt.trim();
    let lower = trimmed.to_ascii_lowercase();

    let mentions_agent = lower.contains("orca agent")
        || lower.contains("agent")
        || trimmed.contains("智能体")
        || trimmed.contains("后台代理")
        || trimmed.contains("助手进度");

    let asks_progress = lower.contains("progress")
        || lower.contains("status")
        || lower.contains("read agent")
        || lower.contains("check agent")
        || lower.contains("what did the agent")
        || trimmed.contains("进度")
        || trimmed.contains("写完了吗")
        || trimmed.contains("写完没有")
        || trimmed.contains("做好了吗")
        || trimmed.contains("好了吗")
        || trimmed.contains("怎么样了")
        || trimmed.contains("读取结果")
        || trimmed.contains("回复了什么");

    if mentions_agent && asks_progress {
        return LiveDelegationIntent::ReadAgent;
    }

    let wants_handoff = lower.contains(".md")
        || lower.contains("markdown")
        || lower.contains("write a report")
        || lower.contains("write report")
        || lower.contains("write code")
        || lower.contains("edit code")
        || lower.contains("fix the bug")
        || lower.contains("debug this repo")
        || lower.contains("deep analysis")
        || lower.contains("hand off")
        || lower.contains("handoff")
        || lower.contains("orca agent")
        || trimmed.contains("写报告")
        || trimmed.contains("写一份报告")
        || trimmed.contains("分析报告")
        || trimmed.contains("写文档")
        || trimmed.contains("写代码")
        || trimmed.contains("改代码")
        || trimmed.contains("修 bug")
        || trimmed.contains("重构")
        || trimmed.contains("深度分析")
        || trimmed.contains("交给 agent")
        || trimmed.contains("转交")
        || trimmed.contains("开一个 agent")
        || trimmed.contains("开几个 agent");

    if wants_handoff {
        let delivery = if lower.contains("current chat")
            || lower.contains("active chat")
            || trimmed.contains("当前对话")
            || trimmed.contains("发到当前")
        {
            "active_chat"
        } else {
            "new_chat"
        };
        return LiveDelegationIntent::HandoffToAgent {
            delivery: delivery.to_string(),
        };
    }

    let wants_observe = lower.contains("what's on my screen")
        || lower.contains("what is on my screen")
        || lower.contains("look at my screen")
        || lower.contains("see my screen")
        || lower.contains("read my screen")
        || lower.contains("read the screen")
        || lower.contains("describe the screen")
        || lower.contains("what window")
        || trimmed.contains("屏幕上有什么")
        || trimmed.contains("看看屏幕")
        || trimmed.contains("看下屏幕")
        || trimmed.contains("看一下屏幕")
        || trimmed.contains("屏幕现在")
        || trimmed.contains("现在显示什么")
        || trimmed.contains("读一下屏幕")
        || trimmed.contains("当前窗口是什么")
        || trimmed.contains("看见我的")
        || trimmed.contains("看到我的")
        || trimmed.contains("能看见屏幕")
        || trimmed.contains("能看到屏幕")
        || trimmed.contains("看见电脑屏幕")
        || trimmed.contains("看到电脑屏幕")
        || trimmed.contains("看得到屏幕")
        || trimmed.contains("看得到我")
        || trimmed.contains("看见屏幕")
        || trimmed.contains("看到屏幕");

    if wants_observe {
        return LiveDelegationIntent::ObserveScreen;
    }

    LiveDelegationIntent::DesktopTask
}

fn clip_live_commentary(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn extract_delegation_id(ev: &Value) -> Option<String> {
    ev.get("delegation")
        .and_then(|d| {
            d.get("id")
                .or_else(|| d.get("delegation_id"))
                .and_then(Value::as_str)
        })
        .or_else(|| ev.get("delegation_id").and_then(Value::as_str))
        .or_else(|| ev.get("id").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn extract_non_empty_text_field(val: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = val
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_string());
        }
    }
    None
}

fn extract_delegation_prompt(
    ev: &Value,
    user_transcript_buf: &str,
    last_user_utterance: &str,
    engine: &Arc<SkyGlideEngine>,
) -> String {
    let field_names = [
        "prompt",
        "query",
        "instructions",
        "context",
        "task",
        "text",
        "input",
        "summary",
        "content",
    ];
    if let Some(del) = ev.get("delegation")
        && let Some(text) = extract_non_empty_text_field(del, &field_names)
    {
        return text;
    }
    if let Some(text) = extract_non_empty_text_field(ev, &field_names) {
        return text;
    }
    if !user_transcript_buf.trim().is_empty() {
        return user_transcript_buf.trim().to_string();
    }
    if !last_user_utterance.trim().is_empty() {
        return last_user_utterance.trim().to_string();
    }
    for entry in engine.voice_bridge.recent_transcripts(6).into_iter().rev() {
        if entry.role == "user" && !entry.text.trim().is_empty() {
            return entry.text;
        }
    }
    String::new()
}

struct LiveDelegationCompletion {
    delegation_id: Option<String>,
    tool_name: String,
    ok: bool,
    summary: String,
    commentary: String,
}

async fn execute_live_session_delegation(
    engine: Arc<SkyGlideEngine>,
    delegation_id: Option<String>,
    prompt: String,
    session: String,
    voice_queue_ms: u64,
) -> LiveDelegationCompletion {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return LiveDelegationCompletion {
            delegation_id,
            tool_name: "skyglide_delegation".to_string(),
            ok: false,
            summary: "未识别到具体桌面操作指令".to_string(),
            commentary: "Could not determine the user's desktop request because no transcript or delegation prompt was provided. Briefly ask the user to repeat what they want done.".to_string(),
        };
    }

    match classify_live_delegation_intent(trimmed) {
        LiveDelegationIntent::ReadAgent => {
            match engine.read_orca_agent(AgentReadRequest::default()).await {
                Ok(res) => {
                    let reply_excerpt = res
                        .latest_assistant_message
                        .as_deref()
                        .map(|m| clip_live_commentary(m, 900))
                        .unwrap_or_else(|| "No assistant reply yet.".to_string());
                    let target = res
                        .title
                        .as_deref()
                        .or(res.workspace.as_deref())
                        .unwrap_or(&res.session_id);
                    LiveDelegationCompletion {
                        delegation_id,
                        tool_name: "skyglide_agent_read".to_string(),
                        ok: true,
                        summary: format!("Orca Agent ({})", res.state),
                        commentary: clip_live_commentary(
                            &format!(
                                "Orca Agent `{target}` state is `{}`. Latest update: {reply_excerpt}",
                                res.state
                            ),
                            MAX_LIVE_COMMENTARY_CHARS,
                        ),
                    }
                }
                Err(err) => LiveDelegationCompletion {
                    delegation_id,
                    tool_name: "skyglide_agent_read".to_string(),
                    ok: false,
                    summary: format!("读取 Orca Agent 失败: {err}"),
                    commentary: clip_live_commentary(
                        &format!("Failed to read Orca Agent status: {err}"),
                        MAX_LIVE_COMMENTARY_CHARS,
                    ),
                },
            }
        }

        LiveDelegationIntent::HandoffToAgent { delivery } => {
            let req = AgentHandoffRequest {
                prompt: trimmed.to_string(),
                delivery: Some(delivery),
                attach_screen: true,
                include_ocr: true,
                focus: true,
                ..AgentHandoffRequest::default()
            };
            match engine.handoff_to_orca_agent(req).await {
                Ok(res) => {
                    let target = res
                        .chat_title
                        .as_deref()
                        .or(res.workspace.as_deref())
                        .unwrap_or(&res.agent);
                    LiveDelegationCompletion {
                        delegation_id,
                        tool_name: "skyglide_agent_handoff".to_string(),
                        ok: res.ok,
                        summary: format!("↗ 已转交 Orca Agent · {target}"),
                        commentary: clip_live_commentary(
                            &format!(
                                "Handed off task to Orca Agent `{}` ({target}, delivery={}, screenshot={}, ocr={}). {}",
                                res.agent,
                                res.delivery,
                                res.screenshot_attached,
                                res.ocr_attached,
                                res.summary
                            ),
                            MAX_LIVE_COMMENTARY_CHARS,
                        ),
                    }
                }
                Err(err) => LiveDelegationCompletion {
                    delegation_id,
                    tool_name: "skyglide_agent_handoff".to_string(),
                    ok: false,
                    summary: format!("转交 Orca Agent 失败: {err}"),
                    commentary: clip_live_commentary(
                        &format!("Failed to hand off to Orca Agent: {err}"),
                        MAX_LIVE_COMMENTARY_CHARS,
                    ),
                },
            }
        }

        LiveDelegationIntent::ObserveScreen => {
            let front_obs = engine
                .observe(ObserveParams {
                    selector: TargetSelector::default(),
                    ocr: true,
                    max_nodes: Some(60),
                    ..ObserveParams::default()
                })
                .await;

            let obs_res = match front_obs {
                Ok(obs) if !obs.app.name.eq_ignore_ascii_case("Orca") => Ok(obs),
                _ => {
                    engine
                        .observe(ObserveParams {
                            selector: TargetSelector {
                                app: Some("Screen".to_string()),
                                ..TargetSelector::default()
                            },
                            ocr: true,
                            max_nodes: Some(60),
                            ..ObserveParams::default()
                        })
                        .await
                }
            };

            match obs_res {
                Ok(obs) => {
                    let url_line = obs
                        .url
                        .as_deref()
                        .map(|u| format!(" URL: {u}."))
                        .unwrap_or_default();
                    let excerpt = clip_live_commentary(&obs.compact_text, 1_200);
                    LiveDelegationCompletion {
                        delegation_id,
                        tool_name: "skyglide_observe".to_string(),
                        ok: true,
                        summary: format!("已观察屏幕 · {}", obs.app.name),
                        commentary: clip_live_commentary(
                            &format!(
                                "Current screen observation: app `{}` window `{}`.{url_line} Visible content:\n{excerpt}",
                                obs.app.name, obs.window.title
                            ),
                            MAX_LIVE_COMMENTARY_CHARS,
                        ),
                    }
                }
                Err(err) => LiveDelegationCompletion {
                    delegation_id,
                    tool_name: "skyglide_observe".to_string(),
                    ok: false,
                    summary: format!("观察屏幕失败: {err}"),
                    commentary: clip_live_commentary(
                        &format!("Could not observe the screen: {err}"),
                        MAX_LIVE_COMMENTARY_CHARS,
                    ),
                },
            }
        }

        LiveDelegationIntent::DesktopTask => {
            // Active Voice Mode uses `safety.default_mode` (foreground `drive` with Frosted Liquid Glass
            // pointer & Skydive window glow, or `preview` in tests) and NEVER sets `allow_risky: true`.
            match engine
                .run_task(TaskParams {
                    selector: TargetSelector::default(),
                    goal: trimmed.to_string(),
                    voice_queue_ms,
                    session: Some(session),
                    mode: None,
                    allow_risky: false,
                    ..TaskParams::default()
                })
                .await
            {
                Ok(res) => {
                    let blocked_or_failed = !matches!(res.status.as_str(), "ok" | "preview");
                    let detail = if blocked_or_failed && res.status != "draft" {
                        res.reason.as_deref()
                    } else {
                        res.summary.as_deref().or(res.reason.as_deref())
                    }
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&res.status);
                    let stage = if res.status == "ok" {
                        res.telemetry.completion.as_deref().unwrap_or(&res.status)
                    } else {
                        &res.status
                    };
                    let detail = match stage {
                        "filled" => "已回读评论框，文字已填入，尚未发送",
                        "draft" => detail,
                        "sent-unverified" => "提交结果待确认，请勿重复发送",
                        _ => detail,
                    };
                    let summary = format!("SkyGlide ({stage}): {detail}");
                    let commentary = clip_live_commentary(
                        &format!(
                            "Desktop action completed with status `{}` for request `{trimmed}`: {detail} ({} steps).",
                            stage,
                            res.steps.len()
                        ),
                        MAX_LIVE_COMMENTARY_CHARS,
                    );
                    LiveDelegationCompletion {
                        delegation_id,
                        tool_name: "skyglide_task".to_string(),
                        ok: !blocked_or_failed,
                        summary,
                        commentary,
                    }
                }
                Err(err) => LiveDelegationCompletion {
                    delegation_id,
                    tool_name: "skyglide_task".to_string(),
                    ok: false,
                    summary: format!("桌面操作失败: {err}"),
                    commentary: clip_live_commentary(
                        &format!("Desktop action failed for `{trimmed}`: {err}"),
                        MAX_LIVE_COMMENTARY_CHARS,
                    ),
                },
            }
        }
    }
}

/// Tracks silent (`peak < 96`) vs audible (`peak >= 96`) PCM16 output frames
/// emitted by full-duplex live sessions (e.g. `gpt-live-1.1`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LiveOutputAudioTracker {
    pub audible_out_frames: u64,
    pub silent_out_frames: u64,
    pub first_audible_out_peak: Option<u16>,
}

impl LiveOutputAudioTracker {
    /// Inspects a decoded PCM16 LE frame and updates counters.
    /// Returns `Some((peak_pcm16, silent_prefix_frames))` ONCE when the very first
    /// audible output frame is observed in the session.
    pub fn observe_pcm16_le(&mut self, bytes: &[u8]) -> Option<(u16, u64)> {
        let (is_audible, peak) = classify_pcm16_le_audible(bytes);
        if is_audible {
            self.audible_out_frames += 1;
            if self.first_audible_out_peak.is_none() {
                self.first_audible_out_peak = Some(peak);
                return Some((peak, self.silent_out_frames));
            }
        } else {
            self.silent_out_frames += 1;
        }
        None
    }
}

#[derive(Default)]
struct VoiceTurns {
    previous: String,
    last_intent: String,
    last_at: Option<std::time::Instant>,
    ids: std::collections::HashSet<String>,
}
impl VoiceTurns {
    fn next(&mut self, id: Option<&str>, text: &str) -> Option<String> {
        if let Some(id) = id
            && !self.ids.insert(id.to_owned())
        {
            return None;
        }
        let text = text.trim();
        let fresh = text
            .strip_prefix(&self.previous)
            .filter(|v| !v.is_empty())
            .unwrap_or(text)
            .trim_start_matches([' ', '，', ',', '。', '?', '？']);
        let intent = if self.last_intent.contains("首评")
            && matches!(fresh, "写上去" | "直接写上去" | "直接填入")
        {
            "填入首评草稿"
        } else {
            fresh
        };
        self.previous = text.to_owned();
        if intent.is_empty()
            || (intent == self.last_intent
                && self
                    .last_at
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)))
        {
            return None;
        }
        self.last_at = Some(std::time::Instant::now());
        self.last_intent = intent.to_owned();
        Some(intent.to_owned())
    }
}
struct LiveSessionsBridgeState {
    lane: String,
    turns: VoiceTurns,
    previous_turn: Option<tokio::sync::oneshot::Receiver<()>>,
    owner: std::sync::Weak<SkyGlideEngine>,
    epoch: u64,
    muted: bool,
    barge_in_count: u64,
    assistant_transcript_buf: String,
    user_transcript_buf: String,
    last_user_utterance: String,
    active_delegation_handles: Vec<tokio::task::JoinHandle<()>>,
    unknown_events: UnknownEventTracker,
    upstream_closed: bool,
    output_audio_stats: LiveOutputAudioTracker,
    transcript_events: u64,
    delegation_events: u64,
}

impl Drop for LiveSessionsBridgeState {
    fn drop(&mut self) {
        if let Some(engine) = self.owner.upgrade()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let lane = self.lane.clone();
            runtime.spawn(async move {
                engine.release_voice_session(&lane).await;
            });
        }
        for handle in self.active_delegation_handles.drain(..) {
            handle.abort();
        }
    }
}

enum LiveSessionEventAction {
    Continue,
    BreakClean,
}

#[allow(clippy::too_many_arguments)]
async fn handle_live_sessions_upstream_event<S>(
    engine: &Arc<SkyGlideEngine>,
    cfg: &RealtimeSessionConfig,
    client_ws: &mut WebSocket,
    up_sink: &mut S,
    delegation_tx: &mpsc::UnboundedSender<(u64, LiveDelegationCompletion)>,
    state: &mut LiveSessionsBridgeState,
    ev: &Value,
) -> LiveSessionEventAction
where
    S: SinkExt<TungMessage, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
    match ev_type {
        "session.started" | "session.created" | "session.updated" => {}

        "session.output_audio.delta"
        | "output_audio.delta"
        | "response.output_audio.delta"
        | "response.audio.delta"
        | "audio-delta" => {
            if cfg.audio_output
                && let Some(raw_b64) = ev
                    .get("delta")
                    .or_else(|| ev.get("audio"))
                    .or_else(|| ev.get("data"))
                    .and_then(Value::as_str)
                && !raw_b64.is_empty()
                && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw_b64)
                && !bytes.is_empty()
            {
                if let Some((peak_pcm16, silent_prefix_frames)) =
                    state.output_audio_stats.observe_pcm16_le(&bytes)
                {
                    tracing::info!(
                        provider = cfg.provider.as_str(),
                        model = %cfg.model,
                        peak_pcm16,
                        silent_prefix_frames,
                        bytes = bytes.len(),
                        sample_rate = cfg.sample_rate_out,
                        "first audible output audio frame"
                    );
                }
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AudioDelta {
                        pcm16_base64: raw_b64.to_string(),
                        sample_rate: cfg.sample_rate_out,
                    },
                )
                .await;
            }
        }

        "session.output_audio.done"
        | "output_audio.done"
        | "response.output_audio.done"
        | "response.done" => {
            let pending_text = state.assistant_transcript_buf.trim().to_string();
            state.assistant_transcript_buf.clear();
            if !pending_text.is_empty() {
                engine
                    .voice_bridge
                    .record_transcript("assistant", &pending_text, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: pending_text.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some(if state.muted { "muted" } else { "listening" }.to_string()),
                        None,
                        Some(pending_text),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
            state.active_delegation_handles.retain(|h| !h.is_finished());
            if state.active_delegation_handles.is_empty() {
                let next_phase = if state.muted { "muted" } else { "listening" };
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: next_phase.to_string(),
                    },
                )
                .await;
            }
        }

        "session.output_audio.interrupted" | "output_audio.interrupted" => {
            state.assistant_transcript_buf.clear();
            let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
            let next_phase = if state.muted { "muted" } else { "listening" };
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::Phase {
                    phase: next_phase.to_string(),
                },
            )
            .await;
            let _ = engine
                .update_voice_session_state(
                    true,
                    Some(next_phase.to_string()),
                    None,
                    None,
                    Some(cfg.preset_label.clone()),
                    Some(state.barge_in_count),
                )
                .await;
        }

        "session.input_audio.speech_started"
        | "session.user_speech_started"
        | "input_audio.speech_started"
        | "input_audio_buffer.speech_started" => {
            state.assistant_transcript_buf.clear();
            state.user_transcript_buf.clear();
            let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
            if !state.muted {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: "speaking".to_string(),
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        None,
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.input_audio.speech_stopped"
        | "session.user_speech_stopped"
        | "input_audio.speech_stopped"
        | "input_audio_buffer.speech_stopped" => {
            if !state.muted {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Phase {
                        phase: "thinking".to_string(),
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("thinking".to_string()),
                        None,
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.input_transcript.delta"
        | "input_transcript.delta"
        | "conversation.item.input_audio_transcription.delta" => {
            state.transcript_events += 1;
            if let Some(delta) = ev
                .get("delta")
                .or_else(|| ev.get("text"))
                .and_then(Value::as_str)
                && !delta.is_empty()
            {
                state.user_transcript_buf.push_str(delta);
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::UserTranscript {
                        text: state.user_transcript_buf.clone(),
                        is_final: false,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        Some(state.user_transcript_buf.clone()),
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.input_transcript.done"
        | "input_transcript.done"
        | "conversation.item.input_audio_transcription.completed" => {
            state.transcript_events += 1;
            let transcript = ev
                .get("transcript")
                .or_else(|| ev.get("text"))
                .or_else(|| ev.get("delta"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| state.user_transcript_buf.trim().to_string());
            state.user_transcript_buf.clear();
            if !transcript.is_empty() {
                state.last_user_utterance = transcript.clone();
                engine
                    .voice_bridge
                    .record_transcript("user", &transcript, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::UserTranscript {
                        text: transcript.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("thinking".to_string()),
                        None,
                        Some(transcript),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.output_transcript.delta"
        | "output_transcript.delta"
        | "response.output_audio_transcript.delta"
        | "response.audio_transcript.delta" => {
            state.transcript_events += 1;
            if let Some(delta) = ev
                .get("delta")
                .or_else(|| ev.get("text"))
                .and_then(Value::as_str)
                && !delta.is_empty()
            {
                state.assistant_transcript_buf.push_str(delta);
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: state.assistant_transcript_buf.clone(),
                        is_final: false,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some("speaking".to_string()),
                        Some(state.assistant_transcript_buf.clone()),
                        None,
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.output_transcript.done"
        | "output_transcript.done"
        | "response.output_audio_transcript.done"
        | "response.audio_transcript.done" => {
            state.transcript_events += 1;
            let final_text = ev
                .get("transcript")
                .or_else(|| ev.get("text"))
                .or_else(|| ev.get("delta"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| state.assistant_transcript_buf.trim().to_string());
            state.assistant_transcript_buf.clear();
            if !final_text.is_empty() {
                engine
                    .voice_bridge
                    .record_transcript("assistant", &final_text, "cloud_realtime");
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::AssistantTranscript {
                        text: final_text.clone(),
                        is_final: true,
                    },
                )
                .await;
                let _ = engine
                    .update_voice_session_state(
                        true,
                        Some(if state.muted { "muted" } else { "listening" }.to_string()),
                        None,
                        Some(final_text),
                        Some(cfg.preset_label.clone()),
                        Some(state.barge_in_count),
                    )
                    .await;
            }
        }

        "session.delegation.created" | "delegation.created" => {
            state.delegation_events += 1;
            let delegation_id = extract_delegation_id(ev);
            let prompt = extract_delegation_prompt(
                ev,
                &state.user_transcript_buf,
                &state.last_user_utterance,
                engine,
            );
            let Some(prompt) = state.turns.next(delegation_id.as_deref(), &prompt) else {
                return LiveSessionEventAction::Continue;
            };
            state.active_delegation_handles.retain(|h| !h.is_finished());
            // A correction replaces pending work. Dependent follow-ups keep FIFO order.
            if [
                "改为", "改成", "取消", "停下", "不要", "停止", "instead ", "cancel", "stop",
            ]
            .iter()
            .any(|prefix| prompt.starts_with(prefix))
            {
                state.epoch += 1;
                for h in state.active_delegation_handles.drain(..) {
                    h.abort();
                }
                engine
                    .stop_scoped(Some(&state.lane), false, "voice correction")
                    .await;
                if !prompt.starts_with("改") && !prompt.starts_with("instead ") {
                    return LiveSessionEventAction::Continue;
                }
            }
            let running_summary = "正在处理您的桌面操作请求...";
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::Phase {
                    phase: "executing".to_string(),
                },
            )
            .await;
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::ToolStatus {
                    tool: "skyglide_delegation".to_string(),
                    summary: running_summary.to_string(),
                    status: "running".to_string(),
                },
            )
            .await;
            let _ = engine
                .update_voice_session_state(
                    true,
                    Some("executing".to_string()),
                    Some(running_summary.to_string()),
                    None,
                    Some(cfg.preset_label.clone()),
                    Some(state.barge_in_count),
                )
                .await;

            let thinking_ev =
                build_openai_live_thinking_append(delegation_id.as_deref(), running_summary);
            let _ = up_sink
                .send(TungMessage::Text(thinking_ev.to_string().into()))
                .await;

            let eng_clone = Arc::clone(engine);
            let tx_clone = delegation_tx.clone();
            let lane = state.lane.clone();
            // Assign predecessor synchronously. Task polling order is not FIFO.
            let (finished, next) = tokio::sync::oneshot::channel();
            let queued_at = std::time::Instant::now();
            let previous = state.previous_turn.replace(next);
            let epoch = state.epoch;
            let handle = tokio::spawn(async move {
                if let Some(wait) = previous {
                    let _ = wait.await;
                }

                let done = execute_live_session_delegation(
                    eng_clone,
                    delegation_id,
                    prompt,
                    lane,
                    queued_at.elapsed().as_millis() as u64,
                )
                .await;
                let _ = tx_clone.send((epoch, done));
                let _ = finished.send(());
            });
            state.active_delegation_handles.push(handle);
        }

        "session.closed" | "session.ended" => {
            state.upstream_closed = true;
            let usage_seconds = ev
                .get("usage")
                .and_then(|u| {
                    u.get("seconds")
                        .or_else(|| u.get("total_seconds"))
                        .or_else(|| u.get("audio_seconds"))
                })
                .and_then(Value::as_f64);
            let reason = ev
                .get("reason")
                .or_else(|| ev.get("message"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            tracing::info!(
                provider = cfg.provider.as_str(),
                model = %cfg.model,
                usage_seconds = ?usage_seconds,
                reason = ?reason,
                "OpenAI Live session closed by upstream"
            );
            if let Some(reason_msg) = reason
                && !matches!(
                    reason_msg.to_ascii_lowercase().as_str(),
                    "client_closed" | "normal" | "closed"
                )
            {
                let _ = send_client_msg(
                    client_ws,
                    &ServerBridgeMessage::Error {
                        message: reason_msg.to_string(),
                        recoverable: false,
                    },
                )
                .await;
            }
            return LiveSessionEventAction::BreakClean;
        }

        "error" | "session.error" => {
            let msg = extract_upstream_error_message(ev);
            let recoverable = !is_fatal_upstream_error(ev, &msg);
            tracing::warn!(
                provider = cfg.provider.as_str(),
                model = %cfg.model,
                recoverable,
                error = %msg,
                "OpenAI Live Sessions upstream emitted error event"
            );
            let _ = send_client_msg(
                client_ws,
                &ServerBridgeMessage::Error {
                    message: msg,
                    recoverable,
                },
            )
            .await;
        }

        other => {
            log_unrecognized_upstream_event(
                &mut state.unknown_events,
                WireDialect::OpenAiLiveSessions.as_str(),
                cfg,
                other,
                ev,
            );
        }
    }
    LiveSessionEventAction::Continue
}

async fn run_openai_live_sessions_bridge(
    engine: Arc<SkyGlideEngine>,
    cfg: &RealtimeSessionConfig,
    client_ws: &mut WebSocket,
) -> Result<(), String> {
    let req = build_upstream_request(cfg)?;
    let (upstream_ws, _resp) = connect_async(req).await.map_err(|e| {
        format!(
            "failed connecting to {} Live Sessions API: {e}",
            cfg.preset_label
        )
    })?;

    let (mut up_sink, mut up_stream) = upstream_ws.split();

    let start_ev = build_openai_live_session_start(cfg);
    up_sink
        .send(TungMessage::Text(start_ev.to_string().into()))
        .await
        .map_err(|e| format!("failed sending session.start: {e}"))?;

    tracing::info!(
        provider = cfg.provider.as_str(),
        model = %cfg.model,
        wire_dialect = WireDialect::OpenAiLiveSessions.as_str(),
        "sent session.start; awaiting session.started"
    );

    let start_deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs(LIVE_SESSIONS_START_TIMEOUT_SECS);
    let mut pre_start_audio: VecDeque<String> = VecDeque::new();
    let mut early_events: Vec<Value> = Vec::new();
    let mut handshake_unknowns = UnknownEventTracker::default();
    let mut muted = false;

    loop {
        let remaining = start_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            let close_ev = build_openai_live_session_close();
            let _ = up_sink
                .send(TungMessage::Text(close_ev.to_string().into()))
                .await;
            let _ = up_sink.close().await;
            return Err(format!(
                "Timed out waiting for OpenAI Live session.started ({LIVE_SESSIONS_START_TIMEOUT_SECS}s)"
            ));
        }

        tokio::select! {
            _ = tokio::time::sleep(remaining) => {
                let close_ev = build_openai_live_session_close();
                let _ = up_sink
                    .send(TungMessage::Text(close_ev.to_string().into()))
                    .await;
                let _ = up_sink.close().await;
                return Err(format!(
                    "Timed out waiting for OpenAI Live session.started ({LIVE_SESSIONS_START_TIMEOUT_SECS}s)"
                ));
            }
            client_frame = client_ws.recv() => {
                let Some(frame_res) = client_frame else {
                    let close_ev = build_openai_live_session_close();
                    let _ = up_sink.send(TungMessage::Text(close_ev.to_string().into())).await;
                    let _ = up_sink.close().await;
                    return Ok(());
                };
                let Ok(frame) = frame_res else {
                    let close_ev = build_openai_live_session_close();
                    let _ = up_sink.send(TungMessage::Text(close_ev.to_string().into())).await;
                    let _ = up_sink.close().await;
                    return Ok(());
                };
                match frame {
                    AxumWsMessage::Binary(pcm_bytes) => {
                        if !muted && !pcm_bytes.is_empty() && pcm16_le_peak(&pcm_bytes) > 0 {
                            if pre_start_audio.len() >= MAX_LIVE_PRE_START_AUDIO_CHUNKS {
                                pre_start_audio.pop_front();
                            }
                            pre_start_audio.push_back(
                                base64::engine::general_purpose::STANDARD.encode(&pcm_bytes),
                            );
                        }
                    }
                    AxumWsMessage::Text(text) => {
                        if let Ok(cmd) = serde_json::from_str::<ClientBridgeMessage>(&text) {
                            match cmd {
                                ClientBridgeMessage::AudioChunk { pcm16_base64, .. } => {
                                    if !muted && !pcm16_base64.is_empty() {
                                        if pre_start_audio.len() >= MAX_LIVE_PRE_START_AUDIO_CHUNKS {
                                            pre_start_audio.pop_front();
                                        }
                                        pre_start_audio.push_back(pcm16_base64);
                                    }
                                }
                                ClientBridgeMessage::Mute { muted: next_muted } => {
                                    muted = next_muted;
                                }
                                ClientBridgeMessage::Close => {
                                    let close_ev = build_openai_live_session_close();
                                    let _ = up_sink.send(TungMessage::Text(close_ev.to_string().into())).await;
                                    let _ = up_sink.close().await;
                                    return Ok(());
                                }
                                _ => {}
                            }
                        }
                    }
                    AxumWsMessage::Close(_) => {
                        let close_ev = build_openai_live_session_close();
                        let _ = up_sink.send(TungMessage::Text(close_ev.to_string().into())).await;
                        let _ = up_sink.close().await;
                        return Ok(());
                    }
                    AxumWsMessage::Ping(p) => {
                        let _ = client_ws.send(AxumWsMessage::Pong(p)).await;
                    }
                    AxumWsMessage::Pong(_) => {}
                }
            }
            upstream_frame = up_stream.next() => {
                let Some(frame_res) = upstream_frame else {
                    return Err(format!(
                        "{} Live Sessions stream closed before session.started",
                        cfg.preset_label
                    ));
                };
                let frame = match frame_res {
                    Ok(f) => f,
                    Err(e) => return Err(format!("OpenAI Live Sessions handshake error: {e}")),
                };
                let raw_text = match frame {
                    TungMessage::Text(t) => t.to_string(),
                    TungMessage::Binary(b) => match String::from_utf8(b.to_vec()) {
                        Ok(s) => s,
                        Err(_) => continue,
                    },
                    TungMessage::Ping(p) => {
                        let _ = up_sink.send(TungMessage::Pong(p)).await;
                        continue;
                    }
                    TungMessage::Close(_) => {
                        return Err(format!(
                            "{} Live Sessions connection closed before session.started",
                            cfg.preset_label
                        ));
                    }
                    _ => continue,
                };
                let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                    continue;
                };
                let ev_type = ev.get("type").and_then(Value::as_str).unwrap_or("");
                match ev_type {
                    "session.started" => {
                        let session_id = ev
                            .get("session")
                            .and_then(|s| s.get("id"))
                            .or_else(|| ev.get("session_id"))
                            .and_then(Value::as_str);
                        tracing::info!(
                            provider = cfg.provider.as_str(),
                            model = %cfg.model,
                            upstream_session_id = ?session_id,
                            "OpenAI Live session.started received"
                        );
                        break;
                    }
                    "error" | "session.error" => {
                        let msg = extract_upstream_error_message(&ev);
                        return Err(msg);
                    }
                    "session.closed" | "session.ended" => {
                        let reason = ev
                            .get("reason")
                            .or_else(|| ev.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("closed before session.started");
                        return Err(format!("OpenAI Live session closed: {reason}"));
                    }
                    "session.output_audio.delta"
                    | "output_audio.delta"
                    | "response.output_audio.delta"
                    | "session.output_transcript.delta"
                    | "session.input_transcript.delta"
                    | "session.delegation.created" => {
                        early_events.push(ev);
                        break;
                    }
                    other => {
                        log_unrecognized_upstream_event(
                            &mut handshake_unknowns,
                            WireDialect::OpenAiLiveSessions.as_str(),
                            cfg,
                            other,
                            &ev,
                        );
                    }
                }
            }
        }
    }

    send_client_msg(
        client_ws,
        &ServerBridgeMessage::SessionReady {
            provider: cfg.provider.as_str().to_string(),
            model: cfg.model.clone(),
            voice: cfg.voice.clone(),
            sample_rate_in: cfg.sample_rate_in,
            sample_rate_out: cfg.sample_rate_out,
            audio_output: cfg.audio_output,
            continuous_audio: true,
        },
    )
    .await?;

    let initial_phase = if muted { "muted" } else { "listening" };
    send_client_msg(
        client_ws,
        &ServerBridgeMessage::Phase {
            phase: initial_phase.to_string(),
        },
    )
    .await?;
    let _ = engine
        .update_voice_session_state(
            true,
            Some(initial_phase.to_string()),
            None,
            None,
            Some(cfg.preset_label.clone()),
            Some(0),
        )
        .await;

    let (delegation_tx, mut delegation_rx) =
        mpsc::unbounded_channel::<(u64, LiveDelegationCompletion)>();
    let (inject_tx, mut inject_rx) = mpsc::unbounded_channel::<RealtimeInjectCommand>();
    let _rt_guard = engine.voice_bridge.register_realtime(ActiveRealtimeHandle {
        session_id: format!("rt_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        provider: cfg.provider.as_str().to_string(),
        model: cfg.model.clone(),
        dialect: WireDialect::OpenAiLiveSessions.as_str().to_string(),
        connected_at_ms: now_ms(),
        cmd_tx: inject_tx,
    });

    let mut state = LiveSessionsBridgeState {
        lane: format!("voice-{}", uuid::Uuid::new_v4()),
        turns: VoiceTurns::default(),
        previous_turn: None,
        owner: Arc::downgrade(&engine),
        epoch: 0,
        muted,
        barge_in_count: 0,
        assistant_transcript_buf: String::new(),
        user_transcript_buf: String::new(),
        last_user_utterance: String::new(),
        active_delegation_handles: Vec::new(),
        unknown_events: handshake_unknowns,
        upstream_closed: false,
        output_audio_stats: LiveOutputAudioTracker::default(),
        transcript_events: 0,
        delegation_events: 0,
    };

    engine.warm_voice_session(&state.lane).await;
    let mut audio_frames_in: u64 = 0;
    let mut audio_bytes_in: u64 = 0;

    while let Some(b64) = pre_start_audio.pop_front() {
        let msg = build_wire_audio_append(WireDialect::OpenAiLiveSessions, &b64);
        if up_sink
            .send(TungMessage::Text(msg.to_string().into()))
            .await
            .is_err()
        {
            state.upstream_closed = true;
            break;
        }
        audio_frames_in += 1;
    }

    if !state.upstream_closed {
        for ev in &early_events {
            if matches!(
                handle_live_sessions_upstream_event(
                    &engine,
                    cfg,
                    client_ws,
                    &mut up_sink,
                    &delegation_tx,
                    &mut state,
                    ev,
                )
                .await,
                LiveSessionEventAction::BreakClean
            ) {
                break;
            }
        }
    }

    if !state.upstream_closed {
        loop {
            tokio::select! {
                client_frame = client_ws.recv() => {
                    let Some(frame_res) = client_frame else {
                        break;
                    };
                    let frame = match frame_res {
                        Ok(m) => m,
                        Err(_) => break,
                    };
                    match frame {
                        AxumWsMessage::Binary(pcm_bytes) => {
                            if !state.muted && !pcm_bytes.is_empty() {
                                audio_frames_in += 1;
                                audio_bytes_in += pcm_bytes.len() as u64;
                                let peak = pcm16_le_peak(&pcm_bytes);
                                if audio_frames_in == 1 {
                                    tracing::info!(
                                        bytes = pcm_bytes.len(),
                                        sample_rate = cfg.sample_rate_in,
                                        peak_pcm16 = peak,
                                        wire_dialect = WireDialect::OpenAiLiveSessions.as_str(),
                                        "live sessions bridge received first binary audio frame"
                                    );
                                } else if audio_frames_in.is_multiple_of(50) {
                                    tracing::debug!(
                                        frames = audio_frames_in,
                                        total_bytes = audio_bytes_in,
                                        last_bytes = pcm_bytes.len(),
                                        last_peak_pcm16 = peak,
                                        "live sessions bridge audio frame heartbeat"
                                    );
                                }
                                let b64 = base64::engine::general_purpose::STANDARD.encode(&pcm_bytes);
                                let msg = build_wire_audio_append(WireDialect::OpenAiLiveSessions, &b64);
                                if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                    state.upstream_closed = true;
                                    break;
                                }
                            }
                        }
                        AxumWsMessage::Text(text) => {
                            let Ok(cmd) = serde_json::from_str::<ClientBridgeMessage>(&text) else {
                                continue;
                            };
                            match cmd {
                                ClientBridgeMessage::AudioChunk { pcm16_base64, sample_rate } => {
                                    if !state.muted && !pcm16_base64.is_empty() {
                                        audio_frames_in += 1;
                                        let approx_bytes = (pcm16_base64.len() * 3) / 4;
                                        audio_bytes_in += approx_bytes as u64;
                                        if audio_frames_in == 1 {
                                            let decoded = base64::engine::general_purpose::STANDARD
                                                .decode(&pcm16_base64)
                                                .unwrap_or_default();
                                            tracing::info!(
                                                bytes = decoded.len(),
                                                sample_rate = sample_rate.unwrap_or(cfg.sample_rate_in),
                                                peak_pcm16 = pcm16_le_peak(&decoded),
                                                wire_dialect = WireDialect::OpenAiLiveSessions.as_str(),
                                                "live sessions bridge received first JSON audio_chunk frame"
                                            );
                                        }
                                        let msg = build_wire_audio_append(
                                            WireDialect::OpenAiLiveSessions,
                                            &pcm16_base64,
                                        );
                                        if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                            state.upstream_closed = true;
                                            break;
                                        }
                                    }
                                }
                                ClientBridgeMessage::TextInput { text: input_text } => {
                                    let trimmed = input_text.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    state.last_user_utterance = trimmed.to_string();
                                    engine
                                        .voice_bridge
                                        .record_transcript("user", trimmed, "cloud_realtime");
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::UserTranscript {
                                            text: trimmed.to_string(),
                                            is_final: true,
                                        },
                                    )
                                    .await;
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: "thinking".to_string(),
                                        },
                                    )
                                    .await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some("thinking".to_string()),
                                            None,
                                            Some(trimmed.to_string()),
                                            Some(cfg.preset_label.clone()),
                                            Some(state.barge_in_count),
                                        )
                                        .await;

                                    let mut send_failed = false;
                                    for msg in build_wire_text_input_events(
                                        WireDialect::OpenAiLiveSessions,
                                        trimmed,
                                    ) {
                                        if up_sink.send(TungMessage::Text(msg.to_string().into())).await.is_err() {
                                            send_failed = true;
                                            break;
                                        }
                                    }
                                    if send_failed {
                                        state.upstream_closed = true;
                                        break;
                                    }
                                }
                                ClientBridgeMessage::BargeIn => {
                                    state.barge_in_count += 1;
                                    state.epoch+=1;
                                    for h in state.active_delegation_handles.drain(..) {h.abort();}
                                    engine.stop_scoped(Some(&state.lane),false,"realtime voice barge-in").await;
                                    let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                    let next_phase = if state.muted { "muted" } else { "listening" };
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: next_phase.to_string(),
                                        },
                                    )
                                    .await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some(next_phase.to_string()),
                                            None,
                                            None,
                                            Some(cfg.preset_label.clone()),
                                            Some(state.barge_in_count),
                                        )
                                        .await;
                                }
                                ClientBridgeMessage::Mute { muted: next_muted } => {
                                    state.muted = next_muted;
                                    if state.muted {
                                        let _ = send_client_msg(client_ws, &ServerBridgeMessage::AudioClear).await;
                                    }
                                    let next_phase = if state.muted { "muted" } else { "listening" };
                                    let _ = send_client_msg(
                                        client_ws,
                                        &ServerBridgeMessage::Phase {
                                            phase: next_phase.to_string(),
                                        },
                                    )
                                    .await;
                                    let _ = engine
                                        .update_voice_session_state(
                                            true,
                                            Some(next_phase.to_string()),
                                            None,
                                            None,
                                            Some(cfg.preset_label.clone()),
                                            Some(state.barge_in_count),
                                        )
                                        .await;
                                }
                                ClientBridgeMessage::Close => {
                                    break;
                                }
                            }
                        }
                        AxumWsMessage::Close(_) => break,
                        AxumWsMessage::Ping(p) => {
                            let _ = client_ws.send(AxumWsMessage::Pong(p)).await;
                        }
                        AxumWsMessage::Pong(_) => {}
                    }
                }

                upstream_frame = up_stream.next() => {
                    let Some(frame_res) = upstream_frame else {
                        state.upstream_closed = true;
                        break;
                    };
                    let frame = match frame_res {
                        Ok(f) => f,
                        Err(e) => {
                            state.upstream_closed = true;
                            for h in state.active_delegation_handles.drain(..) {
                                h.abort();
                            }
                            return Err(format!("OpenAI Live Sessions upstream error: {e}"));
                        }
                    };
                    let raw_text = match frame {
                        TungMessage::Text(t) => t.to_string(),
                        TungMessage::Binary(b) => match String::from_utf8(b.to_vec()) {
                            Ok(s) => s,
                            Err(_) => continue,
                        },
                        TungMessage::Ping(p) => {
                            let _ = up_sink.send(TungMessage::Pong(p)).await;
                            continue;
                        }
                        TungMessage::Close(_) => {
                            state.upstream_closed = true;
                            break;
                        }
                        _ => continue,
                    };
                    let Ok(ev) = serde_json::from_str::<Value>(&raw_text) else {
                        continue;
                    };
                    if matches!(
                        handle_live_sessions_upstream_event(
                            &engine,
                            cfg,
                            client_ws,
                            &mut up_sink,
                            &delegation_tx,
                            &mut state,
                            &ev,
                        )
                        .await,
                        LiveSessionEventAction::BreakClean
                    ) {
                        break;
                    }
                }

                Some((epoch,done)) = delegation_rx.recv() => {
                    if epoch!=state.epoch{continue}
                    state.active_delegation_handles.retain(|h| !h.is_finished());
                    let _ = send_client_msg(
                        client_ws,
                        &ServerBridgeMessage::ToolStatus {
                            tool: done.tool_name,
                            summary: done.summary,
                            status: if done.ok { "ok".to_string() } else { "error".to_string() },
                        },
                    )
                    .await;
                    let comm_ev = build_openai_live_commentary_append(
                        done.delegation_id.as_deref(),
                        &done.commentary,
                    );
                    if up_sink.send(TungMessage::Text(comm_ev.to_string().into())).await.is_err() {
                        state.upstream_closed = true;
                        break;
                    }
                    if state.active_delegation_handles.is_empty() {
                        let next_phase = if state.muted { "muted" } else { "listening" };
                        let _ = send_client_msg(
                            client_ws,
                            &ServerBridgeMessage::Phase {
                                phase: next_phase.to_string(),
                            },
                        )
                        .await;
                    }
                }

                Some(cmd) = inject_rx.recv() => {
                    let _ = send_client_msg(
                        client_ws,
                        &ServerBridgeMessage::AgentVoiceSay {
                            text: cmd.text.clone(),
                            speak: cmd.speak,
                        },
                    )
                    .await;
                    let mut send_failed = false;
                    for ev in build_wire_agent_inject_events(
                        WireDialect::OpenAiLiveSessions,
                        &cfg.model,
                        &cmd.text,
                        cmd.speak,
                    ) {
                        if up_sink.send(TungMessage::Text(ev.to_string().into())).await.is_err() {
                            send_failed = true;
                            break;
                        }
                    }
                    if send_failed {
                        state.upstream_closed = true;
                        break;
                    }
                }
            }
        }
    }

    for h in state.active_delegation_handles.drain(..) {
        h.abort();
    }
    engine.release_voice_session(&state.lane).await;
    state.owner = std::sync::Weak::new();
    tracing::info!(
        provider = cfg.provider.as_str(),
        model = %cfg.model,
        in_audio_frames = audio_frames_in,
        audible_out_frames = state.output_audio_stats.audible_out_frames,
        silent_out_frames = state.output_audio_stats.silent_out_frames,
        first_audible_out_peak = ?state.output_audio_stats.first_audible_out_peak,
        transcript_events = state.transcript_events,
        delegation_events = state.delegation_events,
        barge_in_count = state.barge_in_count,
        "OpenAI Live session closed summary"
    );
    if !state.upstream_closed {
        let close_ev = build_openai_live_session_close();
        let _ = up_sink
            .send(TungMessage::Text(close_ev.to_string().into()))
            .await;
    }
    let _ = up_sink.close().await;
    Ok(())
}

/// Classifies a PCM16 little-endian audio frame as audible (`peak >= 96`) vs silent (`peak < 96`)
/// and returns `(is_audible, peak_abs_pcm16)`.
pub fn classify_pcm16_le_audible(bytes: &[u8]) -> (bool, u16) {
    let peak = pcm16_le_peak(bytes);
    (peak >= AUDIBLE_PCM16_PEAK_THRESHOLD, peak)
}

fn pcm16_le_peak(bytes: &[u8]) -> u16 {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| i16::from_le_bytes(*chunk).unsigned_abs())
        .max()
        .unwrap_or(0)
}

fn parse_pcm_mime_rate(mime: &str) -> Option<u32> {
    for part in mime.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = trimmed.strip_prefix("rate=")
            && let Ok(rate) = rest.trim().parse::<u32>()
            && (8_000..=48_000).contains(&rate)
        {
            return Some(rate);
        }
    }
    None
}

#[cfg(test)]
mod voice_turn_tests {
    use super::VoiceTurns;
    #[test]
    fn cumulative_turns_and_duplicate_delegations() {
        let mut turns = VoiceTurns::default();
        assert_eq!(
            turns.next(Some("a"), "打开首个视频").as_deref(),
            Some("打开首个视频")
        );
        assert_eq!(
            turns.next(Some("b"), "打开首个视频打开评论区").as_deref(),
            Some("打开评论区")
        );
        assert_eq!(turns.next(Some("b"), "重复"), None);
        assert_eq!(turns.next(Some("c"), "打开评论区"), None);
    }
}
