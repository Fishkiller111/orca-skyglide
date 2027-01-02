use crate::config::ExecutionMode;
use crate::engine::batch::{ApplySpec, BatchItemSpec};
use crate::engine::dsl::parse_dsl_line;
use crate::engine::executor::{
    ActiveRunSummary, AfterObservationSummary, ApplyParams, EngineEvent, LaunchParams,
    ObserveParams, RunRecord, RunTelemetry, SkyGlideEngine, StepOutcome, TaskParams, WatchParams,
    now_ms, should_observe_after,
};
use crate::engine::safety::HumanTakeoverGuard;
use crate::engine::session::normalize_session_id;
use crate::engine::snapshot::{ExtractedTable, Snapshot};
use crate::platform::{ObserveOptions, PlatformError, TargetSelector, WindowInfo};
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Instant;

fn default_true() -> bool {
    true
}

fn deserialize_opt_u32<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("windowId must be a valid u32")),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                trimmed
                    .parse::<u32>()
                    .map(Some)
                    .map_err(|_| serde::de::Error::custom("windowId string must be a valid u32"))
            }
        }
        Some(other) => Err(serde::de::Error::custom(format!(
            "invalid windowId value: {other}"
        ))),
    }
}

fn deserialize_opt_i32<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("pid must be a valid i32")),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                trimmed
                    .parse::<i32>()
                    .map(Some)
                    .map_err(|_| serde::de::Error::custom("pid string must be a valid i32"))
            }
        }
        Some(other) => Err(serde::de::Error::custom(format!(
            "invalid pid value: {other}"
        ))),
    }
}

