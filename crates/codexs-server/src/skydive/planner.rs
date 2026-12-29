//! Direct Skydive through the existing ordered text channel, using frames already shared.
use anyhow::{Context, Result, ensure};
use codexs_core::skydive_config::{PLANNER_INTERVAL_MIN, PlannerConfig};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{
    sync::{Notify, oneshot},
    time::{Instant, sleep_until, timeout},
};
mod codex;
mod task;
mod text;
#[allow(unused_imports)]
pub use codex::agent::prepare_planner;
use codex::{Call, Codex, Tool, agent::Agent, effective_planner_model};
use task::{Dispatch, Task};
#[allow(unused_imports)]
pub use task::{PlannerActivity, PlannerMessage, PlannerReport};
pub use text::{ReviewChange, mode_of, tools_of};
use text::{marker_text, text_event};
pub(crate) const HOLD: &str =
    "[Planner] Hold. Stop work, release held inputs and wait for a new directive.";
const MAX_CONTINUOUS_REVIEW_FAILURES: u32 = 3;
const QUIET_GRACE: Duration = Duration::from_secs(2);
const QUIET_TICK: Duration = Duration::from_millis(250);
/// planner 模式（对齐 core `PlannerConfig::mode` 的字符串值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerMode {
    Step,
    Continuous,
}
/// planner 工具集（对齐 core `PlannerConfig::tools` 的字符串值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerTools {
    Limited,
    Full,
}
/// 追踪记录（照 freefall `Trace`）：`planner.review` / `planner.tool` / `planner.prepared`。
pub trait Trace: Send + Sync {
    fn record(&self, direction: &str, event: &Value);
}
impl Trace for () {
    fn record(&self, _direction: &str, _event: &Value) {}
}
/// 会话对 planner 的依赖抽象（R3 由 session 实现）。
pub trait PlannerHost: Send + Sync {
    /// 发一条 `[Planner] …` 文本（`input.text.append`）。
    fn send_text(&self, text: &str);
    /// 发一条已带 `event_id` 的文本事件；默认委托 `send_text`，实现方覆盖以对齐 `input.accepted`。
    fn send_event(&self, event: &Value) {
        self.send_text(event["text"].as_str().unwrap_or_default());
    }
    /// 同步释放输入（作废旧世代并清待发状态）；`review` 在注入替换指令前先调用。
    fn release(&self) {}
    fn notice(&self, message: &str);
    fn fresh_epoch(&self) -> Option<u64>;
    fn elapsed_secs(&self) -> u64;
    fn session_context(&self) -> String;
    fn platform(&self) -> String {
        "native".to_string()
    }
    fn log(&self, _message: &str) {}
    fn trace(&self, _direction: &str, _event: &Value) {}
    fn review_changed(&self, _change: ReviewChange) {}
}
struct HostTrace<'a>(&'a dyn PlannerHost);
impl Trace for HostTrace<'_> {
    fn record(&self, direction: &str, event: &Value) {
        self.0.trace(direction, event);
    }
}
#[cfg(test)]
fn test_endpoints() -> &'static Mutex<std::collections::HashMap<String, String>> {
    static ENDPOINTS: std::sync::OnceLock<Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    ENDPOINTS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
