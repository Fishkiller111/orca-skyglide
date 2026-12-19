use crate::config::{SharedConfig, SpeechConfig, extract_loopback_port};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const HF_PRIMARY_BASE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";
const HF_MIRROR_BASE: &str = "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main";
const DEFAULT_DISCOVERY_URLS: &[&str] = &[
    "http://127.0.0.1:17861/v1",
    "http://127.0.0.1:8000/v1",
    "http://127.0.0.1:8178/v1",
];

static WHISPER_LOGGING_ONCE: Once = Once::new();

#[derive(Debug, Clone, Copy)]
pub struct LocalWhisperSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub file_name: &'static str,
    pub size_bytes: u64,
    pub min_size_bytes: u64,
    pub sha256: &'static str,
    pub default_quality: &'static str,
}

pub const WHISPER_CATALOG: &[LocalWhisperSpec] = &[
    LocalWhisperSpec {
        id: "whisper-large-v3-turbo-q5_0",
        name: "Whisper Large v3 Turbo",
        subtitle: "Fast multilingual Apple Silicon Metal model (99 languages)",
        file_name: "ggml-large-v3-turbo-q5_0.bin",
        size_bytes: 574_041_195,
        min_size_bytes: 500_000_000,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        default_quality: "excellent",
    },
    LocalWhisperSpec {
        id: "whisper-small-q5_1",
        name: "Whisper Small",
        subtitle: "Balanced multilingual offline Metal model",
        file_name: "ggml-small-q5_1.bin",
        size_bytes: 190_085_487,
        min_size_bytes: 150_000_000,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        default_quality: "good",
    },
    LocalWhisperSpec {
        id: "whisper-tiny-q5_1",
        name: "Whisper Tiny",
        subtitle: "Ultra-lightweight fast offline trial model",
        file_name: "ggml-tiny-q5_1.bin",
        size_bytes: 32_152_673,
        min_size_bytes: 20_000_000,
        sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
        default_quality: "basic",
    },
];

#[derive(Debug, Clone, Copy)]
pub struct RealtimePresetSpec {
    pub id: &'static str,
    pub provider: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub default_url: &'static str,
    pub default_model: &'static str,
    pub models: &'static [&'static str],
    pub default_voice: &'static str,
    pub voices: &'static [&'static str],
    pub dialect: &'static str,
    pub sample_rate_in: u32,
    pub sample_rate_out: u32,
    pub quality: &'static str,
}

pub const REALTIME_CATALOG: &[RealtimePresetSpec] = &[
    RealtimePresetSpec {
        id: "realtime-qwen-omni",
        provider: "qwen-omni",
        name: "Qwen-Omni Realtime",
        subtitle: "Alibaba DashScope full-duplex · Chinese/bilingual excellence · Mainland direct",
        default_url: "wss://dashscope.aliyuncs.com/api-ws/v1/realtime",
        default_model: "qwen3-omni-flash-realtime",
        models: &["qwen3-omni-flash-realtime", "qwen-omni-turbo-realtime"],
        default_voice: "Cherry",
        voices: &["Cherry", "Chelsie", "Ethan", "Serena"],
        dialect: "openai-realtime",
        sample_rate_in: 16_000,
        sample_rate_out: 24_000,
        quality: "excellent",
    },
    RealtimePresetSpec {
        id: "realtime-gemini-live",
        provider: "gemini-live",
        name: "Google Gemini Live",
        subtitle: "Ultra-low-cost multimodal native audio full-duplex",
        default_url: "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
        default_model: "models/gemini-2.5-flash-native-audio-preview-12-2025",
        models: &[
            "gemini-3.8-live",
            "models/gemini-2.5-flash-native-audio-preview-12-2025",
        ],
        default_voice: "Aoede",
        voices: &["Aoede", "Puck", "Charon", "Kore", "Fenrir"],
        dialect: "gemini-live",
        sample_rate_in: 16_000,
        sample_rate_out: 24_000,
        quality: "excellent",
    },
    RealtimePresetSpec {
        id: "realtime-openai",
        provider: "openai",
        name: "OpenAI Realtime",
        subtitle: "Flagship full-duplex speech-to-speech & desktop tool calling",
        default_url: "wss://api.openai.com/v1/realtime",
        default_model: "gpt-realtime-mini",
        models: &["gpt-realtime-mini", "gpt-realtime-2.1", "gpt-realtime"],
        default_voice: "marin",
        voices: &["marin", "alloy", "ash", "coral", "verse"],
        dialect: "openai-realtime",
        sample_rate_in: 24_000,
        sample_rate_out: 24_000,
        quality: "excellent",
    },
];

#[derive(Debug, Clone, Copy)]
pub struct CloudPresetSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub base_url: &'static str,
    pub model_id: &'static str,
    pub requires_api_key: bool,
    pub quality: &'static str,
}

