//! Planner 会话侧接线回归测试（B3 release 顺序、B4 confirm.cancel 守卫、B5 safety 语义、D16 诊断）。

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::skydive::executor::e2e_support::{
    next_planner_request, planner_response, spawn_fake_planner,
};

#[derive(Default)]
struct Host {
    events: StdMutex<Vec<Value>>,
    notices: StdMutex<Vec<String>>,
    calls: StdMutex<Vec<&'static str>>,
}

impl PlannerHost for Host {
    fn send_text(&self, _text: &str) {}
    fn send_event(&self, event: &Value) {
        self.calls.lock().unwrap().push("send_event");
        self.events.lock().unwrap().push(event.clone());
    }
    fn release(&self) {
        self.calls.lock().unwrap().push("release");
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
}

fn cfg_with(mode: &str, tools: &str, interval: u64) -> PlannerConfig {
    PlannerConfig {
        enabled: true,
        mode: mode.into(),
        tools: tools.into(),
        interval_seconds: interval,
        ..PlannerConfig::default()
    }
}

fn mk_planner(mode: &str, goal: Option<&str>) -> Arc<Planner> {
    let cfg = cfg_with(mode, "limited", 0);
    let goal = goal.map(str::to_owned);
    Arc::new(Planner::new(cfg, "Temporary constraint".into(), goal).unwrap())
}

fn item(name: &str, args: Value) -> String {
    let call = json!({
        "type":"function_call","name":name,
        "call_id":format!("c_{name}"),"arguments":args.to_string()
    });
    let msg = json!({"type":"response.output_item.done","item":call});
    format!("data: {msg}\r\n\r\ndata: {{\"type\":\"response.completed\"}}\n\n")
}

fn plan(orders: &str) -> String {
    item(
        "set_plan",
        json!({"memory":"m","text":orders,"queue":["A","B"]}),
    )
}

fn decode(stream: &str) -> Call {
    codex::decode(stream.as_bytes()).unwrap()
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

async fn run_review(p: Arc<Planner>, host: Arc<Host>) -> Result<()> {
    let mut last = None;
    let mut agent = None;
    p.review(host.as_ref(), &mut last, &mut agent).await
}

async fn deliver_sample(p: &Planner) {
    loop {
        if p.sample(vec![1], 0) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn review_releases_before_injecting_replacement_directive() -> anyhow::Result<()> {
    let mut fake = spawn_fake_planner().await;
    let model = "planner-wiring-release-order";
    register_test_endpoint(model, &fake.endpoint);
    let cfg = PlannerConfig {
        enabled: true,
        mode: "step".into(),
        tools: "limited".into(),
        model: model.into(),
        interval_seconds: 3600,
        ..Default::default()
    };
    let p = Arc::new(Planner::new(cfg, String::new(), Some("Sort".into())).unwrap());
    assert_eq!(p.model.endpoint.as_deref(), Some(fake.endpoint.as_str()));
    let host = Arc::new(Host::default());
    // 第一轮：无原 directive → 不 release，只发事件。
    let task = tokio::spawn(run_review(p.clone(), host.clone()));
    deliver_sample(&p).await;
    let request = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    request
        .reply
        .send(planner_response("set_directive", "m", "First"))
        .unwrap();
    task.await??;
    let first = host.events.lock().unwrap()[0].clone();
    assert_eq!(first["text"], "[Planner] Directive: First");
    assert!(p.accepted(first["event_id"].as_str().unwrap()));
    assert_eq!(*host.calls.lock().unwrap(), vec!["send_event"]);
    host.calls.lock().unwrap().clear();
    // 第二轮：替换已接受的 directive → 先 host.release() 再 send_event。
    let task = tokio::spawn(run_review(p.clone(), host.clone()));
    deliver_sample(&p).await;
    let request = next_planner_request(&mut fake, Duration::from_secs(5)).await;
    request
        .reply
        .send(planner_response("set_directive", "m", "Second"))
        .unwrap();
    task.await??;
    assert_eq!(*host.calls.lock().unwrap(), vec!["release", "send_event"]);
    assert_eq!(
        host.events.lock().unwrap().last().unwrap()["text"],
        "[Planner] Directive: Second"
    );
    Ok(())
}

#[test]
fn confirm_cancel_without_pending_confirm_keeps_task() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let ev = p.apply(decode(&plan("Read only")), 0, 0)?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    let control = crate::skydive::session::SessionControl::with_planner(Some(p.clone()));
    for raw in [
        r#"{"type":"computer.confirm.cancel"}"#,
        r#"{"type":"computer.confirm.cancel","command_id":"cmd-unknown"}"#,
    ] {
        crate::skydive::executor::handle_planner_other_event(
            &control,
            "computer.confirm.cancel",
            raw,
        );
        assert!(!p.confirming());
        assert!(
            p.state.lock().unwrap().task.is_some(),
            "无 pending confirm 的 cancel 不得清 task"
        );
        assert!(p.permits(Some(&id)));
    }
    // 有 pending confirm 且无 target：cancel 清 task。
    p.confirmation_started();
    assert!(p.confirming());
    crate::skydive::executor::handle_planner_other_event(
        &control,
        "computer.confirm.cancel",
        r#"{"type":"computer.confirm.cancel"}"#,
    );
    assert!(!p.confirming());
    assert!(p.state.lock().unwrap().task.is_none());
    Ok(())
}

fn confirm_result(
    control: &crate::skydive::session::SessionControl,
    host: &dyn PlannerHost,
    command_id: &str,
    status: &str,
) -> (Vec<crate::skydive::events::CommandResult>, bool) {
    use crate::skydive::agent::{CandidateGroups, collect_command_results};
    use crate::skydive::prompt::History;
    use std::collections::HashSet;
    let result = crate::skydive::events::CommandResult {
        command_id: command_id.to_string(),
        status: status.to_string(),
        code: None,
        timestamp: None,
        output: None,
    };
    let history = StdMutex::new(History::default());
    let display_only = StdMutex::new(HashSet::new());
    let candidates = StdMutex::new(CandidateGroups::default());
    collect_command_results(
        None,
        control,
        Some(host),
        &history,
        &display_only,
        &candidates,
        &[result],
    )
}

#[test]
fn confirm_not_granted_notices_and_clears_task() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let ev = p.apply(decode(&plan("Read only")), 0, 0)?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    let control = crate::skydive::session::SessionControl::with_planner(Some(p.clone()));
    p.confirmation_started();
    control.register_command("cmd-c", "computer.confirm", None);
    let host = Host::default();
    let (kept, wakes) = confirm_result(&control, &host, "cmd-c", "failed");
    assert_eq!(kept.len(), 1);
    assert!(wakes);
    assert_eq!(
        *host.notices.lock().unwrap(),
        vec![crate::skydive::executor::CONFIRM_NOT_GRANTED.to_string()]
    );
    assert!(!p.confirming());
    assert!(p.state.lock().unwrap().task.is_none());
    assert!(control.take_command_meta("cmd-c").is_none());
    Ok(())
}

#[test]
fn confirm_cancel_with_target_and_without_target_notice() -> Result<()> {
    let cases: [(&str, Option<&str>); 2] = [
        (
            r#"{"type":"computer.confirm.cancel","target_command_id":"cmd-c"}"#,
            Some("cmd-c"),
        ),
        (r#"{"type":"computer.confirm.cancel"}"#, None),
    ];
    for (raw, command) in cases {
        let p = mk_planner("continuous", Some("Sort"));
        let ev = p.apply(decode(&plan("Read only")), 0, 0)?.event.unwrap();
        let id = ev["event_id"].as_str().unwrap().to_string();
        assert!(p.accepted(&id));
        let control = crate::skydive::session::SessionControl::with_planner(Some(p.clone()));
        p.confirmation_started();
        if let Some(command_id) = command {
            control.register_command(command_id, "computer.confirm", None);
        }
        let host = Host::default();
        crate::skydive::executor::handle_planner_event(
            &control,
            Some(&host as &dyn PlannerHost),
            "computer.confirm.cancel",
            raw,
        );
        assert!(!p.confirming(), "raw={raw}");
        assert!(p.state.lock().unwrap().task.is_none(), "raw={raw}");
        assert_eq!(
            *host.notices.lock().unwrap(),
            vec![crate::skydive::executor::CONFIRM_NOT_GRANTED.to_string()],
            "raw={raw}"
        );
        if let Some(command_id) = command {
            assert!(control.take_command_meta(command_id).is_none());
        }
    }
    Ok(())
}

#[test]
fn old_confirm_result_and_old_target_cancel_keep_new_task() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let ev = p.apply(decode(&plan("First")), 0, 0)?.event.unwrap();
    let first_id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&first_id));
    p.confirmation_started();
    let host = Host::default();
    p.submit_text(&host, "New goal");
    let ev = p.apply(decode(&plan("Second")), 0, 0)?.event.unwrap();
    let second_id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&second_id));
    assert!(!p.confirming());
    host.notices.lock().unwrap().clear();
    let control = crate::skydive::session::SessionControl::with_planner(Some(p.clone()));
    // 旧 confirm 结果（过期世代走 drop_command）：不得清新 task。
    control.register_command_gen("cmd-old", 0);
    control.register_command("cmd-old", "computer.confirm", None);
    control.bump_generation();
    let (kept, wakes) = confirm_result(&control, &host, "cmd-old", "failed");
    assert!(kept.is_empty() && !wakes);
    assert!(p.permits(Some(&second_id)), "旧 confirm 结果不得清新 task");
    assert!(
        host.notices.lock().unwrap().is_empty(),
        "无 pending confirm 不发提示"
    );
    // 带旧 target 的 cancel：同样不得清新 task。
    control.register_command("cmd-old2", "computer.confirm", None);
    crate::skydive::executor::handle_planner_event(
        &control,
        Some(&host as &dyn PlannerHost),
        "computer.confirm.cancel",
        r#"{"type":"computer.confirm.cancel","target_command_id":"cmd-old2"}"#,
    );
    assert!(
        p.permits(Some(&second_id)),
        "旧 target cancel 不得清新 task"
    );
    assert!(p.state.lock().unwrap().task.is_some());
    assert!(host.notices.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn safety_finished_keeps_task_unless_blocked() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let ev = p.apply(decode(&plan("Read only")), 0, 0)?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    p.safety_started();
    p.safety_finished(false);
    assert!(
        p.state.lock().unwrap().task.is_some(),
        "unavailable/cancelled 不清 task"
    );
    assert!(p.permits(Some(&id)));
    p.safety_started();
    p.safety_finished(true);
    assert!(p.state.lock().unwrap().task.is_none(), "blocked 清 task");
    Ok(())
}