#[cfg(test)]
fn model_for(config: &PlannerConfig) -> Codex {
    let mut model = Codex::default();
    let key = effective_planner_model(config);
    model.endpoint = test_endpoints().lock().unwrap().get(&key).cloned();
    model
}
#[cfg(not(test))]
fn model_for(_config: &PlannerConfig) -> Codex {
    Codex::default()
}
/// 测试注入 Limited 端点（按 planner model 名索引，避免并行测试互相覆盖）。
#[cfg(test)]
pub(crate) fn register_test_endpoint(model: &str, endpoint: &str) {
    test_endpoints()
        .lock()
        .unwrap()
        .insert(model.to_string(), endpoint.to_string());
}
#[derive(Default)]
struct State {
    config: PlannerConfig,
    task: Option<Task>,
    session_notes: String,
    paused: bool,
    checking_safety: bool,
    confirming: bool,
    urgent: bool,
    requested: Option<oneshot::Sender<(u64, Vec<u8>)>>,
}
impl State {
    fn review_at(&self, last: Instant) -> Instant {
        if self.urgent {
            return last;
        }
        let mut seconds = self.config.interval_seconds;
        if self.config.review_on_report
            && self
                .task
                .as_ref()
                .is_some_and(|t| t.progress.new_reports != 0)
        {
            seconds = seconds.min(PLANNER_INTERVAL_MIN);
        }
        let next = last + Duration::from_secs(seconds);
        // Work that dries up after the last look needs new orders before the next scheduled review.
        match self.quiet_from() {
            Some(quiet) if quiet > last => {
                let earliest = last + Duration::from_secs(PLANNER_INTERVAL_MIN);
                next.min((quiet + QUIET_GRACE).max(earliest))
            }
            _ => next,
        }
    }
    fn quiet_from(&self) -> Option<Instant> {
        if mode_of(&self.config) == PlannerMode::Step || !self.config.review_on_report {
            return None;
        }
        self.task.as_ref()?.progress.quiet_from()
    }
    fn review_summary(&self) -> String {
        let seconds = self.config.interval_seconds;
        if self.config.review_on_report && seconds > PLANNER_INTERVAL_MIN {
            format!("Reviews every {seconds}s, as early as 5s on reports.")
        } else {
            format!("Reviews every {seconds}s. Reports wait for the next review.")
        }
    }
    fn active(&self) -> bool {
        !self.paused
            && !self.checking_safety
            && !self.confirming
            && self
                .task
                .as_ref()
                .is_some_and(|task| task.waiting_for_user.is_none())
    }
    fn active_directive(&self) -> Option<&str> {
        if !self.active() {
            return None;
        }
        let directive = self.task.as_ref()?.directive.as_ref()?;
        directive.accepted.then_some(&directive.event_id)
    }
}
pub struct Planner {
    model: Codex,
    state: Mutex<State>,
    changed: Notify,
    reschedule: Notify,
    frame_wanted: Notify,
    pub release: Notify,
}
impl Planner {
    pub fn new(config: PlannerConfig, session_notes: String, goal: Option<String>) -> Option<Self> {
        if !config.enabled {
            return None;
        }
        let mut state = State {
            config,
            session_notes,
            ..Default::default()
        };
        if let Some(goal) = goal.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            state.task = Some(Task {
                goal: goal.to_owned(),
                ..Task::default()
            });
        }
        let model = model_for(&state.config);
        Some(Self {
            model,
            state: Mutex::new(state),
            changed: Notify::new(),
            reschedule: Notify::new(),
            frame_wanted: Notify::new(),
            release: Notify::new(),
        })
    }
    /// 等待 `review` 请求一帧（`next_frame` 设置请求后通知会话侧帧 watcher）。
    pub async fn frame_requested(&self) {
        self.frame_wanted.notified().await;
    }
    /// 会话交付最新一帧（JPEG）与新鲜度 epoch；`review` 正在等帧时直接唤醒。
    pub fn sample(&self, jpeg: Vec<u8>, epoch: u64) -> bool {
        let Some(requested) = self.state.lock().unwrap().requested.take() else {
            return false;
        };
        if requested.is_closed() {
            return false;
        }
        requested.send((epoch, jpeg)).is_ok()
    }
    // A correction immediately retires the old directive, including commands queued under it.
    fn revise(&self, update: impl FnOnce(&mut State)) -> bool {
        let mut state = self.state.lock().unwrap();
        update(&mut state);
        let held = state.task.as_mut().is_some_and(Task::hold);
        if held {
            self.release.notify_one();
        }
        state.urgent = true;
        self.changed.notify_one();
        held
    }
    pub fn status(&self) -> String {
        let state = self.state.lock().unwrap();
        if state.paused {
            if state.task.is_some() {
                return "Paused. Goal and updates queued. Type /planner resume to continue.".into();
            }
            return "Paused. Type /planner resume to continue.".into();
        }
        let Some(task) = &state.task else {
            return "Waiting for a typed goal.".into();
        };
        if let Some(question) = &task.waiting_for_user {
            return question.clone();
        }
        match &task.directive {
            Some(d) if let Some(queue) = &task.queue => {
                let receipt = if queue.accepted {
                    "received"
                } else {
                    "awaiting receipt"
                };
                format!(
                    "Standing orders — {} · Queue ({receipt}) — {}",
                    d.text, queue.text
                )
            }
            Some(d) if d.accepted => format!("Active directive — {}", d.text),
            Some(d) => format!("Waiting for Skydive to accept — {}", d.text),
            None => "Planning. Skydive is on hold.".into(),
        }
    }
    pub fn activity(&self) -> Option<Box<PlannerActivity>> {
        self.state.lock().unwrap().task.as_ref().map(Task::activity)
    }
    pub fn accepted(&self, event_id: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .task
            .as_mut()
            .is_some_and(|task| task.accept(event_id))
    }
    pub fn directive_id(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .active_directive()
            .map(str::to_owned)
    }
    pub fn permits(&self, id: Option<&str>) -> bool {
        id.is_some() && self.state.lock().unwrap().active_directive() == id
    }
    pub fn safety_started(&self) {
        self.state.lock().unwrap().checking_safety = true;
        self.changed.notify_one();
    }
    /// 是否有待决的 `computer.confirm`（`computer.confirm.cancel` 仅在此时清 task）。
    pub fn confirming(&self) -> bool {
        self.state.lock().unwrap().confirming
    }
    pub fn safety_finished(&self, blocked: bool) {
        let mut state = self.state.lock().unwrap();
        state.checking_safety = false;
        if blocked {
            // 照 freefall blocked 时 `confirm.resolve(None,false)`：同时结束 pending confirm。
            state.confirming = false;
            state.task = None;
            self.release.notify_one();
        }
        self.changed.notify_one();
    }
    pub fn confirmation_started(&self) {
        self.state.lock().unwrap().confirming = true;
        self.changed.notify_one();
    }
    pub fn confirmation_finished(&self, approved: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        state.confirming = false;
        let stopped = !approved && state.task.as_ref().is_some_and(|t| t.directive.is_some());
        if stopped {
            state.task = None;
            self.release.notify_one();
        }
        self.changed.notify_one();
        stopped
    }
    /// 记录一条观察（`reply=false` 为 label，`reply=true` 为执行器回复/报告）；返回是否有新报告。
    pub fn observe(&self, text: &str, reply: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if let Some(task) = &mut state.task
            && task.directive.as_ref().is_some_and(|d| d.accepted)
            && task.progress.observe(text, reply)
        {
            self.reschedule.notify_one();
            return true;
        }
        false
    }
    pub fn label(&self, text: &str) -> bool {
        self.observe(text, false)
    }
    pub fn command(
        &self,
        directive: Option<&str>,
        kind: &str,
        succeeded: bool,
        reply: Option<&str>,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        if matches!(kind, "computer.stop" | "computer.hangup") {
            state.paused = true;
            self.changed.notify_one();
        } else if let Some(task) = &mut state.task
            && task
                .directive
                .as_ref()
                .is_some_and(|d| Some(d.event_id.as_str()) == directive)
            && task.progress.command(kind, succeeded, reply)
        {
            self.reschedule.notify_one();
            return true;
        }
        false
    }
    async fn next_frame(&self) -> (u64, Vec<u8>) {
        loop {
            let (tx, rx) = oneshot::channel();
            self.state.lock().unwrap().requested = Some(tx);
            self.frame_wanted.notify_one();
            if let Ok(frame) = rx.await {
                return frame;
            }
            // The queued frame was dropped or superseded before transmission.
        }
    }
    pub async fn run(&self, host: Arc<dyn PlannerHost>) -> Result<()> {
        {
            let state = self.state.lock().unwrap();
            host.log(&format!(
                "{} · {} Use /planner interval 30, /planner reports on|off, /planner status, pause or resume.",
                effective_planner_model(&state.config),
                state.review_summary()
            ));
            if tools_of(&state.config) == PlannerTools::Full {
                host.log("Full access · Local Codex can search the web and run unrestricted commands without approval.");
            }
        }
        host.notice(&self.status());
        let mut last_review = None;
        let mut agent = None;
        let mut consecutive_failures: u32 = 0;
        loop {
            let active = self.state.lock().unwrap().active();
            if !active {
                agent = None;
                consecutive_failures = 0;
            }
            tokio::select! {
                biased;
                _ = self.changed.notified() => {
                    agent = None;
                    consecutive_failures = 0;
                }
                result = self.review(host.as_ref(), &mut last_review, &mut agent), if active => {
                    match result {
                        Ok(()) => consecutive_failures = 0,
                        Err(error) => {
                            let keep_going = {
                                let state = self.state.lock().unwrap();
                                mode_of(&state.config) == PlannerMode::Continuous
                                    && state.active_directive().is_some()
                            };
                            if keep_going && consecutive_failures + 1 < MAX_CONTINUOUS_REVIEW_FAILURES {
                                consecutive_failures += 1;
                                agent = None;
                                host.log(&format!(
                                    "Review failed ({error:#}). Keeping current plan and retrying ({consecutive_failures}/{MAX_CONTINUOUS_REVIEW_FAILURES})."
                                ));
                            } else {
                                consecutive_failures = 0;
                                let held = self.revise(|s| s.paused = true);
                                self.hold_if_needed(host.as_ref(), held);
                                host.notice(&format!("Review failed ({error:#}). Paused. Type /planner resume to retry."));
                            }
                        }
                    }
                }
            }
        }
    }
    // Reports and timing changes can move the deadline without canceling an in-flight turn.
    async fn wait_for_review(&self, last: Instant) {
        loop {
            let deadline = self.state.lock().unwrap().review_at(last);
            if deadline <= Instant::now() {
                return;
            }
            // Going quiet moves the deadline without a notification.
            let wake = if self.state.lock().unwrap().quiet_from().is_some() {
                deadline.min(Instant::now() + QUIET_TICK)
            } else {
                deadline
            };
            tokio::select! {
                _ = sleep_until(wake) => {}
                _ = self.reschedule.notified() => {}
            }
        }
    }
    async fn review(
        &self,
        host: &dyn PlannerHost,
        last_review: &mut Option<Instant>,
        agent: &mut Option<Agent>,
    ) -> Result<()> {
        if let Some(last) = *last_review {
            self.wait_for_review(last).await;
        }
        let (epoch, jpeg) = self.next_frame().await;
        if host.fresh_epoch() != Some(epoch) {
            return Ok(());
        }
        let (context, exchange, reports, blocking_reports, config) = {
            let mut state = self.state.lock().unwrap();
            // The interval may have been lengthened while waiting for this frame.
            if last_review.is_some_and(|last| state.review_at(last) > Instant::now()) {
                return Ok(());
            }
            state.urgent = false;
            let Some(task) = &state.task else {
                return Ok(());
            };
            let mut context = json!({
                "platform":host.platform(),
                "session_context":host.session_context(),
                "session_notes":state.session_notes,
                "elapsed_seconds":host.elapsed_secs(),
                "task":task
            });
            // The local agent retains its first turn. Limited reviews are stateless.
            let brief = state.config.brief.trim();
            if !brief.is_empty()
                && (tools_of(&state.config) == PlannerTools::Limited || agent.is_none())
            {
                context["planner_brief"] = json!(brief);
            }
            if mode_of(&state.config) == PlannerMode::Continuous {
                context["input_idle_seconds"] = json!(task.progress.input_idle_seconds());
            }
            (
                context,
                task.exchange.clone(),
                task.progress.new_reports,
                task.progress.blocking_reports,
                state.config.clone(),
            )
        };
        let started = Instant::now();
        *last_review = Some(started);
        let trace = HostTrace(host);
        let call = match tools_of(&config) {
            PlannerTools::Limited => {
                timeout(
                    Duration::from_secs(25),
                    self.model.review(&config, &context, exchange, &jpeg),
                )
                .await
            }
            PlannerTools::Full => {
                timeout(
                    Duration::from_secs(90),
                    Agent::review(agent, &config, &context, &jpeg, &trace),
                )
                .await
            }
        }
        .context("Planner timed out")??;
        if host.fresh_epoch() != Some(epoch) {
            return Ok(());
        }
        let mut review = json!({
            "type":"planner.review", "mode":config.mode, "tools":config.tools, "tool":call.tool,
            "model":effective_planner_model(&config),
            "reasoning_effort":config.reasoning_effort,
            "service_tier":config.request_service_tier(),
            "elapsed_ms":started.elapsed().as_millis(), "memory":call.memory,
            "text":call.text, "queue":call.queue,
            "directive_number":context["task"]["progress"]["directive_number"],
            "input_idle_seconds":context["input_idle_seconds"],
        });
        let waiting = call.tool == Tool::WaitForUpdate;
        let outcome = self.apply(call, reports, blocking_reports)?;
        review["sent_event_id"] = json!(outcome.event.as_ref().map(|e| &e["event_id"]));
        let applied = outcome.notice.is_some() || waiting;
        review["applied"] = json!(applied);
        if let Some(reason) = outcome.discarded_reason {
            review["discarded_reason"] = json!(reason);
        }
        host.trace("planner", &review);
        if outcome.release {
            host.release();
        }
        if let Some(event) = outcome.event {
            host.send_event(&event);
        }
        if let Some(message) = outcome.notice {
            host.notice(&message);
        }
        Ok(())
    }
    fn apply(&self, mut call: Call, reports: u64, blocking_reports: u64) -> Result<Outcome> {
        let mut state = self.state.lock().unwrap();
        let mode = mode_of(&state.config);
        let task = state.task.as_mut().context("No current goal")?;
        let mut out = Outcome::default();
        if call.tool == Tool::FinishTask && task.progress.new_reports > reports {
            // Never declare a task finished if any late report arrived during inference.
            out.discarded_reason = Some("late_report");
            return Ok(out);
        }
        if call.tool == Tool::UpdateQueue && task.progress.blocking_reports > blocking_reports {
            // These orders may repeat the blocked work or miss the question. Look again at once.
            out.discarded_reason = Some("late_blocking_report");
            state.urgent = true;
            return Ok(out);
        }
        let result = match call.tool {
            Tool::SetDirective | Tool::SetPlan | Tool::UpdateQueue | Tool::MessageSkydive => {
                out.dispatch(mode, task, &call)?
            }
            Tool::WaitForUpdate => {
                ensure!(task.directive.is_some(), "Cannot wait without a directive");
                "Kept the current directive."
            }
            Tool::AskUser | Tool::FinishTask => {
                out.release = task.hold();
                if out.release {
                    out.event = Some(text_event(HOLD));
                }
                if call.tool == Tool::FinishTask {
                    out.notice = Some(format!("Finished — {}", call.text));
                    state.task = None;
                    return Ok(out);
                }
                task.waiting_for_user = Some(call.text.clone());
                out.notice = Some(format!("Question for you — {}", call.text));
                "Asked the user and suspended work. Check the latest typed update."
            }
        };
        task.progress.new_reports = task.progress.new_reports.saturating_sub(reports);
        task.progress.blocking_reports = task
            .progress
            .blocking_reports
            .saturating_sub(blocking_reports);
        if !call.memory.trim().is_empty() {
            task.memory = std::mem::take(&mut call.memory);
        }
        task.exchange = call.into_exchange(result);
        Ok(out)
    }
    fn hold_if_needed(&self, host: &dyn PlannerHost, held: bool) {
        if held {
            if self.state.lock().unwrap().confirming {
                self.confirmation_finished(false);
            }
            host.send_event(&text_event(HOLD));
        }
    }
    fn update_planner_review(&self, host: &dyn PlannerHost, change: ReviewChange) {
        let summary = {
            let mut state = self.state.lock().unwrap();
            if let Err(error) = change.apply(&mut state.config) {
                host.log(&error.to_string());
                return;
            }
            self.reschedule.notify_one();
            state.review_summary()
        };
        host.log(&summary);
        host.review_changed(change);
    }
    pub fn submit_text(&self, host: &dyn PlannerHost, text: &str) {
        let mut words = text.split_whitespace();
        let held = if words.next() == Some("/planner") {
            match (words.next(), words.next(), words.next()) {
                (Some("status"), None, None) => {
                    host.log(&self.state.lock().unwrap().review_summary());
                    host.notice(&self.status());
                    return;
                }
                (Some("pause"), None, None) => self.revise(|s| s.paused = true),
                (Some("resume"), None, None) => {
                    if !self.state.lock().unwrap().paused {
                        host.notice(&self.status());
                        return;
                    }
                    self.revise(|s| s.paused = false)
                }
                (Some("interval"), Some(value), None) if let Ok(seconds) = value.parse() => {
                    self.update_planner_review(host, ReviewChange::IntervalSeconds(seconds));
                    return;
                }
                (Some("reports"), Some(value @ ("on" | "off")), None) => {
                    self.update_planner_review(host, ReviewChange::ReviewOnReport(value == "on"));
                    return;
                }
                _ => {
                    host.log("Use /planner interval <5–3600>, /planner reports on|off, /planner status, /planner pause or /planner resume.");
                    return;
                }
            }
        } else {
            self.revise(|s| s.task.get_or_insert_default().update(text))
        };
        self.hold_if_needed(host, held);
        host.notice(&self.status());
    }
    pub fn update_session_context(&self, host: &dyn PlannerHost, notes: &str) {
        let held = self.revise(|s| s.session_notes = notes.to_owned());
        self.hold_if_needed(host, held);
        host.notice(&self.status());
    }
}
#[derive(Default)]
struct Outcome {
    event: Option<Value>,
    notice: Option<String>,
    release: bool,
    discarded_reason: Option<&'static str>,
}
impl Outcome {
    fn dispatch(
        &mut self,
        mode: PlannerMode,
        task: &mut Task,
        call: &Call,
    ) -> Result<&'static str> {
        let accepted = |previous: &Option<Dispatch>, text: &str| {
            previous
                .as_ref()
                .is_some_and(|d| d.accepted && d.text == text)
        };
        let queue = call
            .queue
            .iter()
            .enumerate()
            .map(|(i, item)| format!("{}. {item}", i + 1))
            .collect::<Vec<_>>()
            .join("\n");
        let duplicate = "Already accepted. No duplicate sent.";
        let message = match call.tool {
            Tool::SetDirective | Tool::SetPlan => {
                let plan = call.tool == Tool::SetPlan;
                ensure!(
                    plan == (mode == PlannerMode::Continuous),
                    "Wrong directive for planner mode"
                );
                if accepted(&task.directive, &call.text) && (!plan || accepted(&task.queue, &queue))
                {
                    self.discarded_reason = Some("duplicate");
                    return Ok(duplicate);
                }
                let mut message = format!("Directive: {}", call.text);
                if plan {
                    message.push_str(&format!(" Queue: {queue}"));
                }
                message
            }
            Tool::UpdateQueue => {
                ensure!(
                    mode == PlannerMode::Continuous
                        && task.directive.as_ref().is_some_and(|d| d.accepted),
                    "Cannot update the queue without accepted standing orders"
                );
                if accepted(&task.queue, &queue) {
                    self.discarded_reason = Some("duplicate");
                    return Ok(duplicate);
                }
                format!("Queue: {queue}")
            }
            Tool::MessageSkydive => {
                ensure!(
                    task.directive.is_some(),
                    "Cannot message without a directive"
                );
                if accepted(&task.last_message, &call.text) {
                    self.discarded_reason = Some("duplicate");
                    return Ok(duplicate);
                }
                format!("Message: {}", call.text)
            }
            _ => unreachable!(),
        };
        // The operator can resume from this event even if it stopped after a long wait.
        let message = marker_text(&message);
        let event = if call.tool == Tool::UpdateQueue {
            let orders = &task.directive.as_ref().unwrap().text;
            text_event(&format!("[Planner] Directive: {orders} {message}"))
        } else {
            text_event(&format!("[Planner] {message}"))
        };
        if matches!(call.tool, Tool::SetDirective | Tool::SetPlan) {
            self.release = task.hold();
            task.progress.directive_number += 1;
            task.directive = Some(Dispatch::new(&event, call.text.clone()));
        }
        // Only the directive owns the input gate. A new queue keeps its ID stable.
        if !queue.is_empty() {
            task.queue = Some(Dispatch::new(&event, queue));
            task.progress.queue_number += 1;
            task.last_message = None;
        }
        if call.tool == Tool::MessageSkydive {
            task.last_message = Some(Dispatch::new(&event, call.text.clone()));
        }
        self.event = Some(event);
        self.notice = Some(message);
        Ok("Sent. Check the accepted flag and observations in the next snapshot.")
    }
}
#[cfg(test)]
#[path = "planner_input_tests.rs"]
mod input_tests;
#[cfg(test)]
#[path = "planner_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "planner_wiring_tests.rs"]
mod wiring_tests;
