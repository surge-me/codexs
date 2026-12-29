//! Planner 调度照 freefall 原样：新输入经 `submit_text` → `revise` → `changed` 取消在途 review 并以最新 task 立即重评。

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::skydive::executor::e2e_support::{
    FakePlanner, PlannerRequest, next_planner_request, planner_response, spawn_fake_planner,
};

#[derive(Default)]
struct Host {
    events: StdMutex<Vec<Value>>,
    notices: StdMutex<Vec<String>>,
    traces: StdMutex<Vec<(String, Value)>>,
}

impl PlannerHost for Host {
    fn send_text(&self, _text: &str) {}
    fn send_event(&self, event: &Value) {
        self.events.lock().unwrap().push(event.clone());
    }
    fn notice(&self, message: &str) {
        self.notices.lock().unwrap().push(message.into());
    }
    fn fresh_epoch(&self) -> Option<u64> {
        Some(0)
    }
    fn elapsed_secs(&self) -> u64 {
        7
    }
    fn session_context(&self) -> String {
        "Do not submit".into()
    }
    fn trace(&self, direction: &str, event: &Value) {
        self.traces
            .lock()
            .unwrap()
            .push((direction.into(), event.clone()));
    }
}

impl Host {
    fn reviews(&self) -> Vec<Value> {
        self.traces
            .lock()
            .unwrap()
            .iter()
            .filter(|(d, e)| d == "planner" && e["type"] == "planner.review")
            .map(|(_, e)| e.clone())
            .collect()
    }
}

fn limited_cfg(model: &str) -> PlannerConfig {
    PlannerConfig {
        enabled: true,
        mode: "step".into(),
        tools: "limited".into(),
        model: model.into(),
        interval_seconds: 3600,
        ..PlannerConfig::default()
    }
}

async fn deliver_sample(p: &Planner) {
    loop {
        if p.sample(vec![1], 0) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

async fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    let wait = async {
        loop {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

fn context_of(request: &Value) -> Result<Value> {
    let input = request["input"].as_array().context("missing input")?;
    let content = input.last().context("missing input item")?["content"]
        .as_array()
        .context("missing content")?;
    let text = content[0]["text"]
        .as_str()
        .context("missing context text")?;
    serde_json::from_str(text).context("context is not JSON")
}

fn fn_source<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("源码应有 {signature}"));
    let open = start + src[start..].find('{').expect("函数应有函数体");
    let mut depth = 0usize;
    for (i, b) in src.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..=i];
                }
            }
            _ => {}
        }
    }
    panic!("{signature} 花括号未闭合");
}

#[tokio::test]
async fn new_input_cancels_inflight_review_then_reviews_latest() -> anyhow::Result<()> {
    let mut fake = spawn_fake_planner().await;
    let model = "planner-input-cancel";
    register_test_endpoint(model, &fake.endpoint);
    let p = Arc::new(Planner::new(limited_cfg(model), String::new(), Some("Sort".into())).unwrap());
    let host = Arc::new(Host::default());
    let run = tokio::spawn({
        let p = p.clone();
        let host = host.clone();
        async move {
            let _ = p.run(host).await;
        }
    });
    deliver_sample(&p).await;
    let first = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    let before = context_of(&first.body)?;
    assert_eq!(before["task"]["updates"], json!([]));
    // 在途 review 期间新输入（与语音转写同一 `submit_text` 路径）→ `changed` 取消在途。
    p.submit_text(host.as_ref(), "说中文");
    {
        let state = p.state.lock().unwrap();
        assert!(state.urgent, "新输入应置 urgent 以便立即重评");
        let task = state.task.as_ref().unwrap();
        assert_eq!(task.updates.back().unwrap(), "说中文");
    }
    // 被取消的首个假模型请求即使有回复，也不得产出 trace 或事件。
    let _ = first
        .reply
        .send(planner_response("set_directive", "m", "Click Blue"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(host.reviews().is_empty(), "新输入应取消在途 review");
    assert!(
        host.events.lock().unwrap().is_empty(),
        "被取消的 review 不得应用决策"
    );
    // 随即以最新 task（含新 update）立即重评（interval=3600s 下 `urgent` 生效）。
    deliver_sample(&p).await;
    let second = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    let ctx = context_of(&second.body)?;
    assert_eq!(ctx["task"]["updates"], json!(["说中文"]));
    assert_eq!(second.body["tools"][0]["name"], "set_directive");
    second
        .reply
        .send(planner_response("set_directive", "m", "Click Green"))
        .unwrap();
    wait_until("latest review applied", || !host.reviews().is_empty()).await;
    let reviews = host.reviews();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["applied"], true);
    let events = host.events.lock().unwrap().clone();
    assert_eq!(events[0]["text"], "[Planner] Directive: Click Green");
    run.abort();
    Ok(())
}

#[tokio::test]
async fn pause_command_still_cancels_inflight_review() -> anyhow::Result<()> {
    let mut fake = spawn_fake_planner().await;
    let model = "planner-input-pause";
    register_test_endpoint(model, &fake.endpoint);
    let p = Arc::new(Planner::new(limited_cfg(model), String::new(), Some("Sort".into())).unwrap());
    let host = Arc::new(Host::default());
    let run = tokio::spawn({
        let p = p.clone();
        let host = host.clone();
        async move {
            let _ = p.run(host).await;
        }
    });
    deliver_sample(&p).await;
    let first = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    p.submit_text(host.as_ref(), "/planner pause");
    assert!(p.state.lock().unwrap().paused);
    assert!(p.status().starts_with("Paused."));
    // 若 review 未被取消，这个回复会产出 trace 与 directive 事件。
    let _ = first
        .reply
        .send(planner_response("set_directive", "m", "Should not apply"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        host.reviews().is_empty(),
        "/planner pause 应取消在途 review"
    );
    assert!(
        host.events.lock().unwrap().is_empty(),
        "/planner pause 后不得应用被取消 review 的决策"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), fake.requests.recv())
            .await
            .is_err(),
        "暂停后不得立即发起新 review"
    );
    run.abort();
    Ok(())
}