pub const CLOUD_CATALOG: &[CloudPresetSpec] = &[
    CloudPresetSpec {
        id: "cloud-groq-whisper-v3-turbo",
        name: "Groq Whisper Large v3 Turbo",
        subtitle: "Ultra-fast hosted Whisper Large v3 Turbo via Groq",
        base_url: "https://api.groq.com/openai/v1",
        model_id: "whisper-large-v3-turbo",
        requires_api_key: true,
        quality: "excellent",
    },
    CloudPresetSpec {
        id: "cloud-openai-gpt4o-mini-transcribe",
        name: "OpenAI GPT-4o Mini Transcribe",
        subtitle: "High-accuracy multilingual cloud transcription",
        base_url: "https://api.openai.com/v1",
        model_id: "gpt-4o-mini-transcribe",
        requires_api_key: true,
        quality: "excellent",
    },
    CloudPresetSpec {
        id: "cloud-openai-whisper-1",
        name: "OpenAI Whisper-1",
        subtitle: "Standard OpenAI hosted Whisper endpoint",
        base_url: "https://api.openai.com/v1",
        model_id: "whisper-1",
        requires_api_key: true,
        quality: "good",
    },
    CloudPresetSpec {
        id: "cloud-custom",
        name: "Custom OpenAI-Compatible",
        subtitle: "Bring your own /v1/audio/transcriptions endpoint",
        base_url: "",
        model_id: "",
        requires_api_key: false,
        quality: "good",
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePresetItem {
    pub id: String,
    pub tab: String,
    pub kind: String,
    pub engine: String,
    pub name: String,
    pub subtitle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub quality: String,
    pub size_bytes: u64,
    pub status: String,
    pub active: bool,
    pub downloadable: bool,
    pub deletable: bool,
    pub requires_api_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voices: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate_in: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate_out: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePresetsResponse {
    pub active_preset_id: String,
    pub active_voice_label: String,
    pub voice_engine: String,
    pub speech_language: String,
    pub presets: Vec<VoicePresetItem>,
    pub discovered_count: usize,
    pub models_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePresetProgressEvent {
    pub preset_id: String,
    pub status: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub auto_activated: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveredLocalService {
    pub id: String,
    pub base_url: String,
    pub port: u16,
    pub model_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
struct DownloadState {
    status: String,
    percent: u8,
    downloaded_bytes: u64,
    total_bytes: u64,
    error: Option<String>,
    cancel: CancellationToken,
}

struct CachedWhisperModel {
    path: PathBuf,
    ctx: Arc<WhisperContext>,
}

#[derive(Debug, Clone)]
pub struct LocalWhisperResult {
    pub text: String,
    pub language: Option<String>,
    pub elapsed_ms: u64,
}

pub struct VoicePresetManager {
    models_dir: PathBuf,
    discovery_override: Option<Vec<String>>,
    download_base_override: Option<String>,
    discovered: RwLock<Vec<DiscoveredLocalService>>,
    last_discovery: RwLock<Option<Instant>>,
    downloads: RwLock<HashMap<String, DownloadState>>,
    whisper_cache: Mutex<Option<CachedWhisperModel>>,
}

impl VoicePresetManager {
    pub fn new() -> Self {
        Self::with_models_dir(default_models_dir())
    }

    pub fn with_models_dir(models_dir: PathBuf) -> Self {
        Self {
            models_dir,
            discovery_override: None,
            download_base_override: None,
            discovered: RwLock::new(Vec::new()),
            last_discovery: RwLock::new(None),
            downloads: RwLock::new(HashMap::new()),
            whisper_cache: Mutex::new(None),
        }
    }

    pub fn with_test_overrides(
        models_dir: PathBuf,
        discovery_urls: Option<Vec<String>>,
        download_base: Option<String>,
    ) -> Self {
        Self {
            models_dir,
            discovery_override: discovery_urls,
            download_base_override: download_base,
            discovered: RwLock::new(Vec::new()),
            last_discovery: RwLock::new(None),
            downloads: RwLock::new(HashMap::new()),
            whisper_cache: Mutex::new(None),
        }
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    pub fn local_whisper_spec(id: &str) -> Option<&'static LocalWhisperSpec> {
        WHISPER_CATALOG.iter().find(|spec| spec.id == id)
    }

    pub fn cloud_preset_spec(id: &str) -> Option<&'static CloudPresetSpec> {
        CLOUD_CATALOG.iter().find(|spec| spec.id == id)
    }

    pub fn realtime_preset_spec(id_or_provider: &str) -> Option<&'static RealtimePresetSpec> {
        let trimmed = id_or_provider.trim();
        REALTIME_CATALOG
            .iter()
            .find(|spec| spec.id == trimmed || spec.provider == trimmed)
    }

    pub fn model_file_path(&self, spec: &LocalWhisperSpec) -> PathBuf {
        // Catalog file names are static constants without path separators.
        self.models_dir.join(spec.file_name)
    }

    pub fn resolve_model_path_for_preset(&self, preset_id: &str) -> Option<PathBuf> {
        let spec = Self::local_whisper_spec(preset_id)?;
        let path = self.model_file_path(spec);
        path.is_file().then_some(path)
    }

    /// Returns the authoritative `(base_url, model_id)` for a fixed cloud preset or
    /// auto-discovered local preset (`discovered:<port>:<slug>`). Returns `None` for
    /// `cloud-custom` or unknown presets so user-supplied values are preserved.
    pub async fn resolve_preset_endpoint(&self, preset_id: &str) -> Option<(String, String)> {
        let trimmed = preset_id.trim();
        if trimmed.is_empty() || trimmed == "cloud-custom" {
            return None;
        }
        if let Some(spec) = Self::cloud_preset_spec(trimmed)
            && !spec.base_url.is_empty()
            && !spec.model_id.is_empty()
        {
            return Some((spec.base_url.to_string(), spec.model_id.to_string()));
        }
        if let Some(rest) = trimmed.strip_prefix("discovered:") {
            if let Some(svc) = self
                .discovered
                .read()
                .await
                .iter()
                .find(|d| d.id == trimmed)
            {
                return Some((svc.base_url.clone(), svc.model_id.clone()));
            }
            let (port_str, slug) = rest.split_once(':')?;
            let port = port_str.parse::<u16>().ok()?;
            if port > 0 && !slug.trim().is_empty() {
                let base_url = format!("http://127.0.0.1:{port}/v1");
                let model_id = slug.replace("--", "/");
                return Some((base_url, model_id));
            }
        }
        None
    }

    pub async fn refresh_discovery(&self, extra_loopback_url: Option<&str>) -> usize {
        let urls = match &self.discovery_override {
            Some(list) => list.clone(),
            None => build_discovery_urls(extra_loopback_url),
        };
        let found = probe_local_asr_services(&urls).await;
        let count = found.len();
        *self.discovered.write().await = found;
        *self.last_discovery.write().await = Some(Instant::now());
        count
    }

    async fn ensure_discovery(&self, refresh: bool, extra_loopback_url: Option<&str>) {
        let should_probe = if refresh {
            true
        } else {
            let last = self.last_discovery.read().await;
            match *last {
                None => true,
                Some(ts) => ts.elapsed() > Duration::from_secs(30),
            }
        };
        if should_probe {
            let _ = self.refresh_discovery(extra_loopback_url).await;
        }
    }

    pub async fn list_presets(
        &self,
        speech: &SpeechConfig,
        refresh: bool,
        lang_override: Option<&str>,
    ) -> VoicePresetsResponse {
        let extra =
            is_loopback_url(&speech.speech_base_url).then_some(speech.speech_base_url.as_str());
        self.ensure_discovery(refresh, extra).await;

        let lang = lang_override
            .filter(|s| !s.trim().is_empty())
            .map(SpeechConfig::normalize_speech_language)
            .unwrap_or_else(|| speech.speech_language.clone());

        let discovered = self.discovered.read().await.clone();
        let downloads = self.downloads.read().await.clone();
        let active_id = resolve_active_preset_id(speech, &discovered);

        let mut presets = Vec::with_capacity(
            discovered.len()
                + 1
                + WHISPER_CATALOG.len()
                + REALTIME_CATALOG.len()
                + CLOUD_CATALOG.len(),
        );

        // Tier 0: Auto-discovered local OpenAI-compatible ASR services
        for svc in &discovered {
            presets.push(VoicePresetItem {
                id: svc.id.clone(),
                tab: "local".to_string(),
                kind: "discovered-local".to_string(),
                engine: "openai-compatible".to_string(),
                name: svc.display_name.clone(),
                subtitle: format!("{} · {}", svc.model_id, svc.base_url),
                badge: Some("discovered".to_string()),
                port: Some(svc.port),
                quality: evaluate_discovered_quality(&svc.model_id, &lang).to_string(),
                size_bytes: 0,
                status: "ready".to_string(),
                active: active_id == svc.id,
                downloadable: false,
                deletable: false,
                requires_api_key: false,
                base_url: Some(svc.base_url.clone()),
                model_id: Some(svc.model_id.clone()),
                file_name: None,
                local_path: None,
                download_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
                error: None,
                provider: None,
                voice: None,
                voices: None,
                models: None,
                dialect: None,
                sample_rate_in: None,
                sample_rate_out: None,
            });
        }

        // Tier 1: macOS System Built-in Apple SpeechAnalyzer
        presets.push(VoicePresetItem {
            id: "apple-speech".to_string(),
            tab: "local".to_string(),
            kind: "apple-speech".to_string(),
            engine: "apple".to_string(),
            name: "Apple SpeechAnalyzer".to_string(),
            subtitle: "macOS on-device speech recognition (zero download)".to_string(),
            badge: Some("system".to_string()),
            port: None,
            quality: evaluate_apple_quality(&lang).to_string(),
            size_bytes: 0,
            status: "ready".to_string(),
            active: active_id == "apple-speech",
            downloadable: false,
            deletable: false,
            requires_api_key: false,
            base_url: None,
            model_id: None,
            file_name: None,
            local_path: None,
            download_percent: None,
            downloaded_bytes: None,
            total_bytes: None,
            error: None,
            provider: None,
            voice: None,
            voices: None,
            models: None,
            dialect: None,
            sample_rate_in: None,
            sample_rate_out: None,
        });

        // Tier 2: Curated Native Apple Silicon Metal Offline Whisper GGML presets
        for spec in WHISPER_CATALOG {
            let final_path = self.model_file_path(spec);
            let exists = final_path.is_file();
            let disk_size = if exists {
                std::fs::metadata(&final_path)
                    .map(|m| m.len())
                    .unwrap_or(spec.size_bytes)
            } else {
                spec.size_bytes
            };
            let dl = downloads.get(spec.id);

            let (status, percent, downloaded_bytes, total_bytes, error) = match dl {
                Some(state) if state.status == "downloading" => (
                    "downloading".to_string(),
                    Some(state.percent),
                    Some(state.downloaded_bytes),
                    Some(state.total_bytes),
                    None,
                ),
                Some(state) if state.status == "error" && !exists => (
                    "error".to_string(),
                    Some(state.percent),
                    Some(state.downloaded_bytes),
                    Some(state.total_bytes),
                    state.error.clone(),
                ),
                _ if exists => (
                    "ready".to_string(),
                    Some(100),
                    Some(disk_size),
                    Some(disk_size),
                    None,
                ),
                _ => (
                    "not_downloaded".to_string(),
                    None,
                    None,
                    Some(spec.size_bytes),
                    None,
                ),
            };

            presets.push(VoicePresetItem {
                id: spec.id.to_string(),
                tab: "local".to_string(),
                kind: "local-whisper".to_string(),
                engine: "local-whisper".to_string(),
                name: spec.name.to_string(),
                subtitle: spec.subtitle.to_string(),
                badge: Some("metal".to_string()),
                port: None,
                quality: evaluate_whisper_quality(spec, &lang).to_string(),
                size_bytes: disk_size,
                status,
                active: active_id == spec.id,
                downloadable: true,
                deletable: exists,
                requires_api_key: false,
                base_url: None,
                model_id: Some(spec.file_name.to_string()),
                file_name: Some(spec.file_name.to_string()),
                local_path: exists.then(|| final_path.display().to_string()),
                download_percent: percent,
                downloaded_bytes,
                total_bytes,
                error,
                provider: None,
                voice: None,
                voices: None,
                models: None,
                dialect: None,
                sample_rate_in: None,
                sample_rate_out: None,
            });
        }

        // Tier 3A: Cloud Full-Duplex Realtime API Presets (v1.3b)
        let active_realtime_provider = speech
            .realtime_provider
            .as_deref()
            .and_then(SpeechConfig::normalize_realtime_provider);
        let has_realtime_key = speech.has_realtime_api_key();
        for spec in REALTIME_CATALOG {
            let is_active = active_id == spec.id;
            let is_configured_provider = active_realtime_provider.as_deref() == Some(spec.provider);
            let effective_url = if is_configured_provider {
                speech
                    .realtime_base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(spec.default_url)
            } else {
                spec.default_url
            };
            let effective_model = if is_configured_provider {
                speech
                    .realtime_model
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(spec.default_model)
            } else {
                spec.default_model
            };
            let effective_voice = if is_configured_provider {
                speech
                    .realtime_voice
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(spec.default_voice)
            } else {
                spec.default_voice
            };
            let effective_dialect =
                crate::engine::realtime::RealtimeProvider::from_str_lossy(spec.provider)
                    .and_then(|prov| {
                        crate::engine::realtime::normalize_realtime_ws_url_for_model(
                            prov,
                            effective_url,
                            effective_model,
                        )
                        .ok()
                    })
                    .map(|(_, d)| match d {
                        crate::engine::realtime::RealtimeDialect::GeminiLive => "gemini-live",
                        crate::engine::realtime::RealtimeDialect::OpenAiRealtime => {
                            "openai-realtime"
                        }
                        crate::engine::realtime::RealtimeDialect::OpenAiLiveSessions => {
                            "openai_live_sessions"
                        }
                    })
                    .unwrap_or(spec.dialect);
            let is_loopback_rt =
                crate::engine::realtime::RealtimeProvider::from_str_lossy(spec.provider)
                    .and_then(|prov| {
                        crate::engine::realtime::normalize_realtime_ws_url_for_model(
                            prov,
                            effective_url,
                            effective_model,
                        )
                        .ok()
                    })
                    .is_some_and(|(ws_url, _)| {
                        crate::engine::realtime::is_loopback_ws_url(&ws_url)
                    });
            let status = if is_configured_provider && (has_realtime_key || is_loopback_rt) {
                "ready"
            } else {
                "needs_api_key"
            };

            presets.push(VoicePresetItem {
                id: spec.id.to_string(),
                tab: "cloud".to_string(),
                kind: "cloud-realtime".to_string(),
                engine: "cloud-realtime".to_string(),
                name: spec.name.to_string(),
                subtitle: spec.subtitle.to_string(),
                badge: Some("realtime".to_string()),
                port: None,
                quality: spec.quality.to_string(),
                size_bytes: 0,
                status: status.to_string(),
                active: is_active,
                downloadable: false,
                deletable: false,
                requires_api_key: true,
                base_url: Some(effective_url.to_string()),
                model_id: Some(effective_model.to_string()),
                file_name: None,
                local_path: None,
                download_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
                error: None,
                provider: Some(spec.provider.to_string()),
                voice: Some(effective_voice.to_string()),
                voices: Some(spec.voices.iter().map(|v| (*v).to_string()).collect()),
                models: Some(spec.models.iter().map(|m| (*m).to_string()).collect()),
                dialect: Some(effective_dialect.to_string()),
                sample_rate_in: Some(spec.sample_rate_in),
                sample_rate_out: Some(spec.sample_rate_out),
            });
        }

        // Tier 3B: Cloud STT Presets
        let has_key = speech.has_api_key();
        for spec in CLOUD_CATALOG {
            let is_custom = spec.id == "cloud-custom";
            let status = if spec.requires_api_key && !has_key {
                "needs_api_key"
            } else {
                "ready"
            };
            let base_url = if is_custom {
                speech.speech_base_url.clone()
            } else {
                spec.base_url.to_string()
            };
            let model_id = if is_custom {
                speech.speech_model.clone()
            } else {
                spec.model_id.to_string()
            };

            presets.push(VoicePresetItem {
                id: spec.id.to_string(),
                tab: "cloud".to_string(),
                kind: "cloud-openai".to_string(),
                engine: "openai-compatible".to_string(),
                name: spec.name.to_string(),
                subtitle: spec.subtitle.to_string(),
                badge: Some(if is_custom { "custom" } else { "cloud" }.to_string()),
                port: None,
                quality: spec.quality.to_string(),
                size_bytes: 0,
                status: status.to_string(),
                active: active_id == spec.id,
                downloadable: false,
                deletable: false,
                requires_api_key: spec.requires_api_key,
                base_url: Some(base_url),
                model_id: Some(model_id),
                file_name: None,
                local_path: None,
                download_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
                error: None,
                provider: None,
                voice: None,
                voices: None,
                models: None,
                dialect: None,
                sample_rate_in: None,
                sample_rate_out: None,
            });
        }

        VoicePresetsResponse {
            active_preset_id: active_id,
            active_voice_label: speech.active_voice_label(),
            voice_engine: speech.voice_engine.clone(),
            speech_language: lang,
            presets,
            discovered_count: discovered.len(),
            models_dir: self.models_dir.display().to_string(),
        }
    }

    pub async fn activate_preset(
        &self,
        preset_id: &str,
        shared_config: &SharedConfig,
    ) -> Result<SpeechConfig, String> {
        let trimmed = preset_id.trim();
        if trimmed.is_empty() {
            return Err("preset id must be non-empty".to_string());
        }

        // 1. Apple built-in
        if trimmed == "apple-speech" {
            self.evict_cached_model(None).await;
            let mut cfg = shared_config.write().await;
            cfg.speech.voice_engine = "apple".to_string();
            cfg.speech.voice_preset_id = Some("apple-speech".to_string());
            cfg.speech.speech_model_path = None;
            return Ok(cfg.speech.clone());
        }

        // 2. Local Whisper preset
        if let Some(spec) = Self::local_whisper_spec(trimmed) {
            let path = self.model_file_path(spec);
            if !path.is_file() {
                return Err(format!(
                    "model file for preset `{}` is not downloaded yet",
                    spec.id
                ));
            }
            let mut cfg = shared_config.write().await;
            let prev_path = cfg.speech.speech_model_path.clone();
            let next_path_str = path.display().to_string();
            if prev_path.as_deref() != Some(next_path_str.as_str()) {
                drop(cfg);
                self.evict_cached_model(None).await;
                cfg = shared_config.write().await;
            }
            cfg.speech.voice_engine = "local-whisper".to_string();
            cfg.speech.voice_preset_id = Some(spec.id.to_string());
            cfg.speech.speech_model = spec.file_name.to_string();
            cfg.speech.speech_model_path = Some(next_path_str);
            return Ok(cfg.speech.clone());
        }

        // 3. Discovered local OpenAI-compatible service
        {
            let mut discovered = self.discovered.read().await.clone();
            if !discovered.iter().any(|d| d.id == trimmed) && trimmed.starts_with("discovered:") {
                let extra = {
                    let cfg = shared_config.read().await;
                    is_loopback_url(&cfg.speech.speech_base_url)
                        .then(|| cfg.speech.speech_base_url.clone())
                };
                self.refresh_discovery(extra.as_deref()).await;
                discovered = self.discovered.read().await.clone();
            }
            if let Some(svc) = discovered.into_iter().find(|d| d.id == trimmed) {
                self.evict_cached_model(None).await;
                let mut cfg = shared_config.write().await;
                cfg.speech.voice_engine = "openai-compatible".to_string();
                cfg.speech.voice_preset_id = Some(svc.id);
                cfg.speech.speech_base_url = svc.base_url;
                cfg.speech.speech_model = svc.model_id;
                cfg.speech.speech_model_path = None;
                return Ok(cfg.speech.clone());
            }
        }

        // 4. Cloud Realtime API preset (v1.3b)
        if let Some(spec) = Self::realtime_preset_spec(trimmed) {
            self.evict_cached_model(None).await;
            let mut cfg = shared_config.write().await;
            let switching_provider = cfg.speech.realtime_provider.as_deref() != Some(spec.provider);
            cfg.speech.voice_engine = "cloud-realtime".to_string();
            cfg.speech.voice_preset_id = Some(spec.id.to_string());
            cfg.speech.realtime_provider = Some(spec.provider.to_string());
            if switching_provider
                || cfg
                    .speech
                    .realtime_base_url
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                cfg.speech.realtime_base_url = Some(spec.default_url.to_string());
            }
            if switching_provider
                || cfg
                    .speech
                    .realtime_model
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                cfg.speech.realtime_model = Some(spec.default_model.to_string());
            }
            if switching_provider
                || cfg
                    .speech
                    .realtime_voice
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                cfg.speech.realtime_voice = Some(spec.default_voice.to_string());
            }
            cfg.speech.speech_model_path = None;
            return Ok(cfg.speech.clone());
        }

        // 5. Cloud STT preset
        if let Some(spec) = Self::cloud_preset_spec(trimmed) {
            self.evict_cached_model(None).await;
            let mut cfg = shared_config.write().await;
            cfg.speech.voice_engine = "openai-compatible".to_string();
            cfg.speech.voice_preset_id = Some(spec.id.to_string());
            if !spec.base_url.is_empty() {
                cfg.speech.speech_base_url = spec.base_url.to_string();
            }
            if !spec.model_id.is_empty() {
                cfg.speech.speech_model = spec.model_id.to_string();
            }
            cfg.speech.speech_model_path = None;
            return Ok(cfg.speech.clone());
        }

        Err(format!("unknown voice preset `{trimmed}`"))
    }

    pub async fn start_download<F, G>(
        self: &Arc<Self>,
        preset_id: &str,
        auto_activate: bool,
        shared_config: SharedConfig,
        on_progress: F,
        on_activated: G,
    ) -> Result<VoicePresetProgressEvent, String>
    where
        F: Fn(VoicePresetProgressEvent) + Send + Sync + 'static,
        G: Fn() + Send + Sync + 'static,
    {
        let spec = Self::local_whisper_spec(preset_id).ok_or_else(|| {
            format!("preset `{preset_id}` is not a downloadable local Whisper preset")
        })?;

        let final_path = self.model_file_path(spec);
        if final_path.is_file() {
            let disk_size = std::fs::metadata(&final_path)
                .map(|m| m.len())
                .unwrap_or(spec.size_bytes);
            let mut auto_activated = false;
            if auto_activate && self.activate_preset(spec.id, &shared_config).await.is_ok() {
                auto_activated = true;
                on_activated();
            }
            let ev = VoicePresetProgressEvent {
                preset_id: spec.id.to_string(),
                status: "ready".to_string(),
                percent: 100,
                downloaded_bytes: disk_size,
                total_bytes: disk_size,
                error: None,
                auto_activated,
            };
            on_progress(ev.clone());
            return Ok(ev);
        }

        // If already downloading, return current progress instead of spawning duplicate work.
        {
            let guard = self.downloads.read().await;
            if let Some(existing) = guard.get(spec.id)
                && existing.status == "downloading"
            {
                return Ok(VoicePresetProgressEvent {
                    preset_id: spec.id.to_string(),
                    status: "downloading".to_string(),
                    percent: existing.percent,
                    downloaded_bytes: existing.downloaded_bytes,
                    total_bytes: existing.total_bytes,
                    error: None,
                    auto_activated: false,
                });
            }
        }

        let cancel = CancellationToken::new();
        {
            let mut guard = self.downloads.write().await;
            guard.insert(
                spec.id.to_string(),
                DownloadState {
                    status: "downloading".to_string(),
                    percent: 0,
                    downloaded_bytes: 0,
                    total_bytes: spec.size_bytes,
                    error: None,
                    cancel: cancel.clone(),
                },
            );
        }

        let initial = VoicePresetProgressEvent {
            preset_id: spec.id.to_string(),
            status: "downloading".to_string(),
            percent: 0,
            downloaded_bytes: 0,
            total_bytes: spec.size_bytes,
            error: None,
            auto_activated: false,
        };
        on_progress(initial.clone());

        let manager = Arc::clone(self);
        let on_progress = Arc::new(on_progress);
        let on_activated = Arc::new(on_activated);

        tokio::spawn(async move {
            let result = manager
                .download_whisper_model_inner(spec, cancel.clone(), Arc::clone(&on_progress))
                .await;

            match result {
                Ok(final_size) => {
                    manager.downloads.write().await.remove(spec.id);
                    let mut auto_activated = false;
                    if auto_activate
                        && manager
                            .activate_preset(spec.id, &shared_config)
                            .await
                            .is_ok()
                    {
                        auto_activated = true;
                        on_activated();
                    }
                    on_progress(VoicePresetProgressEvent {
                        preset_id: spec.id.to_string(),
                        status: "ready".to_string(),
                        percent: 100,
                        downloaded_bytes: final_size,
                        total_bytes: final_size,
                        error: None,
                        auto_activated,
                    });
                }
                Err(DownloadError::Cancelled) => {
                    manager.downloads.write().await.remove(spec.id);
                    on_progress(VoicePresetProgressEvent {
                        preset_id: spec.id.to_string(),
                        status: "cancelled".to_string(),
                        percent: 0,
                        downloaded_bytes: 0,
                        total_bytes: spec.size_bytes,
                        error: None,
                        auto_activated: false,
                    });
                }
                Err(DownloadError::Failed(msg)) => {
                    {
                        let mut guard = manager.downloads.write().await;
                        if let Some(st) = guard.get_mut(spec.id) {
                            st.status = "error".to_string();
                            st.error = Some(msg.clone());
                        }
                    }
                    on_progress(VoicePresetProgressEvent {
                        preset_id: spec.id.to_string(),
                        status: "error".to_string(),
                        percent: 0,
                        downloaded_bytes: 0,
                        total_bytes: spec.size_bytes,
                        error: Some(msg),
                        auto_activated: false,
                    });
                }
            }
        });

        Ok(initial)
    }

    pub async fn cancel_download(&self, preset_id: &str) -> Result<bool, String> {
        let spec = Self::local_whisper_spec(preset_id)
            .ok_or_else(|| format!("unknown downloadable preset `{preset_id}`"))?;
        let existed = {
            let mut guard = self.downloads.write().await;
            if let Some(st) = guard.remove(spec.id) {
                st.cancel.cancel();
                true
            } else {
                false
            }
        };
        let part_path = self.part_file_path(spec);
        let _ = tokio::fs::remove_file(&part_path).await;
        Ok(existed)
    }

    pub async fn delete_preset(
        &self,
        preset_id: &str,
        shared_config: &SharedConfig,
    ) -> Result<bool, String> {
        let spec = Self::local_whisper_spec(preset_id)
            .ok_or_else(|| format!("preset `{preset_id}` cannot be deleted"))?;

        // Cancel any in-flight download first.
        let _ = self.cancel_download(spec.id).await;

        let final_path = self.model_file_path(spec);
        let part_path = self.part_file_path(spec);

        self.evict_cached_model(Some(&final_path)).await;

        let mut deleted = false;
        if tokio::fs::try_exists(&final_path).await.unwrap_or(false) {
            tokio::fs::remove_file(&final_path)
                .await
                .map_err(|e| format!("failed removing model file: {e}"))?;
            deleted = true;
        }
        let _ = tokio::fs::remove_file(&part_path).await;

        // If this deleted preset was active, gracefully fall back to Apple SpeechAnalyzer.
        let mut cfg = shared_config.write().await;
        if cfg.speech.voice_preset_id.as_deref() == Some(spec.id)
            || cfg.speech.speech_model_path.as_deref()
                == Some(final_path.to_string_lossy().as_ref())
        {
            cfg.speech.voice_engine = "apple".to_string();
            cfg.speech.voice_preset_id = Some("apple-speech".to_string());
            cfg.speech.speech_model_path = None;
        }

        Ok(deleted)
    }

    pub async fn evict_cached_model(&self, target_path: Option<&Path>) {
        let mut guard = self.whisper_cache.lock().await;
        match target_path {
            None => {
                *guard = None;
            }
            Some(p) => {
                if guard.as_ref().is_some_and(|c| c.path == p) {
                    *guard = None;
                }
            }
        }
    }

    fn part_file_path(&self, spec: &LocalWhisperSpec) -> PathBuf {
        self.models_dir.join(format!("{}.part", spec.file_name))
    }

    async fn download_whisper_model_inner<F>(
        &self,
        spec: &LocalWhisperSpec,
        cancel: CancellationToken,
        on_progress: Arc<F>,
    ) -> Result<u64, DownloadError>
    where
        F: Fn(VoicePresetProgressEvent) + Send + Sync + 'static,
    {
        tokio::fs::create_dir_all(&self.models_dir)
            .await
            .map_err(|e| DownloadError::Failed(format!("failed creating models dir: {e}")))?;

        let candidates =
            build_download_urls(spec.file_name, self.download_base_override.as_deref());
        let mut last_err = String::from("no download URL candidates available");

        for (url, is_test_loopback) in candidates {
            if cancel.is_cancelled() {
                return Err(DownloadError::Cancelled);
            }
            if let Err(reason) = validate_download_url(&url, is_test_loopback) {
                last_err = reason;
                continue;
            }
            match self
                .stream_download_attempt(
                    spec,
                    &url,
                    is_test_loopback,
                    cancel.clone(),
                    Arc::clone(&on_progress),
                )
                .await
            {
                Ok(size) => return Ok(size),
                Err(DownloadError::Cancelled) => return Err(DownloadError::Cancelled),
                Err(DownloadError::Failed(msg)) => {
                    tracing::warn!(preset = spec.id, %url, error = %msg, "whisper model download attempt failed, trying fallback if available");
                    last_err = msg;
                }
            }
        }

        Err(DownloadError::Failed(last_err))
    }

    async fn stream_download_attempt<F>(
        &self,
        spec: &LocalWhisperSpec,
        url: &str,
        is_test_loopback: bool,
        cancel: CancellationToken,
        on_progress: Arc<F>,
    ) -> Result<u64, DownloadError>
    where
        F: Fn(VoicePresetProgressEvent) + Send + Sync + 'static,
    {
        let part_path = self.part_file_path(spec);
        let final_path = self.model_file_path(spec);
        let _ = tokio::fs::remove_file(&part_path).await;

        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .user_agent(format!("orca-skyglide/{}", env!("CARGO_PKG_VERSION")));
        if is_test_loopback {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| DownloadError::Failed(format!("failed building HTTP client: {e}")))?;

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(DownloadError::Cancelled),
            res = client.get(url).send() => {
                res.map_err(|e| DownloadError::Failed(format!("download request failed ({url}): {e}")))?
            }
        };

        if !resp.status().is_success() {
            return Err(DownloadError::Failed(format!(
                "download server returned HTTP {} for {url}",
                resp.status().as_u16()
            )));
        }

        let total_bytes = resp
            .content_length()
            .filter(|&len| len > 0)
            .unwrap_or(spec.size_bytes);

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| DownloadError::Failed(format!("failed creating part file: {e}")))?;

        let mut stream = resp.bytes_stream();
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        let mut last_percent: u8 = 0;
        let mut last_emit = Instant::now();

        loop {
            let chunk_opt = tokio::select! {
                _ = cancel.cancelled() => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(DownloadError::Cancelled);
                }
                item = stream.next() => item,
            };

            let Some(chunk_res) = chunk_opt else {
                break;
            };
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(DownloadError::Failed(format!("stream read error: {e}")));
                }
            };

            if let Err(e) = file.write_all(&chunk).await {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(DownloadError::Failed(format!("disk write error: {e}")));
            }
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;

            let pct = downloaded
                .saturating_mul(100)
                .checked_div(total_bytes)
                .map(|v| v.min(99) as u8)
                .unwrap_or(0);

            if pct >= last_percent.saturating_add(2)
                || last_emit.elapsed() >= Duration::from_millis(250)
            {
                last_percent = pct;
                last_emit = Instant::now();
                {
                    let mut guard = self.downloads.write().await;
                    if let Some(st) = guard.get_mut(spec.id) {
                        st.percent = pct;
                        st.downloaded_bytes = downloaded;
                        st.total_bytes = total_bytes;
                    }
                }
                on_progress(VoicePresetProgressEvent {
                    preset_id: spec.id.to_string(),
                    status: "downloading".to_string(),
                    percent: pct,
                    downloaded_bytes: downloaded,
                    total_bytes,
                    error: None,
                    auto_activated: false,
                });
            }
        }

        if let Err(e) = file.flush().await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(DownloadError::Failed(format!("disk flush error: {e}")));
        }
        drop(file);

        // Verify downloaded size & SHA-256 (for real HTTPS model files).
        let min_size = if is_test_loopback {
            1
        } else {
            spec.min_size_bytes
        };
        if downloaded < min_size {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(DownloadError::Failed(format!(
                "downloaded file too small ({downloaded} bytes < expected minimum {min_size} bytes)"
            )));
        }

        let actual_sha = hex_encode(&hasher.finalize());
        if !is_test_loopback && !spec.sha256.is_empty() && actual_sha != spec.sha256 {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(DownloadError::Failed(format!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                spec.file_name, spec.sha256, actual_sha
            )));
        }

        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|e| DownloadError::Failed(format!("atomic rename failed: {e}")))?;

        Ok(downloaded)
    }

    pub async fn transcribe_local_whisper(
        &self,
        model_path: &Path,
        wav_bytes: &[u8],
        speech_language: &str,
    ) -> Result<LocalWhisperResult, String> {
        if !model_path.is_file() {
            return Err(format!(
                "local Whisper model file not found: {}",
                model_path.display()
            ));
        }

        let samples = decode_wav_to_16k_mono_f32(wav_bytes)?;
        if samples.is_empty() {
            return Err("decoded WAV audio contains zero samples".to_string());
        }

        let t0 = Instant::now();
        let ctx = self.load_or_get_whisper_ctx(model_path).await?;
        let normalized_lang = SpeechConfig::normalize_speech_language(speech_language);

        let (text, detected_lang) = tokio::task::spawn_blocking(move || {
            run_whisper_inference(&ctx, &samples, &normalized_lang)
        })
        .await
        .map_err(|e| format!("whisper inference worker panicked: {e}"))??;

        Ok(LocalWhisperResult {
            text,
            language: detected_lang,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }

    async fn load_or_get_whisper_ctx(
        &self,
        model_path: &Path,
    ) -> Result<Arc<WhisperContext>, String> {
        WHISPER_LOGGING_ONCE.call_once(|| {
            whisper_rs::install_logging_hooks();
        });

        let mut guard = self.whisper_cache.lock().await;
        if let Some(cached) = guard.as_ref()
            && cached.path == model_path
        {
            return Ok(Arc::clone(&cached.ctx));
        }

        // Release old model before loading a new one to avoid peak memory spikes.
        *guard = None;

        let path_owned = model_path.to_path_buf();
        let loaded = tokio::task::spawn_blocking(move || {
            let mut params = WhisperContextParameters::default();
            #[cfg(target_os = "macos")]
            {
                params.use_gpu(true);
            }
            WhisperContext::new_with_params(&path_owned, params)
                .map(Arc::new)
                .map_err(|e| format!("failed loading Whisper GGML model: {e}"))
        })
        .await
        .map_err(|e| format!("whisper model loader panicked: {e}"))??;

        *guard = Some(CachedWhisperModel {
            path: model_path.to_path_buf(),
            ctx: Arc::clone(&loaded),
        });
        Ok(loaded)
    }
}

impl Default for VoicePresetManager {
    fn default() -> Self {
        Self::new()
    }
}

enum DownloadError {
    Cancelled,
    Failed(String),
}

fn run_whisper_inference(
    ctx: &WhisperContext,
    samples: &[f32],
    normalized_lang: &str,
) -> Result<(String, Option<String>), String> {
    let mut state = ctx
        .create_state()
        .map_err(|e| format!("failed creating Whisper state: {e}"))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 6))
        .unwrap_or(4) as i32;
    params.set_n_threads(threads);
    params.set_translate(false);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_single_segment(false);
    params.set_no_context(true);

    match normalized_lang {
        "zh-CN" => {
            params.set_language(Some("zh"));
            params.set_initial_prompt("以下是普通话的句子。");
        }
        "zh-TW" => {
            params.set_language(Some("zh"));
            params.set_initial_prompt("以下是繁體中文的句子。");
        }
        "en" => {
            params.set_language(Some("en"));
        }
        "es" => {
            params.set_language(Some("es"));
        }
        "ru" => {
            params.set_language(Some("ru"));
        }
        _ => {
            params.set_language(None);
        }
    }

    // Pad very short clips (< 1.05s) with silence so whisper.cpp always runs cleanly.
    let min_samples = 16_800;
    let padded_buf;
    let audio_slice: &[f32] = if samples.len() < min_samples {
        padded_buf = {
            let mut v = Vec::with_capacity(min_samples);
            v.extend_from_slice(samples);
            v.resize(min_samples, 0.0);
            v
        };
        &padded_buf
    } else {
        samples
    };

    state
        .full(params, audio_slice)
        .map_err(|e| format!("Whisper inference failed: {e}"))?;

    let mut out = String::new();
    for segment in state.as_iter() {
        if let Ok(piece) = segment.to_str_lossy() {
            let trimmed = piece.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() && needs_space_between(&out, trimmed) {
                    out.push(' ');
                }
                out.push_str(trimmed);
            }
        }
    }

    let lang_id = state.full_lang_id_from_state();
    let detected = whisper_rs::get_lang_str(lang_id).map(ToString::to_string);

    Ok((out.trim().to_string(), detected))
}

