use crate::config::ExecutionMode;
use crate::engine::executor::{
    ActParams, ApplyParams, LaunchParams, ObserveParams, SkyGlideEngine, TaskParams, WatchParams,
};
use crate::engine::orca_bridge::{AgentHandoffRequest, AgentReadRequest};
use crate::engine::voice_bridge::{VoiceSayRequest, VoiceStartRequest};
use crate::engine::workflow::WorkflowParams;
use crate::platform::TargetSelector;
use serde_json::{Map, Value, json};

pub const TOOL_NAME: &str = "skyglide";

pub fn tool_definition() -> Value {
    let mut props = Map::new();
    props.insert(
        "op".to_string(),
        json!({
            "type": "string",
            "enum": ["status", "lanes", "apps", "windows", "observe", "launch", "act", "apply", "task", "workflow", "watch", "stop", "agents", "handoff", "agent_read", "voice_status", "voice_start", "voice_stop", "voice_say"],
            "description": "Operation to perform. MCP/CLI default to non-interfering `background` mode (zero screen stealing, multi-lane concurrent). Pass a unique `session` ID per agent/chat. Use `lanes` to inspect active lanes, `stop({ session })` for scoped cancel, `handoff`/`agents`/`agent_read` for Orca Agent chats, and `voice_*` for Live Voice."
        }),
    );
    props.insert(
        "session".to_string(),
        json!({ "type": "string", "description": "Isolated lane/session ID for multi-agent concurrent execution (`observe`, `launch`, `act`, `apply`, `task`, `workflow`, `watch`, `stop`; alias `lane`). Defaults to `\"default\"`. Keeps `since: \"latest\"` frame baselines and scoped `stop` strictly isolated across concurrent Orca Agents." }),
    );
    props.insert(
        "newWindow".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"launch\"` (especially Google Chrome / Chromium browsers in `background` mode): open a dedicated new background window (`--new-window`) without activating/foregrounding, and return its exact `windowId` + `dedicatedWindow: true`." }),
    );
    props.insert(
        "all".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"stop\"`: cancel foreground `drive` AND every active background lane (`all: true`). Omit to stop only foreground (or specify `session` for scoped single-lane stop)." }),
    );
    props.insert(
        "app".to_string(),
        json!({ "type": "string", "description": "App name substring filter, app name/path for `launch`, or virtual surface (`Screen`, `Dock`, `Desktop`, `MenuBar`, `ControlCenter`, `NotificationCenter`)." }),
    );
    props.insert(
        "pid".to_string(),
        json!({ "oneOf": [{ "type": "integer" }, { "type": "string" }], "description": "Target process PID (integer or numeric string)." }),
    );
    props.insert(
        "bundleId".to_string(),
        json!({ "type": "string", "description": "Target bundle identifier (e.g. `com.apple.dock`)." }),
    );
    props.insert(
        "window".to_string(),
        json!({ "type": "string", "description": "Window title substring filter." }),
    );
    props.insert(
        "windowId".to_string(),
        json!({ "oneOf": [{ "type": "integer" }, { "type": "string" }], "description": "Exact CGWindowID." }),
    );
    props.insert(
        "query".to_string(),
        json!({ "type": "string", "description": "Filter string (`|`-separated for `observe`; searches running + Dock + installed apps for `apps`)." }),
    );
    props.insert(
        "installed".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"apps\"`: include Dock items and installed macOS apps even when `query` is omitted." }),
    );
    props.insert(
        "viaDock".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"launch\"`: force or disable launching via Dock AXPress (default auto-prefers Dock if present; disabled automatically when `url` is supplied)." }),
    );
    props.insert(
        "url".to_string(),
        json!({ "type": "string", "description": "For `op: \"launch\"`: URL (`http://`, `https://`, `file://`, `mailto:`, `orca://`) to open directly in the target app via `/usr/bin/open -a <app> <url>`, returning `window` + `afterObservation` in one turn." }),
    );
    props.insert(
        "since".to_string(),
        json!({ "type": "string", "description": "For `op: \"observe\"`: `\"latest\"` or a previous `frame` ID to return a compact incremental diff (`NO_CHANGE` or `+ #new_idx ...` / `- ...` lines) instead of repeating unchanged nodes." }),
    );
    props.insert(
        "observeAfter".to_string(),
        json!({ "type": "boolean", "description": "For `act`/`apply`/`launch`/`workflow`: automatically return post-action `window` (including browser `url`) and `afterObservation` compact snapshot/diff in the same call (default `true` when `mode != \"preview\"`; pass `false` to opt out, or `true` in `preview` for read-only observe)." }),
    );
    props.insert(
        "observeQuery".to_string(),
        json!({ "type": "string", "description": "Optional `|`-separated filter applied to `afterObservation` on `act`/`apply`/`launch`/`workflow`." }),
    );
    props.insert(
        "observeMaxNodes".to_string(),
        json!({ "type": "integer", "minimum": 1, "maximum": 120, "description": "Max AX nodes returned in `afterObservation` (default 40, clamped 1..120)." }),
    );
    props.insert(
        "observeDiff".to_string(),
        json!({ "type": "boolean", "description": "Emit `afterObservation` as a compact diff against the cached baseline frame when possible (default `true`)." }),
    );
    props.insert(
        "mode".to_string(),
        json!({
            "type": "string",
            "enum": ["preview", "background", "drive"],
            "description": "Execution mode override (`background` = default for MCP/CLI: strict no-foreground, zero screen/cursor stealing, multi-lane concurrent; `drive` = focused foreground HID with virtual pointer & HUD — use ONLY when user explicitly requests foreground control; `preview` = dry-run). Omit to use `agentDefaultMode` (`background`)."
        }),
    );
    props.insert(
        "allowRisky".to_string(),
        json!({ "type": "boolean", "description": "Permit sensitive actions or hotkeys." }),
    );
    props.insert(
        "includeMenus".to_string(),
        json!({ "type": "boolean", "description": "Include AXMenuBar items in observe/act/apply/task." }),
    );
    props.insert(
        "table".to_string(),
        json!({ "type": "boolean", "description": "Return structured table extraction." }),
    );
    props.insert(
        "vision".to_string(),
        json!({ "type": "boolean", "description": "Attach compact resized JPEG screenshot (<= 1280px, `image/jpeg`) as a standard MCP `image` content block for visual inspection of icons, thumbnails, colors, and layouts." }),
    );
    props.insert(
        "som".to_string(),
        json!({ "type": "boolean", "description": "Annotate compact JPEG screenshot with Set-of-Mark numbered boxes (`#1`, `#2`, ...) and incremental `pixelDiff`, emitted as a standard MCP `image` content block." }),
    );
    props.insert(
        "somGrid".to_string(),
        json!({ "type": "boolean", "description": "Force-enable or disable the 10x10 normalized coordinate grid (0..999) on SoM screenshots." }),
    );
    props.insert(
        "ocr".to_string(),
        json!({ "type": "boolean", "description": "Run on-device Apple Vision OCR on the window to extract visible text with exact sub-range screen coordinates (useful for Canvas/game/Electron/Web views). Also triggered automatically when `query` matches 0 AX nodes." }),
    );
    props.insert(
        "screenOnly".to_string(),
        json!({ "type": "boolean", "description": "Capture screenshot without AX text." }),
    );
    props.insert(
        "maxNodes".to_string(),
        json!({ "type": "integer", "description": "Override AX walk node cap." }),
    );
    props.insert(
        "plan".to_string(),
        json!({
            "oneOf": [
                { "type": "string" },
                { "type": "array", "items": { "type": "string" } }
            ],
            "description": "Compact SkyGlide DSL command(s) for zero-LLM `op: \"act\"` (newline-separated string or array of lines). Supports multi-step single-turn flows: `launch \"App\"`, `open_url \"https://...\"` (or `open_url \"App\" \"url\"`), `wait_for \"A|B\" [ms]`, `click #9`, `click frame:<id>:#9`, `hover #5`, `type #3 \"text\"`, `shortcut \"cmd+l\"`, `press`, `scroll`."
        }),
    );
    props.insert(
        "goal".to_string(),
        json!({ "type": "string", "description": "Natural-language or DSL goal for `op: \"task\"` (Layer 0 handles common open/hover/click/scroll/hotkey directives in 0ms; complex goals invoke internal planner)." }),
    );
    props.insert(
        "rounds".to_string(),
        json!({ "type": "integer", "minimum": 1, "maximum": 12, "description": "Max replan rounds for `task`." }),
    );
    props.insert(
        "useResponsesApi".to_string(),
        json!({ "type": "boolean", "description": "Use OpenAI /responses SSE instead of /chat/completions." }),
    );
    props.insert(
        "path".to_string(),
        json!({ "type": "array", "items": { "type": "string" }, "description": "Ordered navigation targets for `apply`." }),
    );
    props.insert(
        "menu".to_string(),
        json!({ "type": "array", "items": { "type": "string" }, "description": "Menu path for `apply`." }),
    );
    props.insert(
        "enable".to_string(),
        json!({ "type": "array", "items": { "type": "string" }, "description": "Checkboxes to enable for `apply`." }),
    );
    props.insert(
        "disable".to_string(),
        json!({ "type": "array", "items": { "type": "string" }, "description": "Checkboxes to disable for `apply`." }),
    );
    props.insert(
        "fields".to_string(),
        json!({
            "type": "array",
            "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 },
            "description": "Pairs of [label, value] for `apply`."
        }),
    );
    props.insert(
        "submit".to_string(),
        json!({ "type": "string", "description": "Submit/save button label for `apply`." }),
    );
    props.insert(
        "items".to_string(),
        json!({ "type": "array", "items": { "type": "object" }, "description": "Batch menu/item specs for `apply`." }),
    );
    props.insert(
        "actions".to_string(),
        json!({ "type": "array", "items": { "type": "object" }, "description": "Ordered action objects for `apply` (e.g. `[{\"action\":\"wait\",\"ms\":10}]`)." }),
    );
    props.insert(
        "replacements".to_string(),
        json!({
            "type": "array",
            "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 },
            "description": "Pairs of [oldLine, newLine] for plain-text replacement in `apply`."
        }),
    );
    props.insert(
        "until".to_string(),
        json!({ "type": "string", "description": "Receipt text expected after `apply`." }),
    );
    props.insert(
        "timeoutMs".to_string(),
        json!({ "type": "integer", "description": "Timeout for `watch` in milliseconds." }),
    );
    props.insert(
        "expect".to_string(),
        json!({ "type": "string", "description": "Text expected during `watch`." }),
    );
    props.insert(
        "reason".to_string(),
        json!({ "type": "string", "description": "Reason recorded on `stop`." }),
    );
    props.insert(
        "prompt".to_string(),
        json!({ "type": "string", "description": "Task instruction to hand off to an Orca Agent chat (`op: \"handoff\"`)." }),
    );
    props.insert(
        "delivery".to_string(),
        json!({
            "type": "string",
            "enum": ["new_chat", "active_chat", "session"],
            "description": "Delivery mode for `op: \"handoff\"`: `new_chat` (default, focused new chat in active workspace), `active_chat`, or `session`."
        }),
    );
    props.insert(
        "sessionId".to_string(),
        json!({ "type": "string", "description": "Target Orca chat `orcaSessionId` for `handoff` (`delivery: \"session\"`) or `agent_read`." }),
    );
    props.insert(
        "sessionQuery".to_string(),
        json!({ "type": "string", "description": "Fuzzy title/repo/workspace query to match an existing Orca chat for `handoff` or `agent_read`." }),
    );
    props.insert(
        "workspace".to_string(),
        json!({ "type": "string", "description": "Target workspace/repo name filter for `agents` or `handoff` (`delivery: \"new_chat\"`)." }),
    );
    props.insert(
        "agent".to_string(),
        json!({ "type": "string", "description": "Optional Orca agent ID (e.g. `antigravity`, `codex`, `claude`) for `op: \"handoff\"`." }),
    );
    props.insert(
        "attachScreen".to_string(),
        json!({ "type": "boolean", "description": "Attach crisp screenshot + OCR evidence on `op: \"handoff\"` (default true)." }),
    );
    props.insert(
        "includeOcr".to_string(),
        json!({ "type": "boolean", "description": "Include Apple Vision OCR text excerpt on `op: \"handoff\"` (default true)." }),
    );
    props.insert(
        "focus".to_string(),
        json!({ "type": "boolean", "description": "Focus the launched Orca chat window on `op: \"handoff\"` (default true)." }),
    );
    props.insert(
        "screenNotes".to_string(),
        json!({ "type": "string", "description": "Optional extra visual observations to include in the `op: \"handoff\"` prompt." }),
    );
    props.insert(
        "now".to_string(),
        json!({ "type": "boolean", "description": "Pass `--now` to `orca agent send` when delivering into an existing busy chat." }),
    );
    props.insert(
        "state".to_string(),
        json!({ "type": "string", "description": "Optional state filter (`working`, `done`, `blocked`, `waiting`) for `op: \"agents\"`." }),
    );
    props.insert(
        "limit".to_string(),
        json!({ "type": "integer", "description": "Maximum results/entries returned by `agents`, `agent_read`, or `voice_status` (default 10, max 24 for transcripts)." }),
    );
    props.insert(
        "text".to_string(),
        json!({ "type": "string", "description": "Message text to inject/speak via `op: \"voice_say\"` (or opening briefing for `op: \"voice_start\"`)." }),
    );
    props.insert(
        "say".to_string(),
        json!({ "type": "string", "description": "Optional opening spoken briefing for `op: \"voice_start\"` (also accepted as alias for `text` on `voice_say`)." }),
    );
    props.insert(
        "context".to_string(),
        json!({ "type": "string", "description": "Optional silent background context injected into live voice memory on `op: \"voice_start\"` (not spoken aloud)." }),
    );
    props.insert(
        "speak".to_string(),
        json!({ "type": "boolean", "description": "For `voice_say` / `voice_start`: speak aloud via Cloud Realtime voice (default true; set false for silent context injection)." }),
    );
    props.insert(
        "autoOpen".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"voice_say\"`: explicitly open the Live Voice Floating Island if closed (default false to protect microphone privacy)." }),
    );
    props.insert(
        "fallbackTts".to_string(),
        json!({ "type": "boolean", "description": "For `op: \"voice_say\"`: fall back to macOS `/usr/bin/say` if Cloud Realtime voice is offline (default false)." }),
    );
    props.insert(
        "waitReadyMs".to_string(),
        json!({ "type": "integer", "description": "Maximum milliseconds to wait for live voice readiness on `voice_start` or `voice_say(autoOpen=true)`." }),
    );
    props.insert(
        "steps".to_string(),
        json!({
            "type": "array",
            "description": "Shorthand top-level step array for `op: \"workflow\"` (alias for `workflow.steps`).",
            "items": { "type": "object" }
        }),
    );
    props.insert("workflow".to_string(), workflow_schema());

    json!({
        "name": TOOL_NAME,
        "description": "Dual-Track Skydive-edition macOS Computer-Use + Live Realtime Voice Bridge engine. DEFAULT MODE = `background` (Strict No-Foreground Contract: zero focus/screen/cursor stealing, multi-lane concurrent across windows!). MULTI-LANE & TURN-MINIMIZATION RULES: (1) Always pass a unique `session` ID per agent/chat (e.g. `session: \"task-1\"`) so `since: \"latest\"` diffs and scoped `stop` stay isolated across concurrent agents. (2) For a dedicated background browser window, call `launch({ app: \"Google Chrome\", url: \"https://...\", newWindow: true, session })` and bind the returned `windowId`. (3) NEVER escalate to `mode: \"drive\"` unless the user explicitly requested visible foreground control (or authorized foreground after `backgroundUnavailable: true`). (4) NEVER pre-poll `windows`/`apps` when app name is known, and NEVER follow `act`/`apply`/`launch`/`workflow` with a separate `observe` — `observeAfter` is ON by default and returns `window`, browser `url`, `focusPreserved`, `route`, and compact `afterObservation`. (5) Batch steps into ONE `act` plan (`open_url`, `launch`, `wait_for`, `click`, `type`, `key`, `scroll`). Use `lanes` to inspect concurrent lanes and `stop({ session })` for scoped cancellation.",
        "inputSchema": {
            "type": "object",
            "required": ["op"],
            "properties": Value::Object(props)
        }
    })
}