#[test]
fn safety_blocked_clears_pending_confirm_and_allows_new_goal() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let ev = p.apply(decode(&plan("Read only")), 0, 0)?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    p.confirmation_started();
    assert!(p.confirming());
    assert!(!p.state.lock().unwrap().active());
    p.safety_started();
    p.safety_finished(true);
    assert!(!p.confirming(), "blocked 应清 confirming");
    assert!(p.state.lock().unwrap().task.is_none(), "blocked 清 task");
    let host = Host::default();
    p.submit_text(&host, "New goal");
    assert!(p.state.lock().unwrap().active(), "新目标应可 review");
    Ok(())
}

#[test]
fn review_release_and_decision_error_wiring() {
    let src = include_str!("planner.rs");
    let review = fn_source(src, "async fn review(");
    let release_at = review
        .find("host.release()")
        .expect("review 应先调用 host.release()");
    let event_at = review
        .find("host.send_event(&event)")
        .expect("review 应发送事件");
    assert!(release_at < event_at, "release 必须先于文本注入");
    assert!(
        !review.contains("self.release.notify_one()"),
        "review 不得再走异步 release 通知"
    );
    assert!(
        src.contains("Review failed ({error:#})"),
        "Review failed 应附错误链"
    );
    assert!(include_str!("planner.rs").contains("impl Outcome"));
}