pub fn default_models_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("SKYGLIDE_MODELS_DIR")
        && !override_dir.trim().is_empty()
    {
        return PathBuf::from(override_dir.trim());
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join("Library")
            .join("Caches")
            .join("orca-skyglide")
            .join("models")
            .join("asr");
    }
    std::env::temp_dir().join("orca-skyglide-models-asr")
}

pub fn is_loopback_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("https://127.0.0.1")
        || lower.starts_with("https://localhost")
}

pub fn validate_download_url(url: &str, allow_loopback_http: bool) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if allow_loopback_http
        && (trimmed.starts_with("http://127.0.0.1:") || trimmed.starts_with("http://localhost:"))
    {
        return Ok(());
    }
    Err(format!(
        "insecure download URL rejected (HTTPS required): {trimmed}"
    ))
}

fn build_download_urls(file_name: &str, override_base: Option<&str>) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let custom = override_base
        .map(ToString::to_string)
        .or_else(|| std::env::var("SKYGLIDE_HF_MIRROR").ok());
    if let Some(custom_mirror) = custom {
        let base = custom_mirror.trim().trim_end_matches('/');
        if !base.is_empty() {
            let url = format!("{base}/{file_name}");
            let loopback =
                base.starts_with("http://127.0.0.1:") || base.starts_with("http://localhost:");
            out.push((url, loopback));
            if loopback {
                // In local loopback test mode, do not hit real internet fallback URLs.
                return out;
            }
        }
    }
    out.push((format!("{HF_PRIMARY_BASE}/{file_name}"), false));
    out.push((format!("{HF_MIRROR_BASE}/{file_name}"), false));
    out
}

