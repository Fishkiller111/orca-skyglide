//! Offline scenario tests. No desktop APIs, real accounts, or external services.
use axum::{
    Json, Router,
    response::sse::{Event, Sse},
    routing::post,
};
use serde_json::{Value, json};
use skyglide_daemon::{
    config::{ExecutionMode, PlannerProvider, RuntimeConfig},
    engine::executor::{SkyGlideEngine, TaskParams, TaskResult},
    platform::{AxNode, TargetSelector, mock::MockPlatformDriver},
};
use std::{
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;
type Driver = Arc<MockPlatformDriver>;
fn node(path: &str, role: &str, label: &str) -> AxNode {
    AxNode {
        path: path.into(),
        role: role.into(),
        label: Some(label.into()),
        enabled: true,
        actions: vec!["AXPress".into()],
        ..Default::default()
    }
}
async fn fixture(delay: u64, timeout: u64) -> (Arc<SkyGlideEngine>, Driver) {
    let driver = Arc::new(MockPlatformDriver::with_demo_desktop());
    {
        let mut st = driver.state.write().await;
        let w = st
            .windows
            .iter_mut()
            .find(|w| w.app.name == "Acme Settings")
            .unwrap();
        w.window.url = Some("https://douyin.test/user/self?modal_id=A".into());
        w.root.children = vec![
            node("0.0", "AXButton", "预览作品"),
            node("0.1", "AXButton", "评论"),
            node("0.2", "AXTextField", "搜索"),
            node("0.3", "AXButton", "发送"),
        ];
    }
    let router=Router::new().route("/chat/completions",post(move|Json(body):Json<Value>|async move{
 let req=body["messages"].as_array().unwrap().last().unwrap().to_string();
 let plan=if req.contains("无命中"){
 "find \"not-present\"\ndone \"success\"\n"
 }else if req.contains("虚报"){ "done \"success\"\n" }
 else if req.contains("新节点"){if req.contains("Round: 1/"){ "wait 40\nrefresh\n" }else if req.contains("动态节点"){ "invoke \"动态节点\"\ndone\n" }else{"done\n"}}
 else if req.contains("错误目标"){ "fill \"搜索\" \"wrong\"\ndone\n" }
 else if req.contains("发送评论"){ "fill \"评论输入框\" \"offline\"\ninvoke \"发送\"\ndone\n" }
 else if req.contains("文案"){ "done \"draft https://github.test/repo\"\n" }
 else if req.contains("第一个视频"){ "invoke \"预览作品\"\ndone\n" }
 else if req.contains("打开评论区"){ "invoke \"评论\"\ndone\n" }
 else if req.contains("填写评论"){ "fill \"评论输入框\" \"offline\"\ndone\n" }
 else if req.contains("查找"){ "find \"搜索\"\ndone\n" }
 else { "invoke \"预览作品\"\ninvoke \"评论\"\ndone\n" };
 Sse::new(async_stream::stream!{
 tokio::time::sleep(Duration::from_millis(delay)).await;
 yield Ok::<_,Infallible>(Event::default().data(json!({"choices":[{"delta":{"content":plan}}]}).to_string()));
 })
 }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut cfg = RuntimeConfig::default();
    cfg.planner.provider = PlannerProvider::OpenAiCompatible;
    cfg.planner.base_url = format!("http://{addr}");
    cfg.planner.auto_prewarm = false;
    cfg.planner.timeout_ms = timeout;
    let engine = Arc::new(SkyGlideEngine::new(
        driver.clone(),
        Arc::new(RwLock::new(cfg)),
    ));
    (engine, driver)
}
fn task(goal: &str) -> TaskParams {
    TaskParams {
        goal: goal.into(),
        session: Some("isolated-sim".into()),
        selector: TargetSelector {
            app: Some("Acme Settings".into()),
            ..Default::default()
        },
        mode: Some(ExecutionMode::Background),
        ..Default::default()
    }
}
async fn run(e: &SkyGlideEngine, g: &str) -> TaskResult {
    e.run_task(task(g)).await.unwrap()
}
async fn change(d: &Driver, f: impl FnOnce(&mut skyglide_daemon::platform::mock::MockWindowState)) {
    let mut s = d.state.write().await;
    f(s.windows
        .iter_mut()
        .find(|w| w.app.name == "Acme Settings")
        .unwrap())
}
fn field() -> AxNode {
    node("0.4", "AXTextArea", "评论输入框")
}
async fn after(
    d: Driver,
    target: &str,
    f: impl FnOnce(&mut skyglide_daemon::platform::mock::MockWindowState) + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    let target = target.to_owned();
    tokio::spawn(async move {
        for _ in 0..400 {
            if d.recorded_actions()
                .await
                .iter()
                .any(|a| a.target == target)
            {
                change(&d, f).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("expected offline action {target}");
    })
}

#[tokio::test]
async fn comparable_sequence() {
    for _ in 0..5 {
        let (e, d) = fixture(120, 3000).await;
        change(&d, |w| {
            w.window.url = Some("https://creator.douyin.test/manage".into())
        })
        .await;
        let simple = run(&e, "查找搜索").await;
        let h = after(d.clone(), "预览作品", |w| {
            w.window.url = Some("https://douyin.test/user/self?modal_id=A".into())
        })
        .await;
        let video = run(&e, "打开第一个视频").await;
        h.await.unwrap();
        let h = after(d.clone(), "评论", |w| w.root.children.push(field())).await;
        let panel = run(&e, "打开评论区").await;
        h.await.unwrap();
        let draft = run(&e, "生成首评文案").await;
        let write = run(&e, "填写评论：offline").await;
        let complex = run(&e, "执行两步点击").await;
        let a = d.recorded_actions().await;
        let gap = a.last().unwrap().at.duration_since(a[a.len() - 2].at);
        println!(
            "BENCH observe={} simple={} video={} panel={} draft={} write={} complex={} gap={} states={:?}",
            simple.telemetry.observe_ms,
            simple.telemetry.total_ms,
            video.telemetry.total_ms,
            panel.telemetry.total_ms,
            draft.telemetry.total_ms,
            write.telemetry.total_ms,
            complex.telemetry.first_input_ms.unwrap_or_default(),
            gap.as_millis(),
            [
                &simple.status,
                &video.status,
                &panel.status,
                &draft.status,
                &write.status,
                &complex.status
            ]
        );
        println!(
            "ACTION video={} panel={} fill={} complex={} queue={} startup={} inference={}",
            video.telemetry.first_action_ms.unwrap(),
            panel.telemetry.first_action_ms.unwrap(),
            write.telemetry.first_action_ms.unwrap(),
            complex.telemetry.first_action_ms.unwrap(),
            complex.telemetry.queue_ms,
            complex.telemetry.startup_ms,
            complex.telemetry.inference_ms
        );
        assert_eq!(video.telemetry.completion.as_deref(), Some("verified"));
        assert_eq!(panel.telemetry.completion.as_deref(), Some("verified"));
        assert_eq!(write.telemetry.completion.as_deref(), Some("filled"));
        assert_eq!(draft.status, "draft");
        assert_eq!(complex.telemetry.steps_dispatched, 2);
        assert!(a.iter().all(|a| a.target != "发送" && a.target != "搜索"));
        assert!(
            a.iter()
                .any(|a| a.target == "评论输入框" && a.detail == "offline")
        );
    }
}

#[tokio::test]
async fn no_false_success_or_wrong_target() {
    let (e, d) = fixture(5, 3000).await;
    assert_ne!(run(&e, "无命中").await.status, "ok");
    assert_ne!(run(&e, "虚报").await.status, "ok");
    assert_eq!(run(&e, "生成首评文案").await.status, "draft");
    assert_ne!(run(&e, "填写评论错误目标").await.status, "ok");
    change(&d, |w| {
        w.root.children.push(field());
        w.window.url = Some("https://douyin.test/user/self?modal_id=B".into())
    })
    .await;
    assert_eq!(run(&e, "填写评论：offline").await.status, "target-changed");
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn refreshed_nodes_and_readback() {
    let (e, d) = fixture(5, 3000).await;
    let d2 = d.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        change(&d2, |w| {
            w.root.children.push(node("0.5", "AXButton", "动态节点"))
        })
        .await;
    });
    assert_eq!(run(&e, "测试新节点").await.status, "ok");
    assert!(
        d.recorded_actions()
            .await
            .iter()
            .any(|a| a.target == "动态节点")
    );
    change(&d, |w| w.root.children.push(field())).await;
    d.state.write().await.mismatch_field_label = Some(("评论输入框".into(), "wrong".into()));
    assert_ne!(run(&e, "填写评论：offline").await.status, "ok");
}
#[tokio::test]
async fn late_response_and_disconnect() {
    let (e, d) = fixture(400, 3000).await;
    let e2 = e.clone();
    let h = tokio::spawn(async move { run(&e2, "执行两步点击").await });
    tokio::time::sleep(Duration::from_millis(60)).await;
    h.abort();
    let _ = h.await;
    tokio::time::sleep(Duration::from_millis(470)).await;
    assert!(e.list_active_lanes().await.is_empty());
    assert_eq!(e.history(10).await.len(), 1);
    assert!(d.recorded_actions().await.is_empty());
    let (e, d) = fixture(300, 50).await;
    let t = Instant::now();
    let r = run(&e, "执行两步点击").await;
    assert_ne!(r.status, "ok");
    assert!(t.elapsed() < Duration::from_millis(280));
    assert!(e.list_active_lanes().await.is_empty());
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn no_submit_without_permission_or_receipt() {
    let (e, d) = fixture(5, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    assert_ne!(run(&e, "发送评论").await.status, "ok");
    assert!(
        !d.recorded_actions()
            .await
            .iter()
            .any(|a| a.target == "发送")
    );
    let (e, d) = fixture(5, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    let mut req = task("发送评论");
    req.allow_risky = true;
    assert_eq!(
        e.run_task(req.clone()).await.unwrap().status,
        "sent-unverified"
    );
    change(&d, |w| w.root.children[4].value = None).await;
    assert_eq!(e.run_task(req).await.unwrap().status, "duplicate-blocked");
    assert_eq!(
        d.recorded_actions()
            .await
            .iter()
            .filter(|a| a.target == "发送")
            .count(),
        1
    );
}

#[tokio::test]
async fn switch_window_before_delayed_action() {
    let (e, d) = fixture(130, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    let d2 = d.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        change(&d2, |w| w.window.window_id += 1).await;
    });
    let r = run(&e, "请填写评论").await;
    assert_eq!(r.status, "target-changed");
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn draft_continuation_uses_same_video_and_exact_readback() {
    let (e, d) = fixture(10, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    let draft = run(&e, "生成首评文案").await;
    assert_eq!(draft.status, "draft");
    let r = run(&e, "直接帮我在首评中写上去").await;
    assert_eq!(r.telemetry.completion.as_deref(), Some("filled"));
    assert!(r.telemetry.local_fast_path);
    assert!(
        d.recorded_actions()
            .await
            .iter()
            .any(|a| a.kind == "set_value" && Some(&a.detail) == draft.summary.as_ref())
    );
}
#[tokio::test]
async fn receipt_required_on_simulated_publish() {
    let (e, d) = fixture(5, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    let h = after(d.clone(), "发送", |w| {
        w.root.children[4].value = Some(String::new());
        w.root.children.push(node("0.5", "AXStaticText", "offline"));
    })
    .await;
    let mut req = task("发送评论");
    req.allow_risky = true;
    let r = e.run_task(req).await.unwrap();
    h.await.unwrap();
    assert_eq!(r.telemetry.completion.as_deref(), Some("verified"));
    assert_eq!(r.status, "ok");
}
#[tokio::test]
async fn scoped_stop_during_wait_archives_steps() {
    let (e, d) = fixture(5, 3000).await;
    let e2 = e.clone();
    let h = tokio::spawn(async move { run(&e2, "wait 1300").await });
    tokio::time::sleep(Duration::from_millis(65)).await;
    assert!(
        e.stop_scoped(Some("isolated-sim"), false, "test")
            .await
            .stopped
    );
    assert_eq!(h.await.unwrap().status, "aborted");
    assert_eq!(e.history(2).await.len(), 1);
    assert!(d.recorded_actions().await.is_empty());
    assert!(e.list_active_lanes().await.is_empty());
}

#[tokio::test]
async fn explicit_goal_requires_visible_proof() {
    let (e, _) = fixture(10, 3000).await;
    let mut req = task("查找搜索");
    req.until = Some("不存在的回执".to_string());
    assert_eq!(e.run_task(req.clone()).await.unwrap().status, "unverified");
    req.until = Some("搜索".to_string());
    assert_eq!(
        e.run_task(req)
            .await
            .unwrap()
            .telemetry
            .completion
            .as_deref(),
        Some("verified")
    );
}

const CREATOR: &str = "https://creator.douyin.com/creator-micro/home";
const MANAGE: &str = "https://creator.douyin.com/creator-micro/content/manage";
const VIDEO: &str = "https://www.douyin.com/user/self?modal_id=1234";
const PROMO: &str = "在我这个视频的评论区发一条首评,因为我就是作者,所以说你要帮我发一条推广我这个项目的评论,其实主要就是放给他地址";
fn first_comment() -> AxNode {
    let mut el = node("0.0", "AXStaticText", "抢首评");
    el.bounds = Some(skyglide_daemon::platform::Rect {
        x: 130.,
        y: 160.,
        width: 44.,
        height: 22.,
    });
    el
}
fn empty_editor() -> AxNode {
    let mut n = field();
    n.label = None;
    n.placeholder = Some("留下你的精彩评论吧".into());
    n.value = Some(String::new());
    n
}
#[tokio::test]
async fn creator_sequence_without_planner_or_blind_waits() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(CREATOR.into());
        w.root.children = vec![
            node("0.0", "AXMenuItem", "内容管理"),
            node("0.1", "AXStaticText", "内容管理"),
        ];
    })
    .await;
    let h = after(d.clone(), "内容管理", |w| {
        w.window.url = Some(MANAGE.into());
        w.root.children.push(node("0.2", "AXButton", "预览作品"));
    })
    .await;
    let manage = run(&e, "打开我的内容管理").await;
    h.await.unwrap();
    let h = after(d.clone(), "预览作品", |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children = vec![
            first_comment(),
            node("0.1", "AXTextField", "发一条友好的弹幕吧"),
            node("0.2", "AXStaticText", "发送"),
        ];
    })
    .await;
    let video = run(&e, "打开我的第一个视频").await;
    h.await.unwrap();
    let h = after(d.clone(), "抢首评", |w| {
        let mut tab = node("0.3", "AXRadioButton", "评论");
        tab.selected = true;
        w.root
            .children
            .extend([tab, node("0.4", "AXStaticText", "全部评论(")]);
    })
    .await;
    let promo = run(&e, PROMO).await;
    h.await.unwrap();
    let next = run(&e, "你倒是操作呀").await;
    assert_eq!(manage.telemetry.completion.as_deref(), Some("verified"));
    assert_eq!(video.telemetry.completion.as_deref(), Some("verified"));
    assert_eq!(promo.status, "target-unverified");
    assert!(next.reason.as_deref().unwrap().contains("评论区已打开"));
    for r in [manage, video, promo, next] {
        assert!(r.telemetry.local_fast_path);
        assert_eq!(r.telemetry.planner_rounds, 0);
        assert!(r.steps.iter().all(|s| s.verb == "invoke"));
    }
    assert_eq!(d.recorded_actions().await.len(), 3);
}
#[tokio::test]
async fn verified_comment_entry_then_exact_address_only() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children = vec![
            first_comment(),
            node("0.1", "AXTextField", "搜索评论"),
            node("0.2", "AXTextField", "弹幕评论"),
            node("0.3", "AXButton", "发送"),
        ];
    })
    .await;
    let h = after(d.clone(), "抢首评", |w| {
        w.root.children.push(empty_editor())
    })
    .await;
    let r = run(&e, &format!("{PROMO}：https://github.test/Project")).await;
    h.await.unwrap();
    assert_eq!(r.telemetry.completion.as_deref(), Some("filled"), "{r:?}");
    assert_eq!(
        d.recorded_actions().await.last().unwrap().detail,
        "https://github.test/Project"
    );
    let count = d.recorded_actions().await.len();
    assert_ne!(run(&e, "填写评论：另一条").await.status, "ok");
    assert_ne!(run(&e, "你倒是操作呀").await.status, "ok");
    assert_eq!(d.recorded_actions().await.len(), count);
    assert!(
        !d.recorded_actions()
            .await
            .iter()
            .any(|a| a.target == "发送")
    );
}
#[tokio::test]
async fn comment_continuation_does_not_cross_video_or_session() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children.clear()
    })
    .await;
    assert_eq!(
        run(&e, "填写评论：offline").await.status,
        "target-unverified"
    );
    change(&d, |w| w.root.children.push(empty_editor())).await;
    let mut other = task("你倒是操作呀");
    other.session = Some("another".into());
    assert_eq!(e.run_task(other).await.unwrap().status, "target-unverified");
    change(&d, |w| {
        w.window.url = Some("https://www.douyin.com/user/self?modal_id=4321".into())
    })
    .await;
    assert_eq!(run(&e, "你倒是操作呀").await.status, "target-changed");
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn ambiguous_comment_fields_and_unknown_value_never_receive_writes() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children = vec![field()]
    })
    .await;
    assert_ne!(run(&e, "填写评论：offline").await.status, "ok");
    change(&d, |w| {
        let mut second = empty_editor();
        second.path = "0.5".into();
        w.root.children = vec![empty_editor(), second]
    })
    .await;
    assert_ne!(run(&e, "填写评论：offline").await.status, "ok");
    assert!(d.recorded_actions().await.is_empty());
}

