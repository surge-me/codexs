//! 本机回环 E2E：webrtc-rs 客户端 PeerConnection + 假 OpenAI HTTP 服务 + 原生信令。
//! 假 OpenAI 服务与 H264 帧注入在 `executor::e2e_support`（受 800 行上限约束寄放）。
use crate::handlers_extra4_tests::{TempDir, setup};
use crate::skydive::executor::e2e_support::*;
use crate::skydive::planner::register_test_endpoint;
use crate::state::RuntimeData;
use codexs_core::config::CodexsConfig;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use webrtc::api::APIBuilder;
use webrtc::api::interceptor_registry::register_default_interceptors;
use webrtc::api::media_engine::MediaEngine;
use webrtc::api::setting_engine::SettingEngine;
use webrtc::data_channel::RTCDataChannel;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::interceptor::registry::Registry;
use webrtc::peer_connection::RTCPeerConnection;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::rtp_transceiver::rtp_codec::RTCRtpCodecCapability;
use webrtc::track::track_local::track_local_static_rtp::TrackLocalStaticRTP;
const QUIET_WAIT: Duration = Duration::from_millis(600);
// ---- 客户端 WebRTC 回环 ----
struct ClientOffer {
    pc: Arc<RTCPeerConnection>,
    dc: Arc<RTCDataChannel>,
    messages: mpsc::UnboundedReceiver<DataChannelMessage>,
    open_rx: oneshot::Receiver<()>,
    offer_sdp: String,
}
async fn create_client_offer() -> ClientOffer {
    create_client_offer_inner(false).await.0
}
async fn create_client_offer_with_video() -> (ClientOffer, Arc<TrackLocalStaticRTP>) {
    let (offer, track) = create_client_offer_inner(true).await;
    (offer, track.expect("video track"))
}
async fn create_client_offer_inner(
    with_video: bool,
) -> (ClientOffer, Option<Arc<TrackLocalStaticRTP>>) {
    let mut media_engine = MediaEngine::default();
    media_engine
        .register_default_codecs()
        .expect("注册客户端编解码器失败");
    let mut setting_engine = SettingEngine::default();
    setting_engine.set_include_loopback_candidate(true);
    let mut registry = Registry::new();
    registry =
        register_default_interceptors(registry, &mut media_engine).expect("注册客户端拦截器失败");
    let api = APIBuilder::new()
        .with_media_engine(media_engine)
        .with_setting_engine(setting_engine)
        .with_interceptor_registry(registry)
        .build();
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration {
            ice_servers: vec![],
            ..Default::default()
        })
        .await
        .expect("创建客户端 PeerConnection 失败"),
    );
    // 与真实 Skydive 客户端一致：negotiated=true、id 0、label ""、有序可靠（补证 §3）。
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
        .expect("创建客户端数据通道失败");
    let (msg_tx, messages) = mpsc::unbounded_channel();
    dc.on_message(Box::new(move |message: DataChannelMessage| {
        let msg_tx = msg_tx.clone();
        Box::pin(async move {
            let _ = msg_tx.send(message);
        })
    }));
    let (open_tx, open_rx) = oneshot::channel();
    let open_tx = Mutex::new(Some(open_tx));
    dc.on_open(Box::new(move || {
        if let Some(tx) = open_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        Box::pin(async {})
    }));
    let track = if with_video {
        let track = Arc::new(TrackLocalStaticRTP::new(
            RTCRtpCodecCapability {
                mime_type: "video/H264".to_string(),
                clock_rate: 90_000,
                ..Default::default()
            },
            "video".to_string(),
            "skydive".to_string(),
        ));
        pc.add_track(track.clone())
            .await
            .expect("添加客户端视频轨失败");
        Some(track)
    } else {
        None
    };
    let offer = pc.create_offer(None).await.expect("create_offer 失败");
    let mut gathering = pc.gathering_complete_promise().await;
    pc.set_local_description(offer)
        .await
        .expect("set_local_description(offer) 失败");
    let _ = tokio::time::timeout(STEP_TIMEOUT, gathering.recv()).await;
    let offer_sdp = pc
        .local_description()
        .await
        .expect("offer local_description 为空")
        .sdp;
    (
        ClientOffer {
            pc,
            dc,
            messages,
            open_rx,
            offer_sdp,
        },
        track,
    )
}
/// E2E 默认 `skydive` 服务配置：native + 主控假服务；`planner` 默认 `off`（旧单层断言不变），
fn native_services(base_url: &str) -> Value {
    json!({
        "skydive": {
            "mode": "native",
            "base_url": base_url,
            "api_key": "test-key",
            "model": "main-model",
            "vision": false,
            "audio": "none",
            "asr": {"base_url": "", "api_key": "", "model": ""},
            "guardian": {"mode": "main"},
            "planner": {"enabled": false},
            "reasoning_effort": "medium",
            "speed": "balanced",
            "frame_interval_ms": 1000,
            "max_frames": 8
        }
    })
}
async fn connect_client(
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    client: ClientOffer,
) -> ConnectedClient {
    let ClientOffer {
        pc,
        dc,
        mut messages,
        mut open_rx,
        offer_sdp,
    } = client;
    let (session_id, answer_sdp) = start_session(runtime, cfg, &offer_sdp).await;
    let answer = RTCSessionDescription::answer(answer_sdp).expect("构造 answer SDP 失败");
    pc.set_remote_description(answer)
        .await
        .expect("set_remote_description(answer) 失败");
    tokio::time::timeout(STEP_TIMEOUT, &mut open_rx)
        .await
        .expect("等待数据通道打开超时")
        .expect("open 信号被丢弃");
    let created = next_json(&mut messages).await;
    assert_eq!(created["type"], "session.created");
    assert_eq!(created["session"]["id"], session_id.as_str());
    // 客户端 sub_14087DD30 逐项比对：state_revision / history 必须回显 offer 请求值，
    // window_index 必须存在且 ≥0（2026-12-28 frida 实测，缺任一项即销毁连接）。
    assert_eq!(created["session"]["state_revision"], 0);
    assert_eq!(
        created["session"]["history"]["id"],
        "418F5DFA-E6B3-40BD-9A4D-7913931E38DC"
    );
    assert_eq!(created["session"]["history"]["number"], 16);
    assert_eq!(created["session"]["history"]["resume"], false);
    assert_eq!(created["session"]["history"]["retention_days"], 30);
    assert_eq!(created["session"]["history"]["remaining_items"], 0);
    assert_eq!(created["session"]["window_index"], 0);
    ConnectedClient { pc, dc, messages }
}
async fn expect_no_message(
    messages: &mut mpsc::UnboundedReceiver<DataChannelMessage>,
    wait: Duration,
) {
    match tokio::time::timeout(wait, messages.recv()).await {
        Err(_) => {}
        Ok(Some(message)) => panic!("不应收到新消息：{}", String::from_utf8_lossy(&message.data)),
        Ok(None) => panic!("数据通道意外关闭"),
    }
}
// ---- E2E 用例 ----
#[tokio::test(flavor = "multi_thread")]
async fn e2e_turn_guardian_commands_and_results_roundtrip() {
    let fake = spawn_fake_openai(FakeScript::new(
        &[
            r#"{"say":"","actions":[{"type":"computer.move","x":{"absolute":10},"y":{"absolute":20}}]}"#,
            r#"{"say":"","actions":[]}"#,
        ],
        &[r#"{"outcome":"allowed"}"#],
    ))
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-ok");
    runtime.services = native_services(&fake.base_url);
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-1","text":"move the mouse","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    assert_eq!(accepted["delivery"], "inference_transport");
    assert_eq!(accepted["client_event_id"], "evt-1");
    // 补证 §4：待确认投递要求 submission_id == client_event_id。
    assert_eq!(accepted["submission_id"], "evt-1");
    let started = next_json(&mut client.messages).await;
    assert_eq!(started["type"], "computer.safety.started");
    assert_eq!(started["check_id"], "chk-1");
    let finished = next_json(&mut client.messages).await;
    assert_eq!(finished["type"], "computer.safety.finished");
    assert_eq!(finished["check_id"], "chk-1");
    assert_eq!(finished["outcome"], "allowed");
    let begin = next_json(&mut client.messages).await;
    assert_eq!(begin["type"], "computer.commands");
    assert_eq!(begin["batch_seq"], 1);
    assert_eq!(begin["updates"][0]["op"], "begin");
    assert_eq!(begin["updates"][0]["command_id"], "cmd-1");
    assert_eq!(begin["updates"][0]["command"]["type"], "computer.move");
    assert_eq!(begin["updates"][0]["command"]["x"]["absolute"], 10);
    assert_eq!(begin["updates"][0]["command"]["y"]["absolute"], 20);
    assert_eq!(begin["updates"][0]["input_video_capture_ntp_ms"], 0);
    let ready = next_json(&mut client.messages).await;
    assert_eq!(ready["type"], "computer.commands");
    assert_eq!(ready["batch_seq"], 2);
    assert_eq!(ready["updates"][0]["op"], "ready");
    assert_eq!(ready["updates"][0]["command_id"], "cmd-1");
    // 补证 §2：ready 也必须带完整 command 与 input_video_capture_ntp_ms。
    assert_eq!(
        ready["updates"][0]["command"],
        begin["updates"][0]["command"]
    );
    assert_eq!(ready["updates"][0]["input_video_capture_ntp_ms"], 0);
    send_event(
        &client,
        json!({
            "type": "computer.command.results",
            "event_id": "evt-2",
            "results": [{"command_id": "cmd-1", "status": "succeeded", "timestamp": 1.5}]
        }),
    )
    .await;
    wait_for_calls(&fake.script, |script| script.main_calls >= 2).await;
    expect_no_message(&mut client.messages, QUIET_WAIT).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 2);
        assert_eq!(guard.guardian_calls, 1);
        let gbody: Value =
            serde_json::from_str(&guard.guardian_bodies[0]).expect("Guardian 请求体不是 JSON");
        assert!(
            gbody.get("reasoning_effort").is_none(),
            "Guardian 不带 reasoning_effort"
        );
        // offer `session.context` 的 Screen/inspect 解析结果必须进入主控用户消息（模型据此换算坐标）。
        assert!(
            guard.main_bodies[0].contains("Screen size: 1024x576"),
            "主控请求缺少 Screen size"
        );
        assert!(
            !guard.main_bodies[0].contains("Frame size:"),
            "无解码帧（vision=false）时不得把 inspect 当作 Frame size 输出"
        );
    }
    // 会话日志：`model_request` 带解码帧尺寸（本用例 vision=false 无帧 → none），有动作时记 `model_actions raw=`。
    let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
    assert!(
        log_text.contains(
            "model_request frames=0 jpeg_bytes=0 base64_bytes=0 frame_size=none inspect=1504x846"
        ),
        "model_request 日志必须带 frame_size（无解码帧时为 none）与 inspect 对照"
    );
    assert!(
        log_text.contains("model_actions raw="),
        "有动作时必须记 model_actions raw= 日志"
    );
    send_event(&client, json!({"type":"session.close","event_id":"evt-3"})).await;
    let closed = next_json(&mut client.messages).await;
    assert_eq!(closed["type"], "session.closed");
    assert_eq!(closed["reason"], "server_closed");
    let _ = client.pc.close().await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_guardian_blocked_sends_no_commands() {
    let fake = spawn_fake_openai(FakeScript::new(
        &[r#"{"say":"","actions":[{"type":"computer.click","button":"left"}]}"#],
        &[r#"{"outcome":"blocked","explanation":"too risky"}"#],
    ))
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-blocked");
    runtime.services = native_services(&fake.base_url);
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-b1","text":"click it","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    let started = next_json(&mut client.messages).await;
    assert_eq!(started["type"], "computer.safety.started");
    assert_eq!(started["check_id"], "chk-1");
    let finished = next_json(&mut client.messages).await;
    assert_eq!(finished["type"], "computer.safety.finished");
    assert_eq!(finished["check_id"], "chk-1");
    assert_eq!(finished["outcome"], "blocked");
    assert_eq!(finished["explanation"], "too risky");
    expect_no_message(&mut client.messages, QUIET_WAIT).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 1);
        assert_eq!(guard.guardian_calls, 1);
    }
    let _ = client.pc.close().await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_say_becomes_on_screen_label() {
    let fake = spawn_fake_openai(FakeScript::new(
        &[r#"{"say":"Hello\nfrom Skydive","actions":[]}"#],
        &[],
    ))
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-say-label");
    runtime.services = native_services(&fake.base_url);
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-s1","text":"say hello","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    // 回复气泡：clear 与 ink（text1）各一条（测试没有 SR/视频帧，换算基准为 0 → 每条只发 capture_ms=0 的
    // 一条候选，见 agent::capture_candidates；客户端必以 stale_context 跳过），每条先 safety.started →
    // safety.finished(allowed)，再 begin → ready 两条 computer.commands；Guardian 不参与（文本由服务端生成）。
    // "Hello from Skydive" = 18 字符 → 宽 126 → 半宽 63 → x = 512 - 63 = 449；y = 576 / 9 = 64。
    // Ink 字段与 type 同层，points 是 "x,y" 点串，size 取 offer 声明的 text1 默认字号 10.7。
    let clear = json!({"type": "computer.annotations.clear"});
    let ink = json!({
        "type": "computer.ink",
        "tool": "text1",
        "size": 10.7,
        "points": ["449,64"],
        "text": "Hello from Skydive"
    });
    let expected = [("cmd-1", 0, clear.clone()), ("cmd-2", 0, ink)];
    let mut seq = 0u64;
    for (index, (command_id, capture, command)) in expected.into_iter().enumerate() {
        let check_id = format!("chk-{}", index + 1);
        let started = next_json(&mut client.messages).await;
        assert_eq!(started["type"], "computer.safety.started");
        assert_eq!(started["check_id"], check_id.as_str());
        let finished = next_json(&mut client.messages).await;
        assert_eq!(finished["type"], "computer.safety.finished");
        assert_eq!(finished["check_id"], check_id.as_str());
        assert_eq!(finished["outcome"], "allowed");
        for op in ["begin", "ready"] {
            seq += 1;
            let event = next_json(&mut client.messages).await;
            assert_eq!(event["type"], "computer.commands");
            assert_eq!(event["batch_seq"], seq);
            assert_eq!(event["updates"][0]["op"], op);
            assert_eq!(event["updates"][0]["command_id"], json!(command_id));
            assert_eq!(
                event["updates"][0]["input_video_capture_ntp_ms"],
                json!(capture)
            );
            assert_eq!(event["updates"][0]["command"], command);
        }
    }
    // 客户端结果回传（skipped/succeeded 混合）：气泡命令结果只记历史，不再触发主控调用（防模型对自己的气泡反复回话）。
    send_event(
        &client,
        json!({"type":"computer.command.results","event_id":"evt-s2","results":[
        {"command_id":"cmd-1","status":"skipped","code":"stale_context","timestamp":1.0},
        {"command_id":"cmd-2","status":"succeeded","timestamp":1.1}]}),
    )
    .await;
    tokio::time::sleep(QUIET_WAIT).await;
    expect_no_message(&mut client.messages, QUIET_WAIT).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 1);
        assert_eq!(guard.guardian_calls, 0);
    }
    send_event(&client, json!({"type":"session.close","event_id":"evt-s3"})).await;
    let closed = next_json(&mut client.messages).await;
    assert_eq!(closed["type"], "session.closed");
    let _ = client.pc.close().await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_say_bubble_precedes_model_action_and_guardian_checks_only_action() {
    let fake = spawn_fake_openai(FakeScript::new(
        &[r#"{"say":"Stopping now","actions":[{"type":"computer.stop"}]}"#],
        &[r#"{"outcome":"allowed"}"#],
    ))
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-say-action");
    runtime.services = native_services(&fake.base_url);
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-m1","text":"please stop","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    // 顺序：先气泡（cmd-1 clear、cmd-2 ink，chk-1/chk-2 不调 Guardian），再模型动作（chk-3 调 Guardian，
    // cmd-3 computer.stop）；命令号连续、batch_seq 连续。"Stopping now" = 12 字符 → 宽 84 → 半宽 42 →
    // x = 512 - 42 = 470；y = 64。
    let clear = json!({"type": "computer.annotations.clear"});
    let ink = json!({
        "type": "computer.ink",
        "tool": "text1",
        "size": 10.7,
        "points": ["470,64"],
        "text": "Stopping now"
    });
    let stop = json!({"type": "computer.stop"});
    let expected = [("cmd-1", clear), ("cmd-2", ink), ("cmd-3", stop)];
    let mut seq = 0u64;
    for (index, (command_id, command)) in expected.into_iter().enumerate() {
        let check_id = format!("chk-{}", index + 1);
        let started = next_json(&mut client.messages).await;
        assert_eq!(started["type"], "computer.safety.started");
        assert_eq!(started["check_id"], check_id.as_str());
        let finished = next_json(&mut client.messages).await;
        assert_eq!(finished["type"], "computer.safety.finished");
        assert_eq!(finished["check_id"], check_id.as_str());
        assert_eq!(finished["outcome"], "allowed");
        for op in ["begin", "ready"] {
            seq += 1;
            let event = next_json(&mut client.messages).await;
            assert_eq!(event["type"], "computer.commands");
            assert_eq!(event["batch_seq"], seq);
            assert_eq!(event["updates"][0]["op"], op);
            assert_eq!(event["updates"][0]["command_id"], json!(command_id));
            assert_eq!(event["updates"][0]["input_video_capture_ntp_ms"], json!(0));
            assert_eq!(event["updates"][0]["command"], command);
        }
    }
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 1);
        assert_eq!(guard.guardian_calls, 1);
    }
    send_event(&client, json!({"type":"session.close","event_id":"evt-m2"})).await;
    let closed = next_json(&mut client.messages).await;
    assert_eq!(closed["type"], "session.closed");
    let _ = client.pc.close().await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_model_failure_sends_error_event() {
    let fake = spawn_fake_openai(FakeScript::failing(500)).await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-fail");
    runtime.services = native_services(&fake.base_url);
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-f1","text":"hello","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    let error = next_json(&mut client.messages).await;
    assert_eq!(error["type"], "error");
    assert_eq!(error["error"]["code"], "model_error");
    let message = error["error"]["message"].as_str().unwrap_or("");
    assert!(message.contains("500"), "message={message:?}");
    expect_no_message(&mut client.messages, QUIET_WAIT).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 1);
        assert_eq!(guard.guardian_calls, 0);
    }
    let _ = client.pc.close().await;
}
async fn wait_for_ready(messages: &mut mpsc::UnboundedReceiver<DataChannelMessage>) -> String {
    loop {
        let event = next_json(messages).await;
        if event["type"] == "computer.commands" && event["updates"][0]["op"] == "ready" {
            return event["updates"][0]["command_id"]
                .as_str()
                .unwrap_or("")
                .to_string();
        }
    }
}
fn planner_context(body: &Value) -> Value {
    let last = body["input"].as_array().unwrap().last().unwrap();
    assert!(
        last["content"][1]["image_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    serde_json::from_str(last["content"][0]["text"].as_str().unwrap()).unwrap()
}
fn reply(request: PlannerRequest, body: String) {
    request.reply.send(body).unwrap();
}
fn main_body(fake: &FakeOpenAi, index: usize) -> String {
    fake.script.lock().unwrap().main_bodies[index].clone()
}
async fn planner_session(
    tag: &str,
    mode: &str,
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
    let fake = spawn_fake_openai(FakeScript::new(main_replies, &[])).await;
    let planner = spawn_fake_planner().await;
    let (dir, cfg, mut runtime) = setup(tag);
    let model = unique_planner_model(tag);
    register_test_endpoint(&model, &planner.endpoint);
    let mut services = native_services(&fake.base_url);
    services["skydive"]["vision"] = json!(true);
    services["skydive"]["guardian"]["mode"] = json!("off");
    services["skydive"]["planner"] = json!({
        "enabled": true, "mode": mode, "tools": "limited", "model": model,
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
async fn send_text(client: &mut ConnectedClient, event_id: &str, text: &str) {
    let event =
        json!({"type":"input.text.append","event_id":event_id,"text":text,"source":"typed"});
    send_event(client, event).await;
    let accepted = wait_event(&mut client.messages, |e| {
        e["type"] == "input.accepted" && e["client_event_id"] == event_id
    })
    .await;
    assert_eq!(accepted["client_event_id"], event_id);
}
async fn close_session(client: &mut ConnectedClient) {
    send_event(
        client,
        json!({"type":"session.close","event_id":"evt-close"}),
    )
    .await;
    wait_event(&mut client.messages, |e| e["type"] == "session.closed").await;
    let _ = client.pc.close().await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_limited_directive_report_update_queue() {
    let (_dir, _cfg, fake, mut planner, mut client, _track, frames) = planner_session(
        "limited",
        "continuous",
        &[
            r#"{"say":"","report":"clicked the address bar","actions":[{"type":"computer.click","button":"left"}]}"#,
            r#"{"say":"","report":"pressed enter","actions":[]}"#,
        ],
    )
    .await;
    send_text(&mut client, "evt-p1", "open example.com").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    let ctx = planner_context(&request.body);
    assert_eq!(ctx["task"]["goal"], "open example.com");
    assert_eq!(ctx["task"]["directive"], Value::Null);
    assert!(
        ctx["session_context"]
            .as_str()
            .unwrap()
            .starts_with("Screen 1024×576")
    );
    let plan = json!({"memory":"m","text":"open browser","queue":["click the address bar","type example.com"]});
    reply(request, planner_tool_response("set_plan", plan));
    wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
    let body = main_body(&fake, 0);
    assert!(
        body.contains("[Planner] Directive: open browser"),
        "body={body}"
    );
    assert!(
        body.contains("Queue: 1. click the address bar"),
        "body={body}"
    );
    assert!(body.contains("2. type example.com"), "body={body}");
    wait_click_ready(&mut client).await;
    let request = next_planner_request(&mut planner, Duration::from_secs(8)).await;
    let ctx = planner_context(&request.body);
    assert_eq!(ctx["task"]["directive"]["accepted"], true);
    assert_eq!(ctx["task"]["progress"]["new_reports"], 1);
    assert!(
        ctx["task"]["progress"]["reports"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == "clicked the address bar")
    );
    let update = json!({"memory":"","queue":["press enter"]});
    reply(request, planner_tool_response("update_queue", update));
    wait_for_calls(&fake.script, |s| s.main_calls >= 2).await;
    assert!(
        main_body(&fake, 1).contains("[Planner] Directive: open browser Queue: 1. press enter")
    );
    frames.abort();
    close_session(&mut client).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn e2e_planner_hold_releases_stale_commands() {
    let (_dir, cfg, fake, mut planner, mut client, _track, frames) = planner_session(
        "hold",
        "step",
        &[
            r#"{"say":"","actions":[{"type":"computer.click","button":"left"}]}"#,
            r#"{"say":"","actions":[]}"#,
            r#"{"say":"","actions":[]}"#,
        ],
    )
    .await;
    send_text(&mut client, "evt-h1", "click it").await;
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    assert_eq!(planner_context(&request.body)["task"]["goal"], "click it");
    reply(
        request,
        planner_response("set_directive", "m", "Click Blue"),
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 1).await;
    let command_id = wait_click_ready(&mut client).await;
    send_text(&mut client, "evt-h2", "stop that").await;
    let release = wait_event(&mut client.messages, |e| {
        e["type"] == "computer.commands" && e["updates"][0]["command"]["type"] == "computer.release"
    })
    .await;
    assert_eq!(release["updates"][0]["op"], "begin");
    assert_eq!(
        release["updates"][0]["command"],
        json!({"type":"computer.release"})
    );
    let release_ready = wait_event(&mut client.messages, |e| {
        e["type"] == "computer.commands"
            && e["updates"][0]["op"] == "ready"
            && e["updates"][0]["command"]["type"] == "computer.release"
    })
    .await;
    assert_eq!(
        release_ready["updates"][0]["command_id"],
        release["updates"][0]["command_id"]
    );
    let request = next_planner_request(&mut planner, STEP_TIMEOUT).await;
    let ctx = planner_context(&request.body);
    assert_eq!(
        ctx["task"]["directive"],
        Value::Null,
        "修正后 directive 应被 hold 清空"
    );
    assert_eq!(ctx["task"]["updates"], json!(["stop that"]));
    wait_for_calls(&fake.script, |s| s.main_calls >= 2).await;
    let body = main_body(&fake, 1);
    assert!(body.contains("[Planner] Hold"), "body={body}");
    assert!(!body.contains("/planner"));
    let result = json!({"type":"computer.command.results","event_id":"evt-h3","results":[{"command_id":command_id,"status":"succeeded","timestamp":1.0}]});
    send_event(&client, result).await;
    tokio::time::sleep(QUIET_WAIT).await;
    assert_eq!(
        fake.script.lock().unwrap().main_calls,
        2,
        "HOLD 后旧命令结果不得唤醒模型"
    );
    let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
    assert!(
        log_text.contains("stale_generation command_id="),
        "日志缺少 stale_generation"
    );
    assert!(
        log_text.contains("planner_release generation="),
        "日志缺少 planner_release"
    );
    assert!(
        log_text.contains("planner_release_command command_id="),
        "日志缺少 planner_release_command"
    );
    reply(
        request,
        planner_response("set_directive", "", "Click Green"),
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 3).await;
    assert!(main_body(&fake, 2).contains("[Planner] Directive: Click Green"));
    frames.abort();
    close_session(&mut client).await;
}
#[path = "native_e2e_planner_tests.rs"]
mod planner_tests;
#[tokio::test(flavor = "multi_thread")]
async fn e2e_generation_gate_discards_stale_command_results() {
    let fake = spawn_fake_openai(FakeScript::new(
        &[
            r#"{"say":"","actions":[{"type":"computer.click","button":"left"}]}"#,
            r#"{"say":"","actions":[]}"#,
        ],
        &[],
    ))
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-gate");
    runtime.services = native_services(&fake.base_url);
    runtime.services["skydive"]["guardian"]["mode"] = json!("off");
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-g1","text":"click","source":"typed"}),
    )
    .await;
    assert_eq!(
        next_json(&mut client.messages).await["type"],
        "input.accepted"
    );
    let command_id = wait_for_ready(&mut client.messages).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-g2","text":"stop","source":"typed"}),
    )
    .await;
    assert_eq!(
        next_json(&mut client.messages).await["type"],
        "input.accepted"
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 2).await;
    send_event(
        &client,
        json!({"type":"computer.command.results","event_id":"evt-g3","results":[{"command_id":command_id,"status":"succeeded","timestamp":1.0}]}),
    )
    .await;
    expect_no_message(&mut client.messages, QUIET_WAIT).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 2, "旧命令结果不得唤醒模型");
    }
    let log_text = std::fs::read_to_string(&cfg.log.file).expect("读取 E2E 会话日志失败");
    assert!(
        log_text.contains("stale_generation command_id=cmd-1 gen=1 current=2"),
        "日志缺少 stale_generation"
    );
    assert!(log_text.contains("wakes_model=false"), "旧结果不应唤醒模型");
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-g4","text":"check","source":"typed"}),
    )
    .await;
    assert_eq!(
        next_json(&mut client.messages).await["type"],
        "input.accepted"
    );
    wait_for_calls(&fake.script, |s| s.main_calls >= 3).await;
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            !guard.main_bodies[2].contains("cmd-1 succeeded"),
            "旧命令结果不得写入历史"
        );
        assert!(
            guard.main_bodies[2].contains("[user] click")
                && guard.main_bodies[2].contains("[user] stop")
        );
    }
    send_event(&client, json!({"type":"session.close","event_id":"evt-g5"})).await;
    assert_eq!(
        next_json(&mut client.messages).await["type"],
        "session.closed"
    );
    let _ = client.pc.close().await;
}
#[path = "native_e2e_guardian_tests.rs"]
mod guardian_tests;
