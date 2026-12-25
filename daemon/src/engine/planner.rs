use crate::config::{PlannerConfig, PlannerProvider, WarmSessionState};
use crate::engine::accounts::ResolvedPlannerBackend;
use crate::engine::dsl::{DslCommand, DslError, parse_dsl_line};
use base64::Engine as _;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, RwLock, mpsc, watch};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum PlannerError {
    #[error("planner API key not configured")]
    MissingApiKey,
    #[error("planner CLI `{0}` is not installed or not authenticated")]
    CliUnavailable(String),
    #[error("planner HTTP error ({status}): {body}")]
    HttpStatus { status: u16, body: String },
    #[error("planner transport error: {0}")]
    Transport(String),
    #[error("planner cancelled")]
    Cancelled,
}

#[derive(Debug, Clone)]
pub enum PlannerStreamEvent {
    Ready {
        queued: u64,
        startup: u64,
    },
    FirstToken {
        elapsed_ms: u64,
    },
    Command {
        raw_line: String,
        command: DslCommand,
        received_ms: u64,
    },
    ParseWarning {
        raw_line: String,
        error: String,
    },
    StreamFinished {
        total_ms: u64,
    },
    Error(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerRequestContext {
    pub goal: String,
    pub snapshot_text: String,
    pub round: usize,
    pub max_rounds: usize,
    pub history_summary: Vec<String>,
    pub screenshot_png: Option<Vec<u8>>,
    pub use_responses_api: bool,
    #[serde(default)]
    pub window_geometry_note: Option<String>,
    #[serde(default)]
    pub desktop_apps_context: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WarmSessionSnapshot {
    pub state: WarmSessionState,
    pub turns: usize,
    pub model: Option<String>,
    pub pid: Option<u32>,
    pub last_error: Option<String>,
}

pub const PLANNER_SYSTEM_PROMPT: &str = "\
You are SkyGlide, a low-latency macOS UI action planner.
NEVER invoke any tools. Output ONLY plain single-line SkyGlide DSL commands (one command per line). No prose, no markdown fences, no numbering.
Available verbs:
  fill \"<label|#id>\" \"<value>\"
  set \"<label|#id>\" \"<value>\"
  check \"<label|#id>\"
  uncheck \"<label|#id>\"
  find \"<query>\"
  menu \"<item1>\" \"<item2>\" ...
  invoke \"<label|#id>\"
  click <x:0..999> <y:0..999> [single|double|right]
  click #<markId> [single|double|right]
  move <x:0..999> <y:0..999>
  move \"<label|#id>\"
  hover \"<label|#id|#markId>\"
  open \"<appNameOrPath>\"
  launch \"<appNameOrPath>\"
  hold <x:0..999> <y:0..999> [ms]
  drag <x1> <y1> <x2> <y2>
  scroll [x y] <dx> <dy>
  type \"<text>\"
  paste \"<text>\"
  paste-json \"<json>\"
  key \"<chord>\"
  replace-lines \"<old>\" \"<new>\"
  focus [\"<label|#id>\"]
  wait [ms] [\"<expect>\"]
  expect \"<text>\"
  vision
  refresh
  done [\"<summary>\"]
Rules:
1. Prefer AX label/id commands (fill, check, uncheck, invoke, menu) over raw coordinates.
2. When opening/switching apps or resolving colloquial/fuzzy descriptions (e.g. a 3D engine, browser, chat app), check the `Available Dock / Running / Installed Apps` section and emit `launch \"<exactAppName>\"` followed by `done \"<summary>\"` using the exact app name from that list.
3. If a previous step failed with an error (e.g. app or element not found), self-correct using the exact error and refreshed apps/UI context instead of repeating the failing command.
4. End every burst with `refresh` (to re-observe updated UI), `vision` (if AX tree lacks visual canvas targets), or `done \"<summary>\"` when the goal is achieved.
5. Never interact with secure password fields.
6. For comments use a uniquely labelled comment editor and fill. Never use guessed coordinates, raw typing, or shortcuts. For a draft return only its text in done. Never report posting without a visible receipt.
7. NEVER call any tools or explain your reasoning; emit ONLY valid DSL lines immediately.";

const AGY_SETTINGS_DENY_TOOLS: &str = r#"{"toolPermission":"strict","permissions":{"deny":["*"]}}"#;

struct AgyWarmProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    model: String,
    binary_path: String,
    conversation_id: Option<String>,
    pid: Option<u32>,
    turns_used: usize,
    last_used_at: Instant,
    stderr_tail: Arc<Mutex<String>>,
}

impl AgyWarmProcess {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn terminate(&mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_millis(500), self.child.wait()).await;
    }
}

#[derive(Clone)]
pub struct AgyStreamSession {
    inner: Arc<Mutex<Option<AgyWarmProcess>>>,
    meta: Arc<RwLock<WarmSessionSnapshot>>,
    state_tx: watch::Sender<WarmSessionSnapshot>,
    shutdown_cancel: CancellationToken,
}

impl Default for AgyStreamSession {
    fn default() -> Self {
        Self::new()
    }
}

impl AgyStreamSession {
    pub fn new() -> Self {
        let initial = WarmSessionSnapshot::default();
        let (state_tx, _) = watch::channel(initial.clone());
        Self {
            inner: Arc::new(Mutex::new(None)),
            meta: Arc::new(RwLock::new(initial)),
            state_tx,
            shutdown_cancel: CancellationToken::new(),
        }
    }

    pub fn cancel_shutdown(&self) {
        self.shutdown_cancel.cancel();
    }

    pub async fn shutdown(&self) {
        self.shutdown_cancel.cancel();
        let mut guard = self.inner.lock().await;
        if let Some(mut proc) = guard.take() {
            proc.terminate().await;
        }
        self.update_meta(|m| {
            m.state = WarmSessionState::Disabled;
            m.turns = 0;
            m.pid = None;
            m.model = None;
            m.last_error = None;
        })
        .await;
    }

    pub fn subscribe_state(&self) -> watch::Receiver<WarmSessionSnapshot> {
        self.state_tx.subscribe()
    }

    pub async fn snapshot(&self) -> WarmSessionSnapshot {
        self.meta.read().await.clone()
    }

    async fn update_meta(&self, mutator: impl FnOnce(&mut WarmSessionSnapshot)) {
        let snap = {
            let mut m = self.meta.write().await;
            mutator(&mut m);
            m.clone()
        };
        let _ = self.state_tx.send(snap);
    }

    pub async fn mark_disabled(&self) {
        let mut guard = self.inner.lock().await;
        if let Some(mut proc) = guard.take() {
            proc.terminate().await;
        }
        self.update_meta(|m| {
            m.state = WarmSessionState::Disabled;
            m.turns = 0;
            m.pid = None;
            m.model = None;
            m.last_error = None;
        })
        .await;
    }

    pub async fn mark_cold(&self) {
        let mut guard = self.inner.lock().await;
        if let Some(mut proc) = guard.take() {
            proc.terminate().await;
        }
        self.update_meta(|m| {
            m.state = WarmSessionState::Cold;
            m.turns = 0;
            m.pid = None;
            m.last_error = None;
        })
        .await;
    }

    /// Spawns or recycles the persistent `agy` process in the background without blocking caller.
    pub fn prewarm_in_background(&self, binary_path: String, model: String, reset: bool) {
        if self.shutdown_cancel.is_cancelled() {
            return;
        }
        let session = self.clone();
        tokio::spawn(async move {
            let _ = session.prewarm_inner(binary_path, model, reset, true).await;
        });
    }

    /// Re-warms the persistent `agy` process after a turn failure while preserving `last_error`.
    pub fn prewarm_in_background_preserving_error(
        &self,
        binary_path: String,
        model: String,
        reset: bool,
    ) {
        if self.shutdown_cancel.is_cancelled() {
            return;
        }
        let session = self.clone();
        tokio::spawn(async move {
            let _ = session
                .prewarm_inner(binary_path, model, reset, false)
                .await;
        });
    }

    /// Ensures a warm persistent `agy` process is booted and initialized (`init` received).
    pub async fn prewarm(
        &self,
        binary_path: String,
        model: String,
        reset: bool,
    ) -> Result<WarmSessionSnapshot, PlannerError> {
        self.prewarm_inner(binary_path, model, reset, true).await
    }

    async fn prewarm_inner(
        &self,
        binary_path: String,
        model: String,
        reset: bool,
        clear_error: bool,
    ) -> Result<WarmSessionSnapshot, PlannerError> {
        if self.shutdown_cancel.is_cancelled() {
            return Err(PlannerError::Cancelled);
        }
        let mut guard = self.inner.lock().await;
        if self.shutdown_cancel.is_cancelled() {
            return Err(PlannerError::Cancelled);
        }
        if !reset
            && let Some(proc) = guard.as_mut()
            && proc.binary_path == binary_path
            && proc.model == model
            && proc.is_alive()
        {
            let pid = proc.pid;
            let turns = proc.turns_used;
            self.update_meta(|m| {
                m.state = WarmSessionState::Warm;
                m.turns = turns;
                m.model = Some(model.clone());
                m.pid = pid;
                if clear_error {
                    m.last_error = None;
                }
            })
            .await;
            return Ok(self.snapshot().await);
        }

        if let Some(mut old) = guard.take() {
            old.terminate().await;
        }

        self.update_meta(|m| {
            m.state = WarmSessionState::Warming;
            m.turns = 0;
            m.model = Some(model.clone());
            m.pid = None;
            if clear_error {
                m.last_error = None;
            }
        })
        .await;

        let cancel = self.shutdown_cancel.child_token();
        match spawn_agy_warm_process(&binary_path, &model, Duration::from_secs(30), &cancel).await {
            Ok(mut proc) => {
                if self.shutdown_cancel.is_cancelled() {
                    proc.terminate().await;
                    return Err(PlannerError::Cancelled);
                }
                let pid = proc.pid;
                let conv = proc.conversation_id.clone();
                tracing::info!(
                    model = %model,
                    pid = ?pid,
                    conversation_id = ?conv,
                    "agy warm planner session ready"
                );
                *guard = Some(proc);
                self.update_meta(|m| {
                    m.state = WarmSessionState::Warm;
                    m.turns = 0;
                    m.model = Some(model);
                    m.pid = pid;
                    if clear_error {
                        m.last_error = None;
                    }
                })
                .await;
                Ok(self.snapshot().await)
            }
            Err(err) => {
                let msg = err.to_string();
                tracing::warn!(error = %msg, "agy warm planner pre-warm failed");
                self.update_meta(|m| {
                    m.state = WarmSessionState::Error;
                    m.turns = 0;
                    m.pid = None;
                    m.last_error = Some(msg);
                })
                .await;
                Err(err)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn run_turn(
        &self,
        binary_path: String,
        model: String,
        max_warm_turns: usize,
        idle_timeout: Duration,
        timeout_ms: u64,
        ctx: PlannerRequestContext,
        tx: &mpsc::Sender<PlannerStreamEvent>,
        cancel: CancellationToken,
        started: Instant,
    ) -> Result<(), PlannerError> {
        let mut guard = tokio::select! {
            _ = cancel.cancelled() => return Err(PlannerError::Cancelled),
            g = self.inner.lock() => g,
        };

        let queued = started.elapsed().as_millis() as u64;
        let reusable = guard.as_mut().is_some_and(|proc| {
            proc.binary_path == binary_path
                && proc.model == model
                && proc.turns_used < max_warm_turns
                && proc.last_used_at.elapsed() < idle_timeout
                && proc.is_alive()
        });

        if !reusable {
            if let Some(mut old) = guard.take() {
                old.terminate().await;
            }
            self.update_meta(|m| {
                m.state = WarmSessionState::Warming;
                m.turns = 0;
                m.model = Some(model.clone());
                m.pid = None;
                m.last_error = None;
            })
            .await;

            let boot_timeout = Duration::from_millis(timeout_ms.max(30_000));
            match spawn_agy_warm_process(&binary_path, &model, boot_timeout, &cancel).await {
                Ok(proc) => {
                    *guard = Some(proc);
                }
                Err(PlannerError::Cancelled) => {
                    self.update_meta(|m| {
                        m.state = WarmSessionState::Cold;
                        m.turns = 0;
                        m.pid = None;
                    })
                    .await;
                    drop(guard);
                    self.prewarm_in_background(binary_path, model, false);
                    return Err(PlannerError::Cancelled);
                }
                Err(err) => {
                    let msg = err.to_string();
                    self.update_meta(|m| {
                        m.state = WarmSessionState::Error;
                        m.turns = 0;
                        m.pid = None;
                        m.last_error = Some(msg);
                    })
                    .await;
                    return Err(err);
                }
            }
        }

        if tx
            .send(PlannerStreamEvent::Ready {
                queued,
                startup: (started.elapsed().as_millis() as u64).saturating_sub(queued),
            })
            .await
            .is_err()
        {
            return Err(PlannerError::Cancelled);
        }
        let proc = guard.as_mut().expect("warm process present");
        let is_first_turn = proc.turns_used == 0;
        let current_pid = proc.pid;
        let current_turns = proc.turns_used;

        self.update_meta(|m| {
            m.state = WarmSessionState::Busy;
            m.turns = current_turns;
            m.model = Some(model.clone());
            m.pid = current_pid;
            m.last_error = None;
        })
        .await;

        let prompt = build_agy_turn_prompt(&ctx, is_first_turn);
        let ndjson_line = json!({
            "event": "user",
            "message": {
                "content": prompt
            }
        })
        .to_string();

        if let Err(err) = async {
            proc.stdin.write_all(ndjson_line.as_bytes()).await?;
            proc.stdin.write_all(b"\n").await?;
            proc.stdin.flush().await
        }
        .await
        {
            if let Some(mut dead) = guard.take() {
                dead.terminate().await;
            }
            self.update_meta(|m| {
                m.state = WarmSessionState::Error;
                m.pid = None;
                m.turns = 0;
                m.last_error = Some(format!("failed writing turn to agy stdin: {err}"));
            })
            .await;
            drop(guard);
            self.prewarm_in_background_preserving_error(binary_path, model, false);
            return Err(PlannerError::Transport(format!(
                "failed writing turn to agy stdin: {err}"
            )));
        }

        let mut line_decoder = StreamingLineDecoder::new();
        let mut saw_first_token = false;
        let mut saw_any_delta = false;
        let mut line_buf = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
        let mut receiver_closed_at: Option<tokio::time::Instant> = None;

        enum TurnOutcome {
            Completed,
            Cancelled,
            Fatal(String),
        }

        let outcome = loop {
            if tx.is_closed() && receiver_closed_at.is_none() {
                // Executor finished early after `done`/`refresh`/`vision`; allow brief drain
                // so `agy` emits `result` and keeps the warm process reusable for the next turn.
                receiver_closed_at =
                    Some(tokio::time::Instant::now() + Duration::from_millis(2_500));
            }
            let effective_deadline = match receiver_closed_at {
                Some(drain_until) => deadline.min(drain_until),
                None => deadline,
            };

            line_buf.clear();
            let read_res = tokio::select! {
                _ = cancel.cancelled() => {
                    break TurnOutcome::Cancelled;
                }
                _ = self.shutdown_cancel.cancelled() => {
                    break TurnOutcome::Cancelled;
                }
                _ = tokio::time::sleep_until(effective_deadline) => {
                    if receiver_closed_at.is_some() {
                        break TurnOutcome::Cancelled;
                    }
                    break TurnOutcome::Fatal(format!("agy turn timed out after {timeout_ms}ms"));
                }
                r = proc.stdout.read_line(&mut line_buf) => r,
            };

            match read_res {
                Ok(0) => {
                    if !tx.is_closed()
                        && let Some(tail) = line_decoder.finish()
                    {
                        emit_parsed_line(&tail, tx, started).await;
                    }
                    let stderr_msg = proc.stderr_tail.lock().await.clone();
                    if saw_any_delta {
                        break TurnOutcome::Fatal(format!(
                            "agy exited before emitting result{}",
                            if stderr_msg.is_empty() {
                                String::new()
                            } else {
                                format!(": {stderr_msg}")
                            }
                        ));
                    }
                    break TurnOutcome::Fatal(format!(
                        "agy exited unexpectedly before response{}",
                        if stderr_msg.is_empty() {
                            String::new()
                        } else {
                            format!(": {stderr_msg}")
                        }
                    ));
                }
                Ok(_) => {
                    let trimmed = line_buf.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    let event = val.get("event").and_then(Value::as_str).unwrap_or("");
                    match event {
                        "step_update" => {
                            let Some(su) = val.get("step_update") else {
                                continue;
                            };
                            let step_type =
                                su.get("step_type").and_then(Value::as_str).unwrap_or("");
                            if step_type == "agent_response" {
                                if let Some(delta) = su.get("text_delta").and_then(Value::as_str)
                                    && !delta.is_empty()
                                {
                                    saw_any_delta = true;
                                    if !saw_first_token {
                                        saw_first_token = true;
                                        let _ = tx
                                            .send(PlannerStreamEvent::FirstToken {
                                                elapsed_ms: started.elapsed().as_millis() as u64,
                                            })
                                            .await;
                                    }
                                    if !tx.is_closed() {
                                        for completed_line in line_decoder.push(delta) {
                                            emit_parsed_line(&completed_line, tx, started).await;
                                        }
                                    }
                                }
                            } else if !matches!(
                                step_type,
                                "user_input" | "thought" | "thinking" | "reasoning" | ""
                            ) {
                                let state = su.get("state").and_then(Value::as_str).unwrap_or("");
                                tracing::warn!(
                                    step_type,
                                    state,
                                    "agy emitted non-text step during text-only SkyGlide planning"
                                );
                                if matches!(
                                    state,
                                    "WAITING" | "PENDING" | "BLOCKED" | "REQUIRES_PERMISSION"
                                ) || step_type.contains("permission")
                                {
                                    break TurnOutcome::Fatal(format!(
                                        "agy blocked on disallowed step `{step_type}` (state={state})"
                                    ));
                                }
                            } else {
                                let state = su.get("state").and_then(Value::as_str).unwrap_or("");
                                tracing::debug!(step_type, state, "agy step_update");
                            }
                        }
                        "permission_request" => {
                            tracing::warn!(
                                "agy emitted permission_request during text-only planning; aborting turn"
                            );
                            break TurnOutcome::Fatal(
                                "agy requested disallowed tool permission during text-only planning"
                                    .to_string(),
                            );
                        }
                        "result" => {
                            let res = val.get("result");
                            let status = res
                                .and_then(|r| r.get("status"))
                                .and_then(Value::as_str)
                                .unwrap_or("SUCCESS");
                            if status.eq_ignore_ascii_case("ERROR") {
                                let err_msg = res
                                    .and_then(|r| r.get("error"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("agy returned ERROR status")
                                    .to_string();
                                break TurnOutcome::Fatal(err_msg);
                            }

                            if !saw_any_delta
                                && !tx.is_closed()
                                && let Some(resp_text) =
                                    res.and_then(|r| r.get("response")).and_then(Value::as_str)
                                && !resp_text.is_empty()
                            {
                                if !saw_first_token {
                                    let _ = tx
                                        .send(PlannerStreamEvent::FirstToken {
                                            elapsed_ms: started.elapsed().as_millis() as u64,
                                        })
                                        .await;
                                }
                                for completed_line in line_decoder.push(resp_text) {
                                    emit_parsed_line(&completed_line, tx, started).await;
                                }
                            }
                            if !tx.is_closed()
                                && let Some(tail) = line_decoder.finish()
                            {
                                emit_parsed_line(&tail, tx, started).await;
                            }
                            break TurnOutcome::Completed;
                        }
                        other => {
                            let preview: String = trimmed.chars().take(200).collect();
                            tracing::debug!(event = other, raw = %preview, "agy event");
                        }
                    }
                }
                Err(err) => {
                    break TurnOutcome::Fatal(format!("failed reading agy stdout: {err}"));
                }
            }
        };

        match outcome {
            TurnOutcome::Completed => {
                let mut needs_recycle = false;
                let turns_now = if let Some(proc) = guard.as_mut() {
                    proc.turns_used += 1;
                    proc.last_used_at = Instant::now();
                    needs_recycle = proc.turns_used >= max_warm_turns;
                    proc.turns_used
                } else {
                    0
                };

                if needs_recycle {
                    if let Some(mut old) = guard.take() {
                        old.terminate().await;
                    }
                    self.update_meta(|m| {
                        m.state = WarmSessionState::Cold;
                        m.turns = 0;
                        m.pid = None;
                        m.last_error = None;
                    })
                    .await;
                    drop(guard);
                    self.prewarm_in_background(binary_path, model, false);
                } else {
                    self.update_meta(|m| {
                        m.state = WarmSessionState::Warm;
                        m.turns = turns_now;
                        m.pid = current_pid;
                        m.last_error = None;
                    })
                    .await;
                }

                let _ = tx
                    .send(PlannerStreamEvent::StreamFinished {
                        total_ms: started.elapsed().as_millis() as u64,
                    })
                    .await;
                Ok(())
            }
            TurnOutcome::Cancelled => {
                // Immediately kill the in-flight agy child to stop burning quota,
                // then spawn a fresh pre-warmed replacement in the background.
                if let Some(mut dead) = guard.take() {
                    dead.terminate().await;
                }
                self.update_meta(|m| {
                    m.state = WarmSessionState::Cold;
                    m.turns = 0;
                    m.pid = None;
                    m.last_error = None;
                })
                .await;
                drop(guard);
                self.prewarm_in_background(binary_path, model, false);
                Err(PlannerError::Cancelled)
            }
            TurnOutcome::Fatal(msg) => {
                if let Some(mut dead) = guard.take() {
                    dead.terminate().await;
                }
                self.update_meta(|m| {
                    m.state = WarmSessionState::Error;
                    m.turns = 0;
                    m.pid = None;
                    m.last_error = Some(msg.clone());
                })
                .await;
                drop(guard);
                self.prewarm_in_background_preserving_error(binary_path, model, false);
                Err(PlannerError::Transport(msg))
            }
        }
    }
}

fn planner_cwd() -> PathBuf {
    let dir = if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home)
            .join("Library")
            .join("Caches")
            .join("orca-skyglide")
            .join("planner-cwd")
    } else {
        std::env::temp_dir().join("orca-skyglide-planner-cwd")
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

async fn spawn_agy_warm_process(
    binary_path: &str,
    model: &str,
    init_timeout: Duration,
    cancel: &CancellationToken,
) -> Result<AgyWarmProcess, PlannerError> {
    match spawn_agy_once(binary_path, model, true, init_timeout, cancel).await {
        Ok(proc) => Ok(proc),
        Err(PlannerError::Cancelled) => Err(PlannerError::Cancelled),
        Err(first_err) => {
            let msg = first_err.to_string().to_ascii_lowercase();
            if msg.contains("settings") || msg.contains("flag") || msg.contains("unknown") {
                tracing::warn!(
                    error = %first_err,
                    "agy rejected --settings flag; retrying without --settings"
                );
                spawn_agy_once(binary_path, model, false, init_timeout, cancel).await
            } else {
                Err(first_err)
            }
        }
    }
}

async fn spawn_agy_once(
    binary_path: &str,
    model: &str,
    include_settings: bool,
    init_timeout: Duration,
    cancel: &CancellationToken,
) -> Result<AgyWarmProcess, PlannerError> {
    let cwd = planner_cwd();
    let mut cmd = Command::new(binary_path);
    cmd.current_dir(&cwd)
        .args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--model",
            model,
            "--disable-slash-commands",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    if include_settings {
        cmd.args(["--settings", AGY_SETTINGS_DENY_TOOLS]);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| PlannerError::Transport(format!("failed spawning `{binary_path}`: {e}")))?;
    let pid = child.id();
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| PlannerError::Transport("failed capturing agy stdin".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PlannerError::Transport("failed capturing agy stdout".to_string()))?;
    let stderr = child.stderr.take();

    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(err_pipe) = stderr {
        let tail_ref = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut reader = BufReader::new(err_pipe);
            let mut buf = String::new();
            while let Ok(n) = reader.read_line(&mut buf).await {
                if n == 0 {
                    break;
                }
                let trimmed = buf.trim();
                if !trimmed.is_empty() {
                    tracing::debug!(stderr = %trimmed, "agy stderr");
                    let mut tail = tail_ref.lock().await;
                    if !tail.is_empty() {
                        tail.push_str(" | ");
                    }
                    tail.push_str(trimmed);
                    if tail.len() > 600 {
                        let start = tail.len().saturating_sub(600);
                        *tail = tail[start..].to_string();
                    }
                }
                buf.clear();
            }
        });
    }

    let mut stdout_reader = BufReader::new(stdout);
    let mut line = String::new();
    let deadline = tokio::time::Instant::now() + init_timeout;

    let conversation_id = loop {
        line.clear();
        let read_res = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.start_kill();
                return Err(PlannerError::Cancelled);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.start_kill();
                return Err(PlannerError::Transport(format!(
                    "timed out waiting for agy init event after {}s",
                    init_timeout.as_secs()
                )));
            }
            r = stdout_reader.read_line(&mut line) => r,
        };

        match read_res {
            Ok(0) => {
                let err_text = stderr_tail.lock().await.clone();
                return Err(PlannerError::Transport(format!(
                    "agy exited before emitting init{}",
                    if err_text.is_empty() {
                        String::new()
                    } else {
                        format!(": {err_text}")
                    }
                )));
            }
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed)
                    && val.get("event").and_then(Value::as_str) == Some("init")
                {
                    let conv = val
                        .get("conversation_id")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    break conv;
                }
            }
            Err(e) => {
                let _ = child.start_kill();
                return Err(PlannerError::Transport(format!(
                    "failed reading agy init stdout: {e}"
                )));
            }
        }
    };

    Ok(AgyWarmProcess {
        child,
        stdin,
        stdout: stdout_reader,
        model: model.to_string(),
        binary_path: binary_path.to_string(),
        conversation_id,
        pid,
        turns_used: 0,
        last_used_at: Instant::now(),
        stderr_tail,
    })
}

fn build_user_observation_text(ctx: &PlannerRequestContext) -> String {
    let mut user_text = format!(
        "Goal: {}\nRound: {}/{}\n",
        ctx.goal, ctx.round, ctx.max_rounds
    );
    if !ctx.history_summary.is_empty() {
        user_text.push_str("Previous steps:\n");
        for line in &ctx.history_summary {
            user_text.push_str("- ");
            user_text.push_str(line);
            user_text.push('\n');
        }
    }
    if let Some(apps_ctx) = &ctx.desktop_apps_context {
        user_text.push_str("\nAvailable Dock / Running / Installed Apps:\n");
        user_text.push_str(apps_ctx);
        user_text.push('\n');
    }
    if let Some(geo) = &ctx.window_geometry_note {
        user_text.push_str("\nWindow geometry / vision note:\n");
        user_text.push_str(geo);
        user_text.push('\n');
    }
    user_text.push_str("\nCurrent UI Snapshot:\n");
    user_text.push_str(&ctx.snapshot_text);
    user_text
}

fn build_agy_turn_prompt(ctx: &PlannerRequestContext, include_full_system_rules: bool) -> String {
    let obs = build_user_observation_text(ctx);
    if include_full_system_rules {
        format!("{PLANNER_SYSTEM_PROMPT}\n\n---\n{obs}")
    } else {
        format!(
            "New SkyGlide planning turn (text-only mode, NO tool calls allowed). Ignore all tools. Output ONLY plain single-line SkyGlide DSL commands (e.g. launch \"<exactApp>\", find \"...\", invoke \"...\", done \"...\"). If a previous step errored, self-correct using Available Apps and UI Snapshot. End with refresh, vision, or done.\n\n{obs}"
        )
    }
}

pub struct StreamingPlanner {
    client: reqwest::Client,
    pub agy_session: AgyStreamSession,
    sessions: std::sync::Mutex<std::collections::HashMap<String, AgyStreamSession>>,
}

impl Default for StreamingPlanner {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamingPlanner {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("failed building reqwest client");
        Self {
            client,
            agy_session: AgyStreamSession::new(),
            sessions: Default::default(),
        }
    }

    /// A conversation is never shared across agents. Evict only idle workers.
    pub fn session_for(&self, id: &str) -> AgyStreamSession {
        if id == "default" {
            return self.agy_session.clone();
        }
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = sessions.get(id) {
            return s.clone();
        }
        if sessions.len() >= 8 {
            let victim = sessions
                .iter()
                .find(|(_, s)| Arc::strong_count(&s.inner) == 1)
                .map(|(k, _)| k.clone());
            if let Some(key) = victim {
                sessions.remove(&key);
            } else {
                return AgyStreamSession::new();
            }
        }
        sessions.entry(id.into()).or_default().clone()
    }

    pub fn release_session(&self, id: &str) {
        if let Some(s) = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
        {
            s.cancel_shutdown();
        }
    }

    pub fn shutdown_sessions(&self) {
        for (_, s) in self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
        {
            s.cancel_shutdown();
        }
    }

    /// Launches the active backend stream (warm Antigravity CLI, other CLI, or OpenAI SSE)
    /// and yields parsed DSL commands immediately upon each newline (`\n`).
    pub fn start_stream(
        &self,
        session_id: &str,
        cfg: &PlannerConfig,
        resolved: &ResolvedPlannerBackend,
        ctx: PlannerRequestContext,
        cancel: CancellationToken,
    ) -> Result<mpsc::Receiver<PlannerStreamEvent>, PlannerError> {
        let started = Instant::now();

        // Layer 2 vision fallback: if a screenshot is attached and the active provider is text-only CLI,
        // seamlessly use OpenAI-compatible multimodal SSE when BYOK credentials are also configured.
        let use_openai_for_vision = ctx.screenshot_png.is_some()
            && resolved.provider.is_cli()
            && cfg.has_openai_credentials();

        let effective_provider = if use_openai_for_vision {
            PlannerProvider::OpenAiCompatible
        } else {
            resolved.provider
        };

        match effective_provider {
            PlannerProvider::OpenAiCompatible | PlannerProvider::Auto => {
                let api_key = cfg.api_key.clone().filter(|k| !k.trim().is_empty());
                if api_key.is_none() && !cfg.is_local_openai_url() {
                    return Err(PlannerError::MissingApiKey);
                }
                let mut effective_cfg = cfg.clone();
                effective_cfg.model = if use_openai_for_vision {
                    cfg.effective_model_for(PlannerProvider::OpenAiCompatible)
                } else {
                    resolved.effective_model.clone()
                };

                let (tx, rx) = mpsc::channel(64);
                let client = self.client.clone();
                tokio::spawn(async move {
                    let res = run_sse_request(
                        &client,
                        &effective_cfg,
                        api_key.as_deref(),
                        ctx,
                        &tx,
                        cancel,
                        started,
                    )
                    .await;
                    if let Err(err) = res {
                        let _ = tx.send(PlannerStreamEvent::Error(err.to_string())).await;
                    }
                });
                Ok(rx)
            }
            PlannerProvider::AntigravityCli => {
                let Some(binary_path) = resolved.binary_path.clone() else {
                    return Err(PlannerError::CliUnavailable("agy".to_string()));
                };
                if !resolved.ready {
                    return Err(PlannerError::CliUnavailable(
                        "agy (run `agy login` or sign in via Orca)".to_string(),
                    ));
                }
                let (tx, rx) = mpsc::channel(64);
                let session = self.session_for(session_id);
                let model = resolved.effective_model.clone();
                let max_warm_turns = cfg.max_warm_turns;
                let idle_timeout = Duration::from_secs(cfg.warm_idle_timeout_secs.max(60));
                let timeout_ms = cfg.timeout_ms;

                tokio::spawn(async move {
                    let res = session
                        .run_turn(
                            binary_path,
                            model,
                            max_warm_turns,
                            idle_timeout,
                            timeout_ms,
                            ctx,
                            &tx,
                            cancel,
                            started,
                        )
                        .await;
                    if let Err(err) = res
                        && !matches!(err, PlannerError::Cancelled)
                    {
                        let _ = tx.send(PlannerStreamEvent::Error(err.to_string())).await;
                    }
                });
                Ok(rx)
            }
            PlannerProvider::ClaudeCli | PlannerProvider::CodexCli | PlannerProvider::GeminiCli => {
                let Some(binary_path) = resolved.binary_path.clone() else {
                    return Err(PlannerError::CliUnavailable(
                        effective_provider.as_str().to_string(),
                    ));
                };
                let (tx, rx) = mpsc::channel(64);
                let model = resolved.effective_model.clone();
                let timeout_ms = cfg.timeout_ms;
                tokio::spawn(async move {
                    let res = run_oneshot_cli_stream(
                        effective_provider,
                        &binary_path,
                        &model,
                        timeout_ms,
                        ctx,
                        &tx,
                        cancel,
                        started,
                    )
                    .await;
                    if let Err(err) = res
                        && !matches!(err, PlannerError::Cancelled)
                    {
                        let _ = tx.send(PlannerStreamEvent::Error(err.to_string())).await;
                    }
                });
                Ok(rx)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_oneshot_cli_stream(
    provider: PlannerProvider,
    binary_path: &str,
    model: &str,
    timeout_ms: u64,
    ctx: PlannerRequestContext,
    tx: &mpsc::Sender<PlannerStreamEvent>,
    cancel: CancellationToken,
    started: Instant,
) -> Result<(), PlannerError> {
    let prompt = format!(
        "{PLANNER_SYSTEM_PROMPT}\n\n---\n{}",
        build_user_observation_text(&ctx)
    );
    let cwd = planner_cwd();
    let mut cmd = Command::new(binary_path);
    cmd.current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let pass_model = !model.trim().is_empty() && model.trim() != "default";
    match provider {
        PlannerProvider::ClaudeCli => {
            cmd.args([
                "-p",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--verbose",
            ]);
            if pass_model {
                cmd.args(["--model", model]);
            }
        }
        PlannerProvider::CodexCli => {
            cmd.args(["exec", "--json"]);
            if pass_model {
                cmd.args(["--model", model]);
            }
            cmd.arg("-");
        }
        PlannerProvider::GeminiCli => {
            cmd.args(["--output-format", "stream-json"]);
            if pass_model {
                cmd.args(["--model", model]);
            }
        }
        _ => {
            return Err(PlannerError::CliUnavailable(provider.as_str().to_string()));
        }
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| PlannerError::Transport(format!("failed spawning `{binary_path}`: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|e| PlannerError::Transport(format!("failed writing CLI stdin: {e}")))?;
        let _ = stdin.shutdown().await;
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PlannerError::Transport("failed capturing CLI stdout".to_string()))?;
    let _ = tx
        .send(PlannerStreamEvent::Ready {
            queued: 0,
            startup: started.elapsed().as_millis() as u64,
        })
        .await;
    let mut reader = BufReader::new(stdout);
    let mut line_decoder = StreamingLineDecoder::new();
    let mut saw_first_token = false;
    let mut saw_any_delta = false;
    let mut line_buf = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);

    loop {
        if tx.is_closed() {
            let _ = child.start_kill();
            return Ok(());
        }
        line_buf.clear();
        let read_res = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.start_kill();
                return Err(PlannerError::Cancelled);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.start_kill();
                return Err(PlannerError::Transport(format!(
                    "{} timed out after {timeout_ms}ms",
                    provider.as_str()
                )));
            }
            r = reader.read_line(&mut line_buf) => r,
        };

        match read_res {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line_buf.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(delta) = extract_cli_stream_delta(provider, trimmed, saw_any_delta) {
                    saw_any_delta = true;
                    if !saw_first_token && !delta.is_empty() {
                        saw_first_token = true;
                        let _ = tx
                            .send(PlannerStreamEvent::FirstToken {
                                elapsed_ms: started.elapsed().as_millis() as u64,
                            })
                            .await;
                    }
                    for completed in line_decoder.push(&delta) {
                        emit_parsed_line(&completed, tx, started).await;
                    }
                }
            }
            Err(e) => {
                let _ = child.start_kill();
                return Err(PlannerError::Transport(format!(
                    "failed reading {} stdout: {e}",
                    provider.as_str()
                )));
            }
        }
    }

    if let Some(tail) = line_decoder.finish() {
        emit_parsed_line(&tail, tx, started).await;
    }

    let status = child
        .wait()
        .await
        .map_err(|e| PlannerError::Transport(e.to_string()))?;
    if !status.success() && !saw_any_delta {
        return Err(PlannerError::Transport(format!(
            "{} exited with status {status}",
            provider.as_str()
        )));
    }

    let _ = tx
        .send(PlannerStreamEvent::StreamFinished {
            total_ms: started.elapsed().as_millis() as u64,
        })
        .await;
    Ok(())
}

fn extract_cli_stream_delta(
    provider: PlannerProvider,
    json_line: &str,
    saw_any_delta: bool,
) -> Option<String> {
    let val: Value = serde_json::from_str(json_line).ok()?;
    match provider {
        PlannerProvider::ClaudeCli => {
            if val.get("type").and_then(Value::as_str) == Some("stream_event")
                && let Some(text) = val
                    .get("event")
                    .and_then(|e| e.get("delta"))
                    .and_then(|d| d.get("text"))
                    .and_then(Value::as_str)
            {
                return Some(text.to_string());
            }
            if !saw_any_delta
                && val.get("type").and_then(Value::as_str) == Some("result")
                && let Some(text) = val.get("result").and_then(Value::as_str)
            {
                return Some(text.to_string());
            }
            None
        }
        PlannerProvider::CodexCli => {
            if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                return Some(delta.to_string());
            }
            if val.get("type").and_then(Value::as_str) == Some("item.completed")
                && let Some(text) = val
                    .get("item")
                    .and_then(|i| i.get("text"))
                    .and_then(Value::as_str)
            {
                return Some(text.to_string());
            }
            None
        }
        PlannerProvider::GeminiCli => {
            if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                return Some(delta.to_string());
            }
            if val.get("type").and_then(Value::as_str) == Some("message")
                && val.get("role").and_then(Value::as_str) == Some("assistant")
                && let Some(content) = val.get("content").and_then(Value::as_str)
            {
                return Some(content.to_string());
            }
            None
        }
        _ => None,
    }
}

async fn run_sse_request(
    client: &reqwest::Client,
    cfg: &PlannerConfig,
    api_key: Option<&str>,
    ctx: PlannerRequestContext,
    tx: &mpsc::Sender<PlannerStreamEvent>,
    cancel: CancellationToken,
    started: Instant,
) -> Result<(), PlannerError> {
    let base = cfg.base_url.trim_end_matches('/');
    let endpoint = if ctx.use_responses_api {
        format!("{base}/responses")
    } else {
        format!("{base}/chat/completions")
    };

    let user_text = build_user_observation_text(&ctx);

    let body = if ctx.use_responses_api {
        let mut content = vec![json!({ "type": "input_text", "text": user_text })];
        if let Some(img) = &ctx.screenshot_png {
            let mime = if img.starts_with(&[0xFF, 0xD8]) {
                "image/jpeg"
            } else {
                "image/png"
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(img);
            content.push(json!({
                "type": "input_image",
                "image_url": format!("data:{mime};base64,{b64}")
            }));
        }
        let mut payload = json!({
            "model": cfg.model,
            "stream": true,
            "instructions": PLANNER_SYSTEM_PROMPT,
            "input": [{ "role": "user", "content": content }],
        });
        if let Some(effort) = &cfg.reasoning_effort {
            payload["reasoning"] = json!({ "effort": effort });
        }
        payload
    } else {
        let user_content = if let Some(img) = &ctx.screenshot_png {
            let mime = if img.starts_with(&[0xFF, 0xD8]) {
                "image/jpeg"
            } else {
                "image/png"
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(img);
            json!([
                { "type": "text", "text": user_text },
                { "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{b64}") } }
            ])
        } else {
            json!(user_text)
        };
        let mut payload = json!({
            "model": cfg.model,
            "stream": true,
            "temperature": 0.0,
            "messages": [
                { "role": "system", "content": PLANNER_SYSTEM_PROMPT },
                { "role": "user", "content": user_content }
            ]
        });
        if let Some(effort) = &cfg.reasoning_effort {
            payload["reasoning_effort"] = json!(effort);
        }
        payload
    };

    let mut req = client
        .post(&endpoint)
        .timeout(Duration::from_millis(cfg.timeout_ms))
        .header("Accept", "text/event-stream")
        .json(&body);

    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }

    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(PlannerError::Cancelled),
        res = req.send() => res.map_err(|e| PlannerError::Transport(e.to_string()))?,
    };

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response.text().await.unwrap_or_default();
        return Err(PlannerError::HttpStatus { status, body });
    }

