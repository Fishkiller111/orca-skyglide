use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use skyglide_daemon::config::{ExecutionMode, RuntimeConfig};
use skyglide_daemon::control::build_router;
use skyglide_daemon::engine::executor::{EngineEvent, SkyGlideEngine};
use skyglide_daemon::engine::orca_bridge::{
    AgentHandoffRequest, AgentReadRequest, InstalledAgentInfo, OrcaBridge, OrcaBridgeConfig,
    prune_handoffs_dir, select_default_agent,
};
use skyglide_daemon::mcp::tools::dispatch_tool_call;
use skyglide_daemon::platform::macos_ocr::{NormalizedVisionBox, OcrObservation};
use skyglide_daemon::platform::mock::MockPlatformDriver;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tower::ServiceExt;

fn create_temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "orca-bridge-v15-{prefix}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_mock_orca_script(dir: &Path, script_body: &str) -> PathBuf {
    let path = dir.join("mock-orca");
    fs::write(&path, script_body).expect("write mock orca script");
    let mut perms = fs::metadata(&path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");
    path
}

fn build_standard_mock_orca(
    dir: &Path,
    log_file: &Path,
    regular_ws_path: &Path,
    bot_owned_fail: bool,
) -> PathBuf {
    let fail_active = if bot_owned_fail { "1" } else { "0" };
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, sys

LOG_FILE = {log_file:?}
REGULAR_WS = {regular_ws:?}
FAIL_ACTIVE = {fail_active:?} == "1"

args = sys.argv[1:]
with open(LOG_FILE, "a", encoding="utf-8") as f:
    f.write(json.dumps(args, ensure_ascii=False) + "\n")

if args[:2] == ["agent", "installed"]:
    print(json.dumps({{
        "ok": True,
        "result": {{
            "agents": [
                {{"id": "codex", "name": "Codex", "default": False}},
                {{"id": "antigravity", "name": "Antigravity", "default": False}}
            ]
        }}
    }}))
    sys.exit(0)

if args[:2] == ["worktree", "show"]:
    print(json.dumps({{
        "ok": True,
        "result": {{
            "worktree": {{
                "id": "folder:bot-123" if FAIL_ACTIVE else "wt-main::" + REGULAR_WS,
                "displayName": "demo-bot" if FAIL_ACTIVE else "main",
                "path": "/tmp/bot-folder" if FAIL_ACTIVE else REGULAR_WS,
                "address": {{"worktree": "folder:bot-123" if FAIL_ACTIVE else "path:" + REGULAR_WS}}
            }},
            "botOwned": FAIL_ACTIVE
        }}
    }}))
    sys.exit(0)

if args[:2] == ["worktree", "list"]:
    print(json.dumps({{
        "ok": True,
        "result": {{
            "worktrees": [
                {{
                    "id": "folder:bot-123",
                    "displayName": "demo-bot",
                    "path": "/tmp/bot-folder",
                    "isArchived": False,
                    "lastActivityAt": 1900000000000
                }},
                {{
                    "id": "wt-old::/tmp/archived-repo",
                    "displayName": "archived",
                    "path": "/tmp/archived-repo",
                    "isArchived": True,
                    "lastActivityAt": 1850000000000
                }},
                {{
                    "id": "wt-main::" + REGULAR_WS,
                    "displayName": "main",
                    "path": REGULAR_WS,
                    "projectId": "github:demo/creator-agent",
                    "branch": "refs/heads/main",
                    "isArchived": False,
                    "lastActivityAt": 1800000000000
                }}
            ]
        }}
    }}))
    sys.exit(0)

if args[:2] == ["agent", "list"]:
    worktree_arg = None
    state_arg = None
    i = 2
    while i < len(args):
        if args[i] == "--worktree" and i + 1 < len(args):
            worktree_arg = args[i + 1]
            i += 2
        elif args[i] == "--state" and i + 1 < len(args):
            state_arg = args[i + 1]
            i += 2
        else:
            i += 1
    agents = [
        {{
            "orcaSessionId": "term-999",
            "kind": "terminal",
            "agent": "codex",
            "state": "working",
            "worktreeId": "wt-main::" + REGULAR_WS,
            "workspace": "main",
            "repo": "creator-agent",
            "title": "Video Analytics Terminal",
            "updatedAt": 1800000009000
        }},
        {{
            "orcaSessionId": "chat-older",
            "kind": "chat",
            "agent": "codex",
            "state": "done",
            "worktreeId": "wt-other",
            "workspace": "feat-ui",
            "repo": "skyglide",
            "title": "UI Polish Sprint",
            "lastAssistantMessage": "All UI checks passed.",
            "updatedAt": 1800000001000
        }},
        {{
            "orcaSessionId": "chat-newest",
            "kind": "chat",
            "agent": "antigravity",
            "state": "done",
            "worktreeId": "wt-main::" + REGULAR_WS,
            "workspace": "main",
            "repo": "creator-agent",
            "title": "Video Analytics Dashboard Review",
            "lastAssistantMessage": "Retention dropped at 0:15 due to slow intro.",
            "updatedAt": 1800000005000
        }}
    ]
    if state_arg:
        agents = [a for a in agents if a["state"] == state_arg]
    if worktree_arg in ("active", "path:" + REGULAR_WS, "wt-main::" + REGULAR_WS):
        agents = [a for a in agents if a["worktreeId"] == "wt-main::" + REGULAR_WS]
    print(json.dumps({{"ok": True, "result": {{"agents": agents}}}}))
    sys.exit(0)

if args[:2] == ["agent", "launch"]:
    wt = ""
    if "--worktree" in args:
        wt = args[args.index("--worktree") + 1]
    if FAIL_ACTIVE and wt in ("active", "folder:bot-123"):
        print(json.dumps({{"ok": False, "error": "cannot launch chat surface in bot-owned worktree"}}))
        sys.exit(1)
    print(json.dumps({{
        "ok": True,
        "result": {{
            "orcaSessionId": "chat-launched-001",
            "outcome": {{"orcaSessionId": "chat-launched-001"}}
        }}
    }}))
    sys.exit(0)

if args[:2] == ["agent", "send"]:
    sid = args[2]
    print(json.dumps({{"ok": True, "result": {{"orcaSessionId": sid, "accepted": True}}}}))
    sys.exit(0)

if args[:2] == ["agent", "read"]:
    sid = args[2]
    if sid == "chat-launched-001":
        print(json.dumps({{
            "ok": True,
            "result": {{
                "orcaSessionId": sid,
                "kind": "chat",
                "agent": "antigravity",
                "state": "working",
                "limited": False,
                "entries": [
                    {{"kind": "message", "role": "user", "text": "Analyze the dashboard chart"}},
                    {{"kind": "tool", "name": "read_file", "state": "completed"}},
                    {{"kind": "message", "role": "assistant", "text": "Reading the chart now and drafting report.md..."}}
                ]
            }}
        }}))
    else:
        print(json.dumps({{
            "ok": True,
            "result": {{
                "orcaSessionId": sid,
                "kind": "chat",
                "agent": "antigravity",
                "state": "done",
                "limited": True,
                "entries": [
                    {{"kind": "message", "role": "user", "text": "Review video metrics"}},
                    {{"kind": "message", "role": "assistant", "text": "Completed diagnostic report: bounce rate peaks at 15s."}}
                ]
            }}
        }}))
    sys.exit(0)

print(json.dumps({{"ok": False, "error": f"unexpected args: {{args}}"}}))
sys.exit(1)
"#,
        log_file = log_file.display().to_string(),
        regular_ws = regular_ws_path.display().to_string(),
        fail_active = fail_active,
    );
    write_mock_orca_script(dir, &script)
}

