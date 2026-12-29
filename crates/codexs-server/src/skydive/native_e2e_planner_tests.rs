//! planner 相关本机回环 E2E（由 `native_e2e_tests.rs` 以 `#[path]` 引入）。

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_pause_resume_via_command() {
    let (_dir, _cfg, fake, mut planner, mut client, _track, frames) = planner_session(
        "pause",
        "step",
        &[
            r#"{"say":"","actions":[]}"#,
            r#"{"say":"","actions":[]}"#,
            r#"{"say":"","actions":[]}"#,
        ],
    )
    .await;
    send_text(&mut client, "evt-q1", "click it").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    reply(request, planner_response("set_directive", "", "Click Blue"));
    wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
    send_text(&mut client, "evt-q2", "/planner pause").await;
    wait_for_calls(&fake.script, |s| s.main_calls >= 2).await;
    let body = main_body(&fake, 1);
    assert!(body.contains("[Planner] Hold"), "body={body}");
    assert!(
        !body.contains("/planner pause"),
        "/planner 命令不得进执行器"
    );
    tokio::time::sleep(QUIET_WAIT).await;
    assert!(planner.requests.try_recv().is_err(), "暂停后不得 review");
    send_text(&mut client, "evt-q3", "/planner resume").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    let ctx = planner_context(&request.body);
    assert_eq!(ctx["task"]["goal"], "click it");
    assert!(!ctx["task"]["updates"].to_string().contains("/planner"));
    reply(
        request,
        planner_response("set_directive", "", "Click Green"),
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 3).await;
    assert!(main_body(&fake, 2).contains("[Planner] Directive: Click Green"));
    frames.abort();
    close_session(&mut client).await;
}

