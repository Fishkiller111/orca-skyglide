use serde_json::{Value, json};
use skyglide_daemon::{
    config::RuntimeConfig, engine::executor::SkyGlideEngine, mcp::tools::dispatch_tool_call,
    platform::mock::MockPlatformDriver,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::RwLock;
fn test_engine() -> (Arc<SkyGlideEngine>, Arc<MockPlatformDriver>) {
    let d = Arc::new(MockPlatformDriver::with_demo_desktop());
    let e = Arc::new(SkyGlideEngine::new(
        d.clone(),
        Arc::new(RwLock::new(RuntimeConfig::default())),
    ));
    (e, d)
}
fn workflow(step: Value) -> Value {
    json!({"op":"workflow","session":"p0-nested","mode":"background","workflow":{"steps":[step]}})
}
#[tokio::test]
async fn nested_task_inherits_session_and_until() {
    let (e, d) = test_engine();
    let r=dispatch_tool_call(&e,workflow(json!({"op":"task","app":"Acme Settings","windowId":5001,"goal":"查找General","until":"no-receipt"}))).await.unwrap();
    assert_eq!(r["status"], "unverified", "{r}");
    assert_eq!(r["steps"][0]["output"]["session"], "p0-nested", "{r}");
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn nested_step_cannot_grant_drive_or_risk() {
    let (e, d) = test_engine();
    for step in [
        json!({"op":"act","app":"Notes","mode":"drive","plan":"invoke x"}),
        json!({"op":"task","app":"Notes","allowRisky":true,"goal":"查找x"}),
    ] {
        let r = dispatch_tool_call(&e, workflow(step)).await.unwrap();
        assert_eq!(r["status"], "approval_required");
    }
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn old_frame_is_not_after_observation() {
    let (e, d) = test_engine();
    d.state.write().await.fail_reads_after_action = true;
    let r = dispatch_tool_call(
        &e,
        json!({"op":"act","app":"Acme Settings","windowId":5001,"plan":"invoke \"Apply Changes\""}),
    )
    .await
    .unwrap();
    assert_eq!(r["status"], "observation-failed", "{r}");
    assert!(r["afterObservation"].is_null() && r["postActionDelta"].is_null());
    assert_eq!(d.recorded_actions().await.len(), 1);
}
#[tokio::test]
async fn transient_same_pid_switch_is_not_hidden_by_restoration() {
    let (e, d) = test_engine();
    let mut twin = d.state.read().await.windows[0].clone();
    twin.window.window_id = 8080;
    twin.window.is_focused = false;
    d.state.write().await.windows.push(twin);
    let worker = tokio::spawn(async move {
        dispatch_tool_call(
            &e,
            json!({"op":"act","app":"Notes","plan":["wait 240","invoke \"never\""]}),
        )
        .await
        .unwrap()
    });
    for focused in [false, true] {
        tokio::time::sleep(Duration::from_millis(65)).await;
        let mut s = d.state.write().await;
        s.windows[0].window.is_focused = focused;
        s.windows.last_mut().unwrap().window.is_focused = !focused;
    }
    let r = worker.await.unwrap();
    assert_eq!(r["status"], "yielded_to_human", "{r}");
    assert_eq!(r["focusPreserved"], false);
    assert!(d.recorded_actions().await.is_empty());
}
#[tokio::test]
async fn unrelated_change_is_not_requested_receipt() {
    let (e, d) = test_engine();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        d.state.write().await.windows[0].window.title = "unrelated".into();
        d.notify.notify_waiters();
    });
    let r = dispatch_tool_call(
        &e,
        workflow(
            json!({"op":"watch","app":"Acme Settings","until":"receipt-missing","timeoutMs":80}),
        ),
    )
    .await
    .unwrap();
    assert_eq!(r["status"], "unverified");
}

#[tokio::test]
async fn same_frame_preserves_both_lanes_and_explicit_diff_is_private() {
    let (e, _) = test_engine();
    let snapshot = |session: &str| json!({"op":"observe","app":"Acme Settings","session":session});
    let a = dispatch_tool_call(&e, snapshot("one")).await.unwrap();
    let mut b = snapshot("two");
    b["since"] = a["frame"].clone();
    let b = dispatch_tool_call(&e, b).await.unwrap();
    assert_eq!(a["frame"], b["frame"]);
    assert!(b["baselineFrame"].is_null());
    let r = dispatch_tool_call(
        &e,
        json!({"op":"act","app":"Acme Settings","mode":"preview","session":"one",
        "plan":format!("click frame:{}:#1",a["frame"].as_str().unwrap())}),
    )
    .await
    .unwrap();
    assert_eq!(r["status"], "preview", "{r}");
}

#[tokio::test]
async fn explicit_background_bundle_uses_exact_path_not_dock_suffix() {
    let (e, d) = test_engine();
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let path = base.join("SGM4Q42D547.app");
    std::fs::create_dir_all(&path).unwrap();
    {
        let mut state = d.state.write().await;
        state.installed_apps.push((
            "Fixture Cache Entry".into(),
            path.to_string_lossy().into_owned(),
        ));
        let dock = state
            .windows
            .iter_mut()
            .find(|w| w.app.name == "Dock")
            .unwrap();
        let mut item = dock.root.children[0].clone();
        item.title = Some("App".into());
        item.label = Some("App".into());
        dock.root.children.push(item);
    }
    let r = dispatch_tool_call(&e,json!({"op":"launch","app":path,"mode":"background","newWindow":true,"session":"synthetic-only","viaDock":false})).await.unwrap();
    std::fs::remove_dir(&path).unwrap();
    std::fs::remove_dir(base).unwrap();
    assert_eq!(r["resolvedName"], "SGM4Q42D547", "{r}");
    assert_eq!(r["appPath"], json!(path));
    assert_eq!(r["dedicatedWindow"], true);
    assert!(r["windowId"].as_u64().unwrap_or_default() > 0);
    assert_eq!(r["window"]["appName"], "SGM4Q42D547");
    assert_eq!(r["focusPreserved"], true);
}

#[tokio::test]
async fn missing_focus_must_not_authorize_background_input() {
    let mut violations = Vec::new();
    for has_pid in [false, true] {
        for op in [
            json!({"op":"act","app":"Acme Settings","windowId":5001,"plan":"invoke \"Apply Changes\""}),
            json!({"op":"launch","app":"Notes","newWindow":true}),
            json!({"op":"apply","app":"Acme Settings","windowId":5001,"submit":"Apply Changes"}),
            json!({"op":"task","app":"Acme Settings","windowId":5001,"goal":"点击Apply Changes","rounds":1}),
            json!({"op":"workflow","mode":"drive","workflow":{"steps":[{"op":"act","mode":"background","app":"Acme Settings","windowId":5001,"plan":"invoke \"Apply Changes\""}]}}),
            workflow(
                json!({"op":"act","app":"Acme Settings","windowId":5001,"plan":"invoke \"Apply Changes\""}),
            ),
        ] {
            let (engine, driver) = test_engine();
            let before = {
                let mut state = driver.state.write().await;
                for (idx, w) in state.windows.iter_mut().enumerate() {
                    w.app.is_active = has_pid && idx == 0;
                    w.window.is_focused = false;
                }
                state.windows.len()
            };
            let res = dispatch_tool_call(&engine, op.clone()).await;
            let state = driver.state.read().await;
            let status = res
                .as_ref()
                .ok()
                .and_then(|v| v["status"].as_str())
                .unwrap_or("error");
            let claimed = res.as_ref().is_ok_and(|v| v["focusPreserved"] == true);
            if !state.actions.is_empty()
                || state.windows.len() != before
                || claimed
                || status == "ok"
                || !res
                    .as_ref()
                    .is_err_and(|s| s.contains("background_unavailable: focus_unconfirmed"))
            {
                violations.push((
                    op["op"].clone(),
                    has_pid,
                    status.to_string(),
                    state.actions.len(),
                    state.windows.len() != before,
                    claimed,
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "(op,pid known,status,actions,new window,claimed preservation) {violations:?}"
    );
}

#[tokio::test]
async fn missing_focus_during_launch_readback_vetoes_success() {
    let (e, d) = test_engine();
    d.state.write().await.lose_focus_on_launch_readback = true;
    let r = dispatch_tool_call(
        &e,
        json!({"op":"launch","app":"Notes","mode":"background","newWindow":true,"observeAfter":true}),
    ).await.unwrap();
    assert!(!d.state.read().await.lose_focus_on_launch_readback);
    assert_eq!(r["focusPreserved"], false);
    assert_eq!(r["status"], "yielded_to_human");
    assert_eq!(r["detail"], "focus_unconfirmed");
    assert!(r["afterObservation"].is_null());
    let next = dispatch_tool_call(
        &e,
        json!({"op":"observe","app":"Notes",
        "windowId":r["windowId"],"since":"latest"}),
    )
    .await
    .unwrap();
    assert!(next["baselineFrame"].is_null(), "unsafe baseline retained");
    let actions = d.recorded_actions().await;
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].kind, "launch_background");
}

#[tokio::test]
async fn native_launch_error_must_not_claim_preservation() {
    let (e, d) = test_engine();
    let path = std::env::temp_dir().join(format!("{}.app", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let r = dispatch_tool_call(
        &e,
        json!({"op":"launch","app":path,"mode":"background",
            "newWindow":true,"viaDock":false}),
    )
    .await;
    std::fs::remove_dir(path).unwrap();
    let r = r.unwrap();
    assert_eq!(r["status"], "error");
    assert_eq!(r["focusPreserved"], false);
    assert!(d.recorded_actions().await.is_empty());
}