fn read_logged_calls(log_file: &Path) -> Vec<Vec<String>> {
    let raw = fs::read_to_string(log_file).unwrap_or_default();
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Vec<String>>(l).expect("valid logged argv"))
        .collect()
}

fn make_test_engine(
    orca_bin: PathBuf,
    handoffs_dir: PathBuf,
    with_ocr: bool,
) -> Arc<SkyGlideEngine> {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    if with_ocr {
        let state = Arc::clone(&driver.state);
        tokio::task::block_in_place(|| {
            let mut guard = state.blocking_write();
            if let Some(first_win) = guard.windows.first() {
                let wid = first_win.window.window_id;
                guard.mock_ocr_by_window.insert(
                    wid,
                    vec![
                        OcrObservation {
                            text: "Completion Rate: 42.8%".to_string(),
                            confidence: 0.99,
                            bbox: NormalizedVisionBox {
                                x: 0.1,
                                y: 0.7,
                                width: 0.4,
                                height: 0.05,
                            },
                            chars: vec![],
                        },
                        OcrObservation {
                            text: "Drop-off spike at 00:15".to_string(),
                            confidence: 0.97,
                            bbox: NormalizedVisionBox {
                                x: 0.1,
                                y: 0.6,
                                width: 0.4,
                                height: 0.05,
                            },
                            chars: vec![],
                        },
                    ],
                );
            }
        });
    }
    let mut cfg = RuntimeConfig::default();
    cfg.safety.default_mode = ExecutionMode::Preview;
    cfg.planner.auto_prewarm = false;
    let bridge = OrcaBridge::new(OrcaBridgeConfig {
        orca_bin_override: Some(orca_bin),
        handoffs_dir_override: Some(handoffs_dir),
        ..OrcaBridgeConfig::default()
    });
    Arc::new(SkyGlideEngine::new(driver, Arc::new(RwLock::new(cfg))).with_orca_bridge(bridge))
}