fn workflow_schema() -> Value {
    let extract_item = json!({
        "type": "object",
        "required": ["var", "from"],
        "properties": {
            "var": { "type": "string" },
            "from": { "type": "string", "enum": ["tree_regex", "table_cell", "field_value", "frame"] },
            "pattern": { "type": "string" },
            "row": { "type": "integer" },
            "column": { "oneOf": [{ "type": "integer" }, { "type": "string" }] },
            "field": { "type": "string" }
        }
    });
    let assert_obj = json!({
        "type": "object",
        "properties": {
            "contains": { "type": "string" },
            "notContains": { "type": "string" },
            "varEquals": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 }
        }
    });
    let step_item = json!({
        "type": "object",
        "required": ["op"],
        "properties": {
            "id": { "type": "string" },
            "app": { "type": "string" },
            "pid": { "oneOf": [{ "type": "integer" }, { "type": "string" }] },
            "window": { "type": "string" },
            "windowId": { "oneOf": [{ "type": "integer" }, { "type": "string" }] },
            "op": { "type": "string", "enum": ["observe", "launch", "apply", "act", "task", "watch"] },
            "mode": { "type": "string", "enum": ["preview", "background", "drive"] },
            "allowRisky": { "type": "boolean" },
            "viaDock": { "type": "boolean" },
            "newWindow": { "type": "boolean" },
            "url": { "type": "string" },
            "since": { "type": "string" },
            "query": { "type": "string" },
            "table": { "type": "boolean" },
            "vision": { "type": "boolean" },
            "som": { "type": "boolean" },
            "ocr": { "type": "boolean" },
            "fields": { "type": "array", "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 } },
            "enable": { "type": "array", "items": { "type": "string" } },
            "disable": { "type": "array", "items": { "type": "string" } },
            "path": { "type": "array", "items": { "type": "string" } },
            "menu": { "type": "array", "items": { "type": "string" } },
            "items": { "type": "array", "items": { "type": "object" } },
            "replacements": { "type": "array", "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 } },
            "submit": { "type": "string" },
            "plan": { "oneOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }] },
            "goal": { "type": "string" },
            "until": { "type": "string" },
            "expect": { "type": "string" },
            "timeoutMs": { "type": "integer" },
            "extract": { "type": "array", "items": extract_item },
            "assert": assert_obj
        }
    });
    json!({
        "description": "Cross-window multi-app macro definition for `op: \"workflow\"`. Accepts an object `{ name?, stopOnError?, steps }`, a bare array of steps `[...]`, or a JSON string of either.",
        "oneOf": [
            {
                "type": "object",
                "required": ["steps"],
                "properties": {
                    "name": { "type": "string", "description": "Optional human-readable workflow name." },
                    "stopOnError": { "type": "boolean", "description": "Stop executing remaining steps on first failure (default true)." },
                    "mode": { "type": "string", "enum": ["preview", "background", "drive"] },
                    "allowRisky": { "type": "boolean" },
                    "steps": {
                        "type": "array",
                        "description": "Sequential workflow steps across apps/windows with optional `extract` and `assert`.",
                        "items": step_item
                    }
                }
            },
            {
                "type": "array",
                "items": step_item
            },
            {
                "type": "string"
            }
        ]
    })
}

fn normalize_mode_field(obj: &mut Map<String, Value>) {
    if let Some(Value::String(s)) = obj.get("mode").cloned() {
        let norm = s.trim().to_ascii_lowercase();
        if norm.is_empty() {
            obj.remove("mode");
        } else {
            obj.insert("mode".to_string(), Value::String(norm));
        }
    }
}

fn normalize_common_args(obj: &mut Map<String, Value>) {
    normalize_mode_field(obj);

    // Normalize `pid`: accept integer, float-integer, or numeric string
    if let Some(pid_val) = obj.get("pid").cloned() {
        match pid_val {
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    obj.remove("pid");
                } else if let Ok(parsed) = trimmed.parse::<i32>() {
                    obj.insert("pid".to_string(), json!(parsed));
                }
            }
            Value::Number(n) => {
                if let Some(f) = n.as_f64()
                    && n.as_i64().is_none()
                    && f.fract() == 0.0
                    && f >= 1.0
                    && f <= i32::MAX as f64
                {
                    obj.insert("pid".to_string(), json!(f as i32));
                }
            }
            Value::Null => {
                obj.remove("pid");
            }
            _ => {}
        }
    }

    // If `pid` is missing and `app` is a pure positive integer string (e.g. "75492"), treat as pid
    if !obj.contains_key("pid")
        && let Some(Value::String(app_str)) = obj.get("app").cloned()
    {
        let trimmed = app_str.trim();
        if !trimmed.is_empty()
            && trimmed.chars().all(|c| c.is_ascii_digit())
            && let Ok(parsed) = trimmed.parse::<i32>()
            && parsed > 0
        {
            obj.insert("pid".to_string(), json!(parsed));
            obj.remove("app");
        }
    }

    // Normalize `windowId`: accept integer or numeric string
    if let Some(Value::String(s)) = obj.get("windowId").cloned() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            obj.remove("windowId");
        } else if let Ok(parsed) = trimmed.parse::<u32>() {
            obj.insert("windowId".to_string(), json!(parsed));
        }
    }

    // Normalize `lane` alias -> `session` (never clobbering `sessionId` used by handoff/agent_read)
    if !obj.contains_key("session")
        && let Some(lane_val) = obj.remove("lane")
    {
        obj.insert("session".to_string(), lane_val);
    }
}