fn deserialize_opt_plan<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let lines: Vec<String> = s
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(ToString::to_string)
                .collect();
            Ok(Some(lines))
        }
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                match item {
                    Value::String(s) => {
                        for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
                            out.push(line.to_string());
                        }
                    }
                    other => {
                        return Err(serde::de::Error::custom(format!(
                            "plan item must be string, got: {other}"
                        )));
                    }
                }
            }
            Ok(Some(out))
        }
        Some(other) => Err(serde::de::Error::custom(format!(
            "plan must be a string or array of strings, got: {other}"
        ))),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowParams {
    pub workflow: WorkflowSpec,
    #[serde(default, alias = "lane")]
    pub session: Option<String>,
    pub mode: Option<ExecutionMode>,
    pub allow_risky: Option<bool>,
    pub observe_after: Option<bool>,
    pub observe_query: Option<String>,
    pub observe_max_nodes: Option<usize>,
    pub observe_diff: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSpec {
    pub name: Option<String>,
    #[serde(default = "default_true")]
    pub stop_on_error: bool,
    pub mode: Option<ExecutionMode>,
    pub allow_risky: Option<bool>,
    pub steps: Vec<WorkflowStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractSource {
    TreeRegex,
    TableCell,
    FieldValue,
    Frame,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ColumnRef {
    Index(usize),
    Name(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowExtract {
    pub var: String,
    pub from: ExtractSource,
    pub pattern: Option<String>,
    pub row: Option<usize>,
    pub column: Option<ColumnRef>,
    pub field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowAssert {
    pub contains: Option<String>,
    pub not_contains: Option<String>,
    pub var_equals: Option<[String; 2]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStep {
    pub id: Option<String>,
    #[serde(default)]
    pub app: String,
    #[serde(default, deserialize_with = "deserialize_opt_i32")]
    pub pid: Option<i32>,
    pub window: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_u32")]
    pub window_id: Option<u32>,
    pub op: String,
    pub mode: Option<ExecutionMode>,
    pub allow_risky: Option<bool>,
    pub via_dock: Option<bool>,
    pub new_window: Option<bool>,
    pub url: Option<String>,
    pub since: Option<String>,
    pub query: Option<String>,
    pub include_menus: Option<bool>,
    pub table: Option<bool>,
    pub vision: Option<bool>,
    pub som: Option<bool>,
    pub ocr: Option<bool>,
    pub fields: Option<Vec<[String; 2]>>,
    pub enable: Option<Vec<String>>,
    pub disable: Option<Vec<String>>,
    pub path: Option<Vec<String>>,
    pub menu: Option<Vec<String>>,
    pub items: Option<Vec<BatchItemSpec>>,
    pub replacements: Option<Vec<[String; 2]>>,
    pub submit: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_plan")]
    pub plan: Option<Vec<String>>,
    pub goal: Option<String>,
    pub until: Option<String>,
    pub expect: Option<String>,
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub extract: Vec<WorkflowExtract>,
    pub assert: Option<WorkflowAssert>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStepOutcome {
    pub id: String,
    pub index: usize,
    pub app: String,
    pub op: String,
    pub status: String,
    pub elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub extracted: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assertion_passed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub output: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowResult {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub status: String,
    pub mode: ExecutionMode,
    pub total_steps: usize,
    pub completed_steps: usize,
    pub failed_steps: usize,
    pub vars: HashMap<String, String>,
    pub steps: Vec<WorkflowStepOutcome>,
    pub total_ms: u64,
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

/// Strictly literal single-pass template substitution for `{{varName}}` placeholders.
/// Substituted values are never re-scanned or evaluated as code.
pub fn substitute_vars(input: &str, vars: &HashMap<String, String>) -> String {
    if vars.is_empty() || !input.contains("{{") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let key = after_open[..end].trim();
            let valid_key = !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if valid_key && let Some(val) = vars.get(key) {
                out.push_str(val);
            } else {
                out.push_str("{{");
                out.push_str(&after_open[..end]);
                out.push_str("}}");
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str("{{");
            rest = after_open;
            break;
        }
    }
    out.push_str(rest);
    out
}

fn sub_opt(opt: &Option<String>, vars: &HashMap<String, String>) -> Option<String> {
    opt.as_ref().map(|s| substitute_vars(s, vars))
}

fn sub_vec(opt: &Option<Vec<String>>, vars: &HashMap<String, String>) -> Vec<String> {
    opt.as_ref()
        .map(|items| items.iter().map(|s| substitute_vars(s, vars)).collect())
        .unwrap_or_default()
}

fn sub_pairs(opt: &Option<Vec<[String; 2]>>, vars: &HashMap<String, String>) -> Vec<[String; 2]> {
    opt.as_ref()
        .map(|pairs| {
            pairs
                .iter()
                .map(|[a, b]| [substitute_vars(a, vars), substitute_vars(b, vars)])
                .collect()
        })
        .unwrap_or_default()
}

fn sub_items(
    opt: &Option<Vec<BatchItemSpec>>,
    vars: &HashMap<String, String>,
) -> Vec<BatchItemSpec> {
    opt.as_ref()
        .map(|items| {
            items
                .iter()
                .map(|item| BatchItemSpec {
                    target: substitute_vars(&item.target, vars),
                    menu: item.menu.iter().map(|m| substitute_vars(m, vars)).collect(),
                    read: item.read,
                    fields: item
                        .fields
                        .iter()
                        .map(|[k, v]| [substitute_vars(k, vars), substitute_vars(v, vars)])
                        .collect(),
                    submit: sub_opt(&item.submit, vars),
                    until: sub_opt(&item.until, vars),
                })
                .collect()
        })
        .unwrap_or_default()
}

struct StepExtractionContext {
    frame: String,
    compact_text: String,
    tables: Vec<ExtractedTable>,
    snapshot: Option<Snapshot>,
}

fn run_extractions(
    rules: &[WorkflowExtract],
    ctx: &StepExtractionContext,
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for rule in rules {
        let var_name = rule.var.trim();
        if var_name.is_empty() {
            return Err("extract rule missing non-empty `var` name".to_string());
        }
        let value = match rule.from {
            ExtractSource::Frame => ctx.frame.clone(),
            ExtractSource::TreeRegex => {
                let pat = rule.pattern.as_deref().ok_or_else(|| {
                    format!("extract `{var_name}` (tree_regex) requires `pattern`")
                })?;
                let re = Regex::new(pat)
                    .map_err(|e| format!("invalid regex `{pat}` for `{var_name}`: {e}"))?;
                let caps = re.captures(&ctx.compact_text).ok_or_else(|| {
                    format!("extract `{var_name}` regex `{pat}` did not match snapshot")
                })?;
                caps.get(1)
                    .or_else(|| caps.get(0))
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default()
            }
            ExtractSource::TableCell => {
                let table = ctx.tables.first().ok_or_else(|| {
                    format!("extract `{var_name}` (table_cell) found no extracted tables")
                })?;
                let row_idx = rule.row.unwrap_or(0);
                let col_idx = match rule.column.as_ref() {
                    None => 0,
                    Some(ColumnRef::Index(i)) => *i,
                    Some(ColumnRef::Name(name)) => {
                        if let Ok(parsed) = name.trim().parse::<usize>() {
                            parsed
                        } else if let Some(header) = table.rows.first() {
                            header
                                .iter()
                                .position(|h| h.trim().eq_ignore_ascii_case(name.trim()))
                                .ok_or_else(|| {
                                    format!(
                                        "extract `{var_name}` could not find column `{name}` in table"
                                    )
                                })?
                        } else {
                            return Err(format!("extract `{var_name}` table has no rows"));
                        }
                    }
                };
                let row = table.rows.get(row_idx).ok_or_else(|| {
                    format!(
                        "extract `{var_name}` row {row_idx} out of bounds (len={})",
                        table.rows.len()
                    )
                })?;
                row.get(col_idx).cloned().ok_or_else(|| {
                    format!(
                        "extract `{var_name}` col {col_idx} out of bounds (len={})",
                        row.len()
                    )
                })?
            }
            ExtractSource::FieldValue => {
                let field_label = rule.field.as_deref().ok_or_else(|| {
                    format!("extract `{var_name}` (field_value) requires `field`")
                })?;
                let snap = ctx.snapshot.as_ref().ok_or_else(|| {
                    format!("extract `{var_name}` (field_value) has no snapshot available")
                })?;
                let el = snap.find_by_label_or_id(field_label).ok_or_else(|| {
                    format!("extract `{var_name}` field `{field_label}` not found")
                })?;
                if el.secure {
                    return Err(format!(
                        "extract `{var_name}` refused to read secure field `{}`",
                        el.label
                    ));
                }
                el.value
                    .clone()
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| el.label.clone())
            }
        };
        out.insert(var_name.to_string(), value);
    }
    Ok(out)
}

fn evaluate_assertion(
    assertion: &WorkflowAssert,
    compact_text: &str,
    vars: &HashMap<String, String>,
) -> Result<(), String> {
    let lower_text = compact_text.to_ascii_lowercase();
    if let Some(needle) = &assertion.contains {
        let resolved = substitute_vars(needle, vars);
        if !lower_text.contains(&resolved.to_ascii_lowercase()) {
            return Err(format!(
                "assertion failed: expected snapshot to contain \"{resolved}\""
            ));
        }
    }
    if let Some(forbidden) = &assertion.not_contains {
        let resolved = substitute_vars(forbidden, vars);
        if lower_text.contains(&resolved.to_ascii_lowercase()) {
            return Err(format!(
                "assertion failed: expected snapshot NOT to contain \"{resolved}\""
            ));
        }
    }
    if let Some([lhs, rhs]) = &assertion.var_equals {
        let actual = if let Some(val) = vars.get(lhs.trim()) {
            val.clone()
        } else {
            substitute_vars(lhs, vars)
        };
        let expected = substitute_vars(rhs, vars);
        if actual != expected {
            return Err(format!(
                "assertion failed: varEquals `{lhs}` expected \"{expected}\", got \"{actual}\""
            ));
        }
    }
    Ok(())
}

pub async fn execute_workflow(
    engine: &SkyGlideEngine,
    params: WorkflowParams,
) -> Result<WorkflowResult, PlatformError> {
    let total_t0 = Instant::now();
    let started_at_ms = now_ms();
    let cfg_snapshot = engine.config.read().await.clone();
    let default_mode = params
        .mode
        .or(params.workflow.mode)
        .unwrap_or(cfg_snapshot.safety.default_mode);
    let focus = super::focus::FocusWatch::for_input(&engine.driver, default_mode).await?;
    let norm_session = normalize_session_id(params.session.as_deref());
    let default_allow_risky = params
        .allow_risky
        .or(params.workflow.allow_risky)
        .unwrap_or(false);
    let run_id = format!("run_{}", &uuid::Uuid::new_v4().to_string()[..8]);
    let wf_name = params.workflow.name.clone();
    let wf_goal = wf_name
        .clone()
        .unwrap_or_else(|| format!("workflow ({} steps)", params.workflow.steps.len()));

    let (cancel, _lease) = engine
        .begin_lane_run(
            ActiveRunSummary {
                run_id: run_id.clone(),
                op: "workflow".to_string(),
                mode: default_mode,
                goal: wf_goal.clone(),
                started_at_ms,
            },
            &norm_session,
            params.workflow.steps.first().map(|s| s.app.clone()),
            None,
            None,
        )
        .await;

    let _ = engine.events_tx.send(EngineEvent::RunStarted {
        run_id: run_id.clone(),
        op: "workflow".to_string(),
        mode: default_mode,
        goal: wf_goal.clone(),
        app: params.workflow.steps.first().map(|s| s.app.clone()),
        at_ms: started_at_ms,
    });

    if default_mode != ExecutionMode::Background {
        engine.emit_overlay_hud_status(
            Some(&run_id),
            if default_mode == ExecutionMode::Preview {
                "preview"
            } else {
                "starting"
            },
            &wf_goal,
            0,
            Some("workflow"),
        );
    }

    let total_steps = params.workflow.steps.len();
    let mut vars: HashMap<String, String> = HashMap::new();
    let mut step_outcomes: Vec<WorkflowStepOutcome> = Vec::with_capacity(total_steps);
    let mut flat_steps: Vec<StepOutcome> = Vec::new();
    let mut completed_steps = 0usize;
    let mut failed_steps = 0usize;
    let mut final_status = if default_mode == ExecutionMode::Preview {
        "preview"
    } else {
        "ok"
    }
    .to_string();
    let mut final_reason: Option<String> = None;
    let mut last_selector: Option<TargetSelector> = None;

    for (idx, step) in params.workflow.steps.iter().enumerate() {
        if cancel.is_cancelled() {
            final_status = "aborted".to_string();
            final_reason = Some("workflow aborted by emergency stop".to_string());
            break;
        }

        let step_t0 = Instant::now();
        let step_id = step
            .id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("step_{}", idx + 1));
        let step_mode = step.mode.unwrap_or(default_mode);
        if (default_mode == ExecutionMode::Background && step_mode == ExecutionMode::Drive)
            || (default_mode == ExecutionMode::Preview && step_mode != ExecutionMode::Preview)
            || (step.allow_risky == Some(true) && !default_allow_risky)
        {
            final_status = "approval_required".into();
            final_reason = Some("workflow step exceeds parent authorization".into());
            failed_steps += 1;
            break;
        }
        let step_allow_risky = step.allow_risky.unwrap_or(default_allow_risky);
        // A background child of a drive workflow executes its plan inline.
        // It needs its own foreground identity rather than the drive watch.
        let child_focus;
        let focus = if step_mode == ExecutionMode::Background && default_mode != step_mode {
            child_focus = super::focus::FocusWatch::for_input(&engine.driver, step_mode).await?;
            &child_focus
        } else {
            &focus
        };
        if focus.preserved(&*engine.driver).await == Some(false) {
            final_status = "yielded_to_human".into();
            final_reason = Some(focus.reason().into());
            break;
        }
        let step_app = substitute_vars(&step.app, &vars);
        let step_window = sub_opt(&step.window, &vars);
        let selector = TargetSelector {
            app: if step_app.trim().is_empty() {
                None
            } else {
                Some(step_app.clone())
            },
            pid: step.pid,
            window: step_window,
            window_id: step.window_id,
            ..TargetSelector::default()
        };
        if selector.app.is_some()
            || selector.pid.is_some()
            || selector.window_id.is_some()
            || selector.window.is_some()
        {
            last_selector = Some(selector.clone());
        }

        if step_mode != ExecutionMode::Background {
            engine.emit_overlay_hud_status(
                Some(&run_id),
                if step_mode == ExecutionMode::Preview {
                    "preview"
                } else {
                    "running"
                },
                &format!("[{}/{}] {} · {}", idx + 1, total_steps, step_app, step.op),
                total_t0.elapsed().as_millis() as u64,
                Some("workflow"),
            );
        }

        let op_lower = step.op.trim().to_ascii_lowercase();
        let mut step_status = "ok".to_string();
        let mut step_detail: Option<String> = None;
        let mut step_output = json!({});
        let mut extract_ctx: Option<StepExtractionContext> = None;

        match op_lower.as_str() {
            "observe" => {
                let obs_params = ObserveParams {
                    selector: selector.clone(),
                    session: Some(norm_session.clone()),
                    query: sub_opt(&step.query, &vars),
                    since: sub_opt(&step.since, &vars),
                    include_menus: step.include_menus.unwrap_or(false),
                    table: step.table.unwrap_or(true),
                    vision: step.vision.unwrap_or(false),
                    som: step.som.unwrap_or(false),
                    ocr: step.ocr.unwrap_or(false),
                    ..ObserveParams::default()
                };
                match engine.observe_with_snapshot(obs_params).await {
                    Ok((res, snap)) => {
                        step_output = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                        extract_ctx = Some(StepExtractionContext {
                            frame: res.frame.clone(),
                            compact_text: res.compact_text.clone(),
                            tables: res.tables.clone(),
                            snapshot: Some(snap),
                        });
                    }
                    Err(err) => {
                        step_status = "error".to_string();
                        step_detail = Some(err.to_string());
                    }
                }
            }
            "apply" => {
                let apply_params = ApplyParams {
                    selector: selector.clone(),
                    session: Some(norm_session.clone()),
                    mode: Some(step_mode),
                    allow_risky: step_allow_risky,
                    include_menus: step.include_menus.unwrap_or(false),
                    observe_after: Some(false),
                    ..ApplyParams::default()
                };
                let mut apply_params = apply_params;
                apply_params.spec = ApplySpec {
                    path: sub_vec(&step.path, &vars),
                    menu: sub_vec(&step.menu, &vars),
                    enable: sub_vec(&step.enable, &vars),
                    disable: sub_vec(&step.disable, &vars),
                    fields: sub_pairs(&step.fields, &vars),
                    submit: sub_opt(&step.submit, &vars),
                    items: sub_items(&step.items, &vars),
                    actions: Vec::new(),
                    replacements: sub_pairs(&step.replacements, &vars),
                    until: sub_opt(&step.until, &vars),
                    parse_tables: step.table.unwrap_or(false),
                };
                match engine
                    .apply_nested(apply_params, &run_id, cancel.clone())
                    .await
                {
                    Ok((res, snap)) => {
                        step_status = res.status.clone();
                        step_detail = res.reason.clone();
                        step_output = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                        extract_ctx = Some(StepExtractionContext {
                            frame: res.frame.clone(),
                            compact_text: snap.compact_text.clone(),
                            tables: if !res.tables.is_empty() {
                                res.tables.clone()
                            } else {
                                snap.tables.clone()
                            },
                            snapshot: Some(snap),
                        });
                    }
                    Err(err) => {
                        step_status = "error".to_string();
                        step_detail = Some(err.to_string());
                    }
                }
            }
            "launch" => {
                if step_app.trim().is_empty() {
                    step_status = "error".to_string();
                    step_detail = Some("`launch` step requires non-empty `app`".to_string());
                } else {
                    match engine
                        .launch_nested(
                            LaunchParams {
                                app: step_app.clone(),
                                url: sub_opt(&step.url, &vars),
                                session: Some(norm_session.clone()),
                                new_window: step.new_window,
                                mode: Some(step_mode),
                                via_dock: step.via_dock,
                                observe_after: Some(false),
                                ..LaunchParams::default()
                            },
                            &run_id,
                            cancel.clone(),
                        )
                        .await
                    {
                        Ok(res) => {
                            last_selector = Some(TargetSelector {
                                app: Some(res.resolved_name.clone()),
                                pid: res.pid,
                                window_id: res.window_id,
                                ..TargetSelector::default()
                            });
                            step_status = res.status.clone();
                            step_detail = res.detail.clone();
                            step_output = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                            extract_ctx = Some(StepExtractionContext {
                                frame: String::new(),
                                compact_text: res.detail.unwrap_or_default(),
                                tables: Vec::new(),
                                snapshot: None,
                            });
                        }
                        Err(err) => {
                            step_status = "error".to_string();
                            step_detail = Some(err.to_string());
                        }
                    }
                }
            }
            "act" => {
                let plan_lines = sub_vec(&step.plan, &vars);
                if plan_lines.is_empty() {
                    step_status = "error".to_string();
                    step_detail =
                        Some("`act` step requires non-empty `plan` DSL lines".to_string());
                } else {
                    let obs_opts = ObserveOptions {
                        max_nodes: cfg_snapshot.default_max_nodes,
                        max_depth: 18,
                        include_menus: step.include_menus.unwrap_or(false),
                        query: None,
                    };
                    match engine
                        .driver
                        .observe_tree(&selector, obs_opts.clone())
                        .await
                    {
                        Ok(raw) => {
                            let mut snap = Snapshot::from_raw(&raw, None);
                            let _win_lock = if step_mode == ExecutionMode::Background
                                && snap.window.window_id > 0
                            {
                                Some(
                                    engine
                                        .lanes
                                        .acquire_window_lock(snap.app.pid, snap.window.window_id)
                                        .await,
                                )
                            } else {
                                None
                            };
                            let selector = TargetSelector {
                                pid: Some(snap.app.pid),
                                window_id: Some(snap.window.window_id),
                                ..selector.clone()
                            };
                            if _win_lock.is_some() {
                                snap = engine.recheck_locked(&selector, &obs_opts, &snap).await?;
                            }
                            let receipt = sub_opt(&step.until, &vars);
                            let old_receipt =
                                receipt.as_deref().is_some_and(|r| snap.contains_text(r));
                            if step_mode != ExecutionMode::Background {
                                engine.emit_overlay_window_frame(
                                    &snap.app.name,
                                    &snap.window.title,
                                    snap.window.window_id,
                                    snap.window.bounds,
                                    step_mode.as_str(),
                                );
                            }
                            let mut takeover = HumanTakeoverGuard::new();
                            let mut act_steps = Vec::new();
                            for (ci, line) in plan_lines.iter().enumerate() {
                                if focus.preserved(&*engine.driver).await == Some(false) {
                                    step_status = "yielded_to_human".into();
                                    break;
                                }
                                if cancel.is_cancelled() {
                                    step_status = "aborted".to_string();
                                    step_detail =
                                        Some("workflow aborted by emergency stop".to_string());
                                    break;
                                }
                                if let Some(msg) = takeover
                                    .check_or_prime_for_mode(
                                        step_mode,
                                        &*engine.driver,
                                        &cfg_snapshot.safety,
                                    )
                                    .await
                                {
                                    step_status = "yielded_to_human".to_string();
                                    step_detail = Some(msg);
                                    break;
                                }
                                match parse_dsl_line(line) {
                                    Ok(cmd) => {
                                        let outcome = engine
                                            .execute_single_command_in_run_for_session(
                                                &norm_session,
                                                ci,
                                                &cmd,
                                                &snap,
                                                step_mode,
                                                &cfg_snapshot.safety,
                                                step_allow_risky,
                                                &mut takeover,
                                                &run_id,
                                                &cancel,
                                                None,
                                                None,
                                            )
                                            .await;
                                        let failed =
                                            !matches!(outcome.status.as_str(), "ok" | "preview");
                                        let st = outcome.status.clone();
                                        let dt = outcome.detail.clone();
                                        act_steps.push(outcome);
                                        if failed {
                                            step_status = st;
                                            step_detail = dt;
                                            break;
                                        }
                                        if step_mode != ExecutionMode::Preview && cmd.mutates_ui() {
                                            engine
                                                .invalidate_ocr_cache_for_window(
                                                    snap.window.window_id,
                                                )
                                                .await;
                                            if let Ok(rn) = engine
                                                .driver
                                                .observe_tree(&selector, obs_opts.clone())
                                                .await
                                            {
                                                if rn.app.pid != snap.app.pid
                                                    || rn.window.window_id != snap.window.window_id
                                                {
                                                    step_status = "target-changed".into();
                                                    break;
                                                }
                                                snap = Snapshot::from_raw(&rn, None);
                                            } else {
                                                step_status = "observation-failed".into();
                                                break;
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        step_status = "error".to_string();
                                        step_detail = Some(format!("invalid DSL `{line}`: {e}"));
                                        break;
                                    }
                                }
                            }
                            if step_mode != ExecutionMode::Preview
                                && step_status == "ok"
                                && receipt
                                    .as_deref()
                                    .is_some_and(|r| old_receipt || !snap.contains_text(r))
                            {
                                step_status = "unverified".into();
                            }
                            if step_status == "ok" && step_mode == ExecutionMode::Preview {
                                step_status = "preview".to_string();
                            }
                            step_output = json!({
                                "status": step_status,
                                "mode": step_mode,
                                "frame": snap.frame,
                                "steps": act_steps
                            });
                            extract_ctx = Some(StepExtractionContext {
                                frame: snap.frame.clone(),
                                compact_text: snap.compact_text.clone(),
                                tables: snap.tables.clone(),
                                snapshot: Some(snap),
                            });
                        }
                        Err(err) => {
                            step_status = "error".to_string();
                            step_detail = Some(err.to_string());
                        }
                    }
                }
            }
            "task" => {
                let goal = sub_opt(&step.goal, &vars).unwrap_or_default();
                if goal.trim().is_empty() {
                    step_status = "error".to_string();
                    step_detail = Some("`task` step requires non-empty `goal`".to_string());
                } else {
                    let task_params = TaskParams {
                        selector: selector.clone(),
                        goal,
                        session: Some(norm_session.clone()),
                        until: sub_opt(&step.until, &vars),
                        mode: Some(step_mode),
                        allow_risky: step_allow_risky,
                        include_menus: step.include_menus.unwrap_or(false),
                        ..TaskParams::default()
                    };
                    match engine
                        .run_task_nested(task_params, &run_id, cancel.clone())
                        .await
                    {
                        Ok((res, snap)) => {
                            step_status = res.status.clone();
                            step_detail = res.reason.clone().or_else(|| res.summary.clone());
                            step_output = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                            extract_ctx = Some(StepExtractionContext {
                                frame: res.frame.clone(),
                                compact_text: snap.compact_text.clone(),
                                tables: snap.tables.clone(),
                                snapshot: Some(snap),
                            });
                        }
                        Err(err) => {
                            step_status = "error".to_string();
                            step_detail = Some(err.to_string());
                        }
                    }
                }
            }
            "watch" => {
                let watch_params = WatchParams {
                    selector: selector.clone(),
                    session: Some(norm_session.clone()),
                    timeout_ms: step.timeout_ms,
                    expect: sub_opt(&step.expect, &vars).or_else(|| sub_opt(&step.until, &vars)),
                };
                let requires_match = watch_params.expect.is_some();
                match engine.watch(watch_params).await {
                    Ok(res) if requires_match && !res.matched_expect => {
                        step_status = "unverified".into();
                        step_detail = Some("expected change was not observed".into());
                    }
                    Ok(res) => {
                        step_output = serde_json::to_value(&res).unwrap_or_else(|_| json!({}));
                        let raw_after = engine
                            .driver
                            .observe_tree(&selector, ObserveOptions::default())
                            .await
                            .ok();
                        let snap_after = raw_after.as_ref().map(|r| Snapshot::from_raw(r, None));
                        let compact = snap_after
                            .as_ref()
                            .map(|s| s.compact_text.clone())
                            .unwrap_or_default();
                        let tables = snap_after
                            .as_ref()
                            .map(|s| s.tables.clone())
                            .unwrap_or_default();
                        extract_ctx = Some(StepExtractionContext {
                            frame: res.next_frame.clone(),
                            compact_text: compact,
                            tables,
                            snapshot: snap_after,
                        });
                    }
                    Err(err) => {
                        step_status = "error".to_string();
                        step_detail = Some(err.to_string());
                    }
                }
            }
            other => {
                step_status = "error".to_string();
                step_detail = Some(format!("unsupported workflow step op `{other}`"));
            }
        }

        let mut extracted_this_step = HashMap::new();
        let step_succeeded = matches!(step_status.as_str(), "ok" | "preview");
        if step_succeeded
            && !step.extract.is_empty()
            && let Some(ref ctx) = extract_ctx
        {
            match run_extractions(&step.extract, ctx) {
                Ok(found) => {
                    for (k, v) in &found {
                        vars.insert(k.clone(), v.clone());
                    }
                    extracted_this_step = found;
                }
                Err(err) => {
                    step_status = "extract-error".to_string();
                    step_detail = Some(err);
                }
            }
        }

        let mut assertion_passed = None;
        if matches!(step_status.as_str(), "ok" | "preview")
            && let Some(ref assertion) = step.assert
        {
            let text_for_assert = extract_ctx
                .as_ref()
                .map(|c| c.compact_text.as_str())
                .unwrap_or("");
            match evaluate_assertion(assertion, text_for_assert, &vars) {
                Ok(()) => {
                    assertion_passed = Some(true);
                }
                Err(err) => {
                    assertion_passed = Some(false);
                    step_status = "assertion-failed".to_string();
                    step_detail = Some(err);
                }
            }
        }

        let elapsed_ms = step_t0.elapsed().as_millis() as u64;
        let is_ok = matches!(step_status.as_str(), "ok" | "preview");
        if is_ok {
            completed_steps += 1;
            if step_status == "ok" && final_status == "preview" {
                final_status = "ok".to_string();
            }
        } else {
            failed_steps += 1;
        }

        let flat = StepOutcome {
            index: idx,
            verb: format!("workflow:{}", step.op),
            target: format!("{step_app}#{step_id}"),
            status: step_status.clone(),
            detail: step_detail.clone(),
            elapsed_ms,
            route: None,
            background_unavailable: (step_status == "background_unavailable").then_some(true),
            hint: (step_status == "background_unavailable")
                .then(|| step_detail.clone())
                .flatten(),
        };
        engine.emit_step_public(&run_id, &flat);
        flat_steps.push(flat);

        let frame = extract_ctx.map(|c| c.frame);
        step_outcomes.push(WorkflowStepOutcome {
            id: step_id,
            index: idx,
            app: step_app,
            op: step.op.clone(),
            status: step_status.clone(),
            elapsed_ms,
            frame,
            extracted: extracted_this_step,
            assertion_passed,
            detail: step_detail.clone(),
            output: step_output,
        });

        if !is_ok
            && (params.workflow.stop_on_error
                || matches!(
                    step_status.as_str(),
                    "unknown"
                        | "observation-failed"
                        | "target-changed"
                        | "unverified"
                        | "yielded_to_human"
                        | "sent-unverified"
                        | "approval_required"
                        | "background_unavailable"
                        | "aborted"
                ))
        {
            final_status = step_status;
            final_reason = step_detail;
            break;
        }
    }

    if failed_steps > 0 && matches!(final_status.as_str(), "ok" | "preview") {
        final_status = "partial-error".to_string();
        final_reason = Some(format!(
            "{failed_steps} of {total_steps} workflow step(s) failed"
        ));
    }

    let want_observe_after = should_observe_after(default_mode, params.observe_after);
    let mut final_window = None;
    let mut after_observation = None;
    if want_observe_after
        && matches!(final_status.as_str(), "ok" | "preview")
        && let Some(ref sel) = last_selector
        && let Some((summary, live_win, _)) = engine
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
        final_window = Some(live_win);
        after_observation = Some(summary);
    }

    let focus_preserved = focus.preserved(&*engine.driver).await;
    if focus_preserved == Some(false) && final_status == "ok" {
        final_status = "yielded_to_human".into();
        final_reason = Some(focus.reason().into());
    }

    let bg_unavail = (final_status == "background_unavailable").then_some(true);
    let top_hint = if bg_unavail == Some(true) {
        final_reason.clone()
    } else {
        None
    };
    let route = Some(match default_mode {
        ExecutionMode::Preview => "preview".to_string(),
        ExecutionMode::Background => "background_ax".to_string(),
        ExecutionMode::Drive => "foreground_hid".to_string(),
    });

    let total_ms = total_t0.elapsed().as_millis() as u64;
    let telemetry = RunTelemetry {
        observe_ms: 0,
        first_token_ms: None,
        first_input_ms: step_outcomes.first().map(|s| s.elapsed_ms),
        dispatch_ms: total_ms,
        total_ms,
        steps_dispatched: completed_steps,
        reads: step_outcomes.len(),
        planner_rounds: 0,
        vision_upgrades: 0,
        local_fast_path: true,
        ..Default::default()
    };

    let record = RunRecord {
        run_id: run_id.clone(),
        op: "workflow".to_string(),
        mode: default_mode,
        goal: wf_goal,
        app: params.workflow.steps.first().map(|s| s.app.clone()),
        status: final_status.clone(),
        reason: final_reason.clone(),
        started_at_ms,
        finished_at_ms: now_ms(),
        telemetry,
        steps: flat_steps,
    };
    engine.finish_active_run_public(record).await;
    if default_mode != ExecutionMode::Background {
        engine.emit_overlay_hud_status(
            Some(&run_id),
            if matches!(final_status.as_str(), "ok" | "preview") {
                "done"
            } else if final_status == "aborted" {
                "stopped"
            } else {
                "error"
            },
            final_reason.as_deref().unwrap_or(&final_status),
            total_ms,
            Some("workflow"),
        );
        engine.emit_overlay_clear("workflow_finished");
    }

    Ok(WorkflowResult {
        run_id,
        session: Some(norm_session),
        name: wf_name,
        status: final_status,
        mode: default_mode,
        total_steps,
        completed_steps,
        failed_steps,
        vars,
        steps: step_outcomes,
        total_ms,
        window: final_window,
        after_observation,
        focus_preserved,
        route,
        background_unavailable: bg_unavail,
        hint: top_hint,
        reason: final_reason,
    })
}
