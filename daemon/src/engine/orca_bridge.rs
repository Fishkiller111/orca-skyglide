use crate::engine::executor::{EngineEvent, SkyGlideEngine};
use crate::engine::snapshot::Snapshot;
use crate::engine::som::{
    DecodedRgbaImage, decode_png_rgba, encode_jpeg_rgba, resize_rgba_max_width,
};
use crate::platform::macos_ocr::{observations_to_all_matches, recognize_image_bytes};
use crate::platform::{ObserveOptions, Rect, TargetSelector, WindowInfo};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::process::Command;

pub const DEFAULT_ORCA_CLI_TIMEOUT: Duration = Duration::from_secs(25);
pub const HANDOFF_OCR_TIMEOUT: Duration = Duration::from_secs(8);
pub const MAX_HANDOFF_PNG_BYTES: usize = 1_400_000;
pub const MAX_HANDOFF_LONGEST_EDGE: u32 = 1920;
pub const HANDOFF_JPEG_QUALITY: u8 = 90;
pub const MAX_HANDOFF_FILES: usize = 15;
pub const MAX_HANDOFF_TOTAL_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_HANDOFF_PROMPT_CHARS: usize = 14_000;
pub const MAX_HANDOFF_OCR_CHARS: usize = 2_500;
pub const MAX_HANDOFF_AX_CHARS: usize = 1_200;
pub const MAX_AGENT_REPLY_CHARS: usize = 2_400;
pub const DEFAULT_AGENT_LIST_LIMIT: usize = 20;
pub const DEFAULT_AGENT_READ_LIMIT: usize = 12;

fn default_true() -> bool {
    true
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct OrcaBridgeConfig {
    pub orca_bin_override: Option<PathBuf>,
    pub handoffs_dir_override: Option<PathBuf>,
    pub cli_timeout: Duration,
}

impl Default for OrcaBridgeConfig {
    fn default() -> Self {
        Self {
            orca_bin_override: None,
            handoffs_dir_override: None,
            cli_timeout: DEFAULT_ORCA_CLI_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OrcaBridge {
    pub config: OrcaBridgeConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAgentInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSummary {
    pub id: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_activity_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_owned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_main_worktree: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_worktree_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_worktree: Option<String>,
}

impl WorkspaceSummary {
    pub fn cli_selector(&self) -> String {
        if let Some(addr) = self
            .address_worktree
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return addr.to_string();
        }
        let id_trimmed = self.id.trim();
        if id_trimmed.starts_with("folder:") {
            return id_trimmed.to_string();
        }
        if let Some(p) = self
            .path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return format!("path:{p}");
        }
        format!("id:{id_trimmed}")
    }

    pub fn human_label(&self) -> String {
        let base = self
            .path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let dn = self.display_name.trim();
        if let Some(b) = base {
            if dn.is_empty() || dn.eq_ignore_ascii_case("main") || dn.eq_ignore_ascii_case("master")
            {
                return if dn.is_empty() {
                    b.to_string()
                } else {
                    format!("{b} ({dn})")
                };
            }
            if !dn.eq_ignore_ascii_case(b) {
                return format!("{b} / {dn}");
            }
            return b.to_string();
        }
        if !dn.is_empty() {
            dn.to_string()
        } else {
            self.id.clone()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatSummary {
    pub orca_session_id: String,
    pub kind: String,
    pub agent: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_assistant_message: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentListResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_workspace: Option<WorkspaceSummary>,
    pub agents: Vec<AgentChatSummary>,
    pub count: usize,
    pub installed_agents: Vec<InstalledAgentInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffDelivery {
    NewChat,
    ActiveChat,
    Session,
}

impl HandoffDelivery {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NewChat => "new_chat",
            Self::ActiveChat => "active_chat",
            Self::Session => "session",
        }
    }

    pub fn parse_lossy(raw: Option<&str>, has_session_target: bool) -> Self {
        match raw
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase().replace('-', "_"))
            .as_deref()
        {
            Some("active_chat" | "active" | "current" | "current_chat") => Self::ActiveChat,
            Some("session" | "existing" | "target" | "targeted") => Self::Session,
            Some("new_chat" | "new" | "launch") => Self::NewChat,
            Some(_) => Self::NewChat,
            None => {
                if has_session_target {
                    Self::Session
                } else {
                    Self::NewChat
                }
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffRequest {
    pub prompt: String,
    #[serde(default, alias = "delivery_mode")]
    pub delivery: Option<String>,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default, alias = "session_query")]
    pub session_query: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default = "default_true", alias = "attach_screen")]
    pub attach_screen: bool,
    #[serde(default = "default_true", alias = "include_ocr")]
    pub include_ocr: bool,
    #[serde(default = "default_true")]
    pub focus: bool,
    #[serde(default, alias = "screen_notes")]
    pub screen_notes: Option<String>,
    #[serde(default)]
    pub now: bool,
}

impl Default for AgentHandoffRequest {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            delivery: None,
            session_id: None,
            session_query: None,
            workspace: None,
            agent: None,
            app: None,
            attach_screen: true,
            include_ocr: true,
            focus: true,
            screen_notes: None,
            now: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffSummary {
    pub delivery: String,
    pub agent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_path: Option<String>,
    pub prompt_preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    pub screenshot_attached: bool,
    pub ocr_attached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    pub workspace_fallback: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    pub handed_off_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffResult {
    pub ok: bool,
    pub status: String,
    pub delivery: String,
    pub agent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    pub screenshot_attached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_bytes: Option<usize>,
    pub ocr_attached: bool,
    pub ocr_chars: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_window: Option<String>,
    pub focused: bool,
    pub workspace_fallback: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    pub elapsed_ms: u64,
    pub summary: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentReadRequest {
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default, alias = "session_query")]
    pub session_query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentReadResult {
    pub ok: bool,
    pub status: String,
    pub session_id: String,
    pub kind: String,
    pub agent: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub has_assistant_reply: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_assistant_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_user_prompt: Option<String>,
    pub entry_count: usize,
    pub limited: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Default)]
struct CapturedScreenEvidence {
    screenshot_path: Option<String>,
    screenshot_bytes: Option<usize>,
    source_app: Option<String>,
    source_window: Option<String>,
    ocr_excerpt: Option<String>,
    ax_excerpt: Option<String>,
    captured_at_ms: u64,
    capture_note: Option<String>,
}

/// Resolves the Orca CLI binary path in strict priority order:
/// 1. `SKYGLIDE_ORCA_BIN` (test override)
/// 2. `ORCA_CLI_COMMAND`
/// 3. `orca` on `PATH`
/// 4. `/Applications/Orca.app/Contents/Resources/bin/orca`
pub fn resolve_orca_bin() -> Result<PathBuf, String> {
    resolve_orca_bin_with_override(None)
}

fn resolve_orca_bin_with_override(override_bin: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = override_bin
        && !p.as_os_str().is_empty()
    {
        return Ok(p.to_path_buf());
    }
    if let Ok(raw) = std::env::var("SKYGLIDE_ORCA_BIN") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Ok(raw) = std::env::var("ORCA_CLI_COMMAND") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("orca");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    let app_bin = PathBuf::from("/Applications/Orca.app/Contents/Resources/bin/orca");
    if app_bin.is_file() {
        return Ok(app_bin);
    }
    Err(
        "Orca CLI binary not found (checked SKYGLIDE_ORCA_BIN, ORCA_CLI_COMMAND, PATH, and /Applications/Orca.app/Contents/Resources/bin/orca)"
            .to_string(),
    )
}

pub fn default_handoffs_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("SKYGLIDE_HANDOFFS_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home)
        .join("Library")
        .join("Caches")
        .join("orca-skyglide")
        .join("handoffs")
}

/// Picks the default installed agent ID:
/// 1. First entry with `default == true`
/// 2. Else `"antigravity"` if installed
/// 3. Else `"claude"` or `"codex"` if installed
/// 4. Else first entry in `installed`
pub fn select_default_agent(installed: &[InstalledAgentInfo]) -> Option<String> {
    if let Some(a) = installed.iter().find(|a| a.default) {
        return Some(a.id.clone());
    }
    for preferred in ["antigravity", "claude", "codex"] {
        if let Some(a) = installed
            .iter()
            .find(|a| a.id.eq_ignore_ascii_case(preferred))
        {
            return Some(a.id.clone());
        }
    }
    installed.first().map(|a| a.id.clone())
}

fn clip_chars(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let trimmed = input.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn is_orca_or_skyglide_app(app_name: &str) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
    lower == "orca"
        || lower.starts_with("orca ")
        || lower == "skyglide"
        || lower == "skyglide overlay"
        || lower == "skyglideoverlay"
        || lower == "window server"
        || lower == "dock"
        || lower == "control center"
        || lower == "notification center"
        || lower == "systemuiserver"
        || lower == "spotlight"
}

fn is_skyglide_or_system_overlay(app_name: &str) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
    lower == "skyglide"
        || lower == "skyglide overlay"
        || lower == "skyglideoverlay"
        || lower == "window server"
        || lower == "control center"
        || lower == "notification center"
        || lower == "systemuiserver"
        || lower == "dock"
}

fn is_orca_app(app_name: &str) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
    lower == "orca" || lower.starts_with("orca ")
}

fn downscale_longest_edge(img: &DecodedRgbaImage, max_edge: u32) -> DecodedRgbaImage {
    if img.width == 0 || img.height == 0 || max_edge == 0 {
        return img.clone();
    }
    if img.width <= max_edge && img.height <= max_edge {
        return img.clone();
    }
    if img.width >= img.height {
        resize_rgba_max_width(img, max_edge)
    } else {
        let target_w = ((img.width as f64 * max_edge as f64) / img.height as f64)
            .round()
            .max(1.0) as u32;
        resize_rgba_max_width(img, target_w)
    }
}

/// Encodes captured PNG bytes into either crisp lossless PNG (<= 1.4 MB) or high-quality JPEG
/// (longest edge <= 1920px, quality 90) so charts and numbers remain razor sharp with minimal disk.
pub fn prepare_handoff_image_bytes(png_bytes: &[u8]) -> (Vec<u8>, &'static str) {
    if png_bytes.len() <= MAX_HANDOFF_PNG_BYTES {
        return (png_bytes.to_vec(), "png");
    }
    if let Ok(decoded) = decode_png_rgba(png_bytes) {
        let resized = downscale_longest_edge(&decoded, MAX_HANDOFF_LONGEST_EDGE);
        if let Ok(jpeg) = encode_jpeg_rgba(
            resized.width,
            resized.height,
            &resized.data,
            HANDOFF_JPEG_QUALITY,
        ) && !jpeg.is_empty()
        {
            return (jpeg, "jpg");
        }
    }
    (png_bytes.to_vec(), "png")
}

/// Prunes `dir` so at most `max_files` handoff screenshot files and at most `max_total_bytes`
/// remain (always keeping at least the newest 1 file if any exist). Returns deleted count.
pub fn prune_handoffs_dir(dir: &Path, max_files: usize, max_total_bytes: u64) -> usize {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut entries: Vec<(PathBuf, SystemTime, String, u64)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToString::to_string)
        else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.starts_with("handoff-")
            || !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg"))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        entries.push((path, modified, name, meta.len()));
    }

    // Sort newest first (modified desc, filename desc tie-breaker)
    entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)));

    let mut kept_files = 0usize;
    let mut kept_bytes = 0u64;
    let mut deleted = 0usize;

    for (path, _, _, size) in entries {
        let keep = if kept_files == 0 {
            max_files > 0
        } else {
            kept_files < max_files && kept_bytes.saturating_add(size) <= max_total_bytes
        };
        if keep {
            kept_files += 1;
            kept_bytes = kept_bytes.saturating_add(size);
        } else if std::fs::remove_file(&path).is_ok() {
            deleted += 1;
        }
    }
    deleted
}

