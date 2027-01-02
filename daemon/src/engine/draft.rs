//! A bounded, local-only skill. Host inputs never contain executable steps.
//! All UI actions are one-shot, exact AX navigation on a bound window.
use super::{
    dsl::DslCommand,
    executor::{SkyGlideEngine, now_ms},
    focus::FocusWatch,
    journal::{Journal, active, digest, ioerr},
    page::{self, Check},
    safety::{SafetyDecision, evaluate_command_safety},
    session::ActiveLaneSummary,
};
use crate::{
    config::ExecutionMode::Background,
    platform::{AxNode, ObserveOptions, RawAxTree, TargetSelector},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

const APP: &str = "Google Chrome";
const SKILL: &str = "douyin.prepare_reply_draft";
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    position: Option<usize>,
    order: Option<String>,
    include_pinned: Option<bool>,
    author: Option<String>,
    comment_hint: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    request_id: String,
    #[serde(default)]
    goal: String,
    skill: Option<String>,
    mode: Option<String>,
    app: Option<String>,
    #[serde(rename = "windowId")]
    window: Option<u32>,
    #[serde(default)]
    params: Params,
}
struct Intent {
    position: usize,
    pinned: bool,
    author: String,
    hint: String,
    window: u32,
}
impl Request {
    fn parse(self) -> Check<Intent> {
        if self.mode.as_deref().unwrap_or("background") != "background"
            || self.app.as_deref().unwrap_or(APP) != APP
            || self.skill.as_deref().unwrap_or(SKILL) != SKILL
            || self.params.order.as_deref().unwrap_or("visual") != "visual"
        {
            return Err("unsupported_scope");
        }
        let mut p = self.params;
        // Never reinterpret a lossy structured call as language-only. A host
        // must explicitly choose the goal-only form by omitting the skill.
        if self.skill.is_some()
            && (p.position.is_none() || p.author.is_none() || p.comment_hint.is_none())
        {
            return Err("missing_skill_parameters");
        }
        if !self.goal.is_empty() {
            static GOAL: OnceLock<regex::Regex> = OnceLock::new();
            let grammar=GOAL.get_or_init(||{
                regex::Regex::new(concat!(
                    r"^(跳过置顶[，,]?)?(?:在|打开)?我的第([一二三四五六七八九1-9])",
                    r"(?:个|条)(?:作品|视频)(?:中|里|，|,)?找到([^，,。]{1,32}?)",
                    r"(?:询问|问|关于)([^，,。]{1,64}?)的(?:留言|评论)[，,]?",
                    r"(?:准备|生成|写)(?:一份)?回复草稿(?:[，,]?(?:不发送|不要发送|未发送))?[。！]?$"
                )).expect("fixed draft grammar")
            });
            let c = grammar.captures(self.goal.trim()).ok_or("clarify_goal")?;
            let pos = "一二三四五六七八九"
                .chars()
                .position(|x| c[2].starts_with(x))
                .map(|i| i + 1)
                .or_else(|| c[2].parse().ok())
                .ok_or("bad_position")?;
            let pin = c.get(1).is_none();
            if p.position.is_some_and(|n| n != pos)
                || p.include_pinned.is_some_and(|b| b != pin)
                || p.author.as_deref().is_some_and(|a| a != &c[3])
                || p.comment_hint.as_deref().is_some_and(|h| h != &c[4])
            {
                return Err("goal_conflict");
            }
            p.position = Some(pos);
            p.include_pinned = Some(pin);
            p.author = Some(c[3].into());
            p.comment_hint = Some(c[4].into());
        } else if self.skill.is_none() {
            return Err("skill_missing");
        }
        let clean = |v: Option<String>| {
            v.filter(|s| !s.trim().is_empty() && s.len() <= 192 && !s.chars().any(char::is_control))
                .ok_or("missing_filter")
        };
        Ok(Intent {
            position: p
                .position
                .filter(|i| (1..=40).contains(i))
                .ok_or("bad_position")?,
            pinned: p.include_pinned.unwrap_or(true),
            author: clean(p.author)?,
            hint: clean(p.comment_hint)?,
            window: self.window.filter(|id| *id > 0).ok_or("window_required")?,
        })
    }
}
fn view(mut r: Value) -> Value {
    r["mode"] = json!("background");
    for k in ["request_hash", "owner_hash", "title_hash", "filter_hash"] {
        r.as_object_mut().unwrap().remove(k);
    }
    if r["status"] != "verified" {
        r["summary"] = json!(match r["status"].as_str() {
            Some("unknown") => "操作结果未确认，请人工核对，未发送。",
            Some("cancelled") => "已停止后续操作，未发送。",
            Some("needs_input" | "rejected") => "尚未确认目标，请核对条件，未发送。",
            _ => "正在核对目标，未发送。",
        });
    }
    r
}
pub(crate) fn request_key(owner: &str, request_id: &str) -> String {
    digest(&format!("{owner}\0{request_id}"))
}
fn task_id(args: &Value) -> Result<&str, String> {
    args["task_id"]
        .as_str()
        .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("invalid_task_id".into())
}
pub(crate) async fn dispatch(
    engine: Arc<SkyGlideEngine>,
    owner: &str,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    let j = Journal::authorize(owner).map_err(ioerr)?;
    // JSON Schema is advisory for Shell callers. Enforce it before any reads,
    // cancellation or continuation, including the outer continuation envelope.
    let keys: &[&str] = match name {
        "skyglide_task" => &[],
        "skyglide_status" => &["task_id"],
        "skyglide_observe" => &["windowId"],
        "skyglide_cancel" => &["task_id", "version"],
        "skyglide_continue" => &["task_id", "version", "request", "comment_ref"],
        _ => return Err("unsupported_tool".into()),
    };
    if !keys.is_empty()
        && !args
            .as_object()
            .is_some_and(|obj| obj.keys().all(|k| keys.contains(&k.as_str())))
    {
        return Err("unsupported_scope".into());
    }
    if name == "skyglide_status" {
        return j.read(task_id(&args)?).map(view);
    }
    if name == "skyglide_cancel" {
        let id = task_id(&args)?;
        return j.transaction(id, |r| {
            if r["version"] != args["version"] || !r["version"].is_u64() {
                return Err("stale_version".into());
            }
            if !active(r) && r["status"] != "needs_input" {
                return Err("terminal_task".into());
            }
            if active(r) && j.lease(id).map_err(ioerr)?.is_some() {
                return Err("unknown_outcome".into());
            }
            r["status"] = json!("cancelled");
            r["version"] = json!(r["version"].as_u64().unwrap() + 1);
            Ok(view(r.clone()))
        });
    }
    if name == "skyglide_observe" {
        let window = args["windowId"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or("window_required")?;
        let sel = bind(&engine, window).await?;
        let raw = read(&engine, &sel).await?;
        let grid = page::grid(&raw, &[])?;
        return Ok(
            json!({"mode":"background","windowId":window,"frame":grid.frame,"ttl_ms":grid.ttl_ms,"candidates":grid.candidates.iter().take(12).collect::<Vec<_>>(),"more":grid.candidates.len()>12}),
        );
    }
    let continuing = name == "skyglide_continue";
    let body = if continuing {
        args["request"].clone()
    } else {
        args.clone()
    };
    let hash = digest(&body.to_string());
    let req: Request = serde_json::from_value(body).map_err(|_| "invalid_request")?;
    if req.request_id.trim().is_empty() || req.request_id.len() > 128 {
        return Err("invalid_request_id".into());
    }
    let id = request_key(owner, &req.request_id);
    let selected = if continuing {
        if task_id(&args)? != id {
            return Err("wrong_owner".into());
        }
        Some(
            args["comment_ref"]
                .as_str()
                .ok_or("missing_comment_ref")?
                .to_owned(),
        )
    } else {
        None
    };
    let mut lease = None;
    let r = j.transaction(&id, |r| {
        if !r.is_null() {
            if r["request_hash"] != hash {
                return Err("request_id_conflict".into());
            }
            if !continuing {
                return Ok(r.clone());
            }
            let listed = r["choices"]
                .as_array()
                .is_some_and(|v| v.contains(&args["comment_ref"]));
            if r["status"] != "needs_input"
                || r["reason"] != "ambiguous_comment"
                || r["version"] != args["version"]
                || !listed
            {
                return Err("invalid_continuation".into());
            }
        } else if continuing {
            return Err("task_not_found".into());
        }
        lease = Some(j.lease(&id).map_err(ioerr)?.ok_or("busy")?);
        if !continuing {
            *r = json!({
                "task_id":id, "request_hash":hash, "windowId":req.window, "version":0,
                "step":"bind", "attempts":0, "sent":false
            });
        }
        r["version"] = json!(r["version"].as_u64().ok_or("journal_corrupt")? + 1);
        r["status"] = json!("accepted");
        r["reason"] = Value::Null;
        Ok(r.clone())
    })?;
    let Some(lease) = lease else {
        return j.read(&id).map(view);
    };
    let job = Job {
        engine,
        j: j.clone(),
        id: id.clone(),
        state: r,
        cancel: CancellationToken::new(),
    };
    #[cfg(unix)]
    let activity = super::shared::Activity::begin();
    let mut worker = tokio::spawn(async move {
        #[cfg(unix)]
        let _activity = activity;
        let _lease = lease;
        job.run(req, selected).await
    });
    // Dropping the handle on transport loss detaches the job. It never resubmits.
    if let Ok(result) = timeout(Duration::from_millis(300), &mut worker).await {
        result.map_err(|_| "worker_interrupted")??;
    }
    j.read(&id).map(view)
}

async fn bind(engine: &SkyGlideEngine, window: u32) -> Check<TargetSelector> {
    if !engine.driver.permissions().await.accessibility_trusted {
        return Err("permission_denied");
    }
    let mut sel = TargetSelector {
        app: Some(APP.into()),
        bundle_id: Some("com.google.Chrome".into()),
        window_id: Some(window),
        ..Default::default()
    };
    let wins = engine
        .driver
        .list_windows(&sel)
        .await
        .map_err(|_| "window_missing")?;
    let [w] = wins.as_slice() else {
        return Err(if wins.is_empty() {
            "window_identity_unavailable"
        } else {
            "window_ambiguous"
        });
    };
    if w.app_name != APP || !w.is_on_screen || w.is_popup || w.window_id != window || w.pid <= 0 {
        return Err("wrong_window");
    }
    if w.is_focused {
        return Err("background_unavailable");
    }
    sel.pid = Some(w.pid);
    Ok(sel)
}
async fn read(engine: &SkyGlideEngine, sel: &TargetSelector) -> Check<RawAxTree> {
    let raw = engine
        .driver
        .observe_tree(
            sel,
            ObserveOptions {
                max_nodes: 160,
                max_depth: 36,
                query: None,
                include_menus: false,
            },
        )
        .await
        .map_err(|_| "read_failed")?;
    if Some(raw.app.pid) != sel.pid
        || raw.window.pid != raw.app.pid
        || Some(raw.window.window_id) != sel.window_id
        || raw.app.name != APP
        || raw.app.bundle_id.as_deref() != Some("com.google.Chrome")
        || raw.window.is_popup
        || !raw.window.is_on_screen
    {
        return Err("wrong_window");
    }
    if raw.window.is_focused {
        return Err("background_unavailable");
    }
    if raw.window.url.is_none() {
        return Err("url_missing");
    }
    Ok(raw)
}
struct Job {
    engine: Arc<SkyGlideEngine>,
    j: Journal,
    id: String,
    state: Value,
    cancel: CancellationToken,
}
impl Job {
    fn patch(&mut self, values: Value) -> Check<()> {
        if self.cancel.is_cancelled() {
            return Err("cancelled");
        }
        self.state = self
            .j
            .update(&self.id, self.state["version"].as_u64().unwrap(), |r| {
                for (k, v) in values.as_object().unwrap() {
                    r[k] = v.clone()
                }
            })
            .map_err(|_| "lease_lost")?;
        Ok(())
    }
    async fn run(mut self, req: Request, selected: Option<String>) -> Result<(), String> {
        let lanes = self.engine.lanes.clone();
        let session = format!("draft-{}", &self.id[..24]);
        lanes
            .register_lane(
                ActiveLaneSummary {
                    session,
                    run_id: self.id.clone(),
                    op: "draft".into(),
                    mode: Background,
                    app: Some(APP.into()),
                    pid: None,
                    window_id: req.window,
                    started_at_ms: now_ms(),
                    current_action: "verify".into(),
                },
                Some(self.cancel.clone()),
            )
            .await;
        let result = match req.parse() {
            Ok(intent) => timeout(Duration::from_secs(5), self.navigate(intent, selected))
                .await
                .unwrap_or(Err("timeout")),
            Err("window_required") => {
                let candidates = self
                    .engine
                    .driver
                    .list_windows(&TargetSelector {
                        app: Some(APP.into()),
                        ..Default::default()
                    })
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|w| w.app_name == APP && !w.is_popup && w.is_on_screen)
                    .map(|w| w.window_id)
                    .take(8)
                    .collect::<Vec<_>>();
                let _ = self.patch(json!({"window_candidates":candidates}));
                Err("window_required")
            }
            Err(e) => Err(e),
        };
        lanes.unregister_lane(&self.id).await;
        if let Err(reason) = result {
            let status = if self.cancel.is_cancelled() || reason == "cancelled" {
                "cancelled"
            } else if self.state["status"] == "verifying" {
                "unknown"
            } else if matches!(reason, "unsupported_scope" | "background_unavailable") {
                "rejected"
            } else {
                "needs_input"
            };
            let v = self.state["version"].as_u64().unwrap();
            if let Err(e) = self.j.update(&self.id, v, |r| {
                r["status"] = json!(status);
                r["reason"] = json!(reason);
                if reason == "background_unavailable" || reason == "focus_unconfirmed" {
                    r["backgroundUnavailable"] = json!(true);
                }
                if reason.starts_with("focus_") {
                    r["focusPreserved"] = json!(false)
                }
            }) && e != "stale_version"
            {
                return Err(e);
            }
        }
        Ok(())
    }
    async fn guard(&self, watch: &FocusWatch) -> Check<()> {
        if self.cancel.is_cancelled() || self.engine.shutdown_token().is_cancelled() {
            return Err("cancelled");
        }
        if !watch.bounded() || watch.preserved(&*self.engine.driver).await != Some(true) {
            return Err(watch.reason());
        }
        if !self.engine.driver.permissions().await.accessibility_trusted {
            return Err("permission_denied");
        }
        Ok(())
    }
    async fn press(
        &mut self,
        watch: &FocusWatch,
        raw: &RawAxTree,
        node: &AxNode,
        step: &str,
        mut intent: Value,
    ) -> Check<()> {
        self.guard(watch).await?;
        let command = DslCommand::Invoke {
            target: node.effective_text(),
        };
        let action = if step == "restore_top" {
            "AXScrollToVisible"
        } else {
            "AXPress"
        };
        if node.is_secure()
            || !node.enabled
            || !node.actions.iter().any(|a| a == action)
            || !matches!(
                evaluate_command_safety(
                    &command,
                    None,
                    Background,
                    &self.engine.config.read().await.safety,
                    false
                ),
                SafetyDecision::Allow
            )
        {
            return Err("unsafe_target");
        }
        // Commit the revalidated identity and navigation intent together. No
        // native action is allowed until the durable CAS and live guards pass.
        intent["step"] = json!(step);
        intent["status"] = json!("verifying");
        intent["attempts"] = json!(self.state["attempts"].as_u64().unwrap() + 1);
        self.patch(intent)?;
        self.guard(watch).await?;
        if self.j.read(&self.id).map_err(|_| "journal_unavailable")?["version"]
            != self.state["version"]
        {
            return Err("cancelled");
        }
        self.engine
            .driver
            .press_navigation(&raw.window, node)
            .await
            .map_err(|_| "navigation_unknown")?;
        self.guard(watch).await
    }
    async fn navigate(&mut self, i: Intent, selected: Option<String>) -> Check<()> {
        let engine = self.engine.clone();
        let sel = bind(&engine, i.window).await?;
        if self.state["pid"]
            .as_i64()
            .is_some_and(|p| p != sel.pid.unwrap() as i64)
        {
            return Err("process_changed");
        }
        let watch = FocusWatch::start(&engine.driver, Background).await;
        if watch.owns_target(sel.pid.unwrap(), i.window) {
            return Err("background_unavailable");
        }
        let _window = engine
            .lanes
            .acquire_window_lock(sel.pid.unwrap(), i.window)
            .await;
        let _os_window =
            super::journal::window_lease(sel.pid.unwrap(), i.window).map_err(|_| "window_busy")?;
        self.guard(&watch).await?;
        self.patch(json!({"pid":sel.pid,"status":"running","step":"verify_origin"}))?;
        if selected.is_none() {
            let mut raw = read(&engine, &sel).await?;
            if let Some((account, tab)) = page::top_anchor(&raw)? {
                let fresh = read(&engine, &sel).await?;
                let (current, next) = page::top_anchor(&fresh)?.ok_or("origin_changed")?;
                if account != current || tab.path != next.path || tab.bounds != next.bounds {
                    return Err("origin_changed");
                }
                self.press(&watch, &fresh, next, "restore_top", json!({}))
                    .await?;
                sleep(Duration::from_millis(85)).await;
                raw = read(&engine, &sel).await?;
                if page::home_account(&raw)? != account || page::top_anchor(&raw)?.is_some() {
                    return Err("top_unconfirmed");
                }
                self.patch(json!({"status":"running","step":"verify_origin"}))?;
            }
            let ocr = if !i.pinned {
                if !engine.driver.permissions().await.screen_recording_granted {
                    return Err("pin_evidence_missing");
                }
                engine
                    .driver
                    .ocr_window(&raw.window)
                    .await
                    .map_err(|_| "ocr_unavailable")?
            } else {
                vec![]
            };
            let first = page::grid(&raw, &ocr)?;
            let original = page::select(&raw, &first, i.position, i.pinned)?;
            let work = &original.work_ref;
            let title = original.node.effective_text();
            let fresh = read(&engine, &sel).await?;
            let next = page::grid(&fresh, &[])?;
            if next.account != first.account {
                return Err("account_changed");
            }
            let bound = next.rebind(original)?;
            if !i.pinned && bound.pinned {
                return Err("pin_changed");
            }
            let intent = json!({
                "work_ref":work, "owner_hash":first.account, "title_hash":digest(&title),
                "position":i.position, "include_pinned":i.pinned,
                "candidates":first.candidates.iter().take(40).map(|c|&c.work_ref).collect::<Vec<_>>()
            });
            self.press(&watch, &fresh, &bound.node, "open_work", intent)
                .await?;
        }
        let owner = self.state["owner_hash"].as_str().unwrap().to_owned();
        let title_hash = self.state["title_hash"].as_str().unwrap().to_owned();
        let work = self.state["work_ref"].as_str().unwrap().to_owned();
        let mut opened = false;
        let mut prior = None;
        for _ in 0..3 {
            let mut current = None;
            for delay in [15, 60, 145] {
                sleep(Duration::from_millis(delay)).await;
                self.guard(&watch).await?;
                let raw = read(&engine, &sel).await?;
                match page::detail(&raw, &owner, &work, &title_hash) {
                    Ok(area) => {
                        if opened && !matches!(page::panel(area), Ok(Ok(_))) {
                            continue;
                        }
                        current = Some(raw);
                        break;
                    }
                    Err("wrong_detail" | "heading_unconfirmed")
                        if !opened && selected.is_none() =>
                    {
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            let raw = current.ok_or("no_progress")?;
            let area = page::detail(&raw, &owner, &work, &title_hash)?;
            match page::panel(area)? {
                Err(button) if !opened && selected.is_none() => {
                    let again = read(&engine, &sel).await?;
                    let area = page::detail(&again, &owner, &work, &title_hash)?;
                    let next = page::panel(area)?.err().ok_or("panel_changed")?;
                    if next.path != button.path || next.bounds != button.bounds {
                        return Err("entry_changed");
                    }
                    self.press(&watch, &again, next, "open_comments", json!({}))
                        .await?;
                    opened = true;
                }
                Err(_) => return Err("panel_closed"),
                Ok(list) => {
                    let (count, refs) = page::comments(list, &i.author, &i.hint)?;
                    if prior.is_none() {
                        prior = Some((count, refs));
                        continue;
                    }
                    if prior.as_ref() != Some(&(count, refs.clone())) {
                        return Err("comments_changed");
                    }
                    // No side effect between matching and drafting. Store scope
                    // in the same version as the outcome, including safe stops.
                    let choice = match (selected.as_deref(), refs.as_slice()) {
                        (Some(id), _) if refs.iter().any(|r| r == id) => Ok(id),
                        (Some(_), _) => Err("choice_expired"),
                        (_, []) => Err("not_in_visible_scope"),
                        (_, [only]) => Ok(only.as_str()),
                        _ => Err("ambiguous_comment"),
                    };
                    let comment = match choice {
                        Ok(id) => id,
                        Err(reason) => {
                            let choices = refs.iter().take(8).collect::<Vec<_>>();
                            return self.patch(json!({
                                "step":"match_comment", "status":"needs_input", "reason":reason,
                                "visible_main_comments":count, "scope":"visible_main_comments_only",
                                "choices":choices
                            }));
                        }
                    };
                    self.guard(&watch).await?;
                    let draft = match i.hint.as_str() {
                        "价格" => "你好，请问你想了解哪个版本的价格？",
                        "时间" => "你好，请问你想了解哪一天的具体时间？",
                        "地址" => "你好，请问你想了解哪个城市的地址？",
                        _ => "你好，谢谢你的留言！方便再补充一下具体需求吗？",
                    };
                    return self.patch(json!({"status":"verified","step":"draft","completed_scope":"draft_only","comment_ref":comment,
                        "visible_main_comments":count, "scope":"visible_main_comments_only",
                        "draft":draft,"choices":[],"focusPreserved":true,"summary":"已核对作品和可见留言，草稿已生成，未发送。",
                        "evidence":["work_identity_matched","comment_unique","draft_linked"]}));
                }
            }
        }
        Err("no_progress")
    }
}
