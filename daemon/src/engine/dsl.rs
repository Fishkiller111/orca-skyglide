use crate::engine::frame_cache::parse_frame_node_ref;
use crate::platform::{KeyChord, validate_launch_url};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DslError {
    #[error("empty command line")]
    Empty,
    #[error("unterminated quoted string")]
    UnterminatedQuote,
    #[error("unknown DSL verb: {0}")]
    UnknownVerb(String),
    #[error("invalid arguments for `{verb}`: {reason}")]
    InvalidArgs { verb: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "kebab-case")]
pub enum DslCommand {
    Fill {
        target: String,
        value: String,
    },
    Check {
        target: String,
    },
    Uncheck {
        target: String,
    },
    Find {
        query: String,
    },
    Menu {
        path: Vec<String>,
    },
    Invoke {
        target: String,
    },
    Click {
        x: u16,
        y: u16,
        kind: ClickSpec,
    },
    ClickMark {
        mark_id: usize,
        kind: ClickSpec,
    },
    ClickFrameNode {
        frame_id: String,
        node_id: usize,
        kind: ClickSpec,
    },
    Move {
        x: u16,
        y: u16,
    },
    MoveMark {
        mark_id: usize,
    },
    MoveFrameNode {
        frame_id: String,
        node_id: usize,
    },
    MoveTarget {
        target: String,
    },
    Launch {
        app: String,
    },
    OpenUrl {
        app: Option<String>,
        url: String,
    },
    Hold {
        x: u16,
        y: u16,
        ms: u64,
    },
    Drag {
        x1: u16,
        y1: u16,
        x2: u16,
        y2: u16,
    },
    Scroll {
        x: u16,
        y: u16,
        dx: i32,
        dy: i32,
    },
    Type {
        text: String,
    },
    TypeTarget {
        target: String,
        text: String,
    },
    Paste {
        text: String,
    },
    PasteJson {
        json: String,
    },
    Set {
        target: String,
        value: String,
    },
    Key {
        chord: String,
    },
    ReplaceLines {
        old_line: String,
        new_line: String,
    },
    Focus {
        target: Option<String>,
    },
    Wait {
        ms: u64,
        expect: Option<String>,
    },
    WaitFor {
        pattern: String,
        timeout_ms: u64,
    },
    Expect {
        text: String,
    },
    Vision,
    Refresh,
    Done {
        summary: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickSpec {
    Single,
    Double,
    Right,
}

impl DslCommand {
    pub fn is_terminal_burst(&self) -> bool {
        matches!(self, Self::Refresh | Self::Vision | Self::Done { .. })
    }

    pub fn mutates_ui(&self) -> bool {
        !matches!(
            self,
            Self::Find { .. }
                | Self::Wait { .. }
                | Self::WaitFor { .. }
                | Self::Expect { .. }
                | Self::Vision
                | Self::Refresh
                | Self::Done { .. }
                | Self::Move { .. }
                | Self::MoveMark { .. }
                | Self::MoveFrameNode { .. }
                | Self::MoveTarget { .. }
        )
    }

    pub fn verb_name(&self) -> &'static str {
        match self {
            Self::Fill { .. } => "fill",
            Self::Check { .. } => "check",
            Self::Uncheck { .. } => "uncheck",
            Self::Find { .. } => "find",
            Self::Menu { .. } => "menu",
            Self::Invoke { .. } => "invoke",
            Self::Click { .. } | Self::ClickMark { .. } | Self::ClickFrameNode { .. } => "click",
            Self::Move { .. }
            | Self::MoveMark { .. }
            | Self::MoveFrameNode { .. }
            | Self::MoveTarget { .. } => "move",
            Self::Launch { .. } => "launch",
            Self::OpenUrl { .. } => "open_url",
            Self::Hold { .. } => "hold",
            Self::Drag { .. } => "drag",
            Self::Scroll { .. } => "scroll",
            Self::Type { .. } | Self::TypeTarget { .. } => "type",
            Self::Paste { .. } => "paste",
            Self::PasteJson { .. } => "paste-json",
            Self::Set { .. } => "set",
            Self::Key { .. } => "key",
            Self::ReplaceLines { .. } => "replace-lines",
            Self::Focus { .. } => "focus",
            Self::Wait { .. } => "wait",
            Self::WaitFor { .. } => "wait_for",
            Self::Expect { .. } => "expect",
            Self::Vision => "vision",
            Self::Refresh => "refresh",
            Self::Done { .. } => "done",
        }
    }
}

pub fn parse_dsl_line(raw: &str) -> Result<DslCommand, DslError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("```") {
        return Err(DslError::Empty);
    }

    let tokens = tokenize(trimmed)?;
    if tokens.is_empty() {
        return Err(DslError::Empty);
    }

    let verb = tokens[0].to_ascii_lowercase();
    let args = &tokens[1..];