// ---- 以下自 `planner/codex/agent.rs` 内联测试迁入（306 轮，守 agent.rs ≤800 行）----

use super::codex::agent::{decision, decision_schema};
use super::codex::effective_planner_model_with;

#[derive(Default)]
struct TraceLog {
    events: StdMutex<Vec<(String, Value)>>,
}

impl Trace for TraceLog {
    fn record(&self, dir: &str, event: &Value) {
        let entry = (dir.into(), event.clone());
        self.events.lock().unwrap().push(entry);
    }
}

fn cfg(mode: &str, tools: &str) -> PlannerConfig {
    PlannerConfig {
        enabled: true,
        mode: mode.into(),
        tools: tools.into(),
        ..PlannerConfig::default()
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "codexs-planner-{name}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn agent_fake_app_server_protocol_and_decision_review() -> anyhow::Result<()> {
    let dir = temp_dir("agent");
    let log_path = dir.join("requests.jsonl");
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_LOG", &log_path);
    let mut agent_cfg = cfg("step", "full");
    agent_cfg.model = "pm".into();
    let trace = TraceLog::default();
    let start = Agent::start_with_command(cmd, true, &agent_cfg, "Test");
    let mut agent = tokio::time::timeout(Duration::from_secs(10), start).await??;
    let first = agent.turn(&agent_cfg, json!([]), None, &trace).await?;
    assert_eq!(first, "first answer");
    let schema = Some(decision_schema(&[Tool::SetPlan]));
    assert!(
        agent
            .turn(&agent_cfg, json!([]), schema, &trace)
            .await
            .is_err()
    );
    drop(agent);
    let requests: Vec<Value> = std::fs::read_to_string(&log_path)?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(requests[2]["params"]["model"], "pm");
    assert_eq!(requests[2]["params"]["sandbox"], "danger-full-access");
    assert_eq!(requests[2]["params"]["config"]["web_search"], "live");
    assert_eq!(requests[2]["params"]["ephemeral"], true);
    assert_eq!(requests[3]["params"]["threadId"], "game");
    assert_eq!(requests[4]["params"]["threadId"], "game");
    let enum_values = &requests[4]["params"]["outputSchema"]["properties"]["tool"]["enum"];
    assert_eq!(enum_values, &json!(["set_plan"]));
    let events = trace.events.lock().unwrap().clone();
    assert!(events.iter().any(|(_, e)| e["kind"] == "webSearch"));
    assert!(events.iter().any(|(_, e)| e["kind"] == "commandExecution"));
    assert!(!format!("{events:?}").contains("private"));

    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_MODE", "decision");
    let review_cfg = cfg("continuous", "full");
    let start = Agent::start_with_command(cmd, true, &review_cfg, "Test");
    let mut slot = Some(tokio::time::timeout(Duration::from_secs(10), start).await??);
    let context = json!({"task":{"directive":null}});
    let decoded = Agent::review(&mut slot, &review_cfg, &context, &[1], &trace).await?;
    assert_eq!(decoded.tool, Tool::SetPlan);
    assert_eq!(decoded.text, "I");
    assert_eq!(decoded.queue, ["A"]);
    Ok(())
}

#[tokio::test]
async fn thread_start_sends_injected_effective_model() -> anyhow::Result<()> {
    let dir = temp_dir("agent-model-injected");
    let log_path = dir.join("requests.jsonl");
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_LOG", &log_path);
    let full = cfg("step", "full");
    let model = effective_planner_model_with(&full, "tmp-model");
    let start = Agent::start_with_command_model(cmd, true, &full, "Test", &model);
    let _agent = tokio::time::timeout(Duration::from_secs(10), start).await??;
    let requests: Vec<Value> = std::fs::read_to_string(&log_path)?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(requests[2]["params"]["model"], "tmp-model");
    Ok(())
}

#[tokio::test]
async fn thread_start_omits_model_when_effective_model_empty() -> anyhow::Result<()> {
    let dir = temp_dir("agent-model");
    let log_path = dir.join("requests.jsonl");
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_LOG", &log_path);
    let agent_cfg = cfg("step", "full");
    let start = Agent::start_with_command_model(cmd, true, &agent_cfg, "Test", "");
    let _agent = tokio::time::timeout(Duration::from_secs(10), start).await??;
    let requests: Vec<Value> = std::fs::read_to_string(&log_path)?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        requests[2]["params"].get("model").is_none(),
        "空模型应省略 model 字段：{}",
        requests[2]["params"]
    );
    Ok(())
}