fn build_discovery_urls(extra_loopback_url: Option<&str>) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(override_raw) = std::env::var("SKYGLIDE_DISCOVERY_URLS") {
        for part in override_raw.split(',') {
            let cleaned = part.trim().trim_end_matches('/');
            if !cleaned.is_empty() && seen.insert(cleaned.to_string()) {
                urls.push(cleaned.to_string());
            }
        }
        return urls;
    }

    for &default_url in DEFAULT_DISCOVERY_URLS {
        if seen.insert(default_url.to_string()) {
            urls.push(default_url.to_string());
        }
    }
    if let Some(extra) = extra_loopback_url {
        let cleaned = extra.trim().trim_end_matches('/');
        if !cleaned.is_empty() && is_loopback_url(cleaned) && seen.insert(cleaned.to_string()) {
            urls.push(cleaned.to_string());
        }
    }
    urls
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    #[serde(default)]
    data: Vec<ModelListEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelListEntry {
    id: String,
}

pub async fn probe_local_asr_services(base_urls: &[String]) -> Vec<DiscoveredLocalService> {
    if base_urls.is_empty() {
        return Vec::new();
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_millis(350))
        .timeout(Duration::from_millis(650))
        .build()
        .unwrap_or_default();

    let mut handles = Vec::with_capacity(base_urls.len());
    for base in base_urls {
        let c = client.clone();
        let b = base.trim_end_matches('/').to_string();
        handles.push(tokio::spawn(async move {
            let models_url = format!("{b}/models");
            let resp = c.get(&models_url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let parsed = resp.json::<ModelsListResponse>().await.ok()?;
            let port = extract_loopback_port(&b).unwrap_or(0);
            let mut entries = Vec::new();
            for m in parsed.data {
                let model_id = m.id.trim().to_string();
                if model_id.is_empty() {
                    continue;
                }
                let id = discovered_preset_id(port, &model_id);
                let display_name = format_discovered_display_name(&model_id, port);
                entries.push(DiscoveredLocalService {
                    id,
                    base_url: b.clone(),
                    port,
                    model_id,
                    display_name,
                });
            }
            Some(entries)
        }));
    }

    let mut results = Vec::new();
    let mut seen_ids = HashSet::new();
    for handle in handles {
        if let Ok(Some(entries)) = handle.await {
            for entry in entries {
                if seen_ids.insert(entry.id.clone()) {
                    results.push(entry);
                }
            }
        }
    }
    results
}

pub fn discovered_preset_id(port: u16, model_id: &str) -> String {
    // Keep ID safe for single URL path segment in `/voice/presets/{id}/activate`.
    let replaced = model_id.trim().replace('/', "--");
    let slug: String = replaced
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("discovered:{port}:{slug}")
}

fn format_discovered_display_name(model_id: &str, port: u16) -> String {
    let leaf = model_id.rsplit('/').next().unwrap_or(model_id).trim();
    let cleaned = leaf
        .strip_suffix("-8bit")
        .or_else(|| leaf.strip_suffix("-4bit"))
        .or_else(|| leaf.strip_suffix("-fp16"))
        .unwrap_or(leaf);
    if port > 0 {
        format!("{cleaned} ({port})")
    } else {
        cleaned.to_string()
    }
}

pub fn evaluate_discovered_quality(model_id: &str, lang: &str) -> &'static str {
    let lower = model_id.to_ascii_lowercase();
    let norm_lang = SpeechConfig::normalize_speech_language(lang);
    if lower.contains("large-v3") || lower.contains("whisper-large") {
        return "excellent";
    }
    if lower.contains("qwen3-asr")
        || lower.contains("qwen")
        || lower.contains("sensevoice")
        || lower.contains("funasr")
        || lower.contains("paraformer")
    {
        return match norm_lang.as_str() {
            "auto" | "zh-CN" | "zh-TW" | "en" => "excellent",
            _ => "good",
        };
    }
    "good"
}

