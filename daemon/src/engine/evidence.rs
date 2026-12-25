//! Evidence for UI tasks. A planner summary is never a receipt.
use super::{
    dsl::DslCommand as Cmd,
    snapshot::{IndexedElement, Snapshot},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub pid: i32,
    pub window: u32,
    pub url: String,
}
impl Binding {
    pub fn of(s: &Snapshot) -> Self {
        Self {
            pid: s.app.pid,
            window: s.window.window_id,
            url: s.url.clone().unwrap_or_default(),
        }
    }
    pub fn douyin(&self) -> bool {
        reqwest::Url::parse(&self.url).ok().is_some_and(|u| {
            u.host_str()
                .is_some_and(|h| h == "douyin.com" || h.ends_with(".douyin.com"))
        })
    }
    pub fn creator(&self) -> bool {
        reqwest::Url::parse(&self.url).ok().is_some_and(|u| {
            u.origin().ascii_serialization() == "https://creator.douyin.com"
                && u.path().starts_with("/creator-micro/")
        })
    }
    pub fn video(&self) -> bool {
        let Ok(u) = reqwest::Url::parse(&self.url) else {
            return false;
        };
        if self.douyin() {
            if u.origin().ascii_serialization() != "https://www.douyin.com" {
                return false;
            }
            let valid = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
            let mut ids = u.query_pairs().filter(|(key, _)| key == "modal_id");
            return match ids.next() {
                Some((_, id)) => valid(&id) && ids.next().is_none(),
                None => u
                    .path()
                    .trim_end_matches('/')
                    .strip_prefix("/video/")
                    .is_some_and(valid),
            };
        }
        u.query_pairs()
            .any(|(key, v)| key == "modal_id" && !v.is_empty())
            || u.path()
                .split_once("/video/")
                .is_some_and(|(_, id)| !id.trim_matches('/').is_empty())
    }
}

fn any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|word| s.contains(word))
}
fn comment_label(label: &str) -> bool {
    let l = label.to_lowercase();
    any(
        &l,
        &[
            "评论",
            "首评",
            "comment",
            "说点什么",
            "说两句",
            "留下你的精彩",
            "友善发言",
        ],
    ) && !any(
        &l,
        &[
            "搜索", "search", "回复", "reply", "地址", "address", "弹幕", "私信", "danmaku",
            "message",
        ],
    )
}
fn comment_tab(s: &Snapshot) -> bool {
    s.elements
        .iter()
        .any(|e| e.role == "AXRadioButton" && e.selected && e.label == "评论")
        && s.elements
            .iter()
            .any(|e| e.role == "AXStaticText" && e.label.starts_with("全部评论"))
}
fn placeholder(s: &Snapshot) -> Option<&IndexedElement> {
    let b = Binding::of(s);
    if !b.douyin() || !b.video() || !comment_tab(s) || s.truncated || s.has_modal_dialog {
        return None;
    }
    let mut hints = s.elements.iter().filter(|e| {
        e.role == "AXStaticText"
            && e.label == "留下你的精彩评论吧"
            && e.enabled
            && !e.secure
            && !e.path.starts_with("ocr:")
            && e.bounds.is_some()
    });
    let hint = hints.next()?;
    hints.next().is_none().then_some(hint)
}
pub(super) fn reveal(s: &Snapshot) -> Option<Cmd> {
    if s.elements
        .iter()
        .any(|e| e.role == "AXTextArea" || (e.role == "AXTextField" && comment_label(&e.label)))
    {
        return None;
    }
    Some(Cmd::Invoke {
        target: format!("#{}", placeholder(s)?.id),
    })
}
// Douyin mounts a focused, unnamed contenteditable over its separate placeholder.
// A newline alone is NOT evidence of an empty draft. Require the visible hint
// inside this unique field on the selected comment tab before allowing a write.
fn covers_hint(s: &Snapshot, field: &IndexedElement) -> bool {
    let Some(hint) = placeholder(s) else {
        return false;
    };
    let (Some(a), Some(b)) = (hint.bounds, field.bounds) else {
        return false;
    };
    let (x, y) = a.center();
    b.contains_point(x, y) && hint.id + 1 == field.id
}
pub(super) fn empty(s: &Snapshot, e: &IndexedElement) -> bool {
    if e.label.is_empty() {
        return e.focused && matches!(e.value.as_deref(), Some("" | "\n")) && covers_hint(s, e);
    }
    e.value.as_deref() == Some("") || (e.value.is_none() && !Binding::of(s).douyin())
}
pub(super) fn editor(s: &Snapshot) -> Option<&IndexedElement> {
    let binding = Binding::of(s);
    if s.truncated && binding.douyin() {
        return None;
    }
    let rich = binding.douyin() && binding.video() && comment_tab(s) && !s.has_modal_dialog;
    let mut it = s.elements.iter().filter(|e| {
        e.enabled
            && !e.secure
            && !e.path.starts_with("ocr:")
            && ((comment_label(&e.label)
                && matches!(e.role.as_str(), "AXTextArea" | "AXTextField" | "AXComboBox"))
                || (rich && e.role == "AXTextArea" && e.label.is_empty()))
    });
    let field = it.next()?;
    if it.next().is_some() {
        return None;
    }
    if field.label.is_empty()
        && (!field.focused
            || field.bounds.is_none()
            || (field.value.as_deref().unwrap_or_default().trim().is_empty()
                && !covers_hint(s, field)))
    {
        return None;
    }
    Some(field)
}
fn unique_control(s: &Snapshot, labels: &[&str]) -> Option<String> {
    unique_id(s.elements.iter().filter(|e| {
        e.enabled
            && !e.secure
            && !e.path.starts_with("ocr:")
            && matches!(e.role.as_str(), "AXButton" | "AXLink")
            && labels.iter().any(|l| e.label.eq_ignore_ascii_case(l))
    }))
}
// The video overlay follows the entire creator feed in Chrome's AX tree.
// A narrow query traverses beyond the first screen without relying on OCR.
pub(super) const COMMENT_QUERY: &str =
    "评论|首评|说点什么|说两句|友善发言|comment|input|textarea|发送|send|dialog|弹幕|回复";