#[tokio::test]
async fn decision_failure_records_trace_with_raw_and_serde_reason() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_MODE", "bad-decision");
    let review_cfg = cfg("continuous", "full");
    let start = Agent::start_with_command(cmd, true, &review_cfg, "Test");
    let mut slot = Some(tokio::time::timeout(Duration::from_secs(10), start).await??);
    let trace = TraceLog::default();
    let context = json!({"task":{"directive":null}});
    let error = match Agent::review(&mut slot, &review_cfg, &context, &[1], &trace).await {
        Ok(_) => panic!("非法决策应返回错误"),
        Err(error) => error,
    };
    let rendered = format!("{error:#}");
    assert!(
        rendered.contains("Invalid planner decision"),
        "rendered={rendered}"
    );
    assert!(rendered.contains("missing field"), "rendered={rendered}");
    let events = trace.events.lock().unwrap().clone();
    let (_, event) = events
        .iter()
        .find(|(dir, e)| dir == "planner" && e["type"] == "planner.decision_failed")
        .expect("trace 应含 planner.decision_failed");
    assert_eq!(event["error"], rendered);
    assert_eq!(
        event["raw"],
        json!({"tool":"set_plan","memory":"repair"}).to_string(),
        "raw 应为修复轮最终输出（与首轮不同）"
    );
    assert_ne!(event["raw"], json!({"tool":"set_plan"}).to_string());
    Ok(())
}