fn normalize_plan_field(obj: &mut Map<String, Value>) -> Result<(), String> {
    if !obj.contains_key("plan")
        && let Some(v) = obj.remove("commands").or_else(|| obj.remove("dsl"))
    {
        obj.insert("plan".to_string(), v);
    }
    let Some(raw_plan) = obj.get("plan").cloned() else {
        return Err(
            "missing required `plan` (DSL string or array of lines) for `op: \"act\"`".to_string(),
        );
    };
    let lines: Vec<Value> = match raw_plan {
        Value::String(s) => s
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| Value::String(l.to_string()))
            .collect(),
        Value::Array(arr) => {
            let mut out = Vec::new();
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| "`plan` array elements must be strings".to_string())?;
                for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    out.push(Value::String(line.to_string()));
                }
            }
            out
        }
        other => {
            return Err(format!(
                "`plan` must be a DSL string or array of strings, got {other}"
            ));
        }
    };
    obj.insert("plan".to_string(), Value::Array(lines));
    Ok(())
}

fn normalize_workflow_args(obj: &mut Map<String, Value>) -> Result<(), String> {
    let raw_wf = match obj.remove("workflow") {
        Some(Value::Null) | None => {
            if let Some(steps_val) = obj.remove("steps") {
                match steps_val {
                    Value::String(s) => {
                        let parsed: Value = serde_json::from_str(s.trim())
                            .map_err(|e| format!("invalid JSON string in `steps`: {e}"))?;
                        json!({ "steps": parsed })
                    }
                    Value::Array(arr) => json!({ "steps": arr }),
                    other => {
                        return Err(format!(
                            "`steps` must be an array or JSON string, got {other}"
                        ));
                    }
                }
            } else {
                return Err(
                    "missing `workflow` (object `{ steps }`, step array `[...]`, or JSON string)"
                        .to_string(),
                );
            }
        }
        Some(Value::String(s)) => {
            let parsed: Value = serde_json::from_str(s.trim())
                .map_err(|e| format!("invalid JSON string in `workflow`: {e}"))?;
            match parsed {
                Value::Array(arr) => json!({ "steps": arr }),
                Value::Object(map) => Value::Object(map),
                other => {
                    return Err(format!(
                        "parsed `workflow` JSON must be an object or array, got {other}"
                    ));
                }
            }
        }
        Some(Value::Array(arr)) => json!({ "steps": arr }),
        Some(Value::Object(map)) => Value::Object(map),
        Some(other) => {
            return Err(format!(
                "`workflow` must be an object, array, or JSON string, got {other}"
            ));
        }
    };

    let mut wf_obj = match raw_wf {
        Value::Object(m) => m,
        other => {
            return Err(format!(
                "normalized `workflow` must be an object, got {other}"
            ));
        }
    };
    normalize_mode_field(&mut wf_obj);
    if let Some(Value::Array(steps)) = wf_obj.get_mut("steps") {
        for step in steps.iter_mut() {
            if let Value::Object(step_map) = step {
                normalize_common_args(step_map);
            }
        }
    }
    obj.insert("workflow".to_string(), Value::Object(wf_obj));
    Ok(())
}

