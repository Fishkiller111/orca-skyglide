use base64::Engine as _;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Duration;

const STANDALONE_MCP_URL: &str = "http://127.0.0.1:17441/mcp";
pub const DEFAULT_MCP_URL: &str = "http://127.0.0.1:17420/mcp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    Usage(String),
    Runtime(String),
}

impl CliError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => 2,
            Self::Runtime(_) => 1,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Usage(m) | Self::Runtime(m) => m,
        }
    }
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CliError {}

#[derive(Debug, Clone, PartialEq)]
pub struct CliInvocation {
    pub url: String,
    pub compact: bool,
    pub save_image: Option<String>,
    pub tool_args: Option<Value>,
}

/// Detects whether process argv should enter built-in CLI mode:
/// - `argv[0]` basename is `skyglide` (e.g. symlink `~/.local/bin/skyglide`), OR
/// - `argv[1]` is `cli` (e.g. `skyglide-daemon cli status`).
pub fn cli_args_from_argv(args: &[String]) -> Option<Vec<String>> {
    if let Some(arg0) = args.first() {
        let base = Path::new(arg0)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if base == "skyglide" {
            return Some(args.get(1..).unwrap_or_default().to_vec());
        }
    }
    if args.get(1).map(String::as_str) == Some("cli") {
        return Some(args.get(2..).unwrap_or_default().to_vec());
    }
    None
}

pub fn usage_text() -> &'static str {
    "Usage: skyglide [GLOBAL OPTIONS] <COMMAND> [ARGS]\n\
     (or: skyglide-daemon cli [GLOBAL OPTIONS] <COMMAND> [ARGS])\n\
     \n\
     Global options:\n\
       --url <URL>     MCP endpoint URL (default: $SKYGLIDE_MCP_URL or loopback /mcp on 17441 for the app, 17420 for the plugin)\n\
       --port <PORT>   Daemon loopback port shorthand (sets http://127.0.0.1:<PORT>/mcp)\n\
       --shared CLIENT Must be first. Use authenticated private service only (status, draft*, scoped observe/act).\n\
       --compact       Print compact single-line JSON output\n\
       -h, --help      Show this help message\n\
     \n\
     Commands:\n\
       status                                               Daemon, permissions, modes & active lanes status\n\
       lanes                                                List active concurrent foreground & background lanes\n\
       apps [query] [--installed]                           Discover running, Dock & installed apps\n\
       windows [app]                                        List visible windows\n\
       observe [app] [--session <id>] [--query <q>] [--since <latest|frame>] [--max-nodes <n>] [--som] [--ocr] [--menus] [--vision] [--table] [--save-image <path>]\n\
                                                            Inspect pruned AX tree / browser URL / incremental diff / OCR / SoM\n\
       launch <app> [--session <id>] [--url <url>] [--new-window] [--mode background|drive|preview] [--via-dock true|false] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]\n\
                                                            Launch app or open URL (defaults to non-interfering background mode; `--new-window` opens dedicated Chrome window)\n\
       act <app> <plan> [--session <id>] [--window-id <id>] [--mode background|drive|preview] [--allow-risky] [--menus] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]\n\
                                                            Execute deterministic DSL commands in isolated session lane (defaults to background mode)\n\
       apply <app> <json-or-@file> [--session <id>] [--mode background|drive|preview] [--allow-risky] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]\n\
                                                            Execute Layer 0 declarative batch form/action JSON\n\
       draft <goal> --window-id <id> --request-id <key>    Background only, local draft, never send\n\
       draft-status --request-id <key>                       Read only, including after a lost response\n\
       draft|draft-status|draft-observe|draft-continue|draft-cancel <json-or-@file>   Local draft skill on /mcp/tasks (background, no send)\n\
       task <goal> [--session <id>] [--app <app>] [--mode background|drive|preview] [--allow-risky]\n\
                                                            Run natural-language goal via Layer 0/1 planner\n\
       workflow <json-or-@file> [--session <id>] [--mode background|drive|preview] [--allow-risky] [--no-observe] [--observe-query <q>] [--observe-max-nodes <n>] [--no-diff]\n\
                                                            Execute cross-window multi-app workflow JSON\n\
       agents [--workspace <q>] [--state <working|done>] [--limit <n>]\n\
                                                            List Orca Agent chats & active workspace\n\
       handoff <prompt> [--delivery new_chat|active_chat|session] [--session <id>] [--query <q>] [--workspace <w>] [--agent <id>] [--app <app>] [--no-screen] [--no-ocr] [--no-focus] [--notes <notes>] [--now]\n\
                                                            Hand off a task + high-res screen evidence to an Orca Agent chat\n\
       agent-read [session_id] [--query <q>] [--limit <n>]  Read status & latest reply from an Orca Agent chat\n\
       voice-status [--limit <n>]                           Inspect Live Voice island/Realtime status & recent transcripts\n\
       voice-start [--say <text>] [--context <text>] [--no-speak] [--wait-ms <ms>]\n\
                                                            Idempotently open Live Voice island + optional context/briefing\n\
       voice-stop                                           Close Live Voice Floating Island\n\
       voice-say <text> [--no-speak] [--auto-open] [--fallback-tts] [--wait-ms <ms>]\n\
                                                            Inject context or speak through active Realtime voice session\n\
       stop [--session <id>] [--all] [--reason <text>]      Stop foreground run, a single background session lane, or all lanes"
}

fn take_opt_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, CliError> {
    if let Some(val) = args.get(*idx + 1) {
        *idx += 2;
        Ok(val.clone())
    } else {
        Err(CliError::Usage(format!("missing value for `{flag}`")))
    }
}

fn validate_mode(raw: &str) -> Result<String, CliError> {
    let norm = raw.trim().to_ascii_lowercase();
    match norm.as_str() {
        "drive" | "background" | "preview" => Ok(norm),
        _ => Err(CliError::Usage(format!(
            "invalid --mode `{raw}` (expected `drive`, `background`, or `preview`)"
        ))),
    }
}

fn parse_bool_str(raw: &str, flag: &str) -> Result<bool, CliError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(CliError::Usage(format!(
            "invalid boolean value `{raw}` for `{flag}` (expected `true` or `false`)"
        ))),
    }
}

