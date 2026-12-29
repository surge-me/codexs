use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::*;
use crate::skydive::planner::codex::agent::{decision, decision_schema};

#[derive(Default)]
struct Host {
    texts: StdMutex<Vec<String>>,
    events: StdMutex<Vec<Value>>,
    notices: StdMutex<Vec<String>>,
    logs: StdMutex<Vec<String>>,
    traces: StdMutex<Vec<(String, Value)>>,
    changes: StdMutex<Vec<ReviewChange>>,
    epoch: AtomicU64,
}

impl PlannerHost for Host {
    fn send_text(&self, text: &str) {
        self.texts.lock().unwrap().push(text.into());
    }
    fn send_event(&self, event: &Value) {
        self.send_text(event["text"].as_str().unwrap_or(""));
        self.events.lock().unwrap().push(event.clone());
    }
    fn notice(&self, msg: &str) {
        self.notices.lock().unwrap().push(msg.into());
    }
    fn fresh_epoch(&self) -> Option<u64> {
        Some(self.epoch.load(Ordering::SeqCst))
    }
    fn elapsed_secs(&self) -> u64 {
        7
    }
    fn session_context(&self) -> String {
        "Do not submit".into()
    }
    fn log(&self, msg: &str) {
        self.logs.lock().unwrap().push(msg.into());
    }
    fn trace(&self, dir: &str, event: &Value) {
        let entry = (dir.into(), event.clone());
        self.traces.lock().unwrap().push(entry);
    }
    fn review_changed(&self, change: ReviewChange) {
        self.changes.lock().unwrap().push(change);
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

fn resp(name: &str, memory: &str, text: &str) -> String {
    let mut args = json!({"memory":memory});
    if name != "wait_for_update" || !text.is_empty() {
        args["text"] = json!(text);
    }
    item(name, args)
}

fn plan(orders: &str) -> String {
    item(
        "set_plan",
        json!({"memory":"m","text":orders,"queue":["A","B"]}),
    )
}

fn queue(items: &[&str]) -> String {
    item("update_queue", json!({"memory":"m","queue":items}))
}

fn decode(stream: &str) -> Call {
    codex::decode(stream.as_bytes()).unwrap()
}

fn apply(p: &Planner, stream: &str) -> Result<Outcome> {
    p.apply(decode(stream), 0, 0)
}

async fn deliver(p: &Planner, jpeg: Vec<u8>, epoch: u64) {
    let wait = async {
        loop {
            if p.sample(jpeg.clone(), epoch) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), wait)
        .await
        .expect("planner did not request a frame");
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

#[test]
fn decode_sse_streams_and_validation() -> Result<()> {
    let full = queue(&["é".repeat(240).as_str(); 6]);
    assert_eq!(codex::decode(full.as_bytes())?.queue.len(), 6);
    let failed = r#""response.completed","response":{"status":"failed"}"#;
    for bad in [
        queue(&[]),
        queue(&["a"; 7]),
        queue(&["a", &"b".repeat(241)]),
        queue(&["R", "First\nSecond"]),
        resp("set_plan", "m", "R"),
        item(
            "update_queue",
            json!({"memory":"","text":"x","queue":["R"]}),
        ),
        item(
            "message_skydive",
            json!({"memory":"","text":"Hi","queue":["R"]}),
        ),
        resp("set_directive", "", "   "),
        resp("set_directive", "", "A\nB"),
        resp("message_skydive", "", "@ff t"),
        resp("set_directive", "", &"a".repeat(481)),
        resp("wait_for_update", "", "Advice"),
        resp("finish_task", &"a".repeat(1601), "Done"),
        resp("click", "", "Direct"),
        "not sse".to_string(),
    ] {
        assert!(codex::decode(bad.as_bytes()).is_err(), "{bad}");
    }
    let ok = resp("set_directive", "m", "Check");
    let (partial, end) = ok.split_once("\r\n\r\n").unwrap();
    assert_eq!(codex::decode(ok.as_bytes())?.tool, Tool::SetDirective);
    for bad in [
        partial.to_string(),
        end.to_string(),
        format!("{partial}\n\n{ok}"),
        ok.replace("function_call", "message"),
        ok.replace(
            r#""function_call""#,
            r#""function_call","status":"incomplete""#,
        ),
        ok.replace(r#""response.completed""#, failed),
        ok.replace("c_set_directive", ""),
        ok.replace("response.completed", "response.incomplete"),
    ] {
        assert!(codex::decode(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(codex::valid_line("ok", 2));
    assert!(!codex::valid_line("", 5));
    assert!(!codex::valid_line("a\nb", 5));
    assert!(!codex::valid_line("a\u{2028}b", 5));
    assert!(!codex::valid_line("@ff x", 10));
    assert!(!codex::valid_line("abc", 2));
    let args = codex::Arguments {
        memory: "m".into(),
        text: "t".into(),
        queue: None,
    };
    assert!(Call::validated(Tool::SetDirective, args, vec![]).is_ok());
    let bad_args = codex::Arguments {
        memory: "m".into(),
        text: "t".into(),
        queue: Some(vec![]),
    };
    assert!(Call::validated(Tool::SetDirective, bad_args, vec![]).is_err());
    Ok(())
}

#[test]
fn decode_preamble_reasoning_and_exchange() -> Result<()> {
    let preamble = json!({"type":"response.output_item.done","item":{
        "type":"message","role":"assistant","phase":"commentary",
        "content":[{"type":"output_text","text":"I'll check."}]
    }});
    let reasoning = json!({"type":"response.output_item.done","item":{
        "type":"reasoning","summary":[{"type":"summary_text","text":"x"}],
        "encrypted_content":"opaque"
    }});
    let ok = resp("set_directive", "m", "Read row");
    let stream = format!("data: {preamble}\n\ndata: {reasoning}\n\n{ok}");
    let decoded = codex::decode(stream.as_bytes())?;
    assert_eq!(decoded.text, "Read row");
    let exchange = decoded.into_exchange("Sent");
    assert_eq!(exchange.len(), 3);
    let opaque = json!({"type":"reasoning","summary":[],"encrypted_content":"opaque"});
    assert_eq!(exchange[0], opaque);
    assert_eq!(exchange[1]["type"], "function_call");
    assert_eq!(exchange[2]["call_id"], exchange[1]["call_id"]);
    assert_eq!(exchange[2]["output"], "Sent");
    let final_stream = stream.replace("commentary", "final_answer");
    assert!(codex::decode(final_stream.as_bytes()).is_err());
    let refusal = stream.replace("output_text", "refusal");
    assert!(codex::decode(refusal.as_bytes()).is_err());
    Ok(())
}

#[test]
fn available_tools_instructions_and_request() {
    let step = cfg_with("step", "limited", 15);
    let mut full = cfg_with("continuous", "full", 15);
    let none = json!({"task":{"directive":null}});
    let unaccepted = json!({"task":{"directive":{"accepted":false}}});
    let accepted = json!({"task":{"directive":{"accepted":true}}});
    let (ask, finish) = (Tool::AskUser, Tool::FinishTask);
    let (msg, wait, update) = (Tool::MessageSkydive, Tool::WaitForUpdate, Tool::UpdateQueue);
    assert_eq!(
        codex::available_tools(&step, &none),
        [Tool::SetDirective, ask, finish]
    );
    let step_open = [Tool::SetDirective, ask, finish, msg, wait];
    assert_eq!(codex::available_tools(&step, &unaccepted), step_open);
    let cont_open = [Tool::SetPlan, ask, finish, msg, wait];
    assert_eq!(codex::available_tools(&full, &unaccepted), cont_open);
    let cont_accepted = [Tool::SetPlan, ask, finish, update, msg, wait];
    assert_eq!(codex::available_tools(&full, &accepted), cont_accepted);
    let text = codex::instructions(&step);
    assert!(text.contains("Start by setting a concrete"));
    full.instructions = "High priority first".into();
    full.service_tier = "fast".into();
    full.reasoning_effort = "high".into();
    let text = codex::instructions(&full);
    assert!(text.contains("Start with set_plan"));
    assert!(text.contains("live session"));
    let req = codex::request(&full, &accepted, vec![], &[1, 2, 3]);
    assert_eq!(req["store"], false);
    assert_eq!(req["stream"], true);
    assert_eq!(req["tool_choice"], "required");
    assert_eq!(req["parallel_tool_calls"], false);
    assert_eq!(req["reasoning"]["effort"], "high");
    assert_eq!(req["service_tier"], "priority");
    assert_eq!(req["tools"].as_array().unwrap().len(), 6);
    let content = &req["input"][0]["content"];
    assert_eq!(content[1]["image_url"], "data:image/jpeg;base64,AQID");
    let ctx: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ctx, accepted);
    let schema = Tool::SetPlan.schema();
    assert_eq!(
        schema["parameters"]["required"],
        json!(["memory", "text", "queue"])
    );
    assert!(Tool::SetDirective.schema()["parameters"]["properties"]["queue"].is_null());
    assert_eq!(
        Tool::WaitForUpdate.schema()["parameters"]["required"],
        json!(["memory"])
    );
    let mut no_tier = cfg_with("step", "limited", 15);
    no_tier.service_tier = "default".into();
    let bare = codex::request(&no_tier, &none, vec![], &[]);
    assert!(bare.get("service_tier").is_none());
}

#[test]
fn decision_schema_and_local_decision_validation() -> Result<()> {
    let tools = [Tool::SetPlan, Tool::WaitForUpdate];
    let schema = decision_schema(&tools);
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["required"],
        json!(["tool", "memory", "text", "queue"])
    );
    let names = json!(["set_plan", "wait_for_update"]);
    assert_eq!(schema["properties"]["tool"]["enum"], names);
    let desc = schema["properties"]["tool"]["description"]
        .as_str()
        .unwrap();
    assert!(desc.contains("set_plan: Start or interrupt work"));
    assert!(desc.contains("wait_for_update: Keep the current directive"));
    let answer = json!({"tool":"set_plan","text":"Inspect","memory":"R","queue":["A"]});
    let decoded = decision(&answer.to_string(), &tools)?;
    assert_eq!(decoded.queue, ["A"]);
    for (key, invalid) in [
        ("queue", json!([])),
        ("queue", json!(["@ff action"])),
        ("text", json!("Two\nlines")),
        ("tool", json!("update_queue")),
        ("extra", json!("unexpected")),
    ] {
        let mut bad = answer.clone();
        bad[key] = invalid;
        assert!(decision(&bad.to_string(), &tools).is_err());
    }
    let wait = json!({"tool":"wait_for_update","memory":"m","text":"","queue":[]});
    assert_eq!(
        decision(&wait.to_string(), &tools)?.tool,
        Tool::WaitForUpdate
    );
    Ok(())
}

#[test]
fn review_at_handles_urgent_reports_quiet_and_modes() {
    let last = Instant::now() - Duration::from_secs(10);
    let mut state = State {
        config: cfg_with("continuous", "limited", 60),
        task: Some(Task::default()),
        ..Default::default()
    };
    let scheduled = last + Duration::from_secs(60);
    assert_eq!(state.review_at(last), scheduled);
    let progress = &mut state.task.as_mut().unwrap().progress;
    progress.quiet_for(Duration::from_secs(4));
    let quiet = progress.quiet_from().unwrap();
    assert_eq!(state.review_at(last), quiet + Duration::from_secs(2));
    let seen = Instant::now();
    assert_eq!(state.review_at(seen), seen + Duration::from_secs(60));
    let recent = Instant::now() - Duration::from_millis(4500);
    assert_eq!(state.review_at(recent), recent + Duration::from_secs(5));
    state.config.review_on_report = false;
    assert_eq!(state.review_at(last), scheduled);
    state.config.review_on_report = true;
    state.config.mode = "step".into();
    assert_eq!(state.review_at(last), scheduled);
    let mut urgent = State {
        config: cfg_with("step", "limited", 60),
        task: Some(Task::default()),
        ..Default::default()
    };
    urgent.urgent = true;
    assert_eq!(urgent.review_at(last), last);
    urgent.urgent = false;
    urgent
        .task
        .as_mut()
        .unwrap()
        .progress
        .observe("[To Planner] help", false);
    assert_eq!(urgent.review_at(last), last + Duration::from_secs(5));
}

#[test]
fn apply_and_dispatch_cover_modes_duplicates_and_hold() -> Result<()> {
    let p = mk_planner("step", None);
    assert!(apply(&p, &resp("set_directive", "", "x")).is_err());
    let p = mk_planner("step", Some("Sort"));
    assert!(apply(&p, &plan("Read only")).is_err());
    let first = apply(&p, &resp("set_directive", "m", "Group by priority"))?;
    let event = first.event.unwrap();
    assert_eq!(event["text"], "[Planner] Directive: Group by priority");
    let id = event["event_id"].as_str().unwrap().to_string();
    assert!(!p.permits(Some(&id)));
    assert!(p.accepted(&id));
    assert!(p.permits(Some(&id)));
    assert!(!p.accepted(&id));
    let dup = apply(&p, &resp("set_directive", "m", "Group by priority"))?;
    assert_eq!(dup.discarded_reason, Some("duplicate"));
    assert!(dup.notice.is_none() && dup.event.is_none());
    let wait = apply(&p, &resp("wait_for_update", "Checking", ""))?;
    assert!(wait.notice.is_none() && wait.event.is_none());
    let msg = apply(&p, &resp("message_skydive", "m", "Use left"))?;
    let msg_event = msg.event.unwrap();
    assert_eq!(msg_event["text"], "[Planner] Message: Use left");
    assert!(p.accepted(msg_event["event_id"].as_str().unwrap()));
    let dup_msg = apply(&p, &resp("message_skydive", "", "Use left"))?;
    assert_eq!(dup_msg.discarded_reason, Some("duplicate"));
    assert!(apply(&p, &queue(&["Blue"])).is_err());

    let p = mk_planner("continuous", Some("Sort"));
    let initial = apply(&p, &plan("Read only"))?.event.unwrap();
    let expected = "[Planner] Directive: Read only Queue: 1. A 2. B";
    assert_eq!(initial["text"], expected);
    let id = initial["event_id"].as_str().unwrap().to_string();
    assert!(apply(&p, &queue(&["Blue"])).is_err());
    assert!(p.accepted(&id));
    assert!(p.permits(Some(&id)));
    let update = p.apply(decode(&queue(&["Blue"])), 0, 0)?;
    assert!(!update.release);
    assert!(p.permits(Some(&id)));
    let q = update.event.unwrap();
    assert_eq!(q["text"], "[Planner] Directive: Read only Queue: 1. Blue");
    assert!(!p.permits(q["event_id"].as_str()));
    assert!(p.accepted(q["event_id"].as_str().unwrap()));
    assert!(p.label("[To Planner] Blue is blocked"));
    let stale = p.apply(decode(&queue(&["Select now"])), 0, 0)?;
    assert!(stale.event.is_none());
    assert!(p.permits(Some(&id)));
    let fresh = p.apply(decode(&queue(&["Green"])), 1, 1)?;
    assert!(fresh.event.is_some());
    assert!(p.label("[To Planner] This row is locked"));
    let late = p.apply(decode(&resp("finish_task", "", "Done")), 0, 0)?;
    assert_eq!(late.discarded_reason, Some("late_report"));
    assert!(p.permits(Some(&id)));
    assert!(p.label("[To Planner] Assignment is blocked"));
    let late_block = p.apply(decode(&queue(&["Skip assignment"])), 1, 0)?;
    assert_eq!(late_block.discarded_reason, Some("late_blocking_report"));
    assert!(p.state.lock().unwrap().urgent);

    let replaced = apply(&p, &plan("Inspect only"))?;
    assert!(replaced.release);
    assert!(!p.permits(Some(&id)));
    let new_id = replaced.event.unwrap()["event_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(p.accepted(&new_id));
    let asked = apply(&p, &resp("ask_user", "First row", "Which column?"))?;
    assert!(asked.release);
    assert_eq!(asked.event.unwrap()["text"], HOLD);
    assert_eq!(
        asked.notice.as_deref(),
        Some("Question for you — Which column?")
    );
    assert_eq!(p.status(), "Which column?");
    let finish = decode(&resp("finish_task", "", "All done"));
    let finished = p.apply(finish, 2, 0)?;
    assert_eq!(finished.notice.as_deref(), Some("Finished — All done"));
    assert!(p.state.lock().unwrap().task.is_none());
    assert_eq!(p.status(), "Waiting for a typed goal.");

    let p = mk_planner("step", Some("Goal"));
    assert!(apply(&p, &resp("wait_for_update", "", "")).is_err());
    assert!(apply(&p, &resp("message_skydive", "", "Hi")).is_err());
    let kept = apply(&p, &resp("set_directive", "Remember", "Step one"))?;
    let first_id = kept.event.unwrap()["event_id"]
        .as_str()
        .unwrap()
        .to_string();
    apply(&p, &resp("set_directive", "", "Step two"))?;
    let state = p.state.lock().unwrap();
    let task = state.task.as_ref().unwrap();
    assert_eq!(task.memory, "Remember");
    assert_eq!(task.exchange.len(), 2);
    assert_ne!(task.directive.as_ref().unwrap().event_id, first_id);
    Ok(())
}

#[test]
fn command_label_safety_confirmation_and_status_guards() {
    let host = Host::default();
    let p = mk_planner("step", Some("Sort"));
    assert_eq!(p.status(), "Planning. Skydive is on hold.");
    assert!(!p.label("[To Planner] blocked"));
    let ev = apply(&p, &resp("set_directive", "", "Click Blue")).unwrap();
    let id = ev.event.unwrap()["event_id"].as_str().unwrap().to_string();
    assert_eq!(p.status(), "Waiting for Skydive to accept — Click Blue");
    assert!(p.accepted(&id));
    assert_eq!(p.directive_id().as_deref(), Some(id.as_str()));
    assert_eq!(p.status(), "Active directive — Click Blue");
    assert!(!p.label("plain label"));
    assert!(p.label("[To Planner] Blue is blocked"));
    let done = Some("[To Planner] Done");
    assert!(p.command(Some(&id), "computer.click", true, done));
    assert!(!p.command(Some("other"), "computer.click", true, None));
    p.safety_started();
    assert!(!p.permits(Some(&id)));
    p.safety_finished(true);
    assert!(p.state.lock().unwrap().task.is_none());
    assert_eq!(p.status(), "Waiting for a typed goal.");

    let p = mk_planner("continuous", Some("Sort"));
    let ev = apply(&p, &plan("Read only")).unwrap().event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    p.accepted(&id);
    assert!(p.status().contains("Standing orders — Read only"));
    assert!(p.status().contains("Queue (received)"));
    p.confirmation_started();
    assert!(!p.permits(Some(&id)));
    assert!(p.confirmation_finished(false));
    assert!(p.state.lock().unwrap().task.is_none());
    p.submit_text(&host, "Another goal");
    p.submit_text(&host, "/planner pause");
    assert!(p.status().starts_with("Paused. Goal and updates queued."));
    p.submit_text(&host, "/planner resume");
    assert!(p.status().starts_with("Planning."));
    assert!(p.activity().is_some());
    assert!(!p.command(Some(&id), "computer.stop", true, None));
    assert!(p.state.lock().unwrap().paused);
    let other = mk_planner("continuous", None);
    other.submit_text(&host, "/planner pause");
    assert_eq!(other.status(), "Paused. Type /planner resume to continue.");
    other.submit_text(&host, "Go");
    let go = apply(&other, &plan("Go")).unwrap();
    assert!(go.event.is_some());
    assert!(!other.confirmation_finished(true));
}

#[test]
fn submit_text_handles_slash_commands_and_corrections() {
    let host = Host::default();
    let p = mk_planner("step", Some("Sort"));
    p.submit_text(&host, "/planner status");
    let logs = host.logs.lock().unwrap();
    assert!(logs.last().unwrap().contains("Reviews every"));
    drop(logs);
    let notices = host.notices.lock().unwrap();
    assert!(notices.last().unwrap().contains("Planning."));
    drop(notices);
    p.submit_text(&host, "/planner pause");
    assert!(p.status().starts_with("Paused."));
    p.submit_text(&host, "/planner resume");
    assert_eq!(p.status(), "Planning. Skydive is on hold.");
    p.submit_text(&host, "/planner interval 8");
    let changes = host.changes.lock().unwrap();
    assert_eq!(changes.last(), Some(&ReviewChange::IntervalSeconds(8)));
    drop(changes);
    p.submit_text(&host, "/planner reports off");
    assert!(!p.state.lock().unwrap().config.review_on_report);
    let changes = host.changes.lock().unwrap();
    assert_eq!(changes.last(), Some(&ReviewChange::ReviewOnReport(false)));
    drop(changes);
    let bads = [
        "interval 4",
        "interval 3601",
        "interval never",
        "reports no",
    ];
    for bad in bads {
        p.submit_text(&host, &format!("/planner {bad}"));
    }
    assert_eq!(p.state.lock().unwrap().config.interval_seconds, 8);
    let logs = host.logs.lock().unwrap();
    assert!(logs.iter().any(|l| l.contains("Use /planner interval")));
    drop(logs);
    p.submit_text(&host, "Inspect these rows");
    {
        let state = p.state.lock().unwrap();
        let task = state.task.as_ref().unwrap();
        assert_eq!(task.updates.back().unwrap(), "Inspect these rows");
    }
    p.update_session_context(&host, "No edits");
    assert_eq!(p.state.lock().unwrap().session_notes, "No edits");
    p.submit_text(&host, "/planner reports on");
    p.submit_text(&host, "/planner interval 15");
    let ev = apply(&p, &resp("set_directive", "", "Click Blue")).unwrap();
    let id = ev.event.unwrap()["event_id"].as_str().unwrap().to_string();
    p.accepted(&id);
    p.submit_text(&host, "Only use the first row");
    assert_eq!(host.texts.lock().unwrap().last().unwrap(), HOLD);
    let state = p.state.lock().unwrap();
    assert!(state.task.as_ref().unwrap().directive.is_none());
    assert!(state.urgent);
}

#[tokio::test]
async fn review_defers_for_longer_interval_and_discards_stale_epoch() -> Result<()> {
    let host = Host::default();
    let cfg = cfg_with("step", "limited", 5);
    let goal = Some("Check".into());
    let p = Arc::new(Planner::new(cfg, String::new(), goal).unwrap());
    let prior = Instant::now() - Duration::from_secs(8);
    let mut last = Some(prior);
    let mut agent = None;
    let mut review = Box::pin(p.review(&host, &mut last, &mut agent));
    assert!(futures_util::poll!(&mut review).is_pending());
    p.submit_text(&host, "/planner interval 90");
    let requested = p.state.lock().unwrap().requested.take().unwrap();
    requested.send((0, vec![])).unwrap();
    review.await?;
    assert_eq!(last, Some(prior));
    assert!(host.events.lock().unwrap().is_empty());
    let mut last = None;
    host.epoch.store(5, Ordering::SeqCst);
    let p2 = mk_planner("step", Some("Check"));
    let mut review = Box::pin(p2.review(&host, &mut last, &mut agent));
    assert!(futures_util::poll!(&mut review).is_pending());
    assert!(p2.sample(vec![1], 4));
    review.await?;
    assert!(last.is_none());
    assert!(host.traces.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn limited_review_runs_through_host_and_fake_sse_endpoint() -> anyhow::Result<()> {
    type Reply = oneshot::Sender<String>;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let (send, mut requests) = mpsc::unbounded_channel::<(Value, Reply)>();
    let handler = move |axum::Json(req): axum::Json<Value>| {
        let send = send.clone();
        async move {
            let (answer, response) = oneshot::channel();
            let _ = send.send((req, answer));
            response.await.unwrap_or_default()
        }
    };
    let app = axum::Router::new().route("/responses", axum::routing::post(handler));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut cfg = cfg_with("step", "limited", 0);
    cfg.reasoning_effort = "high".into();
    cfg.service_tier = "fast".into();
    cfg.instructions = "High priority first".into();
    cfg.brief = "Escalate exceptions".into();
    let goal = Some("Sort the queue".into());
    let mut planner = Planner::new(cfg, "Temporary constraint".into(), goal).unwrap();
    planner.model.endpoint = Some(format!("http://{addr}/responses"));
    let planner = Arc::new(planner);
    let host = Arc::new(Host::default());
    let run_planner = planner.clone();
    let run_host = host.clone();
    let task = tokio::spawn(async move {
        let _ = run_planner.run(run_host).await;
    });
    deliver(&planner, vec![1, 2, 3], 0).await;
    let missing = anyhow::anyhow!("missing review");
    let (body, answer) = requests.recv().await.ok_or(missing)?;
    assert_eq!(body["store"], false);
    let text = body["instructions"].as_str().unwrap();
    assert!(text.contains("High priority first"));
    let input = body["input"].as_array().unwrap();
    let content = &input.last().unwrap()["content"];
    assert_eq!(content[1]["image_url"], "data:image/jpeg;base64,AQID");
    let ctx: Value = serde_json::from_str(content[0]["text"].as_str().unwrap())?;
    assert_eq!(ctx["session_context"], "Do not submit");
    assert_eq!(ctx["session_notes"], "Temporary constraint");
    assert_eq!(ctx["planner_brief"], "Escalate exceptions");
    assert_eq!(body["tools"].as_array().unwrap().len(), 3);
    let directive = resp("set_directive", "Queue open", "Group by priority");
    answer.send(directive).unwrap();
    wait_until("directive event", || {
        let events = host.events.lock().unwrap();
        events
            .iter()
            .any(|e| e["text"] == "[Planner] Directive: Group by priority")
    })
    .await;
    wait_until("review trace", || {
        let traces = host.traces.lock().unwrap();
        traces
            .iter()
            .any(|(d, e)| d == "planner" && e["type"] == "planner.review")
    })
    .await;
    {
        let traces = host.traces.lock().unwrap();
        let (_, review) = traces
            .iter()
            .find(|(_, e)| e["type"] == "planner.review")
            .unwrap();
        assert_eq!(review["applied"], true);
        assert!(review["sent_event_id"].is_string());
    }
    wait_until("first notice", || {
        let notices = host.notices.lock().unwrap();
        notices.iter().any(|n| n == "Directive: Group by priority")
    })
    .await;
    deliver(&planner, vec![4], 0).await;
    let (body, answer) = requests.recv().await.unwrap();
    assert_eq!(body["input"][0]["name"], "set_directive");
    assert_eq!(body["input"][1]["type"], "function_call_output");
    assert_eq!(body["input"][1]["call_id"], body["input"][0]["call_id"]);
    let tools: Vec<String> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    let expected = [
        "set_directive",
        "ask_user",
        "finish_task",
        "message_skydive",
        "wait_for_update",
    ];
    assert_eq!(tools, expected);
    let wait = resp("wait_for_update", "Checking", "");
    answer.send(wait).unwrap();
    wait_until("second review", || {
        let traces = host.traces.lock().unwrap();
        let count = traces
            .iter()
            .filter(|(d, e)| d == "planner" && e["type"] == "planner.review")
            .count();
        count >= 2
    })
    .await;
    {
        let traces = host.traces.lock().unwrap();
        let reviews: Vec<_> = traces
            .iter()
            .filter(|(_, e)| e["type"] == "planner.review")
            .collect();
        let (_, review) = reviews[1];
        assert!(review["sent_event_id"].is_null());
        assert_eq!(review["applied"], true);
    }
    deliver(&planner, vec![5], 0).await;
    let (_, answer) = requests.recv().await.unwrap();
    answer
        .send("data: {\"type\":\"response.failed\"}\n\n".into())
        .unwrap();
    wait_until("failure notice", || {
        let notices = host.notices.lock().unwrap();
        notices.iter().any(|n| n.contains("Review failed"))
    })
    .await;
    assert!(planner.status().starts_with("Paused."));
    assert!(planner.state.lock().unwrap().paused);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn update_queue_keeps_release_quiet_and_inflight_receipt() -> Result<()> {
    let p = mk_planner("continuous", Some("Sort"));
    let initial = apply(&p, &plan("Read only"))?.event.unwrap();
    let id = initial["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    let update = p.apply(decode(&queue(&["Blue"])), 0, 0)?;
    assert!(!update.release);
    let event = update.event.unwrap();
    assert!(
        event["text"]
            .as_str()
            .unwrap()
            .starts_with("[Planner] Directive: ")
    );
    assert!(p.permits(Some(&id)));
    assert!(p.command(Some(&id), "computer.click", true, Some("[To Planner] Done")));
    assert!(p.observe("[To Planner] Blue is blocked", true));
    Ok(())
}

#[test]
fn hold_and_confirm_cancel_clear_confirming() -> Result<()> {
    let host = Host::default();
    let p = mk_planner("continuous", Some("Sort"));
    let ev = apply(&p, &plan("Read only"))?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    p.confirmation_started();
    assert!(!p.permits(Some(&id)));
    p.submit_text(&host, "New goal");
    assert!(!p.state.lock().unwrap().confirming, "HOLD 应清 confirming");
    let ev = apply(&p, &plan("Second"))?.event.unwrap();
    let id = ev["event_id"].as_str().unwrap().to_string();
    assert!(p.accepted(&id));
    let control = crate::skydive::session::SessionControl::with_planner(Some(p.clone()));
    control.register_command("cmd-c", "computer.confirm", None);
    p.confirmation_started();
    crate::skydive::executor::handle_planner_other_event(
        &control,
        "computer.confirm.cancel",
        r#"{"type":"computer.confirm.cancel","command_id":"cmd-c"}"#,
    );
    let state = p.state.lock().unwrap();
    assert!(!state.confirming);
    assert!(state.task.is_none(), "取消确认应清 task");
    drop(state);
    assert!(control.take_command_meta("cmd-c").is_none());
    Ok(())
}

#[test]
fn observe_records_replies_and_reports_only_for_accepted_directive() {
    let p = mk_planner("step", Some("Sort"));
    assert!(!p.observe("[To Planner] no directive", true));
    let ev = apply(&p, &resp("set_directive", "", "Click Blue")).unwrap();
    let id = ev.event.unwrap()["event_id"].as_str().unwrap().to_string();
    assert!(!p.observe("[To Planner] not accepted yet", true));
    assert!(p.accepted(&id));
    assert!(!p.observe("status line", true));
    assert!(p.observe("[To Planner] blocked", true));
    assert!(!p.observe("[To Planner] blocked", true));
    let state = p.state.lock().unwrap();
    let progress = &state.task.as_ref().unwrap().progress;
    assert_eq!(progress.new_reports, 1);
    let view = serde_json::to_value(progress).unwrap();
    assert_eq!(view["observations"], json!([{"reply": "status line"}]));
    assert_eq!(view["reports"][0]["text"], "blocked");
}
