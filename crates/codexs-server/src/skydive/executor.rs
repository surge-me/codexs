//! Skydive 执行器辅助与会话侧 planner 宿主：回复气泡命令下发、`PlannerHost` 实现（`[Planner]` 文本注入、帧 watcher、release 通知、命令回执/安全/确认/标签接线）。
use crate::skydive::agent::{CandidateGroups, SessionInner, next_capture_ntp_ms};
use crate::skydive::commands;
use crate::skydive::events::{self, CommandResult};
use crate::skydive::media::MediaStore;
use crate::skydive::planner::{Planner, PlannerHost, ReviewChange};
use crate::skydive::session::{
    CommandMeta, SessionControl, TurnTrigger, log_skydive_event, push_trigger,
};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
#[path = "bubble.rs"]
mod bubble;
#[cfg(test)]
pub(crate) use bubble::{notice_actions, send_notice_bubble_with_timeout};
pub(crate) use bubble::{
    notice_allowed, notice_display_text, planner_notice, reply_text, send_display_bubble,
    send_notice_bubble, session_context_text, truncate, validated_bubble_actions,
};

/// 错误文本/日志摘要最多保留的字符数。
const ERROR_CHARS: usize = 500;
/// 视频帧新鲜度窗口：最近 2 秒内有帧解码才算新鲜（照 freefall `Freshness::max_age` 本机口径）。
const FRESH_MAX_AGE: Duration = Duration::from_secs(2);
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn log_event(inner: &SessionInner, detail: String) {
    log_skydive_event(inner.log.as_deref(), "skydive_v1_event", detail);
}
/// 会话侧 planner 宿主（照 freefall `Session` 对 `Planner` 的依赖）：把 `[Planner] …` 文本注入执行器（写 History、设当前请求并触发 turn；release 世代作废由 `Planner::release` 通知驱动），并把 `event_id` 回执为 `planner.accepted`。
pub(crate) struct SessionHost {
    inner: Arc<SessionInner>,
    trigger_tx: mpsc::Sender<TurnTrigger>,
    overflow: Arc<Mutex<Option<Vec<CommandResult>>>>,
    started: Instant,
    session_context: String,
    planner: Option<Arc<Planner>>,
    last_notice: Mutex<Option<(String, Instant)>>,
}
impl SessionHost {
    pub(crate) fn new(
        inner: Arc<SessionInner>,
        trigger_tx: mpsc::Sender<TurnTrigger>,
        overflow: Arc<Mutex<Option<Vec<CommandResult>>>>,
        session_context: String,
        planner: Option<Arc<Planner>>,
    ) -> Self {
        Self {
            inner,
            trigger_tx,
            overflow,
            started: Instant::now(),
            session_context,
            planner,
            last_notice: Mutex::new(None),
        }
    }
    fn inject_text(&self, text: &str) {
        lock(&self.inner.history).push_user(text.to_string());
        *lock(&self.inner.request) = text.to_string();
        log_event(
            &self.inner,
            format!("planner_text: {}", truncate(text, ERROR_CHARS)),
        );
        push_trigger(
            &self.trigger_tx,
            &self.overflow,
            self.inner.log.as_deref(),
            Vec::new(),
            None,
        );
    }
}
impl PlannerHost for SessionHost {
    fn send_text(&self, text: &str) {
        self.inject_text(text);
    }
    fn send_event(&self, event: &Value) {
        let text = event["text"].as_str().unwrap_or_default();
        if let Some(id) = event["event_id"].as_str()
            && let Some(planner) = &self.planner
        {
            planner.accepted(id);
        }
        self.inject_text(text);
    }
    fn notice(&self, message: &str) {
        planner_notice(&self.inner, message);
        let text = notice_display_text(message);
        let mut last = lock(&self.last_notice);
        if !notice_allowed(&mut last, &text, Instant::now()) {
            return;
        }
        drop(last);
        let inner = self.inner.clone();
        tokio::spawn(async move {
            if let Err(error) = send_notice_bubble(&inner, &text).await {
                log_event(
                    &inner,
                    format!(
                        "planner_notice_display_failed: {}",
                        truncate(&error, ERROR_CHARS)
                    ),
                );
            }
        });
    }
    fn release(&self) {
        perform_release(&self.inner, &self.overflow);
    }
    fn fresh_epoch(&self) -> Option<u64> {
        self.inner.media.frame_fresh(FRESH_MAX_AGE).then_some(0)
    }
    fn elapsed_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
    fn session_context(&self) -> String {
        self.session_context.clone()
    }
    fn log(&self, message: &str) {
        log_event(
            &self.inner,
            format!("[PLANNER] {}", truncate(message, ERROR_CHARS)),
        );
    }
    fn trace(&self, direction: &str, event: &Value) {
        let detail = format!(
            "planner_trace {direction}: {}",
            truncate(&event.to_string(), 1000)
        );
        log_event(&self.inner, detail);
    }
    fn review_changed(&self, change: ReviewChange) {
        log_event(&self.inner, format!("planner_setting: {change:?}"));
    }
}
/// release 路径共用：作废旧世代、清候选/display_only/overflow、记 `planner_release` 日志，
/// 并异步发送 `computer.release`（`review` 的 `host.release()` 与 session 主循环 release 分支共用）。
pub(crate) fn perform_release(
    inner: &Arc<SessionInner>,
    overflow: &Mutex<Option<Vec<CommandResult>>>,
) -> u64 {
    let generation = inner.control.bump_generation();
    *lock(&inner.candidates) = CandidateGroups::default();
    lock(&inner.display_only).clear();
    *lock(overflow) = None;
    log_event(inner, format!("planner_release generation={generation}"));
    let inner = inner.clone();
    tokio::spawn(async move {
        if let Err(error) = send_release_command(&inner).await {
            log_event(
                &inner,
                format!(
                    "planner_release_command_failed: {}",
                    truncate(&error, ERROR_CHARS)
                ),
            );
        }
    });
    generation
}
/// 向客户端发一条 `computer.release`（无 Guardian、不写历史入队行；`display_only` 使结果不唤醒模型）。
pub(crate) async fn send_release_command(inner: &SessionInner) -> Result<(), String> {
    let action = serde_json::json!({"type": "computer.release"});
    let capture_ms = next_capture_ntp_ms(inner).await;
    let command_number = inner.commands.fetch_add(1, Ordering::Relaxed) + 1;
    let command_id = format!("cmd-{command_number}");
    lock(&inner.display_only).insert(command_id.clone());
    inner
        .control
        .register_command_gen(&command_id, inner.control.current_generation());
    let begin_seq = lock(&inner.batch).next();
    inner
        .send(events::commands(
            begin_seq,
            &[commands::begin_update(&action, &command_id, capture_ms)],
        ))
        .await?;
    let ready_seq = lock(&inner.batch).next();
    inner
        .send(events::commands(
            ready_seq,
            &[commands::ready_update(&action, &command_id, capture_ms)],
        ))
        .await?;
    log_event(
        inner,
        format!("planner_release_command command_id={command_id}"),
    );
    Ok(())
}
/// 等待 planner 的 release 通知（无 planner 时永不就绪）。
pub(crate) async fn wait_planner_release(planner: Option<&Arc<Planner>>) {
    match planner {
        Some(planner) => planner.release.notified().await,
        None => std::future::pending().await,
    }
}
pub(crate) fn next_sample(media: &MediaStore) -> Option<(u64, Vec<u8>)> {
    Some((0, media.latest_frame()?.jpeg.to_vec()))
}
pub(crate) fn spawn_frame_watcher(
    planner: Arc<Planner>,
    media: Arc<MediaStore>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            planner.frame_requested().await;
            loop {
                if let Some((epoch, jpeg)) = next_sample(&media) {
                    planner.sample(jpeg, epoch);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    })
}
/// 确认未通过/取消时的用户提示（照 freefall `planner_notice` 同文案）。
pub(crate) const CONFIRM_NOT_GRANTED: &str =
    "Confirmation was not granted. Type a new goal to continue.";
