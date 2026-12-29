//! 听写流式翻译器：Codex webview 听写 JSON 帧 ↔ 标准 OpenAI Realtime 转写 WS（GA）；
//! 上游不可用时降级为 `/audio/transcriptions` 缓冲转写（不做任何 magpie 专用参数）。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::openai_url::{append_query, openai_url, ws_scheme_to_http};
use crate::service_proxy::{ServiceUpstream, dictation_transcribe};
use crate::state::{AppState, RequestLog};
use crate::upstream::{ParsedUrl, parse_url};
use crate::ws_client::{
    FrameStream, IoStream, WS_OP_PONG, WsMessage, read_message, write_close, write_frame,
    write_text,
};

/// 流式 setup 等待上游 `session.updated` 的超时。
const SETUP_TIMEOUT: Duration = Duration::from_secs(3);
/// `session.close` 后等待上游收尾的默认截止时间。
pub(crate) const DEFAULT_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_MODEL: &str = "gpt-4o-mini-transcribe";
const DEFAULT_BUFFER_BYTES: usize = 4 * 1024 * 1024;
const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;
const SAMPLE_RATE_RANGE: std::ops::RangeInclusive<u64> = 8000..=192000;
const MAX_SILENCE_MS: u64 = 5000;
const MAX_RESAMPLED_SAMPLES: usize = 8 * 1024 * 1024;

static SESSION_SEQ: AtomicU64 = AtomicU64::new(0);

/// 已建立的上游 WS 连接（流 + 握手时提前到达的字节）。
pub(crate) struct UpstreamConn {
    pub stream: Box<dyn IoStream>,
    pub leftover: Vec<u8>,
}

/// 听写会话计划：上游连接/降级原因、配置与日志定位信息。
pub(crate) struct Plan {
    pub upstream: Option<UpstreamConn>,
    pub upstream_error: Option<String>,
    pub up: ServiceUpstream,
    pub state: Arc<AppState>,
    pub host: String,
    pub path: String,
    pub route_id: String,
    pub close_timeout: Duration,
}

/// 去掉上游连接后的会话上下文（`Sync`，可安全跨 `await` 借用）。
struct Session {
    up: ServiceUpstream,
    state: Arc<AppState>,
    host: String,
    path: String,
    route_id: String,
    close_timeout: Duration,
}

impl Session {
    fn from_plan(plan: &Plan) -> Self {
        Self {
            up: plan.up.clone(),
            state: Arc::clone(&plan.state),
            host: plan.host.clone(),
            path: plan.path.clone(),
            route_id: plan.route_id.clone(),
            close_timeout: plan.close_timeout,
        }
    }
}

/// 听写上游目标：`{base}/v1/realtime?intent=transcription`（scheme 规范为 http/https）。
pub(crate) fn upstream_target(base_url: &str) -> Result<ParsedUrl, String> {
    let url = append_query(&openai_url(base_url, "/realtime"), "intent=transcription");
    parse_url(&ws_scheme_to_http(&url))
}

