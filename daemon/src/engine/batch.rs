use crate::engine::dsl::{ClickSpec, DslCommand, parse_dsl_line};
use crate::engine::snapshot::{ExtractedTable, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItemSpec {
    pub target: String,
    #[serde(default)]
    pub menu: Vec<String>,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub fields: Vec<[String; 2]>,
    pub submit: Option<String>,
    pub until: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplySpec {
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub menu: Vec<String>,
    #[serde(default)]
    pub enable: Vec<String>,
    #[serde(default)]
    pub disable: Vec<String>,
    #[serde(default)]
    pub fields: Vec<[String; 2]>,
    pub submit: Option<String>,
    #[serde(default)]
    pub items: Vec<BatchItemSpec>,
    #[serde(default)]
    pub actions: Vec<Value>,
    #[serde(default)]
    pub replacements: Vec<[String; 2]>,
    pub until: Option<String>,
    #[serde(default)]
    pub parse_tables: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledStep {
    pub command: DslCommand,
    pub verify_value: Option<(String, String)>,
    pub repeat_guard_key: Option<String>,
    pub until_receipt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameGuardViolation {
    pub field: String,
    pub attempted_value: String,
    pub conflicting_row: Vec<String>,
    pub reason: String,
}

/// Checks if a field write would accidentally collide with another row's primary identifier
/// from recently parsed tables (cross-row rename guard).
pub fn check_rename_cross_row_guard(
    fields: &[[String; 2]],
    tables: &[ExtractedTable],
    current_row_hint: Option<&str>,
) -> Option<RenameGuardViolation> {
    if tables.is_empty() {
        return None;
    }

    let mut row_keys: HashSet<String> = HashSet::new();
    let mut rows_by_key: Vec<(String, Vec<String>)> = Vec::new();
    for table in tables {
        for row in &table.rows {
            if let Some(first) = row.first() {
                let norm = first.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    row_keys.insert(norm.clone());
                    rows_by_key.push((norm, row.clone()));
                }
            }
        }
    }

    for [field, value] in fields {
        let fl = field.to_ascii_lowercase();
        if !(fl.contains("name") || fl.contains("title") || fl.contains("rename")) {
            continue;
        }
        let val_norm = value.trim().to_ascii_lowercase();
        if val_norm.is_empty() {
            continue;
        }
        if let Some(hint) = current_row_hint
            && hint.trim().to_ascii_lowercase() == val_norm
        {
            continue;
        }
        if row_keys.contains(&val_norm)
            && let Some((_, row)) = rows_by_key.iter().find(|(k, _)| k == &val_norm)
        {
            return Some(RenameGuardViolation {
                field: field.clone(),
                attempted_value: value.clone(),
                conflicting_row: row.clone(),
                reason: format!(
                    "rename-mismatch guard: attempted to set `{field}` to existing table row key `{value}`"
                ),
            });
        }
    }
    None
}

/// Compiles a declarative `ApplySpec` into validated ordered `CompiledStep`s.
pub fn compile_apply_spec(spec: &ApplySpec, snapshot: &Snapshot) -> Vec<CompiledStep> {
    let mut steps = Vec::new();

    // 1. Ordered navigation path (tabs/sections/buttons)
    for nav in &spec.path {
        steps.push(CompiledStep {
            command: DslCommand::Invoke {
                target: nav.clone(),
            },
            verify_value: None,
            repeat_guard_key: None,
            until_receipt: None,
        });
    }

    // 2. Context / app menu chain
    if !spec.menu.is_empty() {
        steps.push(CompiledStep {
            command: DslCommand::Menu {
                path: spec.menu.clone(),
            },
            verify_value: None,
            repeat_guard_key: None,
            until_receipt: None,
        });
    }

    // 3. Checkboxes to enable (skip if already checked in current snapshot)
    for target in &spec.enable {
        let already_checked = snapshot
            .find_by_label_or_id(target)
            .is_some_and(|el| el.value.as_deref() == Some("1"));
        if !already_checked {
            steps.push(CompiledStep {
                command: DslCommand::Check {
                    target: target.clone(),
                },
                verify_value: Some((target.clone(), "1".to_string())),
                repeat_guard_key: None,
                until_receipt: None,
            });
        }
    }

    // 4. Checkboxes to disable (skip if already unchecked)
    for target in &spec.disable {
        let already_unchecked = snapshot
            .find_by_label_or_id(target)
            .is_some_and(|el| el.value.as_deref() == Some("0"));
        if !already_unchecked {
            steps.push(CompiledStep {
                command: DslCommand::Uncheck {
                    target: target.clone(),
                },
                verify_value: Some((target.clone(), "0".to_string())),
                repeat_guard_key: None,
                until_receipt: None,
            });
        }
    }

    // 5. Form fields with mandatory readback verification
    for [label, value] in &spec.fields {
        steps.push(CompiledStep {
            command: DslCommand::Fill {
                target: label.clone(),
                value: value.clone(),
            },
            verify_value: Some((label.clone(), value.clone())),
            repeat_guard_key: None,
            until_receipt: None,
        });
    }

    // 6. Plain-text line replacements
    for [old_line, new_line] in &spec.replacements {
        steps.push(CompiledStep {
            command: DslCommand::ReplaceLines {
                old_line: old_line.clone(),
                new_line: new_line.clone(),
            },
            verify_value: None,
            repeat_guard_key: None,
            until_receipt: None,
        });
    }

    // 7. Homogeneous batch items (e.g. per-row more-actions menu + optional fields/submit/until)
    for item in &spec.items {
        if !item.menu.is_empty() {
            let mut full_menu = Vec::with_capacity(item.menu.len() + 1);
            full_menu.push(item.target.clone());
            full_menu.extend(item.menu.iter().cloned());
            steps.push(CompiledStep {
                command: DslCommand::Menu { path: full_menu },
                verify_value: None,
                repeat_guard_key: None,
                until_receipt: item.until.clone(),
            });
        } else if !item.read {
            steps.push(CompiledStep {
                command: DslCommand::Invoke {
                    target: item.target.clone(),
                },
                verify_value: None,
                repeat_guard_key: None,
                until_receipt: item.until.clone(),
            });
        }
        for [label, value] in &item.fields {
            steps.push(CompiledStep {
                command: DslCommand::Fill {
                    target: label.clone(),
                    value: value.clone(),
                },
                verify_value: Some((label.clone(), value.clone())),
                repeat_guard_key: None,
                until_receipt: None,
            });
        }
        if let Some(sub) = &item.submit {
            steps.push(CompiledStep {
                command: DslCommand::Invoke {
                    target: sub.clone(),
                },
                verify_value: None,
                repeat_guard_key: Some(format!("submit:{}:{}", item.target, sub)),
                until_receipt: item.until.clone(),
            });
        }
    }

    // 7b. Ordered action specs (e.g. `[{"action":"wait","ms":10}]`)
    for action_val in &spec.actions {
        if let Some(cmd) = compile_action_value(action_val) {
            steps.push(CompiledStep {
                command: cmd,
                verify_value: None,
                repeat_guard_key: None,
                until_receipt: action_val
                    .get("until")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
            });
        }
    }

    // 8. Final submit button with repeat-blocked guard
    if let Some(submit) = &spec.submit {
        steps.push(CompiledStep {
            command: DslCommand::Invoke {
                target: submit.clone(),
            },
            verify_value: None,
            repeat_guard_key: Some(format!("submit:{submit}")),
            until_receipt: spec.until.clone(),
        });
    } else if let Some(until) = &spec.until {
        steps.push(CompiledStep {
            command: DslCommand::Expect {
                text: until.clone(),
            },
            verify_value: None,
            repeat_guard_key: None,
            until_receipt: Some(until.clone()),
        });
    }

    steps
}

fn compile_action_value(val: &Value) -> Option<DslCommand> {
    if let Some(line) = val.as_str() {
        return parse_dsl_line(line).ok();
    }
    let obj = val.as_object()?;
    if let Some(dsl_line) = obj.get("dsl").and_then(Value::as_str) {
        return parse_dsl_line(dsl_line).ok();
    }
    let action = obj
        .get("action")
        .or_else(|| obj.get("verb"))
        .or_else(|| obj.get("op"))
        .and_then(Value::as_str)?
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "wait" => {
            let ms = obj
                .get("ms")
                .or_else(|| obj.get("timeoutMs"))
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .min(10_000);
            let expect = obj
                .get("expect")
                .or_else(|| obj.get("until"))
                .and_then(Value::as_str)
                .map(ToString::to_string);
            Some(DslCommand::Wait { ms, expect })
        }
        "invoke" | "press" => {
            obj.get("target")
                .and_then(Value::as_str)
                .map(|t| DslCommand::Invoke {
                    target: t.to_string(),
                })
        }
        "click" | "double" | "dblclick" | "right" | "rightclick" => {
            let kind = match action.as_str() {
                "double" | "dblclick" => ClickSpec::Double,
                "right" | "rightclick" => ClickSpec::Right,
                _ => ClickSpec::Single,
            };
            if let Some(mark) = obj.get("mark").and_then(Value::as_u64) {
                return Some(DslCommand::ClickMark {
                    mark_id: mark as usize,
                    kind,
                });
            }
            if let (Some(x), Some(y)) = (
                obj.get("x").and_then(Value::as_u64),
                obj.get("y").and_then(Value::as_u64),
            ) {
                return Some(DslCommand::Click {
                    x: (x as u16).min(999),
                    y: (y as u16).min(999),
                    kind,
                });
            }
            obj.get("target")
                .and_then(Value::as_str)
                .map(|t| DslCommand::Invoke {
                    target: t.to_string(),
                })
        }
        "move" | "hover" => {
            if let Some(mark) = obj.get("mark").and_then(Value::as_u64) {
                return Some(DslCommand::MoveMark {
                    mark_id: mark as usize,
                });
            }
            if let (Some(x), Some(y)) = (
                obj.get("x").and_then(Value::as_u64),
                obj.get("y").and_then(Value::as_u64),
            ) {
                return Some(DslCommand::Move {
                    x: (x as u16).min(999),
                    y: (y as u16).min(999),
                });
            }
            obj.get("target")
                .and_then(Value::as_str)
                .map(|t| DslCommand::MoveTarget {
                    target: t.to_string(),
                })
        }
        "fill" | "set" => {
            let target = obj.get("target").and_then(Value::as_str)?.to_string();
            let value = obj.get("value").and_then(Value::as_str)?.to_string();
            if action == "set" {
                Some(DslCommand::Set { target, value })
            } else {
                Some(DslCommand::Fill { target, value })
            }
        }
        "check" => obj
            .get("target")
            .and_then(Value::as_str)
            .map(|t| DslCommand::Check {
                target: t.to_string(),
            }),
        "uncheck" => obj
            .get("target")
            .and_then(Value::as_str)
            .map(|t| DslCommand::Uncheck {
                target: t.to_string(),
            }),
        "wait_for" | "wait-for" => {
            let pattern = obj
                .get("pattern")
                .or_else(|| obj.get("expect"))
                .or_else(|| obj.get("text"))
                .and_then(Value::as_str)?
                .trim();
            if pattern.is_empty() {
                return None;
            }
            let timeout_ms = obj
                .get("timeoutMs")
                .or_else(|| obj.get("ms"))
                .and_then(Value::as_u64)
                .unwrap_or(5_000)
                .clamp(200, 15_000);
            Some(DslCommand::WaitFor {
                pattern: pattern.to_string(),
                timeout_ms,
            })
        }
        "launch" | "open" => obj
            .get("app")
            .or_else(|| obj.get("target"))
            .and_then(Value::as_str)
            .map(|a| DslCommand::Launch { app: a.to_string() }),
        "open_url" | "open-url" => {
            let raw_url = obj.get("url").and_then(Value::as_str)?;
            let url = crate::platform::validate_launch_url(raw_url).ok()?;
            let app = obj
                .get("app")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Some(DslCommand::OpenUrl { app, url })
        }
        "type" => {
            let text = obj
                .get("text")
                .or_else(|| obj.get("value"))
                .and_then(Value::as_str)?
                .to_string();
            if let Some(target) = obj.get("target").and_then(Value::as_str) {
                Some(DslCommand::TypeTarget {
                    target: target.to_string(),
                    text,
                })
            } else {
                Some(DslCommand::Type { text })
            }
        }
        "paste" => obj
            .get("text")
            .or_else(|| obj.get("value"))
            .and_then(Value::as_str)
            .map(|t| DslCommand::Paste {
                text: t.to_string(),
            }),
        "key" | "shortcut" => obj
            .get("chord")
            .or_else(|| obj.get("key"))
            .and_then(Value::as_str)
            .map(|c| DslCommand::Key {
                chord: c.to_string(),
            }),
        "scroll" => {
            let x = obj
                .get("x")
                .and_then(Value::as_u64)
                .map(|v| (v as u16).min(999))
                .unwrap_or(500);
            let y = obj
                .get("y")
                .and_then(Value::as_u64)
                .map(|v| (v as u16).min(999))
                .unwrap_or(500);
            let dx = obj.get("dx").and_then(Value::as_i64).unwrap_or(0) as i32;
            let dy = obj.get("dy").and_then(Value::as_i64).unwrap_or(-4) as i32;
            Some(DslCommand::Scroll { x, y, dx, dy })
        }
        "expect" => obj
            .get("text")
            .or_else(|| obj.get("expect"))
            .and_then(Value::as_str)
            .map(|t| DslCommand::Expect {
                text: t.to_string(),
            }),
        "focus" => Some(DslCommand::Focus {
            target: obj
                .get("target")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        }),
        _ => None,
    }
}