#[tokio::test]
async fn repair_turn_failure_records_first_raw_and_retry_error() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_MODE", "bad-then-fail");
    let review_cfg = cfg("continuous", "full");
    let start = Agent::start_with_command(cmd, true, &review_cfg, "Test");
    let mut slot = Some(tokio::time::timeout(Duration::from_secs(10), start).await??);
    let trace = TraceLog::default();
    let context = json!({"task":{"directive":null}});
    let error = match Agent::review(&mut slot, &review_cfg, &context, &[1], &trace).await {
        Ok(_) => panic!("修复轮失败应返回错误"),
        Err(error) => error,
    };
    let rendered = format!("{error:#}");
    assert!(
        rendered.contains("Invalid planner decision; retry failed:"),
        "rendered={rendered}"
    );
    assert!(
        rendered.contains("Codex turn failed"),
        "rendered={rendered}"
    );
    let events = trace.events.lock().unwrap().clone();
    let (_, event) = events
        .iter()
        .find(|(dir, e)| dir == "planner" && e["type"] == "planner.decision_failed")
        .expect("trace 应含 planner.decision_failed");
    assert_eq!(event["error"], rendered);
    assert_eq!(
        event["raw"],
        json!({"tool":"set_plan"}).to_string(),
        "修复轮 turn 失败时 raw 记首轮输出"
    );
    Ok(())
}

#[tokio::test]
async fn review_repairs_invalid_decision_once_in_same_thread() -> anyhow::Result<()> {
    let dir = temp_dir("agent-repair");
    let log_path = dir.join("requests.jsonl");
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_LOG", &log_path)
        .env("CODEXS_FAKE_APP_SERVER_MODE", "repair-decision");
    let review_cfg = cfg("continuous", "full");
    let start = Agent::start_with_command(cmd, true, &review_cfg, "Test");
    let mut slot = Some(tokio::time::timeout(Duration::from_secs(10), start).await??);
    let trace = TraceLog::default();
    let context = json!({"task":{"directive":null}});
    let decoded = Agent::review(&mut slot, &review_cfg, &context, &[1], &trace).await?;
    assert_eq!(decoded.tool, Tool::SetPlan);
    assert_eq!(decoded.text, "I");
    let requests: Vec<Value> = std::fs::read_to_string(&log_path)?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let turns: Vec<&Value> = requests
        .iter()
        .filter(|r| r["method"] == "turn/start")
        .collect();
    assert_eq!(turns.len(), 2, "非法决策后应只重试 1 次");
    assert_eq!(turns[0]["params"]["threadId"], "game");
    assert_eq!(turns[1]["params"]["threadId"], "game");
    assert_eq!(
        turns[1]["params"]["input"][0]["text"],
        "Your previous reply was not a valid decision JSON. Reply with only the JSON object matching the schema."
    );
    assert_eq!(
        turns[1]["params"]["outputSchema"],
        turns[0]["params"]["outputSchema"]
    );
    assert!(
        trace
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|(_, e)| e["type"] != "planner.decision_failed")
    );
    Ok(())
}

#[tokio::test]
async fn review_extracts_fenced_decision_without_retry() -> anyhow::Result<()> {
    let dir = temp_dir("agent-fenced");
    let log_path = dir.join("requests.jsonl");
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["fake_app_server_entry", "--nocapture", "--test-threads=1"])
        .env("CODEXS_FAKE_APP_SERVER", "1")
        .env("CODEXS_FAKE_APP_SERVER_LOG", &log_path)
        .env("CODEXS_FAKE_APP_SERVER_MODE", "fenced-decision");
    let review_cfg = cfg("continuous", "full");
    let start = Agent::start_with_command(cmd, true, &review_cfg, "Test");
    let mut slot = Some(tokio::time::timeout(Duration::from_secs(10), start).await??);
    let trace = TraceLog::default();
    let context = json!({"task":{"directive":null}});
    let decoded = Agent::review(&mut slot, &review_cfg, &context, &[1], &trace).await?;
    assert_eq!(decoded.tool, Tool::SetPlan);
    let requests: Vec<Value> = std::fs::read_to_string(&log_path)?
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let turns = requests
        .iter()
        .filter(|r| r["method"] == "turn/start")
        .count();
    assert_eq!(turns, 1, "围栏/说明文字包裹的 JSON 应直接提取，不重试");
    Ok(())
}

