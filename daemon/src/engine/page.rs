//! Read-only projection of the active web area. Never count toolbar text, OCR
//! hits, descendant buttons or hidden siblings as additional works.
use super::{journal::digest, snapshot::Snapshot};
use crate::platform::{AxNode, RawAxTree, Rect, macos_ocr::OcrObservation};
use serde::Serialize;
use std::time::{Duration, Instant};

pub(super) type Check<T> = Result<T, &'static str>;
fn nodes(root: &AxNode) -> Vec<&AxNode> {
    fn visit<'a>(n: &'a AxNode, v: &mut Vec<&'a AxNode>) {
        if n.is_secure() {
            return;
        }
        v.push(n);
        for child in &n.children {
            visit(child, v);
        }
    }
    let mut v = vec![];
    visit(root, &mut v);
    v
}
fn one<'a>(mut it: impl Iterator<Item = &'a AxNode>) -> Option<&'a AxNode> {
    let n = it.next()?;
    it.next().is_none().then_some(n)
}
fn label(n: &AxNode, text: &str) -> bool {
    n.effective_text().trim() == text
}
pub(super) fn within(r: Rect, b: Rect) -> bool {
    r.width > 0.
        && r.height > 0.
        && b.contains_point(r.x, r.y)
        && b.contains_point(r.x + r.width, r.y + r.height)
}
fn web(raw: &RawAxTree) -> Check<&AxNode> {
    if raw.truncated {
        return Err("truncated");
    }
    let all = nodes(&raw.root);
    if all.iter().any(|n| {
        matches!(
            n.role.as_str(),
            "AXSheet" | "AXDialog" | "AXPopover" | "AXMenu"
        )
    }) {
        return Err("overlay");
    }
    one(all.into_iter().filter(|n| n.role == "AXWebArea")).ok_or("web_area_ambiguous")
}
fn url(raw: &RawAxTree) -> Check<reqwest::Url> {
    let u = reqwest::Url::parse(raw.window.url.as_deref().ok_or("url_missing")?)
        .map_err(|_| "invalid_url")?;
    if u.origin().ascii_serialization() != "https://www.douyin.com"
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("unexpected_origin");
    }
    Ok(u)
}
fn id(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_owned())
}
pub(super) fn video(u: &reqwest::Url) -> Option<String> {
    if u.origin().ascii_serialization() != "https://www.douyin.com"
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    let path = u
        .path()
        .trim_end_matches('/')
        .strip_prefix("/video/")
        .and_then(id);
    let mut modal = u.query_pairs().filter(|(k, _)| k == "modal_id");
    if let Some((_, s)) = modal.next() {
        let value = id(&s)?;
        if modal.next().is_some()
            || path.as_ref().is_some_and(|p| p != &value)
            || (path.is_none() && u.path() != "/user/self")
        {
            return None;
        }
        return Some(value);
    }
    path
}
fn account(area: &AxNode) -> Check<String> {
    let mut ids = nodes(area)
        .into_iter()
        .filter(|n| n.role == "AXStaticText")
        .filter_map(|n| {
            n.effective_text()
                .replace('：', ":")
                .strip_prefix("抖音号:")
                .map(|s| s.trim().to_owned())
        })
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 64
                && v.chars().all(|c| c.is_alphanumeric() || "._-".contains(c))
        });
    let first = ids.next().ok_or("account_missing")?;
    if ids.next().is_some() {
        return Err("account_ambiguous");
    }
    Ok(digest(&first))
}
#[derive(Debug, Clone, Serialize)]
pub(super) struct Card {
    pub work_ref: String,
    pub pinned: bool,
    pub bounds: Rect,
    pub row: usize,
    pub column: usize,
    pub source: &'static str,
    pub role: &'static str,
    pub available: bool,
    #[serde(skip)]
    pub node: AxNode,
}
#[derive(Serialize)]
pub(super) struct Grid {
    pub window_id: u32,
    pub frame: String,
    pub candidates: Vec<Card>,
    pub ttl_ms: u64,
    #[serde(skip)]
    pub account: String,
    #[serde(skip)]
    at: Instant,
}
impl Grid {
    pub fn select(&self, position: usize, pinned: bool) -> Check<&Card> {
        if self.at.elapsed() > Duration::from_millis(self.ttl_ms) {
            return Err("expired");
        }
        let target = self
            .candidates
            .iter()
            .filter(|c| pinned || !c.pinned)
            .nth(position.checked_sub(1).ok_or("bad_position")?)
            .ok_or("need_scroll")?;
        if !target.available {
            return Err("partial_or_disabled");
        }
        Ok(target)
    }
    pub fn rebind(&self, original: &Card) -> Check<&Card> {
        let card = self
            .candidates
            .iter()
            .find(|c| c.work_ref == original.work_ref)
            .ok_or("work_disappeared")?;
        if !card.available
            || card.node.effective_text() != original.node.effective_text()
            || self.at.elapsed() > Duration::from_millis(self.ttl_ms)
        {
            return Err("work_changed");
        }
        Ok(card)
    }
}
pub(super) fn home_account(raw: &RawAxTree) -> Check<String> {
    let area = web(raw)?;
    let u = url(raw)?;
    if u.path().trim_end_matches('/') != "/user/self"
        || u.query_pairs().any(|(k, _)| k == "modal_id")
    {
        return Err("not_self_home");
    }
    if nodes(area)
        .iter()
        .any(|n| n.role == "AXList" && label(n, "全部评论"))
    {
        return Err("stale_panel");
    }
    account(area)
}
/// If the origin cannot be proven, only an exact selected tab offering a
/// native scroll-to-visible action is safe. Never send a PID-wide scroll.
pub(super) fn top_anchor(raw: &RawAxTree) -> Check<Option<(String, &AxNode)>> {
    let account = home_account(raw)?;
    if !raw
        .scroll_info
        .as_ref()
        .is_some_and(|s| s.can_scroll_up || s.vertical_pct.is_some_and(|v| v > 0))
    {
        return Ok(None);
    }
    let area = web(raw)?;
    let all = nodes(area);
    if !all
        .iter()
        .any(|n| n.role == "AXButton" && label(n, "编辑资料"))
    {
        return Err("home_unconfirmed");
    }
    let tab = one(all.into_iter().filter(|n| {
        n.enabled
            && n.selected
            && matches!(n.role.as_str(), "AXRadioButton" | "AXTab")
            && label(n, "作品")
            && n.actions.iter().any(|a| a == "AXScrollToVisible")
    }))
    .ok_or("not_at_top")?;
    Ok(Some((account, tab)))
}
pub(super) fn grid(raw: &RawAxTree, ocr: &[OcrObservation]) -> Check<Grid> {
    let area = web(raw)?;
    let owner = home_account(raw)?;
    let all = nodes(area);
    if !all
        .iter()
        .any(|n| n.role == "AXButton" && label(n, "编辑资料"))
        || !all.iter().any(|n| {
            n.selected && matches!(n.role.as_str(), "AXRadioButton" | "AXTab") && label(n, "作品")
        })
        || !all.iter().any(|n| label(n, "最新") || label(n, "最新发布"))
    {
        return Err("home_unconfirmed");
    }
    if raw
        .scroll_info
        .as_ref()
        .is_some_and(|s| s.can_scroll_up || s.vertical_pct.is_some_and(|v| v > 0))
    {
        return Err("not_at_top");
    }
    let list = one(all.iter().copied().filter(|n| {
        matches!(n.role.as_str(), "AXList" | "AXGrid" | "AXGroup") && label(n, "作品")
    }))
    .ok_or("grid_ambiguous")?;
    let region = list.bounds.ok_or("grid_bounds_missing")?;
    let win = raw.window.bounds;
    if !win.contains_point(region.x, region.y) {
        return Err("not_at_top");
    }
    let mut cards: Vec<Card> = vec![];
    for n in nodes(list) {
        if matches!(
            n.effective_text().as_str(),
            "加载中" | "正在加载" | "骨架屏"
        ) {
            return Err("loading");
        }
        if matches!(n.role.as_str(), "AXImage" | "AXButton")
            && !list
                .children
                .iter()
                .any(|c| c.role == "AXLink" && n.path.starts_with(&format!("{}.", c.path)))
            && !matches!(n.effective_text().as_str(), "广告" | "上传作品" | "草稿")
        {
            return Err("unidentified_card");
        }
        if n.role != "AXLink" || matches!(n.effective_text().as_str(), "广告" | "上传作品" | "草稿")
        {
            continue;
        }
        let children = nodes(n);
        if children.iter().any(|c| label(c, "广告")) {
            continue;
        }
        let work_ref = n
            .value
            .as_deref()
            .and_then(|s| reqwest::Url::parse(s).ok())
            .and_then(|u| video(&u))
            .ok_or("unidentified_card")?;
        let r = n.bounds.ok_or("missing_bounds")?;
        if let Some(prior) = cards.iter().find(|c| c.work_ref == work_ref) {
            if prior.bounds != r {
                return Err("duplicate_identity");
            }
            continue;
        }
        let ax_pin = children.iter().any(|c| label(c, "置顶"));
        let ocr_pin = ocr.iter().any(|o| {
            o.confidence >= 0.9 && o.text.trim() == "置顶" && within(o.bbox.to_screen_rect(win), r)
        });
        let available = within(r, win)
            && within(r, region)
            && n.enabled
            && n.actions.iter().any(|a| a == "AXPress")
            && !n.effective_text().is_empty();
        cards.push(Card {
            work_ref,
            pinned: ax_pin || ocr_pin,
            bounds: r,
            available,
            node: n.clone(),
            row: 0,
            column: 0,
            role: "AXLink",
            source: if ocr_pin { "AX+OCR" } else { "AX" },
        });
    }
    cards.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y));
    let mut start = 0;
    let mut row = 0;
    while start < cards.len() {
        let top = cards[start].bounds.y;
        let tolerance = (cards[start].bounds.height * 0.08).clamp(5., 14.);
        let end = start + cards[start..].partition_point(|c| c.bounds.y - top <= tolerance);
        cards[start..end].sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
        row += 1;
        for i in start..end {
            if i > start && cards[i - 1].bounds.x + cards[i - 1].bounds.width > cards[i].bounds.x {
                return Err("overlapping_cards");
            }
            cards[i].row = row;
            cards[i].column = i - start + 1;
        }
        start = end;
    }
    Ok(Grid {
        account: owner,
        window_id: raw.window.window_id,
        frame: Snapshot::from_raw(raw, None).frame,
        candidates: cards,
        ttl_ms: 1500,
        at: Instant::now(),
    })
}
pub(super) fn select<'a>(raw: &RawAxTree, g: &'a Grid, pos: usize, pin: bool) -> Check<&'a Card> {
    match g.select(pos, pin) {
        Err("need_scroll") if nodes(web(raw)?).iter().any(|n| label(n, "没有更多了")) => {
            Err("list_ended")
        }
        other => other,
    }
}
pub(super) fn detail<'a>(
    raw: &'a RawAxTree,
    owner: &str,
    work: &str,
    title: &str,
) -> Check<&'a AxNode> {
    let area = web(raw)?;
    if account(area)? != owner {
        return Err("account_changed");
    }
    if video(&url(raw)?).as_deref() != Some(work) {
        return Err("wrong_detail");
    }
    if one(nodes(area)
        .into_iter()
        .filter(|n| n.role == "AXHeading" && digest(&n.effective_text()) == title))
    .is_none()
    {
        return Err("heading_unconfirmed");
    }
    Ok(area)
}
pub(super) fn panel(area: &AxNode) -> Check<Result<&AxNode, &AxNode>> {
    let all = nodes(area);
    let panels: Vec<_> = all
        .iter()
        .copied()
        .filter(|n| n.role == "AXList" && label(n, "全部评论"))
        .collect();
    let selected = all.iter().any(|n| n.selected && label(n, "评论"));
    if panels.len() == 1 && selected {
        return Ok(Ok(panels[0]));
    }
    if selected || !panels.is_empty() {
        return Err("partial_panel");
    }
    let button = one(all.into_iter().filter(|n| {
        n.role == "AXButton"
            && n.enabled
            && label(n, "评论")
            && n.actions.iter().any(|a| a == "AXPress")
    }))
    .ok_or("comment_entry_ambiguous")?;
    Ok(Err(button))
}
pub(super) fn comments(list: &AxNode, author: &str, hint: &str) -> Check<(usize, Vec<String>)> {
    let mut rows = 0;
    let mut matches = vec![];
    let mut seen = std::collections::HashSet::new();
    for row in &list.children {
        if row.role != "AXRow" || !label(row, "评论") {
            continue;
        }
        rows += 1;
        let texts: Vec<_> = row
            .children
            .iter()
            .filter(|c| c.role == "AXStaticText" && !c.is_secure())
            .map(AxNode::effective_text)
            .collect();
        if texts.len() < 2
            || !row
                .children
                .iter()
                .any(|n| n.role == "AXButton" && label(n, "回复"))
        {
            return Err("incomplete_row");
        }
        if texts[0] != author {
            continue;
        }
        if texts[1].ends_with("...") || texts[1].ends_with('…') {
            return Err("truncated_comment");
        }
        if texts[1].contains(hint) {
            let key = row
                .value
                .as_deref()
                .and_then(id)
                .or_else(|| {
                    texts
                        .get(2)
                        .filter(|v| !v.is_empty())
                        .map(|time| digest(&format!("{author}\0{}\0{time}", texts[1])))
                })
                .ok_or("comment_id_missing")?;
            if !seen.insert(key.clone()) {
                return Err("duplicate_comment_id");
            }
            matches.push(key);
        }
    }
    Ok((rows, matches))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(key: &str) -> Card {
        Card {
            work_ref: key.into(),
            pinned: key == "A",
            bounds: Rect::default(),
            row: 1,
            column: 1,
            source: "AX",
            role: "AXLink",
            available: true,
            node: AxNode::default(),
        }
    }
    #[test]
    fn keeps_bound_identity_after_reorder_and_expires() {
        let mut g = Grid {
            account: "self".into(),
            window_id: 1,
            frame: "1".into(),
            ttl_ms: 1500,
            at: Instant::now(),
            candidates: ["A", "B", "C", "D"].map(card).to_vec(),
        };
        let c = g.select(3, true).unwrap().clone();
        assert_eq!(c.work_ref, "C");
        assert_eq!(g.select(3, false).unwrap().work_ref, "D");
        g.candidates.swap(0, 2);
        assert_eq!(g.rebind(&c).unwrap().work_ref, "C");
        g.candidates[0].available = false;
        assert!(g.rebind(&c).is_err());
        g.candidates.remove(0);
        assert!(g.rebind(&c).is_err());
        g.at -= Duration::from_secs(3);
        assert!(g.select(1, true).is_err());
    }
    #[test]
    fn reject_multiple_and_conflicting_ids() {
        for url in [
            "https://www.douyin.com/user/self?modal_id=1&modal_id=1",
            "https://www.douyin.com/video/1?modal_id=2",
            "https://www.douyin.com.example.org/video/1",
        ] {
            assert!(video(&reqwest::Url::parse(url).unwrap()).is_none())
        }
    }
}