pub fn evaluate_apple_quality(lang: &str) -> &'static str {
    let norm_lang = SpeechConfig::normalize_speech_language(lang);
    match norm_lang.as_str() {
        "auto" | "zh-CN" | "zh-TW" | "en" | "es" | "ru" => "good",
        _ => "good",
    }
}

pub fn evaluate_whisper_quality(spec: &LocalWhisperSpec, lang: &str) -> &'static str {
    let _norm_lang = SpeechConfig::normalize_speech_language(lang);
    spec.default_quality
}

fn resolve_active_preset_id(
    speech: &SpeechConfig,
    discovered: &[DiscoveredLocalService],
) -> String {
    if let Some(explicit) = speech
        .voice_preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if explicit == "apple-speech" && speech.voice_engine == "apple" {
            return explicit.to_string();
        }
        if speech.voice_engine == "local-whisper"
            && VoicePresetManager::local_whisper_spec(explicit).is_some()
        {
            return explicit.to_string();
        }
        if speech.voice_engine == "cloud-realtime"
            && VoicePresetManager::realtime_preset_spec(explicit).is_some()
        {
            return explicit.to_string();
        }
        if speech.voice_engine == "openai-compatible"
            && (VoicePresetManager::cloud_preset_spec(explicit).is_some()
                || discovered.iter().any(|d| d.id == explicit))
        {
            return explicit.to_string();
        }
    }

    match speech.voice_engine.as_str() {
        "apple" => "apple-speech".to_string(),
        "cloud-realtime" => {
            let provider = speech
                .realtime_provider
                .as_deref()
                .and_then(SpeechConfig::normalize_realtime_provider)
                .unwrap_or_else(|| "qwen-omni".to_string());
            SpeechConfig::realtime_preset_id_for_provider(&provider).to_string()
        }
        "local-whisper" => {
            if let Some(path) = speech.speech_model_path.as_deref() {
                for spec in WHISPER_CATALOG {
                    if path.ends_with(spec.file_name) {
                        return spec.id.to_string();
                    }
                }
            }
            "whisper-large-v3-turbo-q5_0".to_string()
        }
        _ => {
            let base = speech.speech_base_url.trim_end_matches('/');
            let model = speech.speech_model.trim();
            if let Some(svc) = discovered
                .iter()
                .find(|d| d.base_url.eq_ignore_ascii_case(base) && d.model_id == model)
            {
                return svc.id.clone();
            }
            if let Some(spec) = CLOUD_CATALOG.iter().find(|c| {
                !c.base_url.is_empty()
                    && c.base_url.eq_ignore_ascii_case(base)
                    && c.model_id == model
            }) {
                return spec.id.to_string();
            }
            "cloud-custom".to_string()
        }
    }
}