pub(crate) fn report_command(
    control: &SessionControl,
    meta: Option<CommandMeta>,
    succeeded: bool,
) -> bool {
    let (Some(meta), Some(planner)) = (meta, control.planner.as_ref()) else {
        return false;
    };
    let stopped = meta.kind == "computer.confirm"
        && planner.confirming()
        && planner.confirmation_finished(succeeded);
    planner.command(
        meta.directive.as_deref(),
        &meta.kind,
        succeeded,
        meta.reply.as_deref(),
    );
    stopped
}
pub(crate) fn drop_command(control: &SessionControl, meta: Option<CommandMeta>) -> bool {
    if let Some(meta) = meta
        && meta.kind == "computer.confirm"
        && let Some(planner) = control.planner.as_ref()
        && planner.confirming()
    {
        return planner.confirmation_finished(false);
    }
    false
}
/// 处理 planner 相关客户端事件（兼容旧 3 参调用，无 host 时不上屏）。
pub(crate) fn handle_planner_other_event(control: &SessionControl, kind: &str, raw: &str) {
    handle_planner_event(control, None, kind, raw);
}
pub(crate) fn handle_planner_event(
    control: &SessionControl,
    host: Option<&dyn PlannerHost>,
    kind: &str,
    raw: &str,
) {
    let Some(planner) = control.planner.as_ref() else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    match kind {
        "input.accepted" => {
            if let Some(id) = value["client_event_id"].as_str() {
                planner.accepted(id);
            }
        }
        "computer.label.updated" => {
            let text = ["title", "text", "label"]
                .iter()
                .find_map(|key| value[*key].as_str())
                .unwrap_or_default();
            planner.label(text);
        }
        "computer.confirm.cancel" => {
            let keys = ["target_command_id", "confirm_id", "command_id"];
            let target = keys.iter().find_map(|k| value[*k].as_str().map(str::trim));
            let mut stopped = false;
            if let Some(id) = target.filter(|id| !id.is_empty()) {
                stopped = drop_command(control, control.take_command_meta(id));
            }
            if planner.confirming() {
                stopped = planner.confirmation_finished(false) || stopped;
            }
            if stopped && let Some(host) = host {
                host.notice(CONFIRM_NOT_GRANTED);
            }
        }
        _ => {}
    }
}
#[cfg(test)]
pub(crate) mod e2e_support {
    //! 本机回环 E2E 测试支撑（假 OpenAI 服务、假 Limited planner SSE 服务与 H264 帧注入）。
    //! 因 `native_e2e_tests.rs` 受单文件 800 行上限约束，寄放在本模块的 `#[cfg(test)]` 子模块里。