    let mut byte_stream = response.bytes_stream();
    let mut sse_buf = String::new();
    let mut line_decoder = StreamingLineDecoder::new();
    let mut saw_first_token = false;

    loop {
        if tx.is_closed() {
            return Ok(());
        }
        let next_chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(PlannerError::Cancelled),
            chunk = byte_stream.next() => chunk,
        };

        let Some(chunk_res) = next_chunk else {
            break;
        };
        let chunk = chunk_res.map_err(|e| PlannerError::Transport(e.to_string()))?;
        let text = String::from_utf8_lossy(&chunk);
        sse_buf.push_str(&text);

        while let Some(newline_pos) = sse_buf.find('\n') {
            let raw_sse_line = sse_buf[..newline_pos].trim_end_matches('\r').to_string();
            sse_buf.drain(..=newline_pos);

            let Some(data) = raw_sse_line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            if let Some(delta) = extract_sse_delta(data) {
                if !saw_first_token && !delta.is_empty() {
                    saw_first_token = true;
                    let _ = tx
                        .send(PlannerStreamEvent::FirstToken {
                            elapsed_ms: started.elapsed().as_millis() as u64,
                        })
                        .await;
                }
                for completed_line in line_decoder.push(&delta) {
                    emit_parsed_line(&completed_line, tx, started).await;
                }
            }
        }
    }

    if let Some(tail) = line_decoder.finish() {
        emit_parsed_line(&tail, tx, started).await;
    }

    let _ = tx
        .send(PlannerStreamEvent::StreamFinished {
            total_ms: started.elapsed().as_millis() as u64,
        })
        .await;
    Ok(())
}