    match verb.as_str() {
        "fill" => {
            ensure_len(&verb, args, 2)?;
            Ok(DslCommand::Fill {
                target: args[0].clone(),
                value: args[1].clone(),
            })
        }
        "set" => {
            ensure_len(&verb, args, 2)?;
            Ok(DslCommand::Set {
                target: args[0].clone(),
                value: args[1].clone(),
            })
        }
        "check" => {
            ensure_len(&verb, args, 1)?;
            Ok(DslCommand::Check {
                target: args[0].clone(),
            })
        }
        "uncheck" => {
            ensure_len(&verb, args, 1)?;
            Ok(DslCommand::Uncheck {
                target: args[0].clone(),
            })
        }
        "find" => {
            if args.is_empty() {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected search query".to_string(),
                });
            }
            Ok(DslCommand::Find {
                query: args.join(" "),
            })
        }
        "menu" => {
            if args.is_empty() {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected at least one menu item".to_string(),
                });
            }
            Ok(DslCommand::Menu {
                path: args.to_vec(),
            })
        }
        "invoke" | "press" => {
            ensure_len(&verb, args, 1)?;
            Ok(DslCommand::Invoke {
                target: args[0].clone(),
            })
        }
        "click" => parse_click_cmd(&verb, args, ClickSpec::Single),
        "double" | "dblclick" => parse_click_cmd(&verb, args, ClickSpec::Double),
        "right" | "rightclick" => parse_click_cmd(&verb, args, ClickSpec::Right),
        "move" | "hover" => parse_move_cmd(&verb, args),
        "open" | "launch" => {
            if args.is_empty() {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected application name or path".to_string(),
                });
            }
            Ok(DslCommand::Launch {
                app: args.join(" "),
            })
        }
        "open_url" | "open-url" => {
            if args.len() == 1 {
                let valid_url =
                    validate_launch_url(&args[0]).map_err(|e| DslError::InvalidArgs {
                        verb: verb.clone(),
                        reason: e.to_string(),
                    })?;
                Ok(DslCommand::OpenUrl {
                    app: None,
                    url: valid_url,
                })
            } else if args.len() == 2 {
                let app_name = args[0].trim();
                if app_name.is_empty() || app_name.starts_with('-') {
                    return Err(DslError::InvalidArgs {
                        verb,
                        reason: "application name must be non-empty and cannot start with `-`"
                            .to_string(),
                    });
                }
                let valid_url =
                    validate_launch_url(&args[1]).map_err(|e| DslError::InvalidArgs {
                        verb: verb.clone(),
                        reason: e.to_string(),
                    })?;
                Ok(DslCommand::OpenUrl {
                    app: Some(app_name.to_string()),
                    url: valid_url,
                })
            } else {
                Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected `open_url \"<url>\"` or `open_url \"<App>\" \"<url>\"`"
                        .to_string(),
                })
            }
        }
        "hold" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected x y [ms]".to_string(),
                });
            }
            let x = parse_coord(&verb, &args[0])?;
            let y = parse_coord(&verb, &args[1])?;
            let ms = if args.len() == 3 {
                args[2].parse::<u64>().map_err(|_| DslError::InvalidArgs {
                    verb: verb.clone(),
                    reason: format!("invalid hold ms: {}", args[2]),
                })?
            } else {
                500
            };
            Ok(DslCommand::Hold { x, y, ms })
        }
        "drag" => {
            ensure_len(&verb, args, 4)?;
            Ok(DslCommand::Drag {
                x1: parse_coord(&verb, &args[0])?,
                y1: parse_coord(&verb, &args[1])?,
                x2: parse_coord(&verb, &args[2])?,
                y2: parse_coord(&verb, &args[3])?,
            })
        }
        "scroll" => {
            if args.len() == 2 {
                // scroll dx dy at window center (500, 500)
                let dx = parse_i32(&verb, &args[0])?;
                let dy = parse_i32(&verb, &args[1])?;
                Ok(DslCommand::Scroll {
                    x: 500,
                    y: 500,
                    dx,
                    dy,
                })
            } else if args.len() == 4 {
                Ok(DslCommand::Scroll {
                    x: parse_coord(&verb, &args[0])?,
                    y: parse_coord(&verb, &args[1])?,
                    dx: parse_i32(&verb, &args[2])?,
                    dy: parse_i32(&verb, &args[3])?,
                })
            } else {
                Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected `scroll dx dy` or `scroll x y dx dy`".to_string(),
                })
            }
        }
        "type" => {
            if args.len() == 1 {
                Ok(DslCommand::Type {
                    text: args[0].clone(),
                })
            } else if args.len() == 2 {
                Ok(DslCommand::TypeTarget {
                    target: args[0].clone(),
                    text: args[1].clone(),
                })
            } else {
                Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected `type \"<text>\"` or `type <target> \"<text>\"`".to_string(),
                })
            }
        }
        "paste" => {
            ensure_len(&verb, args, 1)?;
            Ok(DslCommand::Paste {
                text: args[0].clone(),
            })
        }
        "paste-json" => {
            ensure_len(&verb, args, 1)?;
            serde_json::from_str::<serde_json::Value>(&args[0]).map_err(|e| {
                DslError::InvalidArgs {
                    verb: verb.clone(),
                    reason: format!("invalid JSON payload: {e}"),
                }
            })?;
            Ok(DslCommand::PasteJson {
                json: args[0].clone(),
            })
        }
        "key" | "shortcut" => {
            ensure_len(&verb, args, 1)?;
            KeyChord::parse(&args[0]).map_err(|e| DslError::InvalidArgs {
                verb: verb.clone(),
                reason: e,
            })?;
            Ok(DslCommand::Key {
                chord: args[0].clone(),
            })
        }
        "replace-lines" => {
            ensure_len(&verb, args, 2)?;
            Ok(DslCommand::ReplaceLines {
                old_line: args[0].clone(),
                new_line: args[1].clone(),
            })
        }
        "focus" => {
            if args.len() > 1 {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected optional target".to_string(),
                });
            }
            Ok(DslCommand::Focus {
                target: args.first().cloned(),
            })
        }
        "wait" => {
            if args.is_empty() {
                return Ok(DslCommand::Wait {
                    ms: 400,
                    expect: None,
                });
            }
            if let Ok(ms) = args[0].parse::<u64>() {
                Ok(DslCommand::Wait {
                    ms: ms.min(10_000),
                    expect: args.get(1).cloned(),
                })
            } else {
                Ok(DslCommand::Wait {
                    ms: 2_000,
                    expect: Some(args[0].clone()),
                })
            }
        }
        "wait_for" | "wait-for" => {
            if args.is_empty() || args.len() > 2 {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "expected `wait_for \"<pattern>\" [timeout_ms]`".to_string(),
                });
            }
            let pattern = args[0].trim();
            if pattern.is_empty() {
                return Err(DslError::InvalidArgs {
                    verb,
                    reason: "pattern must be non-empty".to_string(),
                });
            }
            let timeout_ms = if let Some(raw_ms) = args.get(1) {
                raw_ms
                    .parse::<u64>()
                    .map_err(|_| DslError::InvalidArgs {
                        verb: verb.clone(),
                        reason: format!("invalid timeout_ms: {raw_ms}"),
                    })?
                    .clamp(200, 15_000)
            } else {
                5_000
            };
            Ok(DslCommand::WaitFor {
                pattern: pattern.to_string(),
                timeout_ms,
            })
        }
        "expect" => {
            ensure_len(&verb, args, 1)?;
            Ok(DslCommand::Expect {
                text: args[0].clone(),
            })
        }
        "vision" => Ok(DslCommand::Vision),
        "refresh" => Ok(DslCommand::Refresh),
        "done" => Ok(DslCommand::Done {
            summary: if args.is_empty() {
                None
            } else {
                Some(args.join(" "))
            },
        }),
        _ => Err(DslError::UnknownVerb(verb)),
    }
}