#[tokio::test]
async fn delayed_chrome_value_rechecks_without_replaying_input() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.root.children.push(field());
    })
    .await;
    d.state.write().await.mismatch_field_label = Some(("评论输入框".into(), String::new()));
    let d2 = d.clone();
    let h = tokio::spawn(async move {
        for _ in 0..200 {
            if d2
                .recorded_actions()
                .await
                .iter()
                .any(|a| a.kind == "set_value")
            {
                tokio::time::sleep(Duration::from_millis(75)).await;
                change(&d2, |w| w.root.children[4].value = Some("offline".into())).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("missing write");
    });
    let r = run(&e, "填写评论：offline").await;
    h.await.unwrap();
    assert_eq!(r.telemetry.completion.as_deref(), Some("filled"), "{r:?}");
    assert_eq!(
        d.recorded_actions()
            .await
            .iter()
            .filter(|a| a.kind == "set_value")
            .count(),
        1
    );
}
#[tokio::test]
async fn draft_only_with_negative_input_and_explicit_continuation() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| w.root.children.push(field())).await;
    let r = run(&e, "生成首评文案，只生成草稿，禁止点击、输入、发布。").await;
    assert_eq!(r.status, "draft");
    assert!(d.recorded_actions().await.is_empty());
    let next = run(&e, "写上去").await;
    assert_eq!(next.telemetry.completion.as_deref(), Some("filled"));
    assert_eq!(next.telemetry.planner_rounds, 0);
    assert_eq!(
        d.recorded_actions().await.last().unwrap().detail,
        r.summary.unwrap()
    );
}
#[tokio::test]
async fn pending_promo_accepts_only_the_supplied_link() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children = vec![empty_editor()]
    })
    .await;
    let r = run(&e, PROMO).await;
    assert!(r.reason.unwrap().contains("项目地址"));
    assert!(d.recorded_actions().await.is_empty());
    let r = run(&e, "项目地址是 https://github.test/A").await;
    assert_eq!(r.telemetry.completion.as_deref(), Some("filled"));
    assert_eq!(
        d.recorded_actions().await.last().unwrap().detail,
        "https://github.test/A"
    );
}