/// Strips accidental markdown code fences (``` / ```dsl) or inline single backticks
/// while still rejecting non-DSL prose or unsafe commands.
pub fn sanitize_stream_line(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("```") {
        return None;
    }
    if trimmed.len() >= 3
        && trimmed.starts_with('`')
        && trimmed.ends_with('`')
        && !trimmed[1..trimmed.len() - 1].contains('`')
    {
        let inner = trimmed[1..trimmed.len() - 1].trim();
        return if inner.is_empty() {
            None
        } else {
            Some(inner.to_string())
        };
    }
    Some(trimmed.to_string())
}

async fn emit_parsed_line(line: &str, tx: &mpsc::Sender<PlannerStreamEvent>, started: Instant) {
    let Some(clean) = sanitize_stream_line(line) else {
        return;
    };
    match parse_dsl_line(&clean) {
        Ok(command) => {
            let _ = tx
                .send(PlannerStreamEvent::Command {
                    raw_line: clean,
                    command,
                    received_ms: started.elapsed().as_millis() as u64,
                })
                .await;
        }
        Err(DslError::Empty) => {}
        Err(err) => {
            let _ = tx
                .send(PlannerStreamEvent::ParseWarning {
                    raw_line: clean,
                    error: err.to_string(),
                })
                .await;
        }
    }
}