fn parse_click_cmd(
    verb: &str,
    args: &[String],
    default_kind: ClickSpec,
) -> Result<DslCommand, DslError> {
    if let Some(first) = args.first()
        && let Some((frame_id, node_id)) = parse_frame_node_ref(first)
    {
        if args.len() == 1 {
            return Ok(DslCommand::ClickFrameNode {
                frame_id,
                node_id,
                kind: default_kind,
            });
        } else if args.len() == 2 && default_kind == ClickSpec::Single {
            let kind = parse_click_kind(verb, &args[1])?;
            return Ok(DslCommand::ClickFrameNode {
                frame_id,
                node_id,
                kind,
            });
        }
        return Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: "expected `frame:<id>:#<N> [single|double|right]`".to_string(),
        });
    }

    if let Some(first) = args.first()
        && let Some(mark_id) = parse_som_mark_ref(first)
    {
        if args.len() == 1 {
            return Ok(DslCommand::ClickMark {
                mark_id,
                kind: default_kind,
            });
        } else if args.len() == 2 && default_kind == ClickSpec::Single {
            let kind = parse_click_kind(verb, &args[1])?;
            return Ok(DslCommand::ClickMark { mark_id, kind });
        }
        return Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: "expected `#<markId> [single|double|right]`".to_string(),
        });
    }

    if args.len() == 1
        && default_kind == ClickSpec::Single
        && !args[0].chars().all(|c| c.is_ascii_digit())
    {
        return Ok(DslCommand::Invoke {
            target: args[0].clone(),
        });
    }

    if args.len() == 2 {
        Ok(DslCommand::Click {
            x: parse_coord(verb, &args[0])?,
            y: parse_coord(verb, &args[1])?,
            kind: default_kind,
        })
    } else if args.len() == 3 && default_kind == ClickSpec::Single {
        let kind = parse_click_kind(verb, &args[2])?;
        Ok(DslCommand::Click {
            x: parse_coord(verb, &args[0])?,
            y: parse_coord(verb, &args[1])?,
            kind,
        })
    } else {
        Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: "expected `x y [single|double|right]`, `#<markId> [single|double|right]`, or `<label>`"
                .to_string(),
        })
    }
}

fn parse_move_cmd(verb: &str, args: &[String]) -> Result<DslCommand, DslError> {
    if args.is_empty() {
        return Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: "expected `x y`, `#<markId>`, or `<label>`".to_string(),
        });
    }
    if args.len() == 1 {
        if let Some((frame_id, node_id)) = parse_frame_node_ref(&args[0]) {
            return Ok(DslCommand::MoveFrameNode { frame_id, node_id });
        }
        if let Some(mark_id) = parse_som_mark_ref(&args[0]) {
            return Ok(DslCommand::MoveMark { mark_id });
        }
        return Ok(DslCommand::MoveTarget {
            target: args[0].clone(),
        });
    }
    if args.len() == 2
        && let (Ok(x), Ok(y)) = (parse_coord(verb, &args[0]), parse_coord(verb, &args[1]))
    {
        return Ok(DslCommand::Move { x, y });
    }
    // If both arguments look numeric (e.g. out-of-range coords like `move 1200 50`), report coord error
    if args.len() == 2
        && args[0].chars().all(|c| c.is_ascii_digit())
        && args[1].chars().all(|c| c.is_ascii_digit())
    {
        return Ok(DslCommand::Move {
            x: parse_coord(verb, &args[0])?,
            y: parse_coord(verb, &args[1])?,
        });
    }
    Ok(DslCommand::MoveTarget {
        target: args.join(" "),
    })
}

fn parse_click_kind(verb: &str, raw: &str) -> Result<ClickSpec, DslError> {
    match raw.to_ascii_lowercase().as_str() {
        "single" => Ok(ClickSpec::Single),
        "double" => Ok(ClickSpec::Double),
        "right" => Ok(ClickSpec::Right),
        other => Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: format!("unknown click kind: {other}"),
        }),
    }
}

fn parse_som_mark_ref(raw: &str) -> Option<usize> {
    let trimmed = raw.trim();
    let num = trimmed.strip_prefix('#')?;
    let id = num.parse::<usize>().ok()?;
    if id >= 1 { Some(id) } else { None }
}

