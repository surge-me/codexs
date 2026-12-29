use super::*;
use crate::skydive::agent::{CandidateGroups, VoiceTurn};
use crate::skydive::executor::{SessionHost, next_sample};
use crate::skydive::prompt::History;
use std::collections::HashSet;

fn result(index: usize) -> CommandResult {
    CommandResult {
        command_id: format!("cmd-{index}"),
        status: "succeeded".to_string(),
        code: None,
        timestamp: Some(1.0),
        output: Some(serde_json::json!({"detail": "x"})),
    }
}

fn command_result(command_id: &str, status: &str, code: Option<&str>) -> CommandResult {
    CommandResult {
        command_id: command_id.to_string(),
        status: status.to_string(),
        code: code.map(str::to_string),
        timestamp: None,
        output: None,
    }
}

struct GateFixture {
    control: SessionControl,
    history: Mutex<History>,
    display_only: Mutex<HashSet<String>>,
    candidates: Mutex<CandidateGroups>,
}

impl GateFixture {
    fn new() -> Self {
        Self {
            control: SessionControl::default(),
            history: Mutex::new(History::default()),
            display_only: Mutex::new(HashSet::new()),
            candidates: Mutex::new(CandidateGroups::default()),
        }
    }

    fn collect(&self, results: &[CommandResult]) -> (Vec<CommandResult>, bool) {
        collect_command_results(
            None,
            &self.control,
            None,
            &self.history,
            &self.display_only,
            &self.candidates,
            results,
        )
    }

    fn history_lines(&self) -> Vec<String> {
        lock(&self.history)
            .entries()
            .iter()
            .map(|entry| entry.text.clone())
            .collect()
    }
}

#[test]
fn overflow_strips_output_and_caps_at_256() {
    let (tx, _rx) = mpsc::channel::<TurnTrigger>(1);
    tx.try_send(TurnTrigger {
        results: vec![result(0)],
        voice: None,
    })
    .unwrap();
    let overflow = Mutex::new(None);
    push_trigger(
        &tx,
        &overflow,
        None,
        (0..200).map(result).collect::<Vec<_>>(),
        None,
    );
    push_trigger(
        &tx,
        &overflow,
        None,
        (200..400).map(result).collect::<Vec<_>>(),
        None,
    );
    let pending = lock(&overflow).take().unwrap();
    assert_eq!(pending.len(), OVERFLOW_CAP);
    assert_eq!(pending.first().unwrap().command_id, "cmd-144");
    assert_eq!(pending.last().unwrap().command_id, "cmd-399");
    assert!(pending.iter().all(|item| item.output.is_none()));
    assert!(pending.iter().all(|item| item.timestamp.is_some()));
}

#[test]
fn merge_voice_joins_pending_transcripts_in_order() {
    let mut pending: Option<VoiceTurn> = None;
    merge_voice(&mut pending, None);
    assert!(pending.is_none());
    merge_voice(
        &mut pending,
        Some(VoiceTurn::Transcript("打开那个".to_string())),
    );
    merge_voice(&mut pending, None);
    merge_voice(
        &mut pending,
        Some(VoiceTurn::Transcript("打开那个浏览器。".to_string())),
    );
    match pending.as_ref() {
        Some(VoiceTurn::Transcript(text)) => assert_eq!(text, "打开那个 打开那个浏览器。"),
        _ => panic!("多条转写应按到达顺序拼接"),
    }
    // audio=native 的 Wav 不与文本拼接：取最新载荷。
    merge_voice(&mut pending, Some(VoiceTurn::Wav(vec![1, 2, 3])));
    assert!(matches!(pending, Some(VoiceTurn::Wav(_))));
    merge_voice(
        &mut pending,
        Some(VoiceTurn::Transcript("再来一句".to_string())),
    );
    match pending.as_ref() {
        Some(VoiceTurn::Transcript(text)) => assert_eq!(text, "再来一句"),
        _ => panic!("Transcript 应覆盖 Wav"),
    }
}

