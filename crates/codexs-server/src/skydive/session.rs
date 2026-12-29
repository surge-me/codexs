//! Skydive 会话主循环：等待数据通道打开、发 `session.created`、串行化触发 turn，
//! 分发客户端事件并处理关闭/断开。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use codexs_core::skydive_config::{AUDIO_ASR, AUDIO_NONE, SkydiveConfig};
use tokio::sync::{mpsc, oneshot};
use webrtc::data_channel::RTCDataChannel;
use webrtc::data_channel::data_channel_message::DataChannelMessage;

use crate::skydive::agent::{self, SessionInner, VoiceTurn, collect_command_results};
use crate::skydive::events::{self, ClientEvent, CommandResult, ParseError, SessionRestore};
use crate::skydive::executor;
use crate::skydive::model;
use crate::skydive::planner;
use crate::skydive::transport::AcceptedOffer;
use crate::state::{LogSink, RequestLog};

/// 等待数据通道出现/打开的单个超时（规格：15 秒）。
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(15);
/// 数据通道发送超时（超时按发送失败处理，结束会话并关 PC）。
pub(crate) const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// 发完 `session.closed` 后关 PeerConnection 前的等待（让 SCTP 把最后一帧真正发出去）。
const SESSION_CLOSE_GRACE: Duration = Duration::from_millis(150);
/// 语音句尾超时检查间隔（客户端句尾停发音频时靠它结束本句）。
const VOICE_POLL_INTERVAL: Duration = Duration::from_millis(100);
/// 数据通道入站消息缓冲。
const MESSAGE_CHANNEL_CAP: usize = 64;
/// 触发 turn 的队列容量（满时合并进 overflow）。
const TRIGGER_CHANNEL_CAP: usize = 4;
/// overflow 与单次 `computer.command.results` 保留的条数上限（超出丢最旧）。
const OVERFLOW_CAP: usize = 256;

/// 会话配置：主控配置、会话 ID、信令 `session.input` 首项文本、JSONL 日志句柄、
/// `session.created` 要回显的恢复信息与模型坐标空间尺寸（offer `session.context` 解析结果）。
pub struct SessionConfig {
    pub cfg: SkydiveConfig,
    pub session_id: String,
    pub initial_request: String,
    pub log: Option<Arc<LogSink>>,
    pub restore: SessionRestore,
    pub screen: (u32, u32),
    /// offer `session.context` 的 `inspect W×H`（客户端自用 inspect 图尺寸，仅诊断日志对照；
    /// 送检帧尺寸以解码帧为准）；缺失为 `None`。
    pub inspect: Option<(u32, u32)>,
}

/// 写一行 `skydive_v1_event` 风格日志：有 [`LogSink`] 时经统一写入器写 JSONL 文件与控制台，
/// 无句柄（打开失败）时回退到 stderr 输出 JSON 行。
pub(crate) fn log_skydive_event(log: Option<&LogSink>, event: &str, detail: String) {
    let mut entry = RequestLog::event(event, Some(detail));
    entry.host = "chatgpt.com".to_string();
    entry.method = "POST".to_string();
    entry.path = "/realtime/sd".to_string();
    entry.handler = Some("skydive_proxy".to_string());
    if let Some(sink) = log {
        sink.write(&entry);
        return;
    }
    match serde_json::to_string(&entry) {
        Ok(line) => eprintln!("{line}"),
        Err(_) => eprintln!("[skydive] {event}"),
    }
}

pub(crate) fn log_event(inner: &SessionInner, detail: String) {
    log_skydive_event(inner.log.as_deref(), "skydive_v1_event", detail);
}

pub(crate) struct TurnTrigger {
    pub(crate) results: Vec<CommandResult>,
    /// 语音轮次载荷：ASR 转写（`audio=asr`）或原始 WAV（`audio=native`）；`None` 表示文本/结果触发。
    pub(crate) voice: Option<VoiceTurn>,
}