fn ensure_len(verb: &str, args: &[String], expected: usize) -> Result<(), DslError> {
    if args.len() != expected {
        return Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: format!("expected {expected} argument(s), got {}", args.len()),
        });
    }
    Ok(())
}

fn parse_coord(verb: &str, s: &str) -> Result<u16, DslError> {
    let val = s.parse::<u16>().map_err(|_| DslError::InvalidArgs {
        verb: verb.to_string(),
        reason: format!("expected coordinate 0..999, got `{s}`"),
    })?;
    if val > 999 {
        return Err(DslError::InvalidArgs {
            verb: verb.to_string(),
            reason: format!("coordinate {val} out of 0..999 range"),
        });
    }
    Ok(val)
}

fn parse_i32(verb: &str, s: &str) -> Result<i32, DslError> {
    s.parse::<i32>().map_err(|_| DslError::InvalidArgs {
        verb: verb.to_string(),
        reason: format!("expected integer, got `{s}`"),
    })
}

fn tokenize(input: &str) -> Result<Vec<String>, DslError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quote: Option<char> = None;
    let mut has_token = false;

    while let Some(ch) = chars.next() {
        if let Some(q) = in_quote {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    match next {
                        'n' => current.push('\n'),
                        't' => current.push('\t'),
                        '\\' => current.push('\\'),
                        '"' => current.push('"'),
                        '\'' => current.push('\''),
                        other => {
                            current.push('\\');
                            current.push(other);
                        }
                    }
                } else {
                    return Err(DslError::UnterminatedQuote);
                }
            } else if ch == q {
                in_quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
            has_token = true;
        } else if ch.is_whitespace() {
            if has_token {
                tokens.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else {
            current.push(ch);
            has_token = true;
        }
    }

    if in_quote.is_some() {
        return Err(DslError::UnterminatedQuote);
    }
    if has_token {
        tokens.push(current);
    }
    Ok(tokens)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialHint {
    #[default]
    None,
    PreferDock,
    PreferDesktop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanedTarget {
    pub target: String,
    pub hint: SpatialHint,
}

fn contains_ascii_word(lower: &str, word: &str) -> bool {
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == word)
}

/// Extracts an optional spatial hint (`PreferDock` or `PreferDesktop`) from a natural-language
/// utterance or target description before spatial modifiers are stripped.
pub fn extract_spatial_hint(raw: &str) -> SpatialHint {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return SpatialHint::None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Explicit Dock cues take precedence over generic cues.
    if trimmed.contains("程序坞")
        || trimmed.contains("菜单底部")
        || trimmed.contains("底部菜单")
        || trimmed.contains("任务栏")
        || trimmed.contains("托盘")
        || contains_ascii_word(&lower, "dock")
    {
        return SpatialHint::PreferDock;
    }

    // Explicit Desktop cues.
    if trimmed.contains("桌面") || contains_ascii_word(&lower, "desktop") {
        return SpatialHint::PreferDesktop;
    }

    // Generic bottom-of-screen cues (macOS Dock sits at the bottom by default).
    if trimmed.contains("底部")
        || trimmed.contains("下面")
        || trimmed.contains("下方")
        || contains_ascii_word(&lower, "bottom")
    {
        return SpatialHint::PreferDock;
    }

    SpatialHint::None
}

/// Infers a macOS virtual surface (`Dock`, `Desktop`, `MenuBar`) when a natural-language goal
/// explicitly references it and no explicit `app`/`pid` selector was provided.
pub fn infer_surface_from_goal(goal: &str) -> Option<&'static str> {
    let trimmed = goal.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("程序坞")
        || trimmed.contains("菜单底部")
        || trimmed.contains("底部菜单")
        || trimmed.contains("屏幕底部")
        || trimmed.contains("电脑底部")
        || trimmed.contains("任务栏")
        || trimmed.contains("托盘")
        || contains_ascii_word(&lower, "dock")
        || lower.contains("bottom dock")
        || lower.contains("bottom bar")
        || lower.contains("bottom menu")
        || lower.contains("at the bottom")
        || lower.contains("from the bottom")
    {
        return Some("Dock");
    }
    if trimmed.contains("桌面") || contains_ascii_word(&lower, "desktop") {
        return Some("Desktop");
    }
    if trimmed.contains("菜单栏") || lower.contains("menubar") || lower.contains("menu bar") {
        return Some("MenuBar");
    }
    // Generic "底部/下面/下方/bottom" when targeting an icon/app/software (not a form button).
    if extract_spatial_hint(trimmed) == SpatialHint::PreferDock
        && (trimmed.contains("图标")
            || trimmed.contains("软件")
            || trimmed.contains("应用")
            || contains_ascii_word(&lower, "icon")
            || contains_ascii_word(&lower, "app"))
    {
        return Some("Dock");
    }
    None
}

