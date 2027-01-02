use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Notify;

pub mod macos_ax;
pub mod macos_ocr;
pub mod macos_screen;
pub mod mock;

/// The protected foreground is separate from the command's target.
#[derive(Clone)]
pub struct ProtectedWindow {
    pub(crate) lease: std::sync::Weak<()>,
    pub(crate) cancel: tokio_util::sync::CancellationToken,
    pub(crate) pid: i32,
    pub(crate) window: u32,
    pub(crate) changed: std::sync::Arc<std::sync::atomic::AtomicU8>,
}
impl ProtectedWindow {
    pub(crate) fn permits(&self, live: Option<(i32, u32)>, target: &WindowInfo) -> bool {
        live == Some((self.pid, self.window))
            && target.window_id != self.window
            && target.window_id != 0
            && target.pid > 0
            && !target.is_focused
            && target.is_on_screen
            && !target.is_popup
            && self.changed.load(std::sync::atomic::Ordering::Acquire) == 0
            && !self.cancel.is_cancelled()
            && self.lease.upgrade().is_some()
    }
}

pub const WEB_AREA_MAX_DEPTH: usize = 36;
pub const WEB_VIEWPORT_MARGIN_PX: f64 = 24.0;
pub const MAX_VISITED_WITH_QUERY: usize = 4500;
pub const MAX_VISITED_NO_QUERY: usize = 2000;
pub const AX_WALK_BUDGET_MS: u64 = 250;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("accessibility permission not granted")]
    AccessibilityDenied,
    #[error("screen recording permission not granted")]
    ScreenRecordingDenied,
    #[error("application not found: {0}")]
    AppNotFound(String),
    #[error("window not found: {0}")]
    WindowNotFound(String),
    #[error("element not found: {0}")]
    ElementNotFound(String),
    #[error("action failed: {0}")]
    ActionFailed(String),
    #[error("unsupported on this platform: {0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn contains_point(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Map 0..=999 normalized coordinates into absolute screen coordinates inside this rect.
    pub fn denormalize(&self, nx: u16, ny: u16) -> (f64, f64) {
        let fx = (nx.min(999) as f64) / 999.0;
        let fy = (ny.min(999) as f64) / 999.0;
        (self.x + self.width * fx, self.y + self.height * fy)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    pub accessibility_trusted: bool,
    pub screen_recording_granted: bool,
    pub platform: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VirtualSurface {
    Screen,
    Dock,
    Desktop,
    MenuBar,
    ControlCenter,
    NotificationCenter,
}

impl VirtualSurface {
    pub fn from_app_str(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        match s.as_str() {
            "screen" | "屏幕" | "全屏" | "fullscreen" | "full screen" | "display" => {
                Some(Self::Screen)
            }
            "dock" | "程序坞" | "com.apple.dock" => Some(Self::Dock),
            "desktop" | "桌面" => Some(Self::Desktop),
            "menubar" | "menu bar" | "菜单栏" | "spotlight" | "system" => Some(Self::MenuBar),
            "controlcenter" | "control center" | "控制中心" | "com.apple.controlcenter" => {
                Some(Self::ControlCenter)
            }
            "notificationcenter"
            | "notification center"
            | "通知中心"
            | "com.apple.notificationcenterui" => Some(Self::NotificationCenter),
            _ => None,
        }
    }

    pub fn from_selector(selector: &TargetSelector) -> Option<Self> {
        if let Some(app) = selector.app.as_deref()
            && let Some(surface) = Self::from_app_str(app)
        {
            return Some(surface);
        }
        if let Some(bid) = selector.bundle_id.as_deref()
            && let Some(surface) = Self::from_app_str(bid)
        {
            return Some(surface);
        }
        None
    }

    pub fn canonical_name(&self) -> &'static str {
        match self {
            Self::Screen => "Screen",
            Self::Dock => "Dock",
            Self::Desktop => "Desktop",
            Self::MenuBar => "MenuBar",
            Self::ControlCenter => "ControlCenter",
            Self::NotificationCenter => "NotificationCenter",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScrollInfo {
    pub vertical_scrollable: bool,
    pub horizontal_scrollable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_pct: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub horizontal_pct: Option<u8>,
    pub can_scroll_up: bool,
    pub can_scroll_down: bool,
    pub can_scroll_left: bool,
    pub can_scroll_right: bool,
}

impl ScrollInfo {
    pub fn is_scrollable(&self) -> bool {
        self.vertical_scrollable || self.horizontal_scrollable
    }

    pub fn format_summary(&self) -> Option<String> {
        if !self.is_scrollable() {
            return None;
        }
        let mut parts = Vec::new();
        if self.vertical_scrollable {
            let pct = self.vertical_pct.unwrap_or(0);
            parts.push(format!(
                "vertical={pct}% (canScrollDown={}, canScrollUp={})",
                self.can_scroll_down, self.can_scroll_up
            ));
        }
        if self.horizontal_scrollable {
            let pct = self.horizontal_pct.unwrap_or(0);
            parts.push(format!(
                "horizontal={pct}% (canScrollRight={}, canScrollLeft={})",
                self.can_scroll_right, self.can_scroll_left
            ));
        }
        Some(format!("SCROLL {}", parts.join(" | ")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockItemInfo {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subrole: Option<String>,
    #[serde(default)]
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredAppInfo {
    pub name: String,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub on_dock: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_bounds: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_active: Option<bool>,
}

use crate::engine::dsl::{SpatialHint, clean_target_with_hint};

/// Built-in bilingual app alias groups. The first entry in each group is the canonical
/// macOS English application name used for `open -a` fallback if no local bundle matched.
const APP_ALIAS_GROUPS: &[&[&str]] = &[
    &["Google Chrome", "Chrome", "谷歌浏览器", "谷歌"],
    &["Finder", "访达"],
    &["Terminal", "终端"],
    &[
        "System Settings",
        "System Preferences",
        "系统设置",
        "系统偏好设置",
        "设置",
    ],
    &["WeChat", "微信"],
    &["Notes", "备忘录"],
    &["Calculator", "计算器"],
    &["Messages", "信息", "短信"],
    &["Calendar", "日历"],
    &["Mail", "邮件", "邮箱"],
    &["Music", "音乐", "Apple Music"],
    &["Photos", "照片", "相册"],
    &["Preview", "预览"],
    &["Activity Monitor", "活动监视器"],
    &["WeCom", "企业微信", "企微"],
    &["DingTalk", "钉钉"],
    &["Feishu", "Lark", "飞书"],
    &["Visual Studio Code", "VS Code", "VSCode", "Code"],
    &["Safari", "Safari浏览器", "Safari 浏览器"],
    &["App Store", "应用商店"],
    &["Launchpad", "启动台"],
    &["Reminders", "提醒事项"],
    &["Maps", "地图"],
    &["Weather", "天气"],
    &["Clock", "时钟"],
    &["Contacts", "通讯录"],
    &["Podcasts", "播客"],
    &["Books", "图书"],
    &["FaceTime", "FaceTime 通话"],
    &["Shortcuts", "快捷指令"],
    &["Voice Memos", "语音备忘录"],
    &["TextEdit", "文本编辑"],
    &["Keynote", "Keynote 讲演"],
    &["Pages", "Pages 文稿"],
    &["Numbers", "Numbers 表格"],
    &["QQ", "腾讯QQ"],
    &["Tencent Meeting", "TencentMeeting", "腾讯会议"],
    &["WPS Office", "WPS"],
    &["iTerm", "iTerm2"],
    &["Sublime Text", "Sublime"],
];

const EDITION_TOKENS: &[&str] = &["3d", "2d", "desktop", "editor", "client", "mac", "app"];
const COMPACT_EDITION_SUFFIXES: &[&str] = &["3d", "2d", "desktop", "editor", "client", "mac"];

fn normalize_ws_lower(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn compact_alnum(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn tokenize_alnum(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn edition_stripped_tokens(s: &str) -> Vec<String> {
    let raw_tokens = tokenize_alnum(s);
    if raw_tokens.is_empty() {
        return raw_tokens;
    }
    let filtered: Vec<String> = raw_tokens
        .iter()
        .filter(|t| !EDITION_TOKENS.contains(&t.as_str()))
        .map(|t| {
            if t.is_ascii() {
                for suf in COMPACT_EDITION_SUFFIXES {
                    if let Some(stem) = t.strip_suffix(suf)
                        && stem.len() >= 3
                    {
                        return stem.to_string();
                    }
                }
            }
            t.clone()
        })
        .collect();
    if filtered.is_empty() {
        raw_tokens
    } else {
        filtered
    }
}

fn has_min_fuzzy_len(s: &str) -> bool {
    let mut ascii_alnum = 0usize;
    let mut non_ascii = 0usize;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            ascii_alnum += 1;
        } else if !ch.is_ascii() && ch.is_alphanumeric() {
            non_ascii += 1;
        }
    }
    non_ascii >= 2 || ascii_alnum >= 3
}

/// Returns bilingual aliases for a cleaned app query (excluding the query itself).
pub fn app_aliases_for(query: &str) -> Vec<&'static str> {
    let q_norm = normalize_ws_lower(query);
    let q_compact = compact_alnum(query);
    if q_norm.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for group in APP_ALIAS_GROUPS {
        let matched = group
            .iter()
            .any(|m| normalize_ws_lower(m) == q_norm || compact_alnum(m) == q_compact);
        if matched {
            for &member in *group {
                if normalize_ws_lower(member) != q_norm && !out.contains(&member) {
                    out.push(member);
                }
            }
        }
    }
    out
}

/// Returns the canonical macOS app name suitable for `/usr/bin/open -a` fallback
/// after stripping natural-language modifiers and resolving bilingual aliases.
pub fn canonical_open_name(raw_query: &str) -> String {
    let cleaned = clean_target_with_hint(raw_query);
    let target = if cleaned.target.is_empty() {
        raw_query.trim().to_string()
    } else {
        cleaned.target
    };
    let q_norm = normalize_ws_lower(&target);
    let q_compact = compact_alnum(&target);
    for group in APP_ALIAS_GROUPS {
        if group
            .iter()
            .any(|m| normalize_ws_lower(m) == q_norm || compact_alnum(m) == q_compact)
            && let Some(&canonical) = group.first()
        {
            return canonical.to_string();
        }
    }
    target
}

/// Returns a spatial priority bonus for Dock items based on the extracted `SpatialHint`.
pub fn dock_spatial_bonus(on_dock: bool, hint: SpatialHint) -> u32 {
    if !on_dock {
        return 0;
    }
    match hint {
        SpatialHint::PreferDock => 60,
        SpatialHint::None => 20,
        SpatialHint::PreferDesktop => 0,
    }
}

fn score_single_query(candidate: &str, query: &str) -> u32 {
    let c_norm = normalize_ws_lower(candidate);
    let q_norm = normalize_ws_lower(query);
    if c_norm.is_empty() || q_norm.is_empty() {
        return 0;
    }

    // Tier 1: Exact normalized match
    if c_norm == q_norm {
        return 1000;
    }

    // Tier 2: Compact alphanumeric exact match (e.g. "VSCode" == "VS Code", "TencentMeeting" == "Tencent Meeting")
    let c_compact = compact_alnum(&c_norm);
    let q_compact = compact_alnum(&q_norm);
    if !c_compact.is_empty() && c_compact == q_compact {
        return 880;
    }

    // Tier 3: Edition-normalized exact match (e.g. "Unity 3D" / "Unity3D" / "Unity Editor" -> "Unity")
    let c_ed_tokens = edition_stripped_tokens(&c_norm);
    let q_ed_tokens = edition_stripped_tokens(&q_norm);
    let c_ed_compact = c_ed_tokens.join("");
    let q_ed_compact = q_ed_tokens.join("");
    if c_ed_compact.chars().count() >= 2 && c_ed_compact == q_ed_compact {
        return 820;
    }

    let c_tokens = tokenize_alnum(&c_norm);
    let q_tokens = tokenize_alnum(&q_norm);

    // Tier 4: Candidate starts with query at word boundary (e.g. "Google" -> "Google Chrome", "Unity" -> "Unity Hub")
    if (has_min_fuzzy_len(&q_norm) || q_tokens.len() == 1 && c_tokens.first() == q_tokens.first())
        && !q_tokens.is_empty()
        && c_tokens.len() >= q_tokens.len()
        && c_tokens[..q_tokens.len()] == q_tokens[..]
    {
        let ratio = ((q_compact.chars().count() * 80) / c_compact.chars().count().max(1)) as u32;
        return 660 + ratio.min(80);
    }

    // Tier 5: Candidate contains query (all query tokens present, or prefix/CJK containment)
    if has_min_fuzzy_len(&q_norm) {
        if !q_tokens.is_empty() && q_tokens.iter().all(|qt| c_tokens.contains(qt)) {
            let ratio =
                ((q_compact.chars().count() * 80) / c_compact.chars().count().max(1)) as u32;
            return 600 + ratio.min(80);
        }
        if c_norm.starts_with(&q_norm)
            || c_tokens.iter().any(|ct| ct.starts_with(&q_norm))
            || (!q_norm.is_ascii() && c_norm.contains(&q_norm))
            || (q_compact.chars().count() >= 5 && c_compact.contains(&q_compact))
        {
            let ratio =
                ((q_compact.chars().count() * 70) / c_compact.chars().count().max(1)) as u32;
            return 540 + ratio.min(70);
        }
        // Edition-stripped query contained as whole token(s) in candidate (e.g. "Unity 3D" -> "Unity Hub" fallback)
        if q_ed_compact != q_compact
            && has_min_fuzzy_len(&q_ed_compact)
            && q_ed_tokens.iter().all(|qt| c_tokens.contains(qt))
        {
            let ratio =
                ((q_ed_compact.chars().count() * 60) / c_compact.chars().count().max(1)) as u32;
            return 480 + ratio.min(60);
        }
    }

    // Tier 6: Reverse containment — cleaned query contains candidate's full name as whole word/token
    // (min length >= 3 ASCII or >= 2 CJK), e.g. query "Unity Hub" or "Unity 2022" vs candidate "Unity".
    if has_min_fuzzy_len(&c_norm) {
        if !c_tokens.is_empty() && c_tokens.iter().all(|ct| q_tokens.contains(ct)) {
            let ratio =
                ((c_compact.chars().count() * 80) / q_compact.chars().count().max(1)) as u32;
            return 420 + ratio.min(80);
        }
        if !c_norm.is_ascii() && q_norm.contains(&c_norm) {
            let ratio =
                ((c_compact.chars().count() * 70) / q_compact.chars().count().max(1)) as u32;
            return 410 + ratio.min(70);
        }
        // Compact digit/version suffix (e.g. query "Unity6000" -> candidate "Unity")
        if c_compact.chars().count() >= 3
            && q_compact.starts_with(&c_compact)
            && q_compact[c_compact.len()..]
                .chars()
                .all(|ch| ch.is_ascii_digit() || ch == 'd')
        {
            return 450;
        }
    }

    0
}

/// Ranked fuzzy app-name scorer (0 = no match, higher = better match).
/// Cleans natural-language spatial/object modifiers, resolves bilingual aliases,
/// normalizes edition suffixes (`3d`, `2d`, `desktop`, `editor`, `client`, `mac`, `app`),
/// and performs bidirectional token/containment scoring.
pub fn score_app_name(candidate: &str, raw_query: &str) -> u32 {
    let cleaned = clean_target_with_hint(raw_query);
    let query = if cleaned.target.is_empty() {
        raw_query.trim()
    } else {
        cleaned.target.as_str()
    };
    if candidate.trim().is_empty() || query.is_empty() {
        return 0;
    }

    let mut best = score_single_query(candidate, query);
    // Also score against raw query if cleaning changed something meaningful (e.g. UI label literally containing "App")
    if query != raw_query.trim() {
        best = best.max(score_single_query(candidate, raw_query.trim()));
    }

    for alias in app_aliases_for(query) {
        let alias_raw = score_single_query(candidate, alias);
        // Scale alias slightly below literal exact match so exact name always beats alias
        let alias_scaled = (alias_raw * 92) / 100;
        best = best.max(alias_scaled);
    }

    best
}

/// Flexible app-name matcher supporting natural-language cleaning, bilingual aliases,
/// compact/edition normalization, and bidirectional token containment.
pub fn app_name_matches(candidate: &str, query: &str) -> bool {
    score_app_name(candidate, query) > 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub pid: i32,
    pub name: String,
    pub bundle_id: Option<String>,
    pub is_active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub window_id: u32,
    pub pid: i32,
    pub app_name: String,
    pub title: String,
    pub bounds: Rect,
    pub is_on_screen: bool,
    pub is_focused: bool,
    #[serde(default)]
    pub window_layer: i32,
    #[serde(default)]
    pub is_popup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Returns true if an app name or bundle ID corresponds to a Chromium-family browser
/// supporting `--new-window` CLI arguments for dedicated background windows.
pub fn is_chromium_family_app(app_name: &str, bundle_id: Option<&str>) -> bool {
    let name_l = app_name.trim().to_ascii_lowercase();
    if matches!(
        name_l.as_str(),
        "google chrome"
            | "chrome"
            | "chromium"
            | "arc"
            | "brave browser"
            | "brave"
            | "microsoft edge"
            | "edge"
            | "vivaldi"
            | "opera"
    ) || name_l.contains("google chrome")
        || name_l.contains("chromium")
        || name_l.contains("brave browser")
        || name_l.contains("microsoft edge")
    {
        return true;
    }
    if let Some(bid) = bundle_id {
        let bid_l = bid.trim().to_ascii_lowercase();
        if bid_l.starts_with("com.google.chrome")
            || bid_l.starts_with("org.chromium.chromium")
            || bid_l == "company.thebrowser.browser"
            || bid_l.starts_with("com.brave.browser")
            || bid_l.starts_with("com.microsoft.edgemac")
            || bid_l.starts_with("com.vivaldi.vivaldi")
            || bid_l.starts_with("com.operasoftware.opera")
        {
            return true;
        }
    }
    false
}

/// Returns true if an app name or bundle ID corresponds to a known desktop web browser.
pub fn is_browser_app(app_name: &str, bundle_id: Option<&str>) -> bool {
    let name_l = app_name.trim().to_ascii_lowercase();
    if matches!(
        name_l.as_str(),
        "google chrome"
            | "chrome"
            | "chromium"
            | "arc"
            | "brave browser"
            | "brave"
            | "microsoft edge"
            | "edge"
            | "safari"
            | "firefox"
            | "orion"
            | "vivaldi"
            | "opera"
    ) || name_l.contains("google chrome")
        || name_l.contains("chromium")
        || name_l.contains("brave browser")
        || name_l.contains("microsoft edge")
        || name_l.contains("safari")
        || name_l.contains("firefox")
    {
        return true;
    }
    if let Some(bid) = bundle_id {
        let bid_l = bid.trim().to_ascii_lowercase();
        if bid_l.starts_with("com.google.chrome")
            || bid_l.starts_with("org.chromium.chromium")
            || bid_l == "company.thebrowser.browser"
            || bid_l.starts_with("com.brave.browser")
            || bid_l.starts_with("com.microsoft.edgemac")
            || bid_l.starts_with("com.apple.safari")
            || bid_l.starts_with("org.mozilla.firefox")
            || bid_l.starts_with("com.vivaldi.vivaldi")
            || bid_l.starts_with("com.operasoftware.opera")
        {
            return true;
        }
    }
    false
}

/// Validates a URL intended for `/usr/bin/open -a <app> <url>` (or DSL `open_url`).
/// Rejects control characters, leading `-` flags, and unsupported schemes.
pub fn validate_launch_url(raw: &str) -> Result<String, PlatformError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PlatformError::ActionFailed(
            "URL must be non-empty".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(PlatformError::ActionFailed(format!(
            "invalid URL `{trimmed}`: leading `-` is forbidden"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(PlatformError::ActionFailed(
            "invalid URL: control characters are forbidden".to_string(),
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("mailto:")
        || lower.starts_with("orca://");
    if !allowed {
        return Err(PlatformError::ActionFailed(format!(
            "unsupported URL scheme in `{trimmed}` (allowed: http://, https://, file://, mailto:, orca://)"
        )));
    }
    if let Some(scheme_end) = trimmed.find(':')
        && trimmed[..scheme_end].chars().any(char::is_whitespace)
    {
        return Err(PlatformError::ActionFailed(format!(
            "invalid URL `{trimmed}`: whitespace in scheme"
        )));
    }
    Ok(trimmed.to_string())
}

/// Normalizes a raw URL candidate string read from AX attributes or an address bar field.
pub fn normalize_browser_url_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("chrome://")
        || lower.starts_with("edge://")
        || lower.starts_with("brave://")
        || lower.starts_with("arc://")
        || lower.starts_with("about:")
    {
        return Some(trimmed.to_string());
    }
    // Chromium/Safari address bars frequently omit `https://` for display (e.g. `creator.douyin.com/creator-micro/home`).
    if !trimmed.contains(char::is_whitespace)
        && !trimmed.starts_with('/')
        && (trimmed.contains('.') || lower.starts_with("localhost:") || lower == "localhost")
    {
        if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
            return Some(format!("http://{trimmed}"));
        }
        return Some(format!("https://{trimmed}"));
    }
    None
}

/// Pure in-memory fallback: extracts the active browser URL from an already-walked `AxNode` tree
/// by inspecting any address-bar `AXTextField`/`AXComboBox` value without issuing extra AX IPC.
pub fn extract_browser_url_from_ax_tree(root: &AxNode) -> Option<String> {
    if matches!(root.role.as_str(), "AXTextField" | "AXComboBox") && !root.is_secure() {
        let hint = [
            root.label.as_deref(),
            root.title.as_deref(),
            root.placeholder.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ");
        let looks_like_address_bar = hint.contains("地址和搜索")
            || hint.contains("address and search")
            || hint.contains("address bar")
            || hint.contains("地址栏")
            || hint.contains("search or enter website")
            || hint.contains("搜索或输入网站")
            || hint == "address"
            || hint == "location"
            || hint.contains("address and search bar")
            || hint.contains("url");
        if looks_like_address_bar
            && let Some(val) = root.value.as_deref()
            && let Some(url) = normalize_browser_url_candidate(val)
        {
            return Some(url);
        }
    }
    for child in &root.children {
        if let Some(url) = extract_browser_url_from_ax_tree(child) {
            return Some(url);
        }
    }
    None
}

/// Selects the best matching window according to v1.4 multi-window priority:
/// 1. Exact `windowId` match
/// 2. `window` title substring match
/// 3. Best app-name score (when `app` filter is specified)
/// 4. Focused window (`is_focused == true`)
/// 5. Regular layer (`!is_popup`) over unfocused popup
/// 6. Largest on-screen area (`width * height`)
///
/// Also returns `other_windows_count` (number of additional open windows belonging to the same PID).
pub fn select_best_window(
    all_windows: &[WindowInfo],
    selector: &TargetSelector,
) -> Option<(WindowInfo, usize)> {
    let mut filtered: Vec<WindowInfo> = all_windows
        .iter()
        .filter(|w| {
            if let Some(wid) = selector.window_id
                && w.window_id != wid
            {
                return false;
            }
            if let Some(pid) = selector.pid
                && w.pid != pid
            {
                return false;
            }
            if let Some(app_q) = selector.app.as_deref() {
                let q = app_q.trim().to_ascii_lowercase();
                if !q.is_empty()
                    && score_app_name(&w.app_name, app_q) == 0
                    && !w.app_name.to_ascii_lowercase().contains(&q)
                {
                    return false;
                }
            }
            if let Some(win_q) = selector.window.as_deref() {
                let q = win_q.trim().to_ascii_lowercase();
                if !q.is_empty() && !w.title.to_ascii_lowercase().contains(&q) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    if filtered.is_empty() {
        return None;
    }

    let app_q = selector
        .app
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let win_q = selector
        .window
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    filtered.sort_by(|a, b| {
        let a_wid_exact = selector.window_id.is_some_and(|wid| a.window_id == wid);
        let b_wid_exact = selector.window_id.is_some_and(|wid| b.window_id == wid);

        let a_win_match = win_q
            .as_deref()
            .is_some_and(|q| a.title.to_ascii_lowercase().contains(q));
        let b_win_match = win_q
            .as_deref()
            .is_some_and(|q| b.title.to_ascii_lowercase().contains(q));

        let a_app_score = app_q.map_or(0, |q| score_app_name(&a.app_name, q));
        let b_app_score = app_q.map_or(0, |q| score_app_name(&b.app_name, q));

        let a_area = (a.bounds.width.max(0.0) * a.bounds.height.max(0.0)).round() as u64;
        let b_area = (b.bounds.width.max(0.0) * b.bounds.height.max(0.0)).round() as u64;

        b_wid_exact
            .cmp(&a_wid_exact)
            .then(b_win_match.cmp(&a_win_match))
            .then(b_app_score.cmp(&a_app_score))
            .then(b.is_focused.cmp(&a.is_focused))
            .then(a.is_popup.cmp(&b.is_popup))
            .then(b_area.cmp(&a_area))
    });

    let chosen = filtered.into_iter().next()?;
    let same_pid_count = all_windows
        .iter()
        .filter(|w| w.pid == chosen.pid && !w.is_popup)
        .count()
        .max(1);
    let other_windows_count = same_pid_count.saturating_sub(1);
    Some((chosen, other_windows_count))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AxNode {
    /// Deterministic path-based identifier inside a snapshot (e.g. "0.2.1").
    pub path: String,
    pub role: String,
    pub subrole: Option<String>,
    pub title: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub placeholder: Option<String>,
    pub enabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub secure: bool,
    pub bounds: Option<Rect>,
    pub actions: Vec<String>,
    pub children: Vec<AxNode>,
}

impl AxNode {
    pub fn display_label(&self) -> String {
        for text in [
            self.label.as_deref(),
            self.title.as_deref(),
            self.placeholder.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        String::new()
    }

    pub fn effective_text(&self) -> String {
        let label = self.display_label();
        if !label.is_empty() {
            return label;
        }
        if self.role == "AXStaticText"
            && !self.is_secure()
            && let Some(v) = self.value.as_deref()
        {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        String::new()
    }

    pub fn is_secure(&self) -> bool {
        self.secure
            || self.role == "AXSecureTextField"
            || self.subrole.as_deref() == Some("AXSecureTextField")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSelector {
    pub app: Option<String>,
    pub pid: Option<i32>,
    pub bundle_id: Option<String>,
    pub window: Option<String>,
    pub window_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserveOptions {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub include_menus: bool,
    #[serde(default)]
    pub query: Option<String>,
}

impl Default for ObserveOptions {
    fn default() -> Self {
        Self {
            max_nodes: 1200,
            max_depth: 18,
            include_menus: false,
            query: None,
        }
    }
}

/// Compiled query filter supporting case-insensitive `|`-separated substring terms
/// and optional regex patterns (e.g. `作品|推荐` or `作品.*18`).
#[derive(Debug, Clone)]
pub struct QueryMatcher {
    terms: Vec<String>,
    regex: Option<regex::Regex>,
}

impl QueryMatcher {
    pub fn compile(query: Option<&str>) -> Option<Self> {
        let raw = query?.trim();
        if raw.is_empty() {
            return None;
        }
        let terms: Vec<String> = raw
            .split('|')
            .map(|part| part.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        if terms.is_empty() {
            return None;
        }
        let has_regex_meta = raw.contains(".*")
            || raw.contains(".+")
            || raw.contains("\\d")
            || raw.contains("\\w")
            || raw.contains('[')
            || raw.contains('^')
            || raw.contains('$');
        let regex = if has_regex_meta {
            regex::RegexBuilder::new(raw)
                .case_insensitive(true)
                .build()
                .ok()
        } else {
            None
        };
        Some(Self { terms, regex })
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    pub fn matches_str(&self, text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();
        if self.terms.iter().any(|t| lower.contains(t)) {
            return true;
        }
        self.regex.as_ref().is_some_and(|re| re.is_match(trimmed))
    }

    pub fn matches_fields(
        &self,
        short_role: &str,
        title: Option<&str>,
        description: Option<&str>,
        value: Option<&str>,
        placeholder: Option<&str>,
    ) -> bool {
        if self.matches_str(short_role) {
            return true;
        }
        for field in [title, description, value, placeholder]
            .into_iter()
            .flatten()
        {
            if self.matches_str(field) {
                return true;
            }
        }
        false
    }
}

/// Returns true if an `AXActions` slice contains a meaningful interactive action
/// (excluding ubiquitous web actions like `AXScrollToVisible` and `AXShowMenu`).
pub fn has_meaningful_web_action(actions: &[String]) -> bool {
    actions.iter().any(|a| {
        matches!(
            a.as_str(),
            "AXPress" | "AXConfirm" | "AXIncrement" | "AXDecrement" | "AXPick"
        )
    })
}

/// Returns true for empty, non-interactive layout wrapper nodes inside `AXWebArea`
/// that should be compressed transparently without counting against `max_nodes`.
pub fn is_transparent_web_wrapper(
    role: &str,
    title: Option<&str>,
    label: Option<&str>,
    value: Option<&str>,
    placeholder: Option<&str>,
    actions: &[String],
) -> bool {
    let wrapper_role = matches!(
        role,
        "AXGroup" | "AXGenericElement" | "AXSection" | "AXList" | "AXUnknown"
    );
    if !wrapper_role {
        return false;
    }
    let has_text = [title, label, value, placeholder]
        .into_iter()
        .flatten()
        .any(|s| !s.trim().is_empty());
    !has_text && !has_meaningful_web_action(actions)
}

/// Returns true if a node inside `AXWebArea` is provably zero-sized (`<= 1px`) or
/// completely outside the visible window bounds (with a 24px margin).
/// Never prunes nodes whose `bounds` are `None` or structural `AXWebArea`/`AXScrollArea` roots.
pub fn is_web_node_pruned_by_geometry(
    role: &str,
    bounds: Option<Rect>,
    window_bounds: Rect,
) -> bool {
    if matches!(role, "AXWebArea" | "AXScrollArea") {
        return false;
    }
    let Some(r) = bounds else {
        return false;
    };
    let is_container = matches!(
        role,
        "AXGroup" | "AXGenericElement" | "AXSection" | "AXList" | "AXUnknown"
    );
    if is_container {
        // Prune 0x0 / 1x1 hidden sr-only containers, but allow full-width 0-height CSS wrappers
        // whose overflow children might still paint in the viewport.
        if r.width <= 1.0 && r.height <= 1.0 {
            return true;
        }
    } else if r.width <= 1.0 || r.height <= 1.0 {
        return true;
    }

    if window_bounds.width <= 10.0 || window_bounds.height <= 10.0 {
        return false;
    }
    // Only viewport-clip when both axes are positive (real laid-out box)
    if r.width <= 1.0 || r.height <= 1.0 {
        return false;
    }
    let m = WEB_VIEWPORT_MARGIN_PX;
    (r.y + r.height) < (window_bounds.y - m)
        || r.y > (window_bounds.y + window_bounds.height + m)
        || (r.x + r.width) < (window_bounds.x - m)
        || r.x > (window_bounds.x + window_bounds.width + m)
}

/// Pure-Rust implementation of smart deep viewport-pruned Web AX traversal,
/// `AXWebArea`-first prioritization, transparent wrapper compression, and
/// query-before-truncate filtering over an in-memory `AxNode` tree.
pub fn walk_and_prune_ax_tree(
    root: &AxNode,
    window_bounds: Rect,
    options: &ObserveOptions,
) -> (AxNode, usize, bool) {
    let matcher = QueryMatcher::compile(options.query.as_deref());
    let max_visited = if matcher.is_some() {
        MAX_VISITED_WITH_QUERY
    } else {
        MAX_VISITED_NO_QUERY
    };
    let mut visited = 0usize;
    let mut kept = 0usize;
    let mut truncated = false;

    // Locate any AXWebArea nodes in the tree for AXWebArea-first prioritization.
    let mut web_area_paths: Vec<String> = Vec::new();
    let mut web_areas: Vec<&AxNode> = Vec::new();
    collect_web_area_refs(root, 0, &mut web_areas);
    for wa in &web_areas {
        web_area_paths.push(wa.path.clone());
    }

    let mut out_root = AxNode {
        children: Vec::new(),
        ..root.clone()
    };
    visited += 1;
    if matcher.is_none() {
        kept += 1;
    }

    if !web_areas.is_empty() {
        // Reserve ~80% of max_nodes for AXWebArea content when no query is provided;
        // when query IS provided, give the full max_nodes budget to query matches.
        let web_kept_cap = if matcher.is_some() {
            options.max_nodes
        } else {
            (options.max_nodes * 4 / 5)
                .max(options.max_nodes.saturating_sub(24))
                .max(1)
        };
        for wa in web_areas {
            if kept >= web_kept_cap || visited >= max_visited {
                truncated = true;
                break;
            }
            let walked = walk_in_memory_node(
                wa,
                0,
                true,
                window_bounds,
                options.max_depth.max(WEB_AREA_MAX_DEPTH),
                web_kept_cap,
                max_visited,
                matcher.as_ref(),
                &[],
                &mut visited,
                &mut kept,
                &mut truncated,
            );
            out_root.children.extend(walked);
        }
    }

    // Walk remaining non-AXWebArea chrome within the remaining budget
    for child in &root.children {
        if kept >= options.max_nodes || visited >= max_visited {
            truncated = true;
            break;
        }
        if web_area_paths.contains(&child.path) {
            continue;
        }
        let walked = walk_in_memory_node(
            child,
            1,
            false,
            window_bounds,
            options.max_depth,
            options.max_nodes,
            max_visited,
            matcher.as_ref(),
            &web_area_paths,
            &mut visited,
            &mut kept,
            &mut truncated,
        );
        out_root.children.extend(walked);
    }

    (out_root, kept.max(1), truncated)
}

fn collect_web_area_refs<'a>(node: &'a AxNode, depth: usize, out: &mut Vec<&'a AxNode>) {
    if depth > 10 || out.len() >= 4 {
        return;
    }
    if node.role == "AXWebArea" {
        out.push(node);
        return;
    }
    if matches!(node.role.as_str(), "AXToolbar" | "AXMenuBar" | "AXMenu") {
        return;
    }
    for child in &node.children {
        collect_web_area_refs(child, depth + 1, out);
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_in_memory_node(
    node: &AxNode,
    depth: usize,
    in_web_area: bool,
    window_bounds: Rect,
    max_depth: usize,
    kept_cap: usize,
    max_visited: usize,
    matcher: Option<&QueryMatcher>,
    skip_paths: &[String],
    visited: &mut usize,
    kept: &mut usize,
    truncated: &mut bool,
) -> Vec<AxNode> {
    if skip_paths.iter().any(|p| p == &node.path) {
        return Vec::new();
    }
    if *visited >= max_visited || *kept >= kept_cap {
        *truncated = true;
        return Vec::new();
    }
    *visited += 1;

    let now_in_web = in_web_area || node.role == "AXWebArea";
    let eff_max_depth = if now_in_web {
        max_depth.max(WEB_AREA_MAX_DEPTH)
    } else {
        max_depth
    };

    if now_in_web && is_web_node_pruned_by_geometry(&node.role, node.bounds, window_bounds) {
        return Vec::new();
    }

    let is_transparent = now_in_web
        && is_transparent_web_wrapper(
            &node.role,
            node.title.as_deref(),
            node.label.as_deref(),
            node.value.as_deref(),
            node.placeholder.as_deref(),
            &node.actions,
        );

    let matches_q = matcher.is_none_or(|m| {
        let short = crate::engine::snapshot::short_role_name(&node.role);
        m.matches_fields(
            short,
            node.title.as_deref(),
            node.label.as_deref(),
            if node.is_secure() {
                None
            } else {
                node.value.as_deref()
            },
            node.placeholder.as_deref(),
        )
    });

    let emit_self = if matcher.is_some() {
        matches_q && !is_transparent
    } else {
        !is_transparent
    };

    if emit_self {
        *kept += 1;
    }

    let mut collected_children = Vec::new();
    if depth < eff_max_depth {
        for child in &node.children {
            if *kept >= kept_cap || *visited >= max_visited {
                *truncated = true;
                break;
            }
            let sub = walk_in_memory_node(
                child,
                depth + 1,
                now_in_web,
                window_bounds,
                eff_max_depth,
                kept_cap,
                max_visited,
                matcher,
                skip_paths,
                visited,
                kept,
                truncated,
            );
            collected_children.extend(sub);
        }
    } else if !node.children.is_empty() {
        *truncated = true;
    }

    if emit_self {
        let mut cloned = node.clone();
        cloned.children = collected_children;
        vec![cloned]
    } else {
        // Transparent wrapper or non-matching ancestor in query mode: hoist kept descendants
        // while preserving each descendant's exact original AX path!
        collected_children
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawAxTree {
    pub app: AppInfo,
    pub window: WindowInfo,
    pub root: AxNode,
    pub node_count: usize,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_info: Option<ScrollInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_windows_count: Option<usize>,
}

/// Extracts scrollability metadata from an in-memory `AxNode` tree (inspecting `AXScrollBar`
/// values and oversized `AXWebArea` content bounds). Used as a portable fallback and for mock tests.
pub fn extract_scroll_info_from_ax_tree(root: &AxNode, window_bounds: Rect) -> Option<ScrollInfo> {
    let mut info = ScrollInfo::default();
    collect_scroll_info_from_node(root, window_bounds, &mut info);
    if info.is_scrollable() {
        Some(info)
    } else {
        None
    }
}

fn collect_scroll_info_from_node(node: &AxNode, window_bounds: Rect, info: &mut ScrollInfo) {
    if node.role == "AXScrollBar" && node.enabled {
        let orientation_hint = [
            node.subrole.as_deref(),
            node.label.as_deref(),
            node.title.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ");

        let is_horizontal = orientation_hint.contains("horizontal")
            || (!orientation_hint.contains("vertical")
                && node
                    .bounds
                    .is_some_and(|b| b.width > b.height * 2.0 && b.height > 0.0));

        let val = node
            .value
            .as_deref()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let pct = (val * 100.0).round() as u8;

        if is_horizontal {
            if !info.horizontal_scrollable {
                info.horizontal_scrollable = true;
                info.horizontal_pct = Some(pct);
                info.can_scroll_left = val > 0.01;
                info.can_scroll_right = val < 0.99;
            }
        } else if !info.vertical_scrollable {
            info.vertical_scrollable = true;
            info.vertical_pct = Some(pct);
            info.can_scroll_up = val > 0.01;
            info.can_scroll_down = val < 0.99;
        }
    } else if node.role == "AXWebArea"
        && let Some(wb) = node.bounds
        && window_bounds.height > 40.0
        && wb.height > window_bounds.height + 24.0
        && !info.vertical_scrollable
    {
        let max_scroll = (wb.height - window_bounds.height).max(1.0);
        let scrolled = (window_bounds.y - wb.y).clamp(0.0, max_scroll);
        let ratio = (scrolled / max_scroll).clamp(0.0, 1.0);
        info.vertical_scrollable = true;
        info.vertical_pct = Some((ratio * 100.0).round() as u8);
        info.can_scroll_up = ratio > 0.01;
        info.can_scroll_down = ratio < 0.99;
    }

    for child in &node.children {
        collect_scroll_info_from_node(child, window_bounds, info);
    }
}

/// Extracts concise top-level menu bar labels (and open menu items) from an `AXMenuBar` subtree.
pub fn extract_menus_from_ax_node(node: &AxNode, out: &mut Vec<String>) {
    if node.role == "AXMenuBarItem" {
        let lbl = node.effective_text();
        if !lbl.is_empty() && !out.contains(&lbl) {
            out.push(lbl.clone());
        }
        for child in &node.children {
            if child.role == "AXMenu" {
                for item in &child.children {
                    if item.role == "AXMenuItem" {
                        let item_lbl = item.effective_text();
                        if !item_lbl.is_empty() {
                            let entry = if lbl.is_empty() {
                                item_lbl
                            } else {
                                format!("{lbl} > {item_lbl}")
                            };
                            if !out.contains(&entry) {
                                out.push(entry);
                            }
                        }
                    }
                }
            }
        }
        return;
    }
    for child in &node.children {
        extract_menus_from_ax_node(child, out);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickKind {
    Single,
    Double,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyChord {
    pub key: String,
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyChord {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut chord = KeyChord {
            key: String::new(),
            cmd: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let parts: Vec<&str> = spec
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return Err("empty key chord".to_string());
        }
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "meta" | "super" => chord.cmd = true,
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "opt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                other => {
                    if !chord.key.is_empty() {
                        return Err(format!("multiple base keys in chord: {spec}"));
                    }
                    chord.key = other.to_string();
                }
            }
        }
        if chord.key.is_empty() {
            return Err(format!("missing base key in chord: {spec}"));
        }
        Ok(chord)
    }

    pub fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if self.cmd {
            parts.push("cmd");
        }
        if self.ctrl {
            parts.push("ctrl");
        }
        if self.alt {
            parts.push("alt");
        }
        if self.shift {
            parts.push("shift");
        }
        parts.push(self.key.as_str());
        parts.join("+")
    }

    /// Returns true for macOS system-global shortcuts that MUST be delivered via
    /// `CGEventPost(kCGHIDEventTap, ...)` instead of `CGEventPostToPid` so WindowServer /
    /// Spotlight / Mission Control / App Switcher handle them.
    pub fn is_macos_global_shortcut(&self) -> bool {
        let k = self.key.to_ascii_lowercase();
        (self.cmd && !self.ctrl && !self.alt && !self.shift && k == "space")
            || (self.ctrl && !self.cmd && !self.alt && !self.shift && k == "space")
            || (self.cmd && !self.ctrl && !self.alt && k == "tab")
            || (self.ctrl
                && !self.cmd
                && !self.alt
                && !self.shift
                && matches!(k.as_str(), "up" | "down" | "left" | "right"))
    }
}

pub struct WatchSubscription {
    pub notify: std::sync::Arc<Notify>,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl WatchSubscription {
    pub fn new(
        notify: std::sync::Arc<Notify>,
        stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> Self {
        Self { notify, stop_tx }
    }
}

impl Drop for WatchSubscription {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundLaunchOutcome {
    pub detail: String,
    pub pid: Option<i32>,
    pub focus_preserved: bool,
}

#[async_trait]
pub trait PlatformDriver: Send + Sync {
    async fn permissions(&self) -> PermissionStatus;
    async fn list_apps(&self, query: Option<&str>) -> Result<Vec<AppInfo>, PlatformError>;
    async fn discover_apps(
        &self,
        query: Option<&str>,
        include_installed: bool,
    ) -> Result<Vec<DiscoveredAppInfo>, PlatformError> {
        let running = self.list_apps(query).await?;
        let _ = include_installed;
        Ok(running
            .into_iter()
            .map(|a| DiscoveredAppInfo {
                name: a.name,
                running: true,
                pid: Some(a.pid),
                bundle_id: a.bundle_id,
                path: None,
                on_dock: false,
                dock_bounds: None,
                is_active: Some(a.is_active),
            })
            .collect())
    }
    async fn list_dock_items(&self) -> Result<(WindowInfo, Vec<DockItemInfo>), PlatformError> {
        let tree = self
            .observe_tree(
                &TargetSelector {
                    app: Some("Dock".to_string()),
                    ..TargetSelector::default()
                },
                ObserveOptions::default(),
            )
            .await?;
        let mut items = Vec::new();
        collect_dock_items_from_ax(&tree.root, &mut items);
        Ok((tree.window, items))
    }
    async fn launch_app_by_open(&self, app_or_path: &str) -> Result<String, PlatformError> {
        let _ = app_or_path;
        Err(PlatformError::Unsupported(
            "launch_app_by_open is not implemented on this driver".to_string(),
        ))
    }
    async fn launch_app_with_url(
        &self,
        app_or_path: &str,
        url: &str,
    ) -> Result<String, PlatformError> {
        let _ = (app_or_path, url);
        Err(PlatformError::Unsupported(
            "launch_app_with_url is not implemented on this driver".to_string(),
        ))
    }
    /// Non-interfering background app/URL launch (`NSWorkspaceOpenConfiguration(activates=NO)`
    /// + `FocusRestoreGuard`). NEVER calls `/usr/bin/open -a` or activates the target.
    async fn launch_app_background(
        &self,
        app_or_path: &str,
        bundle_id: Option<&str>,
        url: Option<&str>,
        new_window: bool,
    ) -> Result<BackgroundLaunchOutcome, PlatformError> {
        let _ = (app_or_path, bundle_id, url, new_window);
        Err(PlatformError::Unsupported(
            "launch_app_background is not implemented on this driver".to_string(),
        ))
    }
    /// Returns the PID of the currently frontmost macOS application (for FocusRestoreGuard).
    async fn frontmost_pid(&self) -> Option<i32> {
        None
    }
    /// Detect a window switch even if the user stays in the same process.
    async fn focus_identity(&self) -> Option<(i32, Option<u32>)> {
        let pid = self.frontmost_pid().await?;
        let windows = self
            .list_windows(&TargetSelector {
                pid: Some(pid),
                ..Default::default()
            })
            .await
            .ok()?;
        let mut focused = windows.iter().filter(|w| w.is_focused);
        let id = focused
            .next()
            .map(|w| w.window_id)
            .filter(|id| *id != 0 && focused.next().is_none());
        Some((pid, id))
    }
    /// Restores foreground focus to `pid` if another app stole focus during a background op.
    async fn restore_frontmost_pid(&self, pid: i32) -> bool {
        let _ = pid;
        true
    }
    async fn list_windows(
        &self,
        selector: &TargetSelector,
    ) -> Result<Vec<WindowInfo>, PlatformError>;
    async fn observe_tree(
        &self,
        selector: &TargetSelector,
        options: ObserveOptions,
    ) -> Result<RawAxTree, PlatformError>;

    async fn capture_window_png(&self, window: &WindowInfo) -> Result<Vec<u8>, PlatformError>;

    async fn ocr_window(
        &self,
        window: &WindowInfo,
    ) -> Result<Vec<macos_ocr::OcrObservation>, PlatformError> {
        let png = self.capture_window_png(window).await?;
        macos_ocr::recognize_image_bytes(&png).await
    }

    async fn focus_window(&self, window: &WindowInfo) -> Result<(), PlatformError>;
    async fn ax_press(&self, window: &WindowInfo, node_path: &str) -> Result<(), PlatformError>;
    /// Shared, single-use frame actions must not degrade into a path-only click.
    async fn press_frame_button(
        &self,
        _window: &WindowInfo,
        _node: &crate::engine::snapshot::IndexedElement,
        _front: ProtectedWindow,
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "checked button unavailable".into(),
        ))
    }
    /// Only exact, pre-validated navigation controls. Never fall back to a
    /// parent, coordinates, key events or AXConfirm for the draft skill.
    async fn press_navigation(
        &self,
        window: &WindowInfo,
        node: &AxNode,
    ) -> Result<(), PlatformError> {
        let _ = (window, node);
        Err(PlatformError::Unsupported(
            "checked navigation unavailable".into(),
        ))
    }
    /// Background Tier 1: performs `AXPress` on `node_path`, automatically walking up 1-4
    /// `AXParent` ancestors when the resolved node is `AXStaticText` or lacks `AXPress`.
    async fn ax_press_or_ancestor(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<String, PlatformError> {
        self.ax_press(window, node_path)
            .await
            .map(|()| "ax_press".to_string())
    }
    /// Background Tier 2: hit-tests `(x, y)` inside `window.pid` via
    /// `AXUIElementCopyElementAtPosition`, walks up to a pressable ancestor, and invokes `AXPress`.
    async fn ax_press_at_position(
        &self,
        window: &WindowInfo,
        x: f64,
        y: f64,
    ) -> Result<String, PlatformError> {
        let _ = (window, x, y);
        Err(PlatformError::Unsupported(
            "ax_press_at_position is not implemented on this driver".to_string(),
        ))
    }
    /// Background hover helper: attempts `AXShowAlternateUI` without moving the physical cursor.
    async fn ax_show_alternate_ui(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError> {
        let _ = (window, node_path);
        Err(PlatformError::Unsupported(
            "ax_show_alternate_ui is not implemented on this driver".to_string(),
        ))
    }
    async fn ax_set_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
        value: &str,
    ) -> Result<(), PlatformError>;
    async fn ax_set_focused(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<(), PlatformError>;
    async fn ax_show_menu(&self, window: &WindowInfo, node_path: &str)
    -> Result<(), PlatformError>;
    async fn ax_read_value(
        &self,
        window: &WindowInfo,
        node_path: &str,
    ) -> Result<Option<String>, PlatformError>;

    async fn mouse_click(
        &self,
        x: f64,
        y: f64,
        kind: ClickKind,
        pid: Option<i32>,
    ) -> Result<(), PlatformError>;
    async fn mouse_move(&self, x: f64, y: f64) -> Result<(), PlatformError>;
    /// PID-targeted background hover (`CGEventPostToPid` only — never warps physical cursor).
    async fn mouse_move_pid(&self, x: f64, y: f64, pid: i32) -> Result<(), PlatformError> {
        let _ = (x, y, pid);
        Err(PlatformError::Unsupported(
            "mouse_move_pid is not implemented on this driver".to_string(),
        ))
    }
    async fn mouse_hold(&self, x: f64, y: f64, duration_ms: u64) -> Result<(), PlatformError>;
    async fn mouse_drag(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> Result<(), PlatformError>;
    async fn mouse_scroll(&self, x: f64, y: f64, dx: i32, dy: i32) -> Result<(), PlatformError>;
    /// PID-targeted background scroll (`CGEventPostToPid` only — never warps physical cursor).
    async fn mouse_scroll_pid(
        &self,
        x: f64,
        y: f64,
        dx: i32,
        dy: i32,
        pid: i32,
    ) -> Result<(), PlatformError> {
        let _ = (x, y, dx, dy, pid);
        Err(PlatformError::Unsupported(
            "mouse_scroll_pid is not implemented on this driver".to_string(),
        ))
    }

    async fn type_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError>;
    async fn paste_text(&self, text: &str, pid: Option<i32>) -> Result<(), PlatformError>;
    async fn send_key_chord(&self, chord: &KeyChord, pid: Option<i32>)
    -> Result<(), PlatformError>;

    async fn cursor_position(&self) -> Option<(f64, f64)>;
    async fn seconds_since_last_user_mouse_move(&self) -> Option<f64>;

    async fn subscribe_ui_changes(&self, pid: i32) -> Result<WatchSubscription, PlatformError>;
}

pub fn collect_dock_items_from_ax(node: &AxNode, out: &mut Vec<DockItemInfo>) {
    if node.role == "AXDockItem" {
        let name = node.display_label();
        if !name.is_empty() {
            out.push(DockItemInfo {
                name,
                path: node.path.clone(),
                bounds: node.bounds,
                subrole: node.subrole.clone(),
                actions: node.actions.clone(),
            });
        }
    }
    for child in &node.children {
        collect_dock_items_from_ax(child, out);
    }
}
