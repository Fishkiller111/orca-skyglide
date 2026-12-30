use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionMode {
    #[default]
    Preview,
    Background,
    Drive,
}

impl ExecutionMode {
    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "preview" => Some(Self::Preview),
            "background" => Some(Self::Background),
            "drive" => Some(Self::Drive),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Background => "background",
            Self::Drive => "drive",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PlannerProvider {
    #[default]
    Auto,
    AntigravityCli,
    ClaudeCli,
    CodexCli,
    GeminiCli,
    #[serde(rename = "openai-compatible", alias = "open-ai-compatible")]
    OpenAiCompatible,
}

impl PlannerProvider {
    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "antigravity-cli" | "antigravity" | "agy" => Some(Self::AntigravityCli),
            "claude-cli" | "claude" => Some(Self::ClaudeCli),
            "codex-cli" | "codex" => Some(Self::CodexCli),
            "gemini-cli" | "gemini" => Some(Self::GeminiCli),
            "openai-compatible" | "openai" | "byok" => Some(Self::OpenAiCompatible),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::AntigravityCli => "antigravity-cli",
            Self::ClaudeCli => "claude-cli",
            Self::CodexCli => "codex-cli",
            Self::GeminiCli => "gemini-cli",
            Self::OpenAiCompatible => "openai-compatible",
        }
    }

    pub fn is_cli(&self) -> bool {
        matches!(
            self,
            Self::AntigravityCli | Self::ClaudeCli | Self::CodexCli | Self::GeminiCli
        )
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Auto | Self::AntigravityCli => "gemini-4-hydrogen-low",
            Self::ClaudeCli => "sonnet",
            Self::CodexCli => "default",
            Self::GeminiCli => "gemini-2.5-flash",
            Self::OpenAiCompatible => "gpt-4.1-mini",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WarmSessionState {
    #[default]
    Disabled,
    Cold,
    Warming,
    Warm,
    Busy,
    Error,
}

impl WarmSessionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Cold => "cold",
            Self::Warming => "warming",
            Self::Warm => "warm",
            Self::Busy => "busy",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerConfig {
    pub provider: PlannerProvider,
    pub base_url: String,
    pub model: String,
    #[serde(skip_serializing)]
    pub api_key: Option<String>,
    pub reasoning_effort: Option<String>,
    pub timeout_ms: u64,
    pub max_rounds: usize,
    pub enable_vision_fallback: bool,
    pub enable_som_grid: bool,
    pub max_warm_turns: usize,
    pub warm_idle_timeout_secs: u64,
    pub auto_prewarm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agy_bin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orca_bin: Option<String>,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            provider: PlannerProvider::Auto,
            base_url: "https://api.openai.com/v1".to_string(),
            model: String::new(),
            api_key: None,
            reasoning_effort: None,
            timeout_ms: 45_000,
            max_rounds: 4,
            enable_vision_fallback: true,
            enable_som_grid: true,
            max_warm_turns: 10,
            warm_idle_timeout_secs: 900,
            auto_prewarm: true,
            agy_bin: None,
            orca_bin: None,
        }
    }
}

impl PlannerConfig {
    pub fn has_openai_credentials(&self) -> bool {
        self.api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
            || self.is_local_openai_url()
    }

    pub fn is_local_openai_url(&self) -> bool {
        self.base_url.starts_with("http://127.0.0.1")
            || self.base_url.starts_with("http://localhost")
    }