fn next_seq(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn dictation_model(up: &ServiceUpstream) -> String {
    if up.model.is_empty() {
        DEFAULT_MODEL.to_string()
    } else {
        up.model.clone()
    }
}

fn log_event(session: &Session, event: &str, detail: String) {
    let mut entry = RequestLog::event(event, Some(detail));
    entry.host = session.host.clone();
    entry.method = "GET".to_string();
    entry.path = session.path.clone();
    entry.route_id = Some(session.route_id.clone());
    entry.handler = Some("dictation_proxy".to_string());
    session.state.log_event(entry);
}

/// 等客户端升级完成后跑翻译器；升级失败记事件后结束。
pub async fn run(on_upgrade: OnUpgrade, plan: Plan) {
    let upgraded = match on_upgrade.await {
        Ok(upgraded) => upgraded,
        Err(e) => {
            let session = Session::from_plan(&plan);
            let detail = format!("客户端 WebSocket 升级失败：{e}");
            log_event(&session, "dictation_stream_error", detail);
            return;
        }
    };
    let client: Box<dyn IoStream> = Box::new(TokioIo::new(upgraded));
    if let Err(e) = run_io(client, plan).await {
        eprintln!("[server] dictation 翻译器结束：{e}");
    }
}

/// 翻译器入口：测试可直接传 `tokio::io::duplex` 或 TCP 一侧。
pub(crate) async fn run_io(client: Box<dyn IoStream>, mut plan: Plan) -> Result<(), String> {
    let result = run_io_inner(client, &mut plan).await;
    if let Err(e) = &result {
        let session = Session::from_plan(&plan);
        log_event(&session, "dictation_stream_error", e.clone());
    }
    result
}

async fn run_io_inner(mut client: Box<dyn IoStream>, plan: &mut Plan) -> Result<(), String> {
    let mut cio = ClientIo::new(client.as_mut());
    let Some(start_value) = wait_session_start(&mut cio).await? else {
        return Ok(());
    };
    let start = parse_start(&start_value);
    let mut seq = 0u64;
    let upstream = plan.upstream.take();
    let reason = plan.upstream_error.clone();
    let reason = reason.unwrap_or_else(|| "上游流式连接未建立".to_string());
    let session = Session::from_plan(plan);
    let Some(conn) = upstream else {
        return run_buffered(&mut cio, &session, &start, &mut seq, reason).await;
    };
    run_streaming(&mut cio, &session, &start, conn, &mut seq).await
}

/// 客户端一侧的流 + 帧读取器（减少跨函数参数、统一控制帧回复）。
struct ClientIo<'a> {
    stream: &'a mut dyn IoStream,
    reader: FrameStream,
}

impl<'a> ClientIo<'a> {
    fn new(stream: &'a mut dyn IoStream) -> Self {
        Self {
            stream,
            reader: FrameStream::new(Vec::new()),
        }
    }
    async fn read(&mut self) -> Result<Option<WsMessage>, String> {
        read_message(&mut self.reader, &mut *self.stream).await
    }
    async fn send(&mut self, text: &str) -> Result<(), String> {
        write_text(&mut *self.stream, text, false).await
    }
    async fn pong(&mut self, payload: &[u8]) {
        let _ = write_frame(&mut *self.stream, WS_OP_PONG, payload, false).await;
    }
    async fn close(&mut self) {
        let _ = write_close(&mut *self.stream, false).await;
    }
}

async fn emit(cio: &mut ClientIo<'_>, seq: &mut u64, mut ev: Value) -> Result<(), String> {
    *seq += 1;
    if let Some(obj) = ev.as_object_mut() {
        obj.insert("sequence_no".to_string(), json!(*seq));
    }
    cio.send(&ev.to_string()).await
}

fn session_view(session_id: &str, status: &str, provider: &str, delivery: &str) -> Value {
    json!({"session_id": session_id, "status": status, "config": {"provider_mode": provider, "transcript_delivery_mode": delivery, "session_asset_mode": "none"}})
}

fn session_started(session_id: &str, provider: &str, delivery: &str) -> Value {
    json!({"type": "session.started", "frame_rtt_supported": false, "session": session_view(session_id, "active", provider, delivery)})
}

fn session_closed(session_id: &str, provider: &str, delivery: &str) -> Value {
    json!({"type": "session.updated", "session": session_view(session_id, "closed", provider, delivery)})
}

// ---- 会话参数解析 ----

struct StartConfig {
    sample_rate_hz: u32,
    segment: bool,
    language: Option<String>,
    silence_ms: u64,
    session_id: String,
    max_buffer_bytes: usize,
}

impl StartConfig {
    /// 索引 0 = `final_only`（`segment == false`），索引 1 = `segment`。
    fn delivery(&self) -> &'static str {
        ["final_only", "segment"][usize::from(self.segment)]
    }
}

fn normalize_language(raw: &str) -> Option<String> {
    let primary = raw.trim().split('-').next().unwrap_or("");
    if primary.len() != 2 || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(primary.to_ascii_lowercase())
}

