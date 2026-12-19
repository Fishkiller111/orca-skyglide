use crate::engine::executor::{VoiceSessionState, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, RwLock};
use tokio::sync::{Notify, mpsc};

pub const MAX_VOICE_TRANSCRIPTS: usize = 24;
pub const DEFAULT_VOICE_TRANSCRIPTS_LIMIT: usize = 10;
pub const MAX_VOICE_TRANSCRIPT_CHARS: usize = 1_200;
pub const MAX_VOICE_SAY_CHARS: usize = 2_000;
pub const DEFAULT_VOICE_START_WAIT_MS: u64 = 4_500;
pub const DEFAULT_VOICE_SAY_WAIT_MS: u64 = 4_000;
pub const MAX_VOICE_WAIT_MS: u64 = 15_000;

fn default_true() -> bool {
    true
}

fn default_voice_start_wait_ms() -> u64 {
    DEFAULT_VOICE_START_WAIT_MS
}

fn default_voice_say_wait_ms() -> u64 {
    DEFAULT_VOICE_SAY_WAIT_MS
}

pub fn clip_voice_text(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    if max_chars == 0 || trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTranscriptEntry {
    pub ts_ms: u64,
    pub role: String,
    pub text: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeInjectCommand {
    pub text: String,
    pub speak: bool,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct ActiveRealtimeHandle {
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub dialect: String,
    pub connected_at_ms: u64,
    pub cmd_tx: mpsc::UnboundedSender<RealtimeInjectCommand>,
}

#[derive(Debug, Clone, Default)]
pub struct ActiveRealtimeMetadata {
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub dialect: String,
    pub connected_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatusPayload {
    pub ok: bool,
    pub island_open: bool,
    pub open: bool,
    pub phase: String,
    pub voice_engine: String,
    pub realtime_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_dialect: Option<String>,
    pub voice_session: VoiceSessionState,
    pub recent_transcripts: Vec<VoiceTranscriptEntry>,
    pub transcript_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStartRequest {
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default, alias = "text")]
    pub say: Option<String>,
    #[serde(default = "default_true")]
    pub speak: bool,
    #[serde(default = "default_voice_start_wait_ms", alias = "wait_ready_ms")]
    pub wait_ready_ms: u64,
}

impl Default for VoiceStartRequest {
    fn default() -> Self {
        Self {
            context: None,
            say: None,
            speak: true,
            wait_ready_ms: DEFAULT_VOICE_START_WAIT_MS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStartResult {
    pub ok: bool,
    pub island_open: bool,
    pub realtime_connected: bool,
    pub delivered_via: String,
    pub spoken: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStopResult {
    pub ok: bool,
    pub island_open: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSayRequest {
    #[serde(alias = "say")]
    pub text: String,
    #[serde(default = "default_true")]
    pub speak: bool,
    #[serde(default, alias = "auto_open")]
    pub auto_open: bool,
    #[serde(default, alias = "fallback_tts")]
    pub fallback_tts: bool,
    #[serde(default = "default_voice_say_wait_ms", alias = "wait_ready_ms")]
    pub wait_ready_ms: u64,
}

impl VoiceSayRequest {
    pub fn simple(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            speak: true,
            auto_open: false,
            fallback_tts: false,
            wait_ready_ms: DEFAULT_VOICE_SAY_WAIT_MS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSayResult {
    pub ok: bool,
    pub voice_active: bool,
    pub island_open: bool,
    pub realtime_connected: bool,
    pub delivered_via: String,
    pub spoken: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
    pub text: String,
}

#[derive(Debug)]
struct VoiceBridgeInner {
    island_open: bool,
    voice_phase: String,
    active_realtime: Option<ActiveRealtimeHandle>,
    transcripts: VecDeque<VoiceTranscriptEntry>,
}

impl Default for VoiceBridgeInner {
    fn default() -> Self {
        Self {
            island_open: false,
            voice_phase: "closed".to_string(),
            active_realtime: None,
            transcripts: VecDeque::with_capacity(MAX_VOICE_TRANSCRIPTS),
        }
    }
}

/// Shared live voice bridge state coordinating the Floating Island, active Cloud Realtime WS,
/// bounded 24-entry voice transcript ring buffer, and `Notify`-driven readiness waits.
pub struct VoiceBridge {
    inner: RwLock<VoiceBridgeInner>,
    pub state_notify: Arc<Notify>,
}

impl Default for VoiceBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceBridge {
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(VoiceBridgeInner::default()),
            state_notify: Arc::new(Notify::new()),
        }
    }

    pub fn set_island_state(&self, open: bool, phase: Option<&str>) {
        if let Ok(mut guard) = self.inner.write() {
            guard.island_open = open;
            guard.voice_phase = phase
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| {
                    if open {
                        "listening".to_string()
                    } else {
                        "closed".to_string()
                    }
                });
        }
        self.state_notify.notify_waiters();
    }

    pub fn is_island_open(&self) -> bool {
        self.inner
            .read()
            .map(|g| g.island_open || g.active_realtime.is_some())
            .unwrap_or(false)
    }

    pub fn is_realtime_connected(&self) -> bool {
        self.inner
            .read()
            .map(|g| {
                g.active_realtime
                    .as_ref()
                    .is_some_and(|h| !h.cmd_tx.is_closed())
            })
            .unwrap_or(false)
    }

    pub fn active_realtime_metadata(&self) -> Option<ActiveRealtimeMetadata> {
        let guard = self.inner.read().ok()?;
        let h = guard.active_realtime.as_ref()?;
        if h.cmd_tx.is_closed() {
            return None;
        }
        Some(ActiveRealtimeMetadata {
            session_id: h.session_id.clone(),
            provider: h.provider.clone(),
            model: h.model.clone(),
            dialect: h.dialect.clone(),
            connected_at_ms: h.connected_at_ms,
        })
    }

    pub fn register_realtime(
        self: &Arc<Self>,
        handle: ActiveRealtimeHandle,
    ) -> RealtimeRegistrationGuard {
        let session_id = handle.session_id.clone();
        if let Ok(mut guard) = self.inner.write() {
            guard.island_open = true;
            if guard.voice_phase == "closed" || guard.voice_phase == "connecting" {
                guard.voice_phase = "listening".to_string();
            }
            guard.active_realtime = Some(handle);
        }
        self.state_notify.notify_waiters();
        RealtimeRegistrationGuard {
            bridge: Arc::clone(self),
            session_id,
        }
    }

    pub fn unregister_realtime(&self, session_id: &str) {
        if let Ok(mut guard) = self.inner.write()
            && guard
                .active_realtime
                .as_ref()
                .is_some_and(|h| h.session_id == session_id)
        {
            guard.active_realtime = None;
        }
        self.state_notify.notify_waiters();
    }

    pub fn inject_realtime(&self, cmd: RealtimeInjectCommand) -> Option<ActiveRealtimeMetadata> {
        let mut guard = self.inner.write().ok()?;
        let handle = guard.active_realtime.as_ref()?;
        if handle.cmd_tx.send(cmd).is_ok() {
            Some(ActiveRealtimeMetadata {
                session_id: handle.session_id.clone(),
                provider: handle.provider.clone(),
                model: handle.model.clone(),
                dialect: handle.dialect.clone(),
                connected_at_ms: handle.connected_at_ms,
            })
        } else {
            guard.active_realtime = None;
            None
        }
    }

    pub fn record_transcript(&self, role: &str, text: &str, source: &str) {
        let clipped = clip_voice_text(text, MAX_VOICE_TRANSCRIPT_CHARS);
        if clipped.is_empty() {
            return;
        }
        let ts_ms = now_ms();
        if let Ok(mut guard) = self.inner.write() {
            // Avoid double-recording the exact same local VAD utterance when `/voice/transcribe`
            // is immediately followed by `/voice/dispatch`.
            if source == "local_vad"
                && let Some(last) = guard.transcripts.back()
                && last.source == "local_vad"
                && last.role == role
                && last.text == clipped
                && ts_ms.saturating_sub(last.ts_ms) <= 3_000
            {
                return;
            }
            while guard.transcripts.len() >= MAX_VOICE_TRANSCRIPTS {
                guard.transcripts.pop_front();
            }
            guard.transcripts.push_back(VoiceTranscriptEntry {
                ts_ms,
                role: role.to_string(),
                text: clipped,
                source: source.to_string(),
            });
        }
        self.state_notify.notify_waiters();
    }

    pub fn recent_transcripts(&self, limit: usize) -> Vec<VoiceTranscriptEntry> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        let cap = limit.min(MAX_VOICE_TRANSCRIPTS);
        if cap == 0 || guard.transcripts.is_empty() {
            return Vec::new();
        }
        let len = guard.transcripts.len();
        let skip = len.saturating_sub(cap);
        guard.transcripts.iter().skip(skip).cloned().collect()
    }

    pub fn snapshot(
        &self,
        voice_engine: &str,
        session: &VoiceSessionState,
        limit: usize,
    ) -> VoiceStatusPayload {
        let (island_open, phase, rt_meta, recent_transcripts) = match self.inner.read() {
            Ok(guard) => {
                let rt = guard
                    .active_realtime
                    .as_ref()
                    .filter(|h| !h.cmd_tx.is_closed())
                    .map(|h| ActiveRealtimeMetadata {
                        session_id: h.session_id.clone(),
                        provider: h.provider.clone(),
                        model: h.model.clone(),
                        dialect: h.dialect.clone(),
                        connected_at_ms: h.connected_at_ms,
                    });
                let open = guard.island_open || session.open || rt.is_some();
                let eff_phase = if !guard.voice_phase.is_empty() && guard.voice_phase != "closed" {
                    guard.voice_phase.clone()
                } else if !session.phase.is_empty() && session.phase != "closed" {
                    session.phase.clone()
                } else if open {
                    "listening".to_string()
                } else {
                    "closed".to_string()
                };
                let cap = limit.min(MAX_VOICE_TRANSCRIPTS);
                let skip = guard.transcripts.len().saturating_sub(cap);
                let entries = if cap == 0 {
                    Vec::new()
                } else {
                    guard.transcripts.iter().skip(skip).cloned().collect()
                };
                (open, eff_phase, rt, entries)
            }
            Err(_) => (session.open, session.phase.clone(), None, Vec::new()),
        };

        let realtime_connected = rt_meta.is_some();
        let transcript_count = recent_transcripts.len();

        VoiceStatusPayload {
            ok: true,
            island_open,
            open: island_open,
            phase,
            voice_engine: voice_engine.to_string(),
            realtime_connected,
            realtime_provider: rt_meta.as_ref().map(|m| m.provider.clone()),
            realtime_model: rt_meta.as_ref().map(|m| m.model.clone()),
            realtime_dialect: rt_meta.as_ref().map(|m| m.dialect.clone()),
            voice_session: session.clone(),
            recent_transcripts,
            transcript_count,
        }
    }
}

/// RAII guard that deterministically unregisters an active Cloud Realtime WS session on drop.
pub struct RealtimeRegistrationGuard {
    bridge: Arc<VoiceBridge>,
    session_id: String,
}

impl Drop for RealtimeRegistrationGuard {
    fn drop(&mut self) {
        self.bridge.unregister_realtime(&self.session_id);
    }
}