/// 日志摘要截断（字符数）。
fn clip(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn result_line(result: &CommandResult) -> String {
    match &result.code {
        Some(code) => format!("{} {} [{}]", result.command_id, result.status, code),
        None => format!("{} {}", result.command_id, result.status),
    }
}

/// 单条已发命令的 planner 元数据：发送时的 directive_id、命令 kind 与回复文本（ink text1）。
#[derive(Clone, Debug)]
pub(crate) struct CommandMeta {
    pub(crate) directive: Option<String>,
    pub(crate) kind: String,
    pub(crate) reply: Option<String>,
}

/// 会话控制状态：用户输入世代（generation）、命令世代登记表、planner 与命令元数据。
///
/// 世代门：用户输入使世代 +1；`cmd_gen` 登记命令所属世代。
/// 命令结果回来时若 `gen < 当前世代` 判为过期（不写历史、不唤醒）；无登记视为不过期。
#[derive(Default)]
pub(crate) struct SessionControl {
    generation: AtomicU64,
    pub(crate) cmd_gen: Mutex<HashMap<String, u64>>,
    pub(crate) planner: Option<Arc<planner::Planner>>,
    command_meta: Mutex<HashMap<String, CommandMeta>>,
}

impl SessionControl {
    pub(crate) fn with_planner(planner: Option<Arc<planner::Planner>>) -> Self {
        Self {
            planner,
            ..Self::default()
        }
    }

    /// 用户输入使世代 +1，返回新世代。
    pub(crate) fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub(crate) fn register_command_gen(&self, id: &str, generation: u64) {
        lock(&self.cmd_gen).insert(id.to_string(), generation);
    }

    /// 发命令时记录 planner 所属 directive（`planner.directive_id()`）与 kind/reply 文本。
    pub(crate) fn register_command(&self, id: &str, kind: &str, reply: Option<&str>) {
        let Some(planner) = self.planner.as_ref() else {
            return;
        };
        let directive = planner.directive_id();
        lock(&self.command_meta).insert(
            id.to_string(),
            CommandMeta {
                directive,
                kind: kind.to_string(),
                reply: reply.map(str::to_owned),
            },
        );
    }

    pub(crate) fn take_command_meta(&self, id: &str) -> Option<CommandMeta> {
        lock(&self.command_meta).remove(id)
    }

    pub(crate) fn is_stale(&self, generation: u64) -> bool {
        generation < self.current_generation()
    }
}

/// 带 [`SEND_TIMEOUT`] 超时的数据通道文本发送；超时或底层失败均返回 `Err`。
pub(crate) async fn send_text_timeout(dc: &RTCDataChannel, text: String) -> Result<(), String> {
    match tokio::time::timeout(SEND_TIMEOUT, dc.send_text(text)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("Skydive 数据通道发送失败：{error}")),
        Err(_) => Err(format!(
            "Skydive 数据通道发送超时（{} 秒）",
            SEND_TIMEOUT.as_secs()
        )),
    }
}