fn save_handoff_screenshot(
    dir: &Path,
    png_bytes: &[u8],
    ts_ms: u64,
) -> Result<(PathBuf, Vec<u8>), String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        format!(
            "failed creating handoffs directory `{}`: {e}",
            dir.display()
        )
    })?;
    let (data, ext) = prepare_handoff_image_bytes(png_bytes);
    let mut file_path = dir.join(format!("handoff-{ts_ms}.{ext}"));
    if file_path.exists() {
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..6];
        file_path = dir.join(format!("handoff-{ts_ms}-{suffix}.{ext}"));
    }
    let tmp_path = dir.join(format!(".handoff-{ts_ms}-{}.tmp", std::process::id()));
    std::fs::write(&tmp_path, &data)
        .map_err(|e| format!("failed writing temp handoff screenshot: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp_path, &file_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed moving handoff screenshot into place: {e}"));
    }
    let _ = prune_handoffs_dir(dir, MAX_HANDOFF_FILES, MAX_HANDOFF_TOTAL_BYTES);
    Ok((file_path, data))
}

fn parse_json_output(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty stdout from orca CLI".to_string());
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok(v);
    }
    if let Some(start) = trimmed.find('{')
        && let Ok(v) = serde_json::from_str::<Value>(&trimmed[start..])
    {
        return Ok(v);
    }
    Err(format!(
        "failed parsing JSON from orca CLI: {}",
        clip_chars(trimmed, 240)
    ))
}

fn extract_cli_error(val: &Value) -> Option<String> {
    if val.get("ok").and_then(Value::as_bool) == Some(false) {
        if let Some(s) = val.get("error").and_then(Value::as_str) {
            return Some(s.to_string());
        }
        if let Some(s) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return Some(s.to_string());
        }
        if let Some(s) = val.get("message").and_then(Value::as_str) {
            return Some(s.to_string());
        }
        return Some("orca CLI returned ok=false".to_string());
    }
    None
}