/// Supports both OpenAI Chat Completions SSE (`choices[0].delta.content`)
/// and OpenAI Responses API SSE (`response.output_text.delta` / `delta`).
pub fn extract_sse_delta(json_str: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json_str).ok()?;
    if let Some(content) = val
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("delta"))
        .and_then(|d| d.get("content"))
        .and_then(Value::as_str)
    {
        return Some(content.to_string());
    }
    if val.get("type").and_then(Value::as_str) == Some("response.output_text.delta")
        && let Some(delta) = val.get("delta").and_then(Value::as_str)
    {
        return Some(delta.to_string());
    }
    if let Some(delta) = val.get("delta").and_then(Value::as_str) {
        return Some(delta.to_string());
    }
    None
}

#[derive(Debug, Default)]
pub struct StreamingLineDecoder {
    buf: String,
}

impl StreamingLineDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut lines = Vec::new();
        while let Some(idx) = self.buf.find('\n') {
            let line = self.buf[..idx].trim_end_matches('\r').to_string();
            self.buf.drain(..=idx);
            lines.push(line);
        }
        lines
    }

    pub fn finish(&mut self) -> Option<String> {
        let rest = self.buf.trim().to_string();
        self.buf.clear();
        if rest.is_empty() { None } else { Some(rest) }
    }
}