fn parse_start(value: &Value) -> StartConfig {
    let config = value.get("config").and_then(Value::as_object);
    let number = |key: &str| config.and_then(|c| c.get(key)).and_then(Value::as_u64);
    let text = |key: &str| config.and_then(|c| c.get(key)).and_then(Value::as_str);
    let vad = config.and_then(|c| c.get("vad"));
    let vad_ms = vad.and_then(|v| v.get("silence_duration_ms"));
    let buffer_limit = number("max_buffer_size_bytes").filter(|v| *v > 0);
    let raw_id = value.get("dictation_session_id");
    let session_id = raw_id.and_then(Value::as_str).map(str::trim);
    let session_id = session_id
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("ds-{}-{}", std::process::id(), next_seq(&SESSION_SEQ)));
    let silence_ms = vad_ms.and_then(Value::as_u64).unwrap_or(500);
    let silence_ms = silence_ms.min(MAX_SILENCE_MS);
    StartConfig {
        sample_rate_hz: number("sample_rate_hz")
            .filter(|v| SAMPLE_RATE_RANGE.contains(v))
            .map_or(24000, |v| v as u32),
        segment: text("transcript_delivery_mode") != Some("final_only"),
        language: text("language").and_then(normalize_language),
        silence_ms,
        session_id,
        max_buffer_bytes: buffer_limit
            .map(|v| v.min(MAX_BUFFER_BYTES as u64) as usize)
            .unwrap_or(DEFAULT_BUFFER_BYTES),
    }
}

async fn reply_pong(stream: &mut dyn IoStream, payload: &[u8], mask: bool) {
    let _ = write_frame(stream, WS_OP_PONG, payload, mask).await;
}

async fn wait_session_start(cio: &mut ClientIo<'_>) -> Result<Option<Value>, String> {
    loop {
        match cio.read().await? {
            None | Some(WsMessage::Close) => return Ok(None),
            Some(WsMessage::Ping(payload)) => cio.pong(&payload).await,
            Some(WsMessage::Pong(_)) | Some(WsMessage::Binary(_)) => {}
            Some(WsMessage::Text(text)) => {
                if let Ok(value) = serde_json::from_str::<Value>(&text)
                    && value.get("type").and_then(Value::as_str) == Some("session.start")
                {
                    return Ok(Some(value));
                }
            }
        }
    }
}

// ---- 流式模式 ----

#[derive(Default)]
struct Utterance {
    text: String,
    revision: u64,
    sent_partial: bool,
    finalized: bool,
}

#[derive(Default)]
struct StreamCtx {
    segment: bool,
    utterances: HashMap<String, Utterance>,
    audio_pending: bool,
    received_committed: bool,
    client_sent_audio: bool,
    next_utt: u64,
    last_item: Option<String>,
}

impl StreamCtx {
    fn resolve_item(&mut self, ev: &Value) -> String {
        let id = ev.get("item_id").and_then(Value::as_str);
        if let Some(id) = id.filter(|s| !s.is_empty()) {
            self.last_item = Some(id.to_string());
            return id.to_string();
        }
        if let Some(id) = &self.last_item {
            return id.clone();
        }
        self.next_utt += 1;
        let id = format!("utt-{}", self.next_utt);
        self.last_item = Some(id.clone());
        id
    }
}

enum UpOutcome {
    Continue,
    Fatal,
}

fn build_session_update(model: &str, language: Option<&str>, silence_ms: u64) -> Value {
    let mut transcription = json!({"model": model});
    if let Some(lang) = language {
        transcription["language"] = json!(lang);
    }
    json!({"type": "session.update", "session": {"type": "transcription", "audio": {"input": {
        "format": {"type": "audio/pcm", "rate": 24000},
        "transcription": transcription,
        "turn_detection": {"type": "server_vad", "threshold": 0.5, "prefix_padding_ms": 300, "silence_duration_ms": silence_ms},
    }}}})
}

fn err_str<'a>(err: &'a Value, key: &str) -> Option<&'a str> {
    let v = err.get(key)?.as_str()?;
    (!v.is_empty()).then_some(v)
}

fn error_fields(err: &Value) -> (String, String) {
    let pick = |key: &str| err.get(key)?.as_str().filter(|s| !s.is_empty());
    let code = pick("code").or_else(|| pick("type"));
    let code = code.unwrap_or("upstream_error");
    let message = pick("message").unwrap_or("上游返回错误");
    (code.to_string(), message.to_string())
}

enum SetupOutcome {
    Updated,
    Rejected(Value),
}