pub fn parse_cli_args(args: &[String], default_url: &str) -> Result<CliInvocation, CliError> {
    let mut url = default_url.trim().to_string();
    if url.is_empty() {
        url = DEFAULT_MCP_URL.to_string();
    }
    let mut compact = false;
    let mut save_image: Option<String> = None;
    let mut filtered: Vec<String> = Vec::with_capacity(args.len());

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-h" || arg == "--help" {
            return Ok(CliInvocation {
                url,
                compact,
                save_image,
                tool_args: None,
            });
        }
        if arg == "--compact" {
            compact = true;
            i += 1;
            continue;
        }
        let is_launch_cmd = filtered.first().map(String::as_str) == Some("launch");
        if arg == "--url" && !is_launch_cmd {
            url = take_opt_value(args, &mut i, "--url")?;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--url=")
            && !is_launch_cmd
        {
            if rest.trim().is_empty() {
                return Err(CliError::Usage("missing value for `--url`".to_string()));
            }
            url = rest.trim().to_string();
            i += 1;
            continue;
        }
        if arg == "--port" {
            let raw_port = take_opt_value(args, &mut i, "--port")?;
            let port = raw_port
                .trim()
                .parse::<u16>()
                .map_err(|_| CliError::Usage(format!("invalid --port `{raw_port}`")))?;
            url = format!("http://127.0.0.1:{port}/mcp");
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--port=") {
            let port = rest
                .trim()
                .parse::<u16>()
                .map_err(|_| CliError::Usage(format!("invalid --port `{rest}`")))?;
            url = format!("http://127.0.0.1:{port}/mcp");
            i += 1;
            continue;
        }
        if arg == "--save-image" {
            save_image = Some(take_opt_value(args, &mut i, "--save-image")?);
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--save-image=") {
            if rest.trim().is_empty() {
                return Err(CliError::Usage(
                    "missing value for `--save-image`".to_string(),
                ));
            }
            save_image = Some(rest.trim().to_string());
            i += 1;
            continue;
        }
        filtered.push(arg.clone());
        i += 1;
    }

    if filtered.is_empty() {
        return Ok(CliInvocation {
            url,
            compact,
            save_image,
            tool_args: None,
        });
    }

    let cmd = filtered[0].as_str();
    let rest = &filtered[1..];
    let tool_args = match cmd {
        "help" => {
            return Ok(CliInvocation {
                url,
                compact,
                save_image,
                tool_args: None,
            });
        }
        "status" => parse_status_cmd(rest)?,
        "lanes" => parse_lanes_cmd(rest)?,
        "apps" => parse_apps_cmd(rest)?,
        "windows" => parse_windows_cmd(rest)?,
        "observe" => parse_observe_cmd(rest)?,
        "launch" => parse_launch_cmd(rest)?,
        "act" => parse_act_cmd(rest)?,
        "apply" => parse_apply_cmd(rest)?,
        "draft" if rest.len() > 1 => parse_short_draft(rest)?,
        "draft-status" if rest.len() == 2 && rest[0] == "--request-id" => {
            json!({"op":"draft","tool":"skyglide_status","lookup":request_id(&rest[1])?})
        }
        "draft" | "draft-status" | "draft-observe" | "draft-continue" | "draft-cancel" => {
            let [spec] = rest else {
                return Err(CliError::Usage(
                    "draft command expects JSON or @file".into(),
                ));
            };
            let text = if let Some(path) = spec.strip_prefix('@') {
                std::fs::read_to_string(path).map_err(|e| CliError::Runtime(e.to_string()))?
            } else {
                spec.clone()
            };
            let body: Value = serde_json::from_str(&text)
                .map_err(|_| CliError::Usage("invalid draft JSON".into()))?;
            let suffix = cmd.strip_prefix("draft-").unwrap_or("task");
            json!({"op":"draft","tool":format!("skyglide_{suffix}"),"request":body})
        }
        "task" => parse_task_cmd(rest)?,
        "workflow" => parse_workflow_cmd(rest)?,
        "agents" => parse_agents_cmd(rest)?,
        "handoff" => parse_handoff_cmd(rest)?,
        "agent-read" | "agent_read" => parse_agent_read_cmd(rest)?,
        "voice-status" | "voice_status" => parse_voice_status_cmd(rest)?,
        "voice-start" | "voice_start" => parse_voice_start_cmd(rest)?,
        "voice-stop" | "voice_stop" => parse_voice_stop_cmd(rest)?,
        "voice-say" | "voice_say" => parse_voice_say_cmd(rest)?,
        "stop" => parse_stop_cmd(rest)?,
        other => {
            return Err(CliError::Usage(format!(
                "unknown command `{other}` (run `skyglide --help` for usage)"
            )));
        }
    };

    if tool_args["op"] == "draft" && save_image.is_some() {
        return Err(CliError::Usage("draft has no image output".into()));
    }
    Ok(CliInvocation {
        url,
        compact,
        save_image,
        tool_args: Some(tool_args),
    })
}

fn request_id(s: &str) -> Result<&str, CliError> {
    if s.is_empty()
        || s.len() > 128
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(CliError::Usage("invalid --request-id".into()));
    }
    Ok(s)
}

/// The short form never invokes the general task planner or accepts an action DSL.
pub fn parse_short_draft(args: &[String]) -> Result<Value, CliError> {
    let usage = || {
        CliError::Usage(
            "draft <goal> --window-id <id> --request-id <key> [--mode background]".into(),
        )
    };
    let (goal, mut flags) = args.split_first().ok_or_else(usage)?;
    if goal.trim().is_empty() || goal.starts_with(['-', '@']) {
        return Err(usage());
    }
    let (mut window, mut key, mut mode) = (None, None, false);
    while let [flag, value, tail @ ..] = flags {
        match flag.as_str() {
            "--window-id" if window.is_none() => {
                window = Some(
                    value
                        .parse::<u32>()
                        .ok()
                        .filter(|id| *id > 0)
                        .ok_or_else(usage)?,
                );
            }
            "--request-id" if key.is_none() => key = Some(request_id(value)?),
            "--mode" if !mode && value == "background" => mode = true,
            _ => return Err(usage()),
        }
        flags = tail;
    }
    if !flags.is_empty() {
        return Err(usage());
    }
    Ok(
        json!({"op":"draft", "tool":"skyglide_task", "short":true, "request":{
            "goal":goal, "windowId":window.ok_or_else(usage)?, "request_id":key.ok_or_else(usage)?,
            "mode":"background"
        }}),
    )
}

fn parse_status_cmd(args: &[String]) -> Result<Value, CliError> {
    if let Some(extra) = args.first() {
        return Err(CliError::Usage(format!(
            "unexpected argument `{extra}` for `status`"
        )));
    }
    Ok(json!({ "op": "status" }))
}

fn parse_lanes_cmd(args: &[String]) -> Result<Value, CliError> {
    if let Some(extra) = args.first() {
        return Err(CliError::Usage(format!(
            "unexpected argument `{extra}` for `lanes`"
        )));
    }
    Ok(json!({ "op": "lanes" }))
}

