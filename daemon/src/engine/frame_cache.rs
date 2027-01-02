use crate::engine::session::{DEFAULT_SESSION_ID, normalize_session_id};
use crate::engine::snapshot::{IndexedElement, Snapshot, format_indexed_element_line};
use crate::platform::Rect;
use crate::platform::macos_ocr::OcrMatch;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAX_CACHED_FRAMES: usize = 64;
const DIFF_MAX_CHANGE_RATIO: f64 = 0.65;
const DIFF_MAX_REMOVED_LINES: usize = 10;

type NodeSignature = (String, String, String, String, bool, bool, bool, bool);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedFrameNode {
    pub index: usize,
    pub path: String,
    pub role: String,
    pub short_role: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Rect>,
    #[serde(default)]
    pub actions: Vec<String>,
    pub enabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub secure: bool,
    pub is_ocr: bool,
    pub compact_line: String,
}

impl CachedFrameNode {
    pub fn to_indexed_element(&self) -> IndexedElement {
        IndexedElement {
            id: self.index,
            path: self.path.clone(),
            role: self.role.clone(),
            short_role: self.short_role.clone(),
            label: self.label.clone(),
            value: self.value.clone(),
            enabled: self.enabled,
            focused: self.focused,
            selected: self.selected,
            secure: self.secure,
            bounds: self.bounds,
            actions: self.actions.clone(),
            depth: 0,
        }
    }

    fn normalized_signature(&self) -> NodeSignature {
        let val_norm = if self.secure {
            "<redacted>".to_string()
        } else {
            self.value
                .as_deref()
                .map(|v| v.trim().to_string())
                .unwrap_or_default()
        };
        (
            self.path.clone(),
            self.role.clone(),
            self.label.trim().to_ascii_lowercase(),
            val_norm,
            self.enabled,
            self.focused,
            self.selected,
            self.is_ocr,
        )
    }
}

#[derive(Debug, Clone)]
pub struct ObserveFrame {
    pub frame_id: String,
    pub session: String,
    pub app_name: String,
    pub pid: i32,
    pub window_id: u32,
    pub window_title: String,
    pub url: Option<String>,
    pub window_bounds: Rect,
    pub ts_ms: u64,
    pub nodes: Vec<CachedFrameNode>,
}

impl ObserveFrame {
    pub fn from_snapshot(snap: &Snapshot, ocr_matches: &[OcrMatch], ts_ms: u64) -> Self {
        Self::from_snapshot_for_session(DEFAULT_SESSION_ID, snap, ocr_matches, ts_ms)
    }

    pub fn from_snapshot_for_session(
        session: &str,
        snap: &Snapshot,
        ocr_matches: &[OcrMatch],
        ts_ms: u64,
    ) -> Self {
        let mut nodes = Vec::with_capacity(snap.elements.len() + ocr_matches.len());
        let mut max_id = 0usize;
        for el in &snap.elements {
            max_id = max_id.max(el.id);
            nodes.push(CachedFrameNode {
                index: el.id,
                path: el.path.clone(),
                role: el.role.clone(),
                short_role: el.short_role.clone(),
                label: el.label.clone(),
                value: el.value.clone(),
                bounds: el.bounds,
                actions: el.actions.clone(),
                enabled: el.enabled,
                focused: el.focused,
                selected: el.selected,
                secure: el.secure,
                is_ocr: false,
                compact_line: format_indexed_element_line(el),
            });
        }
        for (i, m) in ocr_matches.iter().enumerate() {
            let ocr_idx = i + 1;
            let idx = max_id + ocr_idx;
            nodes.push(CachedFrameNode {
                index: idx,
                path: format!("ocr:{ocr_idx}"),
                role: "AXStaticText".to_string(),
                short_role: "text".to_string(),
                label: m.matched_text.clone(),
                value: Some(m.full_text.clone()),
                bounds: Some(m.bounds),
                actions: Vec::new(),
                enabled: true,
                focused: false,
                selected: false,
                secure: false,
                is_ocr: true,
                compact_line: format!(
                    "#ocr{} text \"{}\" [ocr @({:.0},{:.0})]",
                    ocr_idx,
                    m.matched_text.replace(['\n', '\r'], " ").replace('"', "'"),
                    m.center_x,
                    m.center_y
                ),
            });
        }
        Self {
            frame_id: snap.frame.clone(),
            session: normalize_session_id(Some(session)),
            app_name: snap.app.name.clone(),
            pid: snap.app.pid,
            window_id: snap.window.window_id,
            window_title: snap.window.title.clone(),
            url: snap.url.clone().or_else(|| snap.window.url.clone()),
            window_bounds: snap.window.bounds,
            ts_ms,
            nodes,
        }
    }

