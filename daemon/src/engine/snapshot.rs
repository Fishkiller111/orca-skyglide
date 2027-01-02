use crate::platform::macos_ocr::OcrMatch;
use crate::platform::{
    AppInfo, AxNode, QueryMatcher, RawAxTree, Rect, ScrollInfo, WindowInfo,
    extract_browser_url_from_ax_tree, extract_menus_from_ax_node, extract_scroll_info_from_ax_tree,
    has_meaningful_web_action, is_browser_app,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedElement {
    pub id: usize,
    pub path: String,
    pub role: String,
    pub short_role: String,
    pub label: String,
    pub value: Option<String>,
    pub enabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub secure: bool,
    pub bounds: Option<Rect>,
    pub actions: Vec<String>,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedTable {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub frame: String,
    pub app: AppInfo,
    pub window: WindowInfo,
    pub elements: Vec<IndexedElement>,
    pub compact_text: String,
    pub node_count: usize,
    pub interactive_count: usize,
    pub truncated: bool,
    pub has_modal_dialog: bool,
    pub tables: Vec<ExtractedTable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_info: Option<ScrollInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_windows_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDiff {
    pub changed: bool,
    pub prev_frame: String,
    pub next_frame: String,
    pub added_lines: Vec<String>,
    pub removed_lines: Vec<String>,
    pub modal_appeared: bool,
}

// Compact text omits AX paths. Two different controls can have the same
// displayed number and label. Never let the newer one overwrite the old handle.
fn frame_id(text: &str, elements: &[IndexedElement]) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(text.as_bytes());
    for el in elements {
        hash.update(&(el.path.len() as u64).to_le_bytes());
        hash.update(el.path.as_bytes());
        hash.update(&(el.role.len() as u64).to_le_bytes());
        hash.update(el.role.as_bytes());
    }
    hash.finalize().to_hex()[..16].to_string()
}

impl Snapshot {
    pub fn from_raw(raw: &RawAxTree, query: Option<&str>) -> Self {
        let mut elements = Vec::new();
        let mut tables = Vec::new();
        let mut has_modal_dialog = false;

        collect_pruned_modal_first(
            &raw.root,
            0,
            &mut elements,
            &mut tables,
            &mut has_modal_dialog,
        );

        let scroll_info = raw
            .scroll_info
            .clone()
            .or_else(|| extract_scroll_info_from_ax_tree(&raw.root, raw.window.bounds));
        let mut menus = raw.menus.clone();
        if menus.is_empty() {
            extract_menus_from_ax_node(&raw.root, &mut menus);
        }
        let other_windows_count = raw.other_windows_count.filter(|&n| n > 0);
        let url = raw.window.url.clone().or_else(|| {
            if is_browser_app(&raw.app.name, raw.app.bundle_id.as_deref()) {
                extract_browser_url_from_ax_tree(&raw.root)
            } else {
                None
            }
        });
        let mut window_out = raw.window.clone();
        if window_out.url.is_none() && url.is_some() {
            window_out.url = url.clone();
        }

        let matcher = QueryMatcher::compile(query);

        let filtered_elements: Vec<IndexedElement> = if let Some(ref m) = matcher {
            elements
                .into_iter()
                .filter(|el| {
                    m.matches_fields(
                        &el.short_role,
                        Some(&el.label),
                        None,
                        if el.secure { None } else { el.value.as_deref() },
                        None,
                    )
                })
                .collect()
        } else {
            elements
        };

        let mut lines = Vec::with_capacity(filtered_elements.len() + 3);
        let mut header = format!(
            "APP \"{}\" [pid={}] WIN \"{}\" [id={} {:.0}x{:.0}]",
            escape_inline(&raw.app.name),
            raw.app.pid,
            escape_inline(&raw.window.title),
            raw.window.window_id,
            raw.window.bounds.width,
            raw.window.bounds.height
        );
        if let Some(ref u) = url {
            header.push_str(&format!(
                " URL \"{}\"",
                escape_inline(&truncate_str(u, 200))
            ));
        }
        if let Some(others) = other_windows_count {
            header.push_str(&format!(
                " (+{others} other window{})",
                if others == 1 { "" } else { "s" }
            ));
        }
        if has_modal_dialog {
            header.push_str(" [MODAL]");
        }
        lines.push(header);
        if let Some(scroll_line) = scroll_info.as_ref().and_then(ScrollInfo::format_summary) {
            lines.push(scroll_line);
        }

        let mut interactive_count = 0usize;
        for el in &filtered_elements {
            if is_interactive_role(&el.role) {
                interactive_count += 1;
            }
            lines.push(format_indexed_element_line(el));
        }

        let compact_text = lines.join("\n");
        let frame = frame_id(&compact_text, &filtered_elements);

        Self {
            frame,
            app: raw.app.clone(),
            window: window_out,
            elements: filtered_elements,
            compact_text,
            node_count: raw.node_count,
            interactive_count,
            truncated: raw.truncated,
            has_modal_dialog,
            tables,
            scroll_info,
            menus,
            other_windows_count,
            url,
        }
    }

    pub fn modal_title(&self) -> Option<String> {
        if !self.has_modal_dialog {
            return None;
        }
        self.elements
            .iter()
            .find(|e| {
                matches!(
                    e.role.as_str(),
                    "AXSheet" | "AXDialog" | "AXPopover" | "AXMenu"
                ) && !e.label.trim().is_empty()
            })
            .map(|e| e.label.clone())
            .or_else(|| {
                // Fallback to first static text inside modal if dialog itself has no title
                self.elements
                    .iter()
                    .find(|e| e.role == "AXStaticText" && !e.label.trim().is_empty())
                    .map(|e| e.label.clone())
            })
    }

    pub fn append_ocr_matches(&mut self, matches: &[OcrMatch]) {
        if matches.is_empty() {
            return;
        }
        let mut lines: Vec<String> = if self.compact_text.is_empty() {
            Vec::new()
        } else {
            vec![self.compact_text.clone()]
        };
        for (idx, m) in matches.iter().enumerate() {
            let ocr_idx = idx + 1;
            lines.push(format!(
                "#ocr{} text \"{}\" [ocr @({:.0},{:.0})]",
                ocr_idx,
                escape_inline(&m.matched_text),
                m.center_x,
                m.center_y
            ));
        }
        self.compact_text = lines.join("\n");
        self.frame = frame_id(&self.compact_text, &self.elements);
    }

    pub fn is_ax_sparse(&self) -> bool {
        self.interactive_count == 0 && self.elements.len() <= 2
    }

    pub fn find_by_label_or_id(&self, selector: &str) -> Option<&IndexedElement> {
        let trimmed = selector.trim();
        if let Some(num_str) = trimmed.strip_prefix('#')
            && let Ok(id) = num_str.parse::<usize>()
        {
            return self.elements.iter().find(|e| e.id == id);
        }

        let is_clickable_interactive = |el: &IndexedElement| -> bool {
            is_interactive_role(&el.role) || has_meaningful_web_action(&el.actions)
        };
        let has_visible_bounds = |el: &IndexedElement| -> bool {
            el.bounds.is_some_and(|b| b.width > 1.0 && b.height > 1.0)
        };

        let lower = trimmed.to_ascii_lowercase();
        // 1. Exact raw label match (interactive + visible preferred, then AXStaticText/AXGroup)
        if let Some(el) = self.elements.iter().find(|e| {
            e.label.to_ascii_lowercase() == lower
                && is_clickable_interactive(e)
                && has_visible_bounds(e)
        }) {
            return Some(el);
        }
        if let Some(el) = self
            .elements
            .iter()
            .find(|e| e.label.to_ascii_lowercase() == lower && is_clickable_interactive(e))
        {
            return Some(el);
        }
        if let Some(el) = self
            .elements
            .iter()
            .find(|e| e.label.to_ascii_lowercase() == lower && has_visible_bounds(e))
        {
            return Some(el);
        }
        if let Some(el) = self
            .elements
            .iter()
            .find(|e| e.label.to_ascii_lowercase() == lower)
        {
            return Some(el);
        }

        // 2. Ranked fuzzy / bilingual-alias / edition-normalized scoring (interactive preferred)
        let mut best: Option<(u32, u32, &IndexedElement)> = None;
        for el in &self.elements {
            let base = crate::platform::score_app_name(&el.label, trimmed);
            if base == 0 {
                continue;
            }
            let interactive_bonus = if is_clickable_interactive(el) { 50 } else { 0 };
            let visible_bonus = if has_visible_bounds(el) { 15 } else { 0 };
            let total = base + interactive_bonus + visible_bonus;
            if best
                .is_none_or(|(b_tot, b_base, _)| total > b_tot || (total == b_tot && base > b_base))
            {
                best = Some((total, base, el));
            }
        }
        if let Some((_, _, el)) = best {
            return Some(el);
        }

        // 3. Raw substring label match fallback (handles short 1-2 char labels; prefer
        // interactive + visible + tighter/shorter labels over long sentences)
        if let Some(el) = self
            .elements
            .iter()
            .filter(|e| e.label.to_ascii_lowercase().contains(&lower))
            .min_by_key(|e| {
                (
                    !is_clickable_interactive(e),
                    !has_visible_bounds(e),
                    e.label.chars().count(),
                )
            })
        {
            return Some(el);
        }

        // 4. Value match
        self.elements
            .iter()
            .filter(|e| {
                e.value
                    .as_deref()
                    .is_some_and(|v| v.to_ascii_lowercase().contains(&lower))
            })
            .min_by_key(|e| {
                (
                    !is_clickable_interactive(e),
                    !has_visible_bounds(e),
                    e.value.as_deref().map_or(usize::MAX, |v| v.chars().count()),
                )
            })
    }

    pub fn find_editable_text_area(&self) -> Option<&IndexedElement> {
        self.elements
            .iter()
            .find(|e| matches!(e.role.as_str(), "AXTextArea" | "AXTextField") && !e.secure)
    }

    pub fn diff(&self, next: &Snapshot) -> SnapshotDiff {
        let prev_set: HashSet<&str> = self.compact_text.lines().collect();
        let next_set: HashSet<&str> = next.compact_text.lines().collect();

        let added_lines: Vec<String> = next
            .compact_text
            .lines()
            .filter(|l| !prev_set.contains(*l))
            .map(ToString::to_string)
            .collect();
        let removed_lines: Vec<String> = self
            .compact_text
            .lines()
            .filter(|l| !next_set.contains(*l))
            .map(ToString::to_string)
            .collect();

        SnapshotDiff {
            changed: self.frame != next.frame,
            prev_frame: self.frame.clone(),
            next_frame: next.frame.clone(),
            added_lines,
            removed_lines,
            modal_appeared: !self.has_modal_dialog && next.has_modal_dialog,
        }
    }

    pub fn contains_text(&self, needle: &str) -> bool {
        let lower = needle.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return true;
        }
        self.compact_text.to_ascii_lowercase().contains(&lower)
    }
}

fn is_modal_or_popup_node(node: &AxNode) -> bool {
    matches!(node.role.as_str(), "AXSheet" | "AXDialog" | "AXPopover")
        || matches!(
            node.subrole.as_deref(),
            Some("AXDialog" | "AXSystemDialog" | "AXFloatingWindow")
        )
        || (node.role == "AXMenu"
            && (node.path.starts_with("popup")
                || node.path.starts_with("appmenu")
                || node.path.starts_with("sheet")))
}

fn subtree_contains_modal(node: &AxNode, depth: usize) -> bool {
    if is_modal_or_popup_node(node) {
        return true;
    }
    if depth >= 3 {
        return false;
    }
    node.children
        .iter()
        .any(|c| subtree_contains_modal(c, depth + 1))
}

fn collect_pruned_modal_first(
    root: &AxNode,
    depth: usize,
    out: &mut Vec<IndexedElement>,
    tables: &mut Vec<ExtractedTable>,
    has_modal_dialog: &mut bool,
) {
    if is_modal_or_popup_node(root) {
        *has_modal_dialog = true;
    }
    if root.role == "AXTable" {
        let table = extract_table(root);
        if !table.rows.is_empty() {
            tables.push(table);
        }
    }
    let label = root.effective_text();
    let keep = should_keep_node(root, &label, depth);
    let next_depth = if keep {
        let id = out.len() + 1;
        out.push(IndexedElement {
            id,
            path: root.path.clone(),
            role: root.role.clone(),
            short_role: short_role_name(&root.role).to_string(),
            label,
            value: root.value.clone(),
            enabled: root.enabled,
            focused: root.focused,
            selected: root.selected,
            secure: root.is_secure(),
            bounds: root.bounds,
            actions: root.actions.clone(),
            depth,
        });
        depth + 1
    } else {
        depth
    };

    // Surface attached sheets, modals, popovers, and open context menus FIRST!
    let mut modal_children = Vec::new();
    let mut normal_children = Vec::new();
    for child in &root.children {
        if subtree_contains_modal(child, 0) {
            modal_children.push(child);
        } else {
            normal_children.push(child);
        }
    }
    for child in modal_children {
        collect_pruned(child, next_depth, out, tables, has_modal_dialog);
    }
    for child in normal_children {
        collect_pruned(child, next_depth, out, tables, has_modal_dialog);
    }
}

fn collect_pruned(
    node: &AxNode,
    depth: usize,
    out: &mut Vec<IndexedElement>,
    tables: &mut Vec<ExtractedTable>,
    has_modal_dialog: &mut bool,
) {
    if is_modal_or_popup_node(node) {
        *has_modal_dialog = true;
    }

    if node.role == "AXTable" {
        let table = extract_table(node);
        if !table.rows.is_empty() {
            tables.push(table);
        }
    }

    let label = node.effective_text();
    let keep = should_keep_node(node, &label, depth);
    let next_depth = if keep {
        let id = out.len() + 1;
        out.push(IndexedElement {
            id,
            path: node.path.clone(),
            role: node.role.clone(),
            short_role: short_role_name(&node.role).to_string(),
            label,
            value: node.value.clone(),
            enabled: node.enabled,
            focused: node.focused,
            selected: node.selected,
            secure: node.is_secure(),
            bounds: node.bounds,
            actions: node.actions.clone(),
            depth,
        });
        depth + 1
    } else {
        // Collapse pure layout containers without increasing indentation.
        depth
    };

    for child in &node.children {
        collect_pruned(child, next_depth, out, tables, has_modal_dialog);
    }
}

fn extract_table(table_node: &AxNode) -> ExtractedTable {
    let mut rows = Vec::new();
    for child in &table_node.children {
        if child.role == "AXRow" {
            let mut cells = Vec::new();
            collect_row_cells(child, &mut cells);
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
    }
    ExtractedTable {
        name: table_node.display_label(),
        rows,
    }
}

fn collect_row_cells(node: &AxNode, cells: &mut Vec<String>) {
    if node.role == "AXStaticText" || node.role == "AXTextField" {
        if let Some(v) = node.value.as_deref() {
            let t = v.trim();
            if !t.is_empty() {
                cells.push(t.to_string());
                return;
            }
        }
        let l = node.display_label();
        if !l.is_empty() {
            cells.push(l);
            return;
        }
    }
    for c in &node.children {
        collect_row_cells(c, cells);
    }
}

fn should_keep_node(node: &AxNode, label: &str, depth: usize) -> bool {
    if is_interactive_role(&node.role) {
        return true;
    }
    if matches!(
        node.role.as_str(),
        "AXDialog" | "AXSheet" | "AXPopover" | "AXMenu" | "AXTable" | "AXRow"
    ) {
        return true;
    }
    if node.role == "AXStaticText" {
        return !label.is_empty() || node.value.as_deref().is_some_and(|v| !v.trim().is_empty());
    }
    // Keep child AXWindow entries (e.g. Screen window map or nested sheets), collapse root AXWindow.
    if node.role == "AXWindow" {
        return depth > 0 && !label.is_empty();
    }
    // Pure layout containers (AXGroup, AXSplitGroup, AXScrollArea) are collapsed
    // unless they carry an explicit non-empty label.
    !label.is_empty()
}

pub fn format_indexed_element_line(el: &IndexedElement) -> String {
    let indent = "  ".repeat(el.depth.min(8));
    let mut flags = Vec::new();
    if !el.enabled {
        flags.push("disabled");
    }
    if el.focused {
        flags.push("focused");
    }
    if el.selected {
        flags.push("selected");
    }
    if el.secure {
        flags.push("secure");
    }
    let flag_str = if flags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", flags.join(","))
    };
    let val_str = match (&el.value, el.secure) {
        (_, true) => " = <redacted>".to_string(),
        (Some(v), false)
            if !v.is_empty() && !(el.role == "AXStaticText" && v.trim() == el.label.trim()) =>
        {
            let clipped = truncate_str(v, 160);
            format!(" = \"{}\"", escape_inline(&clipped))
        }
        _ => String::new(),
    };
    format!(
        "{indent}#{} {} \"{}\"{}{}",
        el.id,
        el.short_role,
        escape_inline(&el.label),
        val_str,
        flag_str
    )
}

pub fn is_interactive_role(role: &str) -> bool {
    matches!(
        role,
        "AXButton"
            | "AXDockItem"
            | "AXCheckBox"
            | "AXRadioButton"
            | "AXTextField"
            | "AXSecureTextField"
            | "AXTextArea"
            | "AXPopUpButton"
            | "AXComboBox"
            | "AXMenuButton"
            | "AXMenuBarItem"
            | "AXMenuItem"
            | "AXLink"
            | "AXSlider"
            | "AXTab"
            | "AXIncrementor"
    )
}

pub(crate) fn short_role_name(role: &str) -> &str {
    match role {
        "AXButton" => "btn",
        "AXDockItem" => "dock-item",
        "AXCheckBox" => "chk",
        "AXRadioButton" => "radio",
        "AXTextField" => "input",
        "AXSecureTextField" => "secret",
        "AXTextArea" => "textarea",
        "AXStaticText" => "text",
        "AXPopUpButton" => "select",
        "AXComboBox" => "combo",
        "AXMenuBar" => "menubar",
        "AXMenuBarItem" => "menubar-item",
        "AXMenu" => "menu",
        "AXMenuItem" => "menuitem",
        "AXTable" => "table",
        "AXRow" => "row",
        "AXDialog" | "AXSheet" => "dialog",
        "AXPopover" => "popover",
        "AXWindow" => "window",
        "AXLink" => "link",
        "AXTabGroup" => "tabs",
        other => other.strip_prefix("AX").unwrap_or(other),
    }
}

fn escape_inline(s: &str) -> String {
    s.replace('\n', "\\n").replace('"', "\\\"")
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}