async fn guardian_planner_session(
    tag: &str,
    guardian_reply: &str,
    main_replies: &[&str],
) -> (
    TempDir,
    CodexsConfig,
    FakeOpenAi,
    FakePlanner,
    ConnectedClient,
    Arc<TrackLocalStaticRTP>,
    tokio::task::JoinHandle<()>,
) {
    let fake = spawn_fake_openai(FakeScript::new(main_replies, &[guardian_reply])).await;
    let planner = spawn_fake_planner().await;
    let (dir, cfg, mut runtime) = setup(tag);
    let model = unique_planner_model(tag);
    register_test_endpoint(&model, &planner.endpoint);
    let mut services = native_services(&fake.base_url);
    services["skydive"]["vision"] = json!(true);
    services["skydive"]["guardian"]["mode"] = json!("main");
    services["skydive"]["planner"] = json!({
        "enabled": true, "mode": "step", "tools": "limited", "model": model,
        "interval_seconds": 3600, "review_on_report": true
    });
    runtime.services = services;
    let (offer, track) = create_client_offer_with_video().await;
    let client = connect_client(&runtime, &cfg, offer).await;
    send_h264_frame(&track).await;
    let refresh_track = track.clone();
    let frames = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            send_h264_frame(&refresh_track).await;
        }
    });
    (dir, cfg, fake, planner, client, track, frames)
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_guardian_unavailable_and_cancelled_keep_task() {
    for outcome in ["unavailable", "cancelled"] {
        let reply_json = format!(r#"{{"outcome":"{outcome}"}}"#);
        let (_dir, cfg, fake, mut planner, mut client, _track, frames) = guardian_planner_session(
            &format!("guardian-{outcome}"),
            &reply_json,
            &[r#"{"say":"","actions":[{"type":"computer.click","button":"left"}]}"#],
        )
        .await;
        send_text(&mut client, "evt-g1", "click it").await;
        let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
        reply(
            request,
            planner_response("set_directive", "m", "Click Blue"),
        );
        wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
        // notice 现在也走屏幕气泡（消耗 check/command 编号），非 blocked 的 safety.finished 不再固定 chk-1。
        let mut started_checks = std::collections::HashSet::new();
        let mut saw_finished = false;
        let mut saw_notice = false;
        while !(saw_finished && saw_notice) {
            let event = tokio::time::timeout(STEP_TIMEOUT, next_json(&mut client.messages))
                .await
                .expect("等待 safety.finished 与 planner 通知超时");
            if event["type"] == "computer.safety.started" {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(id.starts_with("chk-"), "check_id 应形如 chk-N：{id}");
                assert!(
                    started_checks.insert(id.clone()),
                    "重复 safety.started：{id}"
                );
            } else if event["type"] == "computer.safety.finished" {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(
                    started_checks.remove(&id),
                    "safety.finished 无配对 started：{id}"
                );
                if event["outcome"] == outcome {
                    saw_finished = true;
                }
            } else if event["type"] == "computer.commands"
                && event["updates"][0]["op"] == "ready"
                && event["updates"][0]["command"]["type"] == "computer.ink"
                && event["updates"][0]["command"]["text"] == "Planner: Directive: Click Blue"
            {
                assert_eq!(event["updates"][0]["command"]["tool"], "text1");
                assert!(
                    event["updates"][0]["input_video_capture_ntp_ms"]
                        .as_i64()
                        .unwrap_or(0)
                        > 0,
                    "有帧流时 notice 应带 capture_ms>0：{event}"
                );
                saw_notice = true;
            } else if event["type"] == "computer.commands"
                && event["updates"][0]["command"]["type"] == "computer.click"
            {
                panic!("非 blocked 不得下发模型动作：{event}");
            }
        }
        // 非 blocked 不得清 task：/planner status 仍显示 Active directive。
        send_text(&mut client, "evt-g2", "/planner status").await;
        frames.abort();
        close_session(&mut client).await;
        let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
        assert!(
            log_text.contains("planner_notice: Active directive — Click Blue"),
            "outcome={outcome} 不应清 task；log={log_text}"
        );
        assert!(
            !log_text.contains("Safety check blocked work"),
            "outcome={outcome} 不应发 blocked notice"
        );
        assert!(
            !log_text.contains("planner_release generation="),
            "outcome={outcome} 不应 release"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_guardian_blocked_clears_task_and_notices() {
    let (_dir, cfg, fake, mut planner, mut client, _track, frames) = guardian_planner_session(
        "guardian-blocked",
        r#"{"outcome":"blocked","explanation":"too risky"}"#,
        &[r#"{"say":"","actions":[{"type":"computer.click","button":"left"}]}"#],
    )
    .await;
    send_text(&mut client, "evt-b1", "click it").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    reply(
        request,
        planner_response("set_directive", "m", "Click Blue"),
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
    let mut started_checks = std::collections::HashSet::new();
    let mut saw_finished = false;
    let mut release_id: Option<String> = None;
    let mut saw_ready = false;
    while !(saw_finished && saw_ready) {
        let event = tokio::time::timeout(STEP_TIMEOUT, next_json(&mut client.messages))
            .await
            .expect("等待 blocked 与 release 事件超时");
        if event["type"] == "computer.safety.started" {
            let id = event["check_id"].as_str().unwrap_or("").to_string();
            assert!(id.starts_with("chk-"), "check_id 应形如 chk-N：{id}");
            assert!(
                started_checks.insert(id.clone()),
                "重复 safety.started：{id}"
            );
        } else if event["type"] == "computer.safety.finished" {
            let id = event["check_id"].as_str().unwrap_or("").to_string();
            assert!(
                started_checks.remove(&id),
                "safety.finished 无配对 started：{id}"
            );
            if event["outcome"] == "blocked" {
                assert_eq!(event["explanation"], "too risky");
                saw_finished = true;
            }
        } else if event["type"] == "computer.commands"
            && event["updates"][0]["command"]["type"] == "computer.release"
        {
            let op = event["updates"][0]["op"].as_str().unwrap_or("");
            let id = event["updates"][0]["command_id"]
                .as_str()
                .unwrap_or("")
                .to_string();
            match op {
                "begin" => {
                    assert!(release_id.is_none(), "release begin 只应一次");
                    assert_eq!(
                        event["updates"][0]["command"],
                        json!({"type":"computer.release"})
                    );
                    release_id = Some(id);
                }
                "ready" => {
                    assert_eq!(Some(id), release_id, "ready 应对应同一 release 命令");
                    saw_ready = true;
                }
                other => panic!("unexpected release op {other}"),
            }
        }
    }
    assert!(saw_finished, "应收到 blocked safety.finished");
    send_text(&mut client, "evt-b2", "/planner status").await;
    frames.abort();
    close_session(&mut client).await;
    let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
    assert!(
        log_text
            .contains("planner_notice: Safety check blocked work. Type a new goal to continue."),
        "blocked 应发 notice；log={log_text}"
    );
    assert!(
        log_text.contains("planner_release generation="),
        "blocked 应清 task 并 release"
    );
    assert!(
        log_text.contains("planner_notice: Waiting for a typed goal."),
        "blocked 后 task 应已清空"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_confirm_not_granted_notices_on_screen() {
    let (_dir, cfg, fake, mut planner, mut client, _track, frames) = planner_session(
        "confirm-notice",
        "step",
        &[
            r#"{"say":"","actions":[{"type":"computer.confirm","at":[100,100],"ms":1000,"action":"click"}]}"#,
            r#"{"say":"","actions":[]}"#,
        ],
    )
    .await;
    send_text(&mut client, "evt-c1", "do it").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    reply(
        request,
        planner_response("set_directive", "m", "Click Blue"),
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
    let mut started_checks = std::collections::HashSet::new();
    let mut confirm_id: Option<String> = None;
    while confirm_id.is_none() {
        let event = tokio::time::timeout(STEP_TIMEOUT, next_json(&mut client.messages))
            .await
            .expect("等待 confirm 命令超时");
        match event["type"].as_str().unwrap_or("") {
            "computer.safety.started" => {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(
                    started_checks.insert(id.clone()),
                    "重复 safety.started：{id}"
                );
            }
            "computer.safety.finished" => {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(
                    started_checks.remove(&id),
                    "safety.finished 无配对 started：{id}"
                );
            }
            "computer.commands"
                if event["updates"][0]["op"] == "ready"
                    && event["updates"][0]["command"]["type"] == "computer.confirm" =>
            {
                confirm_id = Some(
                    event["updates"][0]["command_id"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                );
            }
            "computer.commands"
                if event["updates"][0]["command"]["type"] == "computer.annotations.clear" =>
            {
                panic!("notice 不得发 annotations.clear：{event}");
            }
            _ => {}
        }
    }
    let confirm_id = confirm_id.unwrap();
    send_event(
        &client,
        json!({
            "type": "computer.command.results",
            "event_id": "evt-c2",
            "results": [{"command_id": confirm_id, "status": "failed", "timestamp": 1.0}]
        }),
    )
    .await;
    let expected = "Planner: Confirmation was not granted. Type a new goal to continue.";
    let mut saw_notice = false;
    while !saw_notice {
        let event = tokio::time::timeout(STEP_TIMEOUT, next_json(&mut client.messages))
            .await
            .expect("等待确认未通过 notice 超时");
        match event["type"].as_str().unwrap_or("") {
            "computer.safety.started" => {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(
                    started_checks.insert(id.clone()),
                    "重复 safety.started：{id}"
                );
            }
            "computer.safety.finished" => {
                let id = event["check_id"].as_str().unwrap_or("").to_string();
                assert!(
                    started_checks.remove(&id),
                    "safety.finished 无配对 started：{id}"
                );
            }
            "computer.commands"
                if event["updates"][0]["op"] == "ready"
                    && event["updates"][0]["command"]["type"] == "computer.ink"
                    && event["updates"][0]["command"]["text"] == expected =>
            {
                assert_eq!(event["updates"][0]["command"]["tool"], "text1");
                assert!(
                    event["updates"][0]["input_video_capture_ntp_ms"]
                        .as_i64()
                        .unwrap_or(0)
                        > 0,
                    "有帧流时 notice 应带 capture_ms>0：{event}"
                );
                saw_notice = true;
            }
            "computer.commands"
                if event["updates"][0]["command"]["type"] == "computer.annotations.clear" =>
            {
                panic!("notice 不得发 annotations.clear：{event}");
            }
            _ => {}
        }
    }
    frames.abort();
    close_session(&mut client).await;
    let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
    assert!(
        log_text
            .contains("planner_notice: Confirmation was not granted. Type a new goal to continue."),
        "确认未通过应记 planner_notice；log={log_text}"
    );
    assert!(
        !log_text.contains("planner_notice_skipped capture_ms=0"),
        "有帧流时 notice 不得被跳过；log={log_text}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_confirm_cancel_notices_on_screen() {
    for with_target in [false, true] {
        let tag = if with_target {
            "cancel-target"
        } else {
            "cancel-plain"
        };
        let (_dir, _cfg, fake, mut planner, mut client, _track, frames) = planner_session(
            tag,
            "step",
            &[
                r#"{"say":"","actions":[{"type":"computer.confirm","at":[100,100],"ms":1000,"action":"click"}]}"#,
                r#"{"say":"","actions":[]}"#,
            ],
        )
        .await;
        send_text(&mut client, "evt-x1", "do it").await;
        let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
        reply(
            request,
            planner_response("set_directive", "m", "Click Blue"),
        );
        wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
        let mut confirm_id = String::new();
        while confirm_id.is_empty() {
            let event = tokio::time::timeout(STEP_TIMEOUT, next_json(&mut client.messages))
                .await
                .expect("等待 confirm 命令超时");
            if event["type"] == "computer.commands"
                && event["updates"][0]["op"] == "ready"
                && event["updates"][0]["command"]["type"] == "computer.confirm"
            {
                confirm_id = event["updates"][0]["command_id"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
            }
        }
        let mut cancel = json!({"type":"computer.confirm.cancel","event_id":"evt-x2"});
        if with_target {
            cancel["target_command_id"] = json!(confirm_id);
        }
        send_event(&client, cancel).await;
        let expected = "Planner: Confirmation was not granted. Type a new goal to continue.";
        let notice = wait_event(&mut client.messages, |e| {
            e["type"] == "computer.commands"
                && e["updates"][0]["op"] == "ready"
                && e["updates"][0]["command"]["type"] == "computer.ink"
                && e["updates"][0]["command"]["text"] == expected
        })
        .await;
        assert_eq!(notice["updates"][0]["command"]["tool"], "text1");
        frames.abort();
        close_session(&mut client).await;
    }
}
