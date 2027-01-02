use super::evidence::{self, Binding, Goal, current_target, editor, managed, panel_open};
use crate::config::{
    ExecutionMode, PlannerProvider, PlannerRuntimeStatus, PublicConfigView, RuntimeConfig,
    SharedConfig, WarmSessionState,
};
use crate::engine::accounts::{
    AccountsDiscoverySnapshot, ResolvedPlannerBackend, discover_accounts, discover_accounts_fast,
    fetch_agy_models, resolve_planner_backend,
};
use crate::engine::batch::{ApplySpec, check_rename_cross_row_guard, compile_apply_spec};
use crate::engine::dsl::{
    ClickSpec, DslCommand, SpatialHint, clean_target_with_hint, extract_spatial_hint,
    infer_surface_from_goal, parse_dsl_line, try_parse_local_shortcut,
};
use crate::engine::frame_cache::{
    FrameCache, ObserveFrame, compute_frame_diff, parse_frame_node_ref,
};
use crate::engine::orca_bridge::{
    AgentHandoffRequest, AgentHandoffResult, AgentHandoffSummary, AgentListResult,
    AgentReadRequest, AgentReadResult, OrcaBridge,
};
use crate::engine::planner::{PlannerRequestContext, PlannerStreamEvent, StreamingPlanner};
use crate::engine::safety::{
    ApprovalDecision, HumanTakeoverGuard, PendingApprovalInfo, SafetyDecision,
    evaluate_command_safety, is_approvable_block_code,
};
use crate::engine::session::{ActiveLaneSummary, LaneManager, StopOutcome, normalize_session_id};
use crate::engine::snapshot::{ExtractedTable, IndexedElement, Snapshot, is_interactive_role};
use crate::engine::som::{
    DEFAULT_VISION_JPEG_QUALITY, MAX_VISION_IMAGE_WIDTH, PixelDiffResult, SomAnnotationOptions,
    SomMark, TileFrameSignature, annotate_som_image, format_som_marks_legend, prepare_compact_jpeg,
};
use crate::engine::voice_bridge::{
    DEFAULT_VOICE_TRANSCRIPTS_LIMIT, MAX_VOICE_SAY_CHARS, MAX_VOICE_WAIT_MS, RealtimeInjectCommand,
    VoiceBridge, VoiceSayRequest, VoiceSayResult, VoiceStartRequest, VoiceStartResult,
    VoiceStatusPayload, VoiceStopResult, clip_voice_text,
};
use crate::engine::voice_presets::{
    VoicePresetManager, VoicePresetProgressEvent, VoicePresetsResponse,
};
use crate::engine::workflow::{WorkflowParams, WorkflowResult, execute_workflow};
use crate::platform::macos_ocr::{
    OcrCacheKey, OcrMatch, OcrObservation, OcrWindowCache, find_ocr_matches,
    observations_to_all_matches, warmup_vision_ocr_background,
};
use crate::platform::macos_screen::analyze_captured_png;
use crate::platform::{
    ClickKind, KeyChord, ObserveOptions, PermissionStatus, PlatformDriver, PlatformError,
    QueryMatcher, Rect, ScrollInfo, TargetSelector, VirtualSurface, WindowInfo,
    canonical_open_name, dock_spatial_bonus, has_meaningful_web_action, score_app_name,
    select_best_window, validate_launch_url,
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, RwLock, broadcast, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunTelemetry {
    pub observe_ms: u64,
    pub queue_ms: u64,
    /// Waiting for a preceding voice turn, before this run's total_ms clock.
    pub voice_queue_ms: u64,
    pub verification_ms: u64,
    pub model_first_chunk_ms: Vec<u64>,
    pub startup_ms: u64,
    pub inference_ms: u64,
    pub first_action_ms: Option<u64>,
    pub completion: Option<String>,
    pub first_token_ms: Option<u64>,
    pub first_input_ms: Option<u64>,
    pub dispatch_ms: u64,
    pub total_ms: u64,
    pub steps_dispatched: usize,
    pub reads: usize,
    pub planner_rounds: usize,
    pub vision_upgrades: usize,
    pub local_fast_path: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepOutcome {
    pub index: usize,
    pub verb: String,
    pub target: String,
    pub status: String,
    pub detail: Option<String>,
    pub elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_unavailable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub run_id: String,
    pub op: String,
    pub mode: ExecutionMode,
    pub goal: String,
    pub app: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub started_at_ms: u64,
    pub finished_at_ms: u64,
    pub telemetry: RunTelemetry,
    pub steps: Vec<StepOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    RunStarted {
        run_id: String,
        op: String,
        mode: ExecutionMode,
        goal: String,
        app: Option<String>,
        at_ms: u64,
    },
    Step {
        run_id: String,
        step: StepOutcome,
        at_ms: u64,
    },
    Replan {
        run_id: String,
        round: usize,
        reason: String,
        at_ms: u64,
    },
    VisionUpgrade {
        run_id: String,
        round: usize,
        reason: String,
        at_ms: u64,
    },
    RunFinished {
        record: RunRecord,
    },
    EmergencyStop {
        run_id: Option<String>,
        reason: String,
        at_ms: u64,
    },
    ConfigUpdated {
        config: PublicConfigView,
        at_ms: u64,
    },
    WarmSessionChanged {
        state: WarmSessionState,
        turns: usize,
        model: Option<String>,
        error: Option<String>,
        at_ms: u64,
    },
    VoicePresetProgress {
        #[serde(rename = "presetId")]
        preset_id: String,
        status: String,
        percent: u8,
        #[serde(rename = "downloadedBytes")]
        downloaded_bytes: u64,
        #[serde(rename = "totalBytes")]
        total_bytes: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "autoActivated")]
        auto_activated: bool,
        at_ms: u64,
    },
    VoiceSessionState {
        open: bool,
        phase: String,
        #[serde(rename = "partialText", skip_serializing_if = "Option::is_none")]
        partial_text: Option<String>,
        #[serde(rename = "finalText", skip_serializing_if = "Option::is_none")]
        final_text: Option<String>,
        #[serde(rename = "presetLabel", skip_serializing_if = "Option::is_none")]
        preset_label: Option<String>,
        #[serde(rename = "bargeInCount")]
        barge_in_count: u64,
        at_ms: u64,
    },
    AgentHandoff {
        kind: String,
        handoff: AgentHandoffSummary,
        at_ms: u64,
    },
    AgentVoiceSay {
        text: String,
        speak: bool,
        at_ms: u64,
    },
    /// Rich real-time v0.2 Swift overlay hint events (virtual pointer, highlight, HUD, window border).
    OverlayHint {
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        #[serde(rename = "windowTitle", skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
        #[serde(rename = "windowId", skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bounds: Option<Rect>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        #[serde(rename = "actionKind", skip_serializing_if = "Option::is_none")]
        action_kind: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        button: Option<String>,
        #[serde(rename = "runId", skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        state: Option<String>,
        #[serde(rename = "stepText", skip_serializing_if = "Option::is_none")]
        step_text: Option<String>,
        #[serde(rename = "elapsedMs", skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(rename = "approvalId", skip_serializing_if = "Option::is_none")]
        approval_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(rename = "expiresAtMs", skip_serializing_if = "Option::is_none")]
        expires_at_ms: Option<u64>,
        #[serde(rename = "timeoutMs", skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        decision: Option<String>,
        at_ms: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSessionState {
    pub open: bool,
    pub phase: String,
    #[serde(default)]
    pub partial_text: Option<String>,
    #[serde(default)]
    pub final_text: Option<String>,
    #[serde(default)]
    pub preset_label: Option<String>,
    #[serde(default)]
    pub barge_in_count: u64,
    #[serde(default)]
    pub updated_at_ms: u64,
}

impl Default for VoiceSessionState {
    fn default() -> Self {
        Self {
            open: false,
            phase: "closed".to_string(),
            partial_text: None,
            final_text: None,
            preset_label: None,
            barge_in_count: 0,
            updated_at_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatusPayload {
    pub version: String,
    pub uptime_ms: u64,
    pub permissions: PermissionStatus,
    pub config: PublicConfigView,
    pub planner_provider: PlannerProvider,
    pub resolved_planner_provider: PlannerProvider,
    pub account_label: Option<String>,
    pub planner_model: String,
    pub available_models: Vec<String>,
    pub warm_session_state: WarmSessionState,
    pub warm_session_turns: usize,
    pub planner_ready: bool,
    pub active_run: Option<ActiveRunSummary>,
    #[serde(default)]
    pub active_lanes: Vec<ActiveLaneSummary>,
    #[serde(default)]
    pub active_background_lanes: usize,
    pub pending_approval: Option<PendingApprovalInfo>,
    pub voice_session: VoiceSessionState,
    pub last_handoff: Option<AgentHandoffSummary>,
    pub sse_subscribers: usize,
    pub history_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRunSummary {
    pub run_id: String,
    pub op: String,
    pub mode: ExecutionMode,
    pub goal: String,
    pub started_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserveParams {
    #[serde(flatten)]
    pub selector: TargetSelector,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub query: Option<String>,
    pub since: Option<String>,
    #[serde(default)]
    pub include_menus: bool,
    #[serde(default)]
    pub table: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub som: bool,
    pub som_grid: Option<bool>,
    #[serde(default)]
    pub ocr: bool,
    #[serde(default)]
    pub screen_only: bool,
    pub max_nodes: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AfterObservationSummary {
    pub frame: String,
    pub window_title: String,
    pub window_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub node_count: usize,
    pub interactive_count: usize,
    pub diff_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_frame: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unchanged_count: Option<usize>,
    pub compact_text: String,
    pub observe_ms: u64,
}

pub(crate) fn should_observe_after(mode: ExecutionMode, explicit: Option<bool>) -> bool {
    explicit.unwrap_or(mode != ExecutionMode::Preview)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObserveResult {
    pub frame: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub app: crate::platform::AppInfo,
    pub window: WindowInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub compact_text: String,
    pub node_count: usize,
    pub interactive_count: usize,
    pub truncated: bool,
    pub has_modal_dialog: bool,
    pub tables: Vec<ExtractedTable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub som_marks: Vec<SomMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub som_image_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub som_grid_drawn: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub som_annotate_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_diff: Option<PixelDiffResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ocr_matches: Vec<OcrMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocr_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_info: Option<ScrollInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_windows_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_frame: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unchanged_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_count: Option<usize>,
    pub observe_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyParams {
    #[serde(flatten)]
    pub selector: TargetSelector,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub mode: Option<ExecutionMode>,
    #[serde(default)]
    pub allow_risky: bool,
    #[serde(default)]
    pub include_menus: bool,
    pub observe_after: Option<bool>,
    pub observe_query: Option<String>,
    pub observe_max_nodes: Option<usize>,
    pub observe_diff: Option<bool>,
    #[serde(flatten)]
    pub spec: ApplySpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub status: String,
    pub mode: ExecutionMode,
    pub frame: String,
    pub steps: Vec<StepOutcome>,
    pub tables: Vec<ExtractedTable>,
    pub telemetry: RunTelemetry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_observation: Option<AfterObservationSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_preserved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_unavailable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskParams {
    #[serde(skip)]
    pub voice_queue_ms: u64,
    #[serde(flatten)]
    pub selector: TargetSelector,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub goal: String,
    pub until: Option<String>,
    pub mode: Option<ExecutionMode>,
    #[serde(default)]
    pub allow_risky: bool,
    #[serde(default)]
    pub include_menus: bool,
    pub rounds: Option<usize>,
    #[serde(default)]
    pub use_responses_api: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub run_id: String,
    pub status: String,
    pub mode: ExecutionMode,
    pub goal: String,
    pub summary: Option<String>,
    pub frame: String,
    pub steps: Vec<StepOutcome>,
    pub telemetry: RunTelemetry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planner_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchParams {
    pub app: String,
    pub url: Option<String>,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    #[serde(default)]
    pub new_window: Option<bool>,
    pub mode: Option<ExecutionMode>,
    pub via_dock: Option<bool>,
    pub observe_after: Option<bool>,
    pub observe_query: Option<String>,
    pub observe_max_nodes: Option<usize>,
    pub observe_diff: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchResult {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub status: String,
    pub mode: ExecutionMode,
    pub app: String,
    pub resolved_name: String,
    pub launched_via: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_bounds: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedicated_window: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_preserved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_observation: Option<AfterObservationSummary>,
    pub telemetry: RunTelemetry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActParams {
    #[serde(flatten)]
    pub selector: TargetSelector,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub plan: Vec<String>,
    pub mode: Option<ExecutionMode>,
    #[serde(default)]
    pub allow_risky: bool,
    #[serde(default)]
    pub include_menus: bool,
    pub observe_after: Option<bool>,
    pub observe_query: Option<String>,
    pub observe_max_nodes: Option<usize>,
    pub observe_diff: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionVerification {
    pub action_dispatched: bool,
    pub readback_available: bool,
    pub ui_changed: Option<bool>,
    pub goal_verified: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostActionDelta {
    pub title_before: String,
    pub title_after: String,
    pub title_changed: bool,
    pub modal_appeared: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modal_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_change_pct: Option<f32>,
    pub ui_changed: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActResult {
    /// Transport and visually changed pixels are not business receipts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<ActionVerification>,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub status: String,
    pub mode: ExecutionMode,
    pub frame: String,
    pub steps: Vec<StepOutcome>,
    pub telemetry: RunTelemetry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_action_delta: Option<PostActionDelta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_observation: Option<AfterObservationSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_preserved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_unavailable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchParams {
    #[serde(flatten)]
    pub selector: TargetSelector,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub timeout_ms: Option<u64>,
    pub expect: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchResult {
    pub changed: bool,
    pub matched_expect: bool,
    pub prev_frame: String,
    pub next_frame: String,
    pub added_lines: Vec<String>,
    pub removed_lines: Vec<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct LaunchExecOptions {
    spatial_hint: SpatialHint,
    require_verified_match: bool,
}

fn is_safety_or_control_status(status: &str) -> bool {
    status == "secure-field-refused"
        || status.starts_with("risky-")
        || status == "raw-coord-requires-drive"
        || status == "background_unavailable"
        || status == "approval_denied"
        || status == "approval_timeout"
        || status == "aborted"
        || status == "yielded_to_human"
}

fn goal_needs_apps_context(goal: &str) -> bool {
    let trimmed = goal.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.contains("打开")
        || trimmed.contains("启动")
        || trimmed.contains("运行")
        || trimmed.contains("切换")
        || trimmed.contains("程序坞")
        || trimmed.contains("桌面")
        || trimmed.contains("软件")
        || trimmed.contains("应用")
        || trimmed.contains("引擎")
        || trimmed.contains("浏览器")
        || trimmed.contains("图标")
        || lower.contains("open")
        || lower.contains("launch")
        || lower.contains("start")
        || lower.contains("switch")
        || lower.contains("dock")
        || lower.contains("desktop")
        || lower.contains("app")
}

struct ActiveRunHandle {
    summary: ActiveRunSummary,
    cancel: CancellationToken,
}

struct PendingApprovalSlot {
    info: PendingApprovalInfo,
    responder: oneshot::Sender<ApprovalDecision>,
}

// A dropped HTTP/voice future never reaches the normal epilogue. Keep the
// registry alive just long enough to archive it, even during a bridge abort.
type Progress = Arc<std::sync::Mutex<HashMap<String, Vec<StepOutcome>>>>;
pub(crate) struct LaneLease {
    progress: Progress,
    token: CancellationToken,
    summary: ActiveRunSummary,
    lanes: Arc<LaneManager>,
    active: Arc<Mutex<Option<ActiveRunHandle>>>,
    approval: Arc<Mutex<Option<PendingApprovalSlot>>>,
    history: Arc<RwLock<VecDeque<RunRecord>>>,
    events: broadcast::Sender<EngineEvent>,
}
impl Drop for LaneLease {
    fn drop(&mut self) {
        let Some(steps) = self
            .progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.summary.run_id)
        else {
            return;
        };
        self.token.cancel();
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (lanes, active, approval, history, events, summary) = (
            self.lanes.clone(),
            self.active.clone(),
            self.approval.clone(),
            self.history.clone(),
            self.events.clone(),
            self.summary.clone(),
        );
        rt.spawn(async move {
            if !lanes.unregister_lane(&summary.run_id).await {
                return;
            }
            let mut handle = active.lock().await;
            if handle
                .as_ref()
                .is_some_and(|h| h.summary.run_id == summary.run_id)
            {
                *handle = None
            }
            drop(handle);
            let mut slot = approval.lock().await;
            if slot
                .as_ref()
                .is_some_and(|s| s.info.run_id == summary.run_id)
            {
                *slot = None
            }
            drop(slot);
            let finished_at_ms = now_ms();
            let record = RunRecord {
                run_id: summary.run_id,
                op: summary.op,
                mode: summary.mode,
                goal: summary.goal,
                app: None,
                status: "aborted".into(),
                reason: Some("interrupted, disconnected or failed before completion".into()),
                started_at_ms: summary.started_at_ms,
                finished_at_ms,
                telemetry: RunTelemetry {
                    steps_dispatched: steps.iter().filter(|s| s.status == "ok").count(),
                    dispatch_ms: steps.iter().map(|s| s.elapsed_ms).sum(),
                    total_ms: finished_at_ms.saturating_sub(summary.started_at_ms),
                    ..Default::default()
                },
                steps,
            };
            let mut h = history.write().await;
            if h.len() >= 50 {
                h.pop_front();
            }
            h.push_back(record.clone());
            let _ = events.send(EngineEvent::RunFinished { record });
        });
    }
}

struct TaskGate<'a> {
    focus: &'a super::focus::FocusWatch,
    selector: &'a TargetSelector,
    options: &'a ObserveOptions,
    mode: ExecutionMode,
    safety: &'a crate::config::SafetyConfig,
    allow_risky: bool,
    session: &'a str,
    run_id: &'a str,
    cancel: &'a CancellationToken,
    goal: Goal,
    initial: &'a Binding,
    started: Instant,
}
#[derive(Default)]
struct ActionEvidence {
    reads: usize,
    first_action_ms: Option<u64>,
    filled: Option<String>,
    sent: bool,
    receipt_before: bool,
    miss: bool,
}

struct PendingComment {
    binding: Binding,
    at: Instant,
    text: Option<String>,
}

// Visual indices must not leak between lanes, browser tabs or resized windows.
struct VisualHints<T> {
    session: String,
    binding: Binding,
    bounds: Rect,
    at: u64,
    items: Vec<T>,
}
impl<T> VisualHints<T> {
    fn new(session: &str, snap: &Snapshot, items: Vec<T>) -> Self {
        Self {
            session: session.to_string(),
            binding: Binding::of(snap),
            bounds: snap.window.bounds,
            at: now_ms(),
            items,
        }
    }
    fn valid(&self, session: &str, snap: &Snapshot) -> bool {
        self.session == session
            && self.binding == Binding::of(snap)
            && self.bounds == snap.window.bounds
            && now_ms().saturating_sub(self.at) <= 5000
    }
}

fn ax_only() -> bool {
    if super::journal::managed() {
        return true;
    }
    #[cfg(debug_assertions)]
    return super::p0_stdio::scope().is_some();
    #[cfg(not(debug_assertions))]
    false
}

fn indexed_matches<'a>(
    snap: &'a Snapshot,
    query: &str,
) -> impl Iterator<Item = &'a IndexedElement> {
    let literal = query.to_ascii_lowercase();
    snap.elements
        .iter()
        .filter(move |e| e.label.to_ascii_lowercase().contains(&literal))
}

pub struct SkyGlideEngine {
    pub driver: Arc<dyn PlatformDriver>,
    pub config: SharedConfig,
    pub planner: StreamingPlanner,
    pub voice_presets: Arc<VoicePresetManager>,
    pub voice_bridge: Arc<VoiceBridge>,
    pub orca_bridge: OrcaBridge,
    pub events_tx: broadcast::Sender<EngineEvent>,
    pub lanes: Arc<LaneManager>,
    started_at: Instant,
    active_run: Arc<Mutex<Option<ActiveRunHandle>>>,
    pending_approval: Arc<Mutex<Option<PendingApprovalSlot>>>,
    voice_session: RwLock<VoiceSessionState>,
    last_handoff: RwLock<Option<AgentHandoffSummary>>,
    sse_subscribers: Arc<AtomicUsize>,
    history: Arc<RwLock<VecDeque<RunRecord>>>,
    progress: Progress,
    pending_comments: Mutex<HashMap<String, PendingComment>>,
    drafts: Mutex<HashMap<String, (Binding, String)>>,
    task_bindings: Mutex<HashMap<String, Binding>>,
    sent_comments: Mutex<std::collections::HashSet<String>>,
    last_submit_guard: Mutex<HashMap<(u32, String), String>>,
    recent_tables: RwLock<HashMap<u32, Vec<ExtractedTable>>>,
    recent_som_marks: RwLock<HashMap<u32, VisualHints<SomMark>>>,
    pub(super) frame_cache: RwLock<FrameCache>,
    recent_tile_sigs: RwLock<HashMap<u32, TileFrameSignature>>,
    ocr_cache: RwLock<OcrWindowCache>,
    recent_ocr_matches: RwLock<HashMap<u32, VisualHints<OcrMatch>>>,
    accounts_cache: RwLock<Option<AccountsDiscoverySnapshot>>,
    shutdown_token: CancellationToken,
}

impl SkyGlideEngine {
    pub fn new(driver: Arc<dyn PlatformDriver>, config: SharedConfig) -> Self {
        Self::with_voice_presets(driver, config, Arc::new(VoicePresetManager::new()))
    }

    pub fn with_voice_presets(
        driver: Arc<dyn PlatformDriver>,
        config: SharedConfig,
        voice_presets: Arc<VoicePresetManager>,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(256);
        let planner = StreamingPlanner::new();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let mut watch_rx = planner.agy_session.subscribe_state();
            let tx_clone = events_tx.clone();
            handle.spawn(async move {
                while watch_rx.changed().await.is_ok() {
                    let snap = watch_rx.borrow().clone();
                    let _ = tx_clone.send(EngineEvent::WarmSessionChanged {
                        state: snap.state,
                        turns: snap.turns,
                        model: snap.model,
                        error: snap.last_error,
                        at_ms: now_ms(),
                    });
                }
            });
        }
        Self {
            driver,
            config,
            planner,
            voice_presets,
            voice_bridge: Arc::new(VoiceBridge::new()),
            orca_bridge: OrcaBridge::default(),
            events_tx,
            lanes: Arc::new(LaneManager::new()),
            started_at: Instant::now(),
            active_run: Arc::new(Mutex::new(None)),
            pending_approval: Arc::new(Mutex::new(None)),
            voice_session: RwLock::new(VoiceSessionState::default()),
            last_handoff: RwLock::new(None),
            sse_subscribers: Arc::new(AtomicUsize::new(0)),
            history: Arc::new(RwLock::new(VecDeque::with_capacity(64))),
            progress: Default::default(),
            pending_comments: Default::default(),
            drafts: Default::default(),
            task_bindings: Mutex::new(HashMap::new()),
            sent_comments: Mutex::new(Default::default()),
            last_submit_guard: Mutex::new(HashMap::new()),
            recent_tables: RwLock::new(HashMap::new()),
            recent_som_marks: RwLock::new(HashMap::new()),
            frame_cache: RwLock::new(FrameCache::new()),
            recent_tile_sigs: RwLock::new(HashMap::new()),
            ocr_cache: RwLock::new(OcrWindowCache::new()),
            recent_ocr_matches: RwLock::new(HashMap::new()),
            accounts_cache: RwLock::new(None),
            shutdown_token: CancellationToken::new(),
        }
    }

    pub fn with_orca_bridge(mut self, bridge: OrcaBridge) -> Self {
        self.orca_bridge = bridge;
        self
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown_token.clone()
    }

    pub fn request_shutdown(&self) {
        self.shutdown_token.cancel();
        self.planner.shutdown_sessions();
        self.planner.agy_session.cancel_shutdown();
    }

    pub async fn shutdown(&self) {
        self.request_shutdown();
        let _ = self.stop_scoped(None, true, "daemon shutting down").await;
        self.planner.agy_session.shutdown().await;
    }

    pub fn sse_subscriber_counter(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.sse_subscribers)
    }

    pub fn sse_subscriber_count(&self) -> usize {
        self.sse_subscribers.load(Ordering::SeqCst)
    }

    pub async fn pending_approval_info(&self) -> Option<PendingApprovalInfo> {
        self.pending_approval
            .lock()
            .await
            .as_ref()
            .map(|slot| slot.info.clone())
    }

    pub async fn respond_approval(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<PendingApprovalInfo, String> {
        let slot = {
            let mut guard = self.pending_approval.lock().await;
            match guard.as_ref() {
                Some(existing) if existing.info.approval_id == approval_id => guard.take(),
                Some(existing) => {
                    return Err(format!(
                        "approvalId `{approval_id}` does not match active approval `{}`",
                        existing.info.approval_id
                    ));
                }
                None => {
                    return Err(format!("no pending approval matching `{approval_id}`"));
                }
            }
        };

        let Some(slot) = slot else {
            return Err(format!("no pending approval matching `{approval_id}`"));
        };
        let info = slot.info.clone();
        let _ = slot.responder.send(decision);
        let decision_str = match decision {
            ApprovalDecision::Allow => "allow",
            ApprovalDecision::Deny => "deny",
        };
        self.emit_overlay_approval_resolved(&info.approval_id, &info.run_id, decision_str);
        Ok(info)
    }

    pub async fn run_workflow(
        &self,
        params: WorkflowParams,
    ) -> Result<WorkflowResult, PlatformError> {
        execute_workflow(self, params).await
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<EngineEvent> {
        self.events_tx.subscribe()
    }

    /// Discovers Orca/CLI accounts at startup and pre-warms `agy` in the background
    /// immediately (while fetching `agy models` concurrently so cold warmup isn't delayed).
    pub async fn bootstrap(&self) {
        self.reconcile_speech_preset_config().await;
        // Pre-warm Apple Vision OCR model in background on real macOS hosts so first OCR fallback
        // stays ~170-350ms without blocking daemon startup (skip on mock test drivers).
        if self.driver.permissions().await.platform == "macos" {
            warmup_vision_ocr_background();
        }
        // Pre-warm fast installed-apps cache in background so first Layer 0 launch stays <100ms
        let warm_driver = Arc::clone(&self.driver);
        tokio::spawn(async move {
            let _ = warm_driver.discover_apps(Some("Finder"), true).await;
        });
        let cfg = self.config.read().await.clone();
        let fast_accounts = discover_accounts_fast(&cfg.planner).await;
        *self.accounts_cache.write().await = Some(fast_accounts.clone());

        let resolved = resolve_planner_backend(&cfg.planner, &fast_accounts);
        if resolved.provider == PlannerProvider::AntigravityCli {
            if resolved.ready
                && cfg.planner.auto_prewarm
                && let Some(bin) = resolved.binary_path.clone()
            {
                self.planner.agy_session.prewarm_in_background(
                    bin,
                    resolved.effective_model,
                    false,
                );
            } else {
                self.planner.agy_session.mark_cold().await;
            }
        } else {
            self.planner.agy_session.mark_disabled().await;
        }

        if let Some(agy_bin) = fast_accounts.antigravity.binary_path.clone() {
            let models = fetch_agy_models(&agy_bin).await;
            if !models.is_empty() {
                if let Some(cached) = self.accounts_cache.write().await.as_mut() {
                    cached.antigravity.available_models = models;
                }
                let updated = self.public_config().await;
                let _ = self.events_tx.send(EngineEvent::ConfigUpdated {
                    config: updated,
                    at_ms: now_ms(),
                });
            }
        }
    }

    pub async fn refresh_accounts(&self) -> AccountsDiscoverySnapshot {
        let planner_cfg = self.config.read().await.planner.clone();
        let discovered = discover_accounts(&planner_cfg).await;
        *self.accounts_cache.write().await = Some(discovered.clone());

        let resolved = resolve_planner_backend(&planner_cfg, &discovered);
        if resolved.provider != PlannerProvider::AntigravityCli {
            self.planner.agy_session.mark_disabled().await;
        } else {
            let warm_snap = self.planner.agy_session.snapshot().await;
            if warm_snap.state == WarmSessionState::Disabled {
                self.planner.agy_session.mark_cold().await;
            }
        }
        discovered
    }

    pub async fn get_accounts(&self) -> AccountsDiscoverySnapshot {
        if let Some(cached) = self.accounts_cache.read().await.clone() {
            return cached;
        }
        self.refresh_accounts().await
    }

    // The shared service deliberately skips account discovery on startup.
    // Attaching a console must not run account commands or wait for model lists.
    // Leave the cache empty so explicit refresh, warmup or a planner task can
    // still discover the real backend on demand.
    async fn accounts_for_display(&self) -> AccountsDiscoverySnapshot {
        if super::journal::managed() {
            return self.accounts_cache.read().await.clone().unwrap_or_default();
        }
        self.get_accounts().await
    }

    pub async fn list_voice_presets(
        &self,
        refresh: bool,
        lang: Option<&str>,
    ) -> VoicePresetsResponse {
        let speech = self.config.read().await.speech.clone();
        self.voice_presets
            .list_presets(&speech, refresh, lang)
            .await
    }

    pub async fn download_voice_preset(
        self: &Arc<Self>,
        preset_id: &str,
        auto_activate: bool,
    ) -> Result<VoicePresetProgressEvent, String> {
        let tx = self.events_tx.clone();
        let engine_for_activate = Arc::clone(self);
        self.voice_presets
            .start_download(
                preset_id,
                auto_activate,
                Arc::clone(&self.config),
                move |ev| {
                    let _ = tx.send(EngineEvent::VoicePresetProgress {
                        preset_id: ev.preset_id,
                        status: ev.status,
                        percent: ev.percent,
                        downloaded_bytes: ev.downloaded_bytes,
                        total_bytes: ev.total_bytes,
                        error: ev.error,
                        auto_activated: ev.auto_activated,
                        at_ms: now_ms(),
                    });
                },
                move || {
                    let eng = Arc::clone(&engine_for_activate);
                    tokio::spawn(async move {
                        let view = eng.public_config().await;
                        let _ = eng.events_tx.send(EngineEvent::ConfigUpdated {
                            config: view,
                            at_ms: now_ms(),
                        });
                    });
                },
            )
            .await
    }

    pub async fn cancel_voice_download(&self, preset_id: &str) -> Result<bool, String> {
        let cancelled = self.voice_presets.cancel_download(preset_id).await?;
        let _ = self.events_tx.send(EngineEvent::VoicePresetProgress {
            preset_id: preset_id.to_string(),
            status: "cancelled".to_string(),
            percent: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            error: None,
            auto_activated: false,
            at_ms: now_ms(),
        });
        Ok(cancelled)
    }

    pub async fn activate_voice_preset(&self, preset_id: &str) -> Result<PublicConfigView, String> {
        let _ = self
            .voice_presets
            .activate_preset(preset_id, &self.config)
            .await?;
        let view = self.public_config().await;
        let _ = self.events_tx.send(EngineEvent::ConfigUpdated {
            config: view.clone(),
            at_ms: now_ms(),
        });
        Ok(view)
    }

    pub async fn delete_voice_preset(
        &self,
        preset_id: &str,
    ) -> Result<(bool, PublicConfigView), String> {
        let deleted = self
            .voice_presets
            .delete_preset(preset_id, &self.config)
            .await?;
        let view = self.public_config().await;
        let _ = self.events_tx.send(EngineEvent::ConfigUpdated {
            config: view.clone(),
            at_ms: now_ms(),
        });
        Ok((deleted, view))
    }

    async fn reconcile_speech_preset_config(&self) {
        let (engine_kind, preset_id) = {
            let cfg_guard = self.config.read().await;
            (
                cfg_guard.speech.voice_engine.clone(),
                cfg_guard.speech.effective_preset_id(),
            )
        };

        if engine_kind == "local-whisper" {
            let resolved_path = self.voice_presets.resolve_model_path_for_preset(&preset_id);
            let spec_file_name =
                crate::engine::voice_presets::VoicePresetManager::local_whisper_spec(&preset_id)
                    .map(|s| s.file_name.to_string());
            let mut cfg_guard = self.config.write().await;
            if let Some(path) = resolved_path {
                cfg_guard.speech.voice_preset_id = Some(preset_id);
                cfg_guard.speech.speech_model_path = Some(path.display().to_string());
                if let Some(fname) = spec_file_name {
                    cfg_guard.speech.speech_model = fname;
                }
            } else if cfg_guard
                .speech
                .speech_model_path
                .as_deref()
                .map(|p| !std::path::Path::new(p).is_file())
                .unwrap_or(true)
            {
                // Downloaded model missing on disk; fall back safely to Apple SpeechAnalyzer.
                cfg_guard.speech.voice_engine = "apple".to_string();
                cfg_guard.speech.voice_preset_id = Some("apple-speech".to_string());
                cfg_guard.speech.speech_model_path = None;
            }
        } else if engine_kind == "cloud-realtime" {
            let mut cfg_guard = self.config.write().await;
            let provider = cfg_guard
                .speech
                .realtime_provider
                .as_deref()
                .and_then(crate::config::SpeechConfig::normalize_realtime_provider)
                .or_else(|| crate::config::SpeechConfig::normalize_realtime_provider(&preset_id))
                .unwrap_or_else(|| "qwen-omni".to_string());
            if let Some(spec) =
                crate::engine::voice_presets::VoicePresetManager::realtime_preset_spec(&provider)
            {
                cfg_guard.speech.realtime_provider = Some(spec.provider.to_string());
                cfg_guard.speech.voice_preset_id = Some(spec.id.to_string());
                if cfg_guard
                    .speech
                    .realtime_base_url
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    cfg_guard.speech.realtime_base_url = Some(spec.default_url.to_string());
                }
                if cfg_guard
                    .speech
                    .realtime_model
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    cfg_guard.speech.realtime_model = Some(spec.default_model.to_string());
                }
                if cfg_guard
                    .speech
                    .realtime_voice
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    cfg_guard.speech.realtime_voice = Some(spec.default_voice.to_string());
                }
                cfg_guard.speech.speech_model_path = None;
            }
        } else if engine_kind == "openai-compatible"
            && let Some((base_url, model_id)) =
                self.voice_presets.resolve_preset_endpoint(&preset_id).await
        {
            let mut cfg_guard = self.config.write().await;
            cfg_guard.speech.voice_preset_id = Some(preset_id);
            cfg_guard.speech.speech_base_url = base_url;
            cfg_guard.speech.speech_model = model_id;
            cfg_guard.speech.speech_model_path = None;
        }
    }

    pub async fn on_config_changed(&self) -> PublicConfigView {
        self.reconcile_speech_preset_config().await;

        let cfg = self.config.read().await.clone();
        let accounts = self.accounts_for_display().await;
        let resolved = resolve_planner_backend(&cfg.planner, &accounts);

        if resolved.provider == PlannerProvider::AntigravityCli {
            if resolved.ready
                && let Some(bin) = resolved.binary_path
            {
                let warm_snap = self.planner.agy_session.snapshot().await;
                let model_changed = warm_snap
                    .model
                    .as_deref()
                    .is_some_and(|m| m != resolved.effective_model.as_str());
                if cfg.planner.auto_prewarm {
                    if model_changed
                        || matches!(
                            warm_snap.state,
                            WarmSessionState::Disabled
                                | WarmSessionState::Cold
                                | WarmSessionState::Error
                        )
                    {
                        self.planner.agy_session.prewarm_in_background(
                            bin,
                            resolved.effective_model,
                            model_changed,
                        );
                    }
                } else if model_changed {
                    self.planner.agy_session.mark_cold().await;
                }
            } else {
                self.planner.agy_session.mark_cold().await;
            }
        } else {
            self.planner.agy_session.mark_disabled().await;
        }

        let view = self.public_config().await;
        let _ = self.events_tx.send(EngineEvent::ConfigUpdated {
            config: view.clone(),
            at_ms: now_ms(),
        });
        view
    }

    pub async fn warm_planner(&self, reset: bool, wait: bool) -> PublicConfigView {
        let accounts = self.get_accounts().await;
        let cfg = self.config.read().await.clone();
        let resolved = resolve_planner_backend(&cfg.planner, &accounts);
        if resolved.provider == PlannerProvider::AntigravityCli
            && resolved.ready
            && let Some(bin) = resolved.binary_path
        {
            if wait {
                let _ = self
                    .planner
                    .agy_session
                    .prewarm(bin, resolved.effective_model, reset)
                    .await;
            } else {
                self.planner.agy_session.prewarm_in_background(
                    bin,
                    resolved.effective_model,
                    reset,
                );
            }
        } else if resolved.provider != PlannerProvider::AntigravityCli {
            self.planner.agy_session.mark_disabled().await;
        }
        self.public_config().await
    }

    pub async fn public_config(&self) -> PublicConfigView {
        let cfg = self.config.read().await.clone();
        let accounts = self.accounts_for_display().await;
        let resolved = resolve_planner_backend(&cfg.planner, &accounts);
        let warm = self.planner.agy_session.snapshot().await;
        let warm_state = if resolved.provider == PlannerProvider::AntigravityCli {
            if warm.state == WarmSessionState::Disabled {
                WarmSessionState::Cold
            } else {
                warm.state
            }
        } else {
            WarmSessionState::Disabled
        };
        let runtime = PlannerRuntimeStatus {
            resolved_provider: resolved.provider,
            account_label: resolved.account_label,
            effective_model: resolved.effective_model,
            available_models: resolved.available_models,
            warm_session_state: warm_state,
            warm_session_turns: warm.turns,
            warm_session_error: warm.last_error,
            planner_ready: resolved.ready,
        };
        PublicConfigView::from_runtime(&cfg, &runtime)
    }

    pub async fn status(&self) -> DaemonStatusPayload {
        let permissions = self.driver.permissions().await;
        let cfg = self.public_config().await;
        let active_run = self
            .active_run
            .lock()
            .await
            .as_ref()
            .map(|h| h.summary.clone());
        let active_lanes = self.lanes.list_lanes().await;
        let active_background_lanes = active_lanes
            .iter()
            .filter(|l| l.mode == ExecutionMode::Background)
            .count();
        let pending_approval = self.pending_approval_info().await;
        let voice_session = self.voice_session_state().await;
        let last_handoff = self.last_handoff().await;
        let sse_subscribers = self.sse_subscriber_count();
        let history_count = self.history.read().await.len();

        DaemonStatusPayload {
            version: env!("CARGO_PKG_VERSION").to_string(),
            uptime_ms: self.started_at.elapsed().as_millis() as u64,
            permissions,
            planner_provider: cfg.planner_provider,
            resolved_planner_provider: cfg.resolved_planner_provider,
            account_label: cfg.account_label.clone(),
            planner_model: cfg.planner_model.clone(),
            available_models: cfg.available_models.clone(),
            warm_session_state: cfg.warm_session_state,
            warm_session_turns: cfg.warm_session_turns,
            planner_ready: cfg.planner_ready,
            config: cfg,
            active_run,
            active_lanes,
            active_background_lanes,
            pending_approval,
            voice_session,
            last_handoff,
            sse_subscribers,
            history_count,
        }
    }

    pub async fn list_active_lanes(&self) -> Vec<ActiveLaneSummary> {
        self.lanes.list_lanes().await
    }

    pub async fn last_handoff(&self) -> Option<AgentHandoffSummary> {
        self.last_handoff.read().await.clone()
    }

    pub async fn set_last_handoff(&self, summary: AgentHandoffSummary) {
        *self.last_handoff.write().await = Some(summary);
    }

    pub async fn list_orca_agents(
        &self,
        workspace: Option<&str>,
        state: Option<&str>,
        limit: Option<usize>,
    ) -> Result<AgentListResult, String> {
        self.orca_bridge.list_agents(workspace, state, limit).await
    }

    pub async fn handoff_to_orca_agent(
        &self,
        req: AgentHandoffRequest,
    ) -> Result<AgentHandoffResult, String> {
        self.orca_bridge.handoff_to_agent(self, req).await
    }

    pub async fn read_orca_agent(&self, req: AgentReadRequest) -> Result<AgentReadResult, String> {
        self.orca_bridge.read_agent(self, req).await
    }

    pub async fn history(&self, limit: usize) -> Vec<RunRecord> {
        let h = self.history.read().await;
        h.iter().rev().take(limit.max(1)).cloned().collect()
    }

    pub async fn emergency_stop(&self, reason: &str) -> Option<String> {
        self.stop_scoped(None, false, reason).await.run_id
    }

    /// Scoped stop supporting:
    /// - `all == true`: cancels foreground `drive` + every background lane.
    /// - `session == Some(s)`: cancels ONLY lanes belonging to `s` (leaving all other lanes & foreground untouched).
    /// - default (`session == None && !all`): cancels foreground `drive` run (and if none active, `"default"` session),
    ///   leaving named background lanes running and reporting `activeBackgroundLanes`.
    pub async fn stop_scoped(&self, session: Option<&str>, all: bool, reason: &str) -> StopOutcome {
        let mut cancelled_run_ids: Vec<String> = Vec::new();
        let mut primary_run_id: Option<String> = None;
        let mut touched_foreground = false;

        if all {
            touched_foreground = true;
            let active = self.active_run.lock().await;
            if let Some(h) = active.as_ref() {
                h.cancel.cancel();
                primary_run_id = Some(h.summary.run_id.clone());
                cancelled_run_ids.push(h.summary.run_id.clone());
            }
            drop(active);
            for rid in self.lanes.cancel_all().await {
                if !cancelled_run_ids.contains(&rid) {
                    cancelled_run_ids.push(rid);
                }
            }
            if primary_run_id.is_none() {
                primary_run_id = cancelled_run_ids.first().cloned();
            }
        } else if let Some(sess_raw) = session.map(str::trim).filter(|s| !s.is_empty()) {
            let lane_cancelled = self.lanes.cancel_session(sess_raw).await;
            for rid in &lane_cancelled {
                cancelled_run_ids.push(rid.clone());
            }
            primary_run_id = lane_cancelled.first().cloned();
            // Only touch foreground active_run if its run_id belongs to the cancelled session
            let active = self.active_run.lock().await;
            if let Some(h) = active.as_ref()
                && cancelled_run_ids.contains(&h.summary.run_id)
            {
                h.cancel.cancel();
                touched_foreground = true;
            }
        } else {
            touched_foreground = true;
            let active = self.active_run.lock().await;
            if let Some(h) = active.as_ref() {
                h.cancel.cancel();
                primary_run_id = Some(h.summary.run_id.clone());
                cancelled_run_ids.push(h.summary.run_id.clone());
            }
            drop(active);
            for rid in self.lanes.cancel_foreground().await {
                if !cancelled_run_ids.contains(&rid) {
                    cancelled_run_ids.push(rid);
                }
            }
            if cancelled_run_ids.is_empty() {
                for rid in self.lanes.cancel_session("default").await {
                    if !cancelled_run_ids.contains(&rid) {
                        cancelled_run_ids.push(rid);
                    }
                }
            }
            if primary_run_id.is_none() {
                primary_run_id = cancelled_run_ids.first().cloned();
            }
        }

        if touched_foreground {
            if let Some(slot) = self.pending_approval.lock().await.take() {
                let info = slot.info.clone();
                let _ = slot.responder.send(ApprovalDecision::Deny);
                self.emit_overlay_approval_resolved(&info.approval_id, &info.run_id, "aborted");
            }
            let _ = self.events_tx.send(EngineEvent::EmergencyStop {
                run_id: primary_run_id.clone(),
                reason: reason.to_string(),
                at_ms: now_ms(),
            });
            self.emit_overlay_hud_status(primary_run_id.as_deref(), "stopped", reason, 0, None);
            self.emit_overlay_clear("emergency_stop");
        }

        let active_background_lanes = self.lanes.active_background_count().await;
        StopOutcome {
            stopped: true,
            run_id: primary_run_id,
            cancelled_run_ids,
            session: session
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            all,
            active_background_lanes,
        }
    }

    pub async fn trigger_overlay_test(&self, clear_delay_ms: Option<u64>) {
        self.trigger_overlay_test_with_mode(clear_delay_ms, None)
            .await;
    }

    pub async fn trigger_overlay_test_with_mode(
        &self,
        clear_delay_ms: Option<u64>,
        test_mode: Option<&str>,
    ) {
        let mode_kind = test_mode
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| "tour".to_string());

        // Use the focused/first real app window (skip system prompts/overlays), otherwise a clean fallback frame.
        let is_demo_skip = |name: &str, bounds: &Rect| {
            let lower = name.to_ascii_lowercase();
            is_overlay_or_system_app(name)
                || lower.contains("usernotificationcenter")
                || lower.contains("securityagent")
                || lower.contains("coreautha")
                || bounds.width < 260.0
                || bounds.height < 200.0
        };
        let demo_window = self
            .driver
            .list_windows(&TargetSelector::default())
            .await
            .ok()
            .and_then(|wins| {
                wins.iter()
                    .find(|w| w.is_focused && !is_demo_skip(&w.app_name, &w.bounds))
                    .or_else(|| wins.iter().find(|w| !is_demo_skip(&w.app_name, &w.bounds)))
                    .cloned()
            });

        let (app_name, win_title, win_id, bounds) = if let Some(w) = demo_window {
            (w.app_name, w.title, w.window_id, w.bounds)
        } else {
            (
                "SkyGlide Demo".to_string(),
                "Overlay Self-Test".to_string(),
                0,
                Rect {
                    x: 240.0,
                    y: 160.0,
                    width: 720.0,
                    height: 460.0,
                },
            )
        };

        let w = bounds.width.max(360.0);
        let h = bounds.height.max(260.0);

        let wp1_bounds = Rect {
            x: bounds.x + w * 0.16,
            y: bounds.y + h * 0.24,
            width: (w * 0.22).clamp(130.0, 210.0),
            height: 36.0,
        };
        let wp2_bounds = Rect {
            x: bounds.x + w * 0.62,
            y: bounds.y + h * 0.28,
            width: (w * 0.22).clamp(130.0, 210.0),
            height: 38.0,
        };
        let wp3_bounds = Rect {
            x: bounds.x + w * 0.34,
            y: bounds.y + h * 0.62,
            width: (w * 0.30).clamp(170.0, 260.0),
            height: 40.0,
        };
        let wp4_bounds = Rect {
            x: bounds.x + w * 0.66,
            y: bounds.y + h * 0.66,
            width: (w * 0.20).clamp(120.0, 190.0),
            height: 38.0,
        };
        let wp5_bounds = Rect {
            x: bounds.x + w * 0.24,
            y: bounds.y + h * 0.44,
            width: (w * 0.22).clamp(130.0, 200.0),
            height: 38.0,
        };

        let (x1, y1) = wp1_bounds.center();

        if mode_kind != "pointer" {
            let initial_state = if mode_kind == "glow" {
                "observing"
            } else {
                "acting"
            };
            self.emit_overlay_window_frame_with_state(
                &app_name,
                &win_title,
                win_id,
                bounds,
                "drive",
                initial_state,
            );
        }
        self.emit_overlay_hud_status(
            Some("overlay_test"),
            if mode_kind == "glow" {
                "preview"
            } else {
                "running"
            },
            match mode_kind.as_str() {
                "glow" => "Skydive aurora window glow · observing",
                "pointer" => "Optical glass pointer · arc glide",
                _ => "Skydive aurora tour · active",
            },
            0,
            Some("local"),
        );

        let delay = clear_delay_ms.unwrap_or(3800).min(12000);
        if delay == 0 {
            // Fast synchronous path for automated unit tests
            if mode_kind != "glow" {
                self.emit_overlay_target_highlight(win_id, wp1_bounds, "Demo Control", "AXButton");
                self.emit_overlay_pointer_move(Some(win_id), x1, y1, Some("Demo Control"), "click");
                self.emit_overlay_click_ripple(Some(win_id), x1, y1, "left");
            }
            if mode_kind == "glow" {
                self.emit_overlay_window_frame_with_state(
                    &app_name, &win_title, win_id, bounds, "drive", "acting",
                );
                self.emit_overlay_window_frame_with_state(
                    &app_name, &win_title, win_id, bounds, "drive", "approval",
                );
                self.emit_overlay_window_frame_with_state(
                    &app_name, &win_title, win_id, bounds, "drive", "success",
                );
            }
            self.emit_overlay_clear("overlay_test_complete");
            return;
        }

        if mode_kind == "glow" {
            let tx = self.events_tx.clone();
            let total_ms = delay.max(1200);
            let step_ms = total_ms / 4;
            let app_owned = app_name.clone();
            let title_owned = win_title.clone();
            tokio::spawn(async move {
                let emit_glow = |state: &str| {
                    let _ = tx.send(EngineEvent::OverlayHint {
                        kind: "window_frame".to_string(),
                        app: Some(app_owned.clone()),
                        window_title: Some(title_owned.clone()),
                        window_id: Some(win_id),
                        bounds: Some(bounds),
                        mode: Some("drive".to_string()),
                        x: None,
                        y: None,
                        label: None,
                        role: None,
                        action_kind: None,
                        button: None,
                        run_id: None,
                        state: Some(state.to_string()),
                        step_text: None,
                        elapsed_ms: None,
                        provider: None,
                        reason: None,
                        approval_id: None,
                        action: None,
                        expires_at_ms: None,
                        timeout_ms: None,
                        decision: None,
                        at_ms: now_ms(),
                    });
                };
                tokio::time::sleep(Duration::from_millis(step_ms)).await;
                emit_glow("acting");
                tokio::time::sleep(Duration::from_millis(step_ms)).await;
                emit_glow("approval");
                tokio::time::sleep(Duration::from_millis(step_ms)).await;
                emit_glow("success");
                tokio::time::sleep(Duration::from_millis(step_ms)).await;
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "overlay_clear".to_string(),
                    app: None,
                    window_title: None,
                    window_id: None,
                    bounds: None,
                    mode: None,
                    x: None,
                    y: None,
                    label: None,
                    role: None,
                    action_kind: None,
                    button: None,
                    run_id: None,
                    state: None,
                    step_text: None,
                    elapsed_ms: None,
                    provider: None,
                    reason: Some("overlay_test_complete".to_string()),
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            });
            return;
        }

        // Waypoint 1: Cool aurora arrival glide
        self.emit_overlay_target_highlight(win_id, wp1_bounds, "Inspect Panel", "AXButton");
        self.emit_overlay_pointer_move(Some(win_id), x1, y1, Some("Inspect Panel"), "move");

        let tx = self.events_tx.clone();
        let total_ms = delay.max(900);
        let scale = total_ms as f64 / 3800.0;
        let scaled =
            move |ms: u64| Duration::from_millis(((ms as f64) * scale).round().max(40.0) as u64);
        let include_glow = mode_kind != "pointer";
        let app_owned = app_name.clone();
        let title_owned = win_title.clone();

        tokio::spawn(async move {
            let emit_glow = |state: &str| {
                if !include_glow {
                    return;
                }
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "window_frame".to_string(),
                    app: Some(app_owned.clone()),
                    window_title: Some(title_owned.clone()),
                    window_id: Some(win_id),
                    bounds: Some(bounds),
                    mode: Some("drive".to_string()),
                    x: None,
                    y: None,
                    label: None,
                    role: None,
                    action_kind: None,
                    button: None,
                    run_id: None,
                    state: Some(state.to_string()),
                    step_text: None,
                    elapsed_ms: None,
                    provider: None,
                    reason: None,
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            };
            let emit_highlight = |rect: Rect, label: &str, role: &str| {
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "target_highlight".to_string(),
                    app: None,
                    window_title: None,
                    window_id: Some(win_id),
                    bounds: Some(rect),
                    mode: None,
                    x: None,
                    y: None,
                    label: Some(label.to_string()),
                    role: Some(role.to_string()),
                    action_kind: None,
                    button: None,
                    run_id: None,
                    state: None,
                    step_text: None,
                    elapsed_ms: None,
                    provider: None,
                    reason: None,
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            };
            let emit_move = |x: f64, y: f64, label: &str, action_kind: &str| {
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "pointer_move".to_string(),
                    app: None,
                    window_title: None,
                    window_id: Some(win_id),
                    bounds: None,
                    mode: None,
                    x: Some(x),
                    y: Some(y),
                    label: Some(label.to_string()),
                    role: None,
                    action_kind: Some(action_kind.to_string()),
                    button: None,
                    run_id: None,
                    state: None,
                    step_text: None,
                    elapsed_ms: None,
                    provider: None,
                    reason: None,
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            };
            let emit_ripple = |x: f64, y: f64, button: &str| {
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "click_ripple".to_string(),
                    app: None,
                    window_title: None,
                    window_id: Some(win_id),
                    bounds: None,
                    mode: None,
                    x: Some(x),
                    y: Some(y),
                    label: None,
                    role: None,
                    action_kind: None,
                    button: Some(button.to_string()),
                    run_id: None,
                    state: None,
                    step_text: None,
                    elapsed_ms: None,
                    provider: None,
                    reason: None,
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            };
            let emit_hud = |state: &str, text: &str, elapsed_ms: u64| {
                let _ = tx.send(EngineEvent::OverlayHint {
                    kind: "hud_status".to_string(),
                    app: None,
                    window_title: None,
                    window_id: None,
                    bounds: None,
                    mode: None,
                    x: None,
                    y: None,
                    label: None,
                    role: None,
                    action_kind: None,
                    button: None,
                    run_id: Some("overlay_test".to_string()),
                    state: Some(state.to_string()),
                    step_text: Some(text.to_string()),
                    elapsed_ms: Some(elapsed_ms),
                    provider: Some("local".to_string()),
                    reason: None,
                    approval_id: None,
                    action: None,
                    expires_at_ms: None,
                    timeout_ms: None,
                    decision: None,
                    at_ms: now_ms(),
                });
            };

            // Waypoint 2: Smooth curved arc glide + dual-wave click ripple
            tokio::time::sleep(scaled(540)).await;
            let (x2, y2) = wp2_bounds.center();
            emit_highlight(wp2_bounds, "Primary Action", "AXButton");
            emit_move(x2, y2, "Primary Action", "click");
            tokio::time::sleep(scaled(380)).await;
            emit_ripple(x2, y2, "left");

            // Waypoint 3: Diagonal arc sweep to text field (warm amber-gold)
            tokio::time::sleep(scaled(480)).await;
            let (x3, y3) = wp3_bounds.center();
            emit_hud("running", "Skydive tour · fill input", 1400);
            emit_highlight(wp3_bounds, "Quick Command", "AXTextField");
            emit_move(x3, y3, "Quick Command", "fill");

            // Waypoint 4: Fluid arc glide to scroll region (indigo-violet)
            tokio::time::sleep(scaled(680)).await;
            let (x4, y4) = wp4_bounds.center();
            emit_highlight(wp4_bounds, "Activity Feed", "AXScrollArea");
            emit_move(x4, y4, "Activity Feed", "scroll");

            // Waypoint 5: Graceful arc to completion button (emerald shimmer + click ripple)
            tokio::time::sleep(scaled(600)).await;
            let (x5, y5) = wp5_bounds.center();
            emit_highlight(wp5_bounds, "Confirm", "AXButton");
            emit_move(x5, y5, "Confirm", "done");
            tokio::time::sleep(scaled(380)).await;
            emit_ripple(x5, y5, "left");
            emit_glow("success");
            emit_hud("done", "Skydive aurora tour complete", 3100);

            // Brief settle pause before smooth 380ms fade-out
            tokio::time::sleep(scaled(740)).await;
            let _ = tx.send(EngineEvent::OverlayHint {
                kind: "overlay_clear".to_string(),
                app: None,
                window_title: None,
                window_id: None,
                bounds: None,
                mode: None,
                x: None,
                y: None,
                label: None,
                role: None,
                action_kind: None,
                button: None,
                run_id: None,
                state: None,
                step_text: None,
                elapsed_ms: None,
                provider: None,
                reason: Some("overlay_test_complete".to_string()),
                approval_id: None,
                action: None,
                expires_at_ms: None,
                timeout_ms: None,
                decision: None,
                at_ms: now_ms(),
            });
        });
    }

    pub async fn resolve_frontmost_app_selector(&self) -> Result<TargetSelector, PlatformError> {
        let windows = self.driver.list_windows(&TargetSelector::default()).await?;
        let candidate = windows
            .iter()
            .find(|w| w.is_focused && !is_overlay_or_system_app(&w.app_name))
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| w.is_on_screen && !is_overlay_or_system_app(&w.app_name))
            })
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| !is_overlay_or_system_app(&w.app_name))
            });

        let Some(win) = candidate else {
            return Err(PlatformError::WindowNotFound(
                "no eligible frontmost application window found".to_string(),
            ));
        };

        Ok(TargetSelector {
            app: Some(win.app_name.clone()),
            pid: Some(win.pid),
            window_id: Some(win.window_id),
            ..TargetSelector::default()
        })
    }

    pub(crate) async fn ocr_window_cached(
        &self,
        window: &WindowInfo,
    ) -> Result<(Vec<OcrObservation>, u64), PlatformError> {
        let t0 = Instant::now();
        let key = OcrCacheKey::from_window(window);
        if let Some(cached) = self.ocr_cache.read().await.get(&key) {
            return Ok((cached, t0.elapsed().as_millis() as u64));
        }
        let obs = self.driver.ocr_window(window).await?;
        self.ocr_cache.write().await.insert(key, obs.clone());
        Ok((obs, t0.elapsed().as_millis() as u64))
    }

    pub async fn invalidate_ocr_cache_for_window(&self, window_id: u32) {
        self.ocr_cache.write().await.invalidate_window(window_id);
        self.recent_ocr_matches.write().await.remove(&window_id);
    }

    pub async fn invalidate_all_ocr_cache(&self) {
        self.ocr_cache.write().await.invalidate_all();
        self.recent_ocr_matches.write().await.clear();
    }

    fn ocr_match_to_element(index: usize, m: &OcrMatch) -> IndexedElement {
        IndexedElement {
            id: index,
            path: format!("ocr:{index}"),
            role: "AXStaticText".to_string(),
            short_role: "text".to_string(),
            label: m.matched_text.clone(),
            value: Some(m.full_text.clone()),
            enabled: true,
            focused: false,
            selected: false,
            secure: false,
            bounds: Some(m.bounds),
            actions: Vec::new(),
            depth: 0,
        }
    }

    /// Resolves a target label or `#id` / `#ocrN` with automatic deep AX query lookup and
    /// on-device Apple Vision OCR fallback when `allow_ocr` and `enable_vision_fallback` are true.
    async fn resolve_target_with_deep_ax_and_ocr(
        &self,
        session: &str,
        snap: &Snapshot,
        target: &str,
        allow_ocr: bool,
    ) -> (Option<IndexedElement>, Option<OcrMatch>) {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return (None, None);
        }

        // 0. Explicit `#ocrN` reference from a recent `observe(..., query/ocr)` result
        let lower = trimmed.to_ascii_lowercase();
        if let Some(num_str) = lower.strip_prefix("#ocr")
            && let Ok(idx) = num_str.parse::<usize>()
            && idx >= 1
            && let Some(m) = self
                .recent_ocr_matches
                .read()
                .await
                .get(&snap.window.window_id)
                .filter(|h| h.valid(session, snap))
                .and_then(|h| h.items.get(idx - 1))
                .cloned()
        {
            return (Some(Self::ocr_match_to_element(idx, &m)), Some(m));
        }

        // 0b. Explicit `frame:<id>:#<N>` handle from cached ObserveFrame
        if let Some((frame_id, node_id)) = parse_frame_node_ref(trimmed) {
            return match self
                .resolve_frame_or_mark_handle(session, snap, Some(&frame_id), node_id)
                .await
            {
                Ok((el, _, _)) => (el, None),
                Err(_) => (None, None),
            };
        }

        // 0c. Bare `#N` handle — check latest cached ObserveFrame for this window first
        if let Some(num_str) = trimmed.strip_prefix('#')
            && let Ok(node_id) = num_str.parse::<usize>()
            && node_id >= 1
        {
            return match self
                .resolve_frame_or_mark_handle(session, snap, None, node_id)
                .await
            {
                Ok((Some(el), _, _)) => (Some(el), None),
                _ => (None, None),
            };
        }

        // 1. Direct lookup in current snapshot
        if let Some(el) = snap.find_by_label_or_id(trimmed) {
            return (Some(el.clone()), None);
        }

        if trimmed.starts_with('#') {
            return (None, None);
        }

        // 2. Targeted deep AX query across full 4,500-node / depth-36 web DOM budget
        let win_selector = TargetSelector {
            app: Some(snap.app.name.clone()),
            pid: Some(snap.app.pid),
            window_id: (snap.window.window_id > 0).then_some(snap.window.window_id),
            ..TargetSelector::default()
        };
        let deep_opts = ObserveOptions {
            max_nodes: 80,
            max_depth: 18,
            include_menus: false,
            query: Some(trimmed.to_string()),
        };
        if let Ok(raw) = self.driver.observe_tree(&win_selector, deep_opts).await {
            let deep_snap = Snapshot::from_raw(&raw, Some(trimmed));
            if let Some(el) = deep_snap.find_by_label_or_id(trimmed) {
                return (Some(el.clone()), None);
            }
        }

        // 3. Automatic on-device Apple Vision OCR text-grounding fallback (with exact sub-range box)
        if allow_ocr {
            let vision_enabled = self.config.read().await.planner.enable_vision_fallback;
            if vision_enabled && let Ok((obs, _)) = self.ocr_window_cached(&snap.window).await {
                let matches = find_ocr_matches(&obs, snap.window.bounds, trimmed);
                if let Some(best) = matches.first().cloned() {
                    self.recent_ocr_matches.write().await.insert(
                        snap.window.window_id,
                        VisualHints::new(session, snap, matches),
                    );
                    return (Some(Self::ocr_match_to_element(1, &best)), Some(best));
                }
            }
        }

        (None, None)
    }

    fn bounds_to_synthetic_som_mark(
        mark_id: usize,
        b: Rect,
        win_bounds: Rect,
        label: String,
        role: String,
    ) -> SomMark {
        let win_w = win_bounds.width.max(1.0);
        let win_h = win_bounds.height.max(1.0);
        let cx =
            (((b.x + b.width * 0.5 - win_bounds.x) / win_w).clamp(0.0, 1.0) * 999.0).round() as u16;
        let cy = (((b.y + b.height * 0.5 - win_bounds.y) / win_h).clamp(0.0, 1.0) * 999.0).round()
            as u16;
        SomMark {
            id: mark_id,
            x: b.x - win_bounds.x,
            y: b.y - win_bounds.y,
            width: b.width,
            height: b.height,
            center_x: cx.min(999),
            center_y: cy.min(999),
            label,
            role,
        }
    }

    fn clamp_bounds_inside_window(b: Rect, win: Rect) -> Rect {
        if win.width <= 1.0 || win.height <= 1.0 {
            return b;
        }
        let max_x = win.x + win.width - 1.0;
        let max_y = win.y + win.height - 1.0;
        let cx = (b.x + b.width * 0.5).clamp(win.x, max_x);
        let cy = (b.y + b.height * 0.5).clamp(win.y, max_y);
        let half_w = (b.width * 0.5).max(1.0);
        let half_h = (b.height * 0.5).max(1.0);
        Rect {
            x: cx - half_w,
            y: cy - half_h,
            width: half_w * 2.0,
            height: half_h * 2.0,
        }
    }

    /// Resolves either an explicit `frame:<id>:#<N>` handle or a bare `#N` handle against the
    /// cached `ObserveFrame` LRU and `recent_som_marks` (preferring SoM when a SoM snapshot is
    /// newer than the AX/OCR `ObserveFrame` for that window).
    async fn resolve_frame_or_mark_handle(
        &self,
        session: &str,
        snap: &Snapshot,
        explicit_frame_id: Option<&str>,
        node_id: usize,
    ) -> Result<(Option<IndexedElement>, Option<SomMark>, Option<Rect>), PlatformError> {
        if let Some(frame_id) = explicit_frame_id {
            let cached_frame = self
                .frame_cache
                .read()
                .await
                .get_for_session(session, frame_id)
                .cloned()
                .ok_or_else(|| {
                    PlatformError::ElementNotFound(format!(
                        "frame {frame_id} not found or expired; re-observe before clicking"
                    ))
                })?;

            if cached_frame.pid != snap.app.pid
                || cached_frame.window_id != snap.window.window_id
                || cached_frame.session != session
                || cached_frame.url != snap.url
            {
                return Err(PlatformError::ElementNotFound(format!(
                    "frame {frame_id} belongs to `{}` (not `{}`); re-observe before clicking",
                    cached_frame.app_name, snap.app.name
                )));
            }

            let cached_node = cached_frame.find_node(node_id).cloned().ok_or_else(|| {
                PlatformError::ElementNotFound(format!(
                    "element #{node_id} not found in frame {frame_id}; re-observe before clicking"
                ))
            })?;

            // Re-verify against live snapshot if possible (preserves live AX path & fresh bounds)
            let live_match = if !cached_node.is_ocr {
                snap.elements
                    .iter()
                    .find(|e| {
                        e.path == cached_node.path
                            && e.role == cached_node.role
                            && e.label == cached_node.label
                            && e.enabled
                            && e.secure == cached_node.secure
                            && (!matches!(e.role.as_str(), "AXLink" | "AXButton")
                                || e.value == cached_node.value)
                    })
                    .cloned()
            } else {
                None
            };

            let mut elem = live_match.ok_or_else(|| {
                PlatformError::ElementNotFound("stale or OCR-only frame node; observe again".into())
            })?;
            if let Some(b) = elem.bounds {
                if elem.role == "AXLink" && !super::page::within(b, snap.window.bounds) {
                    return Err(PlatformError::ElementNotFound(
                        "link outside viewport; re-observe".into(),
                    ));
                }
                let safe_b = Self::clamp_bounds_inside_window(b, snap.window.bounds);
                elem.bounds = Some(safe_b);
                let mark = Self::bounds_to_synthetic_som_mark(
                    node_id,
                    safe_b,
                    snap.window.bounds,
                    elem.label.clone(),
                    elem.role.clone(),
                );
                return Ok((Some(elem), Some(mark), Some(safe_b)));
            }
            return Ok((Some(elem), None, None));
        }

        // Bare `#N`: prefer cached SoM mark if newer than the latest AX/OCR ObserveFrame for this window.
        let som_entry = self
            .recent_som_marks
            .read()
            .await
            .get(&snap.window.window_id)
            .filter(|h| h.valid(session, snap))
            .map(|h| (h.at, h.items.clone()));
        let frame_entry = self
            .frame_cache
            .read()
            .await
            .get_latest_for_session_window(session, snap.app.pid, snap.window.window_id)
            .cloned();

        let som_is_newer = match (&som_entry, &frame_entry) {
            (Some((som_ts, _)), Some(f)) => *som_ts >= f.ts_ms,
            (Some(_), None) => true,
            (None, _) => false,
        };

        if som_is_newer
            && let Some((_, marks)) = &som_entry
            && let Some(mark) = marks.iter().find(|m| m.id == node_id).cloned()
        {
            let matched_ax = (!mark.label.is_empty())
                .then(|| snap.find_by_label_or_id(&mark.label).cloned())
                .flatten();
            let (cx, cy) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
            let bounds = matched_ax.as_ref().and_then(|e| e.bounds).or(Some(Rect {
                x: cx - 24.0,
                y: cy - 16.0,
                width: 48.0,
                height: 32.0,
            }));
            return Ok((matched_ax, Some(mark), bounds));
        }

        // Next: resolve `#N` from the latest cached ObserveFrame for `(pid, window_id)`
        if let Some(frame) = frame_entry
            && let Some(cached_node) = frame.find_node(node_id)
        {
            if frame.url != snap.url || cached_node.is_ocr {
                return Err(PlatformError::ElementNotFound(
                    "stale or visual-only handle".into(),
                ));
            }
            let mut elem = snap
                .elements
                .iter()
                .find(|e| {
                    e.path == cached_node.path
                        && e.role == cached_node.role
                        && e.enabled
                        && e.label == cached_node.label
                        && e.secure == cached_node.secure
                        && (e.role != "AXLink"
                            || (e.value == cached_node.value
                                && e.bounds
                                    .is_some_and(|r| super::page::within(r, snap.window.bounds))))
                })
                .cloned()
                .ok_or_else(|| PlatformError::ElementNotFound("stale frame handle".into()))?;
            if let Some(b) = elem.bounds {
                let safe_b = Self::clamp_bounds_inside_window(b, snap.window.bounds);
                elem.bounds = Some(safe_b);
                let mark = Self::bounds_to_synthetic_som_mark(
                    node_id,
                    safe_b,
                    snap.window.bounds,
                    elem.label.clone(),
                    elem.role.clone(),
                );
                return Ok((Some(elem), Some(mark), Some(safe_b)));
            }
            return Ok((Some(elem), None, None));
        }

        // Fallback: current snapshot AX element `#id` or older SoM marks
        if let Some(el) = snap.find_by_label_or_id(&format!("#{node_id}")).cloned() {
            let mark = el.bounds.map(|b| {
                Self::bounds_to_synthetic_som_mark(
                    node_id,
                    b,
                    snap.window.bounds,
                    el.label.clone(),
                    el.role.clone(),
                )
            });
            let bounds = el.bounds;
            return Ok((Some(el), mark, bounds));
        }

        if let Some((_, marks)) = som_entry
            && let Some(mark) = marks.into_iter().find(|m| m.id == node_id)
        {
            let (cx, cy) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
            let bounds = Some(Rect {
                x: cx - 24.0,
                y: cy - 16.0,
                width: 48.0,
                height: 32.0,
            });
            return Ok((None, Some(mark), bounds));
        }

        Ok((None, None, None))
    }

    pub(crate) async fn build_after_observation(
        &self,
        session: &str,
        selector: &TargetSelector,
        existing_snap: Option<(Snapshot, u64)>,
        observe_query: Option<&str>,
        observe_max_nodes: Option<usize>,
        observe_diff: Option<bool>,
    ) -> Option<(AfterObservationSummary, WindowInfo, Snapshot)> {
        let t0 = Instant::now();
        let norm_session = normalize_session_id(Some(session));
        let query_trimmed = observe_query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let max_nodes = observe_max_nodes.unwrap_or(40).clamp(1, 120);

        let (snap, elapsed_ms) = if let Some((s, ms)) = existing_snap
            && query_trimmed.is_none()
        {
            (s, ms)
        } else {
            let opts = ObserveOptions {
                max_nodes,
                max_depth: 18,
                include_menus: false,
                query: query_trimmed.clone(),
            };
            let raw = self.driver.observe_tree(selector, opts).await.ok()?;
            let s = Snapshot::from_raw(&raw, query_trimmed.as_deref());
            (s, t0.elapsed().as_millis() as u64)
        };

        if selector.pid.is_some_and(|pid| pid != snap.app.pid)
            || selector
                .window_id
                .is_some_and(|wid| wid != snap.window.window_id)
        {
            return None;
        }
        let obs_frame =
            ObserveFrame::from_snapshot_for_session(&norm_session, &snap, &[], now_ms());
        let use_diff = observe_diff.unwrap_or(true) && query_trimmed.is_none();
        let diff_outcome = if use_diff {
            let baseline = self
                .frame_cache
                .read()
                .await
                .get_latest_for_session_window(&norm_session, snap.app.pid, snap.window.window_id)
                .cloned();
            baseline.map(|b| compute_frame_diff(&b, &obs_frame, &snap.compact_text))
        } else {
            None
        };

        let published = self.frame_cache.write().await.publish(
            obs_frame,
            query_trimmed
                .as_deref()
                .filter(|_| !snap.truncated && !snap.has_modal_dialog),
            &snap,
        );

        let (diff_mode, baseline_frame, unchanged_count, compact_text) = match diff_outcome {
            Some(d) => (
                d.diff_mode,
                d.baseline_frame,
                Some(d.unchanged_count),
                d.compact_text,
            ),
            None => (false, None, None, snap.compact_text.clone()),
        };

        let summary = AfterObservationSummary {
            frame: published,
            window_title: snap.window.title.clone(),
            window_id: snap.window.window_id,
            url: snap.url.clone().or_else(|| snap.window.url.clone()),
            node_count: snap.node_count,
            interactive_count: snap.interactive_count,
            diff_mode,
            baseline_frame,
            unchanged_count,
            compact_text,
            observe_ms: elapsed_ms,
        };
        let win = snap.window.clone();
        Some((summary, win, snap))
    }

    pub(crate) async fn execute_wait_for(
        &self,
        session: &str,
        selector: &TargetSelector,
        snap: &mut Snapshot,
        pattern: &str,
        timeout_ms: u64,
        cancel: &CancellationToken,
    ) -> Result<(String, usize), PlatformError> {
        let t0 = Instant::now();
        let clamped_ms = timeout_ms.clamp(200, 15_000);
        let deadline = t0 + Duration::from_millis(clamped_ms);
        let matcher = QueryMatcher::compile(Some(pattern)).ok_or_else(|| {
            PlatformError::ActionFailed("wait_for pattern must be non-empty".to_string())
        })?;
        let vision_enabled = self.config.read().await.planner.enable_vision_fallback;
        let opts = ObserveOptions {
            max_nodes: 80,
            max_depth: 18,
            include_menus: false,
            query: Some(pattern.to_string()),
        };
        let mut attempts = 0usize;
        let mut reads = 0usize;
        let mut ocr_tried = false;

        loop {
            if cancel.is_cancelled() {
                return Err(PlatformError::ActionFailed(
                    "aborted by emergency stop".to_string(),
                ));
            }
            attempts += 1;
            if let Ok(raw) = self.driver.observe_tree(selector, opts.clone()).await {
                reads += 1;
                let next_snap = Snapshot::from_raw(&raw, Some(pattern));
                let title_hit = matcher.matches_str(&next_snap.window.title);
                let url_hit = next_snap
                    .url
                    .as_deref()
                    .is_some_and(|u| matcher.matches_str(u));
                let elem_hit = !next_snap.elements.is_empty();
                *snap = next_snap;

                if elem_hit || title_hit || url_hit {
                    let waited = t0.elapsed().as_millis() as u64;
                    let via = if elem_hit {
                        "ax"
                    } else if title_hit {
                        "window_title"
                    } else {
                        "url"
                    };
                    return Ok((
                        format!("matched \"{pattern}\" via {via} (waitedMs={waited})"),
                        reads,
                    ));
                }

                // Late-retry Apple Vision OCR fallback when AX returns 0 matches
                let past_threshold = attempts >= 3
                    && t0.elapsed() >= Duration::from_millis((clamped_ms * 2 / 5).min(600));
                if vision_enabled && past_threshold && !ocr_tried {
                    ocr_tried = true;
                    self.invalidate_ocr_cache_for_window(snap.window.window_id)
                        .await;
                    if let Ok((obs, _)) = self.ocr_window_cached(&snap.window).await {
                        let ocr_hits = find_ocr_matches(&obs, snap.window.bounds, pattern);
                        if !ocr_hits.is_empty() {
                            self.recent_ocr_matches.write().await.insert(
                                snap.window.window_id,
                                VisualHints::new(session, snap, ocr_hits.clone()),
                            );
                            snap.append_ocr_matches(&ocr_hits);
                            let waited = t0.elapsed().as_millis() as u64;
                            return Ok((
                                format!("matched \"{pattern}\" via ocr (waitedMs={waited})"),
                                reads,
                            ));
                        }
                    }
                }
            }

            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let remain = deadline.saturating_duration_since(now);
            tokio::time::sleep(remain.min(Duration::from_millis(120))).await;
        }

        let waited = t0.elapsed().as_millis() as u64;
        let url_note = snap
            .url
            .as_deref()
            .map(|u| format!(", url=\"{u}\""))
            .unwrap_or_default();
        Err(PlatformError::ActionFailed(format!(
            "wait_for \"{pattern}\" timed out after {waited}ms (window=\"{}\"{url_note})",
            snap.window.title
        )))
    }

    pub async fn observe(&self, params: ObserveParams) -> Result<ObserveResult, PlatformError> {
        let (res, _) = self.observe_with_snapshot(params).await?;
        Ok(res)
    }

    pub(crate) async fn observe_with_snapshot(
        &self,
        params: ObserveParams,
    ) -> Result<(ObserveResult, Snapshot), PlatformError> {
        let t0 = Instant::now();
        let (
            default_max,
            expanded_max,
            enable_som_grid,
            enable_vision_fallback,
            agent_default_mode,
        ) = {
            let cfg = self.config.read().await;
            (
                cfg.default_max_nodes,
                cfg.expanded_max_nodes,
                cfg.planner.enable_som_grid,
                cfg.planner.enable_vision_fallback,
                cfg.safety.agent_default_mode,
            )
        };
        let norm_session = normalize_session_id(params.session.as_deref());
        let initial_max = params.max_nodes.unwrap_or(default_max);
        let query_trimmed = params
            .query
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let mut opts = ObserveOptions {
            max_nodes: initial_max,
            max_depth: 18,
            include_menus: params.include_menus,
            query: query_trimmed.clone(),
        };

        let mut raw = self
            .driver
            .observe_tree(&params.selector, opts.clone())
            .await?;
        let mut snap = Snapshot::from_raw(&raw, query_trimmed.as_deref());
        let first_pass_ms = t0.elapsed().as_millis() as u64;
        if raw.truncated
            && params.max_nodes.is_none()
            && params.since.is_none()
            && first_pass_ms < 55
            && expanded_max > initial_max
            && (query_trimmed.is_none() || snap.elements.is_empty())
        {
            opts.max_nodes = expanded_max;
            raw = self.driver.observe_tree(&params.selector, opts).await?;
            snap = Snapshot::from_raw(&raw, query_trimmed.as_deref());
        }

        // Strict v1.8 Dual-Track guard: never emit window glow border for background agent calls.
        if params.session.is_none() && agent_default_mode != ExecutionMode::Background {
            self.emit_overlay_window_frame_with_state(
                &snap.app.name,
                &snap.window.title,
                snap.window.window_id,
                snap.window.bounds,
                "observe",
                "observing",
            );
        }
        if !snap.tables.is_empty() {
            self.recent_tables
                .write()
                .await
                .insert(snap.window.window_id, snap.tables.clone());
        }

        // Automatic Apple Vision OCR text-grounding fallback when `query` matched 0 AX nodes,
        // or explicit full-window OCR when caller passed `ocr: true`.
        let mut ocr_matches = Vec::new();
        let mut ocr_ms = None;
        let should_run_ocr = params.ocr
            || (query_trimmed.is_some() && snap.elements.is_empty() && enable_vision_fallback);
        if should_run_ocr
            && let Ok((observations, elapsed)) = self.ocr_window_cached(&snap.window).await
        {
            ocr_ms = Some(elapsed);
            ocr_matches = if let Some(q) = query_trimmed.as_deref() {
                find_ocr_matches(&observations, snap.window.bounds, q)
            } else {
                observations_to_all_matches(
                    &observations,
                    snap.window.bounds,
                    initial_max.clamp(20, 160),
                )
            };
            if !ocr_matches.is_empty() {
                self.recent_ocr_matches.write().await.insert(
                    snap.window.window_id,
                    VisualHints::new(&norm_session, &snap, ocr_matches.clone()),
                );
                snap.append_ocr_matches(&ocr_matches);
            }
        }

        let mut screenshot_base64 = None;
        let mut som_marks = Vec::new();
        let mut som_image_base64 = None;
        let mut image_mime_type = None;
        let mut image_width = None;
        let mut image_height = None;
        let mut image_bytes = None;
        let mut som_grid_drawn = None;
        let mut som_annotate_ms = None;
        let mut pixel_diff = None;

        if params.vision || params.screen_only || params.som {
            let png = self.driver.capture_window_png(&snap.window).await?;
            let prev_sig = self
                .recent_tile_sigs
                .read()
                .await
                .get(&snap.window.window_id)
                .cloned();
            match analyze_captured_png(png.clone(), prev_sig.as_ref()) {
                Ok(captured) => {
                    self.recent_tile_sigs
                        .write()
                        .await
                        .insert(snap.window.window_id, captured.signature);
                    pixel_diff = Some(captured.diff);

                    if params.som {
                        let draw_grid =
                            params
                                .som_grid
                                .or(if enable_som_grid { None } else { Some(false) });
                        if let Ok(som_res) = annotate_som_image(
                            &captured.decoded,
                            &snap.window,
                            &snap.elements,
                            SomAnnotationOptions { draw_grid },
                        ) {
                            self.recent_som_marks.write().await.insert(
                                snap.window.window_id,
                                VisualHints::new(&norm_session, &snap, som_res.marks.clone()),
                            );
                            som_marks = som_res.marks;
                            image_mime_type = Some(som_res.mime_type);
                            image_width = Some(som_res.width);
                            image_height = Some(som_res.height);
                            image_bytes = Some(som_res.annotated_bytes.len());
                            som_image_base64 = Some(
                                base64::engine::general_purpose::STANDARD
                                    .encode(&som_res.annotated_bytes),
                            );
                            som_grid_drawn = Some(som_res.grid_drawn);
                            som_annotate_ms = Some(som_res.elapsed_ms);
                        }
                    }

                    if params.vision || params.screen_only {
                        match prepare_compact_jpeg(
                            &captured.decoded,
                            MAX_VISION_IMAGE_WIDTH,
                            DEFAULT_VISION_JPEG_QUALITY,
                        ) {
                            Ok(encoded) => {
                                if image_mime_type.is_none() {
                                    image_mime_type = Some(encoded.mime_type);
                                    image_width = Some(encoded.width);
                                    image_height = Some(encoded.height);
                                    image_bytes = Some(encoded.bytes.len());
                                }
                                screenshot_base64 = Some(
                                    base64::engine::general_purpose::STANDARD
                                        .encode(&encoded.bytes),
                                );
                            }
                            Err(_) => {
                                if image_mime_type.is_none() {
                                    image_mime_type = Some("image/png".to_string());
                                    image_width = Some(captured.decoded.width);
                                    image_height = Some(captured.decoded.height);
                                    image_bytes = Some(png.len());
                                }
                                screenshot_base64 =
                                    Some(base64::engine::general_purpose::STANDARD.encode(&png));
                            }
                        }
                    }
                }
                Err(_) => {
                    if params.vision || params.screen_only {
                        image_mime_type = Some("image/png".to_string());
                        image_bytes = Some(png.len());
                        screenshot_base64 =
                            Some(base64::engine::general_purpose::STANDARD.encode(png));
                    }
                }
            }
        }

        let obs_frame =
            ObserveFrame::from_snapshot_for_session(&norm_session, &snap, &ocr_matches, now_ms());
        let mut diff_mode = None;
        let mut baseline_frame = None;
        let mut unchanged_count = None;
        let mut added_count = None;
        let mut removed_count = None;
        let mut resolved_compact_text = snap.compact_text.clone();

        if let Some(ref since_raw) = params.since {
            let since_trimmed = since_raw.trim();
            if !since_trimmed.is_empty() {
                let baseline = self
                    .frame_cache
                    .read()
                    .await
                    .resolve_baseline_for_session(
                        &norm_session,
                        since_trimmed,
                        snap.app.pid,
                        snap.window.window_id,
                    )
                    .cloned();
                if let Some(base) = baseline {
                    let diff = compute_frame_diff(&base, &obs_frame, &snap.compact_text);
                    diff_mode = Some(diff.diff_mode);
                    baseline_frame = diff.baseline_frame;
                    unchanged_count = Some(diff.unchanged_count);
                    added_count = Some(diff.added_count);
                    removed_count = Some(diff.removed_count);
                    resolved_compact_text = diff.compact_text;
                } else {
                    diff_mode = Some(false);
                }
            }
        }

        let published = self.frame_cache.write().await.publish(
            obs_frame,
            query_trimmed
                .as_deref()
                .filter(|_| !snap.truncated && !snap.has_modal_dialog),
            &snap,
        );

        let compact_text = if params.screen_only {
            String::new()
        } else {
            resolved_compact_text
        };

        let result = ObserveResult {
            frame: published,
            session: Some(norm_session),
            app: snap.app.clone(),
            window: snap.window.clone(),
            url: snap.url.clone().or_else(|| snap.window.url.clone()),
            compact_text,
            node_count: snap.node_count,
            interactive_count: snap.interactive_count,
            truncated: snap.truncated,
            has_modal_dialog: snap.has_modal_dialog,
            tables: if params.table || !snap.tables.is_empty() {
                snap.tables.clone()
            } else {
                Vec::new()
            },
            screenshot_base64,
            som_marks,
            som_image_base64,
            image_mime_type,
            image_width,
            image_height,
            image_bytes,
            som_grid_drawn,
            som_annotate_ms,
            pixel_diff,
            ocr_matches,
            ocr_ms,
            menus: snap.menus.clone(),
            scroll_info: snap.scroll_info.clone(),
            other_windows_count: snap.other_windows_count,
            diff_mode,
            baseline_frame,
            unchanged_count,
            added_count,
            removed_count,
            observe_ms: t0.elapsed().as_millis() as u64,
        };
        Ok((result, snap))
    }

    pub async fn watch(&self, params: WatchParams) -> Result<WatchResult, PlatformError> {
        let t0 = Instant::now();
        let timeout = Duration::from_millis(params.timeout_ms.unwrap_or(3000).clamp(50, 30_000));
        let opts = ObserveOptions::default();

        let raw0 = self
            .driver
            .observe_tree(&params.selector, opts.clone())
            .await?;
        let snap0 = Snapshot::from_raw(&raw0, None);
        if let Some(exp) = params.expect.as_deref()
            && snap0.contains_text(exp)
        {
            return Ok(WatchResult {
                changed: false,
                matched_expect: true,
                prev_frame: snap0.frame.clone(),
                next_frame: snap0.frame,
                added_lines: Vec::new(),
                removed_lines: Vec::new(),
                elapsed_ms: t0.elapsed().as_millis() as u64,
            });
        }

        let mut selector = params.selector.clone();
        selector.pid = Some(snap0.app.pid);
        selector.window_id = Some(snap0.window.window_id);
        let watch = self.driver.subscribe_ui_changes(snap0.app.pid).await?;
        let deadline = Instant::now() + timeout;
        let mut last_snap = snap0.clone();

        while Instant::now() < deadline {
            let remain = deadline.saturating_duration_since(Instant::now());
            let step_wait = remain.min(Duration::from_millis(60));
            let _ = tokio::time::timeout(step_wait, watch.notify.notified()).await;

            {
                let raw_next = self.driver.observe_tree(&selector, opts.clone()).await?;
                if raw_next.app.pid != snap0.app.pid
                    || raw_next.window.window_id != snap0.window.window_id
                {
                    return Err(PlatformError::ActionFailed("watch target changed".into()));
                }
                let snap_next = Snapshot::from_raw(&raw_next, None);
                let matched_expect = params
                    .expect
                    .as_deref()
                    .is_some_and(|e| snap_next.contains_text(e));
                if (params.expect.is_none() && snap_next.frame != snap0.frame) || matched_expect {
                    let diff = snap0.diff(&snap_next);
                    return Ok(WatchResult {
                        changed: diff.changed,
                        matched_expect,
                        prev_frame: diff.prev_frame,
                        next_frame: diff.next_frame,
                        added_lines: diff.added_lines,
                        removed_lines: diff.removed_lines,
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    });
                }
                last_snap = snap_next;
            }
        }

        let diff = snap0.diff(&last_snap);
        Ok(WatchResult {
            changed: diff.changed,
            matched_expect: false,
            prev_frame: diff.prev_frame,
            next_frame: diff.next_frame,
            added_lines: diff.added_lines,
            removed_lines: diff.removed_lines,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }

    pub async fn launch(&self, params: LaunchParams) -> Result<LaunchResult, PlatformError> {
        let (res, _) = self
            .launch_impl(params, None, LaunchExecOptions::default())
            .await?;
        Ok(res)
    }

    pub(crate) async fn launch_nested(
        &self,
        params: LaunchParams,
        parent_run_id: &str,
        parent_cancel: CancellationToken,
    ) -> Result<LaunchResult, PlatformError> {
        let (res, _) = self
            .launch_impl(
                params,
                Some((parent_run_id.to_string(), parent_cancel)),
                LaunchExecOptions::default(),
            )
            .await?;
        Ok(res)
    }

    async fn launch_nested_with_options(
        &self,
        params: LaunchParams,
        parent_run_id: &str,
        parent_cancel: CancellationToken,
        opts: LaunchExecOptions,
    ) -> Result<(LaunchResult, bool), PlatformError> {
        self.launch_impl(
            params,
            Some((parent_run_id.to_string(), parent_cancel)),
            opts,
        )
        .await
    }

    async fn launch_impl(
        &self,
        params: LaunchParams,
        nested: Option<(String, CancellationToken)>,
        opts: LaunchExecOptions,
    ) -> Result<(LaunchResult, bool), PlatformError> {
        let total_t0 = Instant::now();
        let started_at_ms = now_ms();
        let requested = params.app.trim().to_string();
        if requested.is_empty() {
            return Err(PlatformError::ActionFailed(
                "`app` must be non-empty for `launch`".to_string(),
            ));
        }
        let valid_url = match params
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_url) => Some(validate_launch_url(raw_url)?),
            None => None,
        };

        let cleaned = clean_target_with_hint(&requested);
        let cleaned_query = if cleaned.target.is_empty() {
            requested.clone()
        } else {
            cleaned.target.clone()
        };
        let spatial_hint = if cleaned.hint != SpatialHint::None {
            cleaned.hint
        } else {
            opts.spatial_hint
        };

        let cfg_snapshot = self.config.read().await.clone();
        let mode = params.mode.unwrap_or(cfg_snapshot.safety.default_mode);
        let norm_session = normalize_session_id(params.session.as_deref());
        let launch_focus = super::focus::FocusWatch::for_input(&self.driver, mode).await?;
        let want_new_window = params.new_window.unwrap_or(false);
        let is_nested = nested.is_some();
        let (run_id, cancel, _lease) = if let Some((rid, tok)) = nested {
            (rid, tok, None)
        } else {
            let rid = format!("run_{}", &uuid::Uuid::new_v4().to_string()[..8]);
            let tok = self
                .begin_lane_run(
                    ActiveRunSummary {
                        run_id: rid.clone(),
                        op: "launch".to_string(),
                        mode,
                        goal: format!("launch {cleaned_query}"),
                        started_at_ms,
                    },
                    &norm_session,
                    Some(cleaned_query.clone()),
                    None,
                    None,
                )
                .await;
            (rid, tok.0, Some(tok.1))
        };

        if !is_nested {
            let _ = self.events_tx.send(EngineEvent::RunStarted {
                run_id: run_id.clone(),
                op: "launch".to_string(),
                mode,
                goal: format!("launch {cleaned_query}"),
                app: Some(cleaned_query.clone()),
                at_ms: started_at_ms,
            });
        }

        let obs_t0 = Instant::now();
        // An explicit background .app path is an identity, not a fuzzy query
        // (even the suffix "App" can otherwise win the Dock ranking).
        let path = std::path::Path::new(&requested);
        let direct_bundle = mode == ExecutionMode::Background
            && path.is_absolute()
            && path.extension().is_some_and(|v| v == "app")
            && path.is_dir();
        let dock_lookup = if direct_bundle {
            None
        } else {
            self.driver.list_dock_items().await.ok()
        };
        let best_dock = dock_lookup.as_ref().and_then(|(win, items)| {
            items
                .iter()
                .filter(|it| {
                    it.subrole.as_deref() != Some("AXSeparatorDockItem")
                        && it.subrole.as_deref() != Some("AXSpacerDockItem")
                })
                .filter_map(|it| {
                    let base = score_app_name(&it.name, &cleaned_query)
                        .max(score_app_name(&it.name, &requested));
                    if base == 0 {
                        return None;
                    }
                    let total = base + dock_spatial_bonus(true, spatial_hint);
                    Some((total, base, win.clone(), it.clone()))
                })
                .max_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)))
        });

        let discovered = if direct_bundle {
            vec![]
        } else {
            self.driver
                .discover_apps(Some(&cleaned_query), true)
                .await
                .unwrap_or_default()
        };
        let best_discovered = discovered
            .iter()
            .map(|a| {
                let mut base = score_app_name(&a.name, &cleaned_query)
                    .max(score_app_name(&a.name, &requested));
                if base == 0 {
                    // Fallback match from discover_apps path/bundleId match
                    base = 250;
                }
                let total = base
                    + dock_spatial_bonus(a.on_dock, spatial_hint)
                    + if a.running { 10 } else { 0 };
                (total, base, a.clone())
            })
            .max_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.cmp(&b.1))
                    .then(a.2.on_dock.cmp(&b.2.on_dock))
                    .then(a.2.running.cmp(&b.2.running))
            });
        let observe_ms = obs_t0.elapsed().as_millis() as u64;

        // Disambiguate Dock vs Discovered using ranked score:
        // e.g., querying "Unity Hub" gives installed "Unity Hub" 1000 vs Dock "Unity" 460+60=520,
        // while querying "菜单底部的Unity 3D" gives Dock "Unity" 820+60=880 vs installed "Unity Hub" 510!
        let (matched_dock, matched_discovered) = match (best_dock, best_discovered) {
            (Some((d_tot, d_base, d_win, d_item)), Some((a_tot, a_base, a_info))) => {
                if a_info.name.eq_ignore_ascii_case(&d_item.name)
                    || d_tot > a_tot
                    || (d_tot == a_tot && d_base >= a_base)
                {
                    let matching_disc = discovered
                        .iter()
                        .find(|a| a.name.eq_ignore_ascii_case(&d_item.name))
                        .cloned();
                    (Some((d_win, d_item)), matching_disc)
                } else {
                    // Higher-scored non-Dock candidate won (e.g. "Unity Hub" over Dock "Unity")
                    let same_dock = dock_lookup.as_ref().and_then(|(win, items)| {
                        items
                            .iter()
                            .find(|it| it.name.eq_ignore_ascii_case(&a_info.name))
                            .map(|it| (win.clone(), it.clone()))
                    });
                    (same_dock, Some(a_info))
                }
            }
            (Some((_, _, d_win, d_item)), None) => (Some((d_win, d_item)), None),
            (None, Some((_, _, a_info))) => (None, Some(a_info)),
            (None, None) => (None, None),
        };

        let expanded_path = if direct_bundle {
            requested.clone()
        } else if let Some(rest) = cleaned_query.strip_prefix("~/")
            && let Ok(home) = std::env::var("HOME")
        {
            format!("{home}/{rest}")
        } else {
            cleaned_query.clone()
        };
        let is_existing_app_path = (expanded_path.starts_with('/')
            || expanded_path.ends_with(".app"))
            && std::path::Path::new(&expanded_path).exists();

        let matched_candidate =
            matched_dock.is_some() || matched_discovered.is_some() || is_existing_app_path;

        let canonical_fallback = if direct_bundle {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else if is_existing_app_path {
            expanded_path.clone()
        } else {
            canonical_open_name(&cleaned_query)
        };

        let resolved_name = matched_dock
            .as_ref()
            .map(|(_, it)| it.name.clone())
            .or_else(|| matched_discovered.as_ref().map(|a| a.name.clone()))
            .unwrap_or_else(|| canonical_fallback.clone());
        let app_path = matched_discovered
            .as_ref()
            .and_then(|a| a.path.clone())
            .or_else(|| is_existing_app_path.then_some(expanded_path));
        let dock_bounds = matched_dock
            .as_ref()
            .and_then(|(_, it)| it.bounds)
            .or_else(|| matched_discovered.as_ref().and_then(|a| a.dock_bounds));

        // Agent-first guard: when called speculatively from Layer 0 with a ready planner,
        // NEVER shell out `open -a` on an unverified natural-language string!
        if opts.require_verified_match && !matched_candidate {
            let telemetry = RunTelemetry {
                observe_ms,
                first_token_ms: None,
                first_input_ms: None,
                dispatch_ms: 0,
                total_ms: total_t0.elapsed().as_millis() as u64,
                steps_dispatched: 0,
                reads: 1,
                planner_rounds: 0,
                vision_upgrades: 0,
                local_fast_path: false,
                ..Default::default()
            };
            return Ok((
                LaunchResult {
                    run_id,
                    session: Some(norm_session),
                    status: "unmatched".to_string(),
                    mode,
                    app: requested,
                    resolved_name,
                    launched_via: "none".to_string(),
                    url: valid_url,
                    app_path: None,
                    dock_bounds: None,
                    pid: None,
                    window_id: None,
                    window: None,
                    dedicated_window: None,
                    focus_preserved: Some(true),
                    route: Some("none".to_string()),
                    after_observation: None,
                    telemetry,
                    detail: Some(format!(
                        "no verified Dock, running, or installed app matched `{cleaned_query}`"
                    )),
                },
                false,
            ));
        }

        // Strict No-Foreground Contract: NEVER use Dock AXPress (which activates/foregrounds)
        // in `background` mode; route through `NSWorkspaceOpenConfiguration(activates=NO)`.
        let use_dock =
            if mode == ExecutionMode::Background || valid_url.is_some() || want_new_window {
                false
            } else {
                match params.via_dock {
                    Some(true) => matched_dock.is_some(),
                    Some(false) => false,
                    None => matched_dock.is_some(),
                }
            };

        let mut launched_via = if mode == ExecutionMode::Background {
            if want_new_window {
                "background_new_window".to_string()
            } else if valid_url.is_some() {
                "background_open_url".to_string()
            } else {
                "background_launch".to_string()
            }
        } else if valid_url.is_some() {
            "open_url".to_string()
        } else if use_dock {
            "dock_ax".to_string()
        } else {
            "open_app".to_string()
        };

        if mode != ExecutionMode::Background {
            if let Some((ref dock_win, ref item)) = matched_dock
                && use_dock
            {
                self.emit_overlay_window_frame(
                    &dock_win.app_name,
                    &dock_win.title,
                    dock_win.window_id,
                    dock_win.bounds,
                    mode.as_str(),
                );
                if let Some(rect) = item.bounds {
                    let (cx, cy) = rect.center();
                    self.emit_overlay_target_highlight(
                        dock_win.window_id,
                        rect,
                        &item.name,
                        "AXDockItem",
                    );
                    self.emit_overlay_pointer_move(
                        Some(dock_win.window_id),
                        cx,
                        cy,
                        Some(&item.name),
                        if mode == ExecutionMode::Preview {
                            "preview"
                        } else {
                            "launch"
                        },
                    );
                }
            }

            self.emit_overlay_hud_status(
                Some(&run_id),
                if mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    "running"
                },
                &format!("launch {resolved_name}"),
                observe_ms,
                Some("local"),
            );
        }

        let mut pid = matched_discovered.as_ref().and_then(|a| a.pid);
        let bundle_id = matched_discovered
            .as_ref()
            .and_then(|a| a.bundle_id.clone());
        let mut window_id: Option<u32> = None;
        let mut resolved_window: Option<WindowInfo> = None;
        let mut dedicated_window: Option<bool> = None;
        let mut focus_preserved: Option<bool> = None;
        let route: Option<String>;
        let mut first_input_ms = None;
        let mut dispatch_ms = 0u64;
        let mut status: String;
        let mut detail: Option<String>;

        if mode == ExecutionMode::Preview {
            status = "preview".to_string();
            route = Some("preview".to_string());
            focus_preserved = Some(true);
            detail = if let Some(ref u) = valid_url {
                let target_desc = app_path.as_deref().unwrap_or(&resolved_name);
                Some(format!(
                    "preview: would open URL \"{u}\" in \"{target_desc}\" via /usr/bin/open -a"
                ))
            } else if use_dock {
                let coord_note = dock_bounds
                    .map(|b| {
                        let (cx, cy) = b.center();
                        format!(" at ({cx:.0},{cy:.0})")
                    })
                    .unwrap_or_default();
                Some(format!(
                    "preview: would press Dock item \"{resolved_name}\"{coord_note} via AXPress"
                ))
            } else {
                let target_desc = app_path.as_deref().unwrap_or(&resolved_name);
                Some(format!("preview: would launch \"{target_desc}\" via open"))
            };
        } else if mode == ExecutionMode::Background {
            // Strict No-Foreground Background Launch via NSWorkspaceOpenConfiguration(activates=NO)
            // + FocusRestoreGuard (NEVER `/usr/bin/open -a`, NEVER Dock AXPress).
            route = Some("background_launch".to_string());
            let win_sel_before = TargetSelector {
                app: Some(resolved_name.clone()),
                ..TargetSelector::default()
            };
            let before_window_ids: std::collections::HashSet<u32> = if want_new_window {
                self.driver
                    .list_windows(&win_sel_before)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|w| w.window_id)
                    .collect()
            } else {
                std::collections::HashSet::new()
            };

            let disp_t0 = Instant::now();
            let open_target = app_path.clone().unwrap_or_else(|| resolved_name.clone());
            // Discovery may have yielded while the user switched applications.
            if launch_focus.preserved(&*self.driver).await != Some(true) {
                return Err(PlatformError::ActionFailed(format!(
                    "background_unavailable: {}",
                    launch_focus.reason()
                )));
            }
            let bg_attempt = self
                .driver
                .launch_app_background(
                    &open_target,
                    bundle_id.as_deref(),
                    valid_url.as_deref(),
                    want_new_window,
                )
                .await;
            dispatch_ms = disp_t0.elapsed().as_millis() as u64;
            first_input_ms = Some(total_t0.elapsed().as_millis() as u64);

            match bg_attempt {
                Ok(bg_out) => {
                    self.invalidate_all_ocr_cache().await;
                    status = "ok".to_string();
                    detail = Some(bg_out.detail);
                    if bg_out.pid.is_some() {
                        pid = bg_out.pid;
                    }
                    focus_preserved = Some(bg_out.focus_preserved);

                    let is_mock = self.driver.permissions().await.platform == "mock-macos";
                    let poll_start = Instant::now();
                    let poll_budget = if is_mock {
                        Duration::from_millis(1)
                    } else if want_new_window {
                        Duration::from_millis(1_200)
                    } else if valid_url.is_some() {
                        Duration::from_millis(600)
                    } else {
                        Duration::from_millis(400)
                    };
                    let win_sel = TargetSelector {
                        app: Some(resolved_name.clone()),
                        pid: if direct_bundle { bg_out.pid } else { None },
                        ..TargetSelector::default()
                    };
                    loop {
                        if let Ok(wins) = self.driver.list_windows(&win_sel).await {
                            if direct_bundle && want_new_window {
                                let mut fresh = wins.iter().filter(|w| {
                                    Some(w.pid) == bg_out.pid
                                        && w.pid > 0
                                        && w.window_id != 0
                                        && !w.is_popup
                                        && w.is_on_screen
                                        && !w.is_focused
                                        && !before_window_ids.contains(&w.window_id)
                                });
                                if let Some(w) = fresh.next()
                                    && fresh.next().is_none()
                                {
                                    window_id = Some(w.window_id);
                                    resolved_window = Some(w.clone());
                                    dedicated_window = Some(true);
                                    break;
                                }
                            } else if want_new_window {
                                if let Some(new_w) = wins
                                    .iter()
                                    .find(|w| {
                                        !before_window_ids.contains(&w.window_id) && !w.is_popup
                                    })
                                    .or_else(|| {
                                        wins.iter()
                                            .find(|w| !before_window_ids.contains(&w.window_id))
                                    })
                                    .cloned()
                                {
                                    pid = Some(new_w.pid);
                                    window_id = Some(new_w.window_id);
                                    resolved_window = Some(new_w);
                                    dedicated_window = Some(true);
                                    break;
                                }
                            } else if let Some((best_w, _)) = select_best_window(&wins, &win_sel) {
                                pid = Some(best_w.pid);
                                window_id = Some(best_w.window_id);
                                resolved_window = Some(best_w);
                                if is_mock
                                    || valid_url.is_none()
                                    || poll_start.elapsed() >= Duration::from_millis(160)
                                {
                                    break;
                                }
                            }
                        }
                        if cancel.is_cancelled() || poll_start.elapsed() >= poll_budget {
                            if want_new_window && resolved_window.is_none() {
                                dedicated_window = Some(false);
                                if direct_bundle {
                                    status = "background_unavailable".into();
                                    detail = Some(
                                        "No unique new background window for launched process"
                                            .into(),
                                    );
                                    break;
                                }
                                if let Ok(wins) = self.driver.list_windows(&win_sel).await
                                    && let Some((best_w, _)) = select_best_window(&wins, &win_sel)
                                {
                                    pid = Some(best_w.pid);
                                    window_id = Some(best_w.window_id);
                                    resolved_window = Some(best_w);
                                }
                            }
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(40)).await;
                    }
                }
                Err(err) => {
                    status = "error".to_string();
                    detail = Some(err.to_string());
                    // A failed native launch supplied no preservation proof.
                    focus_preserved = Some(false);
                }
            }
        } else {
            route = Some("foreground_hid".to_string());
            let disp_t0 = Instant::now();
            let open_target = app_path.clone().unwrap_or_else(|| resolved_name.clone());

            let launch_attempt: Result<String, PlatformError> = if let Some(ref u) = valid_url {
                self.driver.launch_app_with_url(&open_target, u).await
            } else if let Some((ref dock_win, ref item)) = matched_dock
                && use_dock
            {
                if let Some(rect) = item.bounds {
                    let (cx, cy) = rect.center();
                    self.emit_overlay_click_ripple(Some(dock_win.window_id), cx, cy, "left");
                }
                match self.driver.ax_press(dock_win, &item.path).await {
                    Ok(()) => Ok(format!("pressed Dock item \"{}\"", item.name)),
                    Err(ax_err) => {
                        launched_via = "open_app".to_string();
                        self.driver
                            .launch_app_by_open(&open_target)
                            .await
                            .map(|msg| format!("{msg} (fallback after Dock AXPress: {ax_err})"))
                    }
                }
            } else {
                self.driver.launch_app_by_open(&open_target).await
            };

            dispatch_ms = disp_t0.elapsed().as_millis() as u64;
            first_input_ms = Some(total_t0.elapsed().as_millis() as u64);

            match launch_attempt {
                Ok(msg) => {
                    self.invalidate_all_ocr_cache().await;
                    status = "ok".to_string();
                    detail = Some(msg);

                    // Wait concisely for target window presence/focus (40ms poll: up to ~350ms when
                    // no URL and already running, ~600ms when opening a URL so the tab stabilizes,
                    // extending up to 2000ms only if cold-starting and no window has appeared yet).
                    let is_mock = self.driver.permissions().await.platform == "mock-macos";
                    let poll_start = Instant::now();
                    let soft_budget = if is_mock {
                        Duration::from_millis(1)
                    } else if valid_url.is_some() {
                        Duration::from_millis(600)
                    } else {
                        Duration::from_millis(350)
                    };
                    let cold_start_max = if is_mock {
                        Duration::from_millis(1)
                    } else {
                        Duration::from_millis(2_000)
                    };
                    if !is_mock && valid_url.is_some() {
                        tokio::time::sleep(Duration::from_millis(120)).await;
                    }
                    let win_sel = TargetSelector {
                        app: Some(resolved_name.clone()),
                        ..TargetSelector::default()
                    };
                    loop {
                        if let Ok(wins) = self.driver.list_windows(&win_sel).await
                            && let Some((best_w, _)) = select_best_window(&wins, &win_sel)
                        {
                            pid = Some(best_w.pid);
                            window_id = Some(best_w.window_id);
                            let focused = best_w.is_focused;
                            resolved_window = Some(best_w);
                            if is_mock || focused || poll_start.elapsed() >= soft_budget {
                                break;
                            }
                        }
                        if pid.is_none()
                            && let Ok(running) = self.driver.list_apps(Some(&resolved_name)).await
                            && let Some(a) = running.first()
                        {
                            pid = Some(a.pid);
                        }
                        let elapsed = poll_start.elapsed();
                        let reached_limit = if resolved_window.is_some() {
                            elapsed >= soft_budget
                        } else {
                            elapsed >= cold_start_max
                        };
                        if cancel.is_cancelled() || reached_limit {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(40)).await;
                    }
                }
                Err(err) => {
                    status = "error".to_string();
                    detail = Some(err.to_string());
                }
            }
        }

        if mode == ExecutionMode::Background
            && (launch_focus.preserved(&*self.driver).await != Some(true)
                || (status != "error" && focus_preserved == Some(false)))
        {
            focus_preserved = Some(false);
            status = "yielded_to_human".into();
            detail = Some(if launch_focus.observed_change() {
                launch_focus.reason().into()
            } else {
                "native_focus_unconfirmed".into()
            });
        }
        let want_observe_after = should_observe_after(mode, params.observe_after)
            && (!is_nested || params.observe_after == Some(true));
        let mut after_observation = None;
        if want_observe_after && matches!(status.as_str(), "ok" | "preview") {
            let obs_sel = TargetSelector {
                app: Some(resolved_name.clone()),
                pid,
                window_id,
                ..TargetSelector::default()
            };
            if let Some((summary, live_win, _)) = self
                .build_after_observation(
                    &norm_session,
                    &obs_sel,
                    None,
                    params.observe_query.as_deref(),
                    params.observe_max_nodes,
                    params.observe_diff,
                )
                .await
            {
                pid = Some(live_win.pid);
                window_id = Some(live_win.window_id);
                resolved_window = Some(live_win);
                after_observation = Some(summary);
            }
            // Readback can yield. A late loss of focus must invalidate the
            // candidate frame, even if the original window has returned.
            if mode == ExecutionMode::Background
                && launch_focus.preserved(&*self.driver).await != Some(true)
            {
                focus_preserved = Some(false);
                status = "yielded_to_human".into();
                detail = Some(launch_focus.reason().into());
                // build_after_observation cached this frame before the final
                // focus check. Do not let a later "since: latest" reuse it.
                if after_observation.is_some()
                    && let Some(window) = &resolved_window
                {
                    self.frame_cache.write().await.invalidate_window(
                        &norm_session,
                        window.pid,
                        window.window_id,
                    );
                }
                after_observation = None;
            }
        }

        let step = StepOutcome {
            index: 0,
            verb: "launch".to_string(),
            target: resolved_name.clone(),
            status: status.clone(),
            detail: detail.clone(),
            elapsed_ms: dispatch_ms,
            route: route.clone(),
            background_unavailable: None,
            hint: None,
        };
        if !is_nested {
            self.emit_step(&run_id, &step);
        }

        let telemetry = RunTelemetry {
            observe_ms,
            first_token_ms: None,
            first_input_ms,
            dispatch_ms,
            total_ms: total_t0.elapsed().as_millis() as u64,
            steps_dispatched: usize::from(status == "ok"),
            reads: 1,
            planner_rounds: 0,
            vision_upgrades: 0,
            local_fast_path: true,
            ..Default::default()
        };

        if !is_nested {
            let record = RunRecord {
                run_id: run_id.clone(),
                op: "launch".to_string(),
                mode,
                goal: format!("launch {resolved_name}"),
                app: Some(resolved_name.clone()),
                status: status.clone(),
                reason: (!matches!(status.as_str(), "ok" | "preview"))
                    .then(|| detail.clone())
                    .flatten(),
                started_at_ms,
                finished_at_ms: now_ms(),
                telemetry: telemetry.clone(),
                steps: vec![step],
            };
            self.finish_active_run(record).await;
            if mode != ExecutionMode::Background {
                self.emit_overlay_hud_status(
                    Some(&run_id),
                    if matches!(status.as_str(), "ok" | "preview") {
                        "done"
                    } else {
                        "error"
                    },
                    detail.as_deref().unwrap_or(&status),
                    telemetry.total_ms,
                    Some("local"),
                );
                self.emit_overlay_clear("launch_finished");
            }
        }

        Ok((
            LaunchResult {
                run_id,
                session: Some(norm_session),
                status,
                mode,
                app: requested,
                resolved_name,
                launched_via,
                url: valid_url,
                app_path,
                dock_bounds,
                pid,
                window_id,
                window: resolved_window,
                dedicated_window,
                focus_preserved,
                route,
                after_observation,
                telemetry,
                detail,
            },
            matched_candidate,
        ))
    }

    pub(super) async fn recheck_locked(
        &self,
        sel: &TargetSelector,
        opts: &ObserveOptions,
        prior: &Snapshot,
    ) -> Result<Snapshot, PlatformError> {
        let fresh = self.driver.observe_tree(sel, opts.clone()).await?;
        let current = Snapshot::from_raw(&fresh, None);
        if Binding::of(&current) != Binding::of(prior) || current.frame != prior.frame {
            return Err(PlatformError::ActionFailed(
                "target changed while waiting for window".into(),
            ));
        }
        Ok(current)
    }
    // A filtered AX walk can see past the unfiltered web cap. Re-read that
    // exact view only if the budget omitted the path, never on a conflicting
    // live identity. Do not use the new view's ordinal to choose a target.
    async fn omitted_button(
        &self,
        session: &str,
        cmd: &DslCommand,
        snap: &Snapshot,
        selector: &TargetSelector,
        reads: &mut usize,
    ) -> Option<IndexedElement> {
        if !snap.truncated
            || snap.has_modal_dialog
            || snap.window.is_popup
            || snap.window.window_id == 0
        {
            return None;
        }
        let (old, query, frame_id, content_id) = {
            let cache = self.frame_cache.read().await;
            let (frame, query) =
                cache.latest_filtered(session, snap.app.pid, snap.window.window_id)?;
            let node = match cmd {
                DslCommand::ClickFrameNode {
                    frame_id,
                    node_id,
                    kind: ClickSpec::Single,
                } if frame.frame_id == *frame_id => frame.find_node(*node_id)?,
                // A read-only literal miss may use the same identity proof as a
                // bound click. A cached label by itself is never a search result.
                DslCommand::Find { query: term } if query.split('|').any(|q| q.trim() == term) => {
                    if indexed_matches(snap, term).next().is_some() {
                        return None;
                    }
                    frame
                        .nodes
                        .iter()
                        .find(|n| n.role == "AXButton" && n.label == *term)?
                }
                _ => return None,
            };
            if frame.session != session
                || frame.url != snap.url
                || frame.window_title != snap.window.title
                || frame.window_bounds != snap.window.bounds
                || frame.app_name != snap.app.name
                || node.is_ocr
                || node.role != "AXButton"
                || node.label.is_empty()
                || node.secure
                || !node.enabled
                || !node.actions.iter().any(|a| a == "AXPress")
                || !super::page::within(node.bounds?, snap.window.bounds)
                || snap
                    .elements
                    .iter()
                    .any(|e| e.path == node.path || (e.role == node.role && e.label == node.label))
                || frame
                    .nodes
                    .iter()
                    .filter(|n| n.role == node.role && n.label == node.label)
                    .count()
                    != 1
            {
                return None;
            }
            (
                node.clone(),
                query.to_string(),
                frame.frame_id.clone(),
                cache.content_id(frame).to_owned(),
            )
        };
        // Include modal roles in the walk even if they do not match the filter.
        let opts = ObserveOptions {
            query: Some(format!("{query}|dialog|popover|menu")),
            max_nodes: 160,
            max_depth: 18,
            include_menus: false,
        };
        *reads += 1;
        let raw = self.driver.observe_tree(selector, opts).await.ok()?;
        let live = Snapshot::from_raw(&raw, Some(&query));
        if live.truncated
            || live.has_modal_dialog
            || live.window.is_popup
            || live.frame != content_id
            || Binding::of(&live) != Binding::of(snap)
            || live.window.bounds != snap.window.bounds
            || live.window.title != snap.window.title
            || live.app.name != snap.app.name
        {
            return None;
        }
        let (el, _, _) = self
            .resolve_frame_or_mark_handle(session, &live, Some(&frame_id), old.index)
            .await
            .ok()?;
        let el = el?;
        (el.path == old.path
            && el.role == old.role
            && el.label == old.label
            && el.enabled
            && !el.secure
            && el.actions == old.actions
            && el.value == old.value
            && el.bounds == old.bounds
            && live
                .elements
                .iter()
                .filter(|n| n.role == old.role && n.label == old.label)
                .count()
                == 1)
            .then_some(el)
    }

    #[allow(clippy::too_many_arguments)]
    async fn press_shared_button(
        &self,
        session: &str,
        id: &str,
        index: usize,
        snap: &Snapshot,
        el: Option<&IndexedElement>,
        focus: Option<&super::focus::FocusWatch>,
        recovered: bool,
        cancel: &CancellationToken,
    ) -> Result<(), PlatformError> {
        let denied = || PlatformError::ActionFailed("background frame or focus changed".into());
        let el = el.ok_or_else(denied)?;
        let focus = focus.ok_or_else(denied)?;
        if (!recovered
            && (snap.truncated
                || snap
                    .elements
                    .iter()
                    .filter(|n| n.role == el.role && n.label == el.label)
                    .count()
                    != 1))
            || focus.owns_target(snap.app.pid, snap.window.window_id)
            || focus.preserved(&*self.driver).await != Some(true)
        {
            return Err(denied());
        }
        // Never hold the cache lock over platform I/O. A replacement or
        // eviction revokes this weak reference even on a blocked AX thread.
        let lease = self
            .frame_cache
            .read()
            .await
            .claimed_button(session, id, index, snap, el)
            .ok_or_else(denied)?;
        self.driver
            .press_frame_button(
                &snap.window,
                el,
                focus.protected_window(lease, cancel).ok_or_else(denied)?,
            )
            .await
    }

    pub async fn act(&self, params: ActParams) -> Result<ActResult, PlatformError> {
        let total_t0 = Instant::now();
        let started_at_ms = now_ms();
        let cfg_snapshot = self.config.read().await.clone();
        let mode = params.mode.unwrap_or(cfg_snapshot.safety.default_mode);
        let focus = super::focus::FocusWatch::for_input(&self.driver, mode).await?;
        let norm_session = normalize_session_id(params.session.as_deref());

        let mut parsed_cmds = Vec::new();
        for raw_line in &params.plan {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("```") {
                continue;
            }
            let cmd = parse_dsl_line(trimmed).map_err(|e| {
                PlatformError::ActionFailed(format!("invalid DSL `{trimmed}`: {e}"))
            })?;
            parsed_cmds.push(cmd);
        }
        if parsed_cmds.is_empty() {
            return Err(PlatformError::ActionFailed(
                "`plan` must contain at least one valid DSL command".to_string(),
            ));
        }

        let run_id = format!("run_{}", &uuid::Uuid::new_v4().to_string()[..8]);
        let (cancel, _lease) = self
            .begin_lane_run(
                ActiveRunSummary {
                    run_id: run_id.clone(),
                    op: "act".to_string(),
                    mode,
                    goal: format!("act ({} command(s))", parsed_cmds.len()),
                    started_at_ms,
                },
                &norm_session,
                params.selector.app.clone(),
                params.selector.pid,
                params.selector.window_id,
            )
            .await;

        // Pure launch/open_url-only plan with no target selector doesn't need an existing window!
        let all_launch_like = parsed_cmds.iter().all(|c| {
            matches!(
                c,
                DslCommand::Launch { .. } | DslCommand::OpenUrl { .. } | DslCommand::Done { .. }
            )
        });
        let selector_empty = params.selector.app.is_none()
            && params.selector.pid.is_none()
            && params.selector.bundle_id.is_none()
            && params.selector.window.is_none()
            && params.selector.window_id.is_none();

        if all_launch_like && selector_empty {
            let _ = self.events_tx.send(EngineEvent::RunStarted {
                run_id: run_id.clone(),
                op: "act".to_string(),
                mode,
                goal: "act launch".to_string(),
                app: None,
                at_ms: started_at_ms,
            });
            let mut steps_out = Vec::new();
            let mut final_status = if mode == ExecutionMode::Preview {
                "preview"
            } else {
                "ok"
            }
            .to_string();
            let mut final_reason = None;
            let mut last_selector: Option<TargetSelector> = None;
            let mut last_window: Option<WindowInfo> = None;
            let mut last_focus_preserved: Option<bool> = None;
            let mut last_route: Option<String> = None;
            for (idx, cmd) in parsed_cmds.iter().enumerate() {
                if cancel.is_cancelled() {
                    final_status = "aborted".into();
                    break;
                }
                if focus.preserved(&*self.driver).await == Some(false) {
                    last_focus_preserved = Some(false);
                    final_status = "yielded_to_human".into();
                    break;
                }
                let (verb_name, launch_params) = match cmd {
                    DslCommand::Launch { app } => (
                        "launch",
                        LaunchParams {
                            app: app.clone(),
                            url: None,
                            session: Some(norm_session.clone()),
                            mode: Some(mode),
                            via_dock: None,
                            observe_after: Some(false),
                            ..LaunchParams::default()
                        },
                    ),
                    DslCommand::OpenUrl { app, url } => {
                        let target_app = app
                            .clone()
                            .or_else(|| last_selector.as_ref().and_then(|s| s.app.clone()))
                            .unwrap_or_else(|| "Google Chrome".to_string());
                        (
                            "open_url",
                            LaunchParams {
                                app: target_app,
                                url: Some(url.clone()),
                                session: Some(norm_session.clone()),
                                mode: Some(mode),
                                via_dock: Some(false),
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                        )
                    }
                    _ => continue,
                };
                match self
                    .launch_nested(launch_params, &run_id, cancel.clone())
                    .await
                {
                    Ok(lres) => {
                        let bad = !matches!(lres.status.as_str(), "ok" | "preview");
                        let st = lres.status.clone();
                        let dt = lres.detail.clone();
                        if lres.focus_preserved.is_some() {
                            last_focus_preserved = lres.focus_preserved;
                        }
                        if lres.route.is_some() {
                            last_route = lres.route.clone();
                        }
                        last_selector = Some(TargetSelector {
                            app: Some(lres.resolved_name.clone()),
                            pid: lres.pid,
                            window_id: lres.window_id,
                            ..TargetSelector::default()
                        });
                        if lres.window.is_some() {
                            last_window = lres.window.clone();
                        }
                        let step = StepOutcome {
                            index: idx,
                            verb: verb_name.to_string(),
                            target: lres
                                .url
                                .as_deref()
                                .map(|u| format!("{} -> {u}", lres.resolved_name))
                                .unwrap_or(lres.resolved_name),
                            status: st.clone(),
                            detail: dt.clone(),
                            elapsed_ms: lres.telemetry.total_ms,
                            route: lres.route,
                            background_unavailable: None,
                            hint: None,
                        };
                        self.emit_step(&run_id, &step);
                        steps_out.push(step);
                        if bad {
                            final_status = st;
                            final_reason = dt;
                            break;
                        }
                    }
                    Err(e) => {
                        final_status = "error".to_string();
                        final_reason = Some(e.to_string());
                        break;
                    }
                }
            }
            let want_observe_after = should_observe_after(mode, params.observe_after);
            let mut after_observation = None;
            let mut final_frame = String::new();
            if want_observe_after
                && matches!(final_status.as_str(), "ok" | "preview")
                && let Some(ref sel) = last_selector
                && let Some((summary, live_win, _)) = self
                    .build_after_observation(
                        &norm_session,
                        sel,
                        None,
                        params.observe_query.as_deref(),
                        params.observe_max_nodes,
                        params.observe_diff,
                    )
                    .await
            {
                final_frame = summary.frame.clone();
                last_window = Some(live_win);
                after_observation = Some(summary);
            }
            let total_ms = total_t0.elapsed().as_millis() as u64;
            let telemetry = RunTelemetry {
                observe_ms: after_observation.as_ref().map_or(0, |a| a.observe_ms),
                first_token_ms: None,
                first_input_ms: Some(total_ms),
                dispatch_ms: total_ms,
                total_ms,
                steps_dispatched: steps_out.iter().filter(|s| s.status == "ok").count(),
                reads: 1 + usize::from(after_observation.is_some()),
                planner_rounds: 0,
                vision_upgrades: 0,
                local_fast_path: true,
                ..Default::default()
            };
            self.finish_active_run(RunRecord {
                run_id: run_id.clone(),
                op: "act".to_string(),
                mode,
                goal: "act launch".to_string(),
                app: last_selector.as_ref().and_then(|s| s.app.clone()),
                status: final_status.clone(),
                reason: final_reason.clone(),
                started_at_ms,
                finished_at_ms: now_ms(),
                telemetry: telemetry.clone(),
                steps: steps_out.clone(),
            })
            .await;
            return Ok(ActResult {
                verification: Some(ActionVerification {
                    action_dispatched: mode != ExecutionMode::Preview
                        && steps_out.iter().any(|s| s.status == "ok"),
                    readback_available: after_observation.is_some(),
                    ui_changed: None,
                    goal_verified: None,
                }),
                run_id,
                session: Some(norm_session),
                status: final_status,
                mode,
                frame: final_frame,
                steps: steps_out,
                telemetry,
                post_action_delta: None,
                window: last_window,
                after_observation,
                focus_preserved: last_focus_preserved.or(Some(true)),
                route: last_route,
                background_unavailable: None,
                hint: None,
                reason: final_reason,
            });
        }

        let mut current_selector = if selector_empty {
            match parsed_cmds.first() {
                Some(DslCommand::Launch { app }) => TargetSelector {
                    app: Some(app.clone()),
                    ..TargetSelector::default()
                },
                Some(DslCommand::OpenUrl { app, .. }) => TargetSelector {
                    app: Some(app.clone().unwrap_or_else(|| "Google Chrome".to_string())),
                    ..TargetSelector::default()
                },
                _ => self.resolve_frontmost_app_selector().await?,
            }
        } else {
            params.selector.clone()
        };

        let obs_t0 = Instant::now();
        let obs_opts = ObserveOptions {
            max_nodes: cfg_snapshot.default_max_nodes,
            max_depth: 18,
            include_menus: params.include_menus
                || parsed_cmds
                    .iter()
                    .any(|c| matches!(c, DslCommand::Menu { .. })),
            query: None,
        };
        let starts_with_launch_like = matches!(
            parsed_cmds.first(),
            Some(DslCommand::Launch { .. } | DslCommand::OpenUrl { .. })
        );
        let (mut snap, mut reads) = match self
            .driver
            .observe_tree(&current_selector, obs_opts.clone())
            .await
        {
            Ok(raw0) => (Snapshot::from_raw(&raw0, None), 1usize),
            Err(_err) if starts_with_launch_like => {
                let target_app = current_selector
                    .app
                    .clone()
                    .unwrap_or_else(|| "Google Chrome".to_string());
                let placeholder = Snapshot {
                    frame: String::new(),
                    app: crate::platform::AppInfo {
                        pid: 0,
                        name: target_app.clone(),
                        bundle_id: None,
                        is_active: false,
                    },
                    window: WindowInfo {
                        app_name: target_app.clone(),
                        title: target_app,
                        ..WindowInfo::default()
                    },
                    elements: Vec::new(),
                    compact_text: String::new(),
                    node_count: 0,
                    interactive_count: 0,
                    truncated: false,
                    has_modal_dialog: false,
                    tables: Vec::new(),
                    scroll_info: None,
                    menus: Vec::new(),
                    other_windows_count: None,
                    url: None,
                };
                (placeholder, 0usize)
            }
            Err(err) => return Err(err),
        };
        let observe_ms = obs_t0.elapsed().as_millis() as u64;

        self.lanes
            .update_lane(
                &run_id,
                Some(snap.app.name.clone()),
                (snap.app.pid > 0).then_some(snap.app.pid),
                (snap.window.window_id > 0).then_some(snap.window.window_id),
                Some(format!(
                    "act {} ({} step(s))",
                    snap.app.name,
                    parsed_cmds.len()
                )),
            )
            .await;

        // Per-window concurrency lock for `background` lanes (true parallel execution across
        // distinct windows, serialized on the exact same `(pid, window_id)`), and dedicated
        // foreground lock for `drive` mode (never blocking background lanes on other windows).
        let _fg_lock = if mode == ExecutionMode::Drive {
            Some(self.lanes.acquire_foreground_lock().await)
        } else {
            None
        };
        let _window_lock = if mode == ExecutionMode::Background && snap.window.window_id > 0 {
            Some(
                self.lanes
                    .acquire_window_lock(snap.app.pid, snap.window.window_id)
                    .await,
            )
        } else {
            None
        };

        if _window_lock.is_some() {
            current_selector.pid = Some(snap.app.pid);
            current_selector.window_id = Some(snap.window.window_id);
            snap = self
                .recheck_locked(&current_selector, &obs_opts, &snap)
                .await?;
            reads += 1;
        }
        let _ = self.events_tx.send(EngineEvent::RunStarted {
            run_id: run_id.clone(),
            op: "act".to_string(),
            mode,
            goal: format!("act ({} command(s))", parsed_cmds.len()),
            app: Some(snap.app.name.clone()),
            at_ms: started_at_ms,
        });
        if mode != ExecutionMode::Background {
            if snap.window.window_id > 0 {
                self.emit_overlay_window_frame(
                    &snap.app.name,
                    &snap.window.title,
                    snap.window.window_id,
                    snap.window.bounds,
                    mode.as_str(),
                );
            }
            self.emit_overlay_hud_status(
                Some(&run_id),
                if mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    "running"
                },
                &format!("act {} ({} step(s))", snap.app.name, parsed_cmds.len()),
                observe_ms,
                Some("local"),
            );
        }

        let mut takeover = HumanTakeoverGuard::new();
        let mut watch = if snap.app.pid > 0 {
            self.driver.subscribe_ui_changes(snap.app.pid).await.ok()
        } else {
            None
        };
        let mut steps_out = Vec::new();
        let mut first_input_ms = None;
        let mut dispatch_ms = 0u64;
        let mut final_status = if mode == ExecutionMode::Preview {
            "preview"
        } else {
            "ok"
        }
        .to_string();
        let mut final_reason = None;

        // Capture lightweight pre-action baseline for automatic `postActionDelta` (skipped in preview mode).
        let plan_has_mutation = parsed_cmds.iter().any(DslCommand::mutates_ui);
        let title_before = snap.window.title.clone();
        let had_modal_before = snap.has_modal_dialog;
        let pre_action_sig: Option<TileFrameSignature> = if !ax_only()
            && mode != ExecutionMode::Preview
            && plan_has_mutation
            && snap.window.window_id > 0
        {
            match tokio::time::timeout(
                Duration::from_millis(500),
                self.driver.capture_window_png(&snap.window),
            )
            .await
            {
                Ok(Ok(png)) => analyze_captured_png(png, None).ok().map(|c| c.signature),
                _ => None,
            }
        } else {
            None
        };
        let mut any_mutated = false;

        let next_cmd_needs_ax_refresh = |cmd: &DslCommand| -> bool {
            matches!(
                cmd,
                DslCommand::Fill { .. }
                    | DslCommand::Set { .. }
                    | DslCommand::Check { .. }
                    | DslCommand::Uncheck { .. }
                    | DslCommand::Invoke { .. }
                    | DslCommand::Menu { .. }
                    | DslCommand::MoveTarget { .. }
                    | DslCommand::TypeTarget { .. }
                    | DslCommand::ReplaceLines { .. }
                    | DslCommand::Focus { target: Some(_) }
                    | DslCommand::Find { .. }
                    | DslCommand::Expect { .. }
                    | DslCommand::ClickMark { .. }
                    | DslCommand::ClickFrameNode { .. }
                    | DslCommand::MoveMark { .. }
                    | DslCommand::MoveFrameNode { .. }
            )
        };

        for (idx, cmd) in parsed_cmds.iter().enumerate() {
            let recovered =
                if mode == ExecutionMode::Background && parsed_cmds.len() == 1 && snap.truncated {
                    self.omitted_button(&norm_session, cmd, &snap, &current_selector, &mut reads)
                        .await
                } else {
                    None
                };
            if focus.preserved(&*self.driver).await == Some(false) {
                final_status = "yielded_to_human".into();
                break;
            }
            if matches!(cmd, DslCommand::Done { .. }) {
                break;
            }
            if cancel.is_cancelled() {
                final_status = "aborted".to_string();
                final_reason = Some("aborted by emergency stop".to_string());
                break;
            }
            if let Some(msg) = takeover
                .check_or_prime_for_mode(mode, &*self.driver, &cfg_snapshot.safety)
                .await
            {
                final_status = "yielded_to_human".to_string();
                final_reason = Some(msg);
                break;
            }

            let step_t0 = Instant::now();
            let outcome = match cmd {
                DslCommand::Launch { app } => {
                    match self
                        .launch_nested(
                            LaunchParams {
                                app: app.clone(),
                                url: None,
                                session: Some(norm_session.clone()),
                                mode: Some(mode),
                                via_dock: None,
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            &run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(lres) => {
                            let ok_like = matches!(lres.status.as_str(), "ok" | "preview");
                            if ok_like {
                                current_selector = TargetSelector {
                                    app: Some(lres.resolved_name.clone()),
                                    pid: lres.pid,
                                    window_id: lres.window_id,
                                    ..TargetSelector::default()
                                };
                                if mode != ExecutionMode::Preview {
                                    any_mutated = true;
                                    if let Ok(rn) = self
                                        .driver
                                        .observe_tree(&current_selector, obs_opts.clone())
                                        .await
                                    {
                                        snap = Snapshot::from_raw(&rn, None);
                                        reads += 1;
                                        watch = self
                                            .driver
                                            .subscribe_ui_changes(snap.app.pid)
                                            .await
                                            .ok();
                                        if mode != ExecutionMode::Background {
                                            self.emit_overlay_window_frame(
                                                &snap.app.name,
                                                &snap.window.title,
                                                snap.window.window_id,
                                                snap.window.bounds,
                                                mode.as_str(),
                                            );
                                        }
                                    }
                                }
                            }
                            StepOutcome {
                                index: idx,
                                verb: "launch".to_string(),
                                target: lres.resolved_name,
                                status: lres.status,
                                detail: lres.detail,
                                elapsed_ms: step_t0.elapsed().as_millis() as u64,
                                route: lres.route,
                                background_unavailable: None,
                                hint: None,
                            }
                        }
                        Err(e) => StepOutcome {
                            index: idx,
                            verb: "launch".to_string(),
                            target: app.clone(),
                            status: "error".to_string(),
                            detail: Some(e.to_string()),
                            elapsed_ms: step_t0.elapsed().as_millis() as u64,
                            route: None,
                            background_unavailable: None,
                            hint: None,
                        },
                    }
                }
                DslCommand::OpenUrl { app, url } => {
                    let target_app = app
                        .clone()
                        .or_else(|| current_selector.app.clone())
                        .or_else(|| {
                            let n = snap.app.name.trim();
                            if n.is_empty() || VirtualSurface::from_app_str(n).is_some() {
                                None
                            } else {
                                Some(n.to_string())
                            }
                        })
                        .unwrap_or_else(|| "Google Chrome".to_string());
                    match self
                        .launch_nested(
                            LaunchParams {
                                app: target_app.clone(),
                                url: Some(url.clone()),
                                session: Some(norm_session.clone()),
                                mode: Some(mode),
                                via_dock: Some(false),
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            &run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(lres) => {
                            let ok_like = matches!(lres.status.as_str(), "ok" | "preview");
                            if ok_like {
                                current_selector = TargetSelector {
                                    app: Some(lres.resolved_name.clone()),
                                    pid: lres.pid,
                                    window_id: lres.window_id,
                                    ..TargetSelector::default()
                                };
                                if mode != ExecutionMode::Preview {
                                    any_mutated = true;
                                    if let Ok(rn) = self
                                        .driver
                                        .observe_tree(&current_selector, obs_opts.clone())
                                        .await
                                    {
                                        snap = Snapshot::from_raw(&rn, None);
                                        reads += 1;
                                        watch = self
                                            .driver
                                            .subscribe_ui_changes(snap.app.pid)
                                            .await
                                            .ok();
                                        if mode != ExecutionMode::Background {
                                            self.emit_overlay_window_frame(
                                                &snap.app.name,
                                                &snap.window.title,
                                                snap.window.window_id,
                                                snap.window.bounds,
                                                mode.as_str(),
                                            );
                                        }
                                    }
                                }
                            }
                            StepOutcome {
                                index: idx,
                                verb: "open_url".to_string(),
                                target: format!("{} -> {url}", lres.resolved_name),
                                status: lres.status,
                                detail: lres.detail,
                                elapsed_ms: step_t0.elapsed().as_millis() as u64,
                                route: lres.route,
                                background_unavailable: None,
                                hint: None,
                            }
                        }
                        Err(e) => StepOutcome {
                            index: idx,
                            verb: "open_url".to_string(),
                            target: format!("{target_app} -> {url}"),
                            status: "error".to_string(),
                            detail: Some(e.to_string()),
                            elapsed_ms: step_t0.elapsed().as_millis() as u64,
                            route: None,
                            background_unavailable: None,
                            hint: None,
                        },
                    }
                }
                DslCommand::WaitFor {
                    pattern,
                    timeout_ms,
                } => {
                    if mode == ExecutionMode::Preview {
                        StepOutcome {
                            index: idx,
                            verb: "wait_for".to_string(),
                            target: pattern.clone(),
                            status: "preview".to_string(),
                            detail: Some(format!(
                                "preview: would wait up to {timeout_ms}ms for \"{pattern}\""
                            )),
                            elapsed_ms: step_t0.elapsed().as_millis() as u64,
                            route: Some("preview".to_string()),
                            background_unavailable: None,
                            hint: None,
                        }
                    } else {
                        match self
                            .execute_wait_for(
                                &norm_session,
                                &current_selector,
                                &mut snap,
                                pattern,
                                *timeout_ms,
                                &cancel,
                            )
                            .await
                        {
                            Ok((detail, poll_reads)) => {
                                reads += poll_reads;
                                StepOutcome {
                                    index: idx,
                                    verb: "wait_for".to_string(),
                                    target: pattern.clone(),
                                    status: "ok".to_string(),
                                    detail: Some(detail),
                                    elapsed_ms: step_t0.elapsed().as_millis() as u64,
                                    route: Some(if mode == ExecutionMode::Background {
                                        "background_ax".to_string()
                                    } else {
                                        "foreground_hid".to_string()
                                    }),
                                    background_unavailable: None,
                                    hint: None,
                                }
                            }
                            Err(e) => StepOutcome {
                                index: idx,
                                verb: "wait_for".to_string(),
                                target: pattern.clone(),
                                status: "error".to_string(),
                                detail: Some(e.to_string()),
                                elapsed_ms: step_t0.elapsed().as_millis() as u64,
                                route: None,
                                background_unavailable: None,
                                hint: None,
                            },
                        }
                    }
                }
                _ => {
                    self.execute_single_command_in_run_for_session(
                        &norm_session,
                        idx,
                        cmd,
                        &snap,
                        mode,
                        &cfg_snapshot.safety,
                        params.allow_risky,
                        &mut takeover,
                        &run_id,
                        &cancel,
                        recovered,
                        Some(&focus),
                    )
                    .await
                }
            };

            let step_elapsed = step_t0.elapsed().as_millis() as u64;
            if outcome.status == "ok" {
                dispatch_ms += step_elapsed;
                if first_input_ms.is_none() {
                    first_input_ms = Some(total_t0.elapsed().as_millis() as u64);
                }
            }
            self.emit_step(&run_id, &outcome);
            let bad = !matches!(outcome.status.as_str(), "ok" | "preview");
            let st = outcome.status.clone();
            let dt = outcome.detail.clone();
            steps_out.push(outcome);
            if bad {
                final_status = st;
                final_reason = dt;
                break;
            }
            if mode != ExecutionMode::Preview
                && cmd.mutates_ui()
                && !matches!(cmd, DslCommand::Launch { .. } | DslCommand::OpenUrl { .. })
            {
                any_mutated = true;
                self.invalidate_ocr_cache_for_window(snap.window.window_id)
                    .await;
                let next_needs_refresh = parsed_cmds
                    .get(idx + 1)
                    .is_some_and(next_cmd_needs_ax_refresh);
                if next_needs_refresh {
                    if let Some(w) = &watch {
                        let _ =
                            tokio::time::timeout(Duration::from_millis(25), w.notify.notified())
                                .await;
                    }
                    if let Ok(rn) = self
                        .driver
                        .observe_tree(&current_selector, obs_opts.clone())
                        .await
                    {
                        if rn.window.window_id != snap.window.window_id
                            || rn.app.pid != snap.app.pid
                        {
                            final_status = "target-changed".into();
                            break;
                        }
                        snap = Snapshot::from_raw(&rn, None);
                        reads += 1;
                    } else {
                        final_status = "observation-failed".into();
                        break;
                    }
                }
            }
        }

        // Single end-of-batch settle + unified post-action observe for `postActionDelta` and `afterObservation`.
        let want_observe_after = should_observe_after(mode, params.observe_after);
        let last_was_wait = parsed_cmds
            .iter()
            .rev()
            .find(|c| !matches!(c, DslCommand::Done { .. }))
            .is_some_and(|c| matches!(c, DslCommand::Wait { .. } | DslCommand::WaitFor { .. }));
        let is_mock = self.driver.permissions().await.platform == "mock-macos";

        let mut after_observation = None;
        let mut final_window = (snap.window.window_id > 0).then(|| snap.window.clone());

        let mut post_action_delta = if mode != ExecutionMode::Preview
            && any_mutated
            && final_status == "ok"
        {
            if !last_was_wait {
                // A mock browser also mounts its next page asynchronously.
                tokio::time::sleep(Duration::from_millis(if is_mock { 12 } else { 120 })).await;
            }
            let post_t0 = Instant::now();
            let post_max_nodes = if want_observe_after {
                params.observe_max_nodes.unwrap_or(40).clamp(1, 120)
            } else {
                60
            };
            let post_query = if want_observe_after {
                params
                    .observe_query
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            } else {
                None
            };
            let delta_opts = ObserveOptions {
                max_nodes: post_max_nodes,
                max_depth: if want_observe_after { 18 } else { 5 },
                include_menus: false,
                query: post_query.clone(),
            };
            'readback: {
                let delta_snap = match self
                    .driver
                    .observe_tree(&current_selector, delta_opts)
                    .await
                {
                    Ok(rn)
                        if rn.app.pid == snap.app.pid
                            && rn.window.window_id == snap.window.window_id =>
                    {
                        reads += 1;
                        Snapshot::from_raw(&rn, post_query.as_deref())
                    }
                    result => {
                        final_status = if result.is_ok() {
                            "target-changed"
                        } else {
                            "observation-failed"
                        }
                        .into();
                        final_reason = Some(
                            "Action attempted; no independent readback from the bound window"
                                .into(),
                        );
                        final_window = None;
                        snap.frame.clear();
                        break 'readback None;
                    }
                };
                let post_obs_ms = post_t0.elapsed().as_millis() as u64;
                let title_after = delta_snap.window.title.clone();
                let title_changed = title_after != title_before;
                let modal_appeared = !had_modal_before && delta_snap.has_modal_dialog;
                let modal_title = if modal_appeared {
                    delta_snap.modal_title()
                } else {
                    None
                };
                let pixel_change_pct = if let Some(ref pre_sig) = pre_action_sig {
                    match tokio::time::timeout(
                        Duration::from_millis(500),
                        self.driver.capture_window_png(&delta_snap.window),
                    )
                    .await
                    {
                        Ok(Ok(post_png)) => analyze_captured_png(post_png, Some(pre_sig))
                            .ok()
                            .map(|cap| (cap.diff.changed_ratio * 1000.0).round() / 10.0),
                        _ => None,
                    }
                } else {
                    None
                };
                let ui_changed = title_changed
                    || modal_appeared
                    || pixel_change_pct.is_some_and(|pct| pct > 0.3);
                let hint = if modal_appeared {
                    match modal_title.as_deref().filter(|s| !s.trim().is_empty()) {
                        Some(mt) => format!("new modal dialog appeared: \"{mt}\""),
                        None => "new modal dialog appeared".to_string(),
                    }
                } else if title_changed {
                    format!("title changed to \"{title_after}\"")
                } else if ui_changed {
                    "visible UI changed".to_string()
                } else {
                    "no visible change detected — element may be occluded, disabled, or require another click or scroll"
                    .to_string()
                };
                snap.frame = delta_snap.frame.clone();
                final_window = Some(delta_snap.window.clone());
                if want_observe_after
                    && let Some((summary, live_win, _)) = self
                        .build_after_observation(
                            &norm_session,
                            &current_selector,
                            Some((delta_snap, post_obs_ms)),
                            params.observe_query.as_deref(),
                            params.observe_max_nodes,
                            params.observe_diff,
                        )
                        .await
                {
                    final_window = Some(live_win);
                    after_observation = Some(summary);
                }
                Some(PostActionDelta {
                    title_before,
                    title_after,
                    title_changed,
                    modal_appeared,
                    modal_title,
                    pixel_change_pct,
                    ui_changed,
                    hint,
                })
            }
        } else {
            if want_observe_after
                && matches!(final_status.as_str(), "ok" | "preview")
                && let Some((summary, live_win, _)) = self
                    .build_after_observation(
                        &norm_session,
                        &current_selector,
                        None,
                        params.observe_query.as_deref(),
                        params.observe_max_nodes,
                        params.observe_diff,
                    )
                    .await
            {
                reads += 1;
                snap.frame = summary.frame.clone();
                final_window = Some(live_win);
                after_observation = Some(summary);
            }
            None
        };

        // FocusRestoreGuard verification for `background` mode
        let focus_preserved = focus.preserved(&*self.driver).await;
        if focus_preserved == Some(false) && final_status == "ok" {
            final_status = "yielded_to_human".into();
            final_reason = Some(focus.reason().into());
            post_action_delta = None;
            snap.frame.clear();
            if let (Some(summary), Some(win)) = (after_observation.take(), &final_window) {
                let mut cache = self.frame_cache.write().await;
                if cache
                    .get_latest_for_session_window(&norm_session, win.pid, win.window_id)
                    .is_some_and(|f| f.frame_id == summary.frame)
                {
                    cache.invalidate_window(&norm_session, win.pid, win.window_id);
                }
            }
        }

        if let Some(summary) = &after_observation {
            snap.frame.clone_from(&summary.frame);
        }
        let last_step_route = steps_out
            .iter()
            .rev()
            .find_map(|s| s.route.clone())
            .or_else(|| {
                Some(match mode {
                    ExecutionMode::Preview => "preview".to_string(),
                    ExecutionMode::Background => "background_ax".to_string(),
                    ExecutionMode::Drive => "foreground_hid".to_string(),
                })
            });
        let bg_unavail = (final_status == "background_unavailable"
            || steps_out
                .iter()
                .any(|s| s.background_unavailable == Some(true)))
        .then_some(true);
        let top_hint = steps_out
            .iter()
            .rev()
            .find_map(|s| s.hint.clone())
            .or_else(|| {
                if bg_unavail == Some(true) {
                    final_reason.clone()
                } else {
                    None
                }
            });

        let steps_dispatched = steps_out.iter().filter(|s| s.status == "ok").count();
        let telemetry = RunTelemetry {
            observe_ms,
            first_token_ms: None,
            first_input_ms,
            dispatch_ms,
            total_ms: total_t0.elapsed().as_millis() as u64,
            steps_dispatched,
            reads,
            planner_rounds: 0,
            vision_upgrades: 0,
            local_fast_path: true,
            ..Default::default()
        };
        let record = RunRecord {
            run_id: run_id.clone(),
            op: "act".to_string(),
            mode,
            goal: format!("act ({} command(s))", parsed_cmds.len()),
            app: Some(snap.app.name.clone()),
            status: final_status.clone(),
            reason: final_reason.clone(),
            started_at_ms,
            finished_at_ms: now_ms(),
            telemetry: telemetry.clone(),
            steps: steps_out.clone(),
        };
        self.finish_active_run(record).await;
        if mode != ExecutionMode::Background {
            self.emit_overlay_hud_status(
                Some(&run_id),
                if matches!(final_status.as_str(), "ok" | "preview") {
                    "done"
                } else if final_status == "aborted" {
                    "stopped"
                } else {
                    "error"
                },
                final_reason.as_deref().unwrap_or(&final_status),
                telemetry.total_ms,
                Some("local"),
            );
            self.emit_overlay_clear("act_finished");
        }

        Ok(ActResult {
            verification: Some(ActionVerification {
                action_dispatched: any_mutated
                    || (mode != ExecutionMode::Preview
                        && steps_out.iter().any(|s| {
                            matches!(s.verb.as_str(), "launch" | "open_url") && s.status == "ok"
                        })),
                readback_available: after_observation.is_some() || post_action_delta.is_some(),
                ui_changed: post_action_delta.as_ref().map(|d| d.ui_changed),
                goal_verified: None,
            }),
            run_id,
            session: Some(norm_session),
            status: final_status,
            mode,
            frame: snap.frame,
            steps: steps_out,
            telemetry,
            post_action_delta,
            window: final_window,
            after_observation,
            focus_preserved,
            route: last_step_route,
            background_unavailable: bg_unavail,
            hint: top_hint,
            reason: final_reason,
        })
    }

    pub async fn apply(&self, params: ApplyParams) -> Result<ApplyResult, PlatformError> {
        let (res, _) = self.apply_impl(params, None).await?;
        Ok(res)
    }

    pub(crate) async fn apply_nested(
        &self,
        params: ApplyParams,
        parent_run_id: &str,
        parent_cancel: CancellationToken,
    ) -> Result<(ApplyResult, Snapshot), PlatformError> {
        self.apply_impl(params, Some((parent_run_id.to_string(), parent_cancel)))
            .await
    }

    async fn apply_impl(
        &self,
        params: ApplyParams,
        nested: Option<(String, CancellationToken)>,
    ) -> Result<(ApplyResult, Snapshot), PlatformError> {
        let total_t0 = Instant::now();
        let started_at_ms = now_ms();
        let cfg_snapshot = self.config.read().await.clone();
        let mode = params.mode.unwrap_or(cfg_snapshot.safety.default_mode);
        let focus = super::focus::FocusWatch::for_input(&self.driver, mode).await?;
        let norm_session = normalize_session_id(params.session.as_deref());
        let is_nested = nested.is_some();
        let (run_id, cancel, _lease) = if let Some((rid, tok)) = nested {
            (rid, tok, None)
        } else {
            let rid = format!("run_{}", &uuid::Uuid::new_v4().to_string()[..8]);
            let tok = self
                .begin_lane_run(
                    ActiveRunSummary {
                        run_id: rid.clone(),
                        op: "apply".to_string(),
                        mode,
                        goal: "declarative apply".to_string(),
                        started_at_ms,
                    },
                    &norm_session,
                    params.selector.app.clone(),
                    params.selector.pid,
                    params.selector.window_id,
                )
                .await;
            (rid, tok.0, Some(tok.1))
        };

        let obs_t0 = Instant::now();
        let obs_opts = ObserveOptions {
            max_nodes: cfg_snapshot.default_max_nodes,
            max_depth: 18,
            include_menus: params.include_menus || !params.spec.menu.is_empty(),
            query: None,
        };
        let raw0 = self
            .driver
            .observe_tree(&params.selector, obs_opts.clone())
            .await?;
        let mut snap = Snapshot::from_raw(&raw0, None);
        let observe_ms = obs_t0.elapsed().as_millis() as u64;
        let mut reads = 1usize;

        if !is_nested {
            self.lanes
                .update_lane(
                    &run_id,
                    Some(snap.app.name.clone()),
                    (snap.app.pid > 0).then_some(snap.app.pid),
                    (snap.window.window_id > 0).then_some(snap.window.window_id),
                    Some(format!("apply {}", snap.app.name)),
                )
                .await;
        }
        let _fg_lock = if !is_nested && mode == ExecutionMode::Drive {
            Some(self.lanes.acquire_foreground_lock().await)
        } else {
            None
        };
        let _window_lock = if mode == ExecutionMode::Background && snap.window.window_id > 0 {
            Some(
                self.lanes
                    .acquire_window_lock(snap.app.pid, snap.window.window_id)
                    .await,
            )
        } else {
            None
        };

        if !is_nested {
            let _ = self.events_tx.send(EngineEvent::RunStarted {
                run_id: run_id.clone(),
                op: "apply".to_string(),
                mode,
                goal: "declarative apply".to_string(),
                app: Some(snap.app.name.clone()),
                at_ms: started_at_ms,
            });
        }
        if mode != ExecutionMode::Background {
            self.emit_overlay_window_frame(
                &snap.app.name,
                &snap.window.title,
                snap.window.window_id,
                snap.window.bounds,
                mode.as_str(),
            );
            self.emit_overlay_hud_status(
                Some(&run_id),
                if mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    "running"
                },
                "declarative apply",
                observe_ms,
                Some("local"),
            );
        }

        // Cache or load recent tables for cross-row rename guard
        let effective_tables = if !snap.tables.is_empty() {
            self.recent_tables
                .write()
                .await
                .insert(snap.window.window_id, snap.tables.clone());
            snap.tables.clone()
        } else {
            self.recent_tables
                .read()
                .await
                .get(&snap.window.window_id)
                .cloned()
                .unwrap_or_default()
        };

        // Rename-table cross-row guard
        if let Some(violation) =
            check_rename_cross_row_guard(&params.spec.fields, &effective_tables, None)
        {
            let result = self
                .finalize_apply(
                    &run_id,
                    &norm_session,
                    mode,
                    started_at_ms,
                    total_t0,
                    observe_ms,
                    0,
                    None,
                    reads,
                    &snap,
                    Vec::new(),
                    effective_tables,
                    "rename-mismatch",
                    Some(violation.reason),
                    is_nested,
                    None,
                    Some(true),
                )
                .await;
            return Ok((result, snap));
        }

        let mut params = params;
        if _window_lock.is_some() {
            params.selector.pid = Some(snap.app.pid);
            params.selector.window_id = Some(snap.window.window_id);
            snap = self
                .recheck_locked(&params.selector, &obs_opts, &snap)
                .await?;
            reads += 1;
        }
        let compiled = compile_apply_spec(&params.spec, &snap);
        let mut takeover = HumanTakeoverGuard::new();
        let watch = self.driver.subscribe_ui_changes(snap.app.pid).await.ok();

        let mut steps_out = Vec::new();
        let mut first_input_ms = None;
        let mut dispatch_ms = 0u64;
        let mut final_status = if mode == ExecutionMode::Preview {
            "preview"
        } else {
            "ok"
        }
        .to_string();
        let mut final_reason = None;

        for (idx, step) in compiled.into_iter().enumerate() {
            if focus.preserved(&*self.driver).await == Some(false) {
                final_status = "yielded_to_human".into();
                break;
            }
            if mode != ExecutionMode::Preview
                && step.command.mutates_ui()
                && step
                    .until_receipt
                    .as_ref()
                    .is_some_and(|r| snap.contains_text(r))
            {
                final_status = "unverified".into();
                final_reason = Some("Receipt predates action".into());
                break;
            }
            if cancel.is_cancelled() {
                final_status = "aborted".to_string();
                final_reason = Some("aborted by emergency stop".to_string());
                break;
            }
            if let Some(msg) = takeover
                .check_or_prime_for_mode(mode, &*self.driver, &cfg_snapshot.safety)
                .await
            {
                final_status = "yielded_to_human".to_string();
                final_reason = Some(msg);
                break;
            }

            // Repeat-blocked guard for identical submit/save on unchanged frame
            if mode != ExecutionMode::Preview
                && let Some(guard_key) = &step.repeat_guard_key
            {
                let mut guard_map = self.last_submit_guard.lock().await;
                if guard_map.get(&(snap.window.window_id, guard_key.clone())) == Some(&snap.frame) {
                    let outcome = StepOutcome {
                        index: idx,
                        verb: step.command.verb_name().to_string(),
                        target: guard_key.clone(),
                        status: "repeat-blocked".to_string(),
                        detail: Some(format!(
                            "Blocked duplicate `{guard_key}` on unchanged frame {}",
                            snap.frame
                        )),
                        elapsed_ms: 0,
                        route: None,
                        background_unavailable: None,
                        hint: None,
                    };
                    self.emit_step(&run_id, &outcome);
                    steps_out.push(outcome);
                    final_status = "repeat-blocked".to_string();
                    final_reason = Some(format!(
                        "Duplicate action `{guard_key}` blocked on unchanged frame {}",
                        snap.frame
                    ));
                    break;
                }
                guard_map.insert(
                    (snap.window.window_id, guard_key.clone()),
                    snap.frame.clone(),
                );
            }

            let step_t0 = Instant::now();
            let outcome = self
                .execute_single_command_in_run_for_session(
                    &norm_session,
                    idx,
                    &step.command,
                    &snap,
                    mode,
                    &cfg_snapshot.safety,
                    params.allow_risky,
                    &mut takeover,
                    &run_id,
                    &cancel,
                    None,
                    None,
                )
                .await;
            let step_elapsed = step_t0.elapsed().as_millis() as u64;

            if outcome.status == "ok" {
                dispatch_ms += step_elapsed;
                if first_input_ms.is_none() {
                    first_input_ms = Some(total_t0.elapsed().as_millis() as u64);
                }
            } else if matches!(
                outcome.status.as_str(),
                "risky-action-blocked" | "approval_denied" | "approval_timeout" | "target-changed"
            ) && let Some(key) = &step.repeat_guard_key
            {
                // Explicit pre-dispatch refusal is not an uncertain write.
                self.last_submit_guard
                    .lock()
                    .await
                    .remove(&(snap.window.window_id, key.clone()));
            }

            self.emit_step(&run_id, &outcome);
            if mode != ExecutionMode::Background {
                self.emit_overlay_hud_status(
                    Some(&run_id),
                    if mode == ExecutionMode::Preview {
                        "preview"
                    } else {
                        "running"
                    },
                    &format!("{} {}", outcome.verb, outcome.target),
                    total_t0.elapsed().as_millis() as u64,
                    Some("local"),
                );
            }
            let step_failed = !matches!(outcome.status.as_str(), "ok" | "preview");
            let step_status = outcome.status.clone();
            let step_detail = outcome.detail.clone();
            steps_out.push(outcome);

            if step_failed {
                final_status = step_status;
                final_reason = step_detail;
                break;
            }

            if mode != ExecutionMode::Preview && step.command.mutates_ui() {
                self.invalidate_ocr_cache_for_window(snap.window.window_id)
                    .await;
                // Event-driven short settle via AXObserver
                if let Some(w) = &watch {
                    let _ =
                        tokio::time::timeout(Duration::from_millis(35), w.notify.notified()).await;
                }
                if let Ok(raw_next) = self
                    .driver
                    .observe_tree(&params.selector, obs_opts.clone())
                    .await
                {
                    if raw_next.app.pid != snap.app.pid
                        || raw_next.window.window_id != snap.window.window_id
                    {
                        final_status = "target-changed".into();
                        break;
                    }
                    snap = Snapshot::from_raw(&raw_next, None);
                    reads += 1;
                } else {
                    final_status = "observation-failed".into();
                    break;
                }
                // Mandatory readback verification on value writes
                if let Some((ref expected_target, ref expected_val)) = step.verify_value
                    && let Some(mismatch) = self
                        .verify_readback(&snap, expected_target, expected_val)
                        .await
                {
                    let mismatch_step = StepOutcome {
                        index: idx,
                        verb: "verify".to_string(),
                        target: expected_target.clone(),
                        status: "value-mismatch".to_string(),
                        detail: Some(mismatch.clone()),
                        elapsed_ms: 0,
                        route: None,
                        background_unavailable: None,
                        hint: None,
                    };
                    self.emit_step(&run_id, &mismatch_step);
                    steps_out.push(mismatch_step);
                    final_status = "value-mismatch".to_string();
                    final_reason = Some(mismatch);
                    break;
                }

                if let Some(ref receipt) = step.until_receipt
                    && !snap.contains_text(receipt)
                {
                    // Wait briefly for receipt via AXObserver
                    let matched = self
                        .wait_until_text(
                            &params.selector,
                            obs_opts.clone(),
                            watch.as_ref(),
                            receipt,
                            600,
                        )
                        .await;
                    if let Some(new_snap) = matched.filter(|n| {
                        n.app.pid == snap.app.pid && n.window.window_id == snap.window.window_id
                    }) {
                        snap = new_snap;
                        reads += 1;
                    } else {
                        final_status = "receipt-timeout".to_string();
                        final_reason =
                            Some(format!("Expected receipt \"{receipt}\" did not appear"));
                        break;
                    }
                }
            }
        }

        let want_observe_after = should_observe_after(mode, params.observe_after)
            && (!is_nested || params.observe_after == Some(true));
        let mut after_observation = None;
        if want_observe_after && matches!(final_status.as_str(), "ok" | "preview") {
            let obs_sel = TargetSelector {
                app: Some(snap.app.name.clone()),
                pid: Some(snap.app.pid),
                window_id: (snap.window.window_id > 0).then_some(snap.window.window_id),
                ..TargetSelector::default()
            };
            if let Some((summary, _, live_snap)) = self
                .build_after_observation(
                    &norm_session,
                    &obs_sel,
                    None,
                    params.observe_query.as_deref(),
                    params.observe_max_nodes,
                    params.observe_diff,
                )
                .await
            {
                reads += 1;
                snap = live_snap;
                after_observation = Some(summary);
            }
        }

        let focus_preserved = focus.preserved(&*self.driver).await;
        if focus_preserved == Some(false) && final_status == "ok" {
            final_status = "yielded_to_human".into();
            final_reason = Some(focus.reason().into());
        }

        let result = self
            .finalize_apply(
                &run_id,
                &norm_session,
                mode,
                started_at_ms,
                total_t0,
                observe_ms,
                dispatch_ms,
                first_input_ms,
                reads,
                &snap,
                steps_out,
                effective_tables,
                &final_status,
                final_reason,
                is_nested,
                after_observation,
                focus_preserved,
            )
            .await;
        Ok((result, snap))
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_apply(
        &self,
        run_id: &str,
        session: &str,
        mode: ExecutionMode,
        started_at_ms: u64,
        total_t0: Instant,
        observe_ms: u64,
        dispatch_ms: u64,
        first_input_ms: Option<u64>,
        reads: usize,
        snap: &Snapshot,
        steps: Vec<StepOutcome>,
        tables: Vec<ExtractedTable>,
        status: &str,
        reason: Option<String>,
        is_nested: bool,
        after_observation: Option<AfterObservationSummary>,
        focus_preserved: Option<bool>,
    ) -> ApplyResult {
        let steps_dispatched = steps.iter().filter(|s| s.status == "ok").count();
        let last_step_route = steps
            .iter()
            .rev()
            .find_map(|s| s.route.clone())
            .or_else(|| {
                Some(match mode {
                    ExecutionMode::Preview => "preview".to_string(),
                    ExecutionMode::Background => "background_ax".to_string(),
                    ExecutionMode::Drive => "foreground_hid".to_string(),
                })
            });
        let bg_unavail = (status == "background_unavailable"
            || steps.iter().any(|s| s.background_unavailable == Some(true)))
        .then_some(true);
        let top_hint = steps.iter().rev().find_map(|s| s.hint.clone()).or_else(|| {
            if bg_unavail == Some(true) {
                reason.clone()
            } else {
                None
            }
        });
        let telemetry = RunTelemetry {
            observe_ms,
            first_token_ms: None,
            first_input_ms,
            dispatch_ms,
            total_ms: total_t0.elapsed().as_millis() as u64,
            steps_dispatched,
            reads,
            planner_rounds: 0,
            vision_upgrades: 0,
            local_fast_path: true,
            ..Default::default()
        };
        if !is_nested {
            let record = RunRecord {
                run_id: run_id.to_string(),
                op: "apply".to_string(),
                mode,
                goal: "declarative apply".to_string(),
                app: Some(snap.app.name.clone()),
                status: status.to_string(),
                reason: reason.clone(),
                started_at_ms,
                finished_at_ms: now_ms(),
                telemetry: telemetry.clone(),
                steps: steps.clone(),
            };
            self.finish_active_run(record).await;
            if mode != ExecutionMode::Background {
                self.emit_overlay_hud_status(
                    Some(run_id),
                    if matches!(status, "ok" | "preview") {
                        "done"
                    } else if status == "aborted" {
                        "stopped"
                    } else {
                        "error"
                    },
                    reason.as_deref().unwrap_or(status),
                    telemetry.total_ms,
                    Some("local"),
                );
                self.emit_overlay_clear("run_finished");
            }
        }

        ApplyResult {
            run_id: run_id.to_string(),
            session: Some(normalize_session_id(Some(session))),
            status: status.to_string(),
            mode,
            frame: snap.frame.clone(),
            steps,
            tables,
            telemetry,
            window: (snap.window.window_id > 0).then(|| snap.window.clone()),
            after_observation,
            focus_preserved,
            route: last_step_route,
            background_unavailable: bg_unavail,
            hint: top_hint,
            reason,
        }
    }

    async fn resolve_planner_for_task(&self, cfg: &RuntimeConfig) -> ResolvedPlannerBackend {
        if cfg.planner.provider == PlannerProvider::OpenAiCompatible {
            resolve_planner_backend(&cfg.planner, &AccountsDiscoverySnapshot::default())
        } else {
            let accounts = self.get_accounts().await;
            resolve_planner_backend(&cfg.planner, &accounts)
        }
    }

    async fn build_planner_apps_context(&self) -> Option<String> {
        let dock_names: Vec<String> = self
            .driver
            .list_dock_items()
            .await
            .map(|(_, items)| {
                items
                    .into_iter()
                    .filter(|it| {
                        it.subrole.as_deref() != Some("AXSeparatorDockItem")
                            && it.subrole.as_deref() != Some("AXSpacerDockItem")
                            && !it.name.trim().is_empty()
                    })
                    .map(|it| it.name)
                    .collect()
            })
            .unwrap_or_default();

        let discovered = self
            .driver
            .discover_apps(None, true)
            .await
            .unwrap_or_default();

        let mut running_names = Vec::new();
        let mut installed_only = Vec::new();
        let dock_lower: std::collections::HashSet<String> =
            dock_names.iter().map(|s| s.to_ascii_lowercase()).collect();

        for app in discovered {
            if app.running {
                running_names.push(app.name);
            } else if !dock_lower.contains(&app.name.to_ascii_lowercase())
                && installed_only.len() < 40
            {
                installed_only.push(app.name);
            }
        }

        let mut lines = Vec::new();
        if !dock_names.is_empty() {
            lines.push(format!("Dock items: {}", dock_names.join(", ")));
        }
        if !running_names.is_empty() {
            lines.push(format!("Running apps: {}", running_names.join(", ")));
        }
        if !installed_only.is_empty() {
            lines.push(format!("Installed apps: {}", installed_only.join(", ")));
        }
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }

    pub(crate) async fn warm_voice_session(&self, id: &str) {
        let cfg = self.config.read().await.clone();
        if !cfg.planner.auto_prewarm {
            return;
        }
        let backend = self.resolve_planner_for_task(&cfg).await;
        if backend.provider == PlannerProvider::AntigravityCli
            && backend.ready
            && let Some(bin) = backend.binary_path
        {
            self.planner
                .session_for(id)
                .prewarm_in_background(bin, backend.effective_model, false);
        }
    }

    pub(crate) async fn release_voice_session(&self, id: &str) {
        self.task_bindings.lock().await.remove(id);
        self.drafts.lock().await.remove(id);
        self.pending_comments.lock().await.remove(id);
        self.planner.release_session(id);
    }

    async fn invalidate_task_frame(&self, s: &Snapshot, session: &str) {
        let id = s.window.window_id;
        self.invalidate_ocr_cache_for_window(id).await;
        self.recent_ocr_matches.write().await.remove(&id);
        self.recent_som_marks.write().await.remove(&id);
        self.frame_cache
            .write()
            .await
            .invalidate_window(session, s.app.pid, id);
    }
    /// The local and streaming paths must cross exactly the same dispatch gate.
    async fn checked_task_step(
        &self,
        gate: &TaskGate<'_>,
        proof: &mut ActionEvidence,
        command: &DslCommand,
        index: usize,
        snap: &Snapshot,
        takeover: &mut HumanTakeoverGuard,
    ) -> StepOutcome {
        let refuse = |code: &str| StepOutcome {
            index,
            verb: command.verb_name().into(),
            target: String::new(),
            status: code.into(),
            detail: Some(format!("Task guard: {code}")),
            elapsed_ms: 0,
            route: None,
            background_unavailable: None,
            hint: None,
        };
        let mut reservation = None;
        let mut checked_element = None;
        if gate.cancel.is_cancelled() {
            return refuse("aborted");
        }
        if gate.mode != ExecutionMode::Preview && command.mutates_ui() {
            let Ok(raw) = self
                .driver
                .observe_tree(gate.selector, gate.options.clone())
                .await
            else {
                return refuse("target-changed");
            };
            let live = Snapshot::from_raw(&raw, None);
            proof.reads += 1;
            if !current_target(command, snap, &live)
                || (gate.goal.comment() && Binding::of(&live) != *gate.initial)
            {
                return refuse("target-changed");
            }
            if gate.focus.preserved(&*self.driver).await == Some(false) {
                return refuse("yielded_to_human");
            }
            if !gate.goal.permits(command, &live) {
                return refuse("target-unverified");
            }
            if let DslCommand::Invoke { target }
            | DslCommand::Set { target, .. }
            | DslCommand::Fill { target, .. } = command
            {
                checked_element = live.find_by_label_or_id(target).cloned();
            }
            if gate.goal == Goal::Send
                && matches!(command, DslCommand::Invoke { .. })
                && let Some(field) = editor(&live)
            {
                let Some(value) = proof.filled.as_ref() else {
                    return refuse("unverified-write");
                };
                if field.value.as_ref() != Some(value) {
                    return refuse("unverified-write");
                }
                proof.receipt_before = live
                    .elements
                    .iter()
                    .any(|e| e.role == "AXStaticText" && e.label == *value);
                let object = reqwest::Url::parse(&gate.initial.url)
                    .ok()
                    .filter(|_| gate.initial.douyin())
                    .and_then(|u| super::page::video(&u))
                    .map(|v| format!("douyin:{v}"))
                    .unwrap_or_else(|| gate.initial.url.clone());
                let key = blake3::hash(format!("{object}\0{value}").as_bytes())
                    .to_hex()
                    .to_string();
                if proof.sent || !self.sent_comments.lock().await.insert(key.clone()) {
                    return refuse("duplicate-blocked");
                }
                let durable = self.driver.permissions().await.platform != "mock-macos"
                    || std::env::var_os("SKYGLIDE_TASK_DIR").is_some();
                if durable && !matches!(super::journal::reserve_send(&key), Ok(true)) {
                    return refuse("duplicate-blocked");
                }
                reservation = Some((key, durable));
            }
        }
        // Dropping the dispatch future cuts off waits and approval continuations.
        let result = tokio::select! {
            biased;
            _=gate.cancel.cancelled()=>return refuse("aborted"),
            result=self.execute_single_command_in_run_for_session(gate.session,index,command,snap,gate.mode,gate.safety,gate.allow_risky,takeover,gate.run_id,gate.cancel,checked_element,None)=>result
        };
        if let Some((key, durable)) = reservation {
            if matches!(
                result.status.as_str(),
                "approval_denied" | "approval_timeout" | "risky-action-blocked" | "target-changed"
            ) {
                if durable {
                    let _ = super::journal::release_unsent(&key);
                }
                self.sent_comments.lock().await.remove(&key);
            } else {
                proof.sent = result.status == "ok";
            }
        }
        if result.status == "ok" {
            if command.mutates_ui() {
                proof
                    .first_action_ms
                    .get_or_insert(gate.started.elapsed().as_millis() as u64);
            }
            if let DslCommand::Fill { value, .. } | DslCommand::Set { value, .. } = command {
                proof.filled = Some(value.clone())
            }
            if matches!(command, DslCommand::Find { .. }) {
                proof.miss = result
                    .detail
                    .as_deref()
                    .is_none_or(|d| d.starts_with("found 0 "));
            }
        }
        result
    }

    pub async fn run_task(&self, params: TaskParams) -> Result<TaskResult, PlatformError> {
        let (res, _) = self.run_task_impl(params, None).await?;
        Ok(res)
    }

    pub(crate) async fn run_task_nested(
        &self,
        params: TaskParams,
        parent_run_id: &str,
        parent_cancel: CancellationToken,
    ) -> Result<(TaskResult, Snapshot), PlatformError> {
        self.run_task_impl(params, Some((parent_run_id.to_string(), parent_cancel)))
            .await
    }

    async fn run_task_impl(
        &self,
        params: TaskParams,
        nested: Option<(String, CancellationToken)>,
    ) -> Result<(TaskResult, Snapshot), PlatformError> {
        let total_t0 = Instant::now();
        let started_at_ms = now_ms();
        let cfg_snapshot = self.config.read().await.clone();
        let mode = params.mode.unwrap_or(cfg_snapshot.safety.default_mode);
        let focus = super::focus::FocusWatch::for_input(&self.driver, mode).await?;
        let norm_session = normalize_session_id(params.session.as_deref());
        let max_rounds = params
            .rounds
            .unwrap_or(cfg_snapshot.planner.max_rounds)
            .clamp(1, 12);
        let is_nested = nested.is_some();
        let (run_id, run_cancel, _lease) = if let Some((rid, tok)) = nested {
            (rid, tok, None)
        } else {
            let rid = format!("run_{}", &uuid::Uuid::new_v4().to_string()[..8]);
            let tok = self
                .begin_lane_run(
                    ActiveRunSummary {
                        run_id: rid.clone(),
                        op: "task".to_string(),
                        mode,
                        goal: params.goal.clone(),
                        started_at_ms,
                    },
                    &norm_session,
                    params.selector.app.clone(),
                    params.selector.pid,
                    params.selector.window_id,
                )
                .await;
            (rid, tok.0, Some(tok.1))
        };

        let mut goal = Goal::parse(&params.goal);
        // A nudge can only continue this session's pending comment. Never replay
        // a send or expose an underspecified "continue" to the general planner.
        let mut pending = None;
        if mode != ExecutionMode::Preview {
            let last = self.pending_comments.lock().await.remove(&norm_session);
            if goal == Goal::Continue {
                pending = last.filter(|p| p.at.elapsed() < Duration::from_secs(120));
                if pending.is_none()
                    && matches!(
                        params.goal.trim(),
                        "写上去" | "填进去" | "写进去" | "填入草稿"
                    )
                    && let Some((binding, text)) = self.drafts.lock().await.get(&norm_session)
                {
                    pending = Some(PendingComment {
                        binding: binding.clone(),
                        at: Instant::now(),
                        text: Some(text.clone()),
                    });
                }
                if pending.is_some() {
                    goal = Goal::Fill;
                }
            }
        }
        let required = params
            .until
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut local_shortcut = if goal == Goal::General {
            try_parse_local_shortcut(&params.goal)
        } else {
            None
        };
        let goal_spatial_hint = extract_spatial_hint(&params.goal);
        let mut escalated_from_layer0 = false;
        let mut layer0_escalation_notes: Vec<String> = Vec::new();
        let mut force_apps_context = goal_needs_apps_context(&params.goal);
        let mut cached_resolved_planner: Option<ResolvedPlannerBackend> = None;

        // Layer 0 launch shortcut: strictly a high-confidence speculative accelerator!
        // It ONLY short-circuits when a real Dock/running/installed app is verified;
        // otherwise it escalates cleanly to Layer 1 planner with full Dock/Apps context.
        if required.is_none()
            && let Some(ref local_cmds) = local_shortcut
            && let Some(DslCommand::Launch { app: launch_app }) = local_cmds.first()
            && local_cmds
                .iter()
                .all(|c| matches!(c, DslCommand::Launch { .. } | DslCommand::Done { .. }))
        {
            let (mut lres, matched_candidate) = self
                .launch_nested_with_options(
                    LaunchParams {
                        app: launch_app.clone(),
                        session: Some(norm_session.clone()),
                        mode: Some(mode),
                        via_dock: None,
                        observe_after: Some(false),
                        ..LaunchParams::default()
                    },
                    &run_id,
                    run_cancel.clone(),
                    LaunchExecOptions {
                        spatial_hint: goal_spatial_hint,
                        require_verified_match: true,
                    },
                )
                .await?;

            let verified_success =
                matched_candidate && matches!(lres.status.as_str(), "ok" | "preview");

            if !verified_success {
                let resolved = self.resolve_planner_for_task(&cfg_snapshot).await;
                let planner_ready = resolved.ready;
                cached_resolved_planner = Some(resolved);

                if planner_ready {
                    // Agent-first guarantee: silently discard the unresolved speculative attempt
                    // and hand off to Layer 1 planner with Dock + Running + Installed apps context!
                    escalated_from_layer0 = true;
                    force_apps_context = true;
                    let note = if matched_candidate {
                        format!(
                            "Layer 0 launch for `{launch_app}` failed ({}); inspect Available Dock / Running / Installed Apps and emit the exact `launch \"<appName>\"` or UI command.",
                            lres.detail.as_deref().unwrap_or(&lres.status)
                        )
                    } else {
                        format!(
                            "Layer 0 fast-path found no direct app match for `{launch_app}`; resolve the user's intent from Available Dock / Running / Installed Apps and emit `launch \"<exactAppName>\"` (or interact with UI)."
                        )
                    };
                    layer0_escalation_notes.push(note);
                } else if !matched_candidate {
                    // No planner available: fall back to cleaned `open -a` attempt so offline mode still works.
                    let (fallback_res, _) = self
                        .launch_nested_with_options(
                            LaunchParams {
                                app: launch_app.clone(),
                                mode: Some(mode),
                                via_dock: None,
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            &run_id,
                            run_cancel.clone(),
                            LaunchExecOptions {
                                spatial_hint: goal_spatial_hint,
                                require_verified_match: false,
                            },
                        )
                        .await?;
                    lres = fallback_res;
                }
            }

            if !escalated_from_layer0 {
                if !is_nested {
                    let _ = self.events_tx.send(EngineEvent::RunStarted {
                        run_id: run_id.clone(),
                        op: "task".to_string(),
                        mode,
                        goal: params.goal.clone(),
                        app: Some(lres.resolved_name.clone()),
                        at_ms: started_at_ms,
                    });
                }
                let step = StepOutcome {
                    index: 0,
                    verb: "launch".to_string(),
                    target: lres.resolved_name.clone(),
                    status: lres.status.clone(),
                    detail: lres.detail.clone(),
                    elapsed_ms: lres.telemetry.dispatch_ms,
                    route: lres.route.clone(),
                    background_unavailable: None,
                    hint: None,
                };
                self.emit_step(&run_id, &step);
                let summary = Some(format!(
                    "launched {} via {}",
                    lres.resolved_name, lres.launched_via
                ));
                let telemetry = lres.telemetry.clone();
                let empty_snap = Snapshot {
                    frame: String::new(),
                    app: crate::platform::AppInfo {
                        pid: lres.pid.unwrap_or(0),
                        name: lres.resolved_name.clone(),
                        bundle_id: None,
                        is_active: false,
                    },
                    window: WindowInfo {
                        window_id: lres.window_id.unwrap_or(0),
                        pid: lres.pid.unwrap_or(0),
                        app_name: lres.resolved_name.clone(),
                        title: lres.resolved_name.clone(),
                        bounds: lres.dock_bounds.unwrap_or_default(),
                        is_on_screen: true,
                        is_focused: false,
                        ..WindowInfo::default()
                    },
                    elements: Vec::new(),
                    compact_text: lres.detail.clone().unwrap_or_default(),
                    node_count: 0,
                    interactive_count: 0,
                    truncated: false,
                    has_modal_dialog: false,
                    tables: Vec::new(),
                    scroll_info: None,
                    menus: Vec::new(),
                    other_windows_count: None,
                    url: None,
                };
                if !is_nested {
                    self.finish_active_run(RunRecord {
                        run_id: run_id.clone(),
                        op: "task".to_string(),
                        mode,
                        goal: params.goal.clone(),
                        app: Some(lres.resolved_name.clone()),
                        status: lres.status.clone(),
                        reason: (!matches!(lres.status.as_str(), "ok" | "preview"))
                            .then(|| lres.detail.clone())
                            .flatten(),
                        started_at_ms,
                        finished_at_ms: now_ms(),
                        telemetry: telemetry.clone(),
                        steps: vec![step.clone()],
                    })
                    .await;
                    self.emit_overlay_hud_status(
                        Some(&run_id),
                        if matches!(lres.status.as_str(), "ok" | "preview") {
                            "done"
                        } else {
                            "error"
                        },
                        lres.detail.as_deref().unwrap_or(&lres.status),
                        telemetry.total_ms,
                        Some("local"),
                    );
                    self.emit_overlay_clear("run_finished");
                }
                return Ok((
                    TaskResult {
                        session: Some(norm_session.clone()),
                        run_id,
                        status: lres.status,
                        mode,
                        goal: params.goal,
                        summary,
                        frame: String::new(),
                        steps: vec![step],
                        telemetry,
                        planner_provider: Some("local".to_string()),
                        vision_note: None,
                        reason: lres.detail,
                    },
                    empty_snap,
                ));
            }
        }

        // Auto-resolve virtual surface (Dock/Desktop/MenuBar) from goal when selector is omitted
        let mut effective_selector = params.selector.clone();
        let selector_empty = effective_selector.app.is_none()
            && effective_selector.pid.is_none()
            && effective_selector.bundle_id.is_none()
            && effective_selector.window.is_none()
            && effective_selector.window_id.is_none();
        if selector_empty {
            if let Some(surface) = infer_surface_from_goal(&params.goal) {
                effective_selector.app = Some(surface.to_string());
            } else if let Ok(front) = self.resolve_frontmost_app_selector().await {
                effective_selector = front;
            } else if escalated_from_layer0 {
                effective_selector.app = Some("Dock".to_string());
            }
        }

        let obs_t0 = Instant::now();
        let mut obs_opts = ObserveOptions {
            max_nodes: cfg_snapshot.default_max_nodes,
            max_depth: 18,
            include_menus: params.include_menus,
            query: None,
        };
        let raw0 = match self
            .driver
            .observe_tree(&effective_selector, obs_opts.clone())
            .await
        {
            Ok(raw) => raw,
            Err(err) if escalated_from_layer0 && selector_empty => {
                // Fallback to Dock surface so Layer 1 still has a valid desktop observation
                effective_selector = TargetSelector {
                    app: Some("Dock".to_string()),
                    ..TargetSelector::default()
                };
                self.driver
                    .observe_tree(&effective_selector, obs_opts.clone())
                    .await
                    .map_err(|_| err)?
            }
            Err(err) => return Err(err),
        };
        let mut snap = Snapshot::from_raw(&raw0, None);
        let mut reads = 1usize;
        let initial = Binding::of(&snap);
        let douyin = initial.douyin();
        let navigation = matches!(goal, Goal::Manage | Goal::Video);
        let protected = douyin && (navigation || (goal.comment() && goal != Goal::Draft));
        let mut observe_ms = obs_t0.elapsed().as_millis() as u64;
        self.lanes
            .update_lane(
                &run_id,
                Some(snap.app.name.clone()),
                Some(initial.pid),
                Some(initial.window),
                None,
            )
            .await;
        let lock_start = Instant::now();
        let _window = if mode == ExecutionMode::Background && initial.window != 0 {
            Some(tokio::select! {
                _=run_cancel.cancelled()=>return Err(PlatformError::ActionFailed("cancelled while waiting for window".into())),
                guard=self.lanes.acquire_window_lock(initial.pid,initial.window)=>guard
            })
        } else {
            None
        };
        if _window.is_some() {
            effective_selector.pid = Some(initial.pid);
            effective_selector.window_id = Some(initial.window);
            snap = self
                .recheck_locked(&effective_selector, &obs_opts, &snap)
                .await?;
            reads += 1;
        }
        let old_receipt = required.is_some_and(|r| snap.contains_text(r));
        let mut queue_ms = lock_start.elapsed().as_millis() as u64;
        if protected {
            // The creator menu and the search box render before the actual rows.
            // A consecutive task may also catch a partially mounted video overlay.
            // Wait for evidence only, within this lane and with no action retries.
            obs_opts.query = Some(
                if navigation {
                    evidence::MANAGE_QUERY
                } else {
                    evidence::COMMENT_QUERY
                }
                .to_owned(),
            );
            let started = Instant::now();
            loop {
                let raw = tokio::select! {
                    _=run_cancel.cancelled()=>break,
                    result=self.driver.observe_tree(&effective_selector,obs_opts.clone())=>result?,
                };
                snap = Snapshot::from_raw(&raw, None);
                reads += 1;
                let mounting = match goal {
                    Goal::Video => initial.creator() && !managed(&snap),
                    Goal::Panel | Goal::Fill => {
                        initial.video()
                            && (snap.truncated || Goal::Panel.shortcut("", &snap).is_none())
                    }
                    _ => false,
                };
                if !mounting
                    || Binding::of(&snap) != initial
                    || snap.has_modal_dialog
                    || started.elapsed() >= Duration::from_millis(1800)
                {
                    break;
                }
                tokio::select! {
                    _=run_cancel.cancelled()=>break,
                    _=tokio::time::sleep(Duration::from_millis(65))=>{}
                }
            }
            observe_ms += started.elapsed().as_millis() as u64;
        }
        let mut startup_ms = 0;
        let mut inference_ms = 0;
        let mut model_first_chunk_ms = Vec::new();
        let mut verification_ms = 0;
        let mut proof = ActionEvidence::default();
        let gate = TaskGate {
            focus: &focus,
            selector: &effective_selector,
            options: &obs_opts,
            mode,
            safety: &cfg_snapshot.safety,
            allow_risky: params.allow_risky,
            session: &norm_session,
            run_id: &run_id,
            cancel: &run_cancel,
            goal,
            initial: &initial,
            started: total_t0,
        };
        let mut completed = false;
        let mut recovered = false;
        if goal != Goal::General {
            local_shortcut = goal.shortcut(&params.goal, &snap);
        }
        let mut blocked = None;
        let mut requested_text = None;
        if goal == Goal::Fill {
            requested_text = evidence::literal(&params.goal)
                .map(str::to_owned)
                .or_else(|| pending.as_ref().and_then(|p| p.text.clone()));
            if matches!(
                params.goal.trim(),
                "直接帮我在首评中写上去"
                    | "填入首评草稿"
                    | "写入评论框"
                    | "写上去"
                    | "填进去"
                    | "写进去"
                    | "填入草稿"
            ) && let Some((binding, text)) = self.drafts.lock().await.get(&norm_session)
                && *binding == initial
            {
                requested_text = Some(text.clone());
            }
            if (params.goal.contains("地址") || params.goal.contains("链接"))
                && evidence::literal(&params.goal).is_none()
            {
                requested_text = evidence::project_link(&params.goal);
            }
            if let (Some(text), Some(e)) = (&requested_text, editor(&snap)) {
                local_shortcut = Some(vec![DslCommand::Fill {
                    target: format!("#{}", e.id),
                    value: text.clone(),
                }]);
            } else if protected || pending.is_some() {
                local_shortcut = evidence::reveal(&snap)
                    .map(|cmd| vec![cmd])
                    .or_else(|| Goal::Panel.shortcut(&params.goal, &snap));
            }
        }
        if goal.comment() && mode != ExecutionMode::Preview {
            let mut bindings = self.task_bindings.lock().await;
            if goal == Goal::Continue
                || pending.as_ref().is_some_and(|p| p.binding != initial)
                || bindings.get(&norm_session).is_some_and(|b| *b != initial)
                || (douyin && !initial.video())
            {
                proof.miss = true;
            } else {
                bindings
                    .entry(norm_session.clone())
                    .or_insert_with(|| initial.clone());
            }
        }
        if protected && Binding::of(&snap) != initial {
            proof.miss = true;
        }
        if proof.miss
            || (protected && goal != Goal::Send && local_shortcut.is_none())
            || goal == Goal::Continue
            || (goal == Goal::Manage && local_shortcut.is_none())
        {
            local_shortcut = Some(vec![]);
            blocked = Some(if goal == Goal::Continue {
                "没有可继续的评论任务，请明确目标视频和操作"
            } else if navigation {
                "尚未找到可确认的内容管理菜单或首个作品预览"
            } else {
                "未找到唯一的评论入口或编辑框，未填写或发送"
            });
        }
        if !is_nested {
            let _ = self.events_tx.send(EngineEvent::RunStarted {
                run_id: run_id.clone(),
                op: "task".to_string(),
                mode,
                goal: params.goal.clone(),
                app: Some(snap.app.name.clone()),
                at_ms: started_at_ms,
            });
        }
        if escalated_from_layer0 && let Some(reason) = layer0_escalation_notes.first() {
            let _ = self.events_tx.send(EngineEvent::Replan {
                run_id: run_id.clone(),
                round: 1,
                reason: reason.clone(),
                at_ms: now_ms(),
            });
        }
        if mode != ExecutionMode::Background {
            self.emit_overlay_window_frame_with_state(
                &snap.app.name,
                &snap.window.title,
                snap.window.window_id,
                snap.window.bounds,
                mode.as_str(),
                if mode == ExecutionMode::Preview {
                    "observing"
                } else {
                    "acting"
                },
            );
            self.emit_overlay_hud_status(
                Some(&run_id),
                if mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    "starting"
                },
                &params.goal,
                observe_ms,
                None,
            );
        }

        let mut takeover = HumanTakeoverGuard::new();
        let watch = self.driver.subscribe_ui_changes(snap.app.pid).await.ok();

        let mut steps_out = Vec::new();
        let mut first_token_ms: Option<u64> = None;
        let mut first_input_ms: Option<u64> = None;
        let mut dispatch_ms = 0u64;
        let mut planner_rounds = 0usize;
        let mut vision_upgrades = 0usize;
        let mut local_fast_path = false;
        let mut final_summary: Option<String> = None;
        let mut final_status = if mode == ExecutionMode::Preview {
            "preview"
        } else {
            "ok"
        }
        .to_string();
        let mut final_reason: Option<String> = None;
        if let Some(reason) = blocked {
            final_status = if proof.miss && goal != Goal::Continue {
                "target-changed"
            } else {
                "target-unverified"
            }
            .into();
            final_reason = Some(
                if final_status == "target-changed" {
                    "窗口或视频已改变，已停止操作"
                } else {
                    reason
                }
                .into(),
            );
        }
        let mut active_planner_provider: Option<String> = None;
        let mut vision_note: Option<String> = None;

        // Layer 0: Unambiguous local short utterance fast-path (0ms LLM).
        // If any speculative target lookup or execution fails (other than safety/human-takeover)
        // and Layer 1 planner is ready, silently discard the miss and escalate to Layer 1!
        if !escalated_from_layer0 && let Some(local_cmds) = local_shortcut.as_ref() {
            local_fast_path = true;
            completed = true;
            let mut commands = VecDeque::from(local_cmds.clone());
            while let Some(ref cmd) = commands.pop_front() {
                if let DslCommand::Done { summary } = cmd {
                    final_summary = summary.clone();
                    break;
                }
                if run_cancel.is_cancelled() {
                    final_status = "aborted".to_string();
                    final_reason = Some("aborted by emergency stop".to_string());
                    break;
                }
                if let Some(msg) = takeover
                    .check_or_prime_for_mode(mode, &*self.driver, &cfg_snapshot.safety)
                    .await
                {
                    final_status = "yielded_to_human".to_string();
                    final_reason = Some(msg);
                    break;
                }

                // Pre-check unresolved target labels on the initial speculative step so
                // single-target preview/background misses escalate cleanly without emitting bogus
                // steps when Layer 1 planner is ready (while preserving multi-step preview runs
                // whose earlier steps already resolved).
                let unresolved_target = if steps_out.is_empty() {
                    match cmd {
                        DslCommand::MoveTarget { target }
                        | DslCommand::Invoke { target }
                        | DslCommand::Fill { target, .. }
                        | DslCommand::Set { target, .. }
                        | DslCommand::Check { target }
                        | DslCommand::Uncheck { target } => {
                            if snap.find_by_label_or_id(target).is_none() {
                                Some(target.clone())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(missing_target) = unresolved_target {
                    let resolved = match cached_resolved_planner.take() {
                        Some(r) => r,
                        None => self.resolve_planner_for_task(&cfg_snapshot).await,
                    };
                    let planner_ready = resolved.ready;
                    cached_resolved_planner = Some(resolved);
                    if planner_ready {
                        local_fast_path = false;
                        completed = false;
                        escalated_from_layer0 = true;
                        force_apps_context = true;
                        let reason = format!(
                            "Layer 0 fast-path could not find UI element `{missing_target}` in current window `{}`; escalating to Layer 1 planner.",
                            snap.app.name
                        );
                        layer0_escalation_notes.push(reason.clone());
                        let _ = self.events_tx.send(EngineEvent::Replan {
                            run_id: run_id.clone(),
                            round: 1,
                            reason,
                            at_ms: now_ms(),
                        });
                        break;
                    }
                }

                let idx = steps_out.len();
                let t_step = Instant::now();
                let outcome = self
                    .checked_task_step(&gate, &mut proof, cmd, idx, &snap, &mut takeover)
                    .await;
                let elapsed = t_step.elapsed().as_millis() as u64;

                let bad = !matches!(outcome.status.as_str(), "ok" | "preview");
                if bad
                    && goal == Goal::General
                    && outcome.status == "error"
                    && !matches!(cmd, DslCommand::Find { .. })
                    && !is_safety_or_control_status(&outcome.status)
                {
                    let resolved = match cached_resolved_planner.take() {
                        Some(r) => r,
                        None => self.resolve_planner_for_task(&cfg_snapshot).await,
                    };
                    let planner_ready = resolved.ready;
                    cached_resolved_planner = Some(resolved);
                    if planner_ready {
                        local_fast_path = false;
                        escalated_from_layer0 = true;
                        force_apps_context = true;
                        let reason = format!(
                            "Layer 0 step `{} {}` failed ({}); escalating to Layer 1 planner.",
                            outcome.verb,
                            outcome.target,
                            outcome.detail.as_deref().unwrap_or(&outcome.status)
                        );
                        layer0_escalation_notes.push(reason.clone());
                        let _ = self.events_tx.send(EngineEvent::Replan {
                            run_id: run_id.clone(),
                            round: 1,
                            reason,
                            at_ms: now_ms(),
                        });
                        break;
                    }
                }

                if outcome.status == "ok" {
                    dispatch_ms += elapsed;
                    if first_input_ms.is_none() {
                        first_input_ms = Some(total_t0.elapsed().as_millis() as u64);
                    }
                }
                self.emit_step(&run_id, &outcome);
                self.emit_overlay_hud_status(
                    Some(&run_id),
                    if mode == ExecutionMode::Preview {
                        "preview"
                    } else {
                        "running"
                    },
                    &format!("{} {}", outcome.verb, outcome.target),
                    total_t0.elapsed().as_millis() as u64,
                    Some("local"),
                );
                let st = outcome.status.clone();
                let dt = outcome.detail.clone();
                steps_out.push(outcome);
                if bad {
                    final_status = st;
                    final_reason = dt;
                    break;
                }
                if mode != ExecutionMode::Preview && cmd.mutates_ui() {
                    let verify_start = Instant::now();
                    self.invalidate_task_frame(&snap, &norm_session).await;
                    let opening =
                        matches!(cmd, DslCommand::Invoke { .. }) && (navigation || goal.comment());
                    let revealing = matches!((cmd,evidence::reveal(&snap)),(DslCommand::Invoke{target},Some(DslCommand::Invoke{target:t})) if *target==t);
                    let budget = if navigation { 8000 } else { 2500 };
                    let mut stable_hint = None;
                    loop {
                        if run_cancel.is_cancelled() {
                            final_status = "aborted".into();
                            break;
                        }
                        if !opening && let Some(w) = &watch {
                            let _ = tokio::time::timeout(
                                Duration::from_millis(30),
                                w.notify.notified(),
                            )
                            .await;
                        }
                        let Ok(rn) = self
                            .driver
                            .observe_tree(&effective_selector, obs_opts.clone())
                            .await
                        else {
                            final_status = "observation-failed".into();
                            break;
                        };
                        let next = Snapshot::from_raw(&rn, None);
                        reads += 1;
                        let binding = Binding::of(&next);
                        if binding.pid != initial.pid
                            || binding.window != initial.window
                            || (goal.comment() && binding != initial)
                            || (goal == Goal::Manage && !binding.creator())
                            || (douyin
                                && goal == Goal::Video
                                && !binding.creator()
                                && !binding.douyin()
                                && !binding.url.is_empty()
                                && binding.url != "about:blank")
                            || (next.has_modal_dialog
                                && !snap.has_modal_dialog
                                && goal != Goal::General)
                        {
                            final_status = "target-changed".into();
                            final_reason = Some("目标窗口、网址或弹窗已变化，已停止操作".into());
                            break;
                        }
                        if matches!(cmd, DslCommand::Fill { .. } | DslCommand::Set { .. }) {
                            let mut confirmed = next;
                            if let Some(mismatch) = self
                                .verify_task_write(&gate, &snap, &mut confirmed, cmd, &mut reads)
                                .await
                            {
                                final_status = "unverified-write".into();
                                final_reason = Some(mismatch);
                            }
                            snap = confirmed;
                            break;
                        }
                        // The comment tab mounts before its placeholder settles. Select
                        // the next action only after two matching observations. Dispatch
                        // still performs its independent live check.
                        if goal == Goal::Fill && douyin && !revealing {
                            stable_hint = evidence::reveal(&next).filter(|c| {
                                current_target(c, &snap, &next)
                                    && goal.permits(c, &snap)
                                    && goal.permits(c, &next)
                            });
                        }
                        snap = next;
                        let ready = match goal {
                            Goal::Manage => managed(&snap),
                            Goal::Video => evidence::video_ready(&snap, &initial),
                            Goal::Fill if revealing => editor(&snap).is_some(),
                            Goal::Fill if douyin => {
                                editor(&snap).is_some() || stable_hint.is_some()
                            }
                            _ => panel_open(&snap),
                        };
                        if !opening
                            || ready
                            || verify_start.elapsed() >= Duration::from_millis(budget)
                        {
                            break;
                        }
                        tokio::select! {
                            _=run_cancel.cancelled()=>break,
                            _=tokio::time::sleep(Duration::from_millis(65))=>{}
                        }
                    }
                    verification_ms += verify_start.elapsed().as_millis() as u64;
                    if final_status != "ok" {
                        break;
                    }
                    if opening && goal == Goal::Fill {
                        if let Some(cmd) = stable_hint {
                            commands.push_back(cmd);
                        } else if let (Some(text), Some(e)) = (&requested_text, editor(&snap)) {
                            commands.push_back(DslCommand::Fill {
                                target: format!("#{}", e.id),
                                value: text.clone(),
                            });
                        }
                    }
                }
            }
        }

        if local_shortcut.is_none() || escalated_from_layer0 {
            // Layer 1 + Layer 2: True pipelined streaming planner with Dock/Apps awareness & self-correction
            let resolved = match cached_resolved_planner.take() {
                Some(r) => r,
                None => self.resolve_planner_for_task(&cfg_snapshot).await,
            };
            active_planner_provider = Some(resolved.provider.as_str().to_string());

            let mut history_summary: Vec<String> = layer0_escalation_notes;
            let mut request_vision_next = cfg_snapshot.planner.enable_vision_fallback
                && goal != Goal::Draft
                && (snap.is_ax_sparse() || goal.comment() && editor(&snap).is_none());
            if request_vision_next {
                vision_upgrades += 1;
                let _ = self.events_tx.send(EngineEvent::VisionUpgrade {
                    run_id: run_id.clone(),
                    round: 1,
                    reason: "AX tree is sparse/canvas-like; attaching screenshot".to_string(),
                    at_ms: now_ms(),
                });
            }
            let mut consecutive_no_progress = 0usize;
            let mut last_vision_sig: Option<TileFrameSignature> = None;

            'rounds: for round in 1..=max_rounds {
                if run_cancel.is_cancelled() {
                    final_status = "aborted".to_string();
                    final_reason = Some("aborted by emergency stop".to_string());
                    break;
                }

                planner_rounds = round;
                let start_frame = snap.frame.clone();
                let burst_snapshot = snap.clone();

                let mut window_geometry_note: Option<String> = None;
                let screenshot_png = if request_vision_next
                    && cfg_snapshot.planner.enable_vision_fallback
                {
                    request_vision_next = false;
                    if resolved.provider.is_cli() && !cfg_snapshot.planner.has_openai_credentials()
                    {
                        let b = &snap.window.bounds;
                        let note = format!(
                            "Window \"{}\" bounds: x={:.0}, y={:.0}, w={:.0}, h={:.0} (interactive elements: {}). Pure-pixel vision requires an OpenAI-compatible multimodal API fallback; use AX labels or normalized window coordinates (0..999).",
                            snap.window.title, b.x, b.y, b.width, b.height, snap.interactive_count
                        );
                        vision_note = Some(
                                "Pure-pixel vision requires an OpenAI-compatible multimodal API key fallback; provided window geometry metadata in text."
                                    .to_string(),
                            );
                        window_geometry_note = Some(note);
                        if self.driver.permissions().await.screen_recording_granted
                            && let Ok((ocr, _)) = self.ocr_window_cached(&snap.window).await
                        {
                            let hits = observations_to_all_matches(&ocr, snap.window.bounds, 80);
                            if !hits.is_empty() {
                                self.recent_ocr_matches.write().await.insert(
                                    snap.window.window_id,
                                    VisualHints::new(&norm_session, &snap, hits.clone()),
                                );
                                snap.append_ocr_matches(&hits);
                                vision_note =
                                    Some("Local OCR text only; no multimodal API image".into());
                            }
                        }
                        None
                    } else if self.driver.permissions().await.screen_recording_granted
                        && let Ok(raw_png) = self.driver.capture_window_png(&snap.window).await
                    {
                        match analyze_captured_png(raw_png.clone(), last_vision_sig.as_ref()) {
                            Ok(captured) => {
                                if last_vision_sig.is_some() && !captured.diff.frame_changed {
                                    // Unchanged pixels across all tiles: skip redundant screenshot upload!
                                    window_geometry_note = Some(
                                        "Visual frame is unchanged since previous screenshot (changedRatio=0.0); skipped duplicate image upload."
                                            .to_string(),
                                    );
                                    None
                                } else {
                                    last_vision_sig = Some(captured.signature.clone());
                                    self.recent_tile_sigs
                                        .write()
                                        .await
                                        .insert(snap.window.window_id, captured.signature);
                                    if cfg_snapshot.planner.enable_som_grid {
                                        if let Ok(som_res) = annotate_som_image(
                                            &captured.decoded,
                                            &snap.window,
                                            &snap.elements,
                                            SomAnnotationOptions { draw_grid: None },
                                        ) {
                                            let legend = format_som_marks_legend(
                                                &som_res.marks,
                                                som_res.grid_drawn,
                                            );
                                            if !legend.is_empty() {
                                                window_geometry_note = Some(legend);
                                            }
                                            self.recent_som_marks.write().await.insert(
                                                snap.window.window_id,
                                                VisualHints::new(
                                                    &norm_session,
                                                    &snap,
                                                    som_res.marks,
                                                ),
                                            );
                                            Some(som_res.annotated_bytes)
                                        } else {
                                            Some(
                                                prepare_compact_jpeg(
                                                    &captured.decoded,
                                                    MAX_VISION_IMAGE_WIDTH,
                                                    DEFAULT_VISION_JPEG_QUALITY,
                                                )
                                                .map(|e| e.bytes)
                                                .unwrap_or(captured.png_bytes),
                                            )
                                        }
                                    } else {
                                        Some(
                                            prepare_compact_jpeg(
                                                &captured.decoded,
                                                MAX_VISION_IMAGE_WIDTH,
                                                DEFAULT_VISION_JPEG_QUALITY,
                                            )
                                            .map(|e| e.bytes)
                                            .unwrap_or(captured.png_bytes),
                                        )
                                    }
                                }
                            }
                            Err(_) => Some(raw_png),
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                let desktop_apps_context = if force_apps_context || round > 1 {
                    force_apps_context = false;
                    self.build_planner_apps_context().await
                } else {
                    None
                };

                let round_cancel = run_cancel.child_token();
                let req_ctx = PlannerRequestContext {
                    goal: required
                        .map(|text| format!("{} (until: {text})", params.goal))
                        .unwrap_or_else(|| params.goal.clone()),
                    snapshot_text: snap.compact_text.clone(),
                    round,
                    max_rounds,
                    history_summary: history_summary.clone(),
                    screenshot_png,
                    use_responses_api: params.use_responses_api,
                    window_geometry_note,
                    desktop_apps_context,
                };

                // Reset takeover cursor baseline before waiting for LLM network latency so normal
                // user mouse movement while waiting for the planner never false-fires before step 0.
                if steps_out.is_empty() {
                    takeover.reset();
                }

                let mut rx = match self.planner.start_stream(
                    &norm_session,
                    &cfg_snapshot.planner,
                    &resolved,
                    req_ctx,
                    round_cancel.clone(),
                ) {
                    Ok(rx) => rx,
                    Err(e) => {
                        final_status = "planner-error".to_string();
                        final_reason = Some(e.to_string());
                        break;
                    }
                };

                let mut burst_done = false;
                let deadline = tokio::time::Instant::now()
                    + Duration::from_millis(cfg_snapshot.planner.timeout_ms);

                let mut overhead = 0;
                let mut replan_reason: Option<String> = None;

                loop {
                    let ev = tokio::select! {
                        biased;
                        _=run_cancel.cancelled()=>{final_status="aborted".into();round_cancel.cancel();break 'rounds},
                        _=tokio::time::sleep_until(deadline)=>{final_status="timeout".into();round_cancel.cancel();break 'rounds},
                        ev=rx.recv()=>match ev{Some(ev)=>ev,None=>break},
                    };
                    if run_cancel.is_cancelled() {
                        round_cancel.cancel();
                        final_status = "aborted".to_string();
                        final_reason = Some("aborted by emergency stop".to_string());
                        break 'rounds;
                    }

                    match ev {
                        PlannerStreamEvent::Ready { queued, startup } => {
                            queue_ms += queued;
                            startup_ms += startup;
                            overhead = queued + startup;
                        }
                        PlannerStreamEvent::FirstToken { elapsed_ms } => {
                            model_first_chunk_ms.push(elapsed_ms.saturating_sub(overhead));
                            inference_ms += elapsed_ms.saturating_sub(overhead);
                            if first_token_ms.is_none() {
                                first_token_ms = Some(elapsed_ms);
                            }
                        }
                        PlannerStreamEvent::ParseWarning { error, .. } => {
                            round_cancel.cancel();
                            replan_reason = Some(format!(
                                "Invalid command: {error}. Regenerate using fresh targets."
                            ));
                            break;
                        }
                        PlannerStreamEvent::Error(err) => {
                            if !recovered
                                && steps_out.is_empty()
                                && round < max_rounds
                                && !run_cancel.is_cancelled()
                                && resolved.provider == PlannerProvider::AntigravityCli
                                && (err.contains("exited")
                                    || err.contains("stdin")
                                    || err.contains("stdout"))
                            {
                                recovered = true;
                                replan_reason = Some(
                                    "Planner connection lost before dispatch; reconnect once"
                                        .into(),
                                );
                                break;
                            }
                            if !round_cancel.is_cancelled() {
                                final_status = "planner-error".to_string();
                                final_reason = Some(err);
                                break 'rounds;
                            }
                        }
                        PlannerStreamEvent::StreamFinished { .. } => {
                            break;
                        }
                        PlannerStreamEvent::Command { command, .. } => {
                            match &command {
                                DslCommand::Done { summary } => {
                                    final_summary = summary.clone();
                                    burst_done = true;
                                    completed = true;
                                    // Do NOT cancel round_cancel on clean `done`: dropping `rx`
                                    // allows persistent warm `agy` sessions to drain `result`
                                    // and remain warm for Turn 2+.
                                    break;
                                }
                                DslCommand::Refresh => {
                                    replan_reason = Some("planner requested refresh".to_string());
                                    break;
                                }
                                DslCommand::Vision
                                    if cfg_snapshot.planner.enable_vision_fallback =>
                                {
                                    request_vision_next = true;
                                    vision_upgrades += 1;
                                    let _ = self.events_tx.send(EngineEvent::VisionUpgrade {
                                        run_id: run_id.clone(),
                                        round,
                                        reason: "planner emitted `vision`".to_string(),
                                        at_ms: now_ms(),
                                    });
                                    replan_reason = Some("vision upgrade requested".to_string());
                                    break;
                                }
                                _ => {}
                            }

                            if let Some(msg) = takeover
                                .check_or_prime_for_mode(mode, &*self.driver, &cfg_snapshot.safety)
                                .await
                            {
                                round_cancel.cancel();
                                final_status = "yielded_to_human".to_string();
                                final_reason = Some(msg);
                                break 'rounds;
                            }

                            let idx = steps_out.len();
                            let t_step = Instant::now();
                            if command.mutates_ui()
                                && snap.frame != burst_snapshot.frame
                                && !current_target(&command, &burst_snapshot, &snap)
                            {
                                round_cancel.cancel();
                                replan_reason = Some(
                                    "Target changed between commands; re-resolve on fresh frame"
                                        .into(),
                                );
                                break;
                            }
                            let outcome = self
                                .checked_task_step(
                                    &gate,
                                    &mut proof,
                                    &command,
                                    idx,
                                    &snap,
                                    &mut takeover,
                                )
                                .await;
                            let elapsed = t_step.elapsed().as_millis() as u64;

                            if outcome.status == "ok" {
                                dispatch_ms += elapsed;
                                if first_input_ms.is_none() {
                                    first_input_ms = Some(total_t0.elapsed().as_millis() as u64);
                                }
                            }
                            self.emit_step(&run_id, &outcome);
                            self.emit_overlay_hud_status(
                                Some(&run_id),
                                if mode == ExecutionMode::Preview {
                                    "preview"
                                } else {
                                    "running"
                                },
                                &format!("{} {}", outcome.verb, outcome.target),
                                total_t0.elapsed().as_millis() as u64,
                                active_planner_provider.as_deref(),
                            );
                            if outcome.status == "error" {
                                history_summary.push(format!(
                                    "{} {} -> error: {}",
                                    outcome.verb,
                                    outcome.target,
                                    outcome.detail.as_deref().unwrap_or("action failed")
                                ));
                            } else {
                                history_summary.push(format!(
                                    "{} {} -> {}{}",
                                    outcome.verb,
                                    outcome.target,
                                    outcome.status,
                                    if outcome.verb == "find" {
                                        format!(
                                            " ({})",
                                            outcome.detail.as_deref().unwrap_or("missing result")
                                        )
                                    } else {
                                        String::new()
                                    }
                                ));
                            }

                            let status_copy = outcome.status.clone();
                            let detail_copy = outcome.detail.clone();
                            let verb_copy = outcome.verb.clone();
                            let target_copy = outcome.target.clone();
                            steps_out.push(outcome);

                            if !matches!(status_copy.as_str(), "ok" | "preview" | "error") {
                                round_cancel.cancel();
                                final_status = status_copy;
                                final_reason = detail_copy;
                                break 'rounds;
                            }

                            // Layer 1 multi-round self-correction: if a planned action errored
                            // (e.g. app or element not found), cancel the rest of the current burst,
                            // refresh apps + UI snapshot, and let the next round self-correct!
                            if status_copy == "error" {
                                if round < max_rounds && mode != ExecutionMode::Preview {
                                    if matches!(command, DslCommand::Find { .. })
                                        && cfg_snapshot.planner.enable_vision_fallback
                                    {
                                        request_vision_next = true;
                                        vision_upgrades += 1;
                                    }
                                    round_cancel.cancel();
                                    force_apps_context = true;
                                    if let Ok(raw_next) = self
                                        .driver
                                        .observe_tree(&effective_selector, obs_opts.clone())
                                        .await
                                    {
                                        snap = Snapshot::from_raw(&raw_next, None);
                                        reads += 1;
                                    }
                                    replan_reason = Some(format!(
                                        "step `{verb_copy} {target_copy}` failed ({}); self-correcting with refreshed UI & apps context",
                                        detail_copy.as_deref().unwrap_or("error")
                                    ));
                                    break;
                                } else {
                                    final_status = "error".to_string();
                                    final_reason = detail_copy;
                                    break 'rounds;
                                }
                            }
                            if mode != ExecutionMode::Preview
                                && (command.mutates_ui()
                                    || matches!(
                                        command,
                                        DslCommand::Wait { .. } | DslCommand::WaitFor { .. }
                                    ))
                            {
                                let post_action = Instant::now();
                                self.invalidate_task_frame(&snap, &norm_session).await;
                                // Fast event-driven UI settle + drift/modal interrupt detection!
                                if let Some(w) = &watch {
                                    let _ = tokio::time::timeout(
                                        Duration::from_millis(25),
                                        w.notify.notified(),
                                    )
                                    .await;
                                }
                                if let Ok(raw_next) = self
                                    .driver
                                    .observe_tree(&effective_selector, obs_opts.clone())
                                    .await
                                {
                                    let next_snap = Snapshot::from_raw(&raw_next, None);
                                    reads += 1;
                                    let diff = snap.diff(&next_snap);
                                    let window_changed =
                                        next_snap.window.window_id != snap.window.window_id;
                                    let initial_url = snap.url.clone();
                                    let mut confirmed = next_snap;
                                    let mismatch = self
                                        .verify_task_write(
                                            &gate,
                                            &snap,
                                            &mut confirmed,
                                            &command,
                                            &mut reads,
                                        )
                                        .await;
                                    snap = confirmed;
                                    if let Some(detail) = mismatch {
                                        verification_ms += post_action.elapsed().as_millis() as u64;
                                        round_cancel.cancel();
                                        final_status = "unverified-write".into();
                                        final_reason = Some(detail);
                                        break 'rounds;
                                    }
                                    verification_ms += post_action.elapsed().as_millis() as u64;
                                    // Unexpected modal dialog or window switch mid-stream -> interrupt stream & replan immediately!
                                    if diff.modal_appeared {
                                        round_cancel.cancel();
                                        replan_reason = Some(
                                            "unexpected modal dialog appeared mid-stream"
                                                .to_string(),
                                        );
                                        break;
                                    }
                                    if (goal.comment() && Binding::of(&snap) != initial)
                                        || window_changed
                                        || snap.app.pid != initial.pid
                                    {
                                        round_cancel.cancel();
                                        final_status = "target-changed".into();
                                        break 'rounds;
                                    }
                                    if snap.url.as_ref() != initial_url.as_ref()
                                        && goal != Goal::Video
                                    {
                                        round_cancel.cancel();
                                        replan_reason =
                                            Some("target window changed mid-stream".to_string());
                                        break;
                                    }
                                } else {
                                    round_cancel.cancel();
                                    final_status = "observation-failed".into();
                                    break 'rounds;
                                }
                            }
                        }
                    }
                }

                if burst_done || mode == ExecutionMode::Preview {
                    break;
                }

                if !burst_done && mode != ExecutionMode::Preview {
                    self.invalidate_task_frame(&snap, &norm_session).await;
                    match self
                        .driver
                        .observe_tree(&effective_selector, obs_opts.clone())
                        .await
                    {
                        Ok(raw) => {
                            let fresh = Snapshot::from_raw(&raw, None);
                            reads += 1;
                            if fresh.app.pid != initial.pid
                                || fresh.window.window_id != initial.window
                                || (goal.comment() && Binding::of(&fresh) != initial)
                            {
                                final_status = "target-changed".into();
                                break;
                            }
                            snap = fresh;
                        }
                        Err(e) => {
                            final_status = "observation-failed".into();
                            final_reason = Some(e.to_string());
                            break;
                        }
                    }
                }
                if let Some(reason) = replan_reason {
                    history_summary.push(format!("replan after round {round}: {reason}"));
                    let _ = self.events_tx.send(EngineEvent::Replan {
                        run_id: run_id.clone(),
                        round: round + 1,
                        reason,
                        at_ms: now_ms(),
                    });
                }

                if snap.frame == start_frame {
                    consecutive_no_progress += 1;
                    if consecutive_no_progress >= 3 {
                        final_status = "unverified".into();
                        final_reason = Some("No visible progress after refresh".into());
                        break;
                    }
                    if consecutive_no_progress >= 2
                        && !request_vision_next
                        && cfg_snapshot.planner.enable_vision_fallback
                    {
                        request_vision_next = true;
                        vision_upgrades += 1;
                        let _ = self.events_tx.send(EngineEvent::VisionUpgrade {
                            run_id: run_id.clone(),
                            round: round + 1,
                            reason: "consecutive no-progress rounds; upgrading to vision"
                                .to_string(),
                            at_ms: now_ms(),
                        });
                    }
                } else {
                    consecutive_no_progress = 0;
                }
            }
        }

        let verification_start = Instant::now();
        // AX notifications can arrive before a browser has mounted its new DOM.
        // Poll only for the requested evidence, never repeat the click.
        if final_status == "ok"
            && !local_fast_path
            && matches!(goal, Goal::Video | Goal::Panel)
            && steps_out
                .iter()
                .any(|s| s.verb == "invoke" && s.status == "ok")
        {
            let budget = if goal == Goal::Video { 4500 } else { 2500 };
            while verification_start.elapsed() < Duration::from_millis(budget) {
                if snap.window.window_id != initial.window
                    || snap.app.pid != initial.pid
                    || (goal == Goal::Panel && Binding::of(&snap) != initial)
                {
                    final_status = "target-changed".into();
                    break;
                }
                if (goal == Goal::Video
                    && Binding::of(&snap).video()
                    && Binding::of(&snap) != initial)
                    || (goal == Goal::Panel && editor(&snap).is_some())
                {
                    break;
                }
                tokio::select! {
                    _=run_cancel.cancelled()=>break,
                    _=tokio::time::sleep(Duration::from_millis(65))=>{}
                }
                let Ok(raw) = self
                    .driver
                    .observe_tree(&effective_selector, obs_opts.clone())
                    .await
                else {
                    final_status = "observation-failed".into();
                    break;
                };
                snap = Snapshot::from_raw(&raw, None);
                reads += 1;
            }
        }
        let ActionEvidence {
            filled,
            miss,
            receipt_before,
            sent,
            first_action_ms,
            reads: preflight_reads,
        } = proof;
        reads += preflight_reads;
        let mut completion = None;
        if final_status == "ok"
            && let Some(until) = required
        {
            // A model cannot satisfy an explicit postcondition by simply saying done.
            match self
                .driver
                .observe_tree(&effective_selector, obs_opts.clone())
                .await
            {
                Ok(raw) => {
                    snap = Snapshot::from_raw(&raw, None);
                    reads += 1;
                    if snap.app.pid != initial.pid
                        || snap.window.window_id != initial.window
                        || (old_receipt && first_action_ms.is_some())
                        || !snap.elements.iter().any(|e| {
                            !e.secure
                                && (e.label.contains(until)
                                    || e.value.as_ref().is_some_and(|v| v.contains(until)))
                        })
                    {
                        final_status = "unverified".into();
                        final_reason = Some("Expected UI evidence was absent".into());
                    }
                }
                Err(_) => final_status = "observation-failed".into(),
            }
        }
        if final_status == "ok" && focus.preserved(&*self.driver).await == Some(false) {
            final_status = "yielded_to_human".into();
            final_reason = Some(focus.reason().into());
        }
        if run_cancel.is_cancelled() {
            final_status = "aborted".into();
        }
        if final_status == "ok" {
            let same = Binding::of(&snap) == initial;
            let value_matches = editor(&snap).is_some_and(|e| {
                e.value.as_ref() == filled.as_ref()
                    || (e.label.is_empty()
                        && e.value.as_deref().and_then(|v| v.strip_suffix('\n'))
                            == filled.as_deref())
            });
            let wrote = filled.is_some();
            let general_proof = steps_out.iter().any(|step| {
                step.status == "ok"
                    && (!matches!(step.verb.as_str(), "find" | "wait" | "refresh" | "vision")
                        || step.verb == "find" && local_fast_path)
            });
            let stage = match goal {
                Goal::Manage
                    if snap.app.pid == initial.pid
                        && snap.window.window_id == initial.window
                        && managed(&snap) =>
                {
                    "verified"
                }
                Goal::Video if evidence::video_ready(&snap, &initial) && general_proof => {
                    self.task_bindings
                        .lock()
                        .await
                        .insert(norm_session.clone(), Binding::of(&snap));
                    "verified"
                }
                Goal::Panel if same && panel_open(&snap) => {
                    if editor(&snap).is_none() {
                        final_summary = Some("评论区已打开，尚未确认可写的评论框".into());
                    }
                    "verified"
                }
                Goal::Draft if final_summary.as_ref().is_some_and(|v| !v.trim().is_empty()) => {
                    let text = final_summary.as_deref().unwrap_or_default();
                    if !text.contains(['\n', '\r']) && text.chars().count() <= 500 {
                        self.drafts
                            .lock()
                            .await
                            .insert(norm_session.clone(), (initial.clone(), text.to_string()));
                    }
                    "draft"
                }
                Goal::Fill if same && wrote && value_matches => "filled",
                Goal::Send
                    if same
                        && sent
                        && wrote
                        && !receipt_before
                        && editor(&snap).is_some_and(|e| e.value.as_deref() == Some(""))
                        && snap.elements.iter().any(|e| {
                            e.role == "AXStaticText" && Some(&e.label) == filled.as_ref()
                        }) =>
                {
                    "verified"
                }
                Goal::Send if sent => "sent-unverified",
                Goal::General if required.is_some() && completed && !miss => "verified",
                Goal::General if completed && general_proof && !miss => "executed",
                _ => "unverified",
            };
            completion = Some(stage.to_string());
            if matches!(stage, "draft" | "sent-unverified" | "unverified") {
                final_status = stage.into();
                final_reason = Some(
                    match stage {
                        "draft" => "Draft only; no input or send",
                        "sent-unverified" => "Submission attempted; verify manually before retry",
                        _ => "Goal lacks evidence; no verified result",
                    }
                    .into(),
                );
            }
        }
        if goal == Goal::Fill
            && (protected || pending.is_some())
            && mode != ExecutionMode::Preview
            && matches!(final_status.as_str(), "unverified" | "target-unverified")
            && filled.is_none()
            && Binding::of(&snap) == initial
        {
            final_status = "target-unverified".into();
            let detail = if let Some(field) = editor(&snap) {
                if !evidence::empty(&snap, field) {
                    "评论框已有草稿或无法确认是否为空，未覆盖"
                } else {
                    final_status = "unverified".into();
                    "评论框已就绪，请提供确切评论内容或项目地址"
                }
            } else if panel_open(&snap) {
                "评论区已打开，尚未确认唯一可写的评论框"
            } else {
                "未找到唯一的评论入口或编辑框"
            };
            final_reason = Some(format!("{detail}，未发送"));
            if editor(&snap).is_none() || requested_text.is_none() {
                self.pending_comments.lock().await.insert(
                    norm_session.clone(),
                    PendingComment {
                        binding: initial.clone(),
                        at: Instant::now(),
                        text: requested_text,
                    },
                );
            }
        }
        verification_ms += verification_start.elapsed().as_millis() as u64;
        if !matches!(final_status.as_str(), "ok" | "draft" | "preview") {
            final_summary = None;
        }
        let steps_dispatched = steps_out.iter().filter(|s| s.status == "ok").count();
        let telemetry = RunTelemetry {
            observe_ms,
            first_token_ms,
            first_input_ms,
            dispatch_ms,
            total_ms: total_t0.elapsed().as_millis() as u64,
            steps_dispatched,
            reads,
            planner_rounds,
            vision_upgrades,
            local_fast_path,
            queue_ms,
            startup_ms,
            inference_ms,
            voice_queue_ms: params.voice_queue_ms,
            model_first_chunk_ms,
            verification_ms,
            first_action_ms,
            completion,
        };

        if !is_nested {
            let record = RunRecord {
                run_id: run_id.clone(),
                op: "task".to_string(),
                mode,
                goal: params.goal.clone(),
                app: Some(snap.app.name.clone()),
                status: final_status.clone(),
                reason: final_reason.clone(),
                started_at_ms,
                finished_at_ms: now_ms(),
                telemetry: telemetry.clone(),
                steps: steps_out.clone(),
            };
            self.finish_active_run(record).await;
            if mode != ExecutionMode::Background {
                self.emit_overlay_hud_status(
                    Some(&run_id),
                    if matches!(final_status.as_str(), "ok" | "preview") {
                        "done"
                    } else if final_status == "aborted" {
                        "stopped"
                    } else {
                        "error"
                    },
                    final_summary
                        .as_deref()
                        .or(final_reason.as_deref())
                        .unwrap_or(&final_status),
                    telemetry.total_ms,
                    active_planner_provider.as_deref().or(if local_fast_path {
                        Some("local")
                    } else {
                        None
                    }),
                );
                self.emit_overlay_clear("run_finished");
            }
        }

        Ok((
            TaskResult {
                session: Some(norm_session.clone()),
                run_id,
                status: final_status,
                mode,
                goal: params.goal,
                summary: final_summary,
                frame: snap.frame.clone(),
                steps: steps_out,
                telemetry,
                planner_provider: active_planner_provider,
                vision_note,
                reason: final_reason,
            },
            snap,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_single_command_in_run_for_session(
        &self,
        session: &str,
        index: usize,
        cmd: &DslCommand,
        snap: &Snapshot,
        mode: ExecutionMode,
        safety_cfg: &crate::config::SafetyConfig,
        allow_risky: bool,
        takeover: &mut HumanTakeoverGuard,
        run_id: &str,
        cancel: &CancellationToken,
        checked_element: Option<IndexedElement>,
        focus: Option<&super::focus::FocusWatch>,
    ) -> StepOutcome {
        let t0 = Instant::now();
        let verb = cmd.verb_name().to_string();

        // Resolve SoM mark `#N` or frame-bound `frame:<id>:#<N>` handle if applicable
        let recovered_button = checked_element.is_some()
            && matches!(
                cmd,
                DslCommand::ClickFrameNode {
                    kind: ClickSpec::Single,
                    ..
                }
            );
        let mut frame_handle_error: Option<String> = None;
        let (frame_resolved_elem, resolved_som_mark): (Option<IndexedElement>, Option<SomMark>) =
            match cmd {
                _ if recovered_button => (checked_element.clone(), None),
                DslCommand::ClickMark { mark_id, .. } | DslCommand::MoveMark { mark_id } => {
                    match self
                        .resolve_frame_or_mark_handle(session, snap, None, *mark_id)
                        .await
                    {
                        Ok((el, mark, _)) => (el, mark),
                        Err(e) => {
                            frame_handle_error = Some(e.to_string());
                            (None, None)
                        }
                    }
                }
                DslCommand::ClickFrameNode {
                    frame_id, node_id, ..
                }
                | DslCommand::MoveFrameNode { frame_id, node_id } => {
                    match self
                        .resolve_frame_or_mark_handle(session, snap, Some(frame_id), *node_id)
                        .await
                    {
                        Ok((el, mark, _)) => (el, mark),
                        Err(e) => {
                            frame_handle_error = Some(e.to_string());
                            (None, None)
                        }
                    }
                }
                _ => (None, None),
            };

        // Resolve AX element if command targets a label/#id
        let target_label = match cmd {
            DslCommand::Fill { target, .. }
            | DslCommand::Set { target, .. }
            | DslCommand::Check { target }
            | DslCommand::Uncheck { target }
            | DslCommand::Invoke { target }
            | DslCommand::TypeTarget { target, .. } => target.clone(),
            DslCommand::Menu { path } => path.join(" > "),
            DslCommand::Click { x, y, .. } => format!("{x},{y}"),
            DslCommand::ClickMark { mark_id, .. } => resolved_som_mark
                .as_ref()
                .filter(|m| !m.label.is_empty())
                .map(|m| format!("#{mark_id} ({})", m.label))
                .unwrap_or_else(|| format!("#{mark_id}")),
            DslCommand::ClickFrameNode {
                frame_id, node_id, ..
            } => frame_resolved_elem
                .as_ref()
                .filter(|e| !e.label.is_empty())
                .map(|e| format!("frame:{frame_id}:#{node_id} ({})", e.label))
                .unwrap_or_else(|| format!("frame:{frame_id}:#{node_id}")),
            DslCommand::Move { x, y } => format!("{x},{y}"),
            DslCommand::MoveMark { mark_id } => resolved_som_mark
                .as_ref()
                .filter(|m| !m.label.is_empty())
                .map(|m| format!("#{mark_id} ({})", m.label))
                .unwrap_or_else(|| format!("#{mark_id}")),
            DslCommand::MoveFrameNode { frame_id, node_id } => frame_resolved_elem
                .as_ref()
                .filter(|e| !e.label.is_empty())
                .map(|e| format!("frame:{frame_id}:#{node_id} ({})", e.label))
                .unwrap_or_else(|| format!("frame:{frame_id}:#{node_id}")),
            DslCommand::MoveTarget { target } => target.clone(),
            DslCommand::Launch { app } => app.clone(),
            DslCommand::OpenUrl { app, url } => app
                .as_deref()
                .map(|a| format!("{a} -> {url}"))
                .unwrap_or_else(|| url.clone()),
            DslCommand::Hold { x, y, .. } => format!("{x},{y}"),
            DslCommand::Drag { x1, y1, x2, y2 } => format!("{x1},{y1}->{x2},{y2}"),
            DslCommand::Scroll { x, y, dx, dy } => format!("{x},{y} ({dx},{dy})"),
            DslCommand::Type { .. } => "focused".to_string(),
            DslCommand::Paste { .. } | DslCommand::PasteJson { .. } => "clipboard".to_string(),
            DslCommand::Key { chord } => chord.clone(),
            DslCommand::ReplaceLines { old_line, .. } => old_line.clone(),
            DslCommand::Focus { target } => {
                target.clone().unwrap_or_else(|| snap.window.title.clone())
            }
            DslCommand::Find { query } => query.clone(),
            DslCommand::Wait { expect, ms } => expect.clone().unwrap_or_else(|| format!("{ms}ms")),
            DslCommand::WaitFor { pattern, .. } => pattern.clone(),
            DslCommand::Expect { text } => text.clone(),
            DslCommand::Vision | DslCommand::Refresh | DslCommand::Done { .. } => String::new(),
        };

        let (owned_resolved_elem, resolved_ocr_match) = match cmd {
            _ if checked_element.is_some() => (checked_element, None),
            DslCommand::Invoke { target } | DslCommand::MoveTarget { target } => {
                if let Some((fid, nid)) = parse_frame_node_ref(target) {
                    match self
                        .resolve_frame_or_mark_handle(session, snap, Some(&fid), nid)
                        .await
                    {
                        Ok((el, _, _)) => (el, None),
                        Err(e) => {
                            frame_handle_error = Some(e.to_string());
                            (None, None)
                        }
                    }
                } else {
                    self.resolve_target_with_deep_ax_and_ocr(session, snap, target, true)
                        .await
                }
            }
            DslCommand::Fill { target, .. }
            | DslCommand::Set { target, .. }
            | DslCommand::Check { target }
            | DslCommand::Uncheck { target }
            | DslCommand::TypeTarget { target, .. } => {
                if let Some((fid, nid)) = parse_frame_node_ref(target) {
                    match self
                        .resolve_frame_or_mark_handle(session, snap, Some(&fid), nid)
                        .await
                    {
                        Ok((el, _, _)) => (el, None),
                        Err(e) => {
                            frame_handle_error = Some(e.to_string());
                            (None, None)
                        }
                    }
                } else {
                    self.resolve_target_with_deep_ax_and_ocr(session, snap, target, false)
                        .await
                }
            }
            DslCommand::ClickMark { .. }
            | DslCommand::MoveMark { .. }
            | DslCommand::ClickFrameNode { .. }
            | DslCommand::MoveFrameNode { .. } => (frame_resolved_elem, None),
            DslCommand::Focus { target: Some(t) } => {
                if let Some((fid, nid)) = parse_frame_node_ref(t) {
                    match self
                        .resolve_frame_or_mark_handle(session, snap, Some(&fid), nid)
                        .await
                    {
                        Ok((el, _, _)) => (el, None),
                        Err(e) => {
                            frame_handle_error = Some(e.to_string());
                            (None, None)
                        }
                    }
                } else {
                    self.resolve_target_with_deep_ax_and_ocr(session, snap, t, false)
                        .await
                }
            }
            DslCommand::ReplaceLines { .. } => (snap.find_editable_text_area().cloned(), None),
            _ => (None, None),
        };
        let resolved_elem = owned_resolved_elem.as_ref();

        let target_bounds = resolved_elem.and_then(|e| e.bounds).or_else(|| {
            resolved_som_mark.as_ref().map(|m| {
                let (cx, cy) = snap.window.bounds.denormalize(m.center_x, m.center_y);
                Rect {
                    x: cx - 24.0,
                    y: cy - 16.0,
                    width: 48.0,
                    height: 32.0,
                }
            })
        });

        // Emit target highlight + pointer glide ONLY outside `background` mode!
        if mode != ExecutionMode::Background
            && let Some(el) = resolved_elem
            && let Some(rect) = el.bounds
        {
            self.emit_overlay_target_highlight(snap.window.window_id, rect, &el.label, &el.role);
            let (cx, cy) = rect.center();
            self.emit_overlay_pointer_move(
                Some(snap.window.window_id),
                cx,
                cy,
                Some(&el.label),
                if mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    &verb
                },
            );
        }

        // Safety gate (+ v0.3 interactive approval broker when enabled and SSE client connected)
        match evaluate_command_safety(cmd, resolved_elem, mode, safety_cfg, allow_risky) {
            SafetyDecision::PreviewOnly { reason } => {
                if let Some(ref err_msg) = frame_handle_error {
                    return StepOutcome {
                        index,
                        verb,
                        target: target_label,
                        status: "error".to_string(),
                        detail: Some(err_msg.clone()),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        route: Some("preview".to_string()),
                        background_unavailable: None,
                        hint: None,
                    };
                }
                if let DslCommand::Launch { app } = cmd {
                    let (resolved_target, note) = match self
                        .launch_nested(
                            LaunchParams {
                                app: app.clone(),
                                session: Some(session.to_string()),
                                mode: Some(ExecutionMode::Preview),
                                via_dock: None,
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(lres) => (lres.resolved_name, lres.detail.unwrap_or(reason)),
                        Err(e) => (target_label, e.to_string()),
                    };
                    return StepOutcome {
                        index,
                        verb,
                        target: resolved_target,
                        status: "preview".to_string(),
                        detail: Some(note),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        route: Some("preview".to_string()),
                        background_unavailable: None,
                        hint: None,
                    };
                }
                if let DslCommand::OpenUrl { app, url } = cmd {
                    let target_app = app.clone().unwrap_or_else(|| {
                        if snap.app.name.trim().is_empty() {
                            "Google Chrome".to_string()
                        } else {
                            snap.app.name.clone()
                        }
                    });
                    return StepOutcome {
                        index,
                        verb,
                        target: format!("{target_app} -> {url}"),
                        status: "preview".to_string(),
                        detail: Some(format!(
                            "preview: would open URL \"{url}\" in \"{target_app}\" via /usr/bin/open -a"
                        )),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        route: Some("preview".to_string()),
                        background_unavailable: None,
                        hint: None,
                    };
                }
                if let DslCommand::WaitFor {
                    pattern,
                    timeout_ms,
                } = cmd
                {
                    return StepOutcome {
                        index,
                        verb,
                        target: pattern.clone(),
                        status: "preview".to_string(),
                        detail: Some(format!(
                            "preview: would wait up to {timeout_ms}ms for \"{pattern}\""
                        )),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        route: Some("preview".to_string()),
                        background_unavailable: None,
                        hint: None,
                    };
                }
                let target_note = resolved_elem
                    .map(|e| {
                        if let Some(m) = resolved_ocr_match.as_ref() {
                            format!(
                                "resolved #ocr{} ({}) \"{}\" via ocr -> ({:.0},{:.0}) [bounds={:.0},{:.0},{:.0}x{:.0}]",
                                e.id,
                                e.short_role,
                                m.matched_text,
                                m.center_x,
                                m.center_y,
                                m.bounds.x,
                                m.bounds.y,
                                m.bounds.width,
                                m.bounds.height
                            )
                        } else if let Some(b) = e.bounds {
                            let (cx, cy) = b.center();
                            format!(
                                "resolved #{} ({}) \"{}\" at {} -> ({cx:.0},{cy:.0}) [bounds={:.0},{:.0},{:.0}x{:.0}]",
                                e.id, e.short_role, e.label, e.path, b.x, b.y, b.width, b.height
                            )
                        } else {
                            format!("resolved #{} ({}) at {}", e.id, e.short_role, e.path)
                        }
                    })
                    .or_else(|| {
                        resolved_som_mark.as_ref().map(|m| {
                            format!(
                                "resolved SoM #{} ({}) at normalized ({},{})",
                                m.id, m.label, m.center_x, m.center_y
                            )
                        })
                    })
                    .unwrap_or(reason);
                return StepOutcome {
                    index,
                    verb,
                    target: target_label,
                    status: "preview".to_string(),
                    detail: Some(target_note),
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                    route: Some("preview".to_string()),
                    background_unavailable: None,
                    hint: None,
                };
            }
            SafetyDecision::Block { code, reason } => {
                if safety_cfg.interactive_approval
                    && is_approvable_block_code(&code)
                    && self.sse_subscriber_count() > 0
                {
                    let action_summary = format!("{verb} {target_label}").trim().to_string();
                    match self
                        .request_interactive_approval(
                            run_id,
                            &action_summary,
                            &code,
                            &reason,
                            snap,
                            target_bounds,
                            safety_cfg.approval_timeout_ms,
                            cancel,
                        )
                        .await
                    {
                        Ok(ApprovalDecision::Allow) => {
                            let selector = TargetSelector {
                                pid: Some(snap.app.pid),
                                window_id: Some(snap.window.window_id),
                                ..Default::default()
                            };
                            if !self
                                .driver
                                .observe_tree(&selector, ObserveOptions::default())
                                .await
                                .is_ok_and(|r| {
                                    current_target(cmd, snap, &Snapshot::from_raw(&r, None))
                                })
                            {
                                return StepOutcome {
                                    index,
                                    verb,
                                    target: target_label,
                                    status: "target-changed".into(),
                                    detail: Some("Target changed during approval".into()),
                                    elapsed_ms: t0.elapsed().as_millis() as u64,
                                    route: None,
                                    background_unavailable: None,
                                    hint: None,
                                };
                            }
                        }
                        Ok(ApprovalDecision::Deny) => {
                            return StepOutcome {
                                index,
                                verb,
                                target: target_label,
                                status: "approval_denied".to_string(),
                                detail: Some(format!("User denied risky action: {reason}")),
                                elapsed_ms: t0.elapsed().as_millis() as u64,
                                route: None,
                                background_unavailable: None,
                                hint: None,
                            };
                        }
                        Err(status_code) => {
                            let detail = if status_code == "aborted" {
                                "Approval aborted by emergency stop".to_string()
                            } else {
                                format!(
                                    "Risk approval timed out after {}ms: {reason}",
                                    safety_cfg.approval_timeout_ms
                                )
                            };
                            return StepOutcome {
                                index,
                                verb,
                                target: target_label,
                                status: status_code,
                                detail: Some(detail),
                                elapsed_ms: t0.elapsed().as_millis() as u64,
                                route: None,
                                background_unavailable: None,
                                hint: None,
                            };
                        }
                    }
                } else {
                    let is_bg_unavail = code == "background_unavailable";
                    return StepOutcome {
                        index,
                        verb,
                        target: target_label,
                        status: code,
                        detail: Some(reason.clone()),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        route: if is_bg_unavail {
                            Some("background_guard".to_string())
                        } else {
                            None
                        },
                        background_unavailable: is_bg_unavail.then_some(true),
                        hint: is_bg_unavail.then_some(reason),
                    };
                }
            }
            SafetyDecision::Allow => {}
        }

        let pid_opt = if mode == ExecutionMode::Background {
            Some(snap.app.pid)
        } else {
            None
        };

        // P0-3: Safe focus/raise ONLY for `drive` mode pointer actions! NEVER in `background` mode!
        if mode == ExecutionMode::Drive
            && matches!(
                cmd,
                DslCommand::Click { .. }
                    | DslCommand::ClickMark { .. }
                    | DslCommand::ClickFrameNode { .. }
                    | DslCommand::Drag { .. }
                    | DslCommand::Scroll { .. }
                    | DslCommand::Hold { .. }
            )
        {
            self.ensure_window_raised_for_drive_pointer(snap, mode)
                .await;
        }

        let mut step_route: Option<String> = Some(if mode == ExecutionMode::Background {
            "background_ax".to_string()
        } else {
            "foreground_hid".to_string()
        });
        let mut step_hint: Option<String> = None;

        if cancel.is_cancelled() {
            return StepOutcome {
                index,
                verb,
                target: target_label,
                status: "aborted".into(),
                detail: None,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                route: None,
                background_unavailable: None,
                hint: None,
            };
        }
        let exec_res: Result<Option<String>, PlatformError> = if let Some(err_msg) =
            frame_handle_error
        {
            Err(PlatformError::ElementNotFound(err_msg))
        } else {
            match cmd {
                DslCommand::Fill { value, .. } | DslCommand::Set { value, .. } => {
                    if let Some(el) = resolved_elem {
                        if mode == ExecutionMode::Background {
                            let _ = self.driver.ax_set_focused(&snap.window, &el.path).await;
                            match self
                                .driver
                                .ax_set_value(&snap.window, &el.path, value)
                                .await
                            {
                                Ok(()) => {
                                    step_route = Some("background_ax".to_string());
                                    Ok(Some(format!("set #{}={}", el.id, el.path)))
                                }
                                Err(e)
                                    if ax_only()
                                        || cancel.is_cancelled()
                                        || editor(snap).is_some_and(|v| v.path == el.path)
                                        || snap.url.is_some() =>
                                {
                                    Err(e)
                                }
                                Err(_) => {
                                    step_route = Some("background_pid_event".to_string());
                                    self.driver.type_text(value, pid_opt).await.map(|()| {
                                        Some(format!(
                                            "typed into #{} via background_pid_event",
                                            el.id
                                        ))
                                    })
                                }
                            }
                        } else {
                            self.driver
                                .ax_set_value(&snap.window, &el.path, value)
                                .await
                                .map(|()| Some(format!("set #{}={}", el.id, el.path)))
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Check { .. } => {
                    if let Some(el) = resolved_elem {
                        if mode != ExecutionMode::Background
                            && let Some(rect) = el.bounds
                        {
                            let (cx, cy) = rect.center();
                            self.emit_overlay_click_ripple(
                                Some(snap.window.window_id),
                                cx,
                                cy,
                                "left",
                            );
                        }
                        if el.value.as_deref() == Some("1") {
                            Ok(Some("already checked".to_string()))
                        } else if mode == ExecutionMode::Background {
                            step_route = Some("background_ax".to_string());
                            self.driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                                .map(|via| Some(format!("checked #{} ({via})", el.id)))
                        } else {
                            self.driver
                                .ax_press(&snap.window, &el.path)
                                .await
                                .map(|()| Some(format!("checked #{}", el.id)))
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Uncheck { .. } => {
                    if let Some(el) = resolved_elem {
                        if mode != ExecutionMode::Background
                            && let Some(rect) = el.bounds
                        {
                            let (cx, cy) = rect.center();
                            self.emit_overlay_click_ripple(
                                Some(snap.window.window_id),
                                cx,
                                cy,
                                "left",
                            );
                        }
                        if el.value.as_deref() == Some("0") {
                            Ok(Some("already unchecked".to_string()))
                        } else if mode == ExecutionMode::Background {
                            step_route = Some("background_ax".to_string());
                            self.driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                                .map(|via| Some(format!("unchecked #{} ({via})", el.id)))
                        } else {
                            self.driver
                                .ax_press(&snap.window, &el.path)
                                .await
                                .map(|()| Some(format!("unchecked #{}", el.id)))
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Invoke { .. } => {
                    if let Some(el) = resolved_elem {
                        let is_ocr = el.path.starts_with("ocr:");
                        let supports_ax_press = has_meaningful_web_action(&el.actions);
                        let is_non_press_text = !supports_ax_press
                            && (el.role == "AXStaticText" || !is_interactive_role(&el.role));

                        if mode == ExecutionMode::Background {
                            if is_ocr {
                                if let Some(rect) = el.bounds {
                                    let (cx, cy) = rect.center();
                                    // Tier 2: AX hit-test at OCR center -> walk up to pressable ancestor
                                    match self
                                        .driver
                                        .ax_press_at_position(&snap.window, cx, cy)
                                        .await
                                    {
                                        Ok(via) => {
                                            step_route = Some("background_ax".to_string());
                                            Ok(Some(format!(
                                                "background pressed ocr \"{}\" via {via}",
                                                el.label
                                            )))
                                        }
                                        Err(_) => {
                                            // Tier 3: PID-targeted CGEventPostToPid click (NO cursor warp!)
                                            step_route = Some("background_pid_event".to_string());
                                            self.driver
                                                .mouse_click(cx, cy, ClickKind::Single, Some(snap.app.pid))
                                                .await
                                                .map(|()| {
                                                    Some(format!(
                                                        "background pid-clicked ocr \"{}\" at ({cx:.0},{cy:.0})",
                                                        el.label
                                                    ))
                                                })
                                        }
                                    }
                                } else {
                                    Err(PlatformError::ElementNotFound(target_label.clone()))
                                }
                            } else {
                                // Tier 1: Semantic AXPress with 1-4 ancestor walk
                                match self
                                    .driver
                                    .ax_press_or_ancestor(&snap.window, &el.path)
                                    .await
                                {
                                    Ok(via) => {
                                        step_route = Some("background_ax".to_string());
                                        Ok(Some(format!("pressed #{} ({via})", el.id)))
                                    }
                                    Err(ax_err) => {
                                        if let Some(rect) = el.bounds {
                                            let (cx, cy) = rect.center();
                                            // Tier 2: AX hit-test at center
                                            if let Ok(via) = self
                                                .driver
                                                .ax_press_at_position(&snap.window, cx, cy)
                                                .await
                                            {
                                                step_route = Some("background_ax".to_string());
                                                Ok(Some(format!("pressed #{} ({via})", el.id)))
                                            } else {
                                                // Tier 3: PID-targeted CGEventPostToPid click (NO cursor warp!)
                                                step_route =
                                                    Some("background_pid_event".to_string());
                                                self.driver
                                                    .mouse_click(
                                                        cx,
                                                        cy,
                                                        ClickKind::Single,
                                                        Some(snap.app.pid),
                                                    )
                                                    .await
                                                    .map(|()| {
                                                        Some(format!(
                                                            "background pid-clicked #{} at ({cx:.0},{cy:.0}) (after AX: {ax_err})",
                                                            el.id
                                                        ))
                                                    })
                                            }
                                        } else {
                                            Err(ax_err)
                                        }
                                    }
                                }
                            }
                        } else if is_ocr {
                            if let Some(rect) = el.bounds {
                                let (cx, cy) = rect.center();
                                self.ensure_window_raised_for_drive_pointer(snap, mode)
                                    .await;
                                takeover.record_synthetic_cursor(cx, cy);
                                self.emit_overlay_pointer_move(
                                    Some(snap.window.window_id),
                                    cx,
                                    cy,
                                    Some(&el.label),
                                    "click",
                                );
                                self.emit_overlay_click_ripple(
                                    Some(snap.window.window_id),
                                    cx,
                                    cy,
                                    "left",
                                );
                                let _ = self.driver.mouse_move(cx, cy).await;
                                self.driver
                                    .mouse_click(cx, cy, ClickKind::Single, None)
                                    .await
                                    .map(|()| {
                                        Some(format!(
                                            "clicked ocr \"{}\" at ({cx:.0},{cy:.0})",
                                            el.label
                                        ))
                                    })
                            } else {
                                Err(PlatformError::ElementNotFound(target_label.clone()))
                            }
                        } else if mode == ExecutionMode::Drive
                            && is_non_press_text
                            && let Some(rect) = el.bounds
                        {
                            self.ensure_window_raised_for_drive_pointer(snap, mode)
                                .await;
                            let (cx, cy) = rect.center();
                            takeover.record_synthetic_cursor(cx, cy);
                            self.emit_overlay_pointer_move(
                                Some(snap.window.window_id),
                                cx,
                                cy,
                                Some(&el.label),
                                "click",
                            );
                            self.emit_overlay_click_ripple(
                                Some(snap.window.window_id),
                                cx,
                                cy,
                                "left",
                            );
                            let _ = self.driver.mouse_move(cx, cy).await;
                            self.driver
                                .mouse_click(cx, cy, ClickKind::Single, None)
                                .await
                                .map(|()| {
                                    Some(format!(
                                        "clicked #{} ({}) \"{}\" at ({cx:.0},{cy:.0})",
                                        el.id, el.short_role, el.label
                                    ))
                                })
                        } else {
                            if let Some(rect) = el.bounds {
                                let (cx, cy) = rect.center();
                                self.emit_overlay_click_ripple(
                                    Some(snap.window.window_id),
                                    cx,
                                    cy,
                                    "left",
                                );
                            }
                            match self.driver.ax_press(&snap.window, &el.path).await {
                                Ok(()) => Ok(Some(format!("pressed #{}", el.id))),
                                Err(ax_err) => {
                                    if mode == ExecutionMode::Drive
                                        && let Some(rect) = el.bounds
                                    {
                                        self.ensure_window_raised_for_drive_pointer(snap, mode)
                                            .await;
                                        let (cx, cy) = rect.center();
                                        takeover.record_synthetic_cursor(cx, cy);
                                        let _ = self.driver.mouse_move(cx, cy).await;
                                        self.driver
                                        .mouse_click(cx, cy, ClickKind::Single, None)
                                        .await
                                        .map(|()| {
                                            Some(format!(
                                                "clicked #{} at ({cx:.0},{cy:.0}) (fallback after AXPress: {ax_err})",
                                                el.id
                                            ))
                                        })
                                    } else {
                                        Err(ax_err)
                                    }
                                }
                            }
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Menu { path } => self.execute_menu_chain(snap, path).await,
                DslCommand::Click { x, y, kind } => {
                    let (ax, ay) = snap.window.bounds.denormalize(*x, *y);
                    let ck = match kind {
                        ClickSpec::Single => ClickKind::Single,
                        ClickSpec::Double => ClickKind::Double,
                        ClickSpec::Right => ClickKind::Right,
                    };
                    if mode == ExecutionMode::Background {
                        if ck == ClickKind::Single
                            && let Ok(via) =
                                self.driver.ax_press_at_position(&snap.window, ax, ay).await
                        {
                            step_route = Some("background_ax".to_string());
                            Ok(Some(format!(
                                "background pressed ({ax:.0},{ay:.0}) via {via}"
                            )))
                        } else {
                            step_route = Some("background_pid_event".to_string());
                            self.driver
                                .mouse_click(ax, ay, ck, Some(snap.app.pid))
                                .await
                                .map(|()| Some(format!("background pid-clicked ({ax:.0},{ay:.0})")))
                        }
                    } else {
                        takeover.record_synthetic_cursor(ax, ay);
                        let btn_label = match kind {
                            ClickSpec::Single => "left",
                            ClickSpec::Double => "double",
                            ClickSpec::Right => "right",
                        };
                        self.emit_overlay_pointer_move(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            None,
                            "click",
                        );
                        self.emit_overlay_click_ripple(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            btn_label,
                        );
                        self.driver
                            .mouse_click(ax, ay, ck, None)
                            .await
                            .map(|()| Some(format!("clicked ({ax:.0},{ay:.0})")))
                    }
                }
                DslCommand::ClickMark { mark_id, kind } => {
                    let ck = match kind {
                        ClickSpec::Single => ClickKind::Single,
                        ClickSpec::Double => ClickKind::Double,
                        ClickSpec::Right => ClickKind::Right,
                    };
                    if mode == ExecutionMode::Background {
                        if ck == ClickKind::Single
                            && let Some(el) = resolved_elem
                            && !el.path.starts_with("ocr:")
                            && let Ok(via) = self
                                .driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                        {
                            step_route = Some("background_ax".to_string());
                            Ok(Some(format!("background pressed #{mark_id} ({via})")))
                        } else if let Some(mark) = &resolved_som_mark {
                            let (ax, ay) =
                                snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                            if ck == ClickKind::Single
                                && let Ok(via) =
                                    self.driver.ax_press_at_position(&snap.window, ax, ay).await
                            {
                                step_route = Some("background_ax".to_string());
                                Ok(Some(format!("background pressed #{mark_id} ({via})")))
                            } else {
                                step_route = Some("background_pid_event".to_string());
                                self.driver
                                    .mouse_click(ax, ay, ck, Some(snap.app.pid))
                                    .await
                                    .map(|()| {
                                        Some(format!(
                                            "background pid-clicked #{mark_id} at ({ax:.0},{ay:.0})"
                                        ))
                                    })
                            }
                        } else if let Some(el) = resolved_elem
                            && ck == ClickKind::Single
                        {
                            step_route = Some("background_ax".to_string());
                            self.driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                                .map(|via| Some(format!("background pressed #{mark_id} ({via})")))
                        } else {
                            Err(PlatformError::ElementNotFound(format!(
                                "SoM mark #{mark_id} not found for window {}",
                                snap.window.window_id
                            )))
                        }
                    } else if let Some(mark) = &resolved_som_mark {
                        let (ax, ay) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                        takeover.record_synthetic_cursor(ax, ay);
                        let btn_label = match kind {
                            ClickSpec::Single => "left",
                            ClickSpec::Double => "double",
                            ClickSpec::Right => "right",
                        };
                        let lbl = (!mark.label.is_empty()).then_some(mark.label.as_str());
                        self.emit_overlay_pointer_move(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            lbl,
                            "click",
                        );
                        self.emit_overlay_click_ripple(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            btn_label,
                        );
                        self.driver.mouse_click(ax, ay, ck, None).await.map(|()| {
                            Some(format!(
                                "clicked SoM #{mark_id} at ({},{}) -> ({ax:.0},{ay:.0})",
                                mark.center_x, mark.center_y
                            ))
                        })
                    } else {
                        Err(PlatformError::ElementNotFound(format!(
                            "SoM mark #{mark_id} not found for window {}",
                            snap.window.window_id
                        )))
                    }
                }
                DslCommand::ClickFrameNode {
                    frame_id,
                    node_id,
                    kind,
                } if mode == ExecutionMode::Background && super::journal::managed() => self
                    .press_shared_button(
                        session,
                        frame_id,
                        *node_id,
                        snap,
                        resolved_elem.filter(|_| *kind == ClickSpec::Single),
                        focus,
                        recovered_button,
                        cancel,
                    )
                    .await
                    .map(|()| Some(format!("background pressed frame:{frame_id}:#{node_id}"))),
                DslCommand::ClickFrameNode {
                    frame_id,
                    node_id,
                    kind,
                } => {
                    let ck = match kind {
                        ClickSpec::Single => ClickKind::Single,
                        ClickSpec::Double => ClickKind::Double,
                        ClickSpec::Right => ClickKind::Right,
                    };
                    if mode == ExecutionMode::Background {
                        // Recovered targets are AX-only. Never fall back to an
                        // ancestor, a hit test or a PID-targeted coordinate event.
                        if (recovered_button || ax_only())
                            && let Some(el) = resolved_elem
                        {
                            self.driver
                                .ax_press(&snap.window, &el.path)
                                .await
                                .map(|()| {
                                    Some(format!(
                                        "background pressed revalidated frame:{frame_id}:#{node_id}"
                                    ))
                                })
                        } else if ck == ClickKind::Single
                            && let Some(el) = resolved_elem
                            && !el.path.starts_with("ocr:")
                            && let Ok(via) = self
                                .driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                        {
                            step_route = Some("background_ax".to_string());
                            Ok(Some(format!(
                                "background pressed frame:{frame_id}:#{node_id} ({via})"
                            )))
                        } else if let Some(mark) = &resolved_som_mark {
                            let (ax, ay) =
                                snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                            if ck == ClickKind::Single
                                && let Ok(via) =
                                    self.driver.ax_press_at_position(&snap.window, ax, ay).await
                            {
                                step_route = Some("background_ax".to_string());
                                Ok(Some(format!(
                                    "background pressed frame:{frame_id}:#{node_id} ({via})"
                                )))
                            } else {
                                step_route = Some("background_pid_event".to_string());
                                self.driver
                                    .mouse_click(ax, ay, ck, Some(snap.app.pid))
                                    .await
                                    .map(|()| {
                                        Some(format!(
                                            "background pid-clicked frame:{frame_id}:#{node_id} at ({ax:.0},{ay:.0})"
                                        ))
                                    })
                            }
                        } else if let Some(el) = resolved_elem
                            && ck == ClickKind::Single
                        {
                            step_route = Some("background_ax".to_string());
                            self.driver
                                .ax_press_or_ancestor(&snap.window, &el.path)
                                .await
                                .map(|via| {
                                    Some(format!(
                                        "background pressed frame:{frame_id}:#{node_id} ({via})"
                                    ))
                                })
                        } else {
                            Err(PlatformError::ElementNotFound(format!(
                                "frame:{frame_id}:#{node_id} has no clickable bounds"
                            )))
                        }
                    } else if let Some(mark) = &resolved_som_mark {
                        let (ax, ay) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                        takeover.record_synthetic_cursor(ax, ay);
                        let btn_label = match kind {
                            ClickSpec::Single => "left",
                            ClickSpec::Double => "double",
                            ClickSpec::Right => "right",
                        };
                        let lbl = (!mark.label.is_empty()).then_some(mark.label.as_str());
                        self.emit_overlay_pointer_move(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            lbl,
                            "click",
                        );
                        self.emit_overlay_click_ripple(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            btn_label,
                        );
                        let _ = self.driver.mouse_move(ax, ay).await;
                        self.driver.mouse_click(ax, ay, ck, None).await.map(|()| {
                            Some(format!(
                                "clicked frame:{frame_id}:#{node_id} at ({ax:.0},{ay:.0})"
                            ))
                        })
                    } else if let Some(el) = resolved_elem
                        && *kind == ClickSpec::Single
                    {
                        self.driver
                            .ax_press(&snap.window, &el.path)
                            .await
                            .map(|()| Some(format!("pressed frame:{frame_id}:#{node_id}")))
                    } else {
                        Err(PlatformError::ElementNotFound(format!(
                            "frame:{frame_id}:#{node_id} has no clickable bounds"
                        )))
                    }
                }
                DslCommand::Move { x, y } => {
                    let (ax, ay) = snap.window.bounds.denormalize(*x, *y);
                    if mode == ExecutionMode::Background {
                        step_route = Some("background_pid_event".to_string());
                        step_hint = Some(
                            "Posted PID-targeted hover without moving physical cursor; apps requiring OS pointer focus need mode='drive'".to_string(),
                        );
                        self.driver
                            .mouse_move_pid(ax, ay, snap.app.pid)
                            .await
                            .map(|()| Some(format!("background pid-hovered ({ax:.0},{ay:.0})")))
                    } else {
                        takeover.record_synthetic_cursor(ax, ay);
                        self.emit_overlay_pointer_move(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            None,
                            "move",
                        );
                        self.driver
                            .mouse_move(ax, ay)
                            .await
                            .map(|()| Some(format!("moved ({ax:.0},{ay:.0})")))
                    }
                }
                DslCommand::MoveMark { mark_id } => {
                    if let Some(mark) = &resolved_som_mark {
                        let (ax, ay) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                        if mode == ExecutionMode::Background {
                            step_route = Some("background_pid_event".to_string());
                            step_hint = Some(
                                "Posted PID-targeted hover without moving physical cursor; apps requiring OS pointer focus need mode='drive'".to_string(),
                            );
                            self.driver
                                .mouse_move_pid(ax, ay, snap.app.pid)
                                .await
                                .map(|()| {
                                    Some(format!(
                                        "background pid-hovered #{mark_id} at ({ax:.0},{ay:.0})"
                                    ))
                                })
                        } else {
                            takeover.record_synthetic_cursor(ax, ay);
                            let lbl = (!mark.label.is_empty()).then_some(mark.label.as_str());
                            self.emit_overlay_pointer_move(
                                Some(snap.window.window_id),
                                ax,
                                ay,
                                lbl,
                                "move",
                            );
                            self.driver.mouse_move(ax, ay).await.map(|()| {
                                Some(format!(
                                    "moved to SoM #{mark_id} at ({},{}) -> ({ax:.0},{ay:.0})",
                                    mark.center_x, mark.center_y
                                ))
                            })
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(format!(
                            "SoM mark #{mark_id} not found for window {}",
                            snap.window.window_id
                        )))
                    }
                }
                DslCommand::MoveFrameNode { frame_id, node_id } => {
                    if let Some(mark) = &resolved_som_mark {
                        let (ax, ay) = snap.window.bounds.denormalize(mark.center_x, mark.center_y);
                        if mode == ExecutionMode::Background {
                            step_route = Some("background_pid_event".to_string());
                            step_hint = Some(
                                "Posted PID-targeted hover without moving physical cursor; apps requiring OS pointer focus need mode='drive'".to_string(),
                            );
                            self.driver
                                .mouse_move_pid(ax, ay, snap.app.pid)
                                .await
                                .map(|()| {
                                    Some(format!(
                                        "background pid-hovered frame:{frame_id}:#{node_id} at ({ax:.0},{ay:.0})"
                                    ))
                                })
                        } else {
                            takeover.record_synthetic_cursor(ax, ay);
                            let lbl = (!mark.label.is_empty()).then_some(mark.label.as_str());
                            self.emit_overlay_pointer_move(
                                Some(snap.window.window_id),
                                ax,
                                ay,
                                lbl,
                                "move",
                            );
                            self.driver.mouse_move(ax, ay).await.map(|()| {
                                Some(format!(
                                    "moved to frame:{frame_id}:#{node_id} at ({ax:.0},{ay:.0})"
                                ))
                            })
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(format!(
                            "frame:{frame_id}:#{node_id} has no screen bounds"
                        )))
                    }
                }
                DslCommand::MoveTarget { .. } => {
                    if let Some(el) = resolved_elem {
                        if let Some(rect) = el.bounds {
                            let (cx, cy) = rect.center();
                            if mode == ExecutionMode::Drive {
                                takeover.record_synthetic_cursor(cx, cy);
                                self.driver.mouse_move(cx, cy).await.map(|()| {
                                    Some(format!(
                                        "moved cursor to #{} ({}) at ({cx:.0},{cy:.0})",
                                        el.id, el.label
                                    ))
                                })
                            } else if !el.path.starts_with("ocr:")
                                && self
                                    .driver
                                    .ax_show_alternate_ui(&snap.window, &el.path)
                                    .await
                                    .is_ok()
                            {
                                step_route = Some("background_ax".to_string());
                                Ok(Some(format!(
                                    "triggered AXShowAlternateUI on #{} ({})",
                                    el.id, el.label
                                )))
                            } else {
                                step_route = Some("background_pid_event".to_string());
                                step_hint = Some(
                                    "Posted PID-targeted hover without moving physical cursor; apps requiring OS pointer focus need mode='drive'".to_string(),
                                );
                                let _ = self.driver.mouse_move_pid(cx, cy, snap.app.pid).await;
                                Ok(Some(format!(
                                    "background pid-hovered #{} ({}) at ({cx:.0},{cy:.0})",
                                    el.id, el.label
                                )))
                            }
                        } else {
                            Err(PlatformError::ActionFailed(format!(
                                "element #{} ({}) has no screen bounds",
                                el.id, el.label
                            )))
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Launch { app } => {
                    match self
                        .launch_nested(
                            LaunchParams {
                                app: app.clone(),
                                session: Some(session.to_string()),
                                mode: Some(mode),
                                via_dock: None,
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(lres) if matches!(lres.status.as_str(), "ok" | "preview") => {
                            if lres.route.is_some() {
                                step_route = lres.route;
                            }
                            Ok(Some(lres.detail.unwrap_or_else(|| {
                                format!("launched {} via {}", lres.resolved_name, lres.launched_via)
                            })))
                        }
                        Ok(lres) => Err(PlatformError::ActionFailed(
                            lres.detail.unwrap_or(lres.status),
                        )),
                        Err(e) => Err(e),
                    }
                }
                DslCommand::OpenUrl { app, url } => {
                    let target_app = app.clone().unwrap_or_else(|| {
                        if snap.app.name.trim().is_empty()
                            || VirtualSurface::from_app_str(&snap.app.name).is_some()
                        {
                            "Google Chrome".to_string()
                        } else {
                            snap.app.name.clone()
                        }
                    });
                    match self
                        .launch_nested(
                            LaunchParams {
                                app: target_app,
                                url: Some(url.clone()),
                                session: Some(session.to_string()),
                                mode: Some(mode),
                                via_dock: Some(false),
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(lres) if matches!(lres.status.as_str(), "ok" | "preview") => {
                            if lres.route.is_some() {
                                step_route = lres.route;
                            }
                            Ok(Some(lres.detail.unwrap_or_else(|| {
                                format!("opened {url} in {}", lres.resolved_name)
                            })))
                        }
                        Ok(lres) => Err(PlatformError::ActionFailed(
                            lres.detail.unwrap_or(lres.status),
                        )),
                        Err(e) => Err(e),
                    }
                }
                DslCommand::Hold { x, y, ms } => {
                    let (ax, ay) = snap.window.bounds.denormalize(*x, *y);
                    takeover.record_synthetic_cursor(ax, ay);
                    self.emit_overlay_pointer_move(
                        Some(snap.window.window_id),
                        ax,
                        ay,
                        None,
                        "hold",
                    );
                    self.emit_overlay_click_ripple(Some(snap.window.window_id), ax, ay, "left");
                    self.driver
                        .mouse_hold(ax, ay, *ms)
                        .await
                        .map(|()| Some(format!("held ({ax:.0},{ay:.0}) for {ms}ms")))
                }
                DslCommand::Drag { x1, y1, x2, y2 } => {
                    let (ax1, ay1) = snap.window.bounds.denormalize(*x1, *y1);
                    let (ax2, ay2) = snap.window.bounds.denormalize(*x2, *y2);
                    takeover.record_synthetic_cursor(ax2, ay2);
                    self.emit_overlay_pointer_move(
                        Some(snap.window.window_id),
                        ax1,
                        ay1,
                        None,
                        "drag",
                    );
                    self.emit_overlay_pointer_move(
                        Some(snap.window.window_id),
                        ax2,
                        ay2,
                        None,
                        "drag",
                    );
                    self.driver
                        .mouse_drag(ax1, ay1, ax2, ay2)
                        .await
                        .map(|()| Some(format!("dragged ({ax1:.0},{ay1:.0})->({ax2:.0},{ay2:.0})")))
                }
                DslCommand::Scroll { x, y, dx, dy } => {
                    let (ax, ay) = snap.window.bounds.denormalize(*x, *y);
                    if mode == ExecutionMode::Background {
                        step_route = Some("background_pid_event".to_string());
                        self.driver
                            .mouse_scroll_pid(ax, ay, *dx, *dy, snap.app.pid)
                            .await
                            .map(|()| Some(format!("background pid-scrolled dx={dx},dy={dy}")))
                    } else {
                        takeover.record_synthetic_cursor(ax, ay);
                        self.emit_overlay_pointer_move(
                            Some(snap.window.window_id),
                            ax,
                            ay,
                            None,
                            "scroll",
                        );
                        self.driver
                            .mouse_scroll(ax, ay, *dx, *dy)
                            .await
                            .map(|()| Some(format!("scrolled dx={dx},dy={dy}")))
                    }
                }
                DslCommand::Type { text } => {
                    if mode == ExecutionMode::Background {
                        step_route = Some("background_pid_event".to_string());
                    }
                    self.driver
                        .type_text(text, pid_opt)
                        .await
                        .map(|()| Some(format!("typed {} chars", text.chars().count())))
                }
                DslCommand::TypeTarget { text, .. } => {
                    if let Some(el) = resolved_elem {
                        if mode == ExecutionMode::Background {
                            let is_ocr = el.path.starts_with("ocr:");
                            if !is_ocr {
                                let prev_val = self
                                    .driver
                                    .ax_read_value(&snap.window, &el.path)
                                    .await
                                    .ok()
                                    .flatten();
                                let _ = self.driver.ax_set_focused(&snap.window, &el.path).await;
                                if self
                                    .driver
                                    .ax_set_value(&snap.window, &el.path, text)
                                    .await
                                    .is_ok()
                                {
                                    let after_val = self
                                        .driver
                                        .ax_read_value(&snap.window, &el.path)
                                        .await
                                        .ok()
                                        .flatten();
                                    let unchanged = !el.secure
                                        && !text.is_empty()
                                        && after_val.as_deref() == prev_val.as_deref()
                                        && after_val.as_deref() != Some(text.as_str());
                                    if !unchanged {
                                        step_route = Some("background_ax".to_string());
                                        Ok(Some(format!(
                                            "typed {} chars into #{} (background_ax)",
                                            text.chars().count(),
                                            el.id
                                        )))
                                    } else {
                                        step_route = Some("background_pid_event".to_string());
                                        self.driver.type_text(text, pid_opt).await.map(|()| {
                                            Some(format!(
                                                "typed {} chars into #{} (background_pid_event)",
                                                text.chars().count(),
                                                el.id
                                            ))
                                        })
                                    }
                                } else {
                                    step_route = Some("background_pid_event".to_string());
                                    self.driver.type_text(text, pid_opt).await.map(|()| {
                                        Some(format!(
                                            "typed {} chars into #{} (background_pid_event)",
                                            text.chars().count(),
                                            el.id
                                        ))
                                    })
                                }
                            } else {
                                if let Some(rect) = el.bounds {
                                    let (cx, cy) = rect.center();
                                    let _ = self
                                        .driver
                                        .mouse_click(cx, cy, ClickKind::Single, pid_opt)
                                        .await;
                                }
                                step_route = Some("background_pid_event".to_string());
                                self.driver.type_text(text, pid_opt).await.map(|()| {
                                    Some(format!(
                                        "typed {} chars into #{} (background_pid_event)",
                                        text.chars().count(),
                                        el.id
                                    ))
                                })
                            }
                        } else {
                            if let Some(rect) = el.bounds {
                                self.ensure_window_raised_for_drive_pointer(snap, mode)
                                    .await;
                                let (cx, cy) = rect.center();
                                takeover.record_synthetic_cursor(cx, cy);
                                self.emit_overlay_pointer_move(
                                    Some(snap.window.window_id),
                                    cx,
                                    cy,
                                    Some(&el.label),
                                    "click",
                                );
                                self.emit_overlay_click_ripple(
                                    Some(snap.window.window_id),
                                    cx,
                                    cy,
                                    "left",
                                );
                                let _ = self.driver.mouse_move(cx, cy).await;
                                let _ = self
                                    .driver
                                    .mouse_click(cx, cy, ClickKind::Single, None)
                                    .await;
                            } else if !el.path.starts_with("ocr:") {
                                let _ = self.driver.ax_set_focused(&snap.window, &el.path).await;
                            }
                            self.driver.type_text(text, None).await.map(|()| {
                                Some(format!(
                                    "typed {} chars into #{} ({})",
                                    text.chars().count(),
                                    el.id,
                                    el.label
                                ))
                            })
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(target_label.clone()))
                    }
                }
                DslCommand::Paste { text } => {
                    if mode == ExecutionMode::Background {
                        step_route = Some("background_pid_event".to_string());
                    }
                    self.driver
                        .paste_text(text, pid_opt)
                        .await
                        .map(|()| Some(format!("pasted {} chars", text.chars().count())))
                }
                DslCommand::PasteJson { json } => {
                    if mode == ExecutionMode::Background {
                        step_route = Some("background_pid_event".to_string());
                    }
                    self.driver
                        .paste_text(json, pid_opt)
                        .await
                        .map(|()| Some("pasted validated JSON".to_string()))
                }
                DslCommand::Key { chord } => match KeyChord::parse(chord) {
                    Ok(parsed) => {
                        // Strict No-Foreground Contract: in `background` mode NEVER route keys
                        // through `kCGHIDEventTap` (`pid = None`); always deliver via `CGEventPostToPid`!
                        let key_pid = if mode == ExecutionMode::Background {
                            step_route = Some("background_pid_event".to_string());
                            Some(snap.app.pid)
                        } else if mode == ExecutionMode::Drive || parsed.is_macos_global_shortcut()
                        {
                            None
                        } else {
                            pid_opt
                        };
                        self.driver
                            .send_key_chord(&parsed, key_pid)
                            .await
                            .map(|()| Some(format!("sent {}", parsed.canonical())))
                    }
                    Err(e) => Err(PlatformError::ActionFailed(e)),
                },
                DslCommand::ReplaceLines { old_line, new_line } => {
                    if let Some(el) = resolved_elem {
                        match self.driver.ax_read_value(&snap.window, &el.path).await {
                            Ok(read_opt) => {
                                let current =
                                    read_opt.or_else(|| el.value.clone()).unwrap_or_default();
                                if !current.contains(old_line.as_str()) {
                                    Err(PlatformError::ActionFailed(format!(
                                        "line not found in document: `{old_line}`"
                                    )))
                                } else {
                                    let replaced =
                                        current.replacen(old_line.as_str(), new_line.as_str(), 1);
                                    self.driver
                                        .ax_set_value(&snap.window, &el.path, &replaced)
                                        .await
                                        .map(|()| Some(format!("replaced line in #{}", el.id)))
                                }
                            }
                            Err(e) => Err(e),
                        }
                    } else {
                        Err(PlatformError::ElementNotFound(
                            "no editable AXTextArea/AXTextField found".to_string(),
                        ))
                    }
                }
                DslCommand::Focus { target } => {
                    if target.is_some() {
                        if let Some(el) = resolved_elem {
                            self.driver
                                .ax_set_focused(&snap.window, &el.path)
                                .await
                                .map(|()| Some(format!("focused #{}", el.id)))
                        } else {
                            Err(PlatformError::ElementNotFound(target_label.clone()))
                        }
                    } else {
                        self.driver
                            .focus_window(&snap.window)
                            .await
                            .map(|()| Some(format!("focused window {}", snap.window.window_id)))
                    }
                }
                DslCommand::Find { query } => {
                    let hits: Vec<String> = indexed_matches(snap, query)
                        .take(5)
                        .map(|e| format!("#{} {}", e.id, e.label))
                        .collect();
                    if hits.is_empty()
                        && let Some(button) = resolved_elem
                    {
                        // The filtered view has its own numbering. Do not hand out
                        // an ordinal that could select a different unfiltered node.
                        Ok(Some(format!(
                            "found 1 match(es): {} (revalidated AX button)",
                            button.label
                        )))
                    } else if hits.is_empty() {
                        Err(PlatformError::ElementNotFound(
                            "found 0 match(es); refresh or use visual text".into(),
                        ))
                    } else {
                        Ok(Some(format!(
                            "found {} match(es): {}",
                            hits.len(),
                            hits.join(", ")
                        )))
                    }
                }
                DslCommand::Wait { ms, expect } => {
                    if let Some(text) = expect {
                        if snap.contains_text(text) {
                            Ok(Some(format!("matched `{text}` immediately")))
                        } else {
                            tokio::select! {
                                _ = cancel.cancelled() => {
                                    return StepOutcome {
                                        index,
                                        verb,
                                        target: target_label,
                                        status: "aborted".to_string(),
                                        detail: Some("aborted by emergency stop".to_string()),
                                        elapsed_ms: t0.elapsed().as_millis() as u64,
                                        route: step_route,
                                        background_unavailable: None,
                                        hint: None,
                                    };
                                }
                                _ = tokio::time::sleep(Duration::from_millis((*ms).min(1500))) => {
                                    Ok(Some(format!("waited up to {}ms for `{text}`",(*ms).min(1500))))
                                }
                            }
                        }
                    } else {
                        tokio::select! {
                            _ = cancel.cancelled() => {
                                return StepOutcome {
                                    index,
                                    verb,
                                    target: target_label,
                                    status: "aborted".to_string(),
                                    detail: Some("aborted by emergency stop".to_string()),
                                    elapsed_ms: t0.elapsed().as_millis() as u64,
                                    route: step_route,
                                    background_unavailable: None,
                                    hint: None,
                                };
                            }
                            _ = tokio::time::sleep(Duration::from_millis((*ms).min(1500))) => {
                                Ok(Some(format!("waited {}ms (requested {ms}ms)",(*ms).min(1500))))
                            }
                        }
                    }
                }
                DslCommand::WaitFor {
                    pattern,
                    timeout_ms,
                } => {
                    let sel = TargetSelector {
                        app: Some(snap.app.name.clone()),
                        pid: (snap.app.pid > 0).then_some(snap.app.pid),
                        window_id: (snap.window.window_id > 0).then_some(snap.window.window_id),
                        ..TargetSelector::default()
                    };
                    let mut local_snap = snap.clone();
                    self.execute_wait_for(
                        session,
                        &sel,
                        &mut local_snap,
                        pattern,
                        *timeout_ms,
                        cancel,
                    )
                    .await
                    .map(|(detail, _)| Some(detail))
                }
                DslCommand::Expect { text } => {
                    if snap.contains_text(text) {
                        Ok(Some(format!("verified `{text}` present")))
                    } else {
                        Err(PlatformError::ActionFailed(format!(
                            "expected text `{text}` not present"
                        )))
                    }
                }
                DslCommand::Vision | DslCommand::Refresh | DslCommand::Done { .. } => Ok(None),
            }
        };

        let elapsed_ms = t0.elapsed().as_millis() as u64;
        match exec_res {
            Ok(detail) => StepOutcome {
                index,
                verb,
                target: target_label,
                status: "ok".to_string(),
                detail,
                elapsed_ms,
                route: step_route,
                background_unavailable: None,
                hint: step_hint,
            },
            Err(err) => StepOutcome {
                index,
                verb,
                target: target_label,
                status: "error".to_string(),
                detail: Some(err.to_string()),
                elapsed_ms,
                route: step_route,
                background_unavailable: None,
                hint: step_hint,
            },
        }
    }

    async fn ensure_window_raised_for_drive_pointer(&self, snap: &Snapshot, mode: ExecutionMode) {
        if mode != ExecutionMode::Drive {
            return;
        }
        if snap.window.window_id == 0 || VirtualSurface::from_app_str(&snap.app.name).is_some() {
            return;
        }
        if snap.window.is_focused && snap.app.is_active {
            return;
        }
        if self.driver.focus_window(&snap.window).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    async fn execute_menu_chain(
        &self,
        snap: &Snapshot,
        path: &[String],
    ) -> Result<Option<String>, PlatformError> {
        if path.is_empty() {
            return Ok(None);
        }
        let mut current_snap = snap.clone();
        let selector = TargetSelector {
            window_id: Some(snap.window.window_id),
            pid: Some(snap.app.pid),
            ..TargetSelector::default()
        };
        let opts = ObserveOptions {
            max_nodes: 2000,
            max_depth: 18,
            include_menus: true,
            query: None,
        };

        for (i, item) in path.iter().enumerate() {
            let el = current_snap
                .find_by_label_or_id(item)
                .ok_or_else(|| PlatformError::ElementNotFound(item.clone()))?;
            let is_last = i + 1 == path.len();
            if !is_last && el.actions.iter().any(|a| a == "AXShowMenu") {
                self.driver
                    .ax_show_menu(&current_snap.window, &el.path)
                    .await?;
            } else {
                self.driver.ax_press(&current_snap.window, &el.path).await?;
            }
            if !is_last && let Ok(raw) = self.driver.observe_tree(&selector, opts.clone()).await {
                current_snap = Snapshot::from_raw(&raw, None);
            }
        }
        Ok(Some(format!("menu {}", path.join(" > "))))
    }

    // Chrome acknowledges AXSetValue before it publishes the new AXValue.
    // Retry the read only. Neither focus nor the write may be replayed.
    async fn verify_task_write(
        &self,
        gate: &TaskGate<'_>,
        before: &Snapshot,
        after: &mut Snapshot,
        cmd: &DslCommand,
        reads: &mut usize,
    ) -> Option<String> {
        let (DslCommand::Fill { target, value } | DslCommand::Set { target, value }) = cmd else {
            return None;
        };
        if !gate.goal.comment() {
            return self.verify_readback(after, target, value).await;
        }
        let Some(original) = editor(before) else {
            return Some("评论框身份不明".into());
        };
        let started = Instant::now();
        loop {
            if gate.cancel.is_cancelled()
                || Binding::of(after) != *gate.initial
                || before.has_modal_dialog != after.has_modal_dialog
            {
                return Some("回读时窗口或视频已变化".into());
            }
            let Some(field) = editor(after).filter(|v| {
                v.path == original.path && v.role == original.role && v.label == original.label
            }) else {
                return Some("回读时评论框已变化，未重试写入".into());
            };
            let actual = field.value.as_deref().unwrap_or_default();
            let matches = actual == value
                || (original.label.is_empty()
                    && original.value.as_deref() == Some("\n")
                    && actual.strip_suffix('\n') == Some(value.as_str()));
            if matches
                && self
                    .verify_readback(after, &format!("#{}", field.id), actual)
                    .await
                    .is_none()
            {
                return None;
            }
            if (!evidence::empty(after, field) && !matches)
                || started.elapsed() >= Duration::from_millis(900)
            {
                return Some("评论框回读与原文不一致，未重试写入".into());
            }
            tokio::select! {
                _=gate.cancel.cancelled()=>return Some("已取消".into()),
                _=tokio::time::sleep(Duration::from_millis(40))=>{}
            }
            let Ok(raw) = self
                .driver
                .observe_tree(gate.selector, gate.options.clone())
                .await
            else {
                return Some("无法回读评论框".into());
            };
            *after = Snapshot::from_raw(&raw, None);
            *reads += 1;
        }
    }

    async fn verify_readback(
        &self,
        snap: &Snapshot,
        target: &str,
        expected: &str,
    ) -> Option<String> {
        let Some(el) = snap.find_by_label_or_id(target) else {
            return Some("write target disappeared".into());
        };
        if el.secure {
            return Some("write target protected".into());
        }
        let actual = self
            .driver
            .ax_read_value(&snap.window, &el.path)
            .await
            .ok()
            .flatten()
            .or_else(|| el.value.clone())
            .unwrap_or_default();
        if actual != expected {
            Some(format!("readback mismatch on `{target}`"))
        } else {
            None
        }
    }

    async fn wait_until_text(
        &self,
        selector: &TargetSelector,
        opts: ObserveOptions,
        watch: Option<&crate::platform::WatchSubscription>,
        needle: &str,
        timeout_ms: u64,
    ) -> Option<Snapshot> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if let Some(w) = watch {
                let _ = tokio::time::timeout(Duration::from_millis(40), w.notify.notified()).await;
            } else {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            if let Ok(raw) = self.driver.observe_tree(selector, opts.clone()).await {
                let next = Snapshot::from_raw(&raw, None);
                if next.contains_text(needle) {
                    return Some(next);
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    async fn request_interactive_approval(
        &self,
        run_id: &str,
        action: &str,
        code: &str,
        reason: &str,
        snap: &Snapshot,
        bounds: Option<Rect>,
        timeout_ms: u64,
        cancel: &CancellationToken,
    ) -> Result<ApprovalDecision, String> {
        let clamped_timeout = timeout_ms.clamp(50, 120_000);
        let created_at_ms = now_ms();
        let expires_at_ms = created_at_ms.saturating_add(clamped_timeout);
        let approval_id = format!("apr_{}", &uuid::Uuid::new_v4().to_string()[..8]);

        let info = PendingApprovalInfo {
            approval_id: approval_id.clone(),
            run_id: run_id.to_string(),
            action: action.to_string(),
            code: code.to_string(),
            reason: reason.to_string(),
            app: snap.app.name.clone(),
            window_title: snap.window.title.clone(),
            bounds,
            created_at_ms,
            expires_at_ms,
            timeout_ms: clamped_timeout,
        };

        let (tx, rx) = oneshot::channel();
        {
            let mut slot = self.pending_approval.lock().await;
            if let Some(prev) = slot.take() {
                let _ = prev.responder.send(ApprovalDecision::Deny);
                self.emit_overlay_approval_resolved(
                    &prev.info.approval_id,
                    &prev.info.run_id,
                    "superseded",
                );
            }
            *slot = Some(PendingApprovalSlot {
                info: info.clone(),
                responder: tx,
            });
        }

        if let Some(rect) = bounds {
            self.emit_overlay_target_highlight(snap.window.window_id, rect, action, "RiskApproval");
        }
        self.emit_overlay_approval_request(&info);

        let wait_res = tokio::select! {
            res = rx => {
                match res {
                    Ok(decision) => Ok(decision),
                    Err(_) => {
                        if cancel.is_cancelled() {
                            Err("aborted".to_string())
                        } else {
                            Ok(ApprovalDecision::Deny)
                        }
                    }
                }
            }
            _ = cancel.cancelled() => {
                let mut slot = self.pending_approval.lock().await;
                if slot.as_ref().is_some_and(|s| s.info.approval_id == approval_id) {
                    *slot = None;
                }
                self.emit_overlay_approval_resolved(&approval_id, run_id, "aborted");
                Err("aborted".to_string())
            }
            _ = tokio::time::sleep(Duration::from_millis(clamped_timeout)) => {
                let mut slot = self.pending_approval.lock().await;
                if slot.as_ref().is_some_and(|s| s.info.approval_id == approval_id) {
                    *slot = None;
                }
                self.emit_overlay_approval_resolved(&approval_id, run_id, "timeout");
                Err("approval_timeout".to_string())
            }
        };

        wait_res
    }

    pub(crate) async fn begin_lane_run(
        &self,
        summary: ActiveRunSummary,
        session: &str,
        app: Option<String>,
        pid: Option<i32>,
        window_id: Option<u32>,
    ) -> (CancellationToken, LaneLease) {
        let norm_session = normalize_session_id(Some(session));
        let cancel = CancellationToken::new();
        let lane_summary = ActiveLaneSummary {
            session: norm_session,
            run_id: summary.run_id.clone(),
            op: summary.op.clone(),
            mode: summary.mode,
            app,
            pid,
            window_id,
            started_at_ms: summary.started_at_ms,
            current_action: summary.goal.clone(),
        };
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(summary.run_id.clone(), vec![]);
        let lease = LaneLease {
            progress: self.progress.clone(),
            token: cancel.clone(),
            summary: summary.clone(),
            lanes: self.lanes.clone(),
            active: self.active_run.clone(),
            approval: self.pending_approval.clone(),
            history: self.history.clone(),
            events: self.events_tx.clone(),
        };
        self.lanes
            .register_lane(lane_summary, Some(cancel.clone()))
            .await;

        // Only foreground `Drive` runs occupy and supersede the single foreground `active_run` slot.
        // Background and preview lanes run concurrently without cancelling each other or foreground!
        if summary.mode == ExecutionMode::Drive {
            let mut active = self.active_run.lock().await;
            if let Some(prev) = active.take() {
                prev.cancel.cancel();
            }
            *active = Some(ActiveRunHandle {
                summary,
                cancel: cancel.clone(),
            });
        }
        (cancel, lease)
    }

    pub(crate) async fn finish_active_run_public(&self, record: RunRecord) {
        self.finish_active_run(record).await;
    }

    async fn finish_active_run(&self, record: RunRecord) {
        // Take all locks before claiming the record, so dropping this future cannot lose it.
        let mut pending = self.pending_approval.lock().await;
        if pending
            .as_ref()
            .is_some_and(|slot| slot.info.run_id == record.run_id)
        {
            *pending = None;
        }
        drop(pending);
        let mut active = self.active_run.lock().await;
        let mut hist = self.history.write().await;
        if !self.lanes.unregister_lane(&record.run_id).await {
            return;
        }
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&record.run_id);
        {
            if active
                .as_ref()
                .is_some_and(|a| a.summary.run_id == record.run_id)
            {
                *active = None;
            }
        }
        {
            if hist.len() >= 50 {
                hist.pop_front();
            }
            hist.push_back(record.clone());
        }
        let _ = self.events_tx.send(EngineEvent::RunFinished { record });
    }

    pub(crate) fn emit_step_public(&self, run_id: &str, step: &StepOutcome) {
        self.emit_step(run_id, step);
    }

    fn emit_step(&self, run_id: &str, step: &StepOutcome) {
        if let Some(steps) = self
            .progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(run_id)
        {
            steps.push(step.clone());
        }
        let _ = self.events_tx.send(EngineEvent::Step {
            run_id: run_id.to_string(),
            step: step.clone(),
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_window_frame(
        &self,
        app: &str,
        window_title: &str,
        window_id: u32,
        bounds: Rect,
        mode: &str,
    ) {
        let default_state = if mode.eq_ignore_ascii_case("drive") {
            "acting"
        } else {
            "observing"
        };
        self.emit_overlay_window_frame_with_state(
            app,
            window_title,
            window_id,
            bounds,
            mode,
            default_state,
        );
    }

    pub fn emit_overlay_window_frame_with_state(
        &self,
        app: &str,
        window_title: &str,
        window_id: u32,
        bounds: Rect,
        mode: &str,
        state: &str,
    ) {
        // Strict v1.8 Dual-Track guard: never emit window glow border in background mode.
        if mode.eq_ignore_ascii_case("background") {
            return;
        }
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "window_frame".to_string(),
            app: Some(app.to_string()),
            window_title: Some(window_title.to_string()),
            window_id: Some(window_id),
            bounds: Some(bounds),
            mode: Some(mode.to_string()),
            x: None,
            y: None,
            label: None,
            role: None,
            action_kind: None,
            button: None,
            run_id: None,
            state: Some(state.to_string()),
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_target_highlight(
        &self,
        window_id: u32,
        bounds: Rect,
        label: &str,
        role: &str,
    ) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "target_highlight".to_string(),
            app: None,
            window_title: None,
            window_id: Some(window_id),
            bounds: Some(bounds),
            mode: None,
            x: None,
            y: None,
            label: Some(label.to_string()),
            role: Some(role.to_string()),
            action_kind: None,
            button: None,
            run_id: None,
            state: None,
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_pointer_move(
        &self,
        window_id: Option<u32>,
        x: f64,
        y: f64,
        label: Option<&str>,
        action_kind: &str,
    ) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "pointer_move".to_string(),
            app: None,
            window_title: None,
            window_id,
            bounds: None,
            mode: None,
            x: Some(x),
            y: Some(y),
            label: label.map(ToString::to_string),
            role: None,
            action_kind: Some(action_kind.to_string()),
            button: None,
            run_id: None,
            state: None,
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_click_ripple(&self, window_id: Option<u32>, x: f64, y: f64, button: &str) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "click_ripple".to_string(),
            app: None,
            window_title: None,
            window_id,
            bounds: None,
            mode: None,
            x: Some(x),
            y: Some(y),
            label: None,
            role: None,
            action_kind: None,
            button: Some(button.to_string()),
            run_id: None,
            state: None,
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_hud_status(
        &self,
        run_id: Option<&str>,
        state: &str,
        step_text: &str,
        elapsed_ms: u64,
        provider: Option<&str>,
    ) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "hud_status".to_string(),
            app: None,
            window_title: None,
            window_id: None,
            bounds: None,
            mode: None,
            x: None,
            y: None,
            label: None,
            role: None,
            action_kind: None,
            button: None,
            run_id: run_id.map(ToString::to_string),
            state: Some(state.to_string()),
            step_text: Some(step_text.to_string()),
            elapsed_ms: Some(elapsed_ms),
            provider: provider.map(ToString::to_string),
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub fn emit_overlay_approval_request(&self, info: &PendingApprovalInfo) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "approval_request".to_string(),
            app: Some(info.app.clone()),
            window_title: Some(info.window_title.clone()),
            window_id: None,
            bounds: info.bounds,
            mode: None,
            x: None,
            y: None,
            label: Some(info.code.clone()),
            role: None,
            action_kind: Some("approval".to_string()),
            button: None,
            run_id: Some(info.run_id.clone()),
            state: Some("pending".to_string()),
            step_text: Some(info.action.clone()),
            elapsed_ms: None,
            provider: None,
            reason: Some(info.reason.clone()),
            approval_id: Some(info.approval_id.clone()),
            action: Some(info.action.clone()),
            expires_at_ms: Some(info.expires_at_ms),
            timeout_ms: Some(info.timeout_ms),
            decision: None,
            at_ms: info.created_at_ms,
        });
    }

    pub fn emit_overlay_approval_resolved(&self, approval_id: &str, run_id: &str, decision: &str) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "approval_resolved".to_string(),
            app: None,
            window_title: None,
            window_id: None,
            bounds: None,
            mode: None,
            x: None,
            y: None,
            label: None,
            role: None,
            action_kind: Some("approval".to_string()),
            button: None,
            run_id: Some(run_id.to_string()),
            state: Some(decision.to_string()),
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: Some(approval_id.to_string()),
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: Some(decision.to_string()),
            at_ms: now_ms(),
        });
    }

    pub async fn voice_session_state(&self) -> VoiceSessionState {
        self.voice_session.read().await.clone()
    }

    pub async fn update_voice_session_state(
        &self,
        open: bool,
        phase: Option<String>,
        partial_text: Option<String>,
        final_text: Option<String>,
        preset_label: Option<String>,
        barge_in_count: Option<u64>,
    ) -> VoiceSessionState {
        let now = now_ms();
        let normalized_phase = phase
            .as_deref()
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

        let mut guard = self.voice_session.write().await;
        let next = VoiceSessionState {
            open,
            phase: normalized_phase,
            partial_text: partial_text
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            final_text: final_text
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            preset_label: preset_label
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| guard.preset_label.clone()),
            barge_in_count: barge_in_count.unwrap_or(guard.barge_in_count),
            updated_at_ms: now,
        };
        *guard = next.clone();
        drop(guard);

        self.voice_bridge
            .set_island_state(next.open, Some(&next.phase));

        let _ = self.events_tx.send(EngineEvent::VoiceSessionState {
            open: next.open,
            phase: next.phase.clone(),
            partial_text: next.partial_text.clone(),
            final_text: next.final_text.clone(),
            preset_label: next.preset_label.clone(),
            barge_in_count: next.barge_in_count,
            at_ms: now,
        });
        next
    }

    pub fn emit_overlay_voice_command(&self, kind: &str, locale: Option<&str>) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: kind.to_string(),
            app: None,
            window_title: None,
            window_id: None,
            bounds: None,
            mode: None,
            x: None,
            y: None,
            label: locale
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            role: None,
            action_kind: Some("voice".to_string()),
            button: None,
            run_id: None,
            state: None,
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: None,
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }

    pub async fn voice_status(&self, limit: Option<usize>) -> VoiceStatusPayload {
        let voice_engine = self.config.read().await.speech.voice_engine.clone();
        let session = self.voice_session_state().await;
        self.voice_bridge.snapshot(
            &voice_engine,
            &session,
            limit.unwrap_or(DEFAULT_VOICE_TRANSCRIPTS_LIMIT),
        )
    }

    async fn await_voice_ready(&self, wait_ms: u64) {
        let capped_ms = wait_ms.min(MAX_VOICE_WAIT_MS);
        if capped_ms == 0 {
            return;
        }
        let expects_realtime = self.config.read().await.speech.voice_engine == "cloud-realtime";
        let is_ready = || {
            if expects_realtime {
                self.voice_bridge.is_realtime_connected()
            } else {
                self.voice_bridge.is_island_open() || self.voice_bridge.is_realtime_connected()
            }
        };
        if is_ready() {
            return;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(capped_ms);
        loop {
            let notified = self.voice_bridge.state_notify.notified();
            if is_ready() {
                return;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return;
            }
            if tokio::time::timeout(remaining, notified).await.is_err() {
                return;
            }
        }
    }

    pub async fn voice_start(&self, req: VoiceStartRequest) -> VoiceStartResult {
        let t0 = Instant::now();
        self.emit_overlay_voice_command("voice_panel_open", None);
        self.await_voice_ready(req.wait_ready_ms).await;

        let mut delivered_via = "opened_only".to_string();
        let mut spoken = false;

        if let Some(ctx) = req
            .context
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Ok(res) = self
                .voice_say(VoiceSayRequest {
                    text: ctx.to_string(),
                    speak: false,
                    auto_open: false,
                    fallback_tts: false,
                    wait_ready_ms: 0,
                })
                .await
        {
            delivered_via = res.delivered_via;
        }

        if let Some(say_text) = req.say.as_deref().map(str::trim).filter(|s| !s.is_empty())
            && let Ok(res) = self
                .voice_say(VoiceSayRequest {
                    text: say_text.to_string(),
                    speak: req.speak,
                    auto_open: false,
                    fallback_tts: false,
                    wait_ready_ms: 0,
                })
                .await
        {
            delivered_via = res.delivered_via;
            spoken = res.spoken;
        }

        let rt_meta = self.voice_bridge.active_realtime_metadata();
        let realtime_connected = rt_meta.is_some();
        let island_open = self.voice_bridge.is_island_open() || realtime_connected;

        VoiceStartResult {
            ok: true,
            island_open,
            realtime_connected,
            delivered_via,
            spoken,
            provider: rt_meta.as_ref().map(|m| m.provider.clone()),
            model: rt_meta.as_ref().map(|m| m.model.clone()),
            dialect: rt_meta.as_ref().map(|m| m.dialect.clone()),
            elapsed_ms: t0.elapsed().as_millis() as u64,
        }
    }

    pub async fn voice_stop(&self) -> VoiceStopResult {
        self.emit_overlay_voice_command("voice_panel_close", None);
        let _ = self
            .update_voice_session_state(false, Some("closed".to_string()), None, None, None, None)
            .await;
        VoiceStopResult {
            ok: true,
            island_open: false,
        }
    }

    pub async fn voice_say(&self, req: VoiceSayRequest) -> Result<VoiceSayResult, String> {
        let clipped = clip_voice_text(&req.text, MAX_VOICE_SAY_CHARS);
        if clipped.is_empty() {
            return Err("`text` must be non-empty".to_string());
        }

        // Always record in the shared voice transcript ring buffer and broadcast the
        // lightweight subtitle/notice event.
        self.voice_bridge
            .record_transcript("agent", &clipped, "agent_bridge");
        let _ = self.events_tx.send(EngineEvent::AgentVoiceSay {
            text: clipped.clone(),
            speak: req.speak,
            at_ms: now_ms(),
        });

        // Privacy & mic-safety guardrail: NEVER auto-open the Live Voice Floating Island
        // unless the caller explicitly sets `autoOpen: true`.
        if !self.voice_bridge.is_realtime_connected()
            && !self.voice_bridge.is_island_open()
            && req.auto_open
        {
            self.emit_overlay_voice_command("voice_panel_open", None);
            self.await_voice_ready(req.wait_ready_ms).await;
        }

        if let Some(rt_meta) = self.voice_bridge.inject_realtime(RealtimeInjectCommand {
            text: clipped.clone(),
            speak: req.speak,
            role: "agent".to_string(),
        }) {
            return Ok(VoiceSayResult {
                ok: true,
                voice_active: true,
                island_open: true,
                realtime_connected: true,
                delivered_via: "cloud_realtime".to_string(),
                spoken: req.speak,
                provider: Some(rt_meta.provider),
                model: Some(rt_meta.model),
                dialect: Some(rt_meta.dialect),
                text: clipped,
            });
        }

        let island_open = self.voice_bridge.is_island_open();
        let (delivered_via, spoken) = if req.speak && req.fallback_tts {
            if spawn_macos_tts(&clipped) {
                ("macos_tts".to_string(), true)
            } else if island_open {
                ("local_island_subtitle".to_string(), false)
            } else {
                ("buffered_only".to_string(), false)
            }
        } else if island_open {
            ("local_island_subtitle".to_string(), false)
        } else {
            ("buffered_only".to_string(), false)
        };

        Ok(VoiceSayResult {
            ok: true,
            voice_active: island_open,
            island_open,
            realtime_connected: false,
            delivered_via,
            spoken,
            provider: None,
            model: None,
            dialect: None,
            text: clipped,
        })
    }

    pub fn emit_overlay_clear(&self, reason: &str) {
        let _ = self.events_tx.send(EngineEvent::OverlayHint {
            kind: "overlay_clear".to_string(),
            app: None,
            window_title: None,
            window_id: None,
            bounds: None,
            mode: None,
            x: None,
            y: None,
            label: None,
            role: None,
            action_kind: None,
            button: None,
            run_id: None,
            state: None,
            step_text: None,
            elapsed_ms: None,
            provider: None,
            reason: Some(reason.to_string()),
            approval_id: None,
            action: None,
            expires_at_ms: None,
            timeout_ms: None,
            decision: None,
            at_ms: now_ms(),
        });
    }
}

fn is_overlay_or_system_app(app_name: &str) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.contains("skyglide")
        || matches!(
            lower.as_str(),
            "window server"
                | "dock"
                | "control center"
                | "notification center"
                | "spotlight"
                | "systemuiserver"
        )
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Spawns macOS `/usr/bin/say` non-blocking via plain argv (never shell interpolation).
fn spawn_macos_tts(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let say_path = std::path::Path::new("/usr/bin/say");
    if !say_path.is_file() {
        return false;
    }
    std::process::Command::new(say_path)
        .arg("-r")
        .arg("200")
        .arg("--")
        .arg(trimmed)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}