/// Layer 0 fast-path parser for unambiguous short Chinese or English commands (0ms LLM).
pub fn try_parse_local_shortcut(utterance: &str) -> Option<Vec<DslCommand>> {
    let raw = utterance.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();

    // Exact DSL passthrough if caller passed a valid single-line DSL instruction
    // (avoid capturing multi-word natural language sentences that start with `move`/`open`/`click`
    // unless they are clearly valid DSL; natural language handlers below clean fillers cleanly).
    if !contains_natural_surface_filler(raw)
        && let Ok(cmd) = parse_dsl_line(raw)
        && !matches!(cmd, DslCommand::Done { .. })
    {
        return Some(vec![cmd]);
    }

    // Strip polite Chinese/English prefixes for natural-language fast-path matching
    let clean_zh = strip_leading_polite_zh(raw);
    let clean_en = strip_leading_polite_en(&lower);

    // Read-only, single-target lookups never need a planner round trip.
    if let Some(label) = clean_zh
        .strip_prefix("查找")
        .or_else(|| clean_zh.strip_prefix("找到"))
        .or_else(|| clean_en.strip_prefix("locate "))
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && l.chars().count() <= 48
                && !has_multi_step_connector(l)
                && !l.contains(['，', ',', '。', '\n'])
        })
    {
        return Some(vec![DslCommand::Find {
            query: label.to_string(),
        }]);
    }

    // 1. Hover / move to control or icon (check BEFORE launch so "移动到程序坞的 Unity 图标上" moves, not launches!)
    if let Some(target) = extract_hover_target(clean_zh, clean_en) {
        return Some(vec![
            DslCommand::MoveTarget {
                target: target.clone(),
            },
            DslCommand::Done {
                summary: Some(format!("moved to {target}")),
            },
        ]);
    }

    // 2. Launch / open application: "打开 Unity", "启动 Unity 3D", "打开程序坞里的 Unity", "open Unity", "launch Unity"
    if let Some(app) = extract_launch_target(clean_zh, clean_en) {
        return Some(vec![
            DslCommand::Launch { app: app.clone() },
            DslCommand::Done {
                summary: Some(format!("launched {app}")),
            },
        ]);
    }

    // 3. Click control/icon: "点击 X", "点一下 X", "click X" (avoid hijacking visual/canvas goals)
    if let Some(target) = extract_click_target(clean_zh, clean_en) {
        return Some(vec![
            DslCommand::Invoke {
                target: target.clone(),
            },
            DslCommand::Done {
                summary: Some(format!("clicked {target}")),
            },
        ]);
    }

    // 4. Press shortcut: "按 cmd+t" / "press cmd+t"
    if let Some(rest) = clean_zh
        .strip_prefix("按 ")
        .or_else(|| clean_zh.strip_prefix("按下"))
        .or_else(|| clean_zh.strip_prefix("按"))
        .filter(|r| r.contains('+') || is_single_named_key(r.trim()))
        .or_else(|| clean_en.strip_prefix("press "))
    {
        let chord = rest.trim();
        if KeyChord::parse(chord).is_ok() {
            return Some(vec![
                DslCommand::Key {
                    chord: chord.to_string(),
                },
                DslCommand::Done {
                    summary: Some(format!("pressed {chord}")),
                },
            ]);
        }
    }

    // 5. Type / paste short directives: "输入 X", "粘贴 X"
    if let Some(text) = clean_zh
        .strip_prefix("输入 ")
        .or_else(|| clean_zh.strip_prefix("输入"))
        .or_else(|| clean_zh.strip_prefix("打字 "))
        .or_else(|| clean_zh.strip_prefix("打字"))
        .map(str::trim)
        .filter(|t| !t.is_empty() && !has_multi_step_connector(t))
    {
        let unquoted = text.trim_matches('"').trim_matches('\'').trim();
        if !unquoted.is_empty() {
            return Some(vec![
                DslCommand::Type {
                    text: unquoted.to_string(),
                },
                DslCommand::Done {
                    summary: Some(format!("typed {} chars", unquoted.chars().count())),
                },
            ]);
        }
    }
    if let Some(text) = clean_zh
        .strip_prefix("粘贴 ")
        .or_else(|| clean_zh.strip_prefix("粘贴"))
        .map(str::trim)
        .filter(|t| !t.is_empty() && !has_multi_step_connector(t))
    {
        let unquoted = text.trim_matches('"').trim_matches('\'').trim();
        if !unquoted.is_empty() {
            return Some(vec![
                DslCommand::Paste {
                    text: unquoted.to_string(),
                },
                DslCommand::Done {
                    summary: Some(format!("pasted {} chars", unquoted.chars().count())),
                },
            ]);
        }
    }

    // 6. Scroll shortcuts: "向下滚动 3 行", "向上滚动 5 行", "scroll down 3", "scroll up 5"
    if let Some(n) = extract_scroll_amount(clean_zh, &["向下滚动", "往下滚", "scroll down"])
    {
        return Some(vec![
            DslCommand::Scroll {
                x: 500,
                y: 500,
                dx: 0,
                dy: -n,
            },
            DslCommand::Done {
                summary: Some(format!("scrolled down {n}")),
            },
        ]);
    }
    if let Some(n) = extract_scroll_amount(clean_zh, &["向上滚动", "往上滚", "scroll up"]) {
        return Some(vec![
            DslCommand::Scroll {
                x: 500,
                y: 500,
                dx: 0,
                dy: n,
            },
            DslCommand::Done {
                summary: Some(format!("scrolled up {n}")),
            },
        ]);
    }

    // 7. Chinese field edit + save: "把 X 改为 Y 并保存" / "把 X 改成 Y"
    if let Some(rest) = clean_zh.strip_prefix("把") {
        let save_button = rest.ends_with("并保存") || rest.ends_with("并提交");
        let core = rest
            .trim_end_matches("并保存")
            .trim_end_matches("并提交")
            .trim();
        let split_pair = core
            .split_once("改为")
            .or_else(|| core.split_once("改成"))
            .or_else(|| core.split_once("设为"));
        if let Some((field, val)) = split_pair {
            let field = field.trim().trim_matches('"').trim_matches('\'');
            let val = val.trim().trim_matches('"').trim_matches('\'');
            if !field.is_empty() && !val.is_empty() {
                let mut cmds = vec![DslCommand::Fill {
                    target: field.to_string(),
                    value: val.to_string(),
                }];
                if save_button {
                    cmds.push(DslCommand::Invoke {
                        target: "Save".to_string(),
                    });
                }
                cmds.push(DslCommand::Done {
                    summary: Some(format!("updated {field}")),
                });
                return Some(cmds);
            }
        }
    }

    None
}