fn parse_workspace_value(w: &Value, bot_owned_override: Option<bool>) -> Option<WorkspaceSummary> {
    let id = w
        .get("worktreeId")
        .or_else(|| w.get("id"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    let path = w
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let display_name = w
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            path.as_deref()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| id.clone());
    let repo = w
        .get("repo")
        .or_else(|| w.get("projectId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            path.as_deref()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
        });
    let branch = w
        .get("branch")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|b| b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
    let is_archived = w
        .get("isArchived")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let last_activity_at = w.get("lastActivityAt").and_then(Value::as_u64);
    let bot_owned = bot_owned_override
        .or_else(|| w.get("botHome").and_then(Value::as_bool))
        .or_else(|| w.get("botOwned").and_then(Value::as_bool));
    let is_active = w.get("isActive").and_then(Value::as_bool);
    let is_main_worktree = w.get("isMainWorktree").and_then(Value::as_bool);
    let parent_worktree_id = w
        .get("parentWorktreeId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let address_worktree = w
        .get("address")
        .and_then(|a| a.get("worktree"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    Some(WorkspaceSummary {
        id,
        display_name,
        path,
        repo,
        branch,
        is_archived,
        last_activity_at,
        bot_owned,
        is_active,
        is_main_worktree,
        parent_worktree_id,
        address_worktree,
    })
}

fn parse_agent_chat_value(a: &Value) -> Option<AgentChatSummary> {
    let orca_session_id = a
        .get("orcaSessionId")
        .or_else(|| a.get("sessionId"))
        .or_else(|| a.get("id"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if orca_session_id.is_empty() {
        return None;
    }
    let kind = a
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("chat")
        .to_string();
    let agent = a
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let state = a
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let worktree_id = a
        .get("worktreeId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let workspace = a
        .get("workspace")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let repo = a
        .get("repo")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let title = a
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let last_assistant_message = a
        .get("lastAssistantMessage")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clip_chars(s, 280));
    let updated_at = a.get("updatedAt").and_then(Value::as_u64).unwrap_or(0);

    Some(AgentChatSummary {
        orca_session_id,
        kind,
        agent,
        state,
        worktree_id,
        workspace,
        repo,
        title,
        last_assistant_message,
        updated_at,
    })
}

fn extract_session_id_from_launch(val: &Value) -> Option<String> {
    let result = val.get("result").unwrap_or(val);
    let candidates = [
        result.get("orcaSessionId"),
        result.get("sessionId"),
        result.get("id"),
        result.get("outcome").and_then(|o| o.get("orcaSessionId")),
        result.get("outcome").and_then(|o| o.get("sessionId")),
        result.get("outcome").and_then(|o| o.get("chatId")),
        result.get("agent").and_then(|a| a.get("orcaSessionId")),
        result.get("chat").and_then(|c| c.get("orcaSessionId")),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(s) = c.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn score_workspace_match(ws: &WorkspaceSummary, query: &str) -> u32 {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return 0;
    }
    let dn = ws.display_name.to_ascii_lowercase();
    let id = ws.id.to_ascii_lowercase();
    let path_str = ws.path.as_deref().unwrap_or("").to_ascii_lowercase();
    let base = ws
        .path
        .as_deref()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let repo = ws.repo.as_deref().unwrap_or("").to_ascii_lowercase();
    let branch = ws.branch.as_deref().unwrap_or("").to_ascii_lowercase();

    let mut score = if id == q || path_str == q {
        1000
    } else if base == q || dn == q || repo == q {
        920
    } else if !base.is_empty() && base.contains(&q) {
        780
    } else if dn.contains(&q) || repo.contains(&q) {
        720
    } else if branch == q || (!branch.is_empty() && branch.contains(&q)) {
        650
    } else if path_str.contains(&q) || id.contains(&q) {
        560
    } else {
        let tokens: Vec<&str> = q
            .split(|c: char| c.is_whitespace() || c == '/' || c == '-' || c == '_')
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.is_empty() {
            0
        } else {
            let hay = format!("{dn} {base} {repo} {branch} {path_str}");
            let matched = tokens.iter().filter(|t| hay.contains(**t)).count();
            if matched == tokens.len() {
                500
            } else if matched > 0 {
                (matched as u32) * 120
            } else {
                0
            }
        }
    };

    if score > 0 && !ws.is_archived {
        score += 50;
    }
    if score > 0 && ws.bot_owned != Some(true) {
        score += 10;
    }
    score
}

pub fn match_workspace<'a>(
    worktrees: &'a [WorkspaceSummary],
    query: &str,
) -> Option<&'a WorkspaceSummary> {
    let mut best: Option<(u32, u64, &WorkspaceSummary)> = None;
    for ws in worktrees {
        let s = score_workspace_match(ws, query);
        if s == 0 {
            continue;
        }
        let act = ws.last_activity_at.unwrap_or(0);
        let replace = match best {
            None => true,
            Some((bs, bact, _)) => s > bs || (s == bs && act > bact),
        };
        if replace {
            best = Some((s, act, ws));
        }
    }
    best.map(|(_, _, ws)| ws)
}

fn score_chat_session_match(chat: &AgentChatSummary, query: &str) -> u32 {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return 0;
    }
    if chat.orca_session_id.eq_ignore_ascii_case(&q)
        || chat.orca_session_id.to_ascii_lowercase().starts_with(&q)
    {
        return 1000;
    }

    let title = chat.title.as_deref().unwrap_or("").to_ascii_lowercase();
    let repo = chat.repo.as_deref().unwrap_or("").to_ascii_lowercase();
    let ws = chat.workspace.as_deref().unwrap_or("").to_ascii_lowercase();
    let msg = chat
        .last_assistant_message
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if !title.is_empty() && title == q {
        return 960;
    }
    if !title.is_empty() && title.contains(&q) {
        return 850;
    }
    if (!repo.is_empty() && repo == q) || (!ws.is_empty() && ws == q) {
        return 760;
    }
    if (!repo.is_empty() && repo.contains(&q)) || (!ws.is_empty() && ws.contains(&q)) {
        return 680;
    }
    if !msg.is_empty() && msg.contains(&q) {
        return 520;
    }

    let tokens: Vec<&str> = q
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '-' | '_' | ',' | '，' | '、'))
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return 0;
    }
    let hay = format!("{title} {repo} {ws} {msg}");
    let matched_title = tokens.iter().filter(|t| title.contains(**t)).count();
    let matched_any = tokens.iter().filter(|t| hay.contains(**t)).count();
    if matched_title == tokens.len() {
        800
    } else if matched_any == tokens.len() {
        640
    } else if matched_any > 0 {
        (matched_title as u32) * 160 + (matched_any as u32) * 80
    } else {
        0
    }
}

pub fn match_chat_session<'a>(
    chats: &'a [AgentChatSummary],
    query: &str,
) -> Option<&'a AgentChatSummary> {
    let mut best: Option<(u32, u64, &AgentChatSummary)> = None;
    for chat in chats {
        if !chat.kind.eq_ignore_ascii_case("chat") {
            continue;
        }
        let s = score_chat_session_match(chat, query);
        if s == 0 {
            continue;
        }
        let replace = match best {
            None => true,
            Some((bs, bt, _)) => s > bs || (s == bs && chat.updated_at > bt),
        };
        if replace {
            best = Some((s, chat.updated_at, chat));
        }
    }
    best.map(|(_, _, c)| c)
}