/// 把触发送进队列；队列满时并入 overflow（去掉 `output`、最多保留 [`OVERFLOW_CAP`] 条，
/// 超出丢最旧并记日志），由 worker 在下一轮合并。语音触发在队列满时直接丢弃并记日志
/// （不并入 overflow：overflow 只承载命令结果）。
pub(crate) fn push_trigger(
    tx: &mpsc::Sender<TurnTrigger>,
    overflow: &Mutex<Option<Vec<CommandResult>>>,
    log: Option<&LogSink>,
    results: Vec<CommandResult>,
    voice: Option<VoiceTurn>,
) {
    match tx.try_send(TurnTrigger { results, voice }) {
        Ok(()) => {}
        Err(mpsc::error::TrySendError::Full(TurnTrigger { mut results, voice })) => {
            if voice.is_some() {
                log_skydive_event(
                    log,
                    "skydive_v1_event",
                    "turn_trigger_overflow_dropped voice=true".to_string(),
                );
                return;
            }
            for result in &mut results {
                result.output = None;
            }
            let mut dropped = 0usize;
            {
                let mut slot = lock(overflow);
                match slot.as_mut() {
                    Some(pending) => pending.extend(results),
                    None => *slot = Some(results),
                }
                if let Some(pending) = slot.as_mut()
                    && pending.len() > OVERFLOW_CAP
                {
                    let excess = pending.len() - OVERFLOW_CAP;
                    pending.drain(..excess);
                    dropped = excess;
                }
            }
            if dropped > 0 {
                log_skydive_event(
                    log,
                    "skydive_v1_event",
                    format!("turn_trigger_overflow_dropped count={dropped} cap={OVERFLOW_CAP}"),
                );
            }
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {}
    }
}

/// 合并待处理语音载荷：多条 `Transcript` 按到达顺序用空格拼接（上一轮未结束时用户说的话不丢）；
/// `Wav`（`audio=native`）不与文本拼接，取最新载荷。
fn merge_voice(pending: &mut Option<VoiceTurn>, extra: Option<VoiceTurn>) {
    let Some(extra) = extra else {
        return;
    };
    match (pending.as_mut(), extra) {
        (Some(VoiceTurn::Transcript(text)), VoiceTurn::Transcript(more)) => {
            if !text.is_empty() && !more.is_empty() {
                text.push(' ');
            }
            text.push_str(&more);
        }
        (_, extra) => *pending = Some(extra),
    }
}

/// 单个 turn worker：串行调用 `agent::run_turn`；运行期间到达的触发合并为
/// 一轮（request 已在 `SessionInner.request` 里取最新，results 累积，语音载荷按 [`merge_voice`] 合并）。
async fn run_worker(
    inner: Arc<SessionInner>,
    host: Arc<executor::SessionHost>,
    mut rx: mpsc::Receiver<TurnTrigger>,
    overflow: Arc<Mutex<Option<Vec<CommandResult>>>>,
    fail_tx: oneshot::Sender<()>,
) {
    loop {
        let Some(first) = rx.recv().await else {
            break;
        };
        let mut results = first.results;
        let mut voice = first.voice;
        loop {
            while let Ok(extra) = rx.try_recv() {
                results.extend(extra.results);
                merge_voice(&mut voice, extra.voice);
            }
            if let Some(mut pending) = lock(&overflow).take() {
                results.append(&mut pending);
            }
            let batch = std::mem::take(&mut results);
            if let Err(error) = agent::run_turn(&inner, host.as_ref(), batch, voice).await {
                log_event(&inner, format!("turn_failed: {error}"));
                let _ = fail_tx.send(());
                return;
            }
            voice = None;
            let mut more = false;
            while let Ok(extra) = rx.try_recv() {
                results.extend(extra.results);
                merge_voice(&mut voice, extra.voice);
                more = true;
            }
            if let Some(mut pending) = lock(&overflow).take() {
                results.append(&mut pending);
                more = true;
            }
            if !more {
                break;
            }
        }
    }
}

/// 会话主任务：信令成功后由 `tokio::spawn` 启动。
pub async fn run(config: SessionConfig, accepted: AcceptedOffer) {
    let SessionConfig {
        cfg,
        session_id,
        initial_request,
        log,
        restore,
        screen,
        inspect,
    } = config;
    let AcceptedOffer {
        pc,
        dc,
        open_rx,
        media,
        clock,
        mut closed_rx,
        ..
    } = accepted;

    let (msg_tx, mut msg_rx) = mpsc::channel::<DataChannelMessage>(MESSAGE_CHANNEL_CAP);
    dc.on_message(Box::new(move |message: DataChannelMessage| {
        let msg_tx = msg_tx.clone();
        Box::pin(async move {
            let _ = msg_tx.send(message).await;
        })
    }));
    let (close_tx, mut close_rx) = mpsc::channel::<()>(1);
    dc.on_close(Box::new(move || {
        let close_tx = close_tx.clone();
        Box::pin(async move {
            let _ = close_tx.send(()).await;
        })
    }));

    match tokio::time::timeout(CHANNEL_TIMEOUT, open_rx).await {
        Ok(Ok(())) => {}
        _ => {
            // 诊断：通道未打开时记录 ICE/DTLS/SCTP 状态，区分「ICE 没通」与「SCTP 没建起来」。
            let sctp = pc.sctp();
            log_skydive_event(
                log.as_deref(),
                "skydive_v1_event",
                format!(
                    "data_channel_open_timeout pc={:?} ice={:?} signaling={:?} dtls={:?} sctp={:?}",
                    pc.connection_state(),
                    pc.ice_connection_state(),
                    pc.signaling_state(),
                    sctp.transport().state(),
                    sctp.state(),
                ),
            );
            let _ = pc.close().await;
            return;
        }
    }
    if send_text_timeout(&dc, events::session_created(&session_id, &restore))
        .await
        .is_err()
    {
        log_skydive_event(
            log.as_deref(),
            "skydive_v1_event",
            "session_created_send_failed".to_string(),
        );
        let _ = pc.close().await;
        return;
    }

    let session_context = executor::session_context_text(screen, inspect);
    let goal = initial_request.trim();
    let planner = planner::Planner::new(
        cfg.planner.clone(),
        session_context.clone(),
        (!goal.is_empty()).then(|| goal.to_string()),
    )
    .map(Arc::new);
    let control = Arc::new(SessionControl::with_planner(planner.clone()));
    let inner = Arc::new(SessionInner::new(
        cfg,
        session_id,
        initial_request,
        media,
        dc.clone(),
        log,
        screen,
        inspect,
        clock,
        control,
    ));
    let (trigger_tx, trigger_rx) = mpsc::channel::<TurnTrigger>(TRIGGER_CHANNEL_CAP);
    let overflow = Arc::new(Mutex::new(None::<Vec<CommandResult>>));
    let (fail_tx, mut fail_rx) = oneshot::channel::<()>();
    // 会话 ready 后启动 planner 后台循环与帧 watcher（`[Planner]` 文本由 host 注入执行器）。
    let host = Arc::new(executor::SessionHost::new(
        inner.clone(),
        trigger_tx.clone(),
        overflow.clone(),
        session_context,
        planner.clone(),
    ));
    let worker_inner = inner.clone();
    let worker_host = host.clone();
    let worker_overflow = overflow.clone();
    let worker = tokio::spawn(async move {
        run_worker(
            worker_inner,
            worker_host,
            trigger_rx,
            worker_overflow,
            fail_tx,
        )
        .await;
    });
    let planner_task = planner.as_ref().map(|planner| {
        let planner = planner.clone();
        let host: Arc<dyn planner::PlannerHost> = host.clone();
        tokio::spawn(async move {
            let _ = planner.run(host).await;
        })
    });
    let frame_task = planner
        .as_ref()
        .map(|planner| executor::spawn_frame_watcher(planner.clone(), inner.media.clone()));
    // 语音输入：客户端只把麦克风音频送到 WebRTC 音频轨（无语音事件），由媒体层 VAD 检测句尾后通知这里；
    // watcher 立刻取走本句 WAV 并做 ASR（与正在跑的 turn 并行，不占 turn worker），再把转写当语音载荷入队。
    let voice_inner = inner.clone();
    let voice_tx = trigger_tx.clone();
    let voice_overflow = overflow.clone();
    let voice_host = host.clone();
    let voice_planner = planner.clone();
    // 诊断开关：设置该环境变量时把空转写的 WAV 落盘（默认关闭，不影响正常路径）。
    let voice_dump_dir = std::env::var("SKYDIVE_VOICE_DUMP_DIR").ok();
    let voice_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(VOICE_POLL_INTERVAL);
        loop {
            tokio::select! {
                _ = voice_inner.media.voice_notified() => {}
                _ = ticker.tick() => voice_inner.media.poll_voice_timeout(),
            }
            while let Some(utterance) = voice_inner.media.take_voice_utterance() {
                log_skydive_event(
                    voice_inner.log.as_deref(),
                    "skydive_v1_event",
                    format!(
                        "voice_utterance samples={} duration_ms={} speech_rms={}",
                        utterance.samples, utterance.duration_ms, utterance.speech_rms
                    ),
                );
                if voice_inner.cfg.audio == AUDIO_NONE {
                    voice_inner.media.clear_audio();
                    log_skydive_event(
                        voice_inner.log.as_deref(),
                        "skydive_v1_event",
                        "voice_ignored audio=none".to_string(),
                    );
                    continue;
                }
                let Some(wav) = voice_inner.media.take_audio_wav() else {
                    log_skydive_event(
                        voice_inner.log.as_deref(),
                        "skydive_v1_event",
                        "voice_audio_short".to_string(),
                    );
                    continue;
                };
                let turn = if voice_inner.cfg.audio == AUDIO_ASR {
                    let wav_ms = (wav.len().saturating_sub(44) / 2) as u64 * 1000 / 48_000;
                    log_skydive_event(
                        voice_inner.log.as_deref(),
                        "skydive_v1_event",
                        format!("voice_asr wav_bytes={} wav_ms={wav_ms}", wav.len()),
                    );
                    match model::transcribe_wav(&voice_inner.cfg.asr, &wav).await {
                        Ok(text) => {
                            let text = text.trim().to_string();
                            if text.is_empty() {
                                if let Some(dir) = &voice_dump_dir {
                                    let stamp = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_millis())
                                        .unwrap_or(0);
                                    let path = std::path::Path::new(dir)
                                        .join(format!("voice_empty_{stamp}.wav"));
                                    let _ = std::fs::write(&path, &wav);
                                }
                                log_skydive_event(
                                    voice_inner.log.as_deref(),
                                    "skydive_v1_event",
                                    "voice_transcript_empty".to_string(),
                                );
                                continue;
                            }
                            log_skydive_event(
                                voice_inner.log.as_deref(),
                                "skydive_v1_event",
                                format!("voice_transcript: {}", clip(&text, 500)),
                            );
                            if let Some(planner) = &voice_planner {
                                planner.submit_text(voice_host.as_ref(), &text);
                                continue;
                            }
                            voice_inner.control.bump_generation();
                            VoiceTurn::Transcript(text)
                        }
                        Err(error) => {
                            log_skydive_event(
                                voice_inner.log.as_deref(),
                                "skydive_v1_event",
                                format!("asr_error: {}", clip(&error, 500)),
                            );
                            continue;
                        }
                    }
                } else {
                    voice_inner.control.bump_generation();
                    VoiceTurn::Wav(wav)
                };
                push_trigger(
                    &voice_tx,
                    &voice_overflow,
                    voice_inner.log.as_deref(),
                    Vec::new(),
                    Some(turn),
                );
            }
        }
    });

    loop {
        tokio::select! {
            maybe = msg_rx.recv() => {
                let Some(message) = maybe else { break; };
                if !message.is_string {
                    log_event(&inner, "binary_message".to_string());
                    continue;
                }
                let Ok(text) = std::str::from_utf8(&message.data) else {
                    log_event(&inner, "invalid_json".to_string());
                    continue;
                };
                match events::parse_client_event(text) {
                    Ok(ClientEvent::InputTextAppend { event_id, text, source }) => {
                        // 逆向补证 §4：input.text.append 的 event_id 登记在客户端待确认表，
                        // 回执必须带 `submission_id == client_event_id`，否则客户端报
                        // `Skydive input receipt did not match its submission.`。
                        if let Some(id) = &event_id
                            && send_text_timeout(&dc, events::input_accepted(id, Some(id)))
                                .await
                                .is_err()
                        {
                            break;
                        }
                        log_event(&inner, format!("input.text.append source={}", source.as_deref().unwrap_or("-")));
                        if let Some(planner) = &planner {
                            planner.submit_text(host.as_ref(), &text);
                        } else {
                            lock(&inner.history).push_user(text.clone());
                            inner.control.bump_generation();
                            *lock(&inner.request) = text;
                            push_trigger(&trigger_tx, &overflow, inner.log.as_deref(), Vec::new(), None);
                        }
                    }
                    Ok(ClientEvent::InputAppend { event_id, .. }) => {
                        // 结构化 input.append 是否登记待确认表未证实（unverified），按未命中口径
                        // 不带 submission_id 回执。
                        if let Some(id) = &event_id
                            && send_text_timeout(&dc, events::input_accepted(id, None))
                                .await
                                .is_err()
                        {
                            break;
                        }
                        log_event(&inner, "input.append".to_string());
                    }
                    Ok(ClientEvent::CommandResults { mut results, .. }) => {
                        let total = results.len();
                        if total > OVERFLOW_CAP {
                            let dropped = total - OVERFLOW_CAP;
                            results.drain(..dropped);
                            log_event(&inner, format!("computer.command.results truncated dropped={dropped} kept={OVERFLOW_CAP}"));
                        }
                        // 结果过滤：世代门丢弃过期结果；回复气泡只记历史；动作候选组只保留命中条
                        // 或整组未命中的一条 skipped（见 [`collect_command_results`]）。
                        let (kept, wakes_model) = collect_command_results(
                            inner.log.as_deref(),
                            &inner.control,
                            Some(host.as_ref() as &dyn planner::PlannerHost),
                            &inner.history,
                            &inner.display_only,
                            &inner.candidates,
                            &results,
                        );
                        // 日志带每条结果的 `command_id status [code]`（最多 400 字符），便于核对客户端执行结果。
                        let joined: String = results
                            .iter()
                            .map(result_line)
                            .collect::<Vec<_>>()
                            .join("; ")
                            .chars()
                            .take(400)
                            .collect();
                            log_event(&inner, format!("computer.command.results count={} wakes_model={wakes_model} [{joined}]", results.len()));
                        if wakes_model {
                            push_trigger(
                                &trigger_tx,
                                &overflow,
                                inner.log.as_deref(),
                                kept,
                                None,
                            );
                        }
                    }
                    Ok(ClientEvent::SessionClose { .. }) => {
                        let _ = send_text_timeout(
                            &dc,
                            events::session_closed("server_closed"),
                        )
                        .await;
                        log_event(&inner, "session.close".to_string());
                        // 先停掉 turn worker、语音 watcher 与 planner 任务：宽限期内不再发出晚于 `session.closed` 的事件。
                        voice_task.abort();
                        worker.abort();
                        if let Some(task) = &planner_task {
                            task.abort();
                        }
                        if let Some(task) = &frame_task {
                            task.abort();
                        }
                        // 等 `session.closed` 真正出队再关 PeerConnection：webrtc-sctp 的 `write_sctp`
                        // 只入队即返回，立即 `pc.close()` 会在负载下丢包（E2E 偶发等不到 `session.closed`）。
                        tokio::time::sleep(SESSION_CLOSE_GRACE).await;
                        break;
                    }
                    Ok(ClientEvent::AudioClear) => {
                        inner.media.clear_audio();
                        log_event(&inner, "audio_clear".to_string());
                    }
                    Ok(ClientEvent::ToolResultSubmit { call_id, status, .. }) => {
                        log_event(&inner, format!("tool.result.submit call_id={call_id} status={status}"));
                    }
                    Ok(ClientEvent::TelemetryReport { records }) => {
                        let preview: String = serde_json::Value::Array(records.clone())
                            .to_string()
                            .chars()
                            .take(400)
                            .collect();
                            log_event(&inner, format!("telemetry.report records={} body={preview}", records.len()));
                    }
                    Ok(ClientEvent::ClientError {
                        code,
                        command_id,
                        message,
                    }) => {
                        let text = |value: Option<String>| {
                            value
                                .map(|text| text.chars().take(400).collect::<String>())
                                .unwrap_or_default()
                        };
                        log_event(&inner, format!("client.error code={} command_id={} message={}", text(code), text(command_id), text(message)));
                    }
                    Ok(ClientEvent::Other { kind }) => {
                        if kind == "input.accepted"
                            || kind == "computer.label.updated"
                            || kind == "computer.confirm.cancel"
                        {
                            executor::handle_planner_event(
                                &inner.control,
                                Some(host.as_ref() as &dyn planner::PlannerHost),
                                &kind,
                                text,
                            );
                        }
                        // 带上截断后的原始 JSON：`computer.input.nack` 等未支持事件的 payload 是排查客户端
                        // 卡住（「An action was blocked」/ nack 洪泛）的唯一线索。
                        log_event(&inner, format!("unsupported_event type={kind} raw={}", clip(text, 200)));
                    }
                    Err(ParseError::TooLarge) => {
                        log_event(&inner, "too_large".to_string());
                    }
                    Err(ParseError::InvalidJson) => {
                        log_event(&inner, "invalid_json".to_string());
                    }
                    Err(ParseError::InvalidEvent(reason)) => {
                        log_event(&inner, format!("invalid_event reason={reason}"));
                    }
                }
            }
            _ = executor::wait_planner_release(planner.as_ref()) => {
                // 等价 freefall `backend.release_inputs()`：作废旧世代（在途命令结果作废、
                // 执行器未发的动作被世代门挡下）、清待发命令候选与待喂给模型的结果，并发 `computer.release`。
                executor::perform_release(&inner, &overflow);
            }
            changed = closed_rx.changed() => {
                if changed.is_err() || *closed_rx.borrow() {
                    break;
                }
            }
            _ = close_rx.recv() => {
                break;
            }
            _ = &mut fail_rx => {
                break;
            }
        }
    }

    drop(trigger_tx);
    voice_task.abort();
    worker.abort();
    if let Some(task) = &planner_task {
        task.abort();
    }
    if let Some(task) = &frame_task {
        task.abort();
    }
    let _ = pc.close().await;
    let stats = inner.media.stats();
    let (rtcp_reads, rtcp_packets, rtcp_probe) = inner.clock.rtcp_probe();
    log_skydive_event(
        inner.log.as_deref(),
        "skydive_v1_session",
        format!(
            "session_id={} turns={} commands={} frames={} frames_stored={} audio_samples={} audio_packets={} voice_utterances={} decode_errors={} dropped_packets={} rtp_frames={} sr={} rtp_probe=[{}] rtcp_reads={rtcp_reads} rtcp_packets={rtcp_packets} rtcp_probe=[{}]",
            inner.session_id,
            inner.turns.load(Ordering::Relaxed),
            inner.commands.load(Ordering::Relaxed),
            stats.frames_decoded,
            stats.frames_stored,
            stats.audio_samples,
            stats.audio_packets,
            stats.voice_utterances,
            stats.decode_errors,
            inner.media.dropped_packets(),
            inner.clock.video_frames(),
            inner.clock.sender_reports(),
            inner.clock.probe_lines().join(" | "),
            rtcp_probe.join(" | "),
        ),
    );
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