    pub fn effective_model_for(&self, resolved: PlannerProvider) -> String {
        let trimmed = self.model.trim();
        if !trimmed.is_empty() {
            trimmed.to_string()
        } else {
            resolved.default_model().to_string()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyConfig {
    pub default_mode: ExecutionMode,
    #[serde(default = "default_agent_mode")]
    pub agent_default_mode: ExecutionMode,
    pub yield_on_mouse_move: bool,
    pub mouse_takeover_threshold_px: f64,
    pub block_sensitive_actions: bool,
    pub block_secure_fields: bool,
    pub allow_raw_coordinates_in_safe_mode: bool,
    pub interactive_approval: bool,
    pub approval_timeout_ms: u64,
}

fn default_agent_mode() -> ExecutionMode {
    ExecutionMode::Background
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            default_mode: ExecutionMode::Preview,
            agent_default_mode: ExecutionMode::Background,
            yield_on_mouse_move: true,
            mouse_takeover_threshold_px: 28.0,
            block_sensitive_actions: true,
            block_secure_fields: true,
            allow_raw_coordinates_in_safe_mode: false,
            interactive_approval: true,
            approval_timeout_ms: 30_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechConfig {
    pub overlay_enabled: bool,
    pub voice_engine: String,
    pub voice_preset_id: Option<String>,
    pub speech_language: String,
    pub speech_base_url: String,
    pub speech_model: String,
    pub speech_model_path: Option<String>,
    #[serde(skip_serializing)]
    pub speech_api_key: Option<String>,
    pub realtime_provider: Option<String>,
    pub realtime_base_url: Option<String>,
    pub realtime_model: Option<String>,
    pub realtime_voice: Option<String>,
    pub realtime_audio_output: bool,
    #[serde(skip_serializing)]
    pub realtime_api_key: Option<String>,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        Self {
            overlay_enabled: true,
            voice_engine: "apple".to_string(),
            voice_preset_id: Some("apple-speech".to_string()),
            speech_language: "auto".to_string(),
            speech_base_url: "http://127.0.0.1:8000/v1".to_string(),
            speech_model: "Qwen3-ASR-0.6B".to_string(),
            speech_model_path: None,
            speech_api_key: None,
            realtime_provider: None,
            realtime_base_url: None,
            realtime_model: None,
            realtime_voice: None,
            realtime_audio_output: true,
            realtime_api_key: None,
        }
    }
}

impl SpeechConfig {
    pub fn normalize_voice_engine(raw: &str) -> String {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local-whisper" | "local_whisper" | "whisper-local" | "whisper-rs" => {
                "local-whisper".to_string()
            }
            "cloud-realtime" | "cloud_realtime" | "realtime" => "cloud-realtime".to_string(),
            "openai-compatible" | "openai" | "qwen" | "qwen3-asr" | "whisper" => {
                "openai-compatible".to_string()
            }
            _ => "apple".to_string(),
        }
    }

    pub fn normalize_realtime_provider(raw: &str) -> Option<String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "qwen-omni" | "qwen_omni" | "realtime-qwen-omni" | "qwen" | "dashscope" => {
                Some("qwen-omni".to_string())
            }
            "gemini-live" | "gemini_live" | "realtime-gemini-live" | "gemini" => {
                Some("gemini-live".to_string())
            }
            "openai" | "openai-realtime" | "realtime-openai" => Some("openai".to_string()),
            _ => None,
        }
    }

    pub fn realtime_preset_id_for_provider(provider: &str) -> &'static str {
        match provider {
            "gemini-live" => "realtime-gemini-live",
            "openai" => "realtime-openai",
            _ => "realtime-qwen-omni",
        }
    }

    pub fn normalize_speech_language(raw: &str) -> String {
        let cleaned = raw.trim().replace('_', "-").to_ascii_lowercase();
        if cleaned.is_empty() || cleaned == "auto" {
            return "auto".to_string();
        }
        if cleaned.starts_with("zh") {
            if cleaned.contains("tw")
                || cleaned.contains("hant")
                || cleaned.contains("hk")
                || cleaned.contains("mo")
            {
                return "zh-TW".to_string();
            }
            return "zh-CN".to_string();
        }
        if cleaned == "en" || cleaned.starts_with("en-") {
            return "en".to_string();
        }
        if cleaned == "es" || cleaned.starts_with("es-") {
            return "es".to_string();
        }
        if cleaned == "ru" || cleaned.starts_with("ru-") {
            return "ru".to_string();
        }
        "auto".to_string()
    }

    pub fn whisper_language_code(&self) -> Option<&'static str> {
        match self.speech_language.as_str() {
            "zh-CN" | "zh-TW" => Some("zh"),
            "en" => Some("en"),
            "es" => Some("es"),
            "ru" => Some("ru"),
            _ => None,
        }
    }

    pub fn effective_preset_id(&self) -> String {
        if let Some(id) = self
            .voice_preset_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return id.to_string();
        }
        match self.voice_engine.as_str() {
            "apple" => "apple-speech".to_string(),
            "local-whisper" => "whisper-large-v3-turbo-q5_0".to_string(),
            "cloud-realtime" => {
                let provider = self
                    .realtime_provider
                    .as_deref()
                    .and_then(Self::normalize_realtime_provider)
                    .unwrap_or_else(|| "qwen-omni".to_string());
                Self::realtime_preset_id_for_provider(&provider).to_string()
            }
            _ => "cloud-custom".to_string(),
        }
    }

    pub fn active_voice_label(&self) -> String {
        let preset_id = self.voice_preset_id.as_deref().unwrap_or("");
        match self.voice_engine.as_str() {
            "apple" => "Apple SpeechAnalyzer".to_string(),
            "local-whisper" => match preset_id {
                "whisper-large-v3-turbo-q5_0" => "Whisper Large v3 Turbo (Metal)".to_string(),
                "whisper-small-q5_1" => "Whisper Small (Metal)".to_string(),
                "whisper-tiny-q5_1" => "Whisper Tiny (Metal)".to_string(),
                _ => {
                    if self.speech_model.trim().is_empty() {
                        "Local Whisper (Metal)".to_string()
                    } else {
                        format!("{} (Metal)", self.speech_model.trim())
                    }
                }
            },
            "cloud-realtime" => {
                let provider = self
                    .realtime_provider
                    .as_deref()
                    .and_then(Self::normalize_realtime_provider)
                    .or_else(|| Self::normalize_realtime_provider(preset_id))
                    .unwrap_or_else(|| "qwen-omni".to_string());
                match provider.as_str() {
                    "gemini-live" => "Gemini Live".to_string(),
                    "openai" => "OpenAI Realtime".to_string(),
                    _ => "Qwen-Omni Realtime".to_string(),
                }
            }
            _ => match preset_id {
                "cloud-groq-whisper-v3-turbo" => "Groq Whisper Large v3 Turbo".to_string(),
                "cloud-openai-gpt4o-mini-transcribe" => "OpenAI GPT-4o Mini Transcribe".to_string(),
                "cloud-openai-whisper-1" => "OpenAI Whisper-1".to_string(),
                _ => {
                    let short_model = self
                        .speech_model
                        .rsplit('/')
                        .next()
                        .unwrap_or(self.speech_model.as_str())
                        .trim();
                    let short_model = short_model
                        .strip_suffix("-8bit")
                        .or_else(|| short_model.strip_suffix("-4bit"))
                        .or_else(|| short_model.strip_suffix("-fp16"))
                        .unwrap_or(short_model);
                    let short_model = if short_model.is_empty() {
                        "OpenAI-Compatible ASR"
                    } else {
                        short_model
                    };
                    if let Some(port) = extract_loopback_port(&self.speech_base_url) {
                        format!("{short_model} ({port})")
                    } else {
                        short_model.to_string()
                    }
                }
            },
        }
    }

    pub fn has_api_key(&self) -> bool {
        self.speech_api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
    }

    pub fn has_realtime_api_key(&self) -> bool {
        self.realtime_api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
    }
}