fn try_parse_session_flag(
    args: &[String],
    idx: &mut usize,
    map: &mut Map<String, Value>,
) -> Result<bool, CliError> {
    match args[*idx].as_str() {
        "--session" | "--lane" => {
            let flag = args[*idx].clone();
            let s = take_opt_value(args, idx, &flag)?;
            map.insert("session".to_string(), json!(s));
            Ok(true)
        }
        s if s.starts_with("--session=") => {
            let val = s.trim_start_matches("--session=");
            if val.trim().is_empty() {
                return Err(CliError::Usage("missing value for `--session`".to_string()));
            }
            map.insert("session".to_string(), json!(val));
            *idx += 1;
            Ok(true)
        }
        s if s.starts_with("--lane=") => {
            let val = s.trim_start_matches("--lane=");
            if val.trim().is_empty() {
                return Err(CliError::Usage("missing value for `--lane`".to_string()));
            }
            map.insert("session".to_string(), json!(val));
            *idx += 1;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn parse_apps_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("apps"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--installed" => {
                map.insert("installed".to_string(), json!(true));
                i += 1;
            }
            "--query" => {
                let q = take_opt_value(args, &mut i, "--query")?;
                map.insert("query".to_string(), json!(q));
            }
            s if s.starts_with("--query=") => {
                map.insert("query".to_string(), json!(s.trim_start_matches("--query=")));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `apps`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if !positionals.is_empty() && !map.contains_key("query") {
        map.insert("query".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn parse_windows_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("windows"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pid" => {
                let raw = take_opt_value(args, &mut i, "--pid")?;
                let pid = raw
                    .parse::<i32>()
                    .map_err(|_| CliError::Usage(format!("invalid --pid `{raw}`")))?;
                map.insert("pid".to_string(), json!(pid));
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `windows`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if !positionals.is_empty() {
        map.insert("app".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn try_parse_observe_after_flag(
    args: &[String],
    idx: &mut usize,
    map: &mut Map<String, Value>,
) -> Result<bool, CliError> {
    match args[*idx].as_str() {
        "--no-observe" => {
            map.insert("observeAfter".to_string(), json!(false));
            *idx += 1;
            Ok(true)
        }
        "--observe-after" => {
            map.insert("observeAfter".to_string(), json!(true));
            *idx += 1;
            Ok(true)
        }
        s if s.starts_with("--observe-after=") => {
            let raw = s.trim_start_matches("--observe-after=");
            map.insert(
                "observeAfter".to_string(),
                json!(parse_bool_str(raw, "--observe-after")?),
            );
            *idx += 1;
            Ok(true)
        }
        "--observe-query" => {
            let q = take_opt_value(args, idx, "--observe-query")?;
            map.insert("observeQuery".to_string(), json!(q));
            Ok(true)
        }
        s if s.starts_with("--observe-query=") => {
            map.insert(
                "observeQuery".to_string(),
                json!(s.trim_start_matches("--observe-query=")),
            );
            *idx += 1;
            Ok(true)
        }
        "--observe-max-nodes" => {
            let raw = take_opt_value(args, idx, "--observe-max-nodes")?;
            let n = raw
                .parse::<usize>()
                .map_err(|_| CliError::Usage(format!("invalid --observe-max-nodes `{raw}`")))?;
            map.insert("observeMaxNodes".to_string(), json!(n));
            Ok(true)
        }
        s if s.starts_with("--observe-max-nodes=") => {
            let raw = s.trim_start_matches("--observe-max-nodes=");
            let n = raw
                .parse::<usize>()
                .map_err(|_| CliError::Usage(format!("invalid --observe-max-nodes `{raw}`")))?;
            map.insert("observeMaxNodes".to_string(), json!(n));
            *idx += 1;
            Ok(true)
        }
        "--no-diff" => {
            map.insert("observeDiff".to_string(), json!(false));
            *idx += 1;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn parse_observe_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("observe"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_session_flag(args, &mut i, &mut map)? {
            continue;
        }
        match args[i].as_str() {
            "--query" => {
                let q = take_opt_value(args, &mut i, "--query")?;
                map.insert("query".to_string(), json!(q));
            }
            s if s.starts_with("--query=") => {
                map.insert("query".to_string(), json!(s.trim_start_matches("--query=")));
                i += 1;
            }
            "--since" => {
                let s = take_opt_value(args, &mut i, "--since")?;
                map.insert("since".to_string(), json!(s));
            }
            s if s.starts_with("--since=") => {
                map.insert("since".to_string(), json!(s.trim_start_matches("--since=")));
                i += 1;
            }
            "--max-nodes" => {
                let raw = take_opt_value(args, &mut i, "--max-nodes")?;
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --max-nodes `{raw}`")))?;
                map.insert("maxNodes".to_string(), json!(n));
            }
            s if s.starts_with("--max-nodes=") => {
                let raw = s.trim_start_matches("--max-nodes=");
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --max-nodes `{raw}`")))?;
                map.insert("maxNodes".to_string(), json!(n));
                i += 1;
            }
            "--window" => {
                let w = take_opt_value(args, &mut i, "--window")?;
                map.insert("window".to_string(), json!(w));
            }
            "--window-id" => {
                let raw = take_opt_value(args, &mut i, "--window-id")?;
                let wid = raw
                    .parse::<u32>()
                    .map_err(|_| CliError::Usage(format!("invalid --window-id `{raw}`")))?;
                map.insert("windowId".to_string(), json!(wid));
            }
            s if s.starts_with("--window-id=") => {
                let raw = s.trim_start_matches("--window-id=");
                let wid = raw
                    .parse::<u32>()
                    .map_err(|_| CliError::Usage(format!("invalid --window-id `{raw}`")))?;
                map.insert("windowId".to_string(), json!(wid));
                i += 1;
            }
            "--pid" => {
                let raw = take_opt_value(args, &mut i, "--pid")?;
                let pid = raw
                    .parse::<i32>()
                    .map_err(|_| CliError::Usage(format!("invalid --pid `{raw}`")))?;
                map.insert("pid".to_string(), json!(pid));
            }
            "--som" => {
                map.insert("som".to_string(), json!(true));
                i += 1;
            }
            "--ocr" => {
                map.insert("ocr".to_string(), json!(true));
                i += 1;
            }
            "--menus" => {
                map.insert("includeMenus".to_string(), json!(true));
                i += 1;
            }
            "--vision" => {
                map.insert("vision".to_string(), json!(true));
                i += 1;
            }
            "--table" => {
                map.insert("table".to_string(), json!(true));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `observe`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if !positionals.is_empty() {
        map.insert("app".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn parse_launch_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("launch"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_observe_after_flag(args, &mut i, &mut map)?
            || try_parse_session_flag(args, &mut i, &mut map)?
        {
            continue;
        }
        match args[i].as_str() {
            "--new-window" => {
                map.insert("newWindow".to_string(), json!(true));
                i += 1;
            }
            "--url" => {
                let u = take_opt_value(args, &mut i, "--url")?;
                map.insert("url".to_string(), json!(u));
            }
            s if s.starts_with("--url=") => {
                let u = s.trim_start_matches("--url=");
                if u.trim().is_empty() {
                    return Err(CliError::Usage("missing value for `--url`".to_string()));
                }
                map.insert("url".to_string(), json!(u));
                i += 1;
            }
            "--mode" => {
                let raw = take_opt_value(args, &mut i, "--mode")?;
                map.insert("mode".to_string(), json!(validate_mode(&raw)?));
            }
            s if s.starts_with("--mode=") => {
                let raw = s.trim_start_matches("--mode=");
                map.insert("mode".to_string(), json!(validate_mode(raw)?));
                i += 1;
            }
            "--via-dock" => {
                let raw = take_opt_value(args, &mut i, "--via-dock")?;
                map.insert(
                    "viaDock".to_string(),
                    json!(parse_bool_str(&raw, "--via-dock")?),
                );
            }
            s if s.starts_with("--via-dock=") => {
                let raw = s.trim_start_matches("--via-dock=");
                map.insert(
                    "viaDock".to_string(),
                    json!(parse_bool_str(raw, "--via-dock")?),
                );
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `launch`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.is_empty() {
        return Err(CliError::Usage(
            "usage: skyglide launch <app> [--mode drive|background|preview]".to_string(),
        ));
    }
    map.insert("app".to_string(), json!(positionals.join(" ")));
    Ok(Value::Object(map))
}

fn parse_act_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("act"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_observe_after_flag(args, &mut i, &mut map)?
            || try_parse_session_flag(args, &mut i, &mut map)?
        {
            continue;
        }
        match args[i].as_str() {
            "--pid" => {
                let v = take_opt_value(args, &mut i, "--pid")?
                    .parse::<i32>()
                    .map_err(|_| CliError::Usage("invalid PID".into()))?;
                map.insert("pid".into(), json!(v));
            }
            "--mode" => {
                let raw = take_opt_value(args, &mut i, "--mode")?;
                map.insert("mode".to_string(), json!(validate_mode(&raw)?));
            }
            s if s.starts_with("--mode=") => {
                let raw = s.trim_start_matches("--mode=");
                map.insert("mode".to_string(), json!(validate_mode(raw)?));
                i += 1;
            }
            "--allow-risky" => {
                map.insert("allowRisky".to_string(), json!(true));
                i += 1;
            }
            "--menus" => {
                map.insert("includeMenus".to_string(), json!(true));
                i += 1;
            }
            "--window" => {
                let w = take_opt_value(args, &mut i, "--window")?;
                map.insert("window".to_string(), json!(w));
            }
            "--window-id" => {
                let raw = take_opt_value(args, &mut i, "--window-id")?;
                let wid = raw
                    .parse::<u32>()
                    .map_err(|_| CliError::Usage(format!("invalid --window-id `{raw}`")))?;
                map.insert("windowId".to_string(), json!(wid));
            }
            s if s.starts_with("--window-id=") => {
                let raw = s.trim_start_matches("--window-id=");
                let wid = raw
                    .parse::<u32>()
                    .map_err(|_| CliError::Usage(format!("invalid --window-id `{raw}`")))?;
                map.insert("windowId".to_string(), json!(wid));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `act`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.len() < 2 {
        return Err(CliError::Usage(
            "usage: skyglide act <app> <plan> [--mode drive|background|preview]".to_string(),
        ));
    }
    map.insert("app".to_string(), json!(positionals[0]));
    let plan = if positionals.len() == 2 {
        positionals[1].clone()
    } else {
        positionals[1..].join("\n")
    };
    map.insert("plan".to_string(), json!(plan));
    Ok(Value::Object(map))
}

fn parse_workflow_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("workflow"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_observe_after_flag(args, &mut i, &mut map)?
            || try_parse_session_flag(args, &mut i, &mut map)?
        {
            continue;
        }
        match args[i].as_str() {
            "--mode" => {
                let raw = take_opt_value(args, &mut i, "--mode")?;
                map.insert("mode".to_string(), json!(validate_mode(&raw)?));
            }
            s if s.starts_with("--mode=") => {
                let raw = s.trim_start_matches("--mode=");
                map.insert("mode".to_string(), json!(validate_mode(raw)?));
                i += 1;
            }
            "--allow-risky" => {
                map.insert("allowRisky".to_string(), json!(true));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unknown flag `{s}` for `workflow`"
                )));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.len() != 1 {
        return Err(CliError::Usage(
            "usage: skyglide workflow <json-or-@file> [--mode drive|background|preview]"
                .to_string(),
        ));
    }

    let spec = positionals[0].as_str();
    let raw_json = if let Some(path) = spec.strip_prefix('@') {
        if path.trim().is_empty() {
            return Err(CliError::Usage(
                "workflow file path after `@` cannot be empty".to_string(),
            ));
        }
        std::fs::read_to_string(path)
            .map_err(|e| CliError::Runtime(format!("failed to read workflow file `{path}`: {e}")))?
    } else {
        spec.to_string()
    };

    let parsed: Value = serde_json::from_str(raw_json.trim())
        .map_err(|e| CliError::Usage(format!("invalid workflow JSON: {e}")))?;
    map.insert("workflow".to_string(), parsed);
    Ok(Value::Object(map))
}

fn parse_stop_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("stop"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_session_flag(args, &mut i, &mut map)? {
            continue;
        }
        match args[i].as_str() {
            "--all" => {
                map.insert("all".to_string(), json!(true));
                i += 1;
            }
            "--reason" => {
                let reason = take_opt_value(args, &mut i, "--reason")?;
                map.insert("reason".to_string(), json!(reason));
            }
            s if s.starts_with("--reason=") => {
                map.insert(
                    "reason".to_string(),
                    json!(s.trim_start_matches("--reason=")),
                );
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `stop`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if !positionals.is_empty() && !map.contains_key("reason") {
        map.insert("reason".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn parse_agents_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("agents"));
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                let w = take_opt_value(args, &mut i, "--workspace")?;
                map.insert("workspace".to_string(), json!(w));
            }
            s if s.starts_with("--workspace=") => {
                map.insert(
                    "workspace".to_string(),
                    json!(s.trim_start_matches("--workspace=")),
                );
                i += 1;
            }
            "--state" => {
                let st = take_opt_value(args, &mut i, "--state")?;
                map.insert("state".to_string(), json!(st));
            }
            s if s.starts_with("--state=") => {
                map.insert("state".to_string(), json!(s.trim_start_matches("--state=")));
                i += 1;
            }
            "--limit" => {
                let raw = take_opt_value(args, &mut i, "--limit")?;
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
            }
            s if s.starts_with("--limit=") => {
                let raw = s.trim_start_matches("--limit=");
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
                i += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `agents`"
                )));
            }
        }
    }
    Ok(Value::Object(map))
}

fn parse_handoff_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("handoff"));
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--delivery" => {
                let d = take_opt_value(args, &mut i, "--delivery")?;
                let norm = d.trim().to_ascii_lowercase();
                if !matches!(norm.as_str(), "new_chat" | "active_chat" | "session") {
                    return Err(CliError::Usage(format!(
                        "invalid --delivery `{d}` (expected `new_chat`, `active_chat`, or `session`)"
                    )));
                }
                map.insert("delivery".to_string(), json!(norm));
            }
            s if s.starts_with("--delivery=") => {
                let d = s
                    .trim_start_matches("--delivery=")
                    .trim()
                    .to_ascii_lowercase();
                if !matches!(d.as_str(), "new_chat" | "active_chat" | "session") {
                    return Err(CliError::Usage(format!(
                        "invalid --delivery `{d}` (expected `new_chat`, `active_chat`, or `session`)"
                    )));
                }
                map.insert("delivery".to_string(), json!(d));
                i += 1;
            }
            "--session" | "--session-id" => {
                let flag = args[i].clone();
                let s = take_opt_value(args, &mut i, &flag)?;
                map.insert("sessionId".to_string(), json!(s));
            }
            s if s.starts_with("--session=") => {
                map.insert(
                    "sessionId".to_string(),
                    json!(s.trim_start_matches("--session=")),
                );
                i += 1;
            }
            "--query" | "--session-query" => {
                let flag = args[i].clone();
                let q = take_opt_value(args, &mut i, &flag)?;
                map.insert("sessionQuery".to_string(), json!(q));
            }
            s if s.starts_with("--query=") => {
                map.insert(
                    "sessionQuery".to_string(),
                    json!(s.trim_start_matches("--query=")),
                );
                i += 1;
            }
            "--workspace" => {
                let w = take_opt_value(args, &mut i, "--workspace")?;
                map.insert("workspace".to_string(), json!(w));
            }
            s if s.starts_with("--workspace=") => {
                map.insert(
                    "workspace".to_string(),
                    json!(s.trim_start_matches("--workspace=")),
                );
                i += 1;
            }
            "--agent" => {
                let a = take_opt_value(args, &mut i, "--agent")?;
                map.insert("agent".to_string(), json!(a));
            }
            s if s.starts_with("--agent=") => {
                map.insert("agent".to_string(), json!(s.trim_start_matches("--agent=")));
                i += 1;
            }
            "--app" => {
                let a = take_opt_value(args, &mut i, "--app")?;
                map.insert("app".to_string(), json!(a));
            }
            s if s.starts_with("--app=") => {
                map.insert("app".to_string(), json!(s.trim_start_matches("--app=")));
                i += 1;
            }
            "--no-screen" => {
                map.insert("attachScreen".to_string(), json!(false));
                i += 1;
            }
            "--no-ocr" => {
                map.insert("includeOcr".to_string(), json!(false));
                i += 1;
            }
            "--no-focus" => {
                map.insert("focus".to_string(), json!(false));
                i += 1;
            }
            "--now" => {
                map.insert("now".to_string(), json!(true));
                i += 1;
            }
            "--notes" => {
                let n = take_opt_value(args, &mut i, "--notes")?;
                map.insert("screenNotes".to_string(), json!(n));
            }
            s if s.starts_with("--notes=") => {
                map.insert(
                    "screenNotes".to_string(),
                    json!(s.trim_start_matches("--notes=")),
                );
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `handoff`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.is_empty() {
        return Err(CliError::Usage(
            "usage: skyglide handoff \"<prompt>\" [--delivery new_chat|active_chat|session] [--workspace <w>] [--app <app>] [--no-screen] [--no-focus] [--notes \"<notes>\"]"
                .to_string(),
        ));
    }
    map.insert("prompt".to_string(), json!(positionals.join(" ")));
    Ok(Value::Object(map))
}

fn parse_agent_read_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("agent_read"));
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--query" | "--session-query" => {
                let flag = args[i].clone();
                let q = take_opt_value(args, &mut i, &flag)?;
                map.insert("sessionQuery".to_string(), json!(q));
            }
            s if s.starts_with("--query=") => {
                map.insert(
                    "sessionQuery".to_string(),
                    json!(s.trim_start_matches("--query=")),
                );
                i += 1;
            }
            "--limit" => {
                let raw = take_opt_value(args, &mut i, "--limit")?;
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
            }
            s if s.starts_with("--limit=") => {
                let raw = s.trim_start_matches("--limit=");
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unknown flag `{s}` for `agent-read`"
                )));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }
    if !positionals.is_empty() {
        map.insert("sessionId".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn parse_apply_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut mode: Option<String> = None;
    let mut allow_risky = false;
    let mut extra_obs_flags = Map::new();
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_observe_after_flag(args, &mut i, &mut extra_obs_flags)?
            || try_parse_session_flag(args, &mut i, &mut extra_obs_flags)?
        {
            continue;
        }
        match args[i].as_str() {
            "--mode" => {
                let raw = take_opt_value(args, &mut i, "--mode")?;
                mode = Some(validate_mode(&raw)?);
            }
            s if s.starts_with("--mode=") => {
                let raw = s.trim_start_matches("--mode=");
                mode = Some(validate_mode(raw)?);
                i += 1;
            }
            "--allow-risky" => {
                allow_risky = true;
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `apply`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.len() != 2 {
        return Err(CliError::Usage(
            "usage: skyglide apply <app> <json-or-@file> [--mode drive|background|preview] [--allow-risky]"
                .to_string(),
        ));
    }

    let app = positionals[0].clone();
    let spec = positionals[1].as_str();
    let raw_json = if let Some(path) = spec.strip_prefix('@') {
        if path.trim().is_empty() {
            return Err(CliError::Usage(
                "apply file path after `@` cannot be empty".to_string(),
            ));
        }
        std::fs::read_to_string(path)
            .map_err(|e| CliError::Runtime(format!("failed to read apply file `{path}`: {e}")))?
    } else {
        spec.to_string()
    };

    let parsed: Value = serde_json::from_str(raw_json.trim())
        .map_err(|e| CliError::Usage(format!("invalid apply JSON: {e}")))?;

    let mut map = Map::new();
    match parsed {
        Value::Object(obj) => {
            for (k, v) in obj {
                map.insert(k, v);
            }
        }
        Value::Array(arr) => {
            let looks_like_batch_items = !arr.is_empty()
                && arr.iter().all(|item| {
                    item.as_object().is_some_and(|o| {
                        o.contains_key("target")
                            && !o.contains_key("action")
                            && !o.contains_key("verb")
                            && !o.contains_key("op")
                            && !o.contains_key("dsl")
                    })
                });
            if looks_like_batch_items {
                map.insert("items".to_string(), Value::Array(arr));
            } else {
                map.insert("actions".to_string(), Value::Array(arr));
            }
        }
        other => {
            return Err(CliError::Usage(format!(
                "apply JSON must be an object or array, got {other}"
            )));
        }
    }

    map.insert("op".to_string(), json!("apply"));
    map.insert("app".to_string(), json!(app));
    if let Some(m) = mode {
        map.insert("mode".to_string(), json!(m));
    }
    if allow_risky {
        map.insert("allowRisky".to_string(), json!(true));
    }
    for (k, v) in extra_obs_flags {
        map.insert(k, v);
    }
    Ok(Value::Object(map))
}

fn parse_task_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("task"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if try_parse_session_flag(args, &mut i, &mut map)? {
            continue;
        }
        match args[i].as_str() {
            "--app" => {
                let a = take_opt_value(args, &mut i, "--app")?;
                map.insert("app".to_string(), json!(a));
            }
            s if s.starts_with("--app=") => {
                map.insert("app".to_string(), json!(s.trim_start_matches("--app=")));
                i += 1;
            }
            "--mode" => {
                let raw = take_opt_value(args, &mut i, "--mode")?;
                map.insert("mode".to_string(), json!(validate_mode(&raw)?));
            }
            s if s.starts_with("--mode=") => {
                let raw = s.trim_start_matches("--mode=");
                map.insert("mode".to_string(), json!(validate_mode(raw)?));
                i += 1;
            }
            "--allow-risky" => {
                map.insert("allowRisky".to_string(), json!(true));
                i += 1;
            }
            "--rounds" => {
                let raw = take_opt_value(args, &mut i, "--rounds")?;
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --rounds `{raw}`")))?;
                map.insert("rounds".to_string(), json!(n));
            }
            s if s.starts_with("--rounds=") => {
                let raw = s.trim_start_matches("--rounds=");
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --rounds `{raw}`")))?;
                map.insert("rounds".to_string(), json!(n));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("unknown flag `{s}` for `task`")));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.is_empty() {
        return Err(CliError::Usage(
            "usage: skyglide task \"<goal>\" [--app <app>] [--mode drive|background|preview] [--allow-risky]"
                .to_string(),
        ));
    }
    map.insert("goal".to_string(), json!(positionals.join(" ")));
    Ok(Value::Object(map))
}

fn parse_voice_status_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("voice_status"));
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--limit" => {
                let raw = take_opt_value(args, &mut i, "--limit")?;
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
            }
            s if s.starts_with("--limit=") => {
                let raw = s.trim_start_matches("--limit=");
                let n = raw
                    .parse::<usize>()
                    .map_err(|_| CliError::Usage(format!("invalid --limit `{raw}`")))?;
                map.insert("limit".to_string(), json!(n));
                i += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `voice-status`"
                )));
            }
        }
    }
    Ok(Value::Object(map))
}

fn parse_voice_start_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("voice_start"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--say" => {
                let s = take_opt_value(args, &mut i, "--say")?;
                map.insert("say".to_string(), json!(s));
            }
            s if s.starts_with("--say=") => {
                map.insert("say".to_string(), json!(s.trim_start_matches("--say=")));
                i += 1;
            }
            "--context" => {
                let c = take_opt_value(args, &mut i, "--context")?;
                map.insert("context".to_string(), json!(c));
            }
            s if s.starts_with("--context=") => {
                map.insert(
                    "context".to_string(),
                    json!(s.trim_start_matches("--context=")),
                );
                i += 1;
            }
            "--no-speak" => {
                map.insert("speak".to_string(), json!(false));
                i += 1;
            }
            "--wait-ms" => {
                let raw = take_opt_value(args, &mut i, "--wait-ms")?;
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("invalid --wait-ms `{raw}`")))?;
                map.insert("waitReadyMs".to_string(), json!(ms));
            }
            s if s.starts_with("--wait-ms=") => {
                let raw = s.trim_start_matches("--wait-ms=");
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("invalid --wait-ms `{raw}`")))?;
                map.insert("waitReadyMs".to_string(), json!(ms));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unknown flag `{s}` for `voice-start`"
                )));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if !positionals.is_empty() && !map.contains_key("say") {
        map.insert("say".to_string(), json!(positionals.join(" ")));
    }
    Ok(Value::Object(map))
}