/// Pure-Rust RIFF/WAV decoder producing 16 kHz mono f32 samples in [-1.0, 1.0].
/// Gracefully handles PCM8/16/32, IEEE float32, WAVE_FORMAT_EXTENSIBLE, extra metadata chunks
/// (such as macOS `afconvert` `FLLR` chunks), multi-channel downmix, and linear resampling.
pub fn decode_wav_to_16k_mono_f32(wav: &[u8]) -> Result<Vec<f32>, String> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("invalid WAV header (expected RIFF/WAVE)".to_string());
    }

    let mut audio_format: Option<u16> = None;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut pcm_data: Option<&[u8]> = None;

    let mut offset = 12usize;
    while offset + 8 <= wav.len() {
        let chunk_id = &wav[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            wav[offset + 4],
            wav[offset + 5],
            wav[offset + 6],
            wav[offset + 7],
        ]) as usize;
        offset += 8;

        let available = wav.len().saturating_sub(offset);
        let data_len = chunk_size.min(available);
        let chunk_data = &wav[offset..offset + data_len];

        if chunk_id == b"fmt " {
            if chunk_data.len() < 16 {
                return Err("truncated WAV fmt chunk".to_string());
            }
            let raw_format = u16::from_le_bytes([chunk_data[0], chunk_data[1]]);
            channels = u16::from_le_bytes([chunk_data[2], chunk_data[3]]);
            sample_rate =
                u32::from_le_bytes([chunk_data[4], chunk_data[5], chunk_data[6], chunk_data[7]]);
            bits_per_sample = u16::from_le_bytes([chunk_data[14], chunk_data[15]]);
            let effective_format = if raw_format == 0xFFFE && chunk_data.len() >= 26 {
                // WAVE_FORMAT_EXTENSIBLE: first 2 bytes of SubFormat GUID carry format tag (1=PCM, 3=Float).
                u16::from_le_bytes([chunk_data[24], chunk_data[25]])
            } else {
                raw_format
            };
            audio_format = Some(effective_format);
        } else if chunk_id == b"data" {
            pcm_data = Some(chunk_data);
        }

        // Chunks are 2-byte aligned in RIFF.
        let padded = chunk_size + (chunk_size & 1);
        offset = offset.saturating_add(padded);
    }

    let fmt = audio_format.ok_or_else(|| "WAV missing fmt chunk".to_string())?;
    let data = pcm_data.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAV has invalid channel count or sample rate".to_string());
    }

    let ch = channels as usize;
    let mono: Vec<f32> = match (fmt, bits_per_sample) {
        (1, 16) => {
            let bytes_per_frame = ch * 2;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for frame in 0..frame_count {
                let mut sum = 0.0f32;
                let base = frame * bytes_per_frame;
                for c in 0..ch {
                    let i = base + c * 2;
                    let s = i16::from_le_bytes([data[i], data[i + 1]]);
                    sum += f32::from(s) / 32768.0;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        (1, 8) => {
            let bytes_per_frame = ch;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for frame in 0..frame_count {
                let mut sum = 0.0f32;
                let base = frame * bytes_per_frame;
                for c in 0..ch {
                    sum += (f32::from(data[base + c]) - 128.0) / 128.0;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        (1, 32) => {
            let bytes_per_frame = ch * 4;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for frame in 0..frame_count {
                let mut sum = 0.0f32;
                let base = frame * bytes_per_frame;
                for c in 0..ch {
                    let i = base + c * 4;
                    let s = i32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
                    sum += (s as f64 / 2_147_483_648.0) as f32;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        (3, 32) => {
            let bytes_per_frame = ch * 4;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for frame in 0..frame_count {
                let mut sum = 0.0f32;
                let base = frame * bytes_per_frame;
                for c in 0..ch {
                    let i = base + c * 4;
                    let s = f32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
                    sum += s.clamp(-1.0, 1.0);
                }
                out.push(sum / ch as f32);
            }
            out
        }
        _ => {
            return Err(format!(
                "unsupported WAV format (format={fmt}, bitsPerSample={bits_per_sample})"
            ));
        }
    };

    if sample_rate == 16_000 || mono.is_empty() {
        return Ok(mono);
    }

    Ok(resample_linear(&mono, sample_rate, 16_000))
}

fn resample_linear(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || src_rate == dst_rate {
        return input.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = src_pos.floor() as usize;
        let frac = (src_pos - idx as f64) as f32;
        if idx + 1 < input.len() {
            out.push(input[idx] * (1.0 - frac) + input[idx + 1] * frac);
        } else {
            out.push(*input.last().unwrap_or(&0.0));
        }
    }
    out
}

/// Parses OpenAI-compatible ASR responses across `application/json`, `application/x-ndjson`
/// (such as `mlx_audio.server` on `127.0.0.1:17861`), and `text/plain`.
pub fn parse_asr_response_text(raw: &str, content_type: Option<&str>) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let is_ndjson = content_type
        .map(|ct| ct.to_ascii_lowercase().contains("ndjson"))
        .unwrap_or(false);

    // Try standard single JSON object first (also covers single-line NDJSON).
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(text) = extract_text_from_json(&val)
    {
        return text.trim().to_string();
    }

    // Parse multi-line NDJSON (or SSE-style `data: {...}` lines if encountered).
    let mut accumulated = String::new();
    let mut matched_json_lines = 0usize;

    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let json_candidate = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        if json_candidate == "[DONE]" {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_candidate) {
            matched_json_lines += 1;
            if let Some(piece) = extract_text_from_json(&val) {
                let piece_trimmed = piece.trim();
                if piece_trimmed.is_empty() {
                    continue;
                }
                if accumulated.is_empty() {
                    accumulated.push_str(piece_trimmed);
                } else if piece_trimmed.starts_with(&accumulated) {
                    // Cumulative streaming frame (contains prior prefix + new tail).
                    accumulated = piece_trimmed.to_string();
                } else if accumulated.ends_with(piece_trimmed) {
                    // Duplicate final echo frame.
                    continue;
                } else {
                    if needs_space_between(&accumulated, piece_trimmed) {
                        accumulated.push(' ');
                    }
                    accumulated.push_str(piece_trimmed);
                }
            }
        }
    }

    if matched_json_lines > 0 {
        return accumulated.trim().to_string();
    }

    if is_ndjson {
        return String::new();
    }

    trimmed.to_string()
}

fn extract_text_from_json(val: &serde_json::Value) -> Option<String> {
    if let Some(t) = val.get("text").and_then(serde_json::Value::as_str) {
        return Some(t.to_string());
    }
    if let Some(t) = val.get("delta").and_then(serde_json::Value::as_str) {
        return Some(t.to_string());
    }
    if let Some(segs) = val.get("segments").and_then(serde_json::Value::as_array) {
        let mut joined = String::new();
        for seg in segs {
            if let Some(t) = seg.get("text").and_then(serde_json::Value::as_str) {
                let s = t.trim();
                if !s.is_empty() {
                    if !joined.is_empty() && needs_space_between(&joined, s) {
                        joined.push(' ');
                    }
                    joined.push_str(s);
                }
            }
        }
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

fn needs_space_between(left: &str, right: &str) -> bool {
    let Some(lc) = left.chars().last() else {
        return false;
    };
    let Some(rc) = right.chars().next() else {
        return false;
    };
    lc.is_ascii_alphanumeric() && rc.is_ascii_alphanumeric()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