#[test]
fn generation_gate_drops_stale_results_and_keeps_unregistered_or_current() {
    let fixture = GateFixture::new();
    let generation = fixture.control.bump_generation();
    assert_eq!(generation, 1);
    assert_eq!(fixture.control.current_generation(), 1);
    fixture.control.register_command_gen("cmd-1", generation);
    fixture.control.register_command_gen("cmd-2", generation);
    assert!(!fixture.control.is_stale(generation));
    let next = fixture.control.bump_generation();
    assert_eq!(next, 2);
    assert!(fixture.control.is_stale(generation));
    fixture.control.register_command_gen("cmd-3", next);
    assert!(!fixture.control.is_stale(next));

    let (kept, wakes_model) = fixture.collect(&[
        command_result("cmd-1", "succeeded", None),
        command_result("cmd-2", "skipped", Some("stale_context")),
        command_result("cmd-3", "succeeded", None),
        command_result("cmd-9", "succeeded", None),
    ]);
    assert_eq!(
        kept.iter()
            .map(|item| item.command_id.as_str())
            .collect::<Vec<_>>(),
        vec!["cmd-3", "cmd-9"],
        "旧世代结果应丢弃；当前世代与无登记结果保留"
    );
    assert!(wakes_model);
    assert_eq!(
        fixture.history_lines(),
        vec!["cmd-3 succeeded".to_string(), "cmd-9 succeeded".to_string()]
    );
}

#[test]
fn generation_gate_drops_only_stale_results_without_waking() {
    let fixture = GateFixture::new();
    fixture.control.bump_generation();
    fixture.control.register_command_gen("cmd-1", 1);
    fixture.control.bump_generation();
    let (kept, wakes_model) = fixture.collect(&[command_result("cmd-1", "succeeded", None)]);
    assert!(kept.is_empty());
    assert!(!wakes_model);
    assert!(fixture.history_lines().is_empty());

    // 结果代际晚于当前（异常登记）不算过期。
    fixture.control.register_command_gen("cmd-2", 99);
    let (kept, wakes_model) = fixture.collect(&[command_result("cmd-2", "succeeded", None)]);
    assert_eq!(kept.len(), 1);
    assert!(wakes_model);
}

#[test]
fn generation_gate_drops_stale_candidate_groups() {
    let fixture = GateFixture::new();
    let generation = fixture.control.bump_generation();
    {
        let mut candidates = lock(&fixture.candidates);
        candidates.register(1, &["cmd-1".to_string(), "cmd-2".to_string()]);
    }
    fixture.control.register_command_gen("cmd-1", generation);
    fixture.control.register_command_gen("cmd-2", generation);
    fixture.control.bump_generation();

    // Hit 旧世代：丢弃、不写历史、不唤醒。
    let (kept, wakes_model) = fixture.collect(&[command_result("cmd-1", "succeeded", None)]);
    assert!(kept.is_empty());
    assert!(!wakes_model);
    assert!(fixture.history_lines().is_empty());

    // AllSkipped 旧世代：两条 skipped 都过期，最后一条也不报 AllSkipped。
    {
        let mut candidates = lock(&fixture.candidates);
        candidates.register(2, &["cmd-3".to_string(), "cmd-4".to_string()]);
    }
    fixture.control.register_command_gen("cmd-3", generation);
    fixture.control.register_command_gen("cmd-4", generation);
    let (kept, wakes_model) =
        fixture.collect(&[command_result("cmd-3", "skipped", Some("stale_context"))]);
    assert!(kept.is_empty());
    assert!(!wakes_model);
    let (kept, wakes_model) =
        fixture.collect(&[command_result("cmd-4", "skipped", Some("stale_context"))]);
    assert!(kept.is_empty());
    assert!(!wakes_model);
    assert!(fixture.history_lines().is_empty());

    // 当前世代候选组照常保留命中条并唤醒。
    let current = fixture.control.current_generation();
    {
        let mut candidates = lock(&fixture.candidates);
        candidates.register(3, &["cmd-5".to_string(), "cmd-6".to_string()]);
    }
    fixture.control.register_command_gen("cmd-5", current);
    fixture.control.register_command_gen("cmd-6", current);
    let (kept, wakes_model) = fixture.collect(&[
        command_result("cmd-5", "skipped", Some("stale_context")),
        command_result("cmd-6", "succeeded", None),
    ]);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].command_id, "cmd-6");
    assert!(wakes_model);
    assert_eq!(fixture.history_lines(), vec!["cmd-6 succeeded".to_string()]);
}