fn parse_voice_stop_cmd(args: &[String]) -> Result<Value, CliError> {
    if let Some(extra) = args.first() {
        return Err(CliError::Usage(format!(
            "unexpected argument `{extra}` for `voice-stop`"
        )));
    }
    Ok(json!({ "op": "voice_stop" }))
}

fn parse_voice_say_cmd(args: &[String]) -> Result<Value, CliError> {
    let mut map = Map::new();
    map.insert("op".to_string(), json!("voice_say"));
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--no-speak" => {
                map.insert("speak".to_string(), json!(false));
                i += 1;
            }
            "--auto-open" => {
                map.insert("autoOpen".to_string(), json!(true));
                i += 1;
            }
            "--fallback-tts" => {
                map.insert("fallbackTts".to_string(), json!(true));
                i += 1;
            }
            "--wait-ms" => {
                let raw = take_opt_value(args, &mut i, "--wait-ms")?;
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("invalid --wait-ms `{raw}`")))?;
                map.insert("waitReadyMs".to_string(), json!(ms));
            }
            s if s.starts_with("--wait-ms=") => {
                let raw = s.trim_start_matches("--wait-ms=");
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("invalid --wait-ms `{raw}`")))?;
                map.insert("waitReadyMs".to_string(), json!(ms));
                i += 1;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "unknown flag `{s}` for `voice-say`"
                )));
            }
            pos => {
                positionals.push(pos.to_string());
                i += 1;
            }
        }
    }

    if positionals.is_empty() {
        return Err(CliError::Usage(
            "usage: skyglide voice-say \"<text>\" [--no-speak] [--auto-open] [--fallback-tts] [--wait-ms <ms>]"
                .to_string(),
        ));
    }
    map.insert("text".to_string(), json!(positionals.join(" ")));
    Ok(Value::Object(map))
}

