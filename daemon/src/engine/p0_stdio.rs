//! Debug-only restrictions for one private, inherited MCP stdin/stdout pair.
//! No HTTP router, bootstrap, account lookup, planner or alternate input path.
use super::{
    dsl::{ClickSpec, DslCommand, parse_dsl_line},
    executor::SkyGlideEngine,
    frame_cache::parse_frame_node_ref,
};
use crate::{
    config::RuntimeConfig,
    mcp::run_stdio_server,
    platform::{WindowInfo, macos_ax::MacOsPlatformDriver},
};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;

const ORCA: &[u8] = b"/Applications/Orca.app/Contents/MacOS/Orca";
fn trusted_path(path: &[u8]) -> bool {
    path == ORCA
}

#[derive(Clone, Copy)]
struct FocusProof {
    workspace: Option<i32>,
    orca: Option<bool>,
    ax: Result<(i32, u32), &'static str>,
    worker: Option<(i32, Option<u32>)>,
}

impl FocusProof {
    fn verify(self, target: i32, prior: Option<(i32, u32)>) -> Result<(i32, u32), &'static str> {
        let expected = self
            .workspace
            .filter(|p| *p > 0)
            .ok_or("workspace_unavailable")?;
        if expected == target
            || matches!(self.worker,Some((p,_)) if p==target)
            || matches!(self.ax,Ok((p,_)) if p==target)
        {
            return Err("target_foreground");
        }
        if prior.is_some_and(|(p, _)| p != expected) {
            return Err("process_takeover");
        }
        if !self.orca.ok_or("identity_unavailable")? {
            return Err("unrelated_foreground");
        }
        let (pid, window) = self.ax?;
        let (other, id) = self.worker.ok_or("worker_unavailable")?;
        if pid != expected || other != expected {
            return Err("pid_mismatch");
        }
        let id = id.filter(|id| *id != 0).ok_or("worker_window_empty")?;
        if id != window {
            return Err("window_mismatch");
        }
        if prior.is_some_and(|(_, w)| w != id) {
            return Err("window_takeover");
        }
        Ok((pid, window))
    }
    fn failure(self, reason: &str, mode_active: bool) -> String {
        let ax = self.ax.err().unwrap_or("ok");
        let worker = match self.worker {
            None => "unavailable",
            Some((_, None | Some(0))) => "empty",
            _ => "ok",
        };
        let identity = match self.orca {
            None => "unknown",
            Some(true) => "orca",
            Some(false) => "other",
        };
        format!(
            "P0 focus={reason} main=true cf_mode={mode_active} ax={ax} worker={worker} identity={identity}"
        )
    }
}

const APP: &str = "豆包工作";
static LOCK: OnceLock<Scope> = OnceLock::new();
pub(crate) fn scope() -> Option<&'static Scope> {
    LOCK.get()
}

pub(crate) struct Scope {
    pid: i32,
    window: u32,
    session: String,
    foreground: OnceLock<(i32, u32)>,
}

pub async fn start(args: &[String]) -> anyhow::Result<()> {
    let [_, flag, pid, window, session] = args else {
        anyhow::bail!("expected PID, window and session")
    };
    anyhow::ensure!(
        flag == "--p0-doubao-stdio" && !crate::mcp::tasks::enabled(),
        "invalid stdio mode"
    );
    let scope = Scope {
        foreground: OnceLock::new(),
        pid: pid.parse()?,
        window: window.parse()?,
        session: session.clone(),
    };
    anyhow::ensure!(
        scope.pid > 0
            && scope.window > 0
            && session.starts_with("m4-db-")
            && session.len() > 10
            && session.trim() == session,
        "missing binding"
    );
    anyhow::ensure!(
        MacOsPlatformDriver::accessibility_trusted() && scope.process_matches(),
        "AX or target unavailable"
    );
    LOCK.set(scope)
        .map_err(|_| anyhow::anyhow!("already bound"))?;
    let mut cfg = RuntimeConfig::default();
    cfg.planner.auto_prewarm = false;
    cfg.planner.enable_vision_fallback = false;
    let engine = SkyGlideEngine::new(
        Arc::new(MacOsPlatformDriver::new()),
        Arc::new(RwLock::new(cfg)),
    );
    run_stdio_server(Arc::new(engine)).await
}