    use crate::service_proxy::skydive_proxy;
    use crate::state::{HandlerCtx, RuntimeData};
    use bytes::Bytes;
    use codexs_core::config::CodexsConfig;
    use http::HeaderMap;
    use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod};
    use openh264::formats::YUVBuffer;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::{mpsc, oneshot};
    use webrtc::data_channel::data_channel_message::DataChannelMessage;
    use webrtc::rtp::codecs::h264::H264Payloader;
    use webrtc::rtp::header::Header;
    use webrtc::rtp::packet::Packet;
    use webrtc::rtp::packetizer::Payloader;
    use webrtc::track::track_local::track_local_static_rtp::TrackLocalStaticRTP;
    pub(crate) const STEP_TIMEOUT: Duration = Duration::from_secs(10);
    pub(crate) struct ConnectedClient {
        pub(crate) pc: Arc<webrtc::peer_connection::RTCPeerConnection>,
        pub(crate) dc: Arc<webrtc::data_channel::RTCDataChannel>,
        pub(crate) messages: mpsc::UnboundedReceiver<DataChannelMessage>,
    }
    async fn next_message(
        messages: &mut mpsc::UnboundedReceiver<DataChannelMessage>,
    ) -> DataChannelMessage {
        tokio::time::timeout(STEP_TIMEOUT, messages.recv())
            .await
            .expect("等待数据通道消息超时")
            .expect("数据通道已关闭")
    }
    pub(crate) async fn next_json(
        messages: &mut mpsc::UnboundedReceiver<DataChannelMessage>,
    ) -> Value {
        let message = next_message(messages).await;
        assert!(message.is_string, "期望文本事件");
        let text = std::str::from_utf8(&message.data).expect("事件不是 UTF-8");
        serde_json::from_str(text)
            .unwrap_or_else(|err| panic!("事件不是合法 JSON：{text:?}（{err}）"))
    }
    pub(crate) async fn wait_event(
        messages: &mut mpsc::UnboundedReceiver<DataChannelMessage>,
        predicate: impl Fn(&Value) -> bool,
    ) -> Value {
        loop {
            let event = next_json(messages).await;
            if predicate(&event) {
                return event;
            }
        }
    }
    pub(crate) async fn send_event(client: &ConnectedClient, value: Value) {
        client
            .dc
            .send_text(value.to_string())
            .await
            .expect("数据通道发送失败");
    }
    pub(crate) async fn next_planner_request(
        planner: &mut FakePlanner,
        wait: Duration,
    ) -> PlannerRequest {
        tokio::time::timeout(wait, planner.requests.recv())
            .await
            .expect("等待 planner 请求超时")
            .expect("planner 请求通道关闭")
    }
    pub(crate) async fn wait_click_ready(client: &mut ConnectedClient) -> String {
        let ready = wait_event(&mut client.messages, |e| {
            e["type"] == "computer.commands"
                && e["updates"][0]["op"] == "ready"
                && e["updates"][0]["command"]["type"] == "computer.click"
        })
        .await;
        ready["updates"][0]["command_id"]
            .as_str()
            .unwrap()
            .to_string()
    }
    pub(crate) struct FakeScript {
        pub(crate) main_replies: Vec<String>,
        pub(crate) guardian_replies: Vec<String>,
        pub(crate) fail_main_status: Option<u16>,
        pub(crate) main_calls: usize,
        pub(crate) guardian_calls: usize,
        pub(crate) main_bodies: Vec<String>,
        pub(crate) guardian_bodies: Vec<String>,
    }
    impl FakeScript {
        pub(crate) fn new(main_replies: &[&str], guardian_replies: &[&str]) -> Self {
            Self {
                main_replies: main_replies.iter().map(|s| s.to_string()).collect(),
                guardian_replies: guardian_replies.iter().map(|s| s.to_string()).collect(),
                fail_main_status: None,
                main_calls: 0,
                guardian_calls: 0,
                main_bodies: Vec::new(),
                guardian_bodies: Vec::new(),
            }
        }
        pub(crate) fn failing(main_status: u16) -> Self {
            Self {
                main_replies: Vec::new(),
                guardian_replies: Vec::new(),
                fail_main_status: Some(main_status),
                main_calls: 0,
                guardian_calls: 0,
                main_bodies: Vec::new(),
                guardian_bodies: Vec::new(),
            }
        }
    }
    pub(crate) struct PlannerRequest {
        pub(crate) body: Value,
        pub(crate) reply: oneshot::Sender<String>,
    }
    pub(crate) struct FakePlanner {
        pub(crate) endpoint: String,
        pub(crate) requests: mpsc::UnboundedReceiver<PlannerRequest>,
        task: tokio::task::JoinHandle<()>,
    }
    impl Drop for FakePlanner {
        fn drop(&mut self) {
            self.task.abort();
        }
    }
    pub(crate) async fn spawn_fake_planner() -> FakePlanner {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定假 planner 监听失败");
        let addr = listener.local_addr().expect("读取假 planner 端口失败");
        let (tx, requests) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let Ok(Some(body)) = read_http_body(&mut stream).await else {
                        return;
                    };
                    let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let (reply_tx, reply_rx) = oneshot::channel();
                    if tx
                        .send(PlannerRequest {
                            body: value,
                            reply: reply_tx,
                        })
                        .is_err()
                    {
                        return;
                    }
                    let body = reply_rx.await.unwrap_or_default();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.flush().await;
                });
            }
        });
        FakePlanner {
            endpoint: format!("http://127.0.0.1:{}/responses", addr.port()),
            requests,
            task,
        }
    }
    pub(crate) fn unique_planner_model(tag: &str) -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        format!(
            "planner-e2e-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        )
    }
    pub(crate) fn planner_tool_response(name: &str, args: Value) -> String {
        let message = json!({"type":"response.output_item.done","item":{
            "type":"function_call","name":name,"call_id":format!("call_{name}"),"arguments":args.to_string()
        }});
        format!("data: {message}\r\n\r\ndata: {{\"type\":\"response.completed\"}}\n\n")
    }
    pub(crate) fn planner_response(name: &str, memory: &str, text: &str) -> String {
        let mut args = json!({"memory": memory});
        if name != "wait_for_update" || !text.is_empty() {
            args["text"] = json!(text);
        }
        planner_tool_response(name, args)
    }
    pub(crate) struct FakeOpenAi {
        pub(crate) base_url: String,
        pub(crate) script: Arc<Mutex<FakeScript>>,
        task: tokio::task::JoinHandle<()>,
    }
    impl Drop for FakeOpenAi {
        fn drop(&mut self) {
            self.task.abort();
        }
    }
    pub(crate) async fn spawn_fake_openai(script: FakeScript) -> FakeOpenAi {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定假 OpenAI 监听失败");
        let addr = listener.local_addr().expect("读取假 OpenAI 端口失败");
        let script = Arc::new(Mutex::new(script));
        let shared = script.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let shared = shared.clone();
                tokio::spawn(async move {
                    let _ = serve_fake(&mut stream, &shared).await;
                });
            }
        });
        FakeOpenAi {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            script,
            task,
        }
    }
    async fn serve_fake(stream: &mut TcpStream, script: &Mutex<FakeScript>) -> std::io::Result<()> {
        let Some(body) = read_http_body(stream).await? else {
            return Ok(());
        };
        let text = String::from_utf8_lossy(&body);
        let is_guardian = text.contains("safety reviewer");
        let response = {
            let mut guard = script.lock().unwrap_or_else(|e| e.into_inner());
            if is_guardian {
                guard.guardian_calls += 1;
                guard.guardian_bodies.push(text.to_string());
                let index = guard.guardian_calls - 1;
                let reply = if guard.guardian_replies.is_empty() {
                    r#"{"outcome":"unavailable"}"#.to_string()
                } else {
                    guard.guardian_replies[index.min(guard.guardian_replies.len() - 1)].clone()
                };
                chat_http_response(200, &reply)
            } else {
                guard.main_calls += 1;
                guard.main_bodies.push(text.to_string());
                if let Some(status) = guard.fail_main_status {
                    http_response(status, "text/plain", "fake upstream failure")
                } else {
                    let index = guard.main_calls - 1;
                    let reply = if guard.main_replies.is_empty() {
                        r#"{"say":"","actions":[]}"#.to_string()
                    } else {
                        guard.main_replies[index.min(guard.main_replies.len() - 1)].clone()
                    };
                    chat_http_response(200, &reply)
                }
            }
        };
        stream.write_all(&response).await?;
        stream.flush().await?;
        Ok(())
    }
    fn http_response(status: u16, content_type: &str, body: &str) -> Vec<u8> {
        let reason = match status {
            200 => "OK",
            500 => "Internal Server Error",
            _ => "Status",
        };
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }
    fn chat_http_response(status: u16, content: &str) -> Vec<u8> {
        let body = json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
            .to_string();
        http_response(status, "application/json", &body)
    }
    async fn read_http_body(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        let head_end = loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
            if buf.len() > 1024 * 1024 {
                return Ok(None);
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut content_length = 0usize;
        for line in head.lines().skip(1) {
            if let Some((name, value)) = line.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
        let body_start = head_end + 4;
        while buf.len() < body_start + content_length {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let end = (body_start + content_length).min(buf.len());
        Ok(Some(buf[body_start..end].to_vec()))
    }
    pub(crate) async fn wait_for_calls(
        script: &Mutex<FakeScript>,
        predicate: impl Fn(&FakeScript) -> bool,
    ) {
        let deadline = tokio::time::Instant::now() + STEP_TIMEOUT;
        loop {
            if predicate(&script.lock().unwrap_or_else(|e| e.into_inner())) {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "等待假 OpenAI 调用超时"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    pub(crate) async fn start_session(
        runtime: &RuntimeData,
        cfg: &CodexsConfig,
        offer_sdp: &str,
    ) -> (String, String) {
        let body = json!({
            "session": {
                "type": "skydive",
                "computer": {"platform": "windows"},
                "input": [],
                "context": "Screen 1024×576, inspect 1504×846.\nDefault text1 SIZE=10.7",
                "history": {
                    "id": "418F5DFA-E6B3-40BD-9A4D-7913931E38DC",
                    "number": 16,
                    "resume": false,
                    "remaining_items": 0,
                    "retention_days": 30
                },
                "state_snapshot": {
                    "version": 1,
                    "revision": 0,
                    "next_task_id": 1,
                    "tasks": [],
                    "files": []
                }
            },
            "transport": {"type": "webrtc", "dcid": 0, "sdp": offer_sdp}
        })
        .to_string();
        let headers = HeaderMap::new();
        let ctx = HandlerCtx {
            runtime,
            config: cfg,
            method: "POST",
            path: "/realtime/sd",
            query: "",
            headers: &headers,
            body: body.as_bytes(),
        };
        let before = SystemTime::now();
        let response = skydive_proxy(&ctx).await.expect("信令处理失败");
        let after = SystemTime::now();
        assert_eq!(response.status, 201);
        let expires = response
            .extra_headers
            .iter()
            .find(|(name, _)| name == crate::skydive::signaling::CACHE_EXPIRES_HEADER)
            .map(|(_, value)| value.clone())
            .expect("201 必须带 OpenAI-Cache-Expires-At 响应头（Skydive 客户端缺失会销毁连接）");
        assert_eq!(expires.len(), 20, "expires={expires}");
        assert!(expires.ends_with('Z'), "expires={expires}");
        // 值必须是请求时刻 + CACHE_EXPIRES_TTL_SECS 的 ISO8601 UTC（未来时间），不是写死的常量。
        let low = crate::skydive::signaling::cache_expires_at(before);
        let high = crate::skydive::signaling::cache_expires_at(after);
        assert!(
            expires.as_str() >= low.as_str() && expires.as_str() <= high.as_str(),
            "expires={expires} 应在 [{low}, {high}] 之间（now + CACHE_EXPIRES_TTL_SECS）"
        );
        let value: Value = serde_json::from_slice(&response.body).expect("信令响应不是 JSON");
        let session_id = value["session"]["id"]
            .as_str()
            .expect("缺少 session.id")
            .to_string();
        assert!(session_id.starts_with("sd-"));
        assert_eq!(session_id.len(), 35);
        assert_eq!(value["transport"]["type"], "webrtc");
        let answer_sdp = value["transport"]["sdp"]
            .as_str()
            .expect("缺少 transport.sdp")
            .to_string();
        assert!(!answer_sdp.is_empty());
        (session_id, answer_sdp)
    }
    pub(crate) fn encode_h264_payloads() -> Vec<Bytes> {
        let (width, height) = (320usize, 240usize);
        let luma = width * height;
        let mut yuv = vec![128u8; luma * 3 / 2];
        for (row, line) in yuv[..luma].chunks_mut(width).enumerate() {
            for (col, pixel) in line.iter_mut().enumerate() {
                *pixel = ((col * 3 + row * 5) % 200 + 20) as u8;
            }
        }
        yuv[luma..].fill(128);
        let source = YUVBuffer::from_vec(yuv, width, height);
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(2_000_000))
            .max_frame_rate(FrameRate::from_hz(10.0))
            .skip_frames(false)
            .scene_change_detect(false)
            .intra_frame_period(IntraFramePeriod::from_num_frames(1));
        let mut encoder = Encoder::with_api_config(openh264::OpenH264API::from_source(), config)
            .expect("openh264 encoder");
        let bitstream = encoder.encode(&source).expect("encode h264 frame");
        let annexb = bitstream.to_vec();
        let mut payloader = H264Payloader::default();
        let mut payloads = Vec::new();
        for nal in openh264::nal_units(&annexb) {
            let rest = nal
                .strip_prefix(&[0, 0, 0, 1])
                .or_else(|| nal.strip_prefix(&[0, 0, 1]))
                .unwrap_or(nal);
            if rest.is_empty() {
                continue;
            }
            payloads.extend(
                payloader
                    .payload(1200, &Bytes::copy_from_slice(rest))
                    .expect("h264 payloader"),
            );
        }
        assert!(!payloads.is_empty(), "openh264 未产出 H264 载荷");
        payloads
    }
    pub(crate) async fn send_h264_frame(track: &TrackLocalStaticRTP) {
        static FRAME_SEND_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let call = FRAME_SEND_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u32;
        let payloads = encode_h264_payloads();
        let mut sent = false;
        for attempt in 0..20u32 {
            let mut ok = true;
            let mut wrote = 0;
            for (index, payload) in payloads.iter().enumerate() {
                let packet = Packet {
                    header: Header {
                        version: 2,
                        marker: index + 1 == payloads.len(),
                        sequence_number: call
                            .wrapping_mul(1000)
                            .wrapping_add(attempt * 100 + index as u32)
                            as u16,
                        timestamp: 90_000 + call * 30_000 + attempt * 3_000,
                        ..Default::default()
                    },
                    payload: payload.clone(),
                };
                match track.write_rtp_with_extensions(&packet, &[]).await {
                    Ok(n) if n > 0 => wrote += n,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && wrote > 0 {
                sent = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(sent, "视频轨未绑定或发送失败，无法发送 H264 帧");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