/// 取 `signature` 起按花括号配对的函数体原文（供源码接线断言）。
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

#[test]
fn run_turn_source_locks_stale_generation_and_dedupe() {
    let run_turn = fn_source(include_str!("agent.rs"), "pub async fn run_turn(");
    let stale = run_turn
        .matches("inner.control.is_stale(generation)")
        .count();
    assert!(
        stale >= 3,
        "run_turn 应保留模型返回后/say 前/动作前 3 处世代检查（got {stale}）"
    );
    assert!(
        run_turn.contains("seen.first_time(&action)"),
        "run_turn 应保留同轮动作去重接线"
    );
    assert!(
        run_turn.contains("inner.control.register_command_gen(command_id, generation)"),
        "run_turn 发命令应登记命令世代"
    );
    assert!(
        run_turn.contains("register_command(command_id, kind, executor::reply_text(&action))"),
        "run_turn 发命令应登记 planner 命令元数据"
    );
    for forbidden in [
        "executor::planner_review",
        "executor::planned_request",
        "planner_paused",
    ] {
        assert!(
            !run_turn.contains(forbidden),
            "run_turn 不得保留自创 planner 代码：{forbidden}"
        );
    }
    let bubble = fn_source(
        include_str!("bubble.rs"),
        "pub(crate) async fn send_display_bubble(",
    );
    assert!(
        bubble.contains("register_command_gen("),
        "回复气泡命令应登记世代"
    );
    assert!(
        bubble.contains("register_command(&command_id, kind, reply_text(action))"),
        "回复气泡命令应登记 planner 命令元数据"
    );
}

#[test]
fn session_wiring_source_locks_planner_host_and_events() {
    let session = include_str!("session.rs");
    for needle in [
        "planner::Planner::new(",
        "planner.submit_text(host.as_ref(), &text)",
        "executor::wait_planner_release(planner.as_ref())",
        "planner.run(host)",
        "spawn_frame_watcher(",
        "executor::handle_planner_event(",
        "Some(host.as_ref() as &dyn planner::PlannerHost)",
        "computer.confirm.cancel",
        "collect_command_results(",
        "executor::perform_release(&inner, &overflow)",
    ] {
        assert!(session.contains(needle), "session.rs 缺少接线：{needle}");
    }
    let agent = include_str!("agent.rs");
    for needle in [
        "planner.observe(&format!(\"[To Planner] {}\", parsed.report), true)",
        "planner.safety_started()",
        "planner.safety_finished(blocked)",
        "planner.confirmation_started()",
        "planner.label(text)",
        "send_display_bubble(inner, &bubble)",
    ] {
        assert!(agent.contains(needle), "agent.rs 缺少接线：{needle}");
    }
    let executor = include_str!("executor.rs");
    for needle in [
        "impl PlannerHost for SessionHost",
        "fn send_event(&self, event: &Value)",
        "planner.accepted(id)",
        "next_sample(&media)",
        "computer.confirm.cancel",
        "planner.confirmation_finished(succeeded)",
        "planner.command(",
        "planner.label(text)",
        "planner_release generation=",
        "planner_release_command command_id=",
        "fn release(&self)",
    ] {
        assert!(executor.contains(needle), "executor.rs 缺少接线：{needle}");
    }
    assert!(
        !executor.contains("planner_releases_generation"),
        "release 不得再以文本前缀判定"
    );
    for signature in ["fn inject_text(", "fn send_event(&self, event: &Value)"] {
        let body = fn_source(executor, signature);
        assert!(
            !body.contains("bump_generation"),
            "{signature} 不得 bump 世代（只由 planner.release 通知驱动）"
        );
    }
}