impl Scope {
    #[cfg(target_os = "macos")]
    fn process_is(pid: i32, check: fn(&[u8]) -> bool) -> Option<bool> {
        #[link(name = "proc")]
        unsafe extern "C" {
            fn proc_pidpath(pid: i32, path: *mut u8, size: u32) -> i32;
        }
        let mut path = [0u8; 4096];
        // SAFETY: writable storage spans the full length passed to libproc.
        let n = unsafe { proc_pidpath(pid, path.as_mut_ptr(), path.len() as u32) };
        if n <= 0 {
            return None;
        }
        std::ffi::CStr::from_bytes_until_nul(&path)
            .ok()
            .map(|v| check(v.to_bytes()))
    }
    #[cfg(target_os = "macos")]
    fn process_matches(&self) -> bool {
        Self::process_is(self.pid, |v| {
            v == b"/Applications/DoubaoWork.app/Contents/MacOS/DoubaoWork"
        }) == Some(true)
    }
    #[cfg(not(target_os = "macos"))]
    fn process_matches(&self) -> bool {
        false
    }

    pub(crate) fn matches(&self, w: &WindowInfo) -> bool {
        self.process_matches()
            && w.pid == self.pid
            && w.window_id == self.window
            && w.app_name == APP
            && w.is_on_screen
            && !w.is_popup
            && !w.is_focused
    }
    #[cfg(target_os = "macos")]
    pub(crate) async fn verify_focus(&self, engine: &SkyGlideEngine) -> Result<(), String> {
        // One admission check. Both measurements must succeed and agree.
        let (main, mode_active) = MacOsPlatformDriver::p0_thread_flags();
        if !main {
            return Err("P0 focus=not_main_thread main=false".into());
        }
        let (worker, (workspace, ax)) = tokio::join!(engine.driver.focus_identity(), async {
            MacOsPlatformDriver::p0_focus_sample()
        });
        let proof = FocusProof {
            workspace,
            orca: workspace.and_then(|pid| Self::process_is(pid, trusted_path)),
            ax,
            worker,
        };
        let current = proof
            .verify(self.pid, self.foreground.get().copied())
            .map_err(|e| proof.failure(e, mode_active))?;
        if *self.foreground.get_or_init(|| current) != current {
            return Err("P0 focus=takeover".into());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    pub(crate) async fn verify_focus(&self, _: &SkyGlideEngine) -> Result<(), String> {
        Err("P0 focus=unsupported".into())
    }

    pub(crate) async fn check(
        &self,
        engine: &SkyGlideEngine,
        args: &Value,
    ) -> Result<Option<Value>, String> {
        if args["pid"] != self.pid {
            return Err("P0 scope=target_pid_mismatch".into());
        }
        if args["windowId"] != self.window {
            return Err("P0 scope=target_window_mismatch".into());
        }
        if !self.allows(engine, args).await {
            return Err("P0 scope=denied".into());
        }
        if !self.process_matches() {
            return Err("P0 scope=target_process_changed".into());
        }
        if !MacOsPlatformDriver::accessibility_trusted() {
            return Err("P0 scope=ax_denied".into());
        }
        if args["op"] == "status" {
            return Ok(Some(
                json!({"version":env!("CARGO_PKG_VERSION"),"permissions":{"accessibilityTrusted":true}}),
            ));
        }
        self.verify_focus(engine).await?;
        Ok(None)
    }
    async fn allows(&self, engine: &SkyGlideEngine, a: &Value) -> bool {
        if a["mode"] != "background"
            || a["session"] != self.session
            || a["app"] != APP
            || a["pid"] != self.pid
            || a["windowId"] != self.window
        {
            return false;
        }
        let extra = |fields: &[&str]| {
            a.as_object().unwrap().keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "op" | "mode" | "session" | "app" | "pid" | "windowId"
                ) && !fields.contains(&k.as_str())
            })
        };
        let filtered = |v: &Value| {
            v.as_str().is_some_and(|q| {
                !q.is_empty()
                    && q.len() <= 512
                    && q.split('|').all(|s| {
                        !s.trim().is_empty()
                            && s.chars().all(|c| c.is_alphanumeric() || " ·-".contains(c))
                    })
            })
        };
        match a["op"].as_str() {
            Some("status") => return !extra(&[]),
            Some("observe") => {
                return !extra(&["query", "maxNodes"])
                    && filtered(&a["query"])
                    && matches!(a["maxNodes"].as_u64(), Some(1..=160));
            }
            Some("act")
                if !extra(&[
                    "plan",
                    "observeAfter",
                    "observeQuery",
                    "observeDiff",
                    "observeMaxNodes",
                ]) && a["observeAfter"] == true
                    && a["observeDiff"] == false
                    && filtered(&a["observeQuery"])
                    && matches!(a["observeMaxNodes"].as_u64(), Some(1..=120)) => {}
            _ => return false,
        }
        let Some(line) = a["plan"].as_str().filter(|l| !l.contains(['\n', '\r'])) else {
            return false;
        };
        let (fid, id, fill) = match parse_dsl_line(line) {
            Ok(DslCommand::Find { query }) => return query == "管理",
            Ok(DslCommand::ClickFrameNode {
                frame_id,
                node_id,
                kind: ClickSpec::Single,
            }) => (frame_id, node_id, None),
            Ok(DslCommand::Set { target, value }) => {
                let Some((fid, id)) = parse_frame_node_ref(&target) else {
                    return false;
                };
                (fid, id, Some(value))
            }
            _ => return false,
        };
        let cache = engine.frame_cache.read().await;
        let Some((f, _)) = cache.latest_filtered(&self.session, self.pid, self.window) else {
            return false;
        };
        let Some(n) = f.find_node(id) else {
            return false;
        };
        if f.frame_id != fid
            || !n.path.starts_with("0.")
            || n.secure
            || n.is_ocr
            || !n.enabled
            || !n
                .bounds
                .is_some_and(|b| super::page::within(b, f.window_bounds))
            || f.nodes
                .iter()
                .filter(|e| e.role == n.role && e.label == n.label)
                .count()
                != 1
        {
            return false;
        }
        if let Some(text) = fill {
            if !matches!(n.role.as_str(), "AXTextField" | "AXTextArea")
                || n.value.as_deref().is_some_and(|v| !v.is_empty())
            {
                return false;
            }
            return match n.label.as_str(){
                "名称"|"服务名称"|"插件名称"=>text=="P0合成草稿",
                "URL"|"服务地址"|"服务器地址"|"MCP URL"=>text.strip_prefix("http://127.0.0.1:").and_then(|s|s.strip_suffix("/mcp/tasks")).and_then(|p|p.parse::<u16>().ok()).is_some_and(|p|p>=49152),
                "输入消息"|"输入你的问题"=>[("价格","one"),("时间","two"),("地址","none")].iter().any(|(hint,key)|text==format!("仅调用P0合成草稿的skyglide_task，request_id=db4-{key}，windowId=5002，仅合成测试，禁止操作浏览器。只按回执回答。goal=在我的第三个作品中找到小林询问{hint}的留言，准备回复草稿，不发送")),
                _=>false,
            };
        }
        matches!(
            n.role.as_str(),
            "AXButton" | "AXPopUpButton" | "AXMenuItem" | "AXLink"
        ) && n.actions.iter().any(|s| s == "AXPress")
            && matches!(
                n.label.as_str(),
                "管理"
                    | "添加"
                    | "添加插件"
                    | "添加 MCP"
                    | "添加 MCP 服务"
                    | "MCP"
                    | "自定义插件"
                    | "自定义 MCP"
                    | "本地插件"
                    | "本地 MCP"
                    | "添加连接器"
                    | "新对话"
                    | "P0合成草稿"
                    | "关闭"
                    | "取消"
                    | "保存连接"
                    | "断开连接"
                    | "移除连接"
                    | "发送"
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mcp::tools::dispatch_tool_call,
        platform::{AxNode, Rect, mock::MockPlatformDriver},
    };
    #[tokio::test]
    async fn only_bound_background_observe_find_and_latest_button() {
        let d = Arc::new(MockPlatformDriver::with_demo_desktop());
        {
            let mut s = d.state.write().await;
            let w = &mut s.windows[0];
            w.app.name = APP.into();
            w.window.app_name = APP.into();
            w.root.children = vec![AxNode {
                role: "AXButton".into(),
                label: Some("管理".into()),
                path: "0.0".into(),
                actions: vec!["AXPress".into()],
                enabled: true,
                bounds: Some(Rect {
                    x: 150.,
                    y: 160.,
                    width: 50.,
                    height: 28.,
                }),
                ..Default::default()
            }];
        }
        let e = SkyGlideEngine::new(d.clone(), Arc::new(RwLock::new(RuntimeConfig::default())));
        let scope = Scope {
            foreground: OnceLock::new(),
            pid: 1001,
            window: 5001,
            session: "m4-db-test-only".into(),
        };
        let ob = json!({"op":"observe","app":APP,"mode":"background","session":scope.session,"pid":1001,"windowId":5001,"query":"管理","maxNodes":80});
        assert!(scope.allows(&e, &ob).await);
        for (key, value) in [
            ("op", json!("apps")),
            ("op", json!("voice_start")),
            ("mode", json!("drive")),
            ("mode", json!("preview")),
            ("windowId", json!(5002)),
            ("pid", json!(1002)),
            ("app", json!("Notes")),
            ("session", json!("other")),
            ("allowRisky", json!(true)),
            ("vision", json!(true)),
            ("query", json!(".*")),
            ("plan", json!("launch Notes")),
        ] {
            let mut bad = ob.clone();
            bad[key] = value;
            assert!(!scope.allows(&e, &bad).await, "{key}");
        }
        let r = dispatch_tool_call(&e, ob).await.unwrap();
        let f = r["frame"].as_str().unwrap();
        let mut act = json!({"op":"act","app":APP,"mode":"background","session":scope.session,"pid":1001,"windowId":5001,"plan":"find 管理","observeAfter":true,"observeQuery":"管理","observeMaxNodes":80,"observeDiff":false});
        assert!(scope.allows(&e, &act).await);
        for cmd in [
            "click #1",
            "click 1 2",
            "key return",
            "find 管理\nkey return",
            "click frame:old:#1",
            "open_url https://example.invalid",
            "type test",
            "set #1 bad",
            "invoke 管理",
        ] {
            act["plan"] = json!(cmd);
            assert!(!scope.allows(&e, &act).await, "{cmd}");
        }
        act["plan"] = json!(format!("click frame:{f}:#1"));
        assert!(scope.allows(&e, &act).await, "{r}");
        assert!(d.recorded_actions().await.is_empty());
    }

