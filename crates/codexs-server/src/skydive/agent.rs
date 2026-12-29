//! Skydive 模型代理循环与 Guardian 安全审查：一轮 turn 的媒体采集、主控调用、命令校验/审查/下发。
use crate::skydive::capture::CaptureClock;
use crate::skydive::commands::{self, BatchSeq};
use crate::skydive::events::{self, CommandResult};
use crate::skydive::executor;
use crate::skydive::guardian::{self, GuardianVerdict, SafetyOutcome};
use crate::skydive::media::MediaStore;
use crate::skydive::model;
use crate::skydive::planner::PlannerHost;
use crate::skydive::prompt::{self, History};
use crate::skydive::session::{SEND_TIMEOUT, SessionControl, log_skydive_event, result_line};
use crate::state::LogSink;
use codexs_core::skydive_config::{
    AUDIO_ASR, AUDIO_NATIVE, Endpoint, GUARDIAN_OFF, GUARDIAN_SEPARATE, SkydiveConfig,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use webrtc::data_channel::RTCDataChannel;
/// 错误文本/日志摘要最多保留的字符数。
const ERROR_CHARS: usize = 500;
/// Guardian 上下文取历史末尾的字符数。
const GUARDIAN_CONTEXT_CHARS: usize = 2000;
/// 等下一帧抓拍（保证 `input_video_capture_ntp_ms` 严格递增）的最长时间。
const CAPTURE_WAIT: Duration = Duration::from_millis(200);
/// 等下一帧抓拍时的轮询间隔。
const CAPTURE_POLL: Duration = Duration::from_millis(4);
/// 每条命令的抓拍候选偏移（毫秒）：0 = 服务端按 SR 换算的抓拍毫秒 base，1 = 邻域 base+1。
/// 2026-12-28 真机实证：客户端抓拍队列 Picture ID ∈ {base, base+1}（相位逐会话漂移：0.17/0.25/0.61/0.92 两态混现；0.37 以 base+1 为主；0.68/0.80 以 base 为主），精确匹配不上就回 `skipped [stale_context]`；相邻 Picture 间隔 16–17ms，两候选至多命中一条；候选一次发完、不依赖结果回执（客户端的 skipped 回执会攒批延迟，按回执再重发会误判）。回复气泡与模型动作都用这对候选。
const CAPTURE_CANDIDATE_OFFSETS: [i64; 2] = [0, 1];
/// `model_actions raw=…` 日志里原始动作 JSON 的截断字符数（含坐标，便于核对坐标空间）。
const ACTION_LOG_CHARS: usize = 1000;
/// 动作候选组：同一动作按 [`capture_candidates`] 发出的候选命令（`[base, base+1]`）共享一个组号。
/// 客户端按抓拍毫秒精确匹配 Picture，至多命中一条：命中条按普通结果处理并唤醒模型；未命中的 `skipped [stale_context]` 候选不进历史、不唤醒；整组都未命中时只报一条 skipped 并唤醒模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionCandidateGroup {
    pub ids: Vec<String>,
    pub pending: usize,
    pub reported: bool,
}
/// 一条动作候选命令结果的处理结论（[`CandidateGroups::on_result`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandidateOutcome {
    /// 命中（非 `skipped [stale_context]`）：按普通结果记历史并唤醒模型。
    Hit,
    /// 未命中但组内还有候选未回执，或组已命中：忽略（不记历史、不唤醒）。
    Pending,
    /// 整组都未命中：用该 `command_id`（组内第一条候选）只报一条 skipped 并唤醒模型。
    AllSkipped(String),
}
/// 动作候选组表：组号 → 组状态，`command_id` → 组号。
#[derive(Debug, Default)]
pub struct CandidateGroups {
    groups: HashMap<u32, ActionCandidateGroup>,
    index: HashMap<String, u32>,
}
impl CandidateGroups {
    /// 登记一组候选命令（`ids` 与 `[base, base+1]` 候选一一对应）。
    pub fn register(&mut self, group_id: u32, ids: &[String]) {
        for id in ids {
            self.index.insert(id.clone(), group_id);
        }
        self.groups.insert(
            group_id,
            ActionCandidateGroup {
                ids: ids.to_vec(),
                pending: ids.len(),
                reported: false,
            },
        );
    }
    /// 处理一条命令结果：不是候选命令返回 `None`；是候选则按组状态返回 [`CandidateOutcome`]。
    pub fn on_result(&mut self, result: &CommandResult) -> Option<CandidateOutcome> {
        let group_id = self.index.remove(&result.command_id)?;
        let group = self.groups.get_mut(&group_id)?;
        group.pending = group.pending.saturating_sub(1);
        let stale_skip =
            result.status == "skipped" && result.code.as_deref() == Some("stale_context");
        let outcome = if !stale_skip {
            group.reported = true;
            CandidateOutcome::Hit
        } else if group.pending == 0 && !group.reported {
            let first_id = group
                .ids
                .first()
                .cloned()
                .unwrap_or_else(|| result.command_id.clone());
            CandidateOutcome::AllSkipped(first_id)
        } else {
            CandidateOutcome::Pending
        };
        if group.pending == 0 {
            self.groups.remove(&group_id);
        }
        Some(outcome)
    }
    /// 尚未收齐结果的候选组数（测试用）。
    #[cfg(test)]
    pub(crate) fn open_groups(&self) -> usize {
        self.groups.len()
    }
}
/// 会话内共享状态：配置、媒体、数据通道、历史、批次序号、当前请求、坐标空间、抓拍时钟与计数。
pub struct SessionInner {
    pub cfg: SkydiveConfig,
    pub session_id: String,
    pub media: Arc<MediaStore>,
    pub dc: Arc<RTCDataChannel>,
    pub log: Option<Arc<LogSink>>,
    pub history: Mutex<History>,
    pub batch: Mutex<BatchSeq>,
    pub request: Mutex<String>,
    /// 模型坐标空间尺寸（offer `session.context` 的 `Screen W×H`）；回复气泡按它定位。
    pub screen: (u32, u32),
    /// offer `session.context` 的 `inspect W×H`（客户端自用 inspect 图尺寸，仅记日志对照）；送检视频帧的真实像素尺寸来自解码帧（`MediaStore::frame_size()`）；2026-12-28 真机实测帧为 Screen 尺寸 1024×576，不等于 inspect 1504×846，故不能把 inspect 当作 `Frame size`。
    pub inspect: Option<(u32, u32)>,
    /// 抓拍时钟：视频 RTP 时间戳 → 抓拍 NTP 毫秒（`input_video_capture_ntp_ms` 的来源）。
    pub clock: Arc<CaptureClock>,
    /// 本会话已下发命令用过的最大抓拍 NTP 毫秒（客户端要求严格递增）。
    pub last_capture_ms: AtomicI64,
    /// 只用于屏幕显示的命令号（回复气泡的 clear/ink）：它们的结果只记历史、不触发新 turn。
    pub display_only: Mutex<HashSet<String>>,
    /// 动作候选组表（见 [`CandidateGroups`]）；组号由 `next_group` 递增分配。
    pub candidates: Mutex<CandidateGroups>,
    /// 会话控制状态（世代、命令世代表、planner 状态），语音 watcher 与结果收集共用同一份。
    pub control: Arc<SessionControl>,
    pub next_group: AtomicU32,
    pub turns: AtomicU64,
    pub commands: AtomicU64,
    pub checks: AtomicU64,
    /// planner 提示上屏串行锁（同一时刻只显示一条 notice）。
    pub notice_lock: tokio::sync::Mutex<()>,
}
impl SessionInner {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: SkydiveConfig,
        session_id: String,
        initial_request: String,
        media: Arc<MediaStore>,
        dc: Arc<RTCDataChannel>,
        log: Option<Arc<LogSink>>,
        screen: (u32, u32),
        inspect: Option<(u32, u32)>,
        clock: Arc<CaptureClock>,
        control: Arc<SessionControl>,
    ) -> Self {
        Self {
            cfg,
            session_id,
            media,
            dc,
            log,
            history: Mutex::new(History::default()),
            batch: Mutex::new(BatchSeq::new(commands::DEFAULT_FIRST_BATCH_SEQ)),
            request: Mutex::new(initial_request),
            screen,
            inspect,
            clock,
            last_capture_ms: AtomicI64::new(0),
            display_only: Mutex::new(HashSet::new()),
            candidates: Mutex::new(CandidateGroups::default()),
            control,
            next_group: AtomicU32::new(0),
            turns: AtomicU64::new(0),
            commands: AtomicU64::new(0),
            checks: AtomicU64::new(0),
            notice_lock: tokio::sync::Mutex::new(()),
        }
    }
    /// 发送一条文本事件（带 [`SEND_TIMEOUT`] 超时）；失败或超时返回 `Err`（会话结束）。
    pub async fn send(&self, text: String) -> Result<(), String> {
        match tokio::time::timeout(SEND_TIMEOUT, self.dc.send_text(text)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(format!("Skydive 数据通道发送失败：{error}")),
            Err(_) => Err(format!(
                "Skydive 数据通道发送超时（{} 秒）",
                SEND_TIMEOUT.as_secs()
            )),
        }
    }
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}
fn log_event(inner: &SessionInner, detail: String) {
    log_skydive_event(inner.log.as_deref(), "skydive_v1_event", detail);
}
fn tail_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().skip(count - max_chars).collect()
    }
}
fn guardian_endpoint(cfg: &SkydiveConfig, main: &Endpoint) -> Endpoint {
    if cfg.guardian.mode == GUARDIAN_SEPARATE {
        Endpoint {
            base_url: cfg.guardian.base_url.clone(),
            api_key: cfg.guardian.api_key.clone(),
            model: cfg.guardian.model.clone(),
        }
    } else {
        main.clone()
    }
}
/// Guardian 关闭（`guardian.mode == "off"`）：不调模型，动作直接放行（仍按协议发 safety.started → finished）。
pub(crate) fn guardian_disabled(cfg: &SkydiveConfig) -> bool {
    cfg.guardian.mode == GUARDIAN_OFF
}
async fn guardian_check(
    inner: &SessionInner,
    main_ep: &Endpoint,
    request: &str,
    action: &Value,
) -> GuardianVerdict {
    if guardian_disabled(&inner.cfg) {
        return GuardianVerdict {
            outcome: SafetyOutcome::Allowed,
            explanation: None,
        };
    }
    let endpoint = guardian_endpoint(&inner.cfg, main_ep);
    let context = tail_chars(&lock(&inner.history).render(), GUARDIAN_CONTEXT_CHARS);
    let user_text = guardian::guardian_user_text(request, std::slice::from_ref(action), &context);
    let messages = model::build_messages(
        &guardian::guardian_system_prompt(),
        "",
        model::build_user_content(&user_text, &[], None),
    );
    match model::chat_completion(&endpoint, &messages, model::CHAT_TIMEOUT, None).await {
        Ok(text) => guardian::parse_guardian_reply(&text),
        Err(error) => {
            log_event(
                inner,
                format!("guardian_error: {}", truncate(&error, ERROR_CHARS)),
            );
            GuardianVerdict {
                outcome: SafetyOutcome::Unavailable,
                explanation: None,
            }
        }
    }
}
/// 取一个比本会话已用过的值更新的抓拍 NTP 毫秒（客户端按它精确匹配抓拍队列里的 Picture）。
/// 尚未收到 RTCP Sender Report 或视频帧时返回 0（客户端会以 `stale_context` 跳过命令）；同一毫秒内连续发多条命令时，最多等 [`CAPTURE_WAIT`] 让客户端抓到下一帧，保证严格递增。
pub(crate) async fn next_capture_ntp_ms(inner: &SessionInner) -> i64 {
    let last = inner.last_capture_ms.load(Ordering::Relaxed);
    let Some(mut latest) = inner.clock.latest_capture_ntp_ms() else {
        return 0;
    };
    let deadline = tokio::time::Instant::now() + CAPTURE_WAIT;
    while latest <= last {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(CAPTURE_POLL).await;
        match inner.clock.latest_capture_ntp_ms() {
            Some(value) => latest = value,
            None => break,
        }
    }
    if latest > last {
        inner.last_capture_ms.store(latest, Ordering::Relaxed);
        latest
    } else {
        0
    }
}
/// 语音轮次的输入：ASR 转写文本（`audio=asr`）或原始 WAV（`audio=native`），由会话侧语音 watcher 在句尾准备好。
pub enum VoiceTurn {
    Transcript(String),
    Wav(Vec<u8>),
}
/// 执行一轮 turn：采集媒体 → 调主控 → 解析回复 → 校验/Guardian/下发命令。
/// `voice` 为 `Some` 表示本轮由语音句尾触发（VAD，watcher 已取走本句音频并完成 ASR）：转写文本当作本轮用户请求（写历史、作 Guardian 请求），`audio=native` 时把 WAV 随消息送入主控；转写为空时不调主控直接返回；打字轮次不碰麦克风缓冲（避免把环境音转成请求）。
/// 只有数据通道发送失败返回 `Err`；模型错误与非法回复会发 `error` 事件后返回 `Ok`。
pub async fn run_turn(
    inner: &SessionInner,
    host: &dyn PlannerHost,
    results: Vec<CommandResult>,
    voice: Option<VoiceTurn>,
) -> Result<(), String> {
    inner.turns.fetch_add(1, Ordering::Relaxed);
    let cfg = &inner.cfg;
    let generation = inner.control.current_generation();
    let mut request = lock(&inner.request).clone();
    let mut audio_wav: Option<Vec<u8>> = None;
    if let Some(turn) = voice {
        match (cfg.audio.as_str(), turn) {
            (AUDIO_ASR, VoiceTurn::Transcript(text)) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    log_event(inner, "voice_transcript_empty".to_string());
                    return Ok(());
                }
                lock(&inner.history).push_user(text.clone());
                // 与打字路径同口径回写 `SessionInner.request`：动作结果唤醒的后续轮次与 Guardian 请求都读它。
                *lock(&inner.request) = text.clone();
                request = text;
            }
            (AUDIO_NATIVE, VoiceTurn::Wav(wav)) => {
                audio_wav = Some(wav);
                request = "(voice message)".to_string();
                *lock(&inner.request) = request.clone();
            }
            _ => {
                log_event(inner, "voice_ignored".to_string());
                return Ok(());
            }
        }
    }
    let sampled = if cfg.vision {
        inner
            .media
            .sample_frames(cfg.frame_interval_ms, cfg.max_frames)
    } else {
        Vec::new()
    };
    // `Frame size` 取实际附带的最后一帧（最新帧）的解码尺寸（2026-12-28 真机实测 1024×576 = Screen），
    // 不是 offer context 的 `inspect`（客户端自用 inspect 图 1504×846，与视频轨无关）；无帧时不输出。
    let frame_dims = sampled.last().map(|frame| (frame.width, frame.height));
    let frames: Vec<Arc<Vec<u8>>> = sampled.into_iter().map(|frame| frame.jpeg).collect();
    let frame_count = frames.len();
    let jpeg_bytes: usize = frames.iter().map(|frame| frame.len()).sum();
    let base64_bytes: usize = frames.iter().map(|frame| frame.len().div_ceil(3) * 4).sum();
    let reasoning_effort = model::api_reasoning_effort(&cfg.reasoning_effort);
    let user_text = prompt::user_text(
        &request,
        Some(inner.screen),
        frame_dims,
        frame_count,
        &results,
        None,
    );
    let history_text = lock(&inner.history).render();
    let user_content = tokio::task::spawn_blocking(move || {
        model::build_user_content(&user_text, &frames, audio_wav.as_deref())
    })
    .await
    .map_err(|error| format!("构造 Skydive 用户内容失败：{error}"))?;
    let messages = model::build_messages(&prompt::system_prompt(cfg), &history_text, user_content);
    let main_ep = Endpoint {
        base_url: cfg.base_url.clone(),
        api_key: cfg.api_key.clone(),
        model: cfg.model.clone(),
    };
    let frame_size = frame_dims
        .map(|(width, height)| format!("{width}x{height}"))
        .unwrap_or_else(|| "none".to_string());
    let inspect = inner
        .inspect
        .map(|(width, height)| format!("{width}x{height}"))
        .unwrap_or_else(|| "none".to_string());
    log_event(
        inner,
        format!(
            "model_request frames={frame_count} jpeg_bytes={jpeg_bytes} base64_bytes={base64_bytes} frame_size={frame_size} inspect={inspect} reasoning_effort={}",
            reasoning_effort.unwrap_or("omitted")
        ),
    );
    let reply =
        match model::chat_completion(&main_ep, &messages, model::CHAT_TIMEOUT, reasoning_effort)
            .await
        {
            Ok(text) => text,
            Err(error) => {
                let error = truncate(&error, ERROR_CHARS);
                log_event(inner, format!("model_error: {error}"));
                inner
                    .send(events::error_event("model_error", &error))
                    .await?;
                return Ok(());
            }
        };
    // 模型返回后世代已变（期间来了新用户输入）：丢弃回复，不发命令、不写历史。
    if inner.control.is_stale(generation) {
        log_event(
            inner,
            format!(
                "stale_generation reply gen={generation} current={}",
                inner.control.current_generation()
            ),
        );
        return Ok(());
    }
    let parsed = match prompt::parse_model_reply(&reply) {
        Ok(parsed) => parsed,
        Err(error) => {
            let error = truncate(&error, ERROR_CHARS);
            log_event(
                inner,
                format!(
                    "invalid_model_reply: {error} raw={}",
                    truncate(&reply, ERROR_CHARS)
                ),
            );
            lock(&inner.history).push_assistant(truncate(&reply, ERROR_CHARS));
            inner
                .send(events::error_event("invalid_model_reply", &error))
                .await?;
            return Ok(());
        }
    };
    if !parsed.report.is_empty() {
        if let Some(planner) = inner.control.planner.as_ref() {
            planner.observe(&format!("[To Planner] {}", parsed.report), true);
        }
        log_event(
            inner,
            format!("planner_report: {}", truncate(&parsed.report, ERROR_CHARS)),
        );
    }
    if parsed.say.is_empty() && parsed.report.is_empty() && parsed.actions.is_empty() {
        log_event(inner, "model_reply_empty".to_string());
    }
    if !parsed.actions.is_empty() {
        // 模型原始动作（含坐标）记日志，便于核对模型输出的是 Screen 坐标还是帧像素。
        log_event(
            inner,
            format!(
                "model_actions raw={}",
                truncate(
                    &Value::Array(parsed.actions.clone()).to_string(),
                    ACTION_LOG_CHARS
                )
            ),
        );
    }
    // 回复气泡（`say` → clear + `computer.ink` `text1`）排在模型动作之前，先让用户看到回复再执行动作；
    // 显示用命令不调 Guardian（文字是模型 `say` 经服务端规整，只绘制文本、不含输入动作），遇到
    // `skipped [stale_context]` 时按抓拍邻域重发（[`executor::send_display_bubble`]）。
    if inner.control.is_stale(generation) {
        log_event(
            inner,
            format!(
                "stale_generation say gen={generation} current={}",
                inner.control.current_generation()
            ),
        );
        return Ok(());
    }
    // 执行器 `say` 若以 `[To Planner]` 开头（照 freefall `planner_reply_text`）：作为报告交给 planner，不画气泡。
    let planner_reply =
        inner.control.planner.is_some() && parsed.say.trim_start().starts_with("[To Planner]");
    if !parsed.say.is_empty() {
        lock(&inner.history).push_assistant(parsed.say.clone());
        log_event(
            inner,
            format!("say: {}", truncate(&parsed.say, ERROR_CHARS)),
        );
        if planner_reply {
            if let Some(planner) = inner.control.planner.as_ref() {
                planner.observe(parsed.say.trim(), true);
            }
            log_event(
                inner,
                format!("planner_report: {}", truncate(&parsed.say, ERROR_CHARS)),
            );
        } else {
            let bubble = executor::validated_bubble_actions(inner, &parsed.say);
            executor::send_display_bubble(inner, &bubble).await?;
        }
    }
    let mut seen = prompt::SeenActions::default();
    for action in parsed.actions {
        if !seen.first_time(&action) {
            log_event(
                inner,
                format!(
                    "duplicate_action_skipped {}",
                    prompt::command_summary(&action)
                ),
            );
            continue;
        }
        if let Err(reason) = commands::validate_command(&action) {
            lock(&inner.history).push_result(format!("rejected: {reason}"));
            continue;
        }
        let kind = action
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let check_number = inner.checks.fetch_add(1, Ordering::Relaxed) + 1;
        let check_id = format!("chk-{check_number}");
        if let Some(planner) = inner.control.planner.as_ref() {
            planner.safety_started();
        }
        inner.send(events::safety_started(&check_id)).await?;
        let verdict = guardian_check(inner, &main_ep, &request, &action).await;
        let blocked = verdict.outcome == SafetyOutcome::Blocked;
        if let Some(planner) = inner.control.planner.as_ref() {
            planner.safety_finished(blocked);
            if blocked {
                host.notice("Safety check blocked work. Type a new goal to continue.");
            }
        }
        inner
            .send(events::safety_finished(
                &check_id,
                verdict.outcome.as_str(),
                verdict.explanation.as_deref(),
            ))
            .await?;
        if verdict.outcome != SafetyOutcome::Allowed {
            let line = match verdict.explanation.as_deref() {
                Some(explanation) => {
                    format!("blocked: {} {}", verdict.outcome.as_str(), explanation)
                }
                None => format!("blocked: {}", verdict.outcome.as_str()),
            };
            // 客户端收到非 allowed 的 safety.finished 会显示「An action was blocked」并停掉任务；留日志便于排查。
            log_event(
                inner,
                format!(
                    "guardian_blocked {check_id} {}",
                    truncate(&line, ERROR_CHARS)
                ),
            );
            lock(&inner.history).push_result(line);
            break;
        }
        if inner.control.is_stale(generation) {
            log_event(
                inner,
                format!(
                    "stale_generation action gen={generation} current={}",
                    inner.control.current_generation()
                ),
            );
            break;
        }
        // `input_video_capture_ntp_ms`：客户端按它精确匹配抓拍队列里的 Picture（Picture ID 为 base 或 base+1），
        // 0/nil 会被跳过为 stale_context；同一动作发候选对 `[base, base+1]` 覆盖两态（组内至多命中一条）。
        let base = next_capture_ntp_ms(inner).await;
        let candidates = capture_candidates(base);
        let first_number = inner
            .commands
            .fetch_add(candidates.len() as u64, Ordering::Relaxed)
            + 1;
        let ids: Vec<String> = (0..candidates.len())
            .map(|index| format!("cmd-{}", first_number + index as u64))
            .collect();
        let group_id = inner.next_group.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&inner.candidates).register(group_id, &ids);
        if let Some(planner) = inner.control.planner.as_ref() {
            if kind == "computer.label"
                && let Some(text) = action.get("text").and_then(Value::as_str)
            {
                planner.label(text);
            }
            if kind == "computer.confirm" {
                planner.confirmation_started();
            }
        }
        for (index, (command_id, capture_ms)) in ids.iter().zip(candidates.iter()).enumerate() {
            let capture_ms = *capture_ms;
            if capture_ms > 0 {
                inner
                    .last_capture_ms
                    .fetch_max(capture_ms, Ordering::Relaxed);
            }
            inner.control.register_command_gen(command_id, generation);
            inner
                .control
                .register_command(command_id, kind, executor::reply_text(&action));
            let begin_seq = lock(&inner.batch).next();
            inner
                .send(events::commands(
                    begin_seq,
                    &[commands::begin_update(&action, command_id, capture_ms)],
                ))
                .await?;
            let ready_seq = lock(&inner.batch).next();
            inner
                .send(events::commands(
                    ready_seq,
                    &[commands::ready_update(&action, command_id, capture_ms)],
                ))
                .await?;
            log_command(inner, command_id, &action, capture_ms);
            if index == 0 {
                lock(&inner.history).push_result(prompt::queued_line(command_id, &action));
            }
        }
    }
    Ok(())
}
/// 记一条命令下发日志（`command cmd-N computer.xxx capture_ms=… video_frames=… sr=…` + SR/RTP 原始读数）。
pub(crate) fn log_command(inner: &SessionInner, command_id: &str, action: &Value, capture_ms: i64) {
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let raw = inner
        .clock
        .raw_probe()
        .map(|(ntp, sr_rtp, rtp)| format!(" sr_ntp={ntp} sr_rtp={sr_rtp} rtp_ts={rtp}"))
        .unwrap_or_default();
    log_event(
        inner,
        format!(
            "command {command_id} {kind} capture_ms={capture_ms} video_frames={} sr={}{raw}",
            inner.clock.video_frames(),
            inner.clock.sender_reports()
        ),
    );
}
/// 命令的抓拍毫秒候选：基准 `base > 0` 时发 `[base, base+1]`（覆盖客户端 Picture ID 的两种相位）；
/// 基准为 0（尚无 SR/视频帧，客户端必以 `stale_context` 跳过）时只发一条 0。回复气泡与模型动作共用。
pub(crate) fn capture_candidates(base: i64) -> Vec<i64> {
    if base > 0 {
        CAPTURE_CANDIDATE_OFFSETS
            .iter()
            .map(|offset| base + offset)
            .collect()
    } else {
        vec![0]
    }
}
pub(crate) fn stale_generation(
    log: Option<&LogSink>,
    control: &SessionControl,
    ids: &[&str],
) -> bool {
    let current = control.current_generation();
    for id in ids {
        let Some(generation) = lock(&control.cmd_gen).get(*id).copied() else {
            continue;
        };
        if control.is_stale(generation) {
            log_skydive_event(
                log,
                "skydive_v1_event",
                format!("stale_generation command_id={id} gen={generation} current={current}"),
            );
            return true;
        }
    }
    false
}
/// 确认未通过/取消时经 `PlannerHost::notice` 上屏（`host` 缺省仅记日志/清状态，测试夹具用）。
fn notice_confirm(host: Option<&dyn PlannerHost>) {
    if let Some(host) = host {
        host.notice(executor::CONFIRM_NOT_GRANTED);
    }
}
pub(crate) fn collect_command_results(
    log: Option<&LogSink>,
    control: &SessionControl,
    host: Option<&dyn PlannerHost>,
    history: &Mutex<History>,
    display_only: &Mutex<HashSet<String>>,
    candidates: &Mutex<CandidateGroups>,
    results: &[CommandResult],
) -> (Vec<CommandResult>, bool) {
    let mut kept: Vec<CommandResult> = Vec::with_capacity(results.len());
    let mut wakes_model = false;
    let mut display_only = lock(display_only);
    let mut candidates = lock(candidates);
    for result in results {
        let ids = candidates
            .index
            .get(&result.command_id)
            .and_then(|group| candidates.groups.get(group))
            .map(|group| group.ids.clone())
            .unwrap_or_default();
        if let Some(outcome) = candidates.on_result(result) {
            match outcome {
                CandidateOutcome::Hit => {
                    let meta = control.take_command_meta(&result.command_id);
                    for id in &ids {
                        let _ = control.take_command_meta(id);
                    }
                    if stale_generation(log, control, &[&result.command_id]) {
                        if executor::drop_command(control, meta) {
                            notice_confirm(host);
                        }
                        continue;
                    }
                    lock(history).push_result(result_line(result));
                    kept.push(result.clone());
                    if executor::report_command(control, meta, result.status == "succeeded") {
                        notice_confirm(host);
                    }
                    wakes_model = true;
                }
                CandidateOutcome::Pending => {
                    if !ids.first().is_some_and(|id| id == &result.command_id) {
                        let _ = control.take_command_meta(&result.command_id);
                    }
                }
                CandidateOutcome::AllSkipped(first_id) => {
                    let meta = control.take_command_meta(&first_id);
                    let _ = control.take_command_meta(&result.command_id);
                    if stale_generation(log, control, &[&first_id, &result.command_id]) {
                        if executor::drop_command(control, meta) {
                            notice_confirm(host);
                        }
                        continue;
                    }
                    lock(history).push_result(format!("{first_id} skipped [stale_context]"));
                    let kept_result = CommandResult {
                        command_id: first_id,
                        ..result.clone()
                    };
                    if executor::report_command(control, meta, false) {
                        notice_confirm(host);
                    }
                    kept.push(kept_result);
                    wakes_model = true;
                }
            }
            continue;
        }
        let meta = control.take_command_meta(&result.command_id);
        if stale_generation(log, control, &[&result.command_id]) {
            if executor::drop_command(control, meta) {
                notice_confirm(host);
            }
            continue;
        }
        lock(history).push_result(result_line(result));
        kept.push(result.clone());
        if executor::report_command(control, meta, result.status == "succeeded") {
            notice_confirm(host);
        }
        if !display_only.remove(&result.command_id) {
            wakes_model = true;
        }
    }
    (kept, wakes_model)
}
#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