// The local CLI retains its own server-issued capability across invocations.
// The JSON request cannot select another caller or an arbitrary MCP tool.
async fn draft_session(
    client: &reqwest::Client,
    endpoint: &str,
    lookup: bool,
) -> Result<String, CliError> {
    use crate::engine::journal::{digest, private_file, root};
    use std::io::{Read, Write};
    let err = |e: std::io::Error| CliError::Runtime(e.to_string());
    let url =
        reqwest::Url::parse(endpoint).map_err(|_| CliError::Usage("invalid endpoint".into()))?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || url.path() != "/mcp/tasks"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(CliError::Usage(
            "draft requires 127.0.0.1 /mcp/tasks".into(),
        ));
    }
    let path = root()
        .map_err(err)?
        .join(format!("cli-{}", digest(endpoint)));
    let mut f = private_file(&path).map_err(err)?;
    f.lock().map_err(err)?;
    let mut owner = String::new();
    f.read_to_string(&mut owner).map_err(err)?;
    if owner.is_empty() {
        if lookup {
            return Err(CliError::Runtime(
                "task session unavailable; do not resubmit".into(),
            ));
        }
        let init = json!({
            "jsonrpc":"2.0","id":0,"method":"initialize",
            "params":{"protocolVersion":crate::mcp::MCP_PROTOCOL_VERSION,"capabilities":{},
                "clientInfo":{"name":"skyglide-cli","version":env!("CARGO_PKG_VERSION")}}
        });
        let response = client
            .post(endpoint)
            .timeout(Duration::from_secs(3))
            .json(&init)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| CliError::Runtime(e.to_string()))?;
        owner = response
            .headers()
            .get("mcp-session-id")
            .and_then(|h| h.to_str().ok())
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
            .ok_or_else(|| CliError::Runtime("missing task session".into()))?
            .to_owned();
        let hello: Value = response
            .json()
            .await
            .map_err(|_| CliError::Runtime("invalid task handshake".into()))?;
        if hello["id"] != 0 || hello["result"]["serverInfo"]["name"] != "skyglide-draft" {
            return Err(CliError::Runtime("unexpected task service".into()));
        }
        f.write_all(owner.as_bytes()).map_err(err)?;
        f.sync_all().map_err(err)?;
    }
    uuid::Uuid::parse_str(&owner).map_err(|_| CliError::Runtime("invalid task session".into()))?;
    Ok(owner)
}

fn verify_draft_reply(payload: &Value, id: &str, window: Option<&Value>) -> Result<(), CliError> {
    if payload["task_id"] != id
        || payload["sent"] != false
        || window.is_some_and(|w| payload["windowId"] != *w || payload["mode"] != "background")
        || (payload["status"] == "verified"
            && (payload["completed_scope"] != "draft_only"
                || payload["focusPreserved"] != true
                || ["draft", "comment_ref", "work_ref"]
                    .iter()
                    .any(|key| payload[key].as_str().is_none_or(str::is_empty))))
    {
        return Err(CliError::Runtime(
            "unconfirmed task evidence; do not resubmit".into(),
        ));
    }
    Ok(())
}

