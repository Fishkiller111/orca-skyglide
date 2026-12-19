use crate::config::{ExecutionMode, SafetyConfig};
use crate::engine::dsl::DslCommand;
use crate::engine::snapshot::IndexedElement;
use crate::platform::{KeyChord, PlatformDriver, Rect};
use serde::{Deserialize, Serialize};

const SENSITIVE_ACTION_KEYWORDS: &[&str] = &[
    "send",
    "delete",
    "remove",
    "pay",
    "purchase",
    "transfer",
    "publish",
    "drop",
    "format",
    "revoke",
    "grant access",
    "erase",
    "destroy",
    "checkout",
    "wire",
    "发送",
    "删除",
    "支付",
    "转账",
    "发布",
    "清空",
];

const DANGEROUS_CHORDS: &[&str] = &[
    "cmd+q",
    "cmd+alt+esc",
    "cmd+shift+delete",
    "cmd+delete",
    "ctrl+alt+delete",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SafetyDecision {
    Allow,
    PreviewOnly { reason: String },
    Block { code: String, reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalDecision {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApprovalInfo {
    pub approval_id: String,
    pub run_id: String,
    pub action: String,
    pub code: String,
    pub reason: String,
    pub app: String,
    pub window_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Rect>,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    pub timeout_ms: u64,
}

/// Returns an actionable refusal hint when a key chord is known to force foreground
/// activation or steal global input focus on macOS in `background` mode.
pub fn background_focus_stealing_shortcut_hint(chord: &KeyChord) -> Option<&'static str> {
    let k = chord.key.to_ascii_lowercase();
    if chord.cmd && !chord.ctrl && !chord.alt && !chord.shift && k == "l" {
        return Some(
            "Use launch({app, url, newWindow: true}) or DSL open_url instead of cmd+l in background mode",
        );
    }
    if chord.cmd && chord.shift && !chord.ctrl && !chord.alt && k == "g" {
        return Some(
            "Shortcut cmd+shift+g steals focus via Finder Go-to-Folder sheet; avoid in background mode or retry with mode='drive' if foreground control is authorized",
        );
    }
    if chord.cmd && !chord.ctrl && !chord.alt && k == "tab" {
        return Some(
            "Shortcut cmd+tab switches foreground apps and violates the background No-Foreground Contract",
        );
    }
    if (chord.cmd || chord.ctrl) && !chord.alt && !chord.shift && k == "space" {
        return Some(
            "Shortcut triggers Spotlight/input switcher and steals foreground focus; forbidden in background mode",
        );
    }
    if chord.ctrl
        && !chord.cmd
        && !chord.alt
        && !chord.shift
        && matches!(k.as_str(), "up" | "down" | "left" | "right")
    {
        return Some(
            "Mission Control global shortcut steals screen focus; forbidden in background mode",
        );
    }
    None
}

/// Returns whether a blocked safety code is eligible for interactive user confirmation.
/// Password/secure fields and background_unavailable refusals are strictly non-approvable.
pub fn is_approvable_block_code(code: &str) -> bool {
    matches!(
        code,
        "risky-action-blocked"
            | "risky-menu-blocked"
            | "risky-hotkey-blocked"
            | "raw-coord-requires-drive"
    )
}

pub fn evaluate_command_safety(
    cmd: &DslCommand,
    target_elem: Option<&IndexedElement>,
    mode: ExecutionMode,
    cfg: &SafetyConfig,
    allow_risky: bool,
) -> SafetyDecision {
    // Secure password fields are ALWAYS refused unless explicitly disabled in config
    if cfg.block_secure_fields
        && let Some(el) = target_elem
        && el.secure
    {
        return SafetyDecision::Block {
            code: "secure-field-refused".to_string(),
            reason: format!("Refusing to access secure field \"{}\"", el.label),
        };
    }

    if mode == ExecutionMode::Preview {
        return SafetyDecision::PreviewOnly {
            reason: "preview mode enabled; action planned but not dispatched".to_string(),
        };
    }

    // Strict No-Foreground Contract for `background` mode: refuse focus-stealing shortcuts,
    // raw window-raising `focus`, and physical drag/hold gestures without ever escalating to `drive`.
    if mode == ExecutionMode::Background {
        match cmd {
            DslCommand::Key { chord } => {
                if let Ok(parsed) = KeyChord::parse(chord)
                    && let Some(hint) = background_focus_stealing_shortcut_hint(&parsed)
                {
                    return SafetyDecision::Block {
                        code: "background_unavailable".to_string(),
                        reason: hint.to_string(),
                    };
                }
            }
            DslCommand::Focus { target: None } => {
                return SafetyDecision::Block {
                    code: "background_unavailable".to_string(),
                    reason: "Raising/focusing a window steals foreground focus; do not steal focus without user approval, or retry with mode='drive' if foreground control is authorized".to_string(),
                };
            }
            DslCommand::Drag { .. } | DslCommand::Hold { .. } => {
                return SafetyDecision::Block {
                    code: "background_unavailable".to_string(),
                    reason: "Pointer drag/hold requires physical foreground cursor; do not steal focus without user approval, or retry with mode='drive' if foreground control is authorized".to_string(),
                };
            }
            _ => {}
        }
    }

    if cfg.block_sensitive_actions && !allow_risky {
        match cmd {
            DslCommand::Invoke { target } => {
                let label = target_elem.map(|e| e.label.as_str()).unwrap_or(target);
                if let Some(kw) = matches_sensitive_keyword(label) {
                    return SafetyDecision::Block {
                        code: "risky-action-blocked".to_string(),
                        reason: format!(
                            "Blocked sensitive action \"{label}\" (matched keyword `{kw}`); pass allowRisky=true to permit"
                        ),
                    };
                }
            }
            DslCommand::Menu { path } => {
                for item in path {
                    if let Some(kw) = matches_sensitive_keyword(item) {
                        return SafetyDecision::Block {
                            code: "risky-menu-blocked".to_string(),
                            reason: format!(
                                "Blocked sensitive menu item \"{item}\" (matched keyword `{kw}`); pass allowRisky=true to permit"
                            ),
                        };
                    }
                }
            }
            DslCommand::Key { chord } => {
                let norm = chord.trim().to_ascii_lowercase();
                if DANGEROUS_CHORDS.contains(&norm.as_str()) {
                    return SafetyDecision::Block {
                        code: "risky-hotkey-blocked".to_string(),
                        reason: format!(
                            "Blocked dangerous shortcut `{chord}`; pass allowRisky=true to permit"
                        ),
                    };
                }
            }
            DslCommand::Click { .. }
            | DslCommand::ClickMark { .. }
            | DslCommand::ClickFrameNode { .. } => {
                // If clicking a resolved SoM/AX element whose label matches a sensitive keyword, gate it!
                if let Some(el) = target_elem
                    && let Some(kw) = matches_sensitive_keyword(&el.label)
                {
                    return SafetyDecision::Block {
                        code: "risky-action-blocked".to_string(),
                        reason: format!(
                            "Blocked sensitive click on \"{}\" (matched keyword `{kw}`); pass allowRisky=true to permit",
                            el.label
                        ),
                    };
                }
            }
            _ => {}
        }
    }

    SafetyDecision::Allow
}

pub fn matches_sensitive_keyword(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    for kw in SENSITIVE_ACTION_KEYWORDS {
        if lower.contains(kw) {
            return Some(*kw);
        }
    }
    None
}

/// Tracks our own synthetic pointer coordinates so physical human movement triggers instant yield
/// during active `drive` mode dispatch (never during LLM planning latency or `background` AX mode).
#[derive(Debug, Default)]
pub struct HumanTakeoverGuard {
    last_known_cursor: Option<(f64, f64)>,
}

impl HumanTakeoverGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_primed(&self) -> bool {
        self.last_known_cursor.is_some()
    }

    pub fn reset(&mut self) {
        self.last_known_cursor = None;
    }

    pub async fn prime(&mut self, driver: &dyn PlatformDriver) {
        self.last_known_cursor = driver.cursor_position().await;
    }

    pub fn record_synthetic_cursor(&mut self, x: f64, y: f64) {
        self.last_known_cursor = Some((x, y));
    }

    /// Ensures the guard is primed immediately before step 0 in `drive` mode, or checks for
    /// human mouse takeover before subsequent steps in `drive` mode. Always returns `None` in
    /// `preview` and `background` modes so pure-AX background automation never aborts when the
    /// user moves their physical mouse.
    pub async fn check_or_prime_for_mode(
        &mut self,
        mode: ExecutionMode,
        driver: &dyn PlatformDriver,
        cfg: &SafetyConfig,
    ) -> Option<String> {
        if mode != ExecutionMode::Drive {
            return None;
        }
        if !self.is_primed() {
            self.prime(driver).await;
            return None;
        }
        self.check_human_takeover(driver, cfg).await
    }

    pub async fn check_human_takeover(
        &self,
        driver: &dyn PlatformDriver,
        cfg: &SafetyConfig,
    ) -> Option<String> {
        if !cfg.yield_on_mouse_move {
            return None;
        }
        let prev = self.last_known_cursor?;
        let curr = driver.cursor_position().await?;
        let dist = ((curr.0 - prev.0).powi(2) + (curr.1 - prev.1).powi(2)).sqrt();
        if dist >= cfg.mouse_takeover_threshold_px {
            // Confirm it wasn't stale HID idle time when available
            let recent_hid = driver
                .seconds_since_last_user_mouse_move()
                .await
                .is_none_or(|secs| secs < 1.5);
            if recent_hid {
                return Some(format!(
                    "Physical mouse movement detected ({dist:.0}px >= {:.0}px threshold); yielding to human",
                    cfg.mouse_takeover_threshold_px
                ));
            }
        }
        None
    }
}