#[test]
fn select_default_agent_honors_default_flag_then_antigravity_preference() {
    let no_default = vec![
        InstalledAgentInfo {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            default: false,
        },
        InstalledAgentInfo {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            default: false,
        },
    ];
    assert_eq!(
        select_default_agent(&no_default).as_deref(),
        Some("antigravity")
    );

    let explicit_default = vec![
        InstalledAgentInfo {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            default: true,
        },
        InstalledAgentInfo {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            default: false,
        },
    ];
    assert_eq!(
        select_default_agent(&explicit_default).as_deref(),
        Some("codex")
    );
}

#[test]
fn handoffs_dir_prunes_to_max_15_files_and_byte_cap() {
    let dir = create_temp_dir("prune");
    for idx in 1..=20u64 {
        let name = format!("handoff-{:013}.png", 1_700_000_000_000 + idx * 1000);
        fs::write(dir.join(name), vec![7u8; 1024]).expect("write file");
    }
    let deleted = prune_handoffs_dir(&dir, 15, 25 * 1024 * 1024);
    assert_eq!(deleted, 5, "expected 5 oldest files pruned");

    let remaining: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(remaining.len(), 15);
    assert!(
        remaining.iter().any(|n| n.contains("1700000020000")),
        "newest file must be preserved"
    );
    assert!(
        !remaining.iter().any(|n| n.contains("1700000001000")),
        "oldest file must be deleted"
    );

    // Also verify byte budget pruning (keep max 3 KiB -> at most 3 of the 1 KiB files)
    let deleted_bytes = prune_handoffs_dir(&dir, 15, 3 * 1024);
    assert_eq!(deleted_bytes, 12);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_list_sorts_filters_and_selects_antigravity() {
    let tmp = create_temp_dir("list");
    let ws_dir = tmp.join("creator-agent");
    fs::create_dir_all(&ws_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let mock_bin = build_standard_mock_orca(&tmp, &log_file, &ws_dir, false);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);

    let res = engine.list_orca_agents(None, None, None).await.unwrap();
    assert!(res.ok);
    assert_eq!(res.default_agent.as_deref(), Some("antigravity"));
    assert_eq!(res.agents.len(), 3);
    // Sorted by updatedAt desc
    assert_eq!(res.agents[0].orca_session_id, "term-999");
    assert_eq!(res.agents[1].orca_session_id, "chat-newest");
    assert_eq!(res.agents[2].orca_session_id, "chat-older");

    let filtered = engine
        .list_orca_agents(Some("skyglide"), Some("done"), Some(5))
        .await
        .unwrap();
    assert_eq!(filtered.agents.len(), 1);
    assert_eq!(filtered.agents[0].orca_session_id, "chat-older");

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn handoff_new_chat_attaches_screen_ocr_notes_emits_sse_and_reads_back() {
    let tmp = create_temp_dir("newchat");
    let ws_dir = tmp.join("creator-agent");
    fs::create_dir_all(&ws_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let mock_bin = build_standard_mock_orca(&tmp, &log_file, &ws_dir, false);
    let handoffs_dir = tmp.join("handoffs");
    let engine = make_test_engine(mock_bin, handoffs_dir.clone(), true);

    let mut rx = engine.subscribe_events();

    let res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Write a diagnostic.md report for this video dashboard".to_string(),
            screen_notes: Some("The red retention line drops sharply at 15 seconds.".to_string()),
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();

    assert!(res.ok);
    assert_eq!(res.delivery, "new_chat");
    assert_eq!(res.agent, "antigravity");
    assert_eq!(res.session_id.as_deref(), Some("chat-launched-001"));
    assert!(res.focused);
    assert!(!res.workspace_fallback);
    assert!(res.screenshot_attached);
    assert!(res.ocr_attached);
    assert!(res.ocr_chars > 10);

    let shot_path = res.screenshot_path.as_ref().expect("screenshot path");
    assert!(
        Path::new(shot_path).is_file(),
        "screenshot file must exist on disk"
    );

    // Verify exact argv sent to mock orca launch
    let calls = read_logged_calls(&log_file);
    let launch_call = calls
        .iter()
        .find(|c| c.len() >= 2 && c[0] == "agent" && c[1] == "launch")
        .expect("launch call logged");
    assert!(
        launch_call
            .windows(2)
            .any(|w| w == ["--agent", "antigravity"])
    );
    let expected_active_selector = format!("path:{}", ws_dir.display());
    assert!(
        launch_call
            .windows(2)
            .any(|w| w == ["--worktree", expected_active_selector.as_str()])
    );
    assert!(launch_call.windows(2).any(|w| w == ["--surface", "chat"]));
    assert!(launch_call.iter().any(|a| a == "--focus"));
    let prompt_idx = launch_call.iter().position(|a| a == "--prompt").unwrap();
    let sent_prompt = &launch_call[prompt_idx + 1];
    assert!(sent_prompt.contains("Write a diagnostic.md report"));
    assert!(sent_prompt.contains("The red retention line drops sharply"));
    assert!(sent_prompt.contains(shot_path));
    assert!(sent_prompt.contains("read_file"));
    assert!(sent_prompt.contains("Completion Rate: 42.8%"));

    // Verify SSE event broadcast with kind="agent_handoff"
    let ev = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
        .await
        .expect("sse timeout")
        .expect("sse recv");
    match ev {
        EngineEvent::AgentHandoff { kind, handoff, .. } => {
            assert_eq!(kind, "agent_handoff");
            assert_eq!(handoff.session_id.as_deref(), Some("chat-launched-001"));
            assert!(handoff.screenshot_attached);
        }
        other => panic!("expected AgentHandoff SSE event, got {other:?}"),
    }

    // Verify GET /status exposes lastHandoff
    let status = engine.status().await;
    assert_eq!(
        status
            .last_handoff
            .as_ref()
            .and_then(|h| h.session_id.as_deref()),
        Some("chat-launched-001")
    );

    // Verify agent_read defaults to lastHandoffSessionId and reads working state
    let read_res = engine
        .read_orca_agent(AgentReadRequest::default())
        .await
        .unwrap();
    assert!(read_res.ok);
    assert_eq!(read_res.session_id, "chat-launched-001");
    assert_eq!(read_res.state, "working");
    assert!(read_res.has_assistant_reply);
    assert!(
        read_res
            .latest_assistant_message
            .as_deref()
            .unwrap_or("")
            .contains("drafting report.md")
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn handoff_bot_owned_active_workspace_falls_back_to_regular_workspace() {
    let tmp = create_temp_dir("fallback");
    let ws_dir = tmp.join("creator-agent");
    fs::create_dir_all(&ws_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let mock_bin = build_standard_mock_orca(&tmp, &log_file, &ws_dir, true);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);

    let res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Inspect build errors".to_string(),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();

    assert!(res.ok);
    assert!(res.workspace_fallback);
    assert!(
        res.fallback_reason
            .as_deref()
            .unwrap_or("")
            .contains("bot-owned")
    );
    assert_eq!(
        res.workspace_path.as_deref(),
        Some(ws_dir.to_string_lossy().as_ref())
    );

    let calls = read_logged_calls(&log_file);
    let launches: Vec<&Vec<String>> = calls
        .iter()
        .filter(|c| c.len() >= 2 && c[0] == "agent" && c[1] == "launch")
        .collect();
    assert_eq!(
        launches.len(),
        2,
        "expected initial active launch + fallback retry"
    );
    assert!(
        launches[0]
            .windows(2)
            .any(|w| w == ["--worktree", "folder:bot-123"])
    );
    let expected_selector = format!("path:{}", ws_dir.display());
    assert!(
        launches[1]
            .windows(2)
            .any(|w| w == ["--worktree", expected_selector.as_str()])
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn handoff_active_chat_session_query_and_explicit_workspace() {
    let tmp = create_temp_dir("deliveries");
    let ws_dir = tmp.join("creator-agent");
    fs::create_dir_all(&ws_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let mock_bin = build_standard_mock_orca(&tmp, &log_file, &ws_dir, false);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);

    // 1. active_chat must pick kind == "chat" (chat-newest), ignoring newer kind == "terminal" (term-999)
    let active_res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Continue analyzing retention".to_string(),
            delivery: Some("active_chat".to_string()),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(active_res.delivery, "active_chat");
    assert_eq!(active_res.session_id.as_deref(), Some("chat-newest"));

    // 2. session fuzzy match by title
    let fuzzy_res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Add dark mode contrast check".to_string(),
            delivery: Some("session".to_string()),
            session_query: Some("UI Polish".to_string()),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(fuzzy_res.delivery, "session");
    assert_eq!(fuzzy_res.session_id.as_deref(), Some("chat-older"));

    // 3. session zero match returns helpful error listing recent chats
    let err = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Does not match".to_string(),
            delivery: Some("session".to_string()),
            session_query: Some("Nonexistent Rocket Telemetry".to_string()),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap_err();
    assert!(err.contains("Video Analytics Dashboard Review"));
    assert!(err.contains("UI Polish Sprint"));

    // 4. explicit workspace matching in new_chat
    let ws_res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Run unit tests in creator-agent".to_string(),
            workspace: Some("creator-agent".to_string()),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(ws_res.delivery, "new_chat");
    assert_eq!(
        ws_res.workspace_path.as_deref(),
        Some(ws_dir.to_string_lossy().as_ref())
    );

    // 5. agent_read by session_query reads "done" session
    let read_done = engine
        .read_orca_agent(AgentReadRequest {
            session_id: None,
            session_query: Some("Video Analytics".to_string()),
            limit: Some(8),
        })
        .await
        .unwrap();
    assert_eq!(read_done.session_id, "chat-newest");
    assert_eq!(read_done.state, "done");
    assert!(
        read_done
            .latest_assistant_message
            .as_deref()
            .unwrap_or("")
            .contains("bounce rate peaks at 15s")
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn control_http_and_mcp_routes_work_end_to_end() {
    let tmp = create_temp_dir("http");
    let ws_dir = tmp.join("creator-agent");
    fs::create_dir_all(&ws_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let mock_bin = build_standard_mock_orca(&tmp, &log_file, &ws_dir, false);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);
    let app = build_router(Arc::clone(&engine));

    // GET /agent/list
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/agent/list?limit=5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let list_json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(list_json["ok"], Value::Bool(true));
    assert_eq!(list_json["count"], json!(3));

    // POST /agent/handoff
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/agent/handoff")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "prompt": "Summarize dashboard KPIs",
                        "attachScreen": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let handoff_json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(handoff_json["ok"], Value::Bool(true));
    assert_eq!(handoff_json["sessionId"], json!("chat-launched-001"));

    // GET /agent/read (defaults to lastHandoffSessionId)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/agent/read?limit=10")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let read_json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(read_json["ok"], Value::Bool(true));
    assert_eq!(read_json["sessionId"], json!("chat-launched-001"));
    assert_eq!(read_json["state"], json!("working"));

    // MCP dispatch_tool_call for `agents`, `handoff`, `agent_read`
    let mcp_agents = dispatch_tool_call(&engine, json!({ "op": "agents", "limit": 2 }))
        .await
        .unwrap();
    assert_eq!(mcp_agents["count"], json!(2));

    let mcp_read = dispatch_tool_call(&engine, json!({ "op": "agent_read" }))
        .await
        .unwrap();
    assert_eq!(mcp_read["sessionId"], json!("chat-launched-001"));

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn worktree_ps_resolves_active_workspace_when_cwd_outside_orca_and_passes_explicit_selectors()
{
    let tmp = create_temp_dir("cwd-ps");
    let active_dir = tmp.join("code").join("active-app");
    fs::create_dir_all(&active_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");
    let active_selector = format!("path:{}", active_dir.display());

    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys

LOG_FILE = {log_file:?}
ACTIVE_DIR = {active_dir:?}
ACTIVE_WT_ID = "wt-active::" + ACTIVE_DIR

args = sys.argv[1:]
with open(LOG_FILE, "a", encoding="utf-8") as f:
    f.write(json.dumps(args, ensure_ascii=False) + "\n")

if args[:2] == ["worktree", "show"]:
    # Simulate Orca 1.4.313 when skyglide-daemon CWD is /Applications/Orca.app/Contents/MacOS or /tmp
    print(json.dumps({{
        "ok": False,
        "error": {{
            "code": "selector_not_found",
            "message": "No Orca workspace contains the current directory: /Applications/Orca.app/Contents/MacOS"
        }}
    }}))
    sys.exit(1)

if args[:2] == ["worktree", "ps"]:
    print(json.dumps({{
        "ok": True,
        "result": {{
            "worktrees": [
                {{
                    "worktreeId": "folder:bot-inactive",
                    "workspaceKind": "folder-workspace",
                    "displayName": "demo-bot",
                    "repo": "Bots",
                    "path": "/tmp/bot-folder",
                    "botHome": True,
                    "isActive": False,
                    "isArchived": False,
                    "isMainWorktree": False,
                    "parentWorktreeId": None,
                    "lastActivityAt": 1797577444848
                }},
                {{
                    "worktreeId": ACTIVE_WT_ID,
                    "workspaceKind": "git-worktree",
                    "displayName": "main",
                    "repo": "active-app",
                    "path": ACTIVE_DIR,
                    "branch": "refs/heads/main",
                    "botHome": False,
                    "isActive": True,
                    "isArchived": False,
                    "isMainWorktree": True,
                    "parentWorktreeId": None,
                    "lastActivityAt": 1797577445000
                }}
            ]
        }}
    }}))
    sys.exit(0)

if args[:2] == ["agent", "installed"]:
    print(json.dumps({{"ok": True, "result": {{"agents": [{{"id": "antigravity", "name": "Antigravity", "default": True}}]}}}}))
    sys.exit(0)

if args[:2] == ["agent", "list"]:
    wt = args[args.index("--worktree") + 1] if "--worktree" in args else None
    if wt == "active":
        print(json.dumps({{"ok": False, "error": {{"code": "selector_not_found", "message": "No Orca workspace contains the current directory"}}}}))
        sys.exit(1)
    agents = [
        {{
            "orcaSessionId": "chat-in-active-ws",
            "kind": "chat",
            "agent": "antigravity",
            "state": "done",
            "worktreeId": ACTIVE_WT_ID,
            "workspace": "main",
            "repo": "active-app",
            "title": "Active Workspace Chat",
            "updatedAt": 1797577445100
        }}
    ]
    if wt and wt != "path:" + ACTIVE_DIR:
        agents = []
    print(json.dumps({{"ok": True, "result": {{"agents": agents}}}}))
    sys.exit(0)

if args[:2] == ["agent", "launch"]:
    wt = args[args.index("--worktree") + 1] if "--worktree" in args else ""
    if wt == "active":
        print(json.dumps({{"ok": False, "error": {{"code": "selector_not_found", "message": "No Orca workspace contains the current directory"}}}}))
        sys.exit(1)
    print(json.dumps({{"ok": True, "result": {{"orcaSessionId": "chat-new-explicit-1"}}}}))
    sys.exit(0)

if args[:2] == ["agent", "send"]:
    print(json.dumps({{"ok": True, "result": {{"orcaSessionId": args[2], "accepted": True}}}}))
    sys.exit(0)

print(json.dumps({{"ok": False, "error": f"unexpected args: {{args}}"}}))
sys.exit(1)
"#,
        log_file = log_file.display().to_string(),
        active_dir = active_dir.display().to_string(),
    );
    let mock_bin = write_mock_orca_script(&tmp, &script);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);

    // 1. GET /agent/list resolves activeWorkspace from `worktree ps` even though `worktree show --worktree active` fails
    let list_res = engine.list_orca_agents(None, None, None).await.unwrap();
    let aw = list_res
        .active_workspace
        .expect("activeWorkspace must be populated from worktree ps");
    assert_eq!(aw.is_active, Some(true));
    assert_eq!(aw.is_main_worktree, Some(true));
    assert_eq!(aw.repo.as_deref(), Some("active-app"));
    assert_eq!(aw.cli_selector(), active_selector);

    // 2. new_chat passes EXPLICIT selector (`path:...`) instead of bare `active`
    let new_res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Generate diagnostic.md".to_string(),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert!(new_res.ok);
    assert!(!new_res.workspace_fallback);
    assert_eq!(new_res.session_id.as_deref(), Some("chat-new-explicit-1"));

    // 3. active_chat passes EXPLICIT selector (`path:...`) to `agent list --worktree`
    let active_res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Follow up in current chat".to_string(),
            delivery: Some("active_chat".to_string()),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();
    assert!(active_res.ok);
    assert_eq!(active_res.session_id.as_deref(), Some("chat-in-active-ws"));

    let calls = read_logged_calls(&log_file);
    assert!(
        calls
            .iter()
            .any(|c| c.len() >= 2 && c[0] == "worktree" && c[1] == "ps"),
        "expected worktree ps --json call"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.windows(2).any(|w| w == ["--worktree", "active"])),
        "must NEVER pass bare `--worktree active` when `worktree ps` resolved an active workspace"
    );
    assert!(
        calls.iter().any(|c| c.len() >= 2
            && c[0] == "agent"
            && c[1] == "launch"
            && c.windows(2)
                .any(|w| w == ["--worktree", active_selector.as_str()])),
        "expected agent launch with explicit active selector"
    );
    assert!(
        calls.iter().any(|c| c.len() >= 2
            && c[0] == "agent"
            && c[1] == "list"
            && c.windows(2)
                .any(|w| w == ["--worktree", active_selector.as_str()])),
        "expected agent list with explicit active selector for active_chat"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test(flavor = "multi_thread")]
async fn bot_home_fallback_prefers_main_user_workspace_over_worker_child_worktree() {
    let tmp = create_temp_dir("main-fallback");
    let worker_child_dir = tmp
        .join("orca")
        .join("workspaces")
        .join("orca-skyglide")
        .join("feat-worker-child");
    let main_user_dir = tmp.join("code").join("demo-project");
    fs::create_dir_all(&worker_child_dir).unwrap();
    fs::create_dir_all(&main_user_dir).unwrap();
    let log_file = tmp.join("calls.jsonl");

    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys

LOG_FILE = {log_file:?}
WORKER_DIR = {worker_dir:?}
MAIN_DIR = {main_dir:?}

args = sys.argv[1:]
with open(LOG_FILE, "a", encoding="utf-8") as f:
    f.write(json.dumps(args, ensure_ascii=False) + "\n")

if args[:2] == ["worktree", "ps"]:
    print(json.dumps({{
        "ok": True,
        "result": {{
            "worktrees": [
                {{
                    "worktreeId": "folder:demo-bot-home-0001",
                    "workspaceKind": "folder-workspace",
                    "displayName": "demo-bot",
                    "repo": "Bots",
                    "path": "/Users/demo/.orca/bots/bot",
                    "botHome": True,
                    "isActive": True,
                    "isArchived": False,
                    "isMainWorktree": False,
                    "parentWorktreeId": None,
                    "lastActivityAt": 1797577449000
                }},
                {{
                    "worktreeId": "wt-child::" + WORKER_DIR,
                    "workspaceKind": "git-worktree",
                    "displayName": "feat-worker-child",
                    "repo": "orca-skyglide",
                    "path": WORKER_DIR,
                    "botHome": False,
                    "isActive": False,
                    "isArchived": False,
                    "isMainWorktree": False,
                    "parentWorktreeId": "wt-parent-skyglide",
                    "lastActivityAt": 1797577448000
                }},
                {{
                    "worktreeId": "wt-main::" + MAIN_DIR,
                    "workspaceKind": "git-worktree",
                    "displayName": "main",
                    "repo": "demo-project",
                    "path": MAIN_DIR,
                    "botHome": False,
                    "isActive": False,
                    "isArchived": False,
                    "isMainWorktree": True,
                    "parentWorktreeId": None,
                    "lastActivityAt": 1797577400000
                }}
            ]
        }}
    }}))
    sys.exit(0)

if args[:2] == ["agent", "installed"]:
    print(json.dumps({{"ok": True, "result": {{"agents": [{{"id": "antigravity", "name": "Antigravity", "default": True}}]}}}}))
    sys.exit(0)

if args[:2] == ["agent", "launch"]:
    wt = args[args.index("--worktree") + 1] if "--worktree" in args else ""
    if wt.startswith("folder:"):
        print(json.dumps({{"ok": False, "error": "cannot launch chat surface in botHome folder workspace"}}))
        sys.exit(1)
    print(json.dumps({{"ok": True, "result": {{"orcaSessionId": "chat-main-fallback-1"}}}}))
    sys.exit(0)

print(json.dumps({{"ok": True, "result": {{"agents": []}}}}))
sys.exit(0)
"#,
        log_file = log_file.display().to_string(),
        worker_dir = worker_child_dir.display().to_string(),
        main_dir = main_user_dir.display().to_string(),
    );
    let mock_bin = write_mock_orca_script(&tmp, &script);
    let engine = make_test_engine(mock_bin, tmp.join("handoffs"), false);

    let res = engine
        .handoff_to_orca_agent(AgentHandoffRequest {
            prompt: "Write a markdown analysis report".to_string(),
            attach_screen: false,
            ..AgentHandoffRequest::default()
        })
        .await
        .unwrap();

    assert!(res.ok);
    assert!(res.workspace_fallback);
    assert_eq!(
        res.workspace_path.as_deref(),
        Some(main_user_dir.to_string_lossy().as_ref()),
        "must fall back to main user workspace instead of newer ephemeral worker child worktree"
    );

    let calls = read_logged_calls(&log_file);
    let launches: Vec<&Vec<String>> = calls
        .iter()
        .filter(|c| c.len() >= 2 && c[0] == "agent" && c[1] == "launch")
        .collect();
    assert_eq!(launches.len(), 2);
    assert!(
        launches[0]
            .windows(2)
            .any(|w| w == ["--worktree", "folder:demo-bot-home-0001"])
    );
    let expected_main_selector = format!("path:{}", main_user_dir.display());
    assert!(
        launches[1]
            .windows(2)
            .any(|w| w == ["--worktree", expected_main_selector.as_str()])
    );
    let prompt_arg = launches[1]
        .windows(2)
        .find(|w| w[0] == "--prompt")
        .map(|w| w[1].as_str())
        .unwrap_or("");
    assert!(
        prompt_arg.contains("skyglide voice-say") && prompt_arg.contains("voice_say"),
        "expected v1.6 bidirectional voice-say closing tip in handoff prompt, got: {prompt_arg}"
    );

    let _ = fs::remove_dir_all(&tmp);
}