async fn read_tool_response(
    post: reqwest::RequestBuilder,
    endpoint: &str,
    rpc_body: &Value,
    draft: bool,
) -> Result<(Value, Value), CliError> {
    let resp = post
        .header("Accept", "application/json")
        .json(rpc_body)
        .send()
        .await
        .map_err(|e| {
            CliError::Runtime(format!(
                "failed to reach SkyGlide daemon at {}: {e} (ensure SkyGlide is running)",
                endpoint
            ))
        })?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| CliError::Runtime(format!("failed to read daemon response: {e}")))?;

    if !status.is_success() {
        if draft {
            return Err(CliError::Runtime(format!(
                "task HTTP {status}; do not resubmit"
            )));
        }
        return Err(CliError::Runtime(format!(
            "daemon returned HTTP {status}: {}",
            body_text.trim()
        )));
    }

    let rpc_resp: Value = serde_json::from_str(&body_text)
        .map_err(|e| CliError::Runtime(format!("invalid JSON-RPC response from daemon: {e}")))?;
    if draft && (rpc_resp["id"] != 1 || rpc_resp["jsonrpc"] != "2.0") {
        return Err(CliError::Runtime("unconfirmed task response".into()));
    }

    if let Some(err) = rpc_resp.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown JSON-RPC error");
        return Err(CliError::Runtime(msg.to_string()));
    }

    let result = rpc_resp
        .get("result")
        .ok_or_else(|| CliError::Runtime("missing `result` in JSON-RPC response".to_string()))?;

    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if is_error {
        let msg = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("skyglide tool returned an error");
        return Err(CliError::Runtime(msg.to_string()));
    }

    let payload = if let Some(structured) = result.get("structuredContent") {
        structured.clone()
    } else if let Some(text) = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
    {
        serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.to_string()))
    } else {
        result.clone()
    };

    Ok((payload, rpc_resp))
}

pub async fn execute_cli(inv: &CliInvocation) -> Result<String, CliError> {
    execute_via(inv, None).await
}
async fn execute_via(
    inv: &CliInvocation,
    shared: Option<(reqwest::Client, String)>,
) -> Result<String, CliError> {
    let Some(ref tool_args) = inv.tool_args else {
        return Ok(usage_text().to_string());
    };

    let draft = tool_args["op"] == "draft";
    let builder = reqwest::Client::builder();
    let client = if let Some((c, _)) = &shared {
        c.clone()
    } else {
        if draft {
            builder.retry(reqwest::retry::never())
        } else {
            builder
        }
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| CliError::Runtime(format!("failed to build HTTP client: {e}")))?
    };

    if inv.url == STANDALONE_MCP_URL {
        // Never route a standalone action to an unrelated listener or a plugin after quit.
        let unavailable = || {
            CliError::Runtime(
                "Open the matching SkyGlide.app and wait for its engine on 127.0.0.1:17441".into(),
            )
        };
        let health: Value = client
            .get("http://127.0.0.1:17441/health")
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| unavailable())?
            .json()
            .await
            .map_err(|_| unavailable())?;
        if health["service"] != "skyglide-daemon"
            || health["standalone"] != true
            || health["version"] != env!("CARGO_PKG_VERSION")
        {
            return Err(unavailable());
        }
    }

    let mut endpoint = inv.url.clone();
    let mut session = None;
    let mut expected_task = None;
    let mut arguments = if draft {
        tool_args["request"].clone()
    } else {
        tool_args.clone()
    };
    if draft {
        if shared.is_none() && !endpoint.ends_with("/mcp/tasks") {
            endpoint = format!("{}/tasks", endpoint.trim_end_matches('/'));
        }
        let lookup = tool_args["lookup"].as_str();
        let owner = if let Some((_, o)) = &shared {
            o.clone()
        } else {
            draft_session(&client, &endpoint, lookup.is_some()).await?
        };
        if let Some(key) = lookup {
            arguments = json!({"task_id":crate::engine::draft::request_key(&owner,key)});
        }
        expected_task = arguments["request_id"]
            .as_str()
            .map(|k| crate::engine::draft::request_key(&owner, k))
            .or_else(|| arguments["task_id"].as_str().map(String::from));
        if shared.is_none() {
            session = Some(owner);
        }
    }
    // Short form: one submission, then bounded read-only queries on the same
    // capability. A transport failure never returns to submission.
    let short = tool_args["short"] == true;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(7);
    let mut query = false;
    let (mut payload, reply) = loop {
        let rpc_body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": if query {"skyglide_status"} else if draft {tool_args["tool"].as_str().unwrap_or_default()} else {"skyglide"},
                "arguments": arguments
            }
        });

        let mut post = client.post(&endpoint);
        if let Some(session) = &session {
            post = post.header("Mcp-Session-Id", session);
        }
        if short {
            post = post.timeout(deadline.saturating_duration_since(tokio::time::Instant::now()));
        }
        let (payload, rpc_resp) = read_tool_response(post, &endpoint, &rpc_body, draft).await?;
        if let Some(id) = &expected_task {
            verify_draft_reply(
                &payload,
                id,
                short.then_some(&tool_args["request"]["windowId"]),
            )?;
            if short
                && crate::engine::journal::active(&payload)
                && tokio::time::Instant::now() + Duration::from_millis(100) < deadline
            {
                tokio::time::sleep(Duration::from_millis(80)).await;
                query = true;
                arguments = json!({"task_id":id});
                continue;
            }
        }
        break (payload, rpc_resp);
    };
    let result = &reply["result"];
    // Never dump raw megabytes of base64 to stdout; save image cleanly when `--save-image` is given.
    if let Value::Object(ref mut map) = payload {
        map.remove("screenshotBase64");
        map.remove("somImageBase64");
    }
    if let Some(ref save_path) = inv.save_image
        && let Some(b64) = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find(|item| {
                    item.get("type").and_then(Value::as_str) == Some("image")
                        && item.get("data").and_then(Value::as_str).is_some()
                })
            })
            .and_then(|item| item.get("data"))
            .and_then(Value::as_str)
    {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| CliError::Runtime(format!("failed to decode MCP image base64: {e}")))?;
        tokio::fs::write(save_path, &decoded).await.map_err(|e| {
            CliError::Runtime(format!("failed to save image to `{save_path}`: {e}"))
        })?;
        if let Value::Object(ref mut map) = payload {
            map.insert("savedImagePath".to_string(), json!(save_path));
        }
    }

    let formatted = if inv.compact {
        serde_json::to_string(&payload)
    } else {
        serde_json::to_string_pretty(&payload)
    }
    .map_err(|e| CliError::Runtime(format!("failed to serialize output JSON: {e}")))?;

    Ok(formatted)
}