async fn wait_session_updated(
    reader: &mut FrameStream,
    stream: &mut dyn IoStream,
) -> Result<SetupOutcome, String> {
    loop {
        match read_message(reader, stream).await? {
            None | Some(WsMessage::Close) => {
                return Err("上游在 session.updated 前断开".to_string());
            }
            Some(WsMessage::Ping(payload)) => reply_pong(stream, &payload, true).await,
            Some(WsMessage::Pong(_)) | Some(WsMessage::Binary(_)) => {}
            Some(WsMessage::Text(text)) => {
                let Ok(ev) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                match ev.get("type").and_then(Value::as_str) {
                    Some("session.updated") => return Ok(SetupOutcome::Updated),
                    Some("error") => {
                        let err = ev.get("error").cloned().unwrap_or(Value::Null);
                        return Ok(SetupOutcome::Rejected(err));
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn run_streaming(
    cio: &mut ClientIo<'_>,
    session: &Session,
    start: &StartConfig,
    conn: UpstreamConn,
    seq: &mut u64,
) -> Result<(), String> {
    let UpstreamConn {
        mut stream,
        leftover,
    } = conn;
    let mut up_reader = FrameStream::new(leftover);
    let model = dictation_model(&session.up);
    let update = build_session_update(&model, start.language.as_deref(), start.silence_ms);
    let downgrade = match write_text(stream.as_mut(), &update.to_string(), true).await {
        Err(e) => Some(format!("写入上游 session.update 失败：{e}")),
        Ok(()) => {
            let updated = wait_session_updated(&mut up_reader, stream.as_mut());
            match tokio::time::timeout(SETUP_TIMEOUT, updated).await {
                Ok(Ok(SetupOutcome::Updated)) | Err(_) => None,
                Ok(Ok(SetupOutcome::Rejected(err))) => {
                    let (code, message) = error_fields(&err);
                    Some(format!("上游拒绝 session.update（{code}）：{message}"))
                }
                Ok(Err(e)) => Some(format!("等待上游 session.updated 失败：{e}")),
            }
        }
    };
    if let Some(reason) = downgrade {
        let _ = write_close(stream.as_mut(), true).await;
        drop(stream);
        return run_buffered(cio, session, start, seq, reason).await;
    }
    let started = session_started(&start.session_id, "streaming_sse", start.delivery());
    emit(cio, seq, started).await?;
    let mut ctx = StreamCtx {
        segment: start.segment,
        ..StreamCtx::default()
    };
    loop {
        tokio::select! {
            msg = cio.read() => match msg {
                Ok(Some(WsMessage::Text(text))) => {
                    if handle_client_text(&text, stream.as_mut(), &mut ctx, start).await? == ClientAction::Close {
                        return close_phase(cio, stream.as_mut(), &mut up_reader, &mut ctx, start, seq, session.close_timeout).await;
                    }
                }
                Ok(Some(WsMessage::Ping(payload))) => cio.pong(&payload).await,
                Ok(Some(WsMessage::Pong(_))) | Ok(Some(WsMessage::Binary(_))) => {}
                Ok(Some(WsMessage::Close)) | Ok(None) | Err(_) => {
                    let _ = write_close(stream.as_mut(), true).await;
                    return Ok(());
                }
            },
            msg = read_message(&mut up_reader, stream.as_mut()) => match msg {
                Ok(Some(WsMessage::Text(text))) => {
                    if let Ok(ev) = serde_json::from_str::<Value>(&text) {
                        let outcome = handle_upstream_event(&ev, &mut ctx, cio, seq).await?;
                        if matches!(outcome, UpOutcome::Fatal) {
                            let _ = write_close(stream.as_mut(), true).await;
                            cio.close().await;
                            return Err("上游返回 error 事件".to_string());
                        }
                    }
                }
                Ok(Some(WsMessage::Ping(payload))) => reply_pong(stream.as_mut(), &payload, true).await,
                Ok(Some(WsMessage::Pong(_))) | Ok(Some(WsMessage::Binary(_))) => {}
                Ok(Some(WsMessage::Close)) | Ok(None) | Err(_) => {
                    let event = json!({"type": "session.error", "fatal": true, "error": {"code": "upstream_closed", "message": "上游听写连接已断开", "retryable": true}});
                    let _ = emit(cio, seq, event).await;
                    cio.close().await;
                    return Err("上游听写连接已断开".to_string());
                }
            },
        }
    }
}

#[derive(PartialEq, Eq)]
enum ClientAction {
    Continue,
    Close,
}

async fn handle_client_text(
    text: &str,
    stream: &mut dyn IoStream,
    ctx: &mut StreamCtx,
    start: &StartConfig,
) -> Result<ClientAction, String> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Ok(ClientAction::Continue);
    };
    match value.get("type").and_then(Value::as_str) {
        Some("session.close") => Ok(ClientAction::Close),
        Some("audio.append") => {
            let audio = value.get("audio").and_then(Value::as_str);
            if let Some(audio) = audio.filter(|s| !s.is_empty())
                && let Some(payload) = encode_audio(audio, start.sample_rate_hz)
            {
                let append = json!({"type": "input_audio_buffer.append", "audio": payload});
                write_text(stream, &append.to_string(), true).await?;
                ctx.audio_pending = true;
                ctx.client_sent_audio = true;
            }
            Ok(ClientAction::Continue)
        }
        _ => Ok(ClientAction::Continue),
    }
}

async fn handle_upstream_event(
    ev: &Value,
    ctx: &mut StreamCtx,
    cio: &mut ClientIo<'_>,
    seq: &mut u64,
) -> Result<UpOutcome, String> {
    let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "input_audio_buffer.speech_started" => {
            let id = ctx.resolve_item(ev);
            ctx.utterances.entry(id.clone()).or_default();
            let event = json!({"type": "speech.started", "utterance_id": id});
            emit(cio, seq, event).await?;
        }
        "input_audio_buffer.speech_stopped" => {
            let id = ctx.resolve_item(ev);
            ctx.audio_pending = false;
            let event = json!({"type": "speech.stopped", "utterance_id": id});
            emit(cio, seq, event).await?;
        }
        "input_audio_buffer.committed" => {
            ctx.audio_pending = false;
            ctx.received_committed = true;
        }
        "conversation.item.input_audio_transcription.delta" => {
            let id = ctx.resolve_item(ev);
            let delta = ev.get("delta").and_then(Value::as_str).unwrap_or("");
            let segment = ctx.segment;
            let (revision, text) = {
                let utt = ctx.utterances.entry(id.clone()).or_default();
                utt.text.push_str(delta);
                utt.revision += 1;
                utt.sent_partial |= segment;
                (utt.revision, utt.text.clone())
            };
            let event = json!({"type": "transcript.delta", "utterance_id": id, "revision": revision, "text": text});
            emit(cio, seq, event).await?;
            if segment {
                let event = json!({"type": "transcript.segment", "utterance_id": id, "revision": revision, "text": text});
                emit(cio, seq, event).await?;
            }
        }
        "conversation.item.input_audio_transcription.completed" => {
            let id = ctx.resolve_item(ev);
            let transcript = ev.get("transcript").and_then(Value::as_str);
            let transcript = transcript.map(str::to_string);
            let (revision, text) = {
                let utt = ctx.utterances.entry(id.clone()).or_default();
                if let Some(t) = transcript {
                    utt.text = t;
                }
                utt.revision += 1;
                utt.finalized = true;
                (utt.revision, utt.text.clone())
            };
            let event = json!({"type": "transcript.final", "utterance_id": id, "revision": revision, "text": text});
            emit(cio, seq, event).await?;
        }
        "conversation.item.input_audio_transcription.failed" => {
            let id = ctx.resolve_item(ev);
            let err = ev.get("error").cloned().unwrap_or(Value::Null);
            let code = err_str(&err, "code").unwrap_or("transcription_failed");
            let message = err_str(&err, "message").unwrap_or("听写转写失败");
            ctx.utterances.entry(id.clone()).or_default().finalized = true;
            let event = json!({"type": "transcript.failed", "utterance_id": id, "error": {"code": code, "message": message, "retryable": false}});
            emit(cio, seq, event).await?;
        }
        "error" => {
            let err = ev.get("error").cloned().unwrap_or(Value::Null);
            let (code, message) = error_fields(&err);
            let event = json!({"type": "session.error", "fatal": true, "error": {"code": code, "message": message, "retryable": false}});
            emit(cio, seq, event).await?;
            return Ok(UpOutcome::Fatal);
        }
        _ => {}
    }
    Ok(UpOutcome::Continue)
}

async fn close_phase(
    cio: &mut ClientIo<'_>,
    stream: &mut dyn IoStream,
    up_reader: &mut FrameStream,
    ctx: &mut StreamCtx,
    start: &StartConfig,
    seq: &mut u64,
    deadline: Duration,
) -> Result<(), String> {
    let need_silence = ctx.audio_pending || !ctx.received_committed;
    if need_silence {
        let append = json!({"type": "input_audio_buffer.append", "audio": silence_pcm16_b64(start.silence_ms)});
        let _ = write_text(stream, &append.to_string(), true).await;
    }
    let mut settled = !need_silence;
    let deadline_at = Instant::now() + deadline;
    loop {
        let unfinished = ctx.utterances.values().any(|u| !u.finalized);
        if !unfinished && (!ctx.client_sent_audio || settled) {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep_until(deadline_at) => break,
            msg = cio.read() => match msg {
                Ok(Some(WsMessage::Ping(payload))) => cio.pong(&payload).await,
                Ok(Some(WsMessage::Pong(_))) | Ok(Some(WsMessage::Binary(_))) | Ok(Some(WsMessage::Text(_))) => {}
                Ok(Some(WsMessage::Close)) | Ok(None) | Err(_) => {
                    let _ = write_close(stream, true).await;
                    return Ok(());
                }
            },
            msg = read_message(up_reader, stream) => match msg {
                Ok(Some(WsMessage::Text(text))) => {
                    let Ok(ev) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
                    if kind == "input_audio_buffer.committed" || kind == "input_audio_buffer.speech_stopped" {
                        settled = true;
                    }
                    let outcome = handle_upstream_event(&ev, ctx, cio, seq).await?;
                    if matches!(outcome, UpOutcome::Fatal) {
                        let _ = write_close(stream, true).await;
                        cio.close().await;
                        return Err("上游返回 error 事件".to_string());
                    }
                }
                Ok(Some(WsMessage::Ping(payload))) => reply_pong(stream, &payload, true).await,
                Ok(Some(WsMessage::Pong(_))) | Ok(Some(WsMessage::Binary(_))) => {}
                Ok(Some(WsMessage::Close)) | Ok(None) | Err(_) => break,
            },
        }
    }
    finalize_open_utterances(ctx, cio, seq).await?;
    let closed = session_closed(&start.session_id, "streaming_sse", start.delivery());
    emit(cio, seq, closed).await?;
    let _ = write_close(stream, true).await;
    Ok(())
}

async fn finalize_open_utterances(
    ctx: &mut StreamCtx,
    cio: &mut ClientIo<'_>,
    seq: &mut u64,
) -> Result<(), String> {
    let mut ids: Vec<String> = ctx.utterances.keys().cloned().collect();
    ids.sort();
    for id in ids {
        let Some(utt) = ctx.utterances.get_mut(&id) else {
            continue;
        };
        if !utt.sent_partial || utt.finalized {
            continue;
        }
        utt.revision += 1;
        utt.finalized = true;
        let event = json!({"type": "transcript.final", "utterance_id": id, "revision": utt.revision, "text": utt.text});
        emit(cio, seq, event).await?;
    }
    Ok(())
}

fn encode_audio(audio: &str, sample_rate_hz: u32) -> Option<String> {
    if sample_rate_hz == 24000 {
        return Some(audio.to_string());
    }
    let raw = STANDARD.decode(audio).ok()?;
    let resampled = resample_pcm16_to_24k(&raw, sample_rate_hz);
    (!resampled.is_empty()).then(|| STANDARD.encode(resampled))
}

/// PCM16 单声道线性插值重采样到 24kHz；奇数尾字节丢弃；输出超过上限时丢弃该帧。
fn resample_pcm16_to_24k(bytes: &[u8], sample_rate: u32) -> Vec<u8> {
    let chunks = bytes.chunks_exact(2);
    let samples: Vec<i16> = chunks.map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    if sample_rate == 0 || samples.is_empty() {
        return Vec::new();
    }
    let in_len = samples.len();
    let out_len = in_len as u64 * 24000 / u64::from(sample_rate);
    let cap = in_len.saturating_mul(8).saturating_add(1024);
    let cap = cap.min(MAX_RESAMPLED_SAMPLES);
    if out_len > cap as u64 {
        return Vec::new();
    }
    let out_len = out_len as usize;
    let ratio = f64::from(sample_rate) / 24000.0;
    let mut out = Vec::with_capacity(out_len * 2);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = pos - idx as f64;
        let a = f64::from(samples[idx.min(in_len - 1)]);
        let b = f64::from(samples[(idx + 1).min(in_len - 1)]);
        let value = (a + (b - a) * frac)
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn silence_pcm16_b64(silence_ms: u64) -> String {
    let silence_ms = silence_ms.min(MAX_SILENCE_MS);
    let total_ms = silence_ms.saturating_add(150);
    let samples = (24000u64.saturating_mul(total_ms) / 1000) as usize;
    STANDARD.encode(vec![0u8; samples * 2])
}

// ---- 缓冲模式 ----

async fn run_buffered(
    cio: &mut ClientIo<'_>,
    session: &Session,
    start: &StartConfig,
    seq: &mut u64,
    fallback_reason: String,
) -> Result<(), String> {
    log_event(session, "dictation_fallback", fallback_reason);
    let started = session_started(&start.session_id, "buffered", "final_only");
    emit(cio, seq, started).await?;

    let cap = start.max_buffer_bytes.min(MAX_BUFFER_BYTES);
    let mut buffer: Vec<u8> = Vec::new();
    let mut overflow_logged = false;
    loop {
        match cio.read().await? {
            None | Some(WsMessage::Close) => return Ok(()),
            Some(WsMessage::Ping(payload)) => cio.pong(&payload).await,
            Some(WsMessage::Pong(_)) | Some(WsMessage::Binary(_)) => {}
            Some(WsMessage::Text(text)) => {
                let Ok(ev) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                match ev.get("type").and_then(Value::as_str) {
                    Some("audio.append") => {
                        let audio = ev.get("audio").and_then(Value::as_str);
                        let Some(audio) = audio.filter(|s| !s.is_empty()) else {
                            continue;
                        };
                        let Ok(raw) = STANDARD.decode(audio) else {
                            continue;
                        };
                        let room = cap.saturating_sub(buffer.len());
                        buffer.extend_from_slice(&raw[..raw.len().min(room)]);
                        if raw.len() > room && !overflow_logged {
                            overflow_logged = true;
                            let detail = format!("听写缓冲已达上限 {cap} 字节，超出部分已丢弃");
                            log_event(session, "dictation_stream_error", detail);
                        }
                    }
                    Some("session.close") => break,
                    _ => {}
                }
            }
        }
    }

    if buffer.is_empty() {
        let closed = session_closed(&start.session_id, "buffered", "final_only");
        emit(cio, seq, closed).await?;
        cio.close().await;
        return Ok(());
    }

    let wav = build_wav(&buffer, start.sample_rate_hz);
    let final_event = match dictation_transcribe(&session.up, start.language.as_deref(), &wav).await
    {
        Ok(text) => {
            json!({"type": "transcript.final", "utterance_id": "utt-1", "revision": 0, "text": text})
        }
        Err(message) => {
            json!({"type": "transcript.failed", "utterance_id": Value::Null, "error": {"code": "transcription_failed", "message": message, "retryable": false}})
        }
    };
    emit(cio, seq, final_event).await?;
    let closed = session_closed(&start.session_id, "buffered", "final_only");
    emit(cio, seq, closed).await?;
    cio.close().await;
    Ok(())
}

/// WAV 封装：44 字节 RIFF/WAVE/fmt PCM 16bit 单声道 + data。
fn build_wav(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&36u32.wrapping_add(data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&[16u8, 0, 0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&sample_rate.wrapping_mul(2).to_le_bytes());
    out.extend_from_slice(&[2u8, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
#[path = "dictation_translate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dictation_cancel_tests.rs"]
mod cancel_tests;