pub fn extract_loopback_port(base_url: &str) -> Option<u16> {
    let rest = base_url
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| base_url.strip_prefix("http://localhost:"))
        .or_else(|| base_url.strip_prefix("https://127.0.0.1:"))
        .or_else(|| base_url.strip_prefix("https://localhost:"))?;
    let port_part = rest.split('/').next()?;
    port_part.parse::<u16>().ok()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeConfig {
    pub host: String,
    pub port: u16,
    #[serde(skip_serializing)]
    pub control_token: Option<String>,
    pub planner: PlannerConfig,
    pub safety: SafetyConfig,
    pub speech: SpeechConfig,
    pub default_max_nodes: usize,
    pub expanded_max_nodes: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 17420,
            control_token: None,
            planner: PlannerConfig::default(),
            safety: SafetyConfig::default(),
            speech: SpeechConfig::default(),
            default_max_nodes: 1200,
            expanded_max_nodes: 4000,
        }
    }
}

pub fn is_bundled_engine() -> bool {
    // On macOS current_exe() may report the CLI symlink instead of the actual binary.
    std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .is_ok_and(|path| path.ends_with("Contents/Helpers/skyglide-daemon"))
}

pub fn is_standalone() -> bool {
    std::env::var("SKYGLIDE_STANDALONE").as_deref() == Ok("1")
}