fn contains_natural_surface_filler(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains(" on dock")
        || lower.contains(" on the dock")
        || lower.contains(" in dock")
        || lower.contains(" in the dock")
        || lower.contains(" from dock")
        || lower.contains(" from the dock")
        || lower.contains(" from the bottom")
        || lower.contains(" on the bottom")
        || lower.contains(" at the bottom")
        || lower.contains(" in the bottom")
        || lower.contains(" bottom dock")
        || lower.contains(" on desktop")
        || lower.contains(" on the desktop")
        || lower.contains(" from desktop")
        || lower.contains(" from the desktop")
        || lower.contains(" in the menu")
        || lower.contains(" from the menu")
        || lower.contains(" on the bar")
        || lower.contains(" to ")
        || lower.contains(" over ")
        || lower.ends_with(" app")
        || lower.ends_with(" application")
        || lower.ends_with(" software")
        || lower.ends_with(" icon")
        || lower.ends_with(" button")
        || raw.contains("程序坞")
        || raw.contains("桌面")
        || raw.contains("图标")
        || raw.contains("底部")
        || raw.contains("下面")
        || raw.contains("下方")
        || raw.contains("菜单")
        || raw.contains("软件")
        || raw.contains("应用")
        || raw.contains("任务栏")
        || raw.contains("托盘")
        || raw.contains("启动台")
        || raw.ends_with('。')
        || raw.ends_with('！')
        || raw.ends_with('？')
}

fn has_multi_step_connector(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    s.contains("然后")
        || s.contains("再")
        || s.contains("并且")
        || s.contains("并")
        || s.contains('，')
        || s.contains(',')
        || lower.contains(" and ")
        || lower.contains(" then ")
}

fn strip_leading_polite_zh(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        let next = s
            .strip_prefix("请帮我")
            .or_else(|| s.strip_prefix("麻烦帮我"))
            .or_else(|| s.strip_prefix("帮我"))
            .or_else(|| s.strip_prefix("给我"))
            .or_else(|| s.strip_prefix("麻烦"))
            .or_else(|| s.strip_prefix("请"))
            .map(str::trim);
        if let Some(n) = next {
            s = n;
        } else {
            break;
        }
    }
    s
}

fn strip_leading_polite_en(lower: &str) -> &str {
    let mut s = lower.trim();
    loop {
        let next = s
            .strip_prefix("please ")
            .or_else(|| s.strip_prefix("can you "))
            .or_else(|| s.strip_prefix("could you "))
            .map(str::trim);
        if let Some(n) = next {
            s = n;
        } else {
            break;
        }
    }
    s
}

fn is_outer_trim_char(c: char) -> bool {
    matches!(
        c,
        '"' | '\''
            | '「'
            | '」'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '。'
            | '！'
            | '？'
            | '，'
            | '、'
            | '；'
            | '：'
            | '.'
            | '!'
            | '?'
            | ','
            | ';'
            | ':'
    )
}

fn strip_zh_optional_loc_tail(mut rest: &str) -> &str {
    const DIRECTIONS: &[&str] = &[
        "底部", "下面", "下方", "顶部", "上面", "左侧", "右侧", "左边", "右边", "里面",
    ];
    for dir in DIRECTIONS {
        if let Some(r) = rest.strip_prefix(dir) {
            rest = r;
            break;
        }
    }
    for loc in ["里", "上", "中"] {
        if let Some(r) = rest.strip_prefix(loc) {
            rest = r;
            break;
        }
    }
    if let Some(r) = rest.strip_prefix("的") {
        rest = r;
    }
    rest
}