#[test]
fn planner_notice_display_prefix_truncates_and_throttles_repeats() {
    use crate::skydive::executor::{notice_allowed, notice_display_text};
    assert_eq!(
        notice_display_text("Waiting for a typed goal."),
        "Planner: Waiting for a typed goal."
    );
    let long_message = format!(
        "{} Paused. Type /planner resume to retry.",
        "字".repeat(400)
    );
    let long = notice_display_text(&long_message);
    assert!(long.chars().count() <= 200, "got {}", long.chars().count());
    assert!(long.starts_with("Planner: "));
    assert!(long.contains('…'), "超长应保留首尾并以 … 连接：{long}");
    assert!(
        long.ends_with("Paused. Type /planner resume to retry."),
        "恢复指引不得被截掉：{long}"
    );
    let t0 = std::time::Instant::now();
    let mut last = None;
    assert!(notice_allowed(&mut last, "Planner: a", t0));
    assert!(!notice_allowed(
        &mut last,
        "Planner: a",
        t0 + std::time::Duration::from_secs(4)
    ));
    assert!(notice_allowed(
        &mut last,
        "Planner: b",
        t0 + std::time::Duration::from_millis(4100)
    ));
    assert!(!notice_allowed(
        &mut last,
        "Planner: b",
        t0 + std::time::Duration::from_secs(9)
    ));
    assert!(notice_allowed(
        &mut last,
        "Planner: b",
        t0 + std::time::Duration::from_secs(10)
    ));
}

#[test]
fn planner_notice_wiring_uses_dedicated_notice_bubble_channel() {
    let src = include_str!("executor.rs");
    let body = fn_source(src, "fn notice(&self, message: &str)");
    for needle in [
        "planner_notice(&self.inner, message)",
        "notice_display_text(message)",
        "notice_allowed(",
        "send_notice_bubble(&inner, &text)",
        "tokio::spawn",
    ] {
        assert!(
            body.contains(needle),
            "SessionHost::notice 缺少接线：{needle}"
        );
    }
    assert!(
        !body.contains("validated_bubble_actions"),
        "notice 不得复用 say 气泡通道（会发 annotations.clear）"
    );
}

async fn make_inner(
    planner: Option<Arc<planner::Planner>>,
    log: Option<Arc<LogSink>>,
) -> (Arc<SessionInner>, Arc<SessionControl>) {
    use webrtc::api::APIBuilder;
    use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
    use webrtc::peer_connection::configuration::RTCConfiguration;
    let api = APIBuilder::new().build();
    let pc = api
        .new_peer_connection(RTCConfiguration::default())
        .await
        .expect("PeerConnection");
    let dc = pc
        .create_data_channel(
            "",
            Some(RTCDataChannelInit {
                ordered: Some(true),
                negotiated: Some(0),
                ..Default::default()
            }),
        )
        .await
        .expect("DataChannel");
    let control = Arc::new(SessionControl::with_planner(planner));
    let inner = Arc::new(SessionInner::new(
        SkydiveConfig::default(),
        "sd-test".into(),
        String::new(),
        crate::skydive::media::MediaStore::new(),
        dc,
        log,
        (1024, 576),
        None,
        Arc::new(crate::skydive::capture::CaptureClock::new()),
        control.clone(),
    ));
    (inner, control)
}

async fn test_host(
    planner: Option<Arc<planner::Planner>>,
) -> (
    Arc<SessionInner>,
    Arc<SessionControl>,
    SessionHost,
    mpsc::Receiver<TurnTrigger>,
    Arc<Mutex<Option<Vec<CommandResult>>>>,
) {
    let (inner, control) = make_inner(planner.clone(), None).await;
    let (tx, rx) = mpsc::channel(8);
    let overflow = Arc::new(Mutex::new(None));
    let host = SessionHost::new(inner.clone(), tx, overflow.clone(), String::new(), planner);
    (inner, control, host, rx, overflow)
}