fn format_handoff_prompt(
    user_prompt: &str,
    screen_notes: Option<&str>,
    evidence: &CapturedScreenEvidence,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push("[SkyGlide Voice -> Orca Agent Handoff]".to_string());
    parts.push(format!("## User Request\n{}", user_prompt.trim()));

    if let Some(notes) = screen_notes.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!(
            "## Voice Observations\n{}",
            clip_chars(notes, 1_500)
        ));
    }

    let has_screen_meta = evidence.screenshot_path.is_some()
        || evidence.source_app.is_some()
        || evidence.ocr_excerpt.is_some()
        || evidence.ax_excerpt.is_some()
        || evidence.capture_note.is_some();

    if has_screen_meta {
        let mut ctx_lines = Vec::new();
        if let Some(app) = evidence.source_app.as_deref() {
            ctx_lines.push(format!("- Source App: {app}"));
        }
        if let Some(win) = evidence
            .source_window
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            ctx_lines.push(format!("- Window: {win}"));
        }
        if evidence.captured_at_ms > 0 {
            ctx_lines.push(format!("- Captured At (ms): {}", evidence.captured_at_ms));
        }
        if let Some(path) = evidence.screenshot_path.as_deref() {
            ctx_lines.push(format!("- Screenshot Path: `{path}`"));
            ctx_lines.push(format!(
                "- Visual Inspection: 请先用 read_file 查看这张高清截图以核对图表、数值和界面细节: {path}"
            ));
        } else if let Some(note) = evidence.capture_note.as_deref() {
            ctx_lines.push(format!("- Screenshot Note: {note}"));
        }
        parts.push(format!("## Screen Context\n{}", ctx_lines.join("\n")));
    }

    let base_prompt = parts.join("\n\n");
    let mut final_prompt = base_prompt;
    let lane_id = format!("handoff-{}", &uuid::Uuid::new_v4().to_string()[..8]);
    let bg_lane_tip = format!(
        "\n\n> SkyGlide Background Lane: 如需操控桌面/浏览器，请通过 /skyglide（默认已为不抢屏的 background 后台模式）执行，并带上 session: \"{lane_id}\"（需要独立 Chrome 窗口时传 launch({{app:\"Google Chrome\", url:\"...\", newWindow:true}})），避免抢占用户当前屏幕焦点。"
    );
    let voice_loop_tip = "\n\n> Tip: When you finish, you may run `~/.local/bin/skyglide voice-say \"<concise summary>\"` (or MCP `skyglide(op=\"voice_say\", text=\"...\")`, without `--auto-open`) to announce key conclusions back through the Live Voice Floating Island if it is still active.";
    let tip_reserve = bg_lane_tip.chars().count() + voice_loop_tip.chars().count() + 16;

    if let Some(ocr) = evidence
        .ocr_excerpt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let remaining = MAX_HANDOFF_PROMPT_CHARS
            .saturating_sub(final_prompt.chars().count())
            .saturating_sub(80 + tip_reserve);
        if remaining >= 120 {
            let clipped = clip_chars(ocr, remaining.min(MAX_HANDOFF_OCR_CHARS));
            final_prompt.push_str(&format!(
                "\n\n### OCR Text Excerpt\n```text\n{clipped}\n```"
            ));
        }
    }

    if let Some(ax) = evidence
        .ax_excerpt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let remaining = MAX_HANDOFF_PROMPT_CHARS
            .saturating_sub(final_prompt.chars().count())
            .saturating_sub(80 + tip_reserve);
        if remaining >= 120 {
            let clipped = clip_chars(ax, remaining.min(MAX_HANDOFF_AX_CHARS));
            final_prompt.push_str(&format!("\n\n### UI Summary\n```text\n{clipped}\n```"));
        }
    }

    final_prompt.push_str(&bg_lane_tip);
    final_prompt.push_str(voice_loop_tip);

    if final_prompt.chars().count() > MAX_HANDOFF_PROMPT_CHARS {
        clip_chars(&final_prompt, MAX_HANDOFF_PROMPT_CHARS)
    } else {
        final_prompt
    }
}

impl OrcaBridge {
    pub fn new(config: OrcaBridgeConfig) -> Self {
        Self { config }
    }

    fn resolve_bin(&self) -> Result<PathBuf, String> {
        resolve_orca_bin_with_override(self.config.orca_bin_override.as_deref())
    }

    fn resolve_handoffs_dir(&self) -> PathBuf {
        self.config
            .handoffs_dir_override
            .clone()
            .unwrap_or_else(default_handoffs_dir)
    }