pub async fn dispatch_tool_call(engine: &SkyGlideEngine, args: Value) -> Result<Value, String> {
    #[cfg(debug_assertions)]
    if let Some(scope) = crate::engine::p0_stdio::scope()
        && let Some(status) = scope.check(engine, &args).await?
    {
        return Ok(status);
    }
    let agent_default_mode = engine.config.read().await.safety.agent_default_mode;
    let result = dispatch_tool_call_with_default_mode(engine, args, agent_default_mode).await;
    #[cfg(debug_assertions)]
    if let Some(scope) = crate::engine::p0_stdio::scope() {
        if let Ok(v) = &result
            && (v["status"] == "yielded_to_human" || v["focusPreserved"] == false)
        {
            return Err("P0 focus=takeover".into());
        }
        if let Ok(v) = &result
            && (v["status"].is_null() || v["status"] == "ok")
        {
            scope.verify_focus(engine).await?;
        }
        return result.map_err(|e| {
            if e.contains("window not found") || e.contains("window mismatch") {
                "P0 scope=target_window_mismatch".into()
            } else if e.contains("accessibility permission") {
                "P0 scope=ax_denied".into()
            } else {
                "P0 scope=execution_failed".into()
            }
        });
    }
    result
}

pub async fn dispatch_tool_call_with_default_mode(
    engine: &SkyGlideEngine,
    mut args: Value,
    fallback_mode: ExecutionMode,
) -> Result<Value, String> {
    if let Value::Object(ref mut map) = args {
        normalize_common_args(map);
    }

    let op = args
        .get("op")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| "missing required string field `op`".to_string())?;

    match op.as_str() {
        "status" => {
            let st = engine.status().await;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }
        "lanes" => {
            let lanes = engine.list_active_lanes().await;
            let bg_count = lanes
                .iter()
                .filter(|l| l.mode == ExecutionMode::Background)
                .count();
            Ok(json!({
                "lanes": lanes,
                "count": lanes.len(),
                "activeBackgroundLanes": bg_count
            }))
        }
        "apps" => {
            let query = args.get("query").and_then(Value::as_str);
            let installed = args
                .get("installed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let apps = engine
                .driver
                .discover_apps(query, installed)
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "apps": apps, "count": apps.len() }))
        }
        "windows" => {
            let selector: TargetSelector = serde_json::from_value(args.clone()).unwrap_or_default();
            let windows = engine
                .driver
                .list_windows(&selector)
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "windows": windows, "count": windows.len() }))
        }
        "observe" => {
            let mut params: ObserveParams =
                serde_json::from_value(args).map_err(|e| format!("invalid observe params: {e}"))?;
            if params.selector.app.is_none()
                && params.selector.pid.is_none()
                && params.selector.bundle_id.is_none()
                && params.selector.window.is_none()
                && params.selector.window_id.is_none()
                && let Ok(front) = engine.resolve_frontmost_app_selector().await
            {
                params.selector = front;
            }
            let res = engine.observe(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "launch" => {
            let mut params: LaunchParams =
                serde_json::from_value(args).map_err(|e| format!("invalid launch params: {e}"))?;
            if params.app.trim().is_empty() {
                return Err("`app` must be non-empty for `op: \"launch\"`".to_string());
            }
            if params.mode.is_none() {
                params.mode = Some(fallback_mode);
            }
            let res = engine.launch(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "act" => {
            if let Value::Object(ref mut map) = args {
                normalize_plan_field(map)?;
            }
            let mut params: ActParams =
                serde_json::from_value(args).map_err(|e| format!("invalid act params: {e}"))?;
            if params.plan.is_empty() {
                return Err("`plan` must be non-empty for `op: \"act\"`".to_string());
            }
            if params.mode.is_none() {
                params.mode = Some(fallback_mode);
            }
            let res = engine.act(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "apply" => {
            let mut params: ApplyParams =
                serde_json::from_value(args).map_err(|e| format!("invalid apply params: {e}"))?;
            if params.mode.is_none() {
                params.mode = Some(fallback_mode);
            }
            let res = engine.apply(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "task" => {
            let mut params: TaskParams =
                serde_json::from_value(args).map_err(|e| format!("invalid task params: {e}"))?;
            if params.goal.trim().is_empty() {
                return Err("`goal` must be non-empty for `op: \"task\"`".to_string());
            }
            if params.mode.is_none() {
                params.mode = Some(fallback_mode);
            }
            let res = engine.run_task(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "workflow" => {
            if let Value::Object(ref mut map) = args {
                normalize_workflow_args(map)?;
            }
            let mut params: WorkflowParams = serde_json::from_value(args)
                .map_err(|e| format!("invalid workflow params: {e}"))?;
            if params.workflow.steps.is_empty() {
                return Err("`workflow.steps` must be non-empty for `op: \"workflow\"`".to_string());
            }
            if params.mode.is_none() && params.workflow.mode.is_none() {
                params.mode = Some(fallback_mode);
            }
            let res = engine
                .run_workflow(params)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "watch" => {
            let params: WatchParams =
                serde_json::from_value(args).map_err(|e| format!("invalid watch params: {e}"))?;
            let res = engine.watch(params).await.map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "stop" => {
            let reason = args
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("stopped via MCP tool");
            let session = args.get("session").and_then(Value::as_str);
            let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
            let outcome = engine.stop_scoped(session, all, reason).await;
            serde_json::to_value(outcome).map_err(|e| e.to_string())
        }
        "agents" | "agent_list" => {
            let workspace = args.get("workspace").and_then(Value::as_str);
            let state = args.get("state").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let res = engine.list_orca_agents(workspace, state, limit).await?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "handoff" | "agent_handoff" => {
            let req: AgentHandoffRequest =
                serde_json::from_value(args).map_err(|e| format!("invalid handoff params: {e}"))?;
            let res = engine.handoff_to_orca_agent(req).await?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "agent_read" | "agent-read" => {
            let req: AgentReadRequest = serde_json::from_value(args)
                .map_err(|e| format!("invalid agent_read params: {e}"))?;
            let res = engine.read_orca_agent(req).await?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "voice_status" | "voice-status" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let res = engine.voice_status(limit).await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "voice_start" | "voice-start" => {
            let req: VoiceStartRequest = serde_json::from_value(args)
                .map_err(|e| format!("invalid voice_start params: {e}"))?;
            let res = engine.voice_start(req).await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "voice_stop" | "voice-stop" => {
            let res = engine.voice_stop().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "voice_say" | "voice-say" => {
            let req: VoiceSayRequest = serde_json::from_value(args)
                .map_err(|e| format!("invalid voice_say params: {e}"))?;
            let res = engine.voice_say(req).await?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        other => Err(format!("unsupported op `{other}`")),
    }
}

/// Strips raw base64 image payloads out of `payload` (so `content[0].text` and `structuredContent`
/// stay lean and never blow up LLM context), injects lightweight image metadata, and returns a
/// standard MCP `content` array: `[text]` or `[text, image]`.
pub fn build_mcp_content_parts(payload: &mut Value) -> Vec<Value> {
    let mut extracted_image: Option<(String, String)> = None;

    if let Value::Object(map) = payload {
        let som_b64 = map
            .remove("somImageBase64")
            .and_then(|v| v.as_str().map(ToString::to_string))
            .filter(|s| !s.is_empty());
        let raw_b64 = map
            .remove("screenshotBase64")
            .and_then(|v| v.as_str().map(ToString::to_string))
            .filter(|s| !s.is_empty());

        if let Some(b64) = som_b64.or(raw_b64) {
            let mime = map
                .get("imageMimeType")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| "image/jpeg".to_string());
            let som_marks_count = map
                .get("somMarks")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            map.insert("imageIncluded".to_string(), Value::Bool(true));
            map.insert("imageMimeType".to_string(), Value::String(mime.clone()));
            map.insert("somMarksCount".to_string(), json!(som_marks_count));
            extracted_image = Some((b64, mime));
        }
    }

    let text = if extracted_image.is_some() {
        // Keep the MCP text block strictly lean (< 15 KB) whenever a visual image block is attached!
        let mut lean = payload.clone();
        if let Value::Object(ref mut map) = lean {
            if let Some(Value::Array(marks)) = map.get_mut("somMarks") {
                for m in marks.iter_mut() {
                    if let Some(Value::String(lbl)) = m.get_mut("label")
                        && lbl.chars().count() > 48
                    {
                        let clipped: String = lbl.chars().take(48).collect();
                        *lbl = format!("{clipped}…");
                    }
                }
            }
            let initial_len = serde_json::to_string(&*map).map_or(0, |s| s.len());
            if initial_len > 14_000 {
                // Trim verbose `compactText` first so `#N` SoM marks and metadata remain intact
                let excess = initial_len - 13_200;
                if let Some(Value::String(ct)) = map.get_mut("compactText") {
                    let target_bytes = ct.len().saturating_sub(excess).max(1200);
                    if ct.len() > target_bytes {
                        let mut end = target_bytes;
                        while end > 0 && !ct.is_char_boundary(end) {
                            end -= 1;
                        }
                        *ct = format!(
                            "{}\n...[trimmed for multimodal image mode; use `query` to narrow]",
                            &ct[..end]
                        );
                    }
                }
            }
        }
        serde_json::to_string(&lean).unwrap_or_else(|_| lean.to_string())
    } else {
        serde_json::to_string_pretty(payload).unwrap_or_else(|_| payload.to_string())
    };
    let mut content = vec![json!({ "type": "text", "text": text })];
    if let Some((b64, mime)) = extracted_image {
        content.push(json!({
            "type": "image",
            "data": b64,
            "mimeType": mime
        }));
    }
    content
}