#[tokio::test]
async fn notice_bubble_only_sends_ink_without_clear_or_history() {
    use crate::skydive::executor::{notice_actions, send_notice_bubble_with_timeout};
    let planner = Arc::new(
        planner::Planner::new(
            codexs_core::skydive_config::PlannerConfig {
                enabled: true,
                ..Default::default()
            },
            String::new(),
            None,
        )
        .unwrap(),
    );
    let (inner, control, _host, _rx, _overflow) = test_host(Some(planner)).await;
    let actions = notice_actions(&inner, "Planner: Waiting for a typed goal.");
    assert_eq!(actions.len(), 1, "notice 只发一条 ink：{actions:?}");
    assert_eq!(actions[0]["type"], "computer.ink");
    assert_eq!(actions[0]["tool"], "text1");
    assert!(
        actions
            .iter()
            .all(|action| action["type"] != "computer.annotations.clear"),
        "notice 不得发 annotations.clear"
    );
    inner.clock.on_sender_report(1, 100u64 << 32, 90_000);
    inner.clock.on_video_rtp(90_000 + 900);
    let result = send_notice_bubble_with_timeout(
        &inner,
        "Planner: Waiting for a typed goal.",
        std::time::Duration::from_secs(1),
    )
    .await;
    assert!(result.is_err(), "未连接通道发送应报错：{result:?}");
    assert_eq!(inner.commands.load(Ordering::Relaxed), 1);
    assert!(lock(&inner.display_only).contains("cmd-1"));
    assert!(
        lock(&inner.history).entries().is_empty(),
        "notice 不得写 History"
    );
    let meta = control
        .take_command_meta("cmd-1")
        .expect("应登记命令元数据");
    assert_eq!(meta.kind, "computer.ink");
    assert!(
        meta.reply.is_none(),
        "notice 不登记 reply（不回灌 Observation::Reply）"
    );
}

#[tokio::test]
async fn notice_waits_for_capture_and_skips_when_no_frame() {
    use crate::skydive::executor::send_notice_bubble_with_timeout;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "codexs-notice-{}-{nanos}.jsonl",
        std::process::id()
    ));
    let log = Arc::new(LogSink::open(&path, "info").expect("打开测试日志"));
    let (inner, _control) = make_inner(None, Some(log)).await;
    send_notice_bubble_with_timeout(
        &inner,
        "Planner: Waiting for a typed goal.",
        std::time::Duration::from_millis(40),
    )
    .await
    .expect("超时应静默跳过");
    assert_eq!(inner.commands.load(Ordering::Relaxed), 0);
    assert!(lock(&inner.history).entries().is_empty());
    let text = std::fs::read_to_string(&path).expect("读取测试日志");
    assert!(
        text.contains("planner_notice_skipped capture_ms=0"),
        "log={text}"
    );
    inner.clock.on_sender_report(1, 100u64 << 32, 90_000);
    inner.clock.on_video_rtp(90_000 + 900);
    let result = send_notice_bubble_with_timeout(
        &inner,
        "Planner: Waiting for a typed goal.",
        std::time::Duration::from_secs(1),
    )
    .await;
    assert!(result.is_err(), "有帧后应进入发送：{result:?}");
    assert_eq!(inner.commands.load(Ordering::Relaxed), 1);
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn update_queue_text_does_not_bump_generation_or_drop_inflight_result() {
    let planner = Arc::new(
        planner::Planner::new(
            codexs_core::skydive_config::PlannerConfig {
                enabled: true,
                mode: "continuous".into(),
                ..Default::default()
            },
            String::new(),
            Some("Sort".into()),
        )
        .unwrap(),
    );
    let (inner, control, host, mut rx, _overflow) = test_host(Some(planner)).await;
    let generation = control.current_generation();
    control.register_command_gen("cmd-1", generation);
    control.register_command("cmd-1", "computer.click", None);
    let text = "[Planner] Directive: open browser Queue: 1. press enter";
    let event = serde_json::json!({
        "event_id": "evt-u1",
        "type": "input.text.append",
        "text": text,
        "source": "typed",
        "submission_id": "sub-u1",
    });
    planner::PlannerHost::send_event(&host, &event);
    assert_eq!(
        control.current_generation(),
        generation,
        "UpdateQueue 文本不得 bump 世代"
    );
    assert_eq!(lock(&inner.request).as_str(), text);
    assert_eq!(lock(&inner.history).entries().last().unwrap().text, text);
    assert!(rx.try_recv().is_ok(), "应触发执行器 turn");
    let results = [command_result("cmd-1", "succeeded", None)];
    let (kept, wakes) = collect_command_results(
        None,
        &control,
        None,
        &inner.history,
        &inner.display_only,
        &inner.candidates,
        &results,
    );
    assert_eq!(kept.len(), 1);
    assert!(wakes, "在途命令结果应保留并唤醒模型");
    assert!(control.take_command_meta("cmd-1").is_none());
}

