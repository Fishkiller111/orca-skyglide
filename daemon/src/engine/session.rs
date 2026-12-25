use crate::config::ExecutionMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_SESSION_ID: &str = "default";

/// Normalizes a caller-supplied `session` / `lane` string, defaulting to `"default"`.
pub fn normalize_session_id(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => DEFAULT_SESSION_ID.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveLaneSummary {
    pub session: String,
    pub run_id: String,
    pub op: String,
    pub mode: ExecutionMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u32>,
    pub started_at_ms: u64,
    pub current_action: String,
}

#[derive(Debug, Clone)]
struct ActiveLaneEntry {
    summary: ActiveLaneSummary,
    cancel: CancellationToken,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopOutcome {
    pub stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default)]
    pub cancelled_run_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub all: bool,
    pub active_background_lanes: usize,
}

type WindowLockMap = HashMap<(i32, u32), Arc<Mutex<()>>>;

/// Manages concurrent multi-lane background sessions, per-`(pid, window_id)` async locks,
/// and the dedicated foreground `drive` lock so multiple Orca Agents execute truly in parallel
/// across distinct windows while serializing safely on the exact same window.
#[derive(Debug, Default)]
pub struct LaneManager {
    window_locks: Mutex<WindowLockMap>,
    foreground_lock: Arc<Mutex<()>>,
    active_lanes: Mutex<HashMap<String, ActiveLaneEntry>>,
}

impl LaneManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Acquires the per-`(pid, window_id)` async mutex.
    /// Two background lanes targeting different windows acquire distinct mutexes and run in parallel;
    /// two lanes targeting the same `(pid, window_id)` queue cleanly without interleaving input.
    pub async fn acquire_window_lock(&self, pid: i32, window_id: u32) -> OwnedMutexGuard<()> {
        let lock = {
            let mut map = self.window_locks.lock().await;
            Arc::clone(
                map.entry((pid, window_id))
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        lock.lock_owned().await
    }

    /// Acquires the dedicated foreground `drive` lock. Background lanes NEVER acquire this lock,
    /// so foreground driving and background lanes on other windows never block each other.
    pub async fn acquire_foreground_lock(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.foreground_lock).lock_owned().await
    }

    /// Registers an active lane and returns its scoped `CancellationToken`.
    pub async fn register_lane(
        &self,
        summary: ActiveLaneSummary,
        existing_cancel: Option<CancellationToken>,
    ) -> CancellationToken {
        let cancel = existing_cancel.unwrap_or_default();
        let run_id = summary.run_id.clone();
        self.active_lanes.lock().await.insert(
            run_id,
            ActiveLaneEntry {
                summary,
                cancel: cancel.clone(),
            },
        );
        cancel
    }

    /// Updates live metadata (app/pid/windowId/currentAction) for an active lane.
    pub async fn update_lane(
        &self,
        run_id: &str,
        app: Option<String>,
        pid: Option<i32>,
        window_id: Option<u32>,
        current_action: Option<String>,
    ) {
        let mut map = self.active_lanes.lock().await;
        if let Some(entry) = map.get_mut(run_id) {
            if let Some(a) = app {
                entry.summary.app = Some(a);
            }
            if let Some(p) = pid {
                entry.summary.pid = Some(p);
            }
            if let Some(w) = window_id {
                entry.summary.window_id = Some(w);
            }
            if let Some(act) = current_action {
                entry.summary.current_action = act;
            }
        }
    }

    pub async fn unregister_lane(&self, run_id: &str) -> bool {
        self.active_lanes.lock().await.remove(run_id).is_some()
    }

    pub async fn list_lanes(&self) -> Vec<ActiveLaneSummary> {
        let map = self.active_lanes.lock().await;
        let mut out: Vec<ActiveLaneSummary> = map.values().map(|e| e.summary.clone()).collect();
        out.sort_by_key(|l| l.started_at_ms);
        out
    }

    pub async fn active_background_count(&self) -> usize {
        self.active_lanes
            .lock()
            .await
            .values()
            .filter(|e| e.summary.mode == ExecutionMode::Background)
            .count()
    }

    /// Cancels ONLY active lanes belonging to `session`, leaving all other lanes untouched.
    pub async fn cancel_session(&self, session: &str) -> Vec<String> {
        let norm = normalize_session_id(Some(session));
        let map = self.active_lanes.lock().await;
        let mut cancelled = Vec::new();
        for entry in map.values() {
            if entry.summary.session == norm {
                entry.cancel.cancel();
                cancelled.push(entry.summary.run_id.clone());
            }
        }
        cancelled
    }

    /// Cancels ALL active foreground (`Drive`) lanes.
    pub async fn cancel_foreground(&self) -> Vec<String> {
        let map = self.active_lanes.lock().await;
        let mut cancelled = Vec::new();
        for entry in map.values() {
            if entry.summary.mode == ExecutionMode::Drive {
                entry.cancel.cancel();
                cancelled.push(entry.summary.run_id.clone());
            }
        }
        cancelled
    }

    /// Cancels ALL active lanes (foreground + every background lane).
    pub async fn cancel_all(&self) -> Vec<String> {
        let map = self.active_lanes.lock().await;
        let mut cancelled = Vec::new();
        for entry in map.values() {
            entry.cancel.cancel();
            cancelled.push(entry.summary.run_id.clone());
        }
        cancelled
    }
}