    async fn run_orca_json(&self, args: &[String]) -> Result<Value, String> {
        let bin = self.resolve_bin()?;
        let mut cmd = Command::new(&bin);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = tokio::time::timeout(self.config.cli_timeout, cmd.output())
            .await
            .map_err(|_| {
                format!(
                    "orca CLI timed out after {}s (`{}`)",
                    self.config.cli_timeout.as_secs(),
                    args.iter().take(3).cloned().collect::<Vec<_>>().join(" ")
                )
            })?
            .map_err(|e| format!("failed spawning orca CLI (`{}`): {e}", bin.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if let Ok(parsed) = parse_json_output(&stdout) {
            if let Some(err) = extract_cli_error(&parsed) {
                return Err(err);
            }
            if !output.status.success() {
                let err_detail = stderr.trim();
                return Err(if err_detail.is_empty() {
                    format!("orca CLI exited with {}", output.status)
                } else {
                    format!("orca CLI exited with {}: {err_detail}", output.status)
                });
            }
            return Ok(parsed);
        }

        if !output.status.success() {
            let msg = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else if !stdout.trim().is_empty() {
                clip_chars(stdout.trim(), 300)
            } else {
                format!("orca CLI exited with {}", output.status)
            };
            return Err(msg);
        }

        Err(format!(
            "orca CLI returned non-JSON output: {}",
            clip_chars(&stdout, 240)
        ))
    }

    pub async fn installed_agents(&self) -> Result<Vec<InstalledAgentInfo>, String> {
        let val = self
            .run_orca_json(&[
                "agent".to_string(),
                "installed".to_string(),
                "--json".to_string(),
            ])
            .await?;
        let arr = val
            .get("result")
            .and_then(|r| r.get("agents"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for item in arr {
            let Some(id) = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(id)
                .to_string();
            let default = item
                .get("default")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            out.push(InstalledAgentInfo {
                id: id.to_string(),
                name,
                default,
            });
        }
        Ok(out)
    }

    async fn list_worktrees_ps(&self) -> Result<Vec<WorkspaceSummary>, String> {
        let val = self
            .run_orca_json(&[
                "worktree".to_string(),
                "ps".to_string(),
                "--json".to_string(),
            ])
            .await?;
        let arr = val
            .get("result")
            .and_then(|r| r.get("worktrees"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<WorkspaceSummary> = arr
            .iter()
            .filter_map(|w| parse_workspace_value(w, None))
            .collect();
        out.sort_by(|a, b| {
            a.is_archived.cmp(&b.is_archived).then_with(|| {
                b.last_activity_at
                    .unwrap_or(0)
                    .cmp(&a.last_activity_at.unwrap_or(0))
            })
        });
        Ok(out)
    }

    /// Resolves the UI-active Orca workspace regardless of daemon process CWD.
    /// Queries `orca worktree ps --json` first for `isActive == true`, falling back to
    /// `orca worktree show --worktree active --json` only if `worktree ps` fails or has no active entry.
    pub async fn active_workspace(&self) -> Option<WorkspaceSummary> {
        if let Ok(worktrees) = self.list_worktrees_ps().await
            && let Some(active) = worktrees.into_iter().find(|w| w.is_active == Some(true))
        {
            return Some(active);
        }

        let val = self
            .run_orca_json(&[
                "worktree".to_string(),
                "show".to_string(),
                "--worktree".to_string(),
                "active".to_string(),
                "--json".to_string(),
            ])
            .await
            .ok()?;
        let res = val.get("result")?;
        let bot_owned = res
            .get("botHome")
            .and_then(Value::as_bool)
            .or_else(|| res.get("botOwned").and_then(Value::as_bool));
        let wt = res.get("worktree")?;
        parse_workspace_value(wt, bot_owned)
    }

    pub async fn list_worktrees(&self) -> Result<Vec<WorkspaceSummary>, String> {
        if let Ok(ps_list) = self.list_worktrees_ps().await
            && !ps_list.is_empty()
        {
            return Ok(ps_list);
        }

        let val = self
            .run_orca_json(&[
                "worktree".to_string(),
                "list".to_string(),
                "--json".to_string(),
            ])
            .await?;
        let arr = val
            .get("result")
            .and_then(|r| r.get("worktrees"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<WorkspaceSummary> = arr
            .iter()
            .filter_map(|w| parse_workspace_value(w, None))
            .collect();
        out.sort_by(|a, b| {
            a.is_archived.cmp(&b.is_archived).then_with(|| {
                b.last_activity_at
                    .unwrap_or(0)
                    .cmp(&a.last_activity_at.unwrap_or(0))
            })
        });
        Ok(out)
    }

    async fn list_agent_sessions_raw(
        &self,
        worktree_selector: Option<&str>,
        state_filter: Option<&str>,
    ) -> Result<Vec<AgentChatSummary>, String> {
        let mut args = vec!["agent".to_string(), "list".to_string()];
        if let Some(wt) = worktree_selector.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--worktree".to_string());
            args.push(wt.to_string());
        }
        if let Some(st) = state_filter.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--state".to_string());
            args.push(st.to_string());
        }
        args.push("--json".to_string());

        let val = self.run_orca_json(&args).await?;
        let arr = val
            .get("result")
            .and_then(|r| r.get("agents"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut chats: Vec<AgentChatSummary> =
            arr.iter().filter_map(parse_agent_chat_value).collect();
        chats.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        Ok(chats)
    }

    pub async fn list_agents(
        &self,
        workspace_filter: Option<&str>,
        state_filter: Option<&str>,
        limit: Option<usize>,
    ) -> Result<AgentListResult, String> {
        let installed = self.installed_agents().await.unwrap_or_default();
        let default_agent = select_default_agent(&installed);
        let active_workspace = self.active_workspace().await;

        let mut agents = self.list_agent_sessions_raw(None, state_filter).await?;
        if let Some(ws_q) = workspace_filter.map(str::trim).filter(|s| !s.is_empty()) {
            let lower = ws_q.to_ascii_lowercase();
            agents.retain(|a| {
                a.workspace
                    .as_deref()
                    .is_some_and(|w| w.to_ascii_lowercase().contains(&lower))
                    || a.repo
                        .as_deref()
                        .is_some_and(|r| r.to_ascii_lowercase().contains(&lower))
                    || a.worktree_id
                        .as_deref()
                        .is_some_and(|id| id.to_ascii_lowercase().contains(&lower))
                    || a.title
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&lower))
            });
        }
        let cap = limit.unwrap_or(DEFAULT_AGENT_LIST_LIMIT).clamp(1, 100);
        agents.truncate(cap);
        let count = agents.len();

        Ok(AgentListResult {
            ok: true,
            active_workspace,
            agents,
            count,
            installed_agents: installed,
            default_agent,
        })
    }

    async fn capture_screen_evidence(
        &self,
        engine: &SkyGlideEngine,
        requested_app: Option<&str>,
        include_ocr: bool,
    ) -> CapturedScreenEvidence {
        let captured_at_ms = now_ms();
        let mut ev = CapturedScreenEvidence {
            captured_at_ms,
            ..CapturedScreenEvidence::default()
        };

        let selector = if let Some(app) = requested_app.map(str::trim).filter(|s| !s.is_empty()) {
            TargetSelector {
                app: Some(app.to_string()),
                ..TargetSelector::default()
            }
        } else {
            self.pick_smart_capture_selector(engine).await
        };

        let mut window_info: Option<WindowInfo> = None;
        let obs_opts = ObserveOptions {
            max_nodes: 60,
            max_depth: 14,
            include_menus: false,
            query: None,
        };
        if let Ok(raw) = engine.driver.observe_tree(&selector, obs_opts).await {
            let snap = Snapshot::from_raw(&raw, None);
            ev.source_app = Some(snap.app.name.clone());
            if !snap.window.title.trim().is_empty() {
                ev.source_window = Some(snap.window.title.clone());
            }
            if !snap.compact_text.trim().is_empty() {
                ev.ax_excerpt = Some(clip_chars(&snap.compact_text, MAX_HANDOFF_AX_CHARS));
            }
            window_info = Some(snap.window);
        } else if let Ok(wins) = engine.driver.list_windows(&selector).await
            && let Some(first) = wins.into_iter().next()
        {
            ev.source_app = Some(first.app_name.clone());
            if !first.title.trim().is_empty() {
                ev.source_window = Some(first.title.clone());
            }
            window_info = Some(first);
        }

        let target_window = window_info.unwrap_or_else(|| WindowInfo {
            window_id: 0,
            pid: 0,
            app_name: selector.app.clone().unwrap_or_else(|| "Screen".to_string()),
            title: "Main Display".to_string(),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            },
            is_focused: false,
            is_on_screen: true,
            window_layer: 0,
            is_popup: false,
            url: None,
        });
        if ev.source_app.is_none() {
            ev.source_app = Some(target_window.app_name.clone());
        }

        let mut prepared_image_bytes: Option<Vec<u8>> = None;
        match engine.driver.capture_window_png(&target_window).await {
            Ok(png_bytes) if !png_bytes.is_empty() => {
                let handoffs_dir = self.resolve_handoffs_dir();
                match save_handoff_screenshot(&handoffs_dir, &png_bytes, captured_at_ms) {
                    Ok((path, saved_bytes)) => {
                        ev.screenshot_path = Some(path.display().to_string());
                        ev.screenshot_bytes = Some(saved_bytes.len());
                        prepared_image_bytes = Some(saved_bytes);
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "failed saving handoff screenshot");
                        ev.capture_note = Some(format!("screenshot save failed: {e}"));
                    }
                }
            }
            Ok(_) => {
                ev.capture_note = Some("empty screenshot returned".to_string());
            }
            Err(e) => {
                tracing::warn!(error = %e, "handoff screenshot capture failed (continuing without image)");
                ev.capture_note = Some(format!("screenshot unavailable: {e}"));
            }
        }

        if include_ocr {
            let is_real_macos = engine.driver.permissions().await.platform == "macos";
            let ocr_res = if is_real_macos && let Some(ref img_bytes) = prepared_image_bytes {
                // Reuse the already-captured crisp PNG / 1920px JPEG directly to avoid a duplicate
                // screencapture and keep Vision OCR fast even on 5K Retina displays.
                tokio::time::timeout(HANDOFF_OCR_TIMEOUT, recognize_image_bytes(img_bytes)).await
            } else {
                tokio::time::timeout(
                    HANDOFF_OCR_TIMEOUT,
                    engine.ocr_window_cached(&target_window),
                )
                .await
                .map(|inner| inner.map(|(obs, _)| obs))
            };
            match ocr_res {
                Ok(Ok(observations)) if !observations.is_empty() => {
                    let matches =
                        observations_to_all_matches(&observations, target_window.bounds, 120);
                    let mut lines: Vec<String> = Vec::new();
                    for m in matches {
                        let t = m.full_text.trim();
                        if !t.is_empty() && lines.last().map(String::as_str) != Some(t) {
                            lines.push(t.to_string());
                        }
                    }
                    if !lines.is_empty() {
                        ev.ocr_excerpt = Some(clip_chars(&lines.join("\n"), MAX_HANDOFF_OCR_CHARS));
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    tracing::debug!(error = %e, "handoff OCR skipped due to error");
                }
                Err(_) => {
                    tracing::warn!("handoff OCR timed out; continuing without OCR excerpt");
                }
            }
        }

        ev
    }

    async fn pick_smart_capture_selector(&self, engine: &SkyGlideEngine) -> TargetSelector {
        let Ok(windows) = engine.driver.list_windows(&TargetSelector::default()).await else {
            return TargetSelector {
                app: Some("Screen".to_string()),
                ..TargetSelector::default()
            };
        };

        // Check focused window (ignoring SkyGlide Overlay / system bars)
        if let Some(focused) = windows
            .iter()
            .find(|w| w.is_focused && !is_skyglide_or_system_overlay(&w.app_name))
        {
            if is_orca_app(&focused.app_name) {
                return TargetSelector {
                    app: Some("Screen".to_string()),
                    ..TargetSelector::default()
                };
            }
            return TargetSelector {
                app: Some(focused.app_name.clone()),
                pid: Some(focused.pid),
                window_id: (focused.window_id > 0).then_some(focused.window_id),
                ..TargetSelector::default()
            };
        }

        // Otherwise pick the frontmost on-screen non-Orca, non-SkyGlide window
        if let Some(win) = windows
            .iter()
            .find(|w| w.is_on_screen && !is_orca_or_skyglide_app(&w.app_name))
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| !is_orca_or_skyglide_app(&w.app_name))
            })
        {
            return TargetSelector {
                app: Some(win.app_name.clone()),
                pid: Some(win.pid),
                window_id: (win.window_id > 0).then_some(win.window_id),
                ..TargetSelector::default()
            };
        }

        TargetSelector {
            app: Some("Screen".to_string()),
            ..TargetSelector::default()
        }
    }

    async fn launch_chat(
        &self,
        agent: &str,
        worktree_selector: &str,
        prompt: &str,
        focus: bool,
    ) -> Result<Value, String> {
        let mut args = vec![
            "agent".to_string(),
            "launch".to_string(),
            "--agent".to_string(),
            agent.to_string(),
            "--worktree".to_string(),
            worktree_selector.to_string(),
            "--surface".to_string(),
            "chat".to_string(),
            "--prompt".to_string(),
            prompt.to_string(),
        ];
        if focus {
            args.push("--focus".to_string());
        }
        args.push("--json".to_string());
        self.run_orca_json(&args).await
    }

    async fn send_to_chat(
        &self,
        session_id: &str,
        prompt: &str,
        now_flag: bool,
    ) -> Result<Value, String> {
        let mut args = vec![
            "agent".to_string(),
            "send".to_string(),
            session_id.to_string(),
            prompt.to_string(),
        ];
        if now_flag {
            args.push("--now".to_string());
        }
        args.push("--json".to_string());

        match self.run_orca_json(&args).await {
            Ok(v) => Ok(v),
            Err(first_err) => {
                if !session_id.starts_with("orca_session_id:") {
                    let prefixed = format!("orca_session_id:{session_id}");
                    let mut retry_args = vec![
                        "agent".to_string(),
                        "send".to_string(),
                        prefixed,
                        prompt.to_string(),
                    ];
                    if now_flag {
                        retry_args.push("--now".to_string());
                    }
                    retry_args.push("--json".to_string());
                    self.run_orca_json(&retry_args).await.map_err(|_| first_err)
                } else {
                    Err(first_err)
                }
            }
        }
    }

    fn pick_fallback_regular_workspace(
        worktrees: &[WorkspaceSummary],
        exclude_id: Option<&str>,
    ) -> Option<WorkspaceSummary> {
        let rank = |w: &WorkspaceSummary| -> (bool, u8, u64) {
            let path_exists = w
                .path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty() && Path::new(p).exists());
            let not_worker_path = !w
                .path
                .as_deref()
                .is_some_and(|p| p.contains("/orca/workspaces/"));
            let is_main = w.is_main_worktree == Some(true);
            let is_root = w.parent_worktree_id.is_none();

            let tier = if not_worker_path && is_main {
                4
            } else if not_worker_path && is_root {
                3
            } else if is_main || is_root {
                2
            } else if not_worker_path {
                1
            } else {
                0
            };
            (path_exists, tier, w.last_activity_at.unwrap_or(0))
        };

        worktrees
            .iter()
            .filter(|w| !w.is_archived)
            .filter(|w| !w.id.starts_with("folder:") && w.bot_owned != Some(true))
            .filter(|w| exclude_id.is_none_or(|ex| w.id != ex))
            .max_by_key(|w| rank(w))
            .cloned()
    }

    pub async fn handoff_to_agent(
        &self,
        engine: &SkyGlideEngine,
        req: AgentHandoffRequest,
    ) -> Result<AgentHandoffResult, String> {
        let t0 = Instant::now();
        let trimmed_prompt = req.prompt.trim();
        if trimmed_prompt.is_empty() {
            return Err("`prompt` must be non-empty for agent handoff".to_string());
        }

        let has_session_target = req
            .session_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || req
                .session_query
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        let delivery = HandoffDelivery::parse_lossy(req.delivery.as_deref(), has_session_target);

        let evidence = if req.attach_screen {
            self.capture_screen_evidence(engine, req.app.as_deref(), req.include_ocr)
                .await
        } else {
            CapturedScreenEvidence::default()
        };

        let composed_prompt =
            format_handoff_prompt(trimmed_prompt, req.screen_notes.as_deref(), &evidence);

        let mut workspace_fallback = false;
        let mut fallback_reason: Option<String> = None;
        let mut resolved_session_id: Option<String>;
        let mut resolved_title: Option<String> = None;
        let mut resolved_workspace: Option<String> = None;
        let mut resolved_workspace_path: Option<String> = None;
        let resolved_agent: String;

        match delivery {
            HandoffDelivery::NewChat => {
                let installed = self.installed_agents().await.unwrap_or_default();
                resolved_agent = req
                    .agent
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| select_default_agent(&installed))
                    .unwrap_or_else(|| "antigravity".to_string());

                let launch_started_ms = now_ms();
                let mut used_selector: String;

                if let Some(ws_query) = req
                    .workspace
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let worktrees = self.list_worktrees().await?;
                    let matched = match_workspace(&worktrees, ws_query).ok_or_else(|| {
                        let names: Vec<String> = worktrees
                            .iter()
                            .filter(|w| !w.is_archived)
                            .take(5)
                            .map(WorkspaceSummary::human_label)
                            .collect();
                        format!(
                            "no Orca workspace matching `{ws_query}` (available: {})",
                            names.join(", ")
                        )
                    })?;
                    used_selector = matched.cli_selector();
                    resolved_workspace = Some(matched.human_label());
                    resolved_workspace_path = matched.path.clone();

                    let launch_resp = self
                        .launch_chat(&resolved_agent, &used_selector, &composed_prompt, req.focus)
                        .await?;
                    resolved_session_id = extract_session_id_from_launch(&launch_resp);
                } else {
                    let active_ws = self.active_workspace().await;
                    let initial_selector = active_ws
                        .as_ref()
                        .map(WorkspaceSummary::cli_selector)
                        .unwrap_or_else(|| "active".to_string());
                    used_selector = initial_selector.clone();
                    if let Some(ref aw) = active_ws {
                        resolved_workspace = Some(aw.human_label());
                        resolved_workspace_path = aw.path.clone();
                    }

                    match self
                        .launch_chat(
                            &resolved_agent,
                            &initial_selector,
                            &composed_prompt,
                            req.focus,
                        )
                        .await
                    {
                        Ok(launch_resp) => {
                            resolved_session_id = extract_session_id_from_launch(&launch_resp);
                        }
                        Err(active_err) => {
                            let worktrees = self.list_worktrees().await.unwrap_or_default();
                            let exclude = active_ws.as_ref().map(|w| w.id.as_str());
                            let Some(fallback_ws) =
                                Self::pick_fallback_regular_workspace(&worktrees, exclude)
                            else {
                                return Err(format!(
                                    "failed launching chat in active workspace ({active_err}) and no regular workspace fallback found"
                                ));
                            };
                            used_selector = fallback_ws.cli_selector();
                            workspace_fallback = true;
                            fallback_reason = Some(
                                if active_ws.as_ref().and_then(|w| w.bot_owned) == Some(true) {
                                    format!(
                                        "active workspace is bot-owned ({}); fell back to {}",
                                        active_err,
                                        fallback_ws.human_label()
                                    )
                                } else {
                                    format!(
                                        "active workspace launch failed ({}); fell back to {}",
                                        active_err,
                                        fallback_ws.human_label()
                                    )
                                },
                            );
                            resolved_workspace = Some(fallback_ws.human_label());
                            resolved_workspace_path = fallback_ws.path.clone();

                            let retry_resp = self
                                .launch_chat(
                                    &resolved_agent,
                                    &used_selector,
                                    &composed_prompt,
                                    req.focus,
                                )
                                .await?;
                            resolved_session_id = extract_session_id_from_launch(&retry_resp);
                        }
                    }
                }

                // If launch JSON omitted direct session ID, discover the newly created chat session
                if resolved_session_id.is_none()
                    && let Ok(list) = self
                        .list_agent_sessions_raw(Some(&used_selector), None)
                        .await
                    && let Some(newest) = list.into_iter().find(|c| {
                        c.kind.eq_ignore_ascii_case("chat")
                            && c.updated_at >= launch_started_ms.saturating_sub(5_000)
                    })
                {
                    resolved_session_id = Some(newest.orca_session_id);
                    resolved_title = newest.title;
                }
            }
            HandoffDelivery::ActiveChat => {
                let active_ws = self.active_workspace().await;
                let active_selector = active_ws
                    .as_ref()
                    .map(WorkspaceSummary::cli_selector)
                    .unwrap_or_else(|| "active".to_string());
                let active_chats = self
                    .list_agent_sessions_raw(Some(&active_selector), None)
                    .await
                    .unwrap_or_default();
                let target_chat = active_chats
                    .into_iter()
                    .find(|c| c.kind.eq_ignore_ascii_case("chat"));

                let target = match target_chat {
                    Some(c) => c,
                    None => {
                        let global = self.list_agent_sessions_raw(None, None).await?;
                        let active_id = active_ws.as_ref().map(|w| w.id.as_str());
                        global
                            .iter()
                            .find(|c| {
                                c.kind.eq_ignore_ascii_case("chat")
                                    && active_id.is_some()
                                    && c.worktree_id.as_deref() == active_id
                            })
                            .cloned()
                            .or_else(|| {
                                global
                                    .into_iter()
                                    .find(|c| c.kind.eq_ignore_ascii_case("chat"))
                            })
                            .ok_or_else(|| {
                                "no existing Orca chat session found to deliver into (use delivery=\"new_chat\" to start one)"
                                    .to_string()
                            })?
                    }
                };

                let _ = self
                    .send_to_chat(&target.orca_session_id, &composed_prompt, req.now)
                    .await?;
                resolved_agent = target.agent.clone();
                resolved_session_id = Some(target.orca_session_id.clone());
                resolved_title = target.title.clone();
                resolved_workspace = target
                    .repo
                    .clone()
                    .or(target.workspace.clone())
                    .or_else(|| active_ws.as_ref().map(WorkspaceSummary::human_label));
                resolved_workspace_path = active_ws.and_then(|w| w.path);
            }
            HandoffDelivery::Session => {
                let explicit_id = req
                    .session_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let query = req
                    .session_query
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                let chats = self
                    .list_agent_sessions_raw(None, None)
                    .await
                    .unwrap_or_default();

                let target_chat = if let Some(sid) = explicit_id {
                    let normalized = sid.strip_prefix("orca_session_id:").unwrap_or(sid);
                    if let Some(found) = chats
                        .iter()
                        .find(|c| c.orca_session_id == normalized || c.orca_session_id == sid)
                    {
                        if !found.kind.eq_ignore_ascii_case("chat") {
                            return Err(format!(
                                "session `{}` is kind `{}` (Orca agent send only accepts `chat` sessions)",
                                found.orca_session_id, found.kind
                            ));
                        }
                        found.clone()
                    } else {
                        AgentChatSummary {
                            orca_session_id: normalized.to_string(),
                            kind: "chat".to_string(),
                            agent: req
                                .agent
                                .clone()
                                .unwrap_or_else(|| "antigravity".to_string()),
                            state: "unknown".to_string(),
                            worktree_id: None,
                            workspace: None,
                            repo: None,
                            title: None,
                            last_assistant_message: None,
                            updated_at: now_ms(),
                        }
                    }
                } else if let Some(q) = query {
                    match_chat_session(&chats, q).cloned().ok_or_else(|| {
                        let recent: Vec<String> = chats
                            .iter()
                            .filter(|c| c.kind.eq_ignore_ascii_case("chat"))
                            .take(5)
                            .map(|c| {
                                c.title
                                    .clone()
                                    .or_else(|| c.repo.clone())
                                    .unwrap_or_else(|| c.orca_session_id.clone())
                            })
                            .collect();
                        format!(
                            "no Orca chat session matched `{q}`. Recent chats: {}",
                            if recent.is_empty() {
                                "(none)".to_string()
                            } else {
                                recent.join(" | ")
                            }
                        )
                    })?
                } else {
                    return Err(
                        "delivery=\"session\" requires either `sessionId` or `sessionQuery`"
                            .to_string(),
                    );
                };

                let _ = self
                    .send_to_chat(&target_chat.orca_session_id, &composed_prompt, req.now)
                    .await?;
                resolved_agent = target_chat.agent.clone();
                resolved_session_id = Some(target_chat.orca_session_id.clone());
                resolved_title = target_chat.title.clone();
                resolved_workspace = target_chat.repo.clone().or(target_chat.workspace.clone());
            }
        }