#[tokio::test]
async fn frame_sample_epoch_is_zero_and_freshness_tracks_decoded_frames() {
    let (inner, _control, host, _rx, _overflow) = test_host(None).await;
    assert!(next_sample(&inner.media).is_none());
    assert_eq!(planner::PlannerHost::fresh_epoch(&host), None);
    for payload in crate::skydive::executor::e2e_support::encode_h264_payloads() {
        inner.media.push_h264_rtp_payload(&payload);
    }
    assert!(inner.media.stats().frames_decoded > 0, "应解出一帧");
    let (sampled_epoch, jpeg) = next_sample(&inner.media).expect("应交付帧");
    assert_eq!(sampled_epoch, 0, "epoch 恒为 0（捕获代次）");
    assert_eq!(planner::PlannerHost::fresh_epoch(&host), Some(0));
    assert_eq!(
        jpeg,
        inner.media.latest_frame().expect("最新帧").jpeg.as_slice()
    );
}

#[test]
fn candidate_pending_cleans_orphan_command_meta() {
    let planner = Arc::new(
        planner::Planner::new(
            codexs_core::skydive_config::PlannerConfig {
                enabled: true,
                ..Default::default()
            },
            String::new(),
            None,
        )
        .unwrap(),
    );
    let control = SessionControl::with_planner(Some(planner));
    for id in ["cmd-1", "cmd-2"] {
        control.register_command_gen(id, 0);
        control.register_command(id, "computer.click", None);
    }
    let candidates = Mutex::new(CandidateGroups::default());
    lock(&candidates).register(1, &["cmd-1".to_string(), "cmd-2".to_string()]);
    let history = Mutex::new(History::default());
    let display_only = Mutex::new(HashSet::new());
    let (kept, wakes) = collect_command_results(
        None,
        &control,
        None,
        &history,
        &display_only,
        &candidates,
        &[
            command_result("cmd-1", "skipped", Some("stale_context")),
            command_result("cmd-2", "succeeded", None),
        ],
    );
    assert_eq!(kept.len(), 1);
    assert!(wakes);
    assert!(
        control.take_command_meta("cmd-1").is_none(),
        "Pending 分支的 skip 候选不得残留 CommandMeta"
    );
    assert!(control.take_command_meta("cmd-2").is_none());
}