    pub fn find_node(&self, index: usize) -> Option<&CachedFrameNode> {
        self.nodes
            .iter()
            .find(|n| !n.is_ocr && n.index == index)
            .or_else(|| self.nodes.iter().find(|n| n.index == index))
    }
}

// A content hash is a diff baseline, not a single-use authorization.
// Keep the publication attached to the cache entry, so eviction revokes it.
#[derive(Debug)]
struct Publication {
    alive: std::sync::Arc<()>,
    content: String,
    bundle: Option<String>,
    background: bool,
    claimed: bool,
}

#[derive(Debug)]
struct Entry {
    frame: ObserveFrame,
    query: Option<String>,
    publication: Option<Publication>,
}

#[derive(Debug, Default)]
pub struct FrameCache {
    order: VecDeque<String>,
    frames: HashMap<String, Entry>,
    latest_by_session_window: HashMap<(String, i32, u32), String>,
}

impl FrameCache {
    pub fn invalidate_window(&mut self, session: &str, pid: i32, id: u32) {
        self.frames.retain(|_, e| {
            e.frame.session != session || e.frame.pid != pid || e.frame.window_id != id
        });
        self.order.retain(|key| self.frames.contains_key(key));
        self.latest_by_session_window
            .remove(&(session.to_owned(), pid, id));
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn insert(&mut self, frame: ObserveFrame) {
        self.insert_observed(frame, None);
    }

    pub(super) fn insert_observed(&mut self, frame: ObserveFrame, query: Option<&str>) {
        let session = normalize_session_id(Some(&frame.session));
        let key = Self::key(&session, &frame.frame_id);
        let win_key = (session, frame.pid, frame.window_id);
        if self.frames.contains_key(&key) {
            self.order.retain(|id| id != &key);
        }
        self.order.push_back(key.clone());
        // Keep a bounded filter only for complete observations, evicted with the frame.
        self.frames.insert(
            key.clone(),
            Entry {
                frame,
                query: query.filter(|q| q.len() <= 512).map(str::to_owned),
                publication: None,
            },
        );
        // Retain superseded frames for diffs, never as dispatch authority.
        if let Some(old) = self.latest_by_session_window.insert(win_key, key)
            && let Some(entry) = self.frames.get_mut(&old)
        {
            entry.publication = None;
        }

        while self.frames.len() > MAX_CACHED_FRAMES {
            if let Some(evicted_id) = self.order.pop_front() {
                self.frames.remove(&evicted_id);
                self.latest_by_session_window
                    .retain(|_, v| v != &evicted_id);
            } else {
                break;
            }
        }
    }

    pub(super) fn publish(
        &mut self,
        mut frame: ObserveFrame,
        query: Option<&str>,
        snap: &Snapshot,
    ) -> String {
        if !super::journal::managed() {
            let id = frame.frame_id.clone();
            self.insert_observed(frame, query);
            return id;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let publication = Publication {
            alive: std::sync::Arc::new(()),
            content: std::mem::replace(&mut frame.frame_id, id.clone()),
            bundle: snap.app.bundle_id.clone(),
            background: !snap.window.is_focused
                && snap.window.is_on_screen
                && !snap.window.is_popup
                && snap.window.pid == snap.app.pid
                && !snap.has_modal_dialog
                && !snap.truncated,
            claimed: false,
        };
        let key = Self::key(&frame.session, &id);
        self.insert_observed(frame, query);
        if let Some(e) = self.frames.get_mut(&key) {
            e.publication = Some(publication);
        }
        id
    }

    #[cfg(unix)]
    pub(super) fn claim(&mut self, session: &str, id: &str, drive: bool) -> bool {
        let Some(p) = self
            .frames
            .get_mut(&Self::key(session, id))
            .and_then(|e| e.publication.as_mut())
        else {
            return false;
        };
        (drive || p.background) && !std::mem::replace(&mut p.claimed, true)
    }

    pub(super) fn content_id<'a>(&'a self, frame: &'a ObserveFrame) -> &'a str {
        self.frames
            .get(&Self::key(&frame.session, &frame.frame_id))
            .and_then(|e| e.publication.as_ref())
            .map_or(&frame.frame_id, |p| &p.content)
    }

    pub(super) fn claimed_button(
        &self,
        session: &str,
        id: &str,
        index: usize,
        snap: &Snapshot,
        el: &IndexedElement,
    ) -> Option<std::sync::Weak<()>> {
        let f = self.get_latest_for_session_window(session, snap.app.pid, snap.window.window_id)?;
        let p = self
            .frames
            .get(&Self::key(session, id))?
            .publication
            .as_ref()?;
        let n = f.find_node(index)?;
        let w = &snap.window;
        (p.claimed
            && p.background
            && p.bundle == snap.app.bundle_id
            && f.frame_id == id
            && f.window_title == w.title
            && f.window_bounds == w.bounds
            && f.url == snap.url
            && f.app_name == snap.app.name
            && w.pid == f.pid
            && w.app_name == f.app_name
            && w.is_on_screen
            && !w.is_popup
            && !w.is_focused
            && !snap.has_modal_dialog
            && n.path == el.path
            && n.label == el.label
            && n.role == el.role
            && n.value == el.value
            && n.bounds == el.bounds
            && n.actions == el.actions
            && n.selected == el.selected
            && n.focused == el.focused
            && el.enabled
            && !el.secure
            && el.role == "AXButton"
            && el.path.starts_with("0.")
            && el.actions.iter().any(|a| a == "AXPress")
            && el.bounds.is_some_and(|b| super::page::within(b, w.bounds)))
        .then(|| std::sync::Arc::downgrade(&p.alive))
    }

    pub fn get(&self, frame_id: &str) -> Option<&ObserveFrame> {
        self.get_for_session(DEFAULT_SESSION_ID, frame_id)
    }

    fn key(session: &str, id: &str) -> String {
        format!("{}:{session}:{id}", session.len())
    }

    pub fn get_for_session(&self, session: &str, frame_id: &str) -> Option<&ObserveFrame> {
        self.frames
            .get(&Self::key(&normalize_session_id(Some(session)), frame_id))
            .map(|e| &e.frame)
    }

    pub fn get_latest_for_window(&self, pid: i32, window_id: u32) -> Option<&ObserveFrame> {
        self.get_latest_for_session_window(DEFAULT_SESSION_ID, pid, window_id)
    }

    pub fn get_latest_for_session_window(
        &self,
        session: &str,
        pid: i32,
        window_id: u32,
    ) -> Option<&ObserveFrame> {
        let norm = normalize_session_id(Some(session));
        let id = self.latest_by_session_window.get(&(norm, pid, window_id))?;
        self.frames.get(id).map(|e| &e.frame)
    }

    pub(super) fn latest_filtered(
        &self,
        session: &str,
        pid: i32,
        window_id: u32,
    ) -> Option<(&ObserveFrame, &str)> {
        let key = self
            .latest_by_session_window
            .get(&(session.to_owned(), pid, window_id))?;
        let e = self.frames.get(key)?;
        Some((&e.frame, e.query.as_deref()?))
    }

    pub fn resolve_baseline(&self, since: &str, pid: i32, window_id: u32) -> Option<&ObserveFrame> {
        self.resolve_baseline_for_session(DEFAULT_SESSION_ID, since, pid, window_id)
    }

    pub fn resolve_baseline_for_session(
        &self,
        session: &str,
        since: &str,
        pid: i32,
        window_id: u32,
    ) -> Option<&ObserveFrame> {
        let trimmed = since.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("latest") {
            return self.get_latest_for_session_window(session, pid, window_id);
        }
        let frame = self.get_for_session(session, trimmed)?;
        if frame.pid == pid && frame.window_id == window_id {
            Some(frame)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub struct FrameDiffOutcome {
    pub diff_mode: bool,
    pub baseline_frame: Option<String>,
    pub unchanged_count: usize,
    pub added_count: usize,
    pub removed_count: usize,
    pub compact_text: String,
}

fn title_tokens(title: &str) -> HashSet<String> {
    let mut tokens = HashSet::new();
    let mut cur = String::new();
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.chars().count() >= 2 {
                tokens.insert(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.chars().count() >= 2 {
        tokens.insert(cur);
    }
    tokens
}

fn is_unrelated_title_switch(prev: &str, next: &str) -> bool {
    let p = prev.trim();
    let n = next.trim();
    if p.eq_ignore_ascii_case(n) || p.is_empty() || n.is_empty() {
        return false;
    }
    let pt = title_tokens(p);
    let nt = title_tokens(n);
    if pt.is_empty() || nt.is_empty() {
        return false;
    }
    pt.intersection(&nt).next().is_none()
}

pub fn compute_frame_diff(
    baseline: &ObserveFrame,
    next: &ObserveFrame,
    full_compact_text: &str,
) -> FrameDiffOutcome {
    let mut base_counts: HashMap<NodeSignature, usize> =
        HashMap::with_capacity(baseline.nodes.len());
    for node in &baseline.nodes {
        *base_counts.entry(node.normalized_signature()).or_insert(0) += 1;
    }

    let mut remaining_base = base_counts.clone();
    let mut unchanged_count = 0usize;
    let mut added_nodes: Vec<&CachedFrameNode> = Vec::new();

    for node in &next.nodes {
        let sig = node.normalized_signature();
        if let Some(cnt) = remaining_base.get_mut(&sig)
            && *cnt > 0
        {
            *cnt -= 1;
            unchanged_count += 1;
        } else {
            added_nodes.push(node);
        }
    }

    let mut next_counts: HashMap<NodeSignature, usize> = HashMap::with_capacity(next.nodes.len());
    for node in &next.nodes {
        *next_counts.entry(node.normalized_signature()).or_insert(0) += 1;
    }
    let mut removed_nodes: Vec<&CachedFrameNode> = Vec::new();
    for node in &baseline.nodes {
        let sig = node.normalized_signature();
        if let Some(cnt) = next_counts.get_mut(&sig)
            && *cnt > 0
        {
            *cnt -= 1;
        } else {
            removed_nodes.push(node);
        }
    }

    let added_count = added_nodes.len();
    let removed_count = removed_nodes.len();
    let title_same = baseline.window_title == next.window_title;
    let url_same = baseline.url == next.url;
    let header_line = full_compact_text.lines().next().unwrap_or("").to_string();

    if title_same && url_same && added_count == 0 && removed_count == 0 {
        let compact_text = if header_line.is_empty() {
            format!(
                "DIFF vs {} (NO_CHANGE · {} nodes unchanged)",
                baseline.frame_id, unchanged_count
            )
        } else {
            format!(
                "{header_line}\nDIFF vs {} (NO_CHANGE · {} nodes unchanged)",
                baseline.frame_id, unchanged_count
            )
        };
        return FrameDiffOutcome {
            diff_mode: true,
            baseline_frame: Some(baseline.frame_id.clone()),
            unchanged_count,
            added_count: 0,
            removed_count: 0,
            compact_text,
        };
    }

    let denom = baseline.nodes.len().max(next.nodes.len()).max(1) as f64;
    let changed_slots = added_count.max(removed_count) as f64;
    let changed_ratio = changed_slots / denom;

    let major_page_switch = !title_same
        && is_unrelated_title_switch(&baseline.window_title, &next.window_title)
        && (!url_same || changed_ratio > 0.35);

    if major_page_switch || changed_ratio > DIFF_MAX_CHANGE_RATIO {
        return FrameDiffOutcome {
            diff_mode: false,
            baseline_frame: Some(baseline.frame_id.clone()),
            unchanged_count,
            added_count,
            removed_count,
            compact_text: full_compact_text.to_string(),
        };
    }

    let mut lines = Vec::with_capacity(added_count + removed_count.min(DIFF_MAX_REMOVED_LINES) + 3);
    if !header_line.is_empty() {
        lines.push(header_line);
    }
    lines.push(format!(
        "DIFF vs {} (+{} -{} · {} unchanged)",
        baseline.frame_id, added_count, removed_count, unchanged_count
    ));
    for node in &added_nodes {
        lines.push(format!("+ {}", node.compact_line.trim_start()));
    }
    for node in removed_nodes.iter().take(DIFF_MAX_REMOVED_LINES) {
        let lbl = node.label.replace(['\n', '\r'], " ").replace('"', "'");
        lines.push(format!("- {} \"{}\"", node.short_role, lbl));
    }
    if removed_count > DIFF_MAX_REMOVED_LINES {
        lines.push(format!(
            "- ... (+{} more removed)",
            removed_count - DIFF_MAX_REMOVED_LINES
        ));
    }
    let diff_text = lines.join("\n");

    if next.nodes.len() > 8 && diff_text.len() >= full_compact_text.len() {
        return FrameDiffOutcome {
            diff_mode: false,
            baseline_frame: Some(baseline.frame_id.clone()),
            unchanged_count,
            added_count,
            removed_count,
            compact_text: full_compact_text.to_string(),
        };
    }

    FrameDiffOutcome {
        diff_mode: true,
        baseline_frame: Some(baseline.frame_id.clone()),
        unchanged_count,
        added_count,
        removed_count,
        compact_text: diff_text,
    }
}

/// Parses an explicit frame-bound element reference of the form `frame:<id>:#<N>`.
pub fn parse_frame_node_ref(raw: &str) -> Option<(String, usize)> {
    let trimmed = raw.trim();
    if trimmed.len() < 9 {
        return None;
    }
    let prefix = trimmed.get(..6)?;
    if !prefix.eq_ignore_ascii_case("frame:") {
        return None;
    }
    let rest = &trimmed[6..];
    let (frame_id, num_str) = rest.rsplit_once(":#")?;
    let frame_id = frame_id.trim();
    if frame_id.is_empty() || frame_id.chars().any(char::is_whitespace) {
        return None;
    }
    let node_id = num_str.trim().parse::<usize>().ok()?;
    if node_id >= 1 {
        Some((frame_id.to_string(), node_id))
    } else {
        None
    }
}

#[cfg(all(test, unix))]
mod publication_tests {
    use super::*;
    use crate::platform::{ProtectedWindow, WindowInfo};
    use std::sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    };

    #[test]
    fn replacement_revokes_inflight_permission_without_clearing_other_lanes() {
        let mut cache = FrameCache::new();
        let frame = ObserveFrame {
            frame_id: "same".into(),
            session: "one".into(),
            app_name: "synthetic".into(),
            pid: 12,
            window_id: 23,
            window_title: String::new(),
            url: None,
            window_bounds: Rect::default(),
            ts_ms: 1,
            nodes: vec![],
        };
        cache.insert(frame.clone());
        let token = Arc::new(());
        let protection = ProtectedWindow {
            pid: 11,
            window: 22,
            changed: Arc::new(AtomicU8::new(0)),
            lease: Arc::downgrade(&token),
            cancel: tokio_util::sync::CancellationToken::new(),
        };
        let entry = cache
            .frames
            .get_mut(&FrameCache::key("one", "same"))
            .unwrap();
        entry.publication = Some(Publication {
            alive: token,
            content: "raw".into(),
            bundle: None,
            background: true,
            claimed: false,
        });
        let target = WindowInfo {
            window_id: 23,
            pid: 12,
            is_on_screen: true,
            ..Default::default()
        };
        assert!(!cache.claim("other", "same", false));
        assert!(cache.claim("one", "same", false));
        assert!(!cache.claim("one", "same", false));
        assert!(!protection.permits(None, &target));
        assert!(!protection.permits(Some((11, 99)), &target));
        assert!(!protection.permits(Some((12, 23)), &target));
        cache.insert(ObserveFrame {
            session: "other".into(),
            ..frame.clone()
        });
        assert!(protection.permits(Some((11, 22)), &target));
        let stopped = ProtectedWindow {
            cancel: tokio_util::sync::CancellationToken::new(),
            ..protection.clone()
        };
        stopped.cancel.cancel();
        assert!(!stopped.permits(Some((11, 22)), &target));
        let drift = ProtectedWindow {
            changed: Arc::new(AtomicU8::new(0)),
            ..protection.clone()
        };
        drift.changed.store(5, Ordering::Release);
        assert!(!drift.permits(Some((11, 22)), &target));
        cache.insert(ObserveFrame {
            frame_id: "replacement".into(),
            ..frame
        });
        assert!(!protection.permits(Some((11, 22)), &target));
        assert!(cache.get_for_session("one", "same").is_some()); // still a diff baseline
    }
}