#[tokio::test]
async fn idle_planner_wakes_on_new_input() -> anyhow::Result<()> {
    let mut fake = spawn_fake_planner().await;
    let model = "planner-input-idle";
    register_test_endpoint(model, &fake.endpoint);
    let p = Arc::new(Planner::new(limited_cfg(model), String::new(), None).unwrap());
    let host = Arc::new(Host::default());
    let run = tokio::spawn({
        let p = p.clone();
        let host = host.clone();
        async move {
            let _ = p.run(host).await;
        }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    p.submit_text(host.as_ref(), "click it");
    deliver_sample(&p).await;
    let request = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    let ctx = context_of(&request.body)?;
    assert_eq!(ctx["task"]["goal"], "click it");
    request
        .reply
        .send(planner_response("set_directive", "m", "Click Blue"))
        .unwrap();
    wait_until("idle review applied", || !host.reviews().is_empty()).await;
    assert_eq!(host.reviews()[0]["applied"], true);
    run.abort();
    Ok(())
}

fn inflight_cfg(model: &str) -> PlannerConfig {
    PlannerConfig {
        enabled: true,
        mode: "step".into(),
        tools: "limited".into(),
        model: model.into(),
        interval_seconds: 0,
        ..PlannerConfig::default()
    }
}

/// 建立 directive 并让下一轮 review 在 directive 就位时进入在途（interval=0）。
async fn inflight_with_directive(
    model: &str,
    directive: &str,
) -> (
    Arc<Planner>,
    Arc<Host>,
    FakePlanner,
    tokio::task::JoinHandle<()>,
    PlannerRequest,
) {
    let mut fake = spawn_fake_planner().await;
    register_test_endpoint(model, &fake.endpoint);
    let p =
        Arc::new(Planner::new(inflight_cfg(model), String::new(), Some("Sort".into())).unwrap());
    let host = Arc::new(Host::default());
    let run = tokio::spawn({
        let p = p.clone();
        let host = host.clone();
        async move {
            let _ = p.run(host).await;
        }
    });
    deliver_sample(&p).await;
    let first = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    first
        .reply
        .send(planner_response("set_directive", "m", directive))
        .unwrap();
    wait_until("first directive applied", || host.reviews().len() == 1).await;
    deliver_sample(&p).await;
    let second = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    (p, host, fake, run, second)
}

#[tokio::test]
async fn observe_and_command_reschedule_keep_inflight_review() -> anyhow::Result<()> {
    let model = "planner-input-reschedule";
    let (p, host, _fake, run, second) = inflight_with_directive(model, "Click Blue").await;
    let event_id = host.events.lock().unwrap()[0]["event_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(p.accepted(&event_id));
    assert!(p.observe("[To Planner] Blue is blocked", true));
    let id = p.directive_id().expect("accepted directive");
    assert!(p.command(Some(&id), "computer.click", true, Some("[To Planner] Done")));
    second
        .reply
        .send(planner_response("set_directive", "m", "Click Green"))
        .unwrap();
    wait_until("inflight review applied", || host.reviews().len() == 2).await;
    let reviews = host.reviews();
    assert_eq!(reviews[1]["tool"], "set_directive");
    assert_eq!(
        reviews[1]["applied"], true,
        "reschedule 不得取消在途 review"
    );
    assert!(
        host.events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "[Planner] Directive: Click Green")
    );
    run.abort();
    Ok(())
}

#[test]
fn planner_source_matches_freefall_scheduling() {
    let src = include_str!("planner.rs");
    let revise = fn_source(src, "fn revise(");
    assert!(revise.contains("state.urgent = true;"));
    assert!(revise.contains("self.changed.notify_one();"));
    assert!(!revise.contains("reschedule"));
    let run = fn_source(src, "pub async fn run(");
    assert!(!run.contains("reschedule"));
    assert!(!src.contains("revise_input"));
    assert!(!src.contains("input_revision"));
    assert!(!src.contains("stale_input"));
    assert!(!src.contains("reschedule.notified(), if !active"));
    let apply = fn_source(src, "fn apply(");
    assert!(apply.contains("late_report"));
    assert!(apply.contains("late_blocking_report"));
    let submit = fn_source(src, "pub fn submit_text(");
    assert!(submit.contains("self.revise(|s| s.task.get_or_insert_default().update(text))"));
    assert!(submit.contains("self.revise(|s| s.paused = true)"));
    assert!(submit.contains("self.revise(|s| s.paused = false)"));
    let observe = fn_source(src, "pub fn observe(");
    assert!(observe.contains("self.reschedule.notify_one();"));
    let command = fn_source(src, "pub fn command(");
    assert!(command.contains("self.reschedule.notify_one();"));
    let update = fn_source(src, "fn update_planner_review(");
    assert!(update.contains("self.reschedule.notify_one();"));
}

#[test]
fn voice_transcript_shares_submit_text_path() {
    let session = include_str!("session.rs");
    assert!(
        session.contains("planner.submit_text(voice_host.as_ref(), &text)"),
        "语音转写应走 planner.submit_text"
    );
    assert!(
        session.contains("planner.submit_text(host.as_ref(), &text)"),
        "文字输入应走 planner.submit_text"
    );
    assert!(
        !session.contains("planner.revise"),
        "会话侧不得绕过 submit_text 直接取消 review"
    );
}