#[tokio::test]
async fn host_release_bumps_generation_before_text_injection() {
    let planner = Arc::new(
        planner::Planner::new(
            codexs_core::skydive_config::PlannerConfig {
                enabled: true,
                mode: "step".into(),
                ..Default::default()
            },
            String::new(),
            Some("Sort".into()),
        )
        .unwrap(),
    );
    let (inner, control, host, mut rx, overflow) = test_host(Some(planner)).await;
    let generation = control.current_generation();
    lock(&inner.candidates).register(1, &["cmd-old".to_string()]);
    control.register_command_gen("cmd-old", generation);
    lock(&inner.display_only).insert("cmd-bubble".to_string());
    *lock(&overflow) = Some(vec![command_result("cmd-old", "succeeded", None)]);
    planner::PlannerHost::release(&host);
    assert_eq!(control.current_generation(), generation + 1);
    assert_eq!(lock(&inner.candidates).open_groups(), 0);
    assert!(lock(&inner.display_only).is_empty());
    assert!(lock(&overflow).is_none());
    // 旧世代在途命令结果作废。
    let (kept, wakes) = collect_command_results(
        None,
        &control,
        None,
        &inner.history,
        &inner.display_only,
        &inner.candidates,
        &[command_result("cmd-old", "succeeded", None)],
    );
    assert!(kept.is_empty() && !wakes);
    // release 先于文本注入：世代已 +1 再 push_trigger，新指令那轮的命令不因世代被丢弃。
    let event = serde_json::json!({
        "event_id": "evt-r1",
        "type": "input.text.append",
        "text": "[Planner] Directive: Click Blue",
        "source": "typed",
        "submission_id": "sub-r1",
    });
    planner::PlannerHost::send_event(&host, &event);
    assert_eq!(control.current_generation(), generation + 1);
    assert!(rx.try_recv().is_ok(), "注入事件应触发 turn");
    let turn_generation = control.current_generation();
    control.register_command_gen("cmd-new", turn_generation);
    let (kept, wakes) = collect_command_results(
        None,
        &control,
        None,
        &inner.history,
        &inner.display_only,
        &inner.candidates,
        &[command_result("cmd-new", "succeeded", None)],
    );
    assert_eq!(kept.len(), 1, "新世代命令结果不得因世代被丢弃");
    assert!(wakes);
}

#[tokio::test]
async fn planner_applies_decision_when_new_frames_arrive_during_review() -> anyhow::Result<()> {
    use crate::skydive::executor::e2e_support::{
        STEP_TIMEOUT, encode_h264_payloads, next_planner_request, planner_response,
        spawn_fake_planner,
    };
    let mut fake = spawn_fake_planner().await;
    let model = "planner-fresh-frame-test";
    planner::register_test_endpoint(model, &fake.endpoint);
    let cfg = codexs_core::skydive_config::PlannerConfig {
        enabled: true,
        mode: "step".into(),
        tools: "limited".into(),
        model: model.into(),
        interval_seconds: 3600,
        ..Default::default()
    };
    let planner =
        Arc::new(planner::Planner::new(cfg, String::new(), Some("Check".into())).unwrap());
    let (inner, _control, host, mut rx, _overflow) = test_host(Some(planner.clone())).await;
    let host: Arc<dyn planner::PlannerHost> = Arc::new(host);
    for payload in encode_h264_payloads() {
        inner.media.push_h264_rtp_payload(&payload);
    }
    let frame_watcher =
        crate::skydive::executor::spawn_frame_watcher(planner.clone(), inner.media.clone());
    let run_planner = planner.clone();
    let run_host = host.clone();
    let planner_task = tokio::spawn(async move {
        let _ = run_planner.run(run_host).await;
    });
    let request = next_planner_request(&mut fake, STEP_TIMEOUT).await;
    // 模型调用期间再解码新帧：epoch 恒 0 + 2 秒新鲜度，决策仍应被应用。
    for payload in encode_h264_payloads() {
        inner.media.push_h264_rtp_payload(&payload);
    }
    assert!(inner.media.stats().frames_decoded >= 2);
    request
        .reply
        .send(planner_response("set_directive", "m", "Click Blue"))
        .unwrap();
    let trigger = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("等待 turn 触发超时")
        .expect("触发通道关闭");
    assert!(trigger.results.is_empty() && trigger.voice.is_none());
    assert_eq!(
        lock(&inner.request).as_str(),
        "[Planner] Directive: Click Blue"
    );
    assert_eq!(
        lock(&inner.history).entries().last().unwrap().text,
        "[Planner] Directive: Click Blue"
    );
    planner_task.abort();
    frame_watcher.abort();
    Ok(())
}