pub async fn run_cli(args: &[String]) -> i32 {
    #[cfg(unix)]
    if args.first().is_some_and(|s| s == "--shared") {
        let result = async {
            let name = args
                .get(1)
                .ok_or_else(|| CliError::Usage("--shared CLIENT COMMAND".into()))?;
            let mut rest = args[2..].to_vec();
            let mut key = None;
            if rest.first().is_some_and(|a| a == "act")
                && let Some(i) = rest.iter().position(|a| a == "--request-id")
            {
                if i + 1 >= rest.len() {
                    return Err(CliError::Usage("missing request id".into()));
                }
                key = Some(rest.remove(i + 1));
                rest.remove(i);
            }
            let mut inv = parse_cli_args(&rest, "http://localhost/mcp")?;
            if inv.url != "http://localhost/mcp" {
                return Err(CliError::Usage(
                    "no endpoint override in shared mode".into(),
                ));
            }
            if let (Some(a), Some(k)) = (&mut inv.tool_args, key) {
                a["request_id"] = json!(k);
            }
            let c = crate::engine::shared::client(name)
                .map_err(|_| CliError::Runtime("shared service or grant unavailable".into()))?;
            execute_via(&inv, Some(c)).await
        }
        .await;
        return match result {
            Ok(s) => {
                println!("{s}");
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                e.exit_code()
            }
        };
    }
    let bundled = crate::config::is_bundled_engine();
    let default_url = std::env::var("SKYGLIDE_MCP_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| {
            if bundled {
                STANDALONE_MCP_URL
            } else {
                DEFAULT_MCP_URL
            }
            .to_string()
        });
    let inv = match parse_cli_args(args, &default_url) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("error: {e}");
            return e.exit_code();
        }
    };

    match execute_cli(&inv).await {
        Ok(out) => {
            println!("{out}");
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            if inv.tool_args.as_ref().is_some_and(|a| a["short"] == true) {
                eprintln!(
                    "Result unconfirmed. Only query draft-status --request-id with the original key and endpoint; never resubmit."
                );
            }
            e.exit_code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RuntimeConfig;
    use crate::control::build_router;
    use crate::engine::executor::SkyGlideEngine;
    use crate::platform::mock::MockPlatformDriver;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn sv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn short_draft_needs_bound_unsent_evidence() {
        let ok = json!({"task_id":"id","mode":"background","windowId":42,"status":"verified",
            "draft":"reply","comment_ref":"C","work_ref":"W","sent":false,
            "completed_scope":"draft_only","focusPreserved":true});
        assert!(verify_draft_reply(&ok, "id", Some(&json!(42))).is_ok());
        for (key, bad) in [
            ("task_id", json!("other")),
            ("mode", json!("drive")),
            ("windowId", json!(12)),
            ("sent", json!(true)),
            ("focusPreserved", json!(false)),
            ("completed_scope", json!("other")),
            ("work_ref", Value::Null),
            ("comment_ref", json!("")),
            ("draft", Value::Null),
        ] {
            let mut r = ok.clone();
            r[key] = bad;
            assert!(
                verify_draft_reply(&r, "id", Some(&json!(42))).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn detects_cli_mode_from_symlink_or_subcommand_without_affecting_daemon() {
        assert_eq!(
            cli_args_from_argv(&sv(&["/Users/demo/.local/bin/skyglide", "status"])),
            Some(sv(&["status"]))
        );
        assert_eq!(
            cli_args_from_argv(&sv(&["skyglide", "apps", "Unity"])),
            Some(sv(&["apps", "Unity"]))
        );
        assert_eq!(
            cli_args_from_argv(&sv(&[
                "/Users/demo/skyglide-daemon",
                "cli",
                "launch",
                "Unity",
                "--mode",
                "preview"
            ])),
            Some(sv(&["launch", "Unity", "--mode", "preview"]))
        );
        // Normal daemon invocations must NOT enter CLI mode
        assert_eq!(cli_args_from_argv(&sv(&["skyglide-daemon"])), None);
        assert_eq!(
            cli_args_from_argv(&sv(&["skyglide-daemon", "--port", "17429"])),
            None
        );
        assert_eq!(
            cli_args_from_argv(&sv(&["skyglide-daemon", "--stdio"])),
            None
        );
        assert_eq!(
            cli_args_from_argv(&sv(&["skyglide-daemon", "--version"])),
            None
        );
    }

    #[test]
    fn parses_all_cli_subcommands_and_flags() {
        let st = parse_cli_args(&sv(&["status", "--compact"]), DEFAULT_MCP_URL).unwrap();
        assert!(st.compact);
        assert_eq!(st.tool_args, Some(json!({ "op": "status" })));

        let apps = parse_cli_args(
            &sv(&["--url", "http://127.0.0.1:17429/mcp", "apps", "Unity"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(apps.url, "http://127.0.0.1:17429/mcp");
        assert_eq!(
            apps.tool_args,
            Some(json!({ "op": "apps", "query": "Unity" }))
        );

        let wins = parse_cli_args(&sv(&["windows", "Safari"]), DEFAULT_MCP_URL).unwrap();
        assert_eq!(
            wins.tool_args,
            Some(json!({ "op": "windows", "app": "Safari" }))
        );

        let obs = parse_cli_args(
            &sv(&[
                "observe",
                "Dock",
                "--query",
                "Unity",
                "--max-nodes",
                "40",
                "--som",
                "--menus",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            obs.tool_args,
            Some(json!({
                "op": "observe",
                "app": "Dock",
                "query": "Unity",
                "maxNodes": 40,
                "som": true,
                "includeMenus": true
            }))
        );

        let launch = parse_cli_args(
            &sv(&["launch", "菜单底部的Unity 3D", "--mode", "preview"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            launch.tool_args,
            Some(json!({
                "op": "launch",
                "app": "菜单底部的Unity 3D",
                "mode": "preview"
            }))
        );

        let act = parse_cli_args(
            &sv(&[
                "act",
                "Notes",
                "click \"Search\"\ntype \"hi\"",
                "--mode",
                "drive",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            act.tool_args,
            Some(json!({
                "op": "act",
                "app": "Notes",
                "plan": "click \"Search\"\ntype \"hi\"",
                "mode": "drive"
            }))
        );

        let wf = parse_cli_args(
            &sv(&[
                "workflow",
                "[{\"op\":\"observe\",\"app\":\"Dock\"}]",
                "--mode",
                "preview",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            wf.tool_args,
            Some(json!({
                "op": "workflow",
                "workflow": [{ "op": "observe", "app": "Dock" }],
                "mode": "preview"
            }))
        );

        let stop =
            parse_cli_args(&sv(&["stop", "--reason", "user abort"]), DEFAULT_MCP_URL).unwrap();
        assert_eq!(
            stop.tool_args,
            Some(json!({ "op": "stop", "reason": "user abort" }))
        );

        let obs_ocr = parse_cli_args(
            &sv(&["observe", "Google Chrome", "--query", "作品", "--ocr"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            obs_ocr.tool_args,
            Some(json!({
                "op": "observe",
                "app": "Google Chrome",
                "query": "作品",
                "ocr": true
            }))
        );
    }

    #[test]
    fn parses_workflow_from_at_file_and_rejects_bad_usage() {
        let tmp_path =
            std::env::temp_dir().join(format!("skyglide-cli-wf-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_path, r#"{"steps":[{"op":"observe","app":"Dock"}]}"#).unwrap();
        let arg = format!("@{}", tmp_path.display());
        let parsed = parse_cli_args(
            &sv(&["workflow", &arg, "--mode", "preview"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        let _ = std::fs::remove_file(&tmp_path);
        assert_eq!(
            parsed.tool_args,
            Some(json!({
                "op": "workflow",
                "workflow": { "steps": [{ "op": "observe", "app": "Dock" }] },
                "mode": "preview"
            }))
        );

        assert!(matches!(
            parse_cli_args(&sv(&["launch"]), DEFAULT_MCP_URL),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_cli_args(
                &sv(&["launch", "Safari", "--mode", "invalid"]),
                DEFAULT_MCP_URL
            ),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_cli_args(&sv(&["bogus"]), DEFAULT_MCP_URL),
            Err(CliError::Usage(_))
        ));
    }

    #[tokio::test]
    async fn executes_cli_roundtrip_against_in_process_mcp_server() {
        let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
        let cfg = Arc::new(RwLock::new(RuntimeConfig::default()));
        let engine = Arc::new(SkyGlideEngine::new(driver, cfg));
        let app = build_router(engine);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mcp_url = format!("http://{addr}/mcp");

        // status
        let inv = parse_cli_args(&sv(&["status", "--compact"]), &mcp_url).unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert!(val.get("version").is_some());
        assert!(val.get("config").is_some());
        assert!(!out.contains('\n'));

        // apps
        let inv = parse_cli_args(&sv(&["apps"]), &mcp_url).unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert!(val["count"].as_u64().unwrap_or(0) >= 1);

        // observe
        let inv = parse_cli_args(&sv(&["observe", "Acme"]), &mcp_url).unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert!(val.get("frame").is_some());

        // act preview
        let inv = parse_cli_args(
            &sv(&[
                "act",
                "Acme",
                "invoke \"Apply Changes\"",
                "--mode",
                "preview",
            ]),
            &mcp_url,
        )
        .unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(val["status"], "preview");

        // observe with --vision --save-image writes compact JPEG cleanly without dumping base64
        let save_path =
            std::env::temp_dir().join(format!("skyglide-cli-img-{}.jpg", uuid::Uuid::new_v4()));
        let save_str = save_path.to_string_lossy().to_string();
        let inv = parse_cli_args(
            &sv(&["observe", "Screen", "--vision", "--save-image", &save_str]),
            &mcp_url,
        )
        .unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(val["imageIncluded"], true);
        assert_eq!(val["imageMimeType"], "image/jpeg");
        assert!(val.get("screenshotBase64").is_none());
        assert_eq!(val["savedImagePath"], save_str);
        let saved_bytes = std::fs::read(&save_path).unwrap();
        let _ = std::fs::remove_file(&save_path);
        assert!(saved_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));

        // stop
        let inv = parse_cli_args(&sv(&["stop", "--reason", "cli test"]), &mcp_url).unwrap();
        let out = execute_cli(&inv).await.unwrap();
        let val: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(val["stopped"], true);

        // daemon error propagation (non-existent app observe returns isError)
        let inv = parse_cli_args(&sv(&["observe", "NonExistentAppXYZ999"]), &mcp_url).unwrap();
        let err = execute_cli(&inv).await.unwrap_err();
        assert_eq!(err.exit_code(), 1);

        server_task.abort();
    }

    #[test]
    fn parses_v15_agent_bridge_subcommands_and_port_flag() {
        let agents = parse_cli_args(
            &sv(&[
                "--port",
                "17429",
                "agents",
                "--workspace",
                "skyglide",
                "--state",
                "done",
                "--limit",
                "5",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(agents.url, "http://127.0.0.1:17429/mcp");
        assert_eq!(
            agents.tool_args,
            Some(json!({
                "op": "agents",
                "workspace": "skyglide",
                "state": "done",
                "limit": 5
            }))
        );

        let handoff = parse_cli_args(
            &sv(&[
                "handoff",
                "Write report.md",
                "--delivery",
                "session",
                "--query",
                "Dashboard",
                "--app",
                "Screen",
                "--no-screen",
                "--no-focus",
                "--notes",
                "spike at 15s",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            handoff.tool_args,
            Some(json!({
                "op": "handoff",
                "prompt": "Write report.md",
                "delivery": "session",
                "sessionQuery": "Dashboard",
                "app": "Screen",
                "attachScreen": false,
                "focus": false,
                "screenNotes": "spike at 15s"
            }))
        );

        let read = parse_cli_args(
            &sv(&["--port=17429", "agent-read", "sess-123", "--limit", "8"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(read.url, "http://127.0.0.1:17429/mcp");
        assert_eq!(
            read.tool_args,
            Some(json!({
                "op": "agent_read",
                "sessionId": "sess-123",
                "limit": 8
            }))
        );
    }

    #[test]
    fn parses_v16_apply_task_and_voice_bridge_subcommands() {
        let apply_actions = parse_cli_args(
            &sv(&[
                "--port",
                "17429",
                "apply",
                "Finder",
                "[{\"action\":\"wait\",\"ms\":10}]",
                "--mode",
                "preview",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(apply_actions.url, "http://127.0.0.1:17429/mcp");
        assert_eq!(
            apply_actions.tool_args,
            Some(json!({
                "op": "apply",
                "app": "Finder",
                "actions": [{ "action": "wait", "ms": 10 }],
                "mode": "preview"
            }))
        );

        let apply_obj = parse_cli_args(
            &sv(&[
                "apply",
                "Settings",
                "{\"fields\":[[\"Name\",\"Demo\"]],\"submit\":\"Save\"}",
                "--mode",
                "background",
                "--allow-risky",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            apply_obj.tool_args,
            Some(json!({
                "op": "apply",
                "app": "Settings",
                "fields": [["Name", "Demo"]],
                "submit": "Save",
                "mode": "background",
                "allowRisky": true
            }))
        );

        let task = parse_cli_args(
            &sv(&[
                "task",
                "Open Safari and search Rust",
                "--app",
                "Safari",
                "--mode",
                "drive",
                "--allow-risky",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            task.tool_args,
            Some(json!({
                "op": "task",
                "goal": "Open Safari and search Rust",
                "app": "Safari",
                "mode": "drive",
                "allowRisky": true
            }))
        );

        let vstatus =
            parse_cli_args(&sv(&["voice-status", "--limit", "15"]), DEFAULT_MCP_URL).unwrap();
        assert_eq!(
            vstatus.tool_args,
            Some(json!({ "op": "voice_status", "limit": 15 }))
        );

        let vstart = parse_cli_args(
            &sv(&[
                "voice-start",
                "--context",
                "PR #42 ready",
                "--say",
                "我已经连上语音了",
                "--no-speak",
                "--wait-ms",
                "2500",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            vstart.tool_args,
            Some(json!({
                "op": "voice_start",
                "context": "PR #42 ready",
                "say": "我已经连上语音了",
                "speak": false,
                "waitReadyMs": 2500
            }))
        );

        let vstop = parse_cli_args(&sv(&["voice-stop"]), DEFAULT_MCP_URL).unwrap();
        assert_eq!(vstop.tool_args, Some(json!({ "op": "voice_stop" })));

        let vsay = parse_cli_args(
            &sv(&[
                "voice-say",
                "诊断报告已完成",
                "--no-speak",
                "--auto-open",
                "--fallback-tts",
                "--wait-ms",
                "1500",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            vsay.tool_args,
            Some(json!({
                "op": "voice_say",
                "text": "诊断报告已完成",
                "speak": false,
                "autoOpen": true,
                "fallbackTts": true,
                "waitReadyMs": 1500
            }))
        );

        assert!(matches!(
            parse_cli_args(&sv(&["voice-say"]), DEFAULT_MCP_URL),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_cli_args(&sv(&["task"]), DEFAULT_MCP_URL),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_cli_args(&sv(&["apply", "Finder"]), DEFAULT_MCP_URL),
            Err(CliError::Usage(_))
        ));
    }

    #[test]
    fn parses_v17_low_turn_flags_and_launch_url_without_global_conflict() {
        // Global --url before subcommand + launch --url after subcommand
        let launch_both = parse_cli_args(
            &sv(&[
                "--url",
                "http://127.0.0.1:17429/mcp",
                "launch",
                "Google Chrome",
                "--url",
                "https://creator.douyin.com/creator-micro/home",
                "--mode",
                "drive",
                "--observe-query",
                "作品|首页",
                "--observe-max-nodes",
                "32",
                "--no-diff",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(launch_both.url, "http://127.0.0.1:17429/mcp");
        assert_eq!(
            launch_both.tool_args,
            Some(json!({
                "op": "launch",
                "app": "Google Chrome",
                "url": "https://creator.douyin.com/creator-micro/home",
                "mode": "drive",
                "observeQuery": "作品|首页",
                "observeMaxNodes": 32,
                "observeDiff": false
            }))
        );

        let launch_no_obs = parse_cli_args(
            &sv(&[
                "launch",
                "Safari",
                "--url=https://example.com",
                "--no-observe",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(launch_no_obs.url, DEFAULT_MCP_URL);
        assert_eq!(
            launch_no_obs.tool_args,
            Some(json!({
                "op": "launch",
                "app": "Safari",
                "url": "https://example.com",
                "observeAfter": false
            }))
        );

        let obs_since = parse_cli_args(
            &sv(&["observe", "Google Chrome", "--since", "latest"]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            obs_since.tool_args,
            Some(json!({
                "op": "observe",
                "app": "Google Chrome",
                "since": "latest"
            }))
        );

        let act_flags = parse_cli_args(
            &sv(&[
                "act",
                "Google Chrome",
                "open_url \"https://example.com\"\nwait_for \"OK\" 2000",
                "--no-observe",
                "--observe-query",
                "OK",
                "--observe-max-nodes=25",
                "--no-diff",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            act_flags.tool_args,
            Some(json!({
                "op": "act",
                "app": "Google Chrome",
                "plan": "open_url \"https://example.com\"\nwait_for \"OK\" 2000",
                "observeAfter": false,
                "observeQuery": "OK",
                "observeMaxNodes": 25,
                "observeDiff": false
            }))
        );

        let apply_flags = parse_cli_args(
            &sv(&[
                "apply",
                "Acme Settings",
                "[{\"action\":\"wait\",\"ms\":10}]",
                "--no-observe",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            apply_flags.tool_args,
            Some(json!({
                "op": "apply",
                "app": "Acme Settings",
                "actions": [{ "action": "wait", "ms": 10 }],
                "observeAfter": false
            }))
        );

        let wf_flags = parse_cli_args(
            &sv(&[
                "workflow",
                "[{\"op\":\"observe\",\"app\":\"Dock\"}]",
                "--no-observe",
                "--no-diff",
            ]),
            DEFAULT_MCP_URL,
        )
        .unwrap();
        assert_eq!(
            wf_flags.tool_args,
            Some(json!({
                "op": "workflow",
                "workflow": [{ "op": "observe", "app": "Dock" }],
                "observeAfter": false,
                "observeDiff": false
            }))
        );
    }
}