        let handed_off_at_ms = now_ms();
        let screenshot_attached = evidence.screenshot_path.is_some();
        let ocr_chars = evidence
            .ocr_excerpt
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        let ocr_attached = ocr_chars > 0;

        let target_label = resolved_title
            .as_deref()
            .or(resolved_workspace.as_deref())
            .unwrap_or(&resolved_agent);

        let summary_record = AgentHandoffSummary {
            delivery: delivery.as_str().to_string(),
            agent: resolved_agent.clone(),
            session_id: resolved_session_id.clone(),
            chat_title: resolved_title.clone(),
            workspace: resolved_workspace.clone(),
            workspace_path: resolved_workspace_path.clone(),
            prompt_preview: clip_chars(trimmed_prompt, 140),
            screenshot_path: evidence.screenshot_path.clone(),
            screenshot_attached,
            ocr_attached,
            source_app: evidence.source_app.clone(),
            workspace_fallback,
            fallback_reason: fallback_reason.clone(),
            handed_off_at_ms,
        };

        engine.set_last_handoff(summary_record.clone()).await;
        let _ = engine.events_tx.send(EngineEvent::AgentHandoff {
            kind: "agent_handoff".to_string(),
            handoff: summary_record,
            at_ms: handed_off_at_ms,
        });

        let summary_text = format!("Handed off to Orca Agent ({resolved_agent}) · {target_label}");