fn rich_hint() -> AxNode {
    let mut n = node("0.2", "AXStaticText", "留下你的精彩评论吧");
    n.bounds = Some(skyglide_daemon::platform::Rect {
        x: 410.,
        y: 305.,
        width: 120.,
        height: 18.,
    });
    n
}
fn rich_field() -> AxNode {
    let mut n = node("0.3", "AXTextArea", "");
    n.value = Some("\n".into());
    n.focused = true;
    n.bounds = Some(skyglide_daemon::platform::Rect {
        x: 400.,
        y: 300.,
        width: 320.,
        height: 40.,
    });
    n
}
#[tokio::test]
async fn mounted_douyin_editor_needs_hint_focus_and_empty_value() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        let mut selected = node("0.0", "AXRadioButton", "评论");
        selected.selected = true;
        w.root.children = vec![
            selected,
            node("0.1", "AXStaticText", "全部评论("),
            rich_hint(),
        ];
    })
    .await;
    let h = after(d.clone(), "留下你的精彩评论吧", |w| {
        w.root.children.push(rich_field())
    })
    .await;
    let r = run(&e, PROMO).await;
    h.await.unwrap();
    assert_eq!(r.steps.len(), 1);
    assert!(r.reason.as_deref().unwrap().contains("项目地址"));
    let r = run(&e, "地址是 https://github.test/repo").await;
    assert_eq!(r.telemetry.completion.as_deref(), Some("filled"), "{r:?}");
    for case in 0..4 {
        change(&d, |w| {
            let mut n = rich_field();
            match case {
                0 => n.value = Some("已有草稿".into()),
                1 => n.focused = false,
                2 => n.bounds.as_mut().unwrap().x = 1000.,
                _ => w.root.children[0].selected = false,
            }
            w.root.children[3] = n;
        })
        .await;
        assert_ne!(run(&e, "填写评论：offline").await.status, "ok");
    }
    assert_eq!(
        d.recorded_actions()
            .await
            .iter()
            .filter(|a| a.kind == "set_value")
            .count(),
        1
    );
}

