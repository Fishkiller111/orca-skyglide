//! A filtered AX observation can reach beyond the unfiltered web budget.
use serde_json::{Value, json};
use skyglide_daemon::{
    config::RuntimeConfig,
    engine::executor::SkyGlideEngine,
    mcp::tools::dispatch_tool_call,
    platform::{AxNode, Rect, mock::MockPlatformDriver},
};
use std::sync::Arc;
use tokio::sync::RwLock;

const QUERY: &str = "设置|新对话|MCP|连接器|登录";
const TARGET: usize = 116;
struct Case {
    engine: Arc<SkyGlideEngine>,
    driver: Arc<MockPlatformDriver>,
}
impl Case {
    async fn new(budget: usize) -> Self {
        let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
        let mut s = driver.state.write().await;
        let w = &mut s.windows[0];
        let mut children = Vec::new();
        for i in 0..=TARGET {
            let label = if i == TARGET {
                "设置".into()
            } else if i < 6 {
                format!("更多设置{i}")
            } else {
                format!("条目{i}")
            };
            children.push(AxNode {
                path: format!("0.0.{i}"),
                role: "AXButton".into(),
                label: Some(label),
                enabled: true,
                actions: vec!["AXPress".into()],
                bounds: Some(Rect {
                    x: 150.,
                    y: 160.,
                    width: 42.,
                    height: 21.,
                }),
                ..Default::default()
            });
        }
        w.root.children = vec![AxNode {
            path: "0.0".into(),
            role: "AXWebArea".into(),
            enabled: true,
            children,
            ..Default::default()
        }];
        drop(s);
        let cfg = RuntimeConfig {
            default_max_nodes: budget,
            ..Default::default()
        };
        let engine = Arc::new(SkyGlideEngine::new(
            driver.clone(),
            Arc::new(RwLock::new(cfg)),
        ));
        Self { engine, driver }
    }
    async fn observe(&self, q: Option<&str>, session: &str) -> Value {
        dispatch_tool_call(
            &self.engine,
            json!({"op":"observe","mode":"background","app":"Acme Settings","windowId":5001,
           "session":session,"query":q,"maxNodes":if q.is_some(){80}else{120},"ocr":false}),
        )
        .await
        .unwrap()
    }
    async fn frame(&self) -> String {
        let a = self.observe(Some(QUERY), "lane").await;
        let text = a["compactText"].as_str().unwrap();
        assert!(text.contains("#7 btn \"设置\""), "{text}");
        assert_eq!(a["truncated"], false);
        a["frame"].as_str().unwrap().into()
    }
    async fn click(&self, frame: &str, session: &str) -> Value {
        dispatch_tool_call(&self.engine,json!({"op":"act","mode":"background","app":"Acme Settings","windowId":5001,
            "session":session,"plan":format!("click frame:{frame}:#7"),"observeAfter":true,"observeQuery":"设置","observeDiff":false})).await.unwrap()
    }
}
#[tokio::test]
async fn stable_button_outside_budget_is_revalidated_without_coordinate_input() {
    for budget in [160, 120] {
        let c = Case::new(budget).await;
        let full = c.observe(None, "lane").await;
        assert_eq!(full["truncated"], true);
        assert!(
            !full["compactText"]
                .as_str()
                .unwrap()
                .contains("btn \"设置\"")
        );
        let first = c.frame().await;
        let narrow = c.observe(Some("设置|MCP"), "lane").await;
        assert_eq!(narrow["frame"], first);
        let latest = c.frame().await;
        assert_eq!(first, latest);
        let r = c.click(&latest, "lane").await;
        let actions = c.driver.recorded_actions().await;
        println!(
            "budget={budget}, frame={latest}, result={}, detail={}, inputs={}",
            r["status"],
            r["steps"][0]["detail"],
            actions.len()
        );
        assert_eq!(r["status"], "ok", "{r}");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].kind, "press");
        assert_eq!(actions[0].detail, format!("0.0.{TARGET}"));
        assert_eq!(actions[0].target, "设置");
    }
}
#[tokio::test]
async fn stale_ambiguous_and_cross_lane_still_have_no_input() {
    for change in [
        "path",
        "label",
        "role",
        "disabled",
        "secure",
        "duplicate",
        "bounds",
        "value",
        "title",
        "url",
        "lane",
        "missing",
        "action",
        "modal",
    ] {
        let c = Case::new(120).await;
        let f = c.frame().await;
        let mut s = c.driver.state.write().await;
        let w = &mut s.windows[0];
        let nodes = &mut w.root.children[0].children;
        let target = &mut nodes[TARGET];
        match change {
            "path" => target.path = "0.0.999".into(),
            "label" => target.label = Some("别的按钮".into()),
            "role" => target.role = "AXLink".into(),
            "disabled" => target.enabled = false,
            "secure" => target.secure = true,
            "duplicate" => {
                let mut twin = target.clone();
                twin.path = "0.0.117".into();
                nodes.push(twin);
            }
            "bounds" => target.bounds.as_mut().unwrap().x += 24.,
            "value" => target.value = Some("new".into()),
            "title" => w.window.title = "Other".into(),
            "url" => w.window.url = Some("https://example.invalid/".into()),
            "action" => target.actions.clear(),
            "missing" => {
                nodes.pop();
            }
            "modal" => nodes.insert(
                0,
                AxNode {
                    role: "AXDialog".into(),
                    path: "0.0.500".into(),
                    enabled: true,
                    ..Default::default()
                },
            ),
            "lane" => (),
            _ => unreachable!(),
        }
        drop(s);
        let r = c
            .click(&f, if change == "lane" { "else" } else { "lane" })
            .await;
        assert_eq!(r["status"], "error", "{change} {r}");
        assert!(c.driver.recorded_actions().await.is_empty(), "{change}");
        assert_eq!(r["telemetry"]["dispatchMs"], 0);
        assert!(r["telemetry"]["firstInputMs"].is_null());
    }
}
#[tokio::test]
async fn evicted_frame_cannot_be_recovered_by_label() {
    let c = Case::new(120).await;
    let f = c.frame().await;
    for i in 0..65 {
        c.observe(Some(QUERY), &format!("lane-{i}")).await;
    }
    let r = c.click(&f, "lane").await;
    assert!(
        r["steps"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("not found or expired"),
        "{r}"
    );
    assert!(c.driver.recorded_actions().await.is_empty());
}

#[tokio::test]
async fn same_text_after_reobserve_does_not_rebind_old_handle() {
    let c = Case::new(120).await;
    let f = c.frame().await;
    c.driver.state.write().await.windows[0].root.children[0].children[TARGET].path =
        "0.0.999".into();
    let diff = dispatch_tool_call(
        &c.engine,
        json!({"op":"observe","mode":"background","app":"Acme Settings","windowId":5001,
        "session":"lane","query":QUERY,"maxNodes":80,"ocr":false,"since":"latest"}),
    )
    .await
    .unwrap();
    assert!(
        !diff["compactText"].as_str().unwrap().contains("NO_CHANGE"),
        "{diff}"
    );
    let changed = c.frame().await;
    let result = c.click(&f, "lane").await;
    assert_ne!(
        f, changed,
        "unchanged display text must not overwrite an unrelated target"
    );
    assert_eq!(result["status"], "error");
    assert!(c.driver.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn recovered_button_still_requires_approval() {
    let c = Case::new(120).await;
    c.driver.state.write().await.windows[0].root.children[0].children[TARGET].label =
        Some("删除设置".into());
    let f = c.observe(Some(QUERY), "lane").await;
    let result = c.click(f["frame"].as_str().unwrap(), "lane").await;
    assert_eq!(result["status"], "risky-action-blocked", "{result}");
    assert!(c.driver.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn read_only_find_checks_action_view_and_filtered_view_separately() {
    for budget in [120, 160] {
        let c = Case::new(budget).await;
        // Limit distinct partial matches below the find verb's five-hit cutoff.
        for n in &mut c.driver.state.write().await.windows[0].root.children[0].children[0..3] {
            n.label = Some("新对话".into());
        }
        let f = c.frame().await;
        let r=dispatch_tool_call(&c.engine,json!({"op":"act","mode":"background","app":"Acme Settings","windowId":5001,
            "session":"lane","plan":"find \"设置\"","observeAfter":true,"observeQuery":QUERY,"observeDiff":false})).await.unwrap();
        assert_eq!(r["status"], "ok", "{r}");
        let detail = r["steps"][0]["detail"].as_str().unwrap();
        assert_eq!(detail.ends_with(" 设置"), budget == 160, "{detail}");
        assert_eq!(r["afterObservation"]["frame"], f);
        assert!(
            r["afterObservation"]["compactText"]
                .as_str()
                .unwrap()
                .contains("#7 btn \"设置\"")
        );
        assert!(c.driver.recorded_actions().await.is_empty());
    }
}

#[tokio::test]
async fn visible_button_changed_value_cannot_reuse_a_filtered_handle() {
    let c = Case::new(160).await;
    let f = c.frame().await;
    c.driver.state.write().await.windows[0].root.children[0].children[TARGET].value =
        Some("changed".into());
    let r = c.click(&f, "lane").await;
    assert_eq!(r["status"], "error");
    assert!(c.driver.recorded_actions().await.is_empty());
}

#[tokio::test]
async fn filtered_manage_can_be_missing_from_the_unfiltered_read_only_find() {
    let c = Case::new(120).await;
    c.driver.state.write().await.windows[0].root.children[0].children[TARGET].label =
        Some("管理".into());
    // Without a prior filtered view the bounded index really does miss it.
    let miss = c.find_manage("lane", 5001).await.unwrap();
    assert_eq!(miss["status"], "error");
    assert!(
        miss["steps"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("found 0 match")
    );
    let obs = c.observe(Some("管理"), "lane").await;
    assert!(
        obs["compactText"]
            .as_str()
            .unwrap()
            .contains("btn \"管理\"")
    );
    let r=dispatch_tool_call(&c.engine,json!({"op":"act","mode":"background","app":"Acme Settings","windowId":5001,
        "session":"lane","plan":"find 管理","observeAfter":true,"observeQuery":"管理","observeDiff":false})).await.unwrap();
    assert_eq!(r["status"], "ok");
    assert!(
        r["steps"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("revalidated AX button")
    );
    assert!(c.driver.recorded_actions().await.is_empty());
}

const PLUGINS: &str = "插件|技能|工具|连接|自定义|管理|导入|添加|本地";

impl Case {
    async fn manage(budget: usize, depth: usize) -> Self {
        let c = Self::new(budget).await;
        {
            let mut state = c.driver.state.write().await;
            let children = &mut state.windows[0].root.children[0].children;
            let mut button = children.pop().unwrap();
            button.label = Some("管理".into());
            button.path.push_str(&".0".repeat(depth));
            // Real plugin page exposes both the AXButton and its text.
            button.children.push(AxNode {
                path: format!("{}.0", button.path),
                role: "AXStaticText".into(),
                label: Some("管理".into()),
                enabled: true,
                bounds: button.bounds,
                ..Default::default()
            });
            for level in (0..depth).rev() {
                button = AxNode {
                    path: format!("0.0.{TARGET}{}", ".0".repeat(level)),
                    role: "AXGroup".into(),
                    enabled: true,
                    children: vec![button],
                    ..Default::default()
                };
            }
            children.push(button);
        }
        c
    }
    async fn find_manage(&self, lane: &str, window: u32) -> Result<Value, String> {
        dispatch_tool_call(&self.engine,json!({"op":"act","mode":"background","app":"Acme Settings","windowId":window,
            "session":lane,"plan":"find \"管理\"","observeAfter":true,"observeQuery":"管理|插件|添加","observeDiff":false})).await
    }
}

#[tokio::test]
async fn find_rechecks_filtered_manage_without_suggesting_a_bare_handle() {
    for (budget, depth) in [(160, 24), (120, 0), (120, 24)] {
        let c = Case::manage(budget, depth).await;
        let obs = c.observe(Some(PLUGINS), "lane").await;
        assert_eq!(obs["truncated"], false);
        assert!(
            obs["compactText"]
                .as_str()
                .unwrap()
                .contains("btn \"管理\"")
        );
        let r = c.find_manage("lane", 5001).await.unwrap();
        let detail = r["steps"][0]["detail"].as_str().unwrap();
        println!(
            "manage budget={budget} depth={depth} status={} reads={} detail={detail} inputs={}",
            r["status"],
            r["telemetry"]["reads"],
            c.driver.recorded_actions().await.len()
        );
        assert_eq!(r["status"], "ok");
        assert!(detail.contains("管理"));
        if budget == 120 {
            assert!(
                !detail.contains('#'),
                "filtered ids cannot be used in the unfiltered index"
            );
            assert!(detail.contains("revalidated"));
        } else {
            assert!(detail.starts_with("found 2 match"));
        }
        assert!(c.driver.recorded_actions().await.is_empty());
    }
}

#[tokio::test]
async fn find_does_not_revive_stale_or_inaccessible_buttons() {
    for change in [
        "no_frame",
        "other_lane",
        "duplicate_before",
        "other_window",
        "duplicate",
        "hidden",
        "offscreen",
        "disabled",
        "secure",
        "modal",
        "renamed",
        "moved",
        "permission",
        "permission_before_observe",
        "depth_limit",
        "complete_miss",
    ] {
        let c = Case::manage(120, if change == "depth_limit" { 38 } else { 0 }).await;
        if change == "permission_before_observe" {
            c.driver.state.write().await.deny_accessibility = true;
            let err = dispatch_tool_call(
                &c.engine,
                json!({"op":"observe","mode":"background","app":"Acme Settings","windowId":5001,
                "session":"lane","query":"管理","ocr":false}),
            )
            .await
            .unwrap_err();
            assert!(err.contains("accessibility permission not granted"));
            assert!(c.driver.recorded_actions().await.is_empty());
            println!("manage rejected: {change} inputs=0");
            continue;
        }
        if change == "duplicate_before" {
            let mut s = c.driver.state.write().await;
            let nodes = &mut s.windows[0].root.children[0].children;
            let mut twin = nodes[TARGET].clone();
            twin.path = "0.0.117".into();
            twin.children.clear();
            nodes.push(twin);
        }
        if change != "no_frame" {
            let o = c.observe(Some(PLUGINS), "lane").await;
            assert_eq!(
                o["compactText"].as_str().unwrap().contains("btn \"管理\""),
                change != "depth_limit"
            );
        }
        {
            let mut s = c.driver.state.write().await;
            let nodes = &mut s.windows[0].root.children[0].children;
            let button = &mut nodes[TARGET];
            match change {
                "other_window" => {
                    let mut twin = s.windows[0].clone();
                    twin.window.window_id = 9501;
                    twin.window.is_focused = false;
                    s.windows.push(twin);
                }
                "duplicate" => {
                    let mut twin = button.clone();
                    twin.path = "0.0.117".into();
                    twin.children.clear();
                    nodes.push(twin);
                }
                "hidden" => button.bounds.as_mut().unwrap().width = 0.,
                "offscreen" => button.bounds.as_mut().unwrap().x = 2000.,
                "disabled" => button.enabled = false,
                "secure" => button.secure = true,
                "renamed" => button.label = Some("其他".into()),
                "moved" => button.path = "0.0.222".into(),
                "modal" => nodes.push(AxNode {
                    role: "AXDialog".into(),
                    path: "0.0.117".into(),
                    enabled: true,
                    ..Default::default()
                }),
                "permission" => s.deny_accessibility = true,
                "complete_miss" => nodes.clear(),
                _ => (),
            }
        }
        let result = c
            .find_manage(
                if change == "other_lane" {
                    "else"
                } else {
                    "lane"
                },
                if change == "other_window" { 9501 } else { 5001 },
            )
            .await;
        if change == "permission" {
            assert!(
                result
                    .unwrap_err()
                    .contains("accessibility permission not granted")
            );
        } else {
            let r = result.unwrap();
            assert_eq!(r["status"], "error", "{change} {r}");
            assert!(
                r["steps"][0]["detail"]
                    .as_str()
                    .unwrap()
                    .contains("found 0 match"),
                "{change} {r}"
            );
        }
        assert!(c.driver.recorded_actions().await.is_empty(), "{change}");
        println!("manage rejected: {change} inputs=0");
    }
}

#[tokio::test]
async fn find_is_literal_label_search_not_a_query_expression_or_value_lookup() {
    let c = Case::new(160).await;
    c.driver.state.write().await.windows[0].root.children[0].children[0].value =
        Some("管理".into());
    let o = c.observe(Some("管理|插件"), "lane").await;
    assert!(o["compactText"].as_str().unwrap().contains("管理"));
    for q in ["管理", "管理|插件", "^设置$"] {
        let r = dispatch_tool_call(
            &c.engine,
            json!({"op":"act","mode":"background","app":"Acme Settings","windowId":5001,
            "session":"lane","plan":format!("find \"{q}\"")}),
        )
        .await
        .unwrap();
        assert_eq!(r["status"], "error");
    }
    assert!(c.driver.recorded_actions().await.is_empty());
}