pub(super) const MANAGE_QUERY: &str = "内容管理|预览作品|搜索作品|暂无作品|dialog|抢首评|弹幕|评论";
pub(super) fn video_ready(s: &Snapshot, initial: &Binding) -> bool {
    let current = Binding::of(s);
    current.pid == initial.pid
        && current.window == initial.window
        && current.url != initial.url
        && current.video()
        && (!initial.douyin()
            || (current.douyin()
                && (panel_open(s)
                    || entry(s).is_some()
                    || s.elements
                        .iter()
                        .any(|e| e.role == "AXTextField" && e.label.contains("弹幕")))))
}

fn unique_id<'a>(mut els: impl Iterator<Item = &'a IndexedElement>) -> Option<String> {
    let first = els.next()?;
    els.next().is_none().then(|| format!("#{}", first.id))
}
fn management(s: &Snapshot) -> Option<String> {
    unique_id(s.elements.iter().filter(|e| {
        e.enabled
            && !e.secure
            && matches!(e.role.as_str(), "AXMenuItem" | "AXLink" | "AXButton")
            && e.label == "内容管理"
            && !e.path.starts_with("ocr:")
    }))
}
pub(super) fn preview(s: &Snapshot) -> Option<&IndexedElement> {
    // A disabled first item is not permission to open the second one.
    s.elements
        .iter()
        .find(|e| e.role == "AXButton" && e.label == "预览作品")
        .filter(|e| e.enabled && !e.secure && !e.path.starts_with("ocr:"))
}
pub(super) fn managed(s: &Snapshot) -> bool {
    let b = Binding::of(s);
    b.creator()
        && reqwest::Url::parse(&b.url)
            .is_ok_and(|u| u.path().trim_end_matches('/') == "/creator-micro/content/manage")
        && (preview(s).is_some() || s.elements.iter().any(|e| e.label == "暂无作品"))
}
pub(super) fn panel_open(s: &Snapshot) -> bool {
    editor(s).is_some() || comment_tab(s)
}
fn entry(s: &Snapshot) -> Option<String> {
    if panel_open(s) {
        return None;
    }
    let video = Binding::of(s);
    if s.truncated && video.douyin() {
        return None;
    }
    unique_id(s.elements.iter().filter(|e| {
        e.enabled
            && !e.secure
            && !e.path.starts_with("ocr:")
            && ((matches!(e.role.as_str(), "AXButton" | "AXLink")
                && (matches!(
                    e.label.as_str(),
                    "评论" | "打开评论区" | "评论区" | "抢首评"
                ) || e.label.eq_ignore_ascii_case("comments")))
                || (video.douyin()
                    && video.video()
                    && e.role == "AXStaticText"
                    && e.label == "抢首评"
                    && e.bounds.is_some_and(|r| r.width > 1. && r.height > 1.)))
    }))
}
fn short_request(g: &str) -> &str {
    let g = g
        .trim()
        .trim_end_matches(['。', '！', '!', '呀', '啊', '吧']);
    let g = g.strip_prefix("请").unwrap_or(g);
    let g = g.strip_prefix("帮我").unwrap_or(g);
    g.strip_prefix("打开")
        .or_else(|| g.strip_prefix("进入"))
        .map(|x| {
            x.strip_prefix("我的")
                .or_else(|| x.strip_prefix('我'))
                .unwrap_or(x)
        })
        .unwrap_or(g)
}
pub(super) fn literal(g: &str) -> Option<&str> {
    let text = [
        "填写评论：",
        "填入首评：",
        "写入评论框：",
        "填写评论:",
        "填入首评:",
    ]
    .iter()
    .find_map(|p| g.trim().strip_prefix(p))?
    .trim();
    (!text.is_empty() && !text.contains(['\n', '\r']) && text.chars().count() <= 500)
        .then_some(text)
}
pub(super) fn project_link(g: &str) -> Option<String> {
    let mut urls = g
        .split([' ', '，', ',', '。', '！', '、', '：', '\n', '\r', '\t'])
        .filter_map(|part| {
            part.split_once("https://")
                .map(|(_, s)| format!("https://{s}"))
        });
    let link = urls.next()?;
    let url = reqwest::Url::parse(&link).ok()?;
    (urls.next().is_none()
        && link.matches("https://").count() == 1
        && link.len() <= 500
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && link.is_ascii())
    .then_some(link)
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Goal {
    General,
    Manage,
    Continue,
    Video,
    Panel,
    Draft,
    Fill,
    Send,
}
impl Goal {
    pub fn parse(goal: &str) -> Self {
        let g = goal.trim().to_lowercase();
        match short_request(&g) {
            "内容管理" => return Self::Manage,
            "你倒是操作"
            | "继续操作"
            | "你倒是操作一下"
            | "继续刚才的操作"
            | "继续"
            | "写上去"
            | "填进去"
            | "填入草稿"
            | "写进去" => return Self::Continue,
            "第一个视频" | "首个视频" | "第一个作品" | "第一条视频" | "第一条作品" =>
            {
                return Self::Video;
            }
            _ => {}
        }
        if [
            "地址是",
            "项目地址是",
            "地址：",
            "项目地址：",
            "链接是",
            "链接：",
        ]
        .iter()
        .any(|k| g.starts_with(k))
            && g.contains("https://")
        {
            return Self::Continue;
        }
        if any(&g, &["评论", "首评", "comment"]) {
            if any(
                &g,
                &[
                    "仅草稿",
                    "只生成",
                    "只写草稿",
                    "禁止输入",
                    "不要输入",
                    "不操作",
                    "禁止点击",
                    "仅文案",
                    "draft only",
                ],
            ) {
                return Self::Draft;
            }
            if [
                "发送评论",
                "发布评论",
                "发送首评",
                "发布首评",
                "post comment",
                "send comment",
            ]
            .iter()
            .any(|k| g.starts_with(k))
                && !any(&g, &["不要", "别发", "不发", "don't", "do not"])
            {
                return Self::Send;
            }
            if any(
                &g,
                &[
                    "写上去",
                    "填入",
                    "填写",
                    "输入",
                    "写入",
                    "fill ",
                    "type ",
                    "fill评论",
                    "set ",
                ],
            ) {
                return Self::Fill;
            }
            if any(&g, &["文案", "草稿", "想一个", "想想", "draft", "suggest"]) {
                return Self::Draft;
            }
            if any(&g, &["写", "发", "贴", "write", "post"]) {
                return Self::Fill;
            }
            return Self::Panel;
        }
        if any(&g, &["第一个视频", "首个视频", "第一个作品", "first video"]) {
            return Self::Video;
        }
        Self::General
    }
    pub fn comment(self) -> bool {
        matches!(
            self,
            Self::Continue | Self::Panel | Self::Draft | Self::Fill | Self::Send
        )
    }
    pub fn shortcut(self, g: &str, s: &Snapshot) -> Option<Vec<Cmd>> {
        let invoke = |target| Some(vec![Cmd::Invoke { target }]);
        match self {
            Self::Manage if Binding::of(s).creator() => {
                if managed(s) {
                    Some(vec![])
                } else {
                    invoke(management(s)?)
                }
            }
            Self::Video
                if matches!(
                    short_request(g),
                    "第一个视频"
                        | "首个视频"
                        | "第一个作品"
                        | "第一条视频"
                        | "第一条作品"
                        | "open first video"
                ) =>
            {
                invoke(format!("#{}", preview(s)?.id))
            }
            Self::Panel if panel_open(s) => Some(vec![]),
            Self::Panel => invoke(entry(s)?),
            _ => None,
        }
    }
    pub fn permits(self, c: &Cmd, s: &Snapshot) -> bool {
        if matches!(self, Self::Video | Self::Manage) && c.mutates_ui() {
            let Cmd::Invoke { target } = c else {
                return false;
            };
            let Some(el) = s.find_by_label_or_id(target) else {
                return false;
            };
            let binding = Binding::of(s);
            if binding.douyin() && !binding.creator() {
                return false;
            }
            return (target == &format!("#{}", el.id) || target == &el.label)
                && match self {
                    Self::Manage => {
                        binding.creator() && management(s) == Some(format!("#{}", el.id))
                    }
                    _ => preview(s).is_some_and(|v| v.path == el.path),
                };
        }
        if !self.comment() || !c.mutates_ui() {
            return true;
        }
        match c {
            Cmd::Fill { target, value } | Cmd::Set { target, value }
                if matches!(self, Self::Fill | Self::Send) =>
            {
                !value.trim().is_empty()
                    && !value.contains(['\n', '\r'])
                    && editor(s).is_some_and(|e| {
                        (target == &e.label || target == &format!("#{}", e.id))
                            && s.find_by_label_or_id(target)
                                .is_some_and(|v| v.path == e.path)
                            && empty(s, e)
                    })
            }
            Cmd::Invoke { target } if self != Self::Draft => {
                let Some(el) = s.find_by_label_or_id(target) else {
                    return false;
                };
                if self == Self::Fill
                    && matches!(reveal(s),Some(Cmd::Invoke{target:t}) if t==*target)
                {
                    return true;
                }
                let control = if self == Self::Send && editor(s).is_some() {
                    if Binding::of(s).douyin() {
                        unique_control(s, &["发布评论"])
                    } else {
                        unique_control(s, &["发送", "发布评论", "Send"])
                    }
                } else {
                    entry(s)
                };
                control == Some(format!("#{}", el.id))
                    && (target == &el.label || target == &format!("#{}", el.id))
            }
            _ => false,
        }
    }
}

pub(super) fn current_target(cmd: &Cmd, old: &Snapshot, new: &Snapshot) -> bool {
    if Binding::of(old) != Binding::of(new) || old.has_modal_dialog != new.has_modal_dialog {
        return false;
    }
    match cmd {
        Cmd::Fill { target, .. }
        | Cmd::Set { target, .. }
        | Cmd::Check { target }
        | Cmd::Uncheck { target }
        | Cmd::Invoke { target }
        | Cmd::TypeTarget { target, .. }
        | Cmd::Focus {
            target: Some(target),
        } => {
            match (
                old.find_by_label_or_id(target),
                new.find_by_label_or_id(target),
            ) {
                (Some(a), Some(b)) => {
                    a.path == b.path
                        && a.role == b.role
                        && a.label == b.label
                        && a.value == b.value
                        && a.secure == b.secure
                        && b.enabled
                }
                (None, None) => old.frame == new.frame && !target.starts_with('#'),
                _ => false,
            }
        }
        _ => old.frame == new.frame && old.window.bounds == new.window.bounds,
    }
}