fn try_strip_one_prefix(s: &str) -> Option<&str> {
    // 1. Simple Chinese conversational / prepositional prefixes
    const ZH_SIMPLE_PREFIXES: &[&str] = &[
        "请帮我",
        "麻烦帮我",
        "帮我",
        "给我",
        "麻烦",
        "请",
        "一下",
        "位于",
        "这个",
        "那个",
        "把",
        "将",
        "去",
        "在",
        "从",
    ];
    for p in ZH_SIMPLE_PREFIXES {
        if let Some(rest) = s.strip_prefix(p) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }

    // 2. `(我)?(的)?电脑(里|上|中)?的?`
    for comp in ["我的电脑", "我电脑", "电脑"] {
        if let Some(after) = s.strip_prefix(comp) {
            let trimmed = strip_zh_optional_loc_tail(after).trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }

    // 3. `屏幕(底部|下面|下方|顶部|上面|左侧|右侧|左边|右边|里|上|中)?的?`
    if let Some(after) = s.strip_prefix("屏幕") {
        let trimmed = strip_zh_optional_loc_tail(after).trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }

    // 4. `(菜单栏|菜单|程序坞|任务栏|托盘|桌面|启动台|应用程序|应用)(底部|下面|...|里|上|中)?的?`
    const ZH_CONTAINERS: &[&str] = &[
        "菜单栏",
        "菜单",
        "程序坞",
        "任务栏",
        "托盘",
        "桌面",
        "启动台",
        "应用程序",
        "应用",
    ];
    for c in ZH_CONTAINERS {
        if let Some(after) = s.strip_prefix(c) {
            let trimmed = strip_zh_optional_loc_tail(after).trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }

    // 5. Standalone ASCII `dock` / `desktop` followed by Chinese loc/的 or whitespace (never match "Docker"!)
    let lower = s.to_ascii_lowercase();
    for ascii_container in ["dock", "desktop"] {
        if lower.starts_with(ascii_container) && s.len() > ascii_container.len() {
            let after = &s[ascii_container.len()..];
            let next_ch = after.chars().next();
            if next_ch.is_some_and(|ch| !ch.is_ascii_alphanumeric()) {
                let trimmed = strip_zh_optional_loc_tail(after.trim_start()).trim();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
    }

    // 6. `(底部|下面|下方|顶部|上面|左边|右边|左侧|右侧|里面)(里|上|中)?的?`
    const ZH_DIRECTIONS: &[&str] = &[
        "底部", "下面", "下方", "顶部", "上面", "左边", "右边", "左侧", "右侧", "里面",
    ];
    for dir in ZH_DIRECTIONS {
        if let Some(after) = s.strip_prefix(dir) {
            let mut rest = after;
            for loc in ["里", "上", "中"] {
                if let Some(r) = rest.strip_prefix(loc) {
                    rest = r;
                    break;
                }
            }
            if let Some(r) = rest.strip_prefix("的") {
                rest = r;
            }
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }

    // 7. English conversational / spatial prefixes (case-insensitive, word-boundary safe)
    const EN_PREFIXES: &[&str] = &[
        "from the bottom dock ",
        "on the bottom dock ",
        "in the bottom dock ",
        "at the bottom of the screen ",
        "at the bottom ",
        "from the bottom ",
        "on the bottom ",
        "from the dock ",
        "in the dock ",
        "on the dock ",
        "from dock ",
        "in dock ",
        "on dock ",
        "from the desktop ",
        "in the desktop ",
        "on the desktop ",
        "from desktop ",
        "in desktop ",
        "on desktop ",
        "from the menu bar ",
        "in the menu bar ",
        "on the menu bar ",
        "from the menu ",
        "in the menu ",
        "on the menu ",
        "from menu ",
        "in menu ",
        "on menu ",
        "from the bar ",
        "in the bar ",
        "on the bar ",
        "from bar ",
        "in bar ",
        "on bar ",
        "please ",
        "the ",
        "my ",
        "this ",
        "that ",
        "application ",
        "bottom ",
    ];
    for p in EN_PREFIXES {
        if lower.starts_with(p) {
            let trimmed = s[p.len()..].trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    // Strip leading `app ` unless targeting `App Store`
    if lower.starts_with("app ") {
        let trimmed = s[4..].trim();
        if !trimmed.is_empty() && !trimmed.to_ascii_lowercase().starts_with("store") {
            return Some(trimmed);
        }
    }

    None
}

fn try_strip_one_suffix(s: &str) -> Option<&str> {
    // 1. Trailing punctuation / quotes
    let trimmed_punct = s.trim_end_matches(is_outer_trim_char).trim();
    if trimmed_punct.len() < s.len() && !trimmed_punct.is_empty() {
        return Some(trimmed_punct);
    }

    let lower = s.to_ascii_lowercase();

    // 2. English trailing spatial phrases & object nouns
    const EN_SUFFIXES: &[&str] = &[
        " from the bottom dock",
        " on the bottom dock",
        " in the bottom dock",
        " at the bottom of the screen",
        " at the bottom",
        " from the bottom",
        " on the bottom",
        " from the dock",
        " on the dock",
        " in the dock",
        " from dock",
        " on dock",
        " in dock",
        " on the desktop",
        " from the desktop",
        " in the desktop",
        " on desktop",
        " from desktop",
        " in desktop",
        " in the menu bar",
        " on the menu bar",
        " from the menu bar",
        " in menu bar",
        " on menu bar",
        " in the menu",
        " on the menu",
        " from the menu",
        " on the bar",
        " in the bar",
        " from the bar",
        " application",
        " software",
        " program",
        " window",
        " button",
        " icon",
        " app",
    ];
    for suf in EN_SUFFIXES {
        if lower.ends_with(suf) && s.len() > suf.len() {
            let rest = s[..s.len() - suf.len()].trim();
            if !rest.is_empty() {
                return Some(rest);
            }
        }
    }

    // 3. Chinese trailing object / spatial nouns (longer first)
    const ZH_SUFFIXES: &[&str] = &[
        "这个应用程序",
        "那个应用程序",
        "这个软件",
        "那个软件",
        "这个应用",
        "那个应用",
        "这个程序",
        "那个程序",
        "这个图标",
        "那个图标",
        "这个按钮",
        "那个按钮",
        "这个窗口",
        "那个窗口",
        "这个界面",
        "那个界面",
        "的图标上",
        "的按钮上",
        "应用程序",
        "的图标",
        "的按钮",
        "的软件",
        "的应用",
        "图标上",
        "按钮上",
        "软件",
        "应用",
        "程序",
        "图标",
        "按钮",
        "窗口",
        "界面",
        "位置",
        "上面",
        "里面",
    ];
    for suf in ZH_SUFFIXES {
        if let Some(rest) = s.strip_suffix(suf) {
            let trimmed = rest.trim();
            // Avoid stripping down to a single stray CJK character on compound words
            if !trimmed.is_empty()
                && (*suf != "程序" || trimmed.is_ascii() || trimmed.chars().count() >= 2)
            {
                return Some(trimmed);
            }
        }
    }

    // Single-char spatial suffixes `上` / `里` only when preceded by at least 2 chars
    for suf in ["上", "里"] {
        if let Some(rest) = s.strip_suffix(suf) {
            let trimmed = rest.trim();
            if trimmed.chars().count() >= 2 {
                return Some(trimmed);
            }
        }
    }

    None
}

/// Cleans conversational and spatial modifiers iteratively from a natural-language app/target name
/// while preserving any extracted `SpatialHint` (`PreferDock` / `PreferDesktop`).
pub fn clean_target_with_hint(raw: &str) -> CleanedTarget {
    let hint = extract_spatial_hint(raw);
    let mut s = raw
        .trim()
        .trim_matches(is_outer_trim_char)
        .trim()
        .to_string();

    // Iteratively peel prefixes and suffixes until fixed point (bounded for safety)
    for _ in 0..16 {
        let mut changed = false;
        if let Some(next) = try_strip_one_prefix(&s) {
            s = next.trim_matches(is_outer_trim_char).trim().to_string();
            changed = true;
        }
        if let Some(next) = try_strip_one_suffix(&s) {
            s = next.trim_matches(is_outer_trim_char).trim().to_string();
            changed = true;
        }
        if !changed {
            break;
        }
    }

    let cleaned = s.trim_matches(is_outer_trim_char).trim().to_string();
    CleanedTarget {
        target: cleaned,
        hint,
    }
}

fn strip_target_fillers(raw: &str) -> String {
    clean_target_with_hint(raw).target
}

fn extract_hover_target(clean_zh: &str, clean_en: &str) -> Option<String> {
    if has_multi_step_connector(clean_zh) {
        return None;
    }
    let zh_prefixes = [
        "把鼠标移动到",
        "把鼠标移到",
        "将鼠标移动到",
        "将鼠标移到",
        "鼠标移动到",
        "鼠标移到",
        "指针移动到",
        "指针移到",
        "移动到",
        "移到",
        "悬停在",
        "悬停到",
        "悬停",
        "指到",
    ];
    for p in zh_prefixes {
        if let Some(rest) = clean_zh.strip_prefix(p) {
            let target = strip_target_fillers(rest);
            if !target.is_empty() {
                return Some(target);
            }
        }
    }
    let en_prefixes = [
        "move mouse to ",
        "move cursor to ",
        "move pointer to ",
        "move to ",
        "hover over ",
        "hover on ",
        "hover ",
    ];
    for p in en_prefixes {
        if let Some(rest) = clean_en.strip_prefix(p) {
            // Preserve original casing from clean_zh when ASCII prefix matches
            let raw_rest =
                if clean_zh.len() >= p.len() && clean_zh[..p.len()].eq_ignore_ascii_case(p) {
                    &clean_zh[p.len()..]
                } else {
                    rest
                };
            let target = strip_target_fillers(raw_rest);
            if !target.is_empty()
                && !target
                    .split_whitespace()
                    .all(|w| w.chars().all(|c| c.is_ascii_digit()))
            {
                return Some(target);
            }
        }
    }
    None
}

fn extract_launch_target(clean_zh: &str, clean_en: &str) -> Option<String> {
    if has_multi_step_connector(clean_zh) {
        return None;
    }
    let zh_prefixes = ["打开一下", "启动一下", "打开", "启动", "运行"];
    for p in zh_prefixes {
        if let Some(rest) = clean_zh.strip_prefix(p) {
            let target = strip_target_fillers(rest);
            if !target.is_empty() && target.chars().count() <= 48 {
                return Some(target);
            }
        }
    }
    let en_prefixes = ["launch ", "open ", "start "];
    for p in en_prefixes {
        if let Some(rest) = clean_en.strip_prefix(p) {
            let raw_rest =
                if clean_zh.len() >= p.len() && clean_zh[..p.len()].eq_ignore_ascii_case(p) {
                    &clean_zh[p.len()..]
                } else {
                    rest
                };
            let target = strip_target_fillers(raw_rest);
            if !target.is_empty() && target.split_whitespace().count() <= 4 {
                return Some(target);
            }
        }
    }
    None
}

fn extract_click_target(clean_zh: &str, clean_en: &str) -> Option<String> {
    if has_multi_step_connector(clean_zh) {
        return None;
    }
    let zh_prefixes = ["点击一下", "点一下", "单击", "按一下", "点击"];
    for p in zh_prefixes {
        if let Some(rest) = clean_zh.strip_prefix(p) {
            let target = strip_target_fillers(rest);
            if !target.is_empty() && target.chars().count() <= 48 {
                return Some(target);
            }
        }
    }
    let en_prefixes = ["click on ", "click the ", "click "];
    for p in en_prefixes {
        if let Some(rest) = clean_en.strip_prefix(p) {
            let raw_rest =
                if clean_zh.len() >= p.len() && clean_zh[..p.len()].eq_ignore_ascii_case(p) {
                    &clean_zh[p.len()..]
                } else {
                    rest
                };
            let target = strip_target_fillers(raw_rest);
            let tl = target.to_ascii_lowercase();
            // Do not hijack spatial/canvas goals like "Click the center of the design canvas"
            if tl.contains("center")
                || tl.contains("canvas")
                || tl.contains("middle")
                || tl.contains("corner")
                || tl.contains("screen")
                || tl.contains("window")
                || target.split_whitespace().count() > 3
            {
                return None;
            }
            if !target.is_empty()
                && !target.starts_with('#')
                && !target
                    .split_whitespace()
                    .all(|w| w.chars().all(|c| c.is_ascii_digit()))
            {
                return Some(target);
            }
        }
    }
    None
}

fn is_single_named_key(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "enter" | "return" | "esc" | "escape" | "tab" | "space" | "up" | "down" | "left" | "right"
    )
}

fn extract_scroll_amount(raw: &str, prefixes: &[&str]) -> Option<i32> {
    let lower = raw.to_ascii_lowercase();
    for p in prefixes {
        if let Some(rest) = raw.strip_prefix(p).or_else(|| lower.strip_prefix(p)) {
            let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
            let amount = digits.parse::<i32>().unwrap_or(3).clamp(1, 50);
            return Some(amount);
        }
    }
    None
}