impl RuntimeConfig {
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(host) = std::env::var("SKYGLIDE_HOST")
            && !host.trim().is_empty()
        {
            cfg.host = host;
        }
        if let Ok(port_str) = std::env::var("SKYGLIDE_PORT")
            && let Ok(port) = port_str.parse::<u16>()
        {
            cfg.port = port;
        }
        if let Ok(token) = std::env::var("SKYGLIDE_CONTROL_TOKEN")
            && !token.trim().is_empty()
        {
            cfg.control_token = Some(token);
        }
        if let Ok(mode) = std::env::var("SKYGLIDE_DEFAULT_MODE")
            && let Some(parsed) = ExecutionMode::parse_str(&mode)
        {
            cfg.safety.default_mode = parsed;
        }
        if let Ok(agent_mode) = std::env::var("SKYGLIDE_AGENT_DEFAULT_MODE")
            && let Some(parsed) = ExecutionMode::parse_str(&agent_mode)
        {
            cfg.safety.agent_default_mode = parsed;
        }
        if let Ok(provider) = std::env::var("SKYGLIDE_PLANNER_PROVIDER")
            && let Some(parsed) = PlannerProvider::parse_str(&provider)
        {
            cfg.planner.provider = parsed;
        }
        if let Ok(url) = std::env::var("SKYGLIDE_PLANNER_BASE_URL")
            && !url.trim().is_empty()
        {
            cfg.planner.base_url = url.trim().trim_end_matches('/').to_string();
        }
        if let Ok(model) = std::env::var("SKYGLIDE_PLANNER_MODEL") {
            cfg.planner.model = model.trim().to_string();
        }
        if let Ok(key) =
            std::env::var("SKYGLIDE_PLANNER_API_KEY").or_else(|_| std::env::var("OPENAI_API_KEY"))
            && !key.trim().is_empty()
        {
            cfg.planner.api_key = Some(key);
        }
        if let Ok(effort) = std::env::var("SKYGLIDE_REASONING_EFFORT")
            && !effort.trim().is_empty()
        {
            cfg.planner.reasoning_effort = Some(effort);
        }
        if let Ok(vision) = std::env::var("SKYGLIDE_ENABLE_VISION_FALLBACK") {
            cfg.planner.enable_vision_fallback = !matches!(
                vision.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(som_grid) = std::env::var("SKYGLIDE_ENABLE_SOM_GRID") {
            cfg.planner.enable_som_grid = !matches!(
                som_grid.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(yield_mouse) = std::env::var("SKYGLIDE_YIELD_ON_MOUSE_MOVE") {
            cfg.safety.yield_on_mouse_move = !matches!(
                yield_mouse.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(approval) = std::env::var("SKYGLIDE_INTERACTIVE_APPROVAL") {
            cfg.safety.interactive_approval = !matches!(
                approval.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(timeout_str) = std::env::var("SKYGLIDE_APPROVAL_TIMEOUT_MS")
            && let Ok(parsed) = timeout_str.parse::<u64>()
        {
            cfg.safety.approval_timeout_ms = parsed.clamp(5_000, 120_000);
        }
        if let Ok(agy_bin) = std::env::var("SKYGLIDE_AGY_BIN")
            && !agy_bin.trim().is_empty()
        {
            cfg.planner.agy_bin = Some(agy_bin.trim().to_string());
        }
        if let Ok(orca_bin) = std::env::var("SKYGLIDE_ORCA_BIN")
            && !orca_bin.trim().is_empty()
        {
            cfg.planner.orca_bin = Some(orca_bin.trim().to_string());
        }
        if let Ok(turns) = std::env::var("SKYGLIDE_MAX_WARM_TURNS")
            && let Ok(parsed) = turns.parse::<usize>()
        {
            cfg.planner.max_warm_turns = parsed.clamp(1, 50);
        }
        if let Ok(prewarm) = std::env::var("SKYGLIDE_AUTO_PREWARM") {
            cfg.planner.auto_prewarm = !matches!(
                prewarm.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(overlay) = std::env::var("SKYGLIDE_OVERLAY_ENABLED") {
            cfg.speech.overlay_enabled = !matches!(
                overlay.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(engine) = std::env::var("SKYGLIDE_VOICE_ENGINE")
            && !engine.trim().is_empty()
        {
            cfg.speech.voice_engine = SpeechConfig::normalize_voice_engine(&engine);
        }
        if let Ok(preset_id) = std::env::var("SKYGLIDE_VOICE_PRESET_ID")
            && !preset_id.trim().is_empty()
        {
            cfg.speech.voice_preset_id = Some(preset_id.trim().to_string());
        }
        if let Ok(lang) = std::env::var("SKYGLIDE_SPEECH_LANGUAGE")
            && !lang.trim().is_empty()
        {
            cfg.speech.speech_language = SpeechConfig::normalize_speech_language(&lang);
        }
        if let Ok(url) = std::env::var("SKYGLIDE_SPEECH_BASE_URL")
            && !url.trim().is_empty()
        {
            cfg.speech.speech_base_url = url.trim().trim_end_matches('/').to_string();
        }
        if let Ok(model) = std::env::var("SKYGLIDE_SPEECH_MODEL")
            && !model.trim().is_empty()
        {
            cfg.speech.speech_model = model.trim().to_string();
        }
        if let Ok(model_path) = std::env::var("SKYGLIDE_SPEECH_MODEL_PATH")
            && !model_path.trim().is_empty()
        {
            cfg.speech.speech_model_path = Some(model_path.trim().to_string());
        }
        if let Ok(key) = std::env::var("SKYGLIDE_SPEECH_API_KEY")
            && !key.trim().is_empty()
        {
            cfg.speech.speech_api_key = Some(key.trim().to_string());
        }
        if let Ok(provider) = std::env::var("SKYGLIDE_REALTIME_PROVIDER")
            && let Some(norm) = SpeechConfig::normalize_realtime_provider(&provider)
        {
            cfg.speech.realtime_provider = Some(norm);
        }
        if let Ok(url) = std::env::var("SKYGLIDE_REALTIME_BASE_URL")
            && !url.trim().is_empty()
        {
            cfg.speech.realtime_base_url = Some(url.trim().to_string());
        }
        if let Ok(model) = std::env::var("SKYGLIDE_REALTIME_MODEL")
            && !model.trim().is_empty()
        {
            cfg.speech.realtime_model = Some(model.trim().to_string());
        }
        if let Ok(voice) = std::env::var("SKYGLIDE_REALTIME_VOICE")
            && !voice.trim().is_empty()
        {
            cfg.speech.realtime_voice = Some(voice.trim().to_string());
        }
        if let Ok(audio_out) = std::env::var("SKYGLIDE_REALTIME_AUDIO_OUTPUT") {
            cfg.speech.realtime_audio_output = !matches!(
                audio_out.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no"
            );
        }
        if let Ok(key) = std::env::var("SKYGLIDE_REALTIME_API_KEY")
            && !key.trim().is_empty()
        {
            cfg.speech.realtime_api_key = Some(key.trim().to_string());
        }
        cfg
    }
}

#[derive(Debug, Clone, Default)]
pub struct PlannerRuntimeStatus {
    pub resolved_provider: PlannerProvider,
    pub account_label: Option<String>,
    pub effective_model: String,
    pub available_models: Vec<String>,
    pub warm_session_state: WarmSessionState,
    pub warm_session_turns: usize,
    pub warm_session_error: Option<String>,
    pub planner_ready: bool,
}

/// Safe public view of runtime config (never exposes secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicConfigView {
    pub host: String,
    pub port: u16,
    pub default_mode: ExecutionMode,
    pub agent_default_mode: ExecutionMode,
    pub planner_provider: PlannerProvider,
    pub resolved_planner_provider: PlannerProvider,
    pub account_label: Option<String>,
    pub planner_base_url: String,
    pub planner_model: String,
    pub configured_planner_model: String,
    pub available_models: Vec<String>,
    pub warm_session_state: WarmSessionState,
    pub warm_session_turns: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warm_session_error: Option<String>,
    pub planner_ready: bool,
    pub reasoning_effort: Option<String>,
    pub timeout_ms: u64,
    pub max_rounds: usize,
    pub enable_vision_fallback: bool,
    pub enable_som_grid: bool,
    pub yield_on_mouse_move: bool,
    pub block_sensitive_actions: bool,
    pub interactive_approval: bool,
    pub approval_timeout_ms: u64,
    pub overlay_enabled: bool,
    pub voice_engine: String,
    pub voice_preset_id: Option<String>,
    pub speech_language: String,
    pub speech_base_url: String,
    pub speech_model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model_path: Option<String>,
    pub active_voice_label: String,
    pub speech_has_api_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub realtime_voice: Option<String>,
    pub realtime_audio_output: bool,
    pub realtime_has_api_key: bool,
}

impl PublicConfigView {
    pub fn from_runtime(c: &RuntimeConfig, runtime: &PlannerRuntimeStatus) -> Self {
        let effective_model = if runtime.effective_model.is_empty() {
            c.planner.effective_model_for(runtime.resolved_provider)
        } else {
            runtime.effective_model.clone()
        };
        Self {
            host: c.host.clone(),
            port: c.port,
            default_mode: c.safety.default_mode,
            agent_default_mode: c.safety.agent_default_mode,
            planner_provider: c.planner.provider,
            resolved_planner_provider: runtime.resolved_provider,
            account_label: runtime.account_label.clone(),
            planner_base_url: c.planner.base_url.clone(),
            planner_model: effective_model,
            configured_planner_model: c.planner.model.clone(),
            available_models: runtime.available_models.clone(),
            warm_session_state: runtime.warm_session_state,
            warm_session_turns: runtime.warm_session_turns,
            warm_session_error: runtime.warm_session_error.clone(),
            planner_ready: runtime.planner_ready,
            reasoning_effort: c.planner.reasoning_effort.clone(),
            timeout_ms: c.planner.timeout_ms,
            max_rounds: c.planner.max_rounds,
            enable_vision_fallback: c.planner.enable_vision_fallback,
            enable_som_grid: c.planner.enable_som_grid,
            yield_on_mouse_move: c.safety.yield_on_mouse_move,
            block_sensitive_actions: c.safety.block_sensitive_actions,
            interactive_approval: c.safety.interactive_approval,
            approval_timeout_ms: c.safety.approval_timeout_ms,
            overlay_enabled: c.speech.overlay_enabled,
            voice_engine: c.speech.voice_engine.clone(),
            voice_preset_id: Some(c.speech.effective_preset_id()),
            speech_language: c.speech.speech_language.clone(),
            speech_base_url: c.speech.speech_base_url.clone(),
            speech_model: c.speech.speech_model.clone(),
            speech_model_path: c.speech.speech_model_path.clone(),
            active_voice_label: c.speech.active_voice_label(),
            speech_has_api_key: c.speech.has_api_key(),
            realtime_provider: c.speech.realtime_provider.clone(),
            realtime_base_url: c.speech.realtime_base_url.clone(),
            realtime_model: c.speech.realtime_model.clone(),
            realtime_voice: c.speech.realtime_voice.clone(),
            realtime_audio_output: c.speech.realtime_audio_output,
            realtime_has_api_key: c.speech.has_realtime_api_key(),
        }
    }
}

impl From<&RuntimeConfig> for PublicConfigView {
    fn from(c: &RuntimeConfig) -> Self {
        let resolved = match c.planner.provider {
            PlannerProvider::Auto => PlannerProvider::OpenAiCompatible,
            other => other,
        };
        let ready = c.planner.has_openai_credentials();
        Self::from_runtime(
            c,
            &PlannerRuntimeStatus {
                resolved_provider: resolved,
                account_label: if resolved == PlannerProvider::OpenAiCompatible {
                    Some("OpenAI-Compatible API".to_string())
                } else {
                    None
                },
                effective_model: c.planner.effective_model_for(resolved),
                available_models: Vec::new(),
                warm_session_state: WarmSessionState::Disabled,
                warm_session_turns: 0,
                warm_session_error: None,
                planner_ready: ready,
            },
        )
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConfigUpdatePatch {
    pub default_mode: Option<ExecutionMode>,
    pub agent_default_mode: Option<ExecutionMode>,
    pub planner_provider: Option<PlannerProvider>,
    pub planner_base_url: Option<String>,
    pub planner_model: Option<String>,
    pub planner_api_key: Option<String>,
    pub clear_planner_api_key: Option<bool>,
    pub reasoning_effort: Option<String>,
    pub timeout_ms: Option<u64>,
    pub max_rounds: Option<usize>,
    pub enable_vision_fallback: Option<bool>,
    pub enable_som_grid: Option<bool>,
    pub yield_on_mouse_move: Option<bool>,
    pub block_sensitive_actions: Option<bool>,
    pub interactive_approval: Option<bool>,
    pub approval_timeout_ms: Option<u64>,
    pub max_warm_turns: Option<usize>,
    pub overlay_enabled: Option<bool>,
    pub voice_engine: Option<String>,
    pub voice_preset_id: Option<String>,
    pub speech_language: Option<String>,
    pub speech_base_url: Option<String>,
    pub speech_model: Option<String>,
    pub speech_model_path: Option<String>,
    pub speech_api_key: Option<String>,
    pub clear_speech_api_key: Option<bool>,
    pub realtime_provider: Option<String>,
    pub realtime_base_url: Option<String>,
    pub realtime_model: Option<String>,
    pub realtime_voice: Option<String>,
    pub realtime_audio_output: Option<bool>,
    pub realtime_api_key: Option<String>,
    pub clear_realtime_api_key: Option<bool>,
}

pub type SharedConfig = Arc<RwLock<RuntimeConfig>>;

pub async fn apply_config_patch_raw(
    shared: &SharedConfig,
    patch: ConfigUpdatePatch,
) -> RuntimeConfig {
    let mut cfg = shared.write().await;
    if let Some(mode) = patch.default_mode {
        cfg.safety.default_mode = mode;
    }
    if let Some(agent_mode) = patch.agent_default_mode {
        cfg.safety.agent_default_mode = agent_mode;
    }
    if let Some(provider) = patch.planner_provider {
        cfg.planner.provider = provider;
    }
    if let Some(url) = patch.planner_base_url
        && !url.trim().is_empty()
    {
        cfg.planner.base_url = url.trim().trim_end_matches('/').to_string();
    }
    if let Some(model) = patch.planner_model {
        cfg.planner.model = model.trim().to_string();
    }
    if patch.clear_planner_api_key.unwrap_or(false) {
        cfg.planner.api_key = None;
    } else if let Some(key) = patch.planner_api_key {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            cfg.planner.api_key = Some(trimmed);
        }
    }
    if let Some(effort) = patch.reasoning_effort {
        let trimmed = effort.trim().to_string();
        cfg.planner.reasoning_effort = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }
    if let Some(timeout) = patch.timeout_ms {
        cfg.planner.timeout_ms = timeout.clamp(2_000, 180_000);
    }
    if let Some(rounds) = patch.max_rounds {
        cfg.planner.max_rounds = rounds.clamp(1, 12);
    }
    if let Some(v) = patch.enable_vision_fallback {
        cfg.planner.enable_vision_fallback = v;
    }
    if let Some(s) = patch.enable_som_grid {
        cfg.planner.enable_som_grid = s;
    }
    if let Some(y) = patch.yield_on_mouse_move {
        cfg.safety.yield_on_mouse_move = y;
    }
    if let Some(b) = patch.block_sensitive_actions {
        cfg.safety.block_sensitive_actions = b;
    }
    if let Some(ia) = patch.interactive_approval {
        cfg.safety.interactive_approval = ia;
    }
    if let Some(timeout) = patch.approval_timeout_ms {
        cfg.safety.approval_timeout_ms = timeout.clamp(5_000, 120_000);
    }
    if let Some(turns) = patch.max_warm_turns {
        cfg.planner.max_warm_turns = turns.clamp(1, 50);
    }
    if let Some(enabled) = patch.overlay_enabled {
        cfg.speech.overlay_enabled = enabled;
    }
    if let Some(engine) = patch.voice_engine
        && !engine.trim().is_empty()
    {
        cfg.speech.voice_engine = SpeechConfig::normalize_voice_engine(&engine);
    }
    if let Some(preset_id) = patch.voice_preset_id {
        let trimmed = preset_id.trim();
        cfg.speech.voice_preset_id = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(lang) = patch.speech_language
        && !lang.trim().is_empty()
    {
        cfg.speech.speech_language = SpeechConfig::normalize_speech_language(&lang);
    }
    if let Some(url) = patch.speech_base_url
        && !url.trim().is_empty()
    {
        cfg.speech.speech_base_url = url.trim().trim_end_matches('/').to_string();
    }
    if let Some(model) = patch.speech_model
        && !model.trim().is_empty()
    {
        cfg.speech.speech_model = model.trim().to_string();
    }
    if let Some(model_path) = patch.speech_model_path {
        let trimmed = model_path.trim();
        cfg.speech.speech_model_path = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if patch.clear_speech_api_key.unwrap_or(false) {
        cfg.speech.speech_api_key = None;
    } else if let Some(key) = patch.speech_api_key {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            cfg.speech.speech_api_key = Some(trimmed);
        }
    }
    if let Some(provider) = patch.realtime_provider {
        let trimmed = provider.trim();
        if trimmed.is_empty() {
            cfg.speech.realtime_provider = None;
        } else if let Some(norm) = SpeechConfig::normalize_realtime_provider(trimmed) {
            cfg.speech.realtime_provider = Some(norm);
        }
    }
    if let Some(url) = patch.realtime_base_url {
        let trimmed = url.trim();
        cfg.speech.realtime_base_url = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(model) = patch.realtime_model {
        let trimmed = model.trim();
        cfg.speech.realtime_model = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(voice) = patch.realtime_voice {
        let trimmed = voice.trim();
        cfg.speech.realtime_voice = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(audio_output) = patch.realtime_audio_output {
        cfg.speech.realtime_audio_output = audio_output;
    }
    if patch.clear_realtime_api_key.unwrap_or(false) {
        cfg.speech.realtime_api_key = None;
    } else if let Some(key) = patch.realtime_api_key {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            cfg.speech.realtime_api_key = Some(trimmed);
        }
    }
    cfg.clone()
}

pub async fn apply_config_patch(
    shared: &SharedConfig,
    patch: ConfigUpdatePatch,
) -> PublicConfigView {
    let cfg = apply_config_patch_raw(shared, patch).await;
    PublicConfigView::from(&cfg)
}