#[test]
fn decision_extracts_fenced_or_wrapped_json_and_rejects_bad_payloads() -> anyhow::Result<()> {
    let tools = [Tool::SetPlan, Tool::WaitForUpdate];
    let answer = json!({
        "tool":"set_plan","memory":"keep } and { braces","text":"Inspect","queue":["A"]
    });
    let raw = answer.to_string();
    let fenced = format!("Sure.\n```json\n{raw}\n```\nDone.");
    let decoded = decision(&fenced, &tools)?;
    assert_eq!(decoded.tool, Tool::SetPlan);
    assert_eq!(decoded.queue, ["A"]);
    assert_eq!(decoded.memory, "keep } and { braces");
    // 单行围栏 ```json {...}``` 也能提取（不再按行删除）。
    let single_line = format!("```json {raw}```");
    let decoded = decision(&single_line, &tools)?;
    assert_eq!(decoded.memory, "keep } and { braces");
    // 字符串内含反引号（含 ``` 行）不得被围栏剥离破坏。
    let with_ticks = json!({
        "tool":"set_plan","memory":"contains ``` inside","text":"Inspect","queue":["A"]
    })
    .to_string();
    assert_eq!(decision(&with_ticks, &tools)?.memory, "contains ``` inside");
    let fenced_ticks = format!("```json\n{with_ticks}\n```");
    assert_eq!(
        decision(&fenced_ticks, &tools)?.memory,
        "contains ``` inside"
    );
    let prose = "听得到。我会先以安全研究任务处理。";
    let error = decision(prose, &tools).err().expect("纯文本应报错");
    let rendered = format!("{error:#}");
    assert!(rendered.contains("Invalid planner decision"), "{rendered}");
    let unknown = r#"prefix {"tool":"set_plan","memory":"R","text":"Inspect","queue":["A"],"extra":1} suffix"#;
    assert!(
        decision(unknown, &tools).is_err(),
        "提取后仍走 deny_unknown_fields"
    );
    let first_invalid = format!("{{not json}} then {raw} tail");
    let error = decision(&first_invalid, &tools)
        .err()
        .expect("取首个配对平衡子串");
    assert!(format!("{error:#}").contains("Invalid planner decision"));
    Ok(())
}

// ---- 以下自 `session_tests.rs` 迁入（308 轮，守 session_tests ≤800 行）----

#[test]
fn planner_host_helpers_cover_reply_and_context() {
    use crate::skydive::executor::{reply_text, session_context_text};
    assert_eq!(
        reply_text(&serde_json::json!({
            "type": "computer.ink", "tool": "text1", "text": "[To Planner] done"
        })),
        Some("[To Planner] done")
    );
    assert_eq!(
        reply_text(&serde_json::json!({
            "type": "computer.ink", "tool": "text1", "text": "@label Total"
        })),
        None
    );
    assert_eq!(
        reply_text(&serde_json::json!({"type": "computer.click", "button": "left"})),
        None
    );
    assert_eq!(
        session_context_text((1024, 576), Some((1504, 846))),
        "Screen 1024×576, inspect 1504×846."
    );
    assert_eq!(session_context_text((1024, 576), None), "Screen 1024×576.");
}

#[test]
fn command_meta_captures_kind_reply_and_directive_id() {
    let cfg = PlannerConfig {
        enabled: true,
        ..Default::default()
    };
    let planner = Arc::new(Planner::new(cfg, String::new(), None).unwrap());
    let control = crate::skydive::session::SessionControl::with_planner(Some(planner));
    control.register_command("cmd-1", "computer.ink", Some("[To Planner] x"));
    let meta = control.take_command_meta("cmd-1").expect("应有命令元数据");
    assert_eq!(meta.kind, "computer.ink");
    assert_eq!(meta.reply.as_deref(), Some("[To Planner] x"));
    assert!(
        meta.directive.is_none(),
        "无已接受 directive 时 directive_id 为空"
    );
    assert!(control.take_command_meta("cmd-1").is_none());
    // 无 planner 时不登记（collect_command_results 对 None 直接跳过）。
    let plain = crate::skydive::session::SessionControl::default();
    plain.register_command("cmd-2", "computer.click", None);
    assert!(plain.take_command_meta("cmd-2").is_none());
}