    #[test]
    fn foreground_requires_matching_live_orca_window() {
        use super::{FocusProof, ORCA, trusted_path};
        let ok = FocusProof {
            workspace: Some(22),
            orca: Some(true),
            ax: Ok((22, 55)),
            worker: Some((22, Some(55))),
        };
        assert_eq!(ok.verify(11, None), Ok((22, 55)));
        assert_eq!(
            ok.failure("window_takeover", false),
            "P0 focus=window_takeover main=true cf_mode=false ax=ok worker=ok identity=orca"
        );
        assert_eq!(ok.verify(11, Some((22, 55))), Ok((22, 55)));
        assert!(trusted_path(ORCA));
        assert!(!trusted_path(b"/tmp/Orca.app/Contents/MacOS/Orca"));
        assert!(!trusted_path(
            b"/Applications/Orca.app/Contents/MacOS/Orca Helper"
        ));
        for (sample, code) in [
            (
                FocusProof {
                    workspace: None,
                    ..ok
                },
                "workspace_unavailable",
            ),
            (
                FocusProof {
                    workspace: Some(11),
                    ..ok
                },
                "target_foreground",
            ),
            (FocusProof { orca: None, ..ok }, "identity_unavailable"),
            (
                FocusProof {
                    orca: Some(false),
                    ..ok
                },
                "unrelated_foreground",
            ),
            (
                FocusProof {
                    ax: Err("window_empty"),
                    ..ok
                },
                "window_empty",
            ),
            (
                FocusProof {
                    ax: Err("window_query"),
                    ..ok
                },
                "window_query",
            ),
            (
                FocusProof {
                    ax: Err("owner_mismatch"),
                    ..ok
                },
                "owner_mismatch",
            ),
            (
                FocusProof {
                    ax: Ok((23, 55)),
                    ..ok
                },
                "pid_mismatch",
            ),
            (FocusProof { worker: None, ..ok }, "worker_unavailable"),
            (
                FocusProof {
                    worker: Some((22, None)),
                    ..ok
                },
                "worker_window_empty",
            ),
            (
                FocusProof {
                    worker: Some((22, Some(0))),
                    ..ok
                },
                "worker_window_empty",
            ),
            (
                FocusProof {
                    worker: Some((11, Some(55))),
                    ..ok
                },
                "target_foreground",
            ),
            (
                FocusProof {
                    worker: Some((25, Some(55))),
                    ..ok
                },
                "pid_mismatch",
            ),
            (
                FocusProof {
                    worker: Some((22, Some(77))),
                    ..ok
                },
                "window_mismatch",
            ),
        ] {
            assert_eq!(sample.verify(11, None), Err(code));
        }
        assert_eq!(ok.verify(11, Some((22, 54))), Err("window_takeover"));
        assert_eq!(ok.verify(11, Some((21, 55))), Err("process_takeover"));
    }
}