#[tokio::test]
async fn remounted_placeholder_is_checked_before_reveal_and_cannot_send() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(VIDEO.into());
        w.root.children = vec![first_comment()]
    })
    .await;
    let opened = after(d.clone(), "抢首评", |w| {
        let mut tab = node("0.0", "AXRadioButton", "评论");
        tab.selected = true;
        let mut hint = rich_hint();
        hint.path = "0.9".into();
        w.root.children = vec![tab, node("0.1", "AXStaticText", "全部评论("), hint];
    })
    .await;
    let d2 = d.clone();
    let mounted = tokio::spawn(async move {
        opened.await.unwrap();
        tokio::time::sleep(Duration::from_millis(22)).await;
        change(&d2, |w| w.root.children[2] = rich_hint()).await;
    });
    let focused = after(d.clone(), "留下你的精彩评论吧", |w| {
        w.root.children.push(rich_field())
    })
    .await;
    let result = run(&e, PROMO).await;
    mounted.await.unwrap();
    focused.await.unwrap();
    assert!(result.reason.unwrap().contains("请提供确切"));
    assert_eq!(result.telemetry.planner_rounds, 0);
    assert_eq!(result.steps.len(), 2);
    assert!(
        result
            .steps
            .iter()
            .all(|s| s.status == "ok" && s.verb == "invoke")
    );
    assert!(run(&e, "你倒是操作呀").await.steps.is_empty());
    assert_eq!(d.recorded_actions().await.len(), 2);
}