        Ok(AgentHandoffResult {
            ok: true,
            status: "ok".to_string(),
            delivery: delivery.as_str().to_string(),
            agent: resolved_agent,
            session_id: resolved_session_id,
            chat_title: resolved_title,
            workspace: resolved_workspace,
            workspace_path: resolved_workspace_path,
            screenshot_path: evidence.screenshot_path,
            screenshot_attached,
            screenshot_bytes: evidence.screenshot_bytes,
            ocr_attached,
            ocr_chars,
            source_app: evidence.source_app,
            source_window: evidence.source_window,
            focused: delivery == HandoffDelivery::NewChat && req.focus,
            workspace_fallback,
            fallback_reason,
            elapsed_ms: t0.elapsed().as_millis() as u64,
            summary: summary_text,
        })
    }

    pub async fn read_agent(
        &self,
        engine: &SkyGlideEngine,
        req: AgentReadRequest,
    ) -> Result<AgentReadResult, String> {
        let t0 = Instant::now();
        let limit = req.limit.unwrap_or(DEFAULT_AGENT_READ_LIMIT).clamp(1, 100);

        let mut meta_chat: Option<AgentChatSummary> = None;
        let session_id = if let Some(sid) = req
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sid.strip_prefix("orca_session_id:")
                .unwrap_or(sid)
                .to_string()
        } else if let Some(q) = req
            .session_query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let chats = self.list_agent_sessions_raw(None, None).await?;
            let matched = match_chat_session(&chats, q).cloned().ok_or_else(|| {
                let recent: Vec<String> = chats
                    .iter()
                    .filter(|c| c.kind.eq_ignore_ascii_case("chat"))
                    .take(5)
                    .map(|c| {
                        c.title
                            .clone()
                            .or_else(|| c.repo.clone())
                            .unwrap_or_else(|| c.orca_session_id.clone())
                    })
                    .collect();
                format!(
                    "no Orca chat session matched `{q}`. Recent chats: {}",
                    if recent.is_empty() {
                        "(none)".to_string()
                    } else {
                        recent.join(" | ")
                    }
                )
            })?;
            let id = matched.orca_session_id.clone();
            meta_chat = Some(matched);
            id
        } else if let Some(last_id) = engine
            .last_handoff()
            .await
            .and_then(|h| h.session_id)
            .filter(|s| !s.trim().is_empty())
        {
            last_id
        } else {
            let chats = self.list_agent_sessions_raw(None, None).await?;
            let newest = chats
                .into_iter()
                .find(|c| c.kind.eq_ignore_ascii_case("chat"))
                .ok_or_else(|| "no Orca chat sessions available to read".to_string())?;
            let id = newest.orca_session_id.clone();
            meta_chat = Some(newest);
            id
        };

        let val = self
            .run_orca_json(&[
                "agent".to_string(),
                "read".to_string(),
                session_id.clone(),
                "--limit".to_string(),
                limit.to_string(),
                "--json".to_string(),
            ])
            .await?;

        let res = val.get("result").unwrap_or(&val);
        let kind = res
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("chat")
            .to_string();
        let agent = res
            .get("agent")
            .and_then(Value::as_str)
            .or_else(|| meta_chat.as_ref().map(|c| c.agent.as_str()))
            .unwrap_or("unknown")
            .to_string();
        let state = res
            .get("state")
            .and_then(Value::as_str)
            .or_else(|| meta_chat.as_ref().map(|c| c.state.as_str()))
            .unwrap_or("unknown")
            .to_string();
        let limited = res.get("limited").and_then(Value::as_bool).unwrap_or(false);
        let entries = res
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut latest_assistant: Option<String> = None;
        let mut latest_user: Option<String> = None;

        for entry in entries.iter().rev() {
            let entry_kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
            if entry_kind != "message" {
                continue;
            }
            let role = entry.get("role").and_then(Value::as_str).unwrap_or("");
            let text = entry
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(txt) = text {
                if role == "assistant" && latest_assistant.is_none() {
                    latest_assistant = Some(clip_chars(txt, MAX_AGENT_REPLY_CHARS));
                } else if role == "user" && latest_user.is_none() {
                    latest_user = Some(clip_chars(txt, 400));
                }
            }
            if latest_assistant.is_some() && latest_user.is_some() {
                break;
            }
        }

        let has_assistant_reply = latest_assistant.is_some();

        Ok(AgentReadResult {
            ok: true,
            status: "ok".to_string(),
            session_id: res
                .get("orcaSessionId")
                .and_then(Value::as_str)
                .unwrap_or(&session_id)
                .to_string(),
            kind,
            agent,
            state,
            title: res
                .get("title")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| meta_chat.as_ref().and_then(|c| c.title.clone())),
            workspace: meta_chat.as_ref().and_then(|c| c.workspace.clone()),
            repo: meta_chat.as_ref().and_then(|c| c.repo.clone()),
            has_assistant_reply,
            latest_assistant_message: latest_assistant,
            latest_user_prompt: latest_user,
            entry_count: entries.len(),
            limited,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }
}