#[tokio::test]
async fn creator_search_is_not_proof_rows_are_ready() {
    let (e, d) = fixture(0, 3000).await;
    change(&d, |w| {
        w.window.url = Some(CREATOR.into());
        w.root.children = vec![node("0.0", "AXMenuItem", "内容管理")];
    })
    .await;
    let h = after(d.clone(), "内容管理", |w| {
        w.window.url = Some(MANAGE.into());
        w.root
            .children
            .push(node("0.1", "AXTextField", "搜索作品标题、正文"));
    })
    .await;
    let d2 = d.clone();
    let rendered = tokio::spawn(async move {
        h.await.unwrap();
        tokio::time::sleep(Duration::from_millis(160)).await;
        change(&d2, |w| {
            w.root.children.push(node("0.2", "AXButton", "预览作品"))
        })
        .await;
    });
    let result = run(&e, "打开我的内容管理").await;
    assert_eq!(result.telemetry.completion.as_deref(), Some("verified"));
    assert!(rendered.is_finished());
    rendered.await.unwrap();
    assert_eq!(result.steps.len(), 1);
}

/// Exercise a real process boundary without mutating global variables in the
/// test runner. Both child processes use the in-memory desktop and a local SSE
/// planner. No actual browser, model or real account is used.
#[tokio::test]
async fn uncertain_send_is_blocked_after_restart() {
    const PHASE: &str = "SKYGLIDE_P0_SEND_TEST";
    if let Ok(phase) = std::env::var(PHASE) {
        let (e, d) = fixture(5, 3000).await;
        change(&d, |w| w.root.children.push(field())).await;
        let mut req = task("发送评论");
        req.allow_risky = true;
        req.session = Some(phase.clone());
        let result = e.run_task(req).await.unwrap();
        let dispatched = d
            .recorded_actions()
            .await
            .iter()
            .filter(|a| a.target == "发送")
            .count();
        if phase == "first" {
            assert_eq!(result.status, "sent-unverified");
            assert_eq!(dispatched, 1);
        } else {
            assert_eq!(result.status, "duplicate-blocked");
            assert_eq!(dispatched, 0);
        }
        return;
    }
    let dir = std::env::temp_dir().join(format!("skyglide-p0-{}", uuid::Uuid::new_v4()));
    for phase in ["first", "restart"] {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "uncertain_send_is_blocked_after_restart"])
            .env(PHASE, phase)
            .env("SKYGLIDE_TASK_DIR", &dir)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
