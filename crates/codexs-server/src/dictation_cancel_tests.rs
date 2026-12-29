//! 听写翻译器复核修复的补充测试（由 `dictation_translate.rs` 以 `#[path]` 引入）：
//! 客户端数值上限（中-1）、setup 写失败降级（低-1）与上游 error 后回 Close 帧（低-4）。

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::*;
use crate::state::AppState;

// ---- 中-1：客户端可控数值上限 ----

#[test]
fn parse_start_clamps_sample_rate_and_silence() {
    let low = parse_start(&json!({"config": {"sample_rate_hz": 1}}));
    assert_eq!(low.sample_rate_hz, 24000);
    let high = parse_start(&json!({"config": {"sample_rate_hz": 10_000_000}}));
    assert_eq!(high.sample_rate_hz, 24000);
    let normal = parse_start(&json!({
        "config": {"sample_rate_hz": 48000, "vad": {"silence_duration_ms": 1_000_000_000u64}}
    }));
    assert_eq!(normal.sample_rate_hz, 48000);
    assert_eq!(normal.silence_ms, 5000);
    let default = parse_start(&json!({"config": {}}));
    assert_eq!((default.sample_rate_hz, default.silence_ms), (24000, 500));
}

#[test]
fn out_of_range_rate_passes_through_and_48k_halves() {
    let audio = STANDARD.encode(vec![3u8; 96]);
    let low = parse_start(&json!({"config": {"sample_rate_hz": 1}}));
    assert_eq!(
        encode_audio(&audio, low.sample_rate_hz),
        Some(audio.clone())
    );
    let high = parse_start(&json!({"config": {"sample_rate_hz": 48000}}));
    let out = encode_audio(&audio, high.sample_rate_hz).unwrap();
    assert_eq!(STANDARD.decode(out).unwrap().len(), 48);
}

#[test]
fn silence_is_capped_at_5s_for_parse_and_helper() {
    let start = parse_start(&json!({"config": {"vad": {"silence_duration_ms": 1_000_000_000u64}}}));
    assert_eq!(start.silence_ms, 5000);
    for ms in [start.silence_ms, u64::MAX] {
        let decoded = STANDARD.decode(silence_pcm16_b64(ms)).unwrap();
        assert_eq!(decoded.len(), (5000 + 150) * 48, "ms={ms}");
        assert!(decoded.iter().all(|b| *b == 0));
    }
}

#[test]
fn resample_rejects_output_beyond_cap() {
    // 8000 Hz、300 万样本（6MB）→ 9M 样本 > 8M 绝对上限：丢弃该帧。
    let huge = vec![0u8; 6_000_000];
    assert!(resample_pcm16_to_24k(&huge, 8000).is_empty());
    // 绕过 parse_start 直调 1 Hz / 0 Hz：输出超 in_len*8+1024 上限或非法采样率：丢弃。
    assert!(resample_pcm16_to_24k(&[0u8; 200], 1).is_empty());
    assert!(resample_pcm16_to_24k(&[0u8; 200], 0).is_empty());
    // 合法 8000 Hz：输出样本数 = 输入样本数 * 3。
    let out = resample_pcm16_to_24k(&[0u8; 64], 8000);
    assert_eq!(out.len(), 32 * 3 * 2);
}

// ---- 端到端辅助 ----

fn build_state(tag: &str) -> (crate::handlers_extra4_tests::TempDir, Arc<AppState>) {
    let (dir, cfg, runtime) = crate::handlers_extra4_tests::setup(tag);
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

fn make_plan(state: Arc<AppState>, upstream: Option<UpstreamConn>, base_url: &str) -> Plan {
    Plan {
        upstream,
        upstream_error: None,
        up: ServiceUpstream {
            base_url: base_url.to_string(),
            api_key: "sk-dict".to_string(),
            model: String::new(),
        },
        state,
        host: "chatgpt.com".to_string(),
        path: "/backend-api/dictation/stream".to_string(),
        route_id: "dictation_stream".to_string(),
        close_timeout: Duration::from_millis(1000),
    }
}

fn session_start_value(id: &str, rate: u64, silence_ms: u64) -> Value {
    json!({
        "type": "session.start",
        "dictation_session_id": id,
        "config": {
            "language": "zh-CN",
            "input_audio_format": "pcm16",
            "sample_rate_hz": rate,
            "num_channels": 1,
            "max_buffer_size_bytes": 4194304,
            "provider_mode": "streaming_sse",
            "transcript_delivery_mode": "segment",
            "vad": {"type": "server_vad", "threshold": 0.5, "prefix_padding_ms": 300, "silence_duration_ms": silence_ms},
        }
    })
}

struct Client {
    stream: Box<dyn IoStream>,
    reader: FrameStream,
}

impl Client {
    fn new(io: tokio::io::DuplexStream) -> Self {
        Self {
            stream: Box::new(io),
            reader: FrameStream::new(Vec::new()),
        }
    }

    async fn send(&mut self, value: Value) {
        write_text(self.stream.as_mut(), &value.to_string(), true)
            .await
            .unwrap();
    }

    async fn recv_msg(&mut self) -> Option<WsMessage> {
        tokio::time::timeout(
            Duration::from_secs(5),
            read_message(&mut self.reader, self.stream.as_mut()),
        )
        .await
        .expect("等待客户端事件超时")
        .unwrap()
    }

    async fn recv(&mut self) -> Value {
        match self.recv_msg().await {
            Some(WsMessage::Text(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("期望文本事件，得到 {other:?}"),
        }
    }
}

async fn start_io(
    state: Arc<AppState>,
    upstream: Option<UpstreamConn>,
    base_url: &str,
) -> (Client, tokio::task::JoinHandle<Result<(), String>>) {
    let plan = make_plan(state, upstream, base_url);
    let (client_io, server_io) = tokio::io::duplex(256 * 1024);
    let task = tokio::spawn(run_io(Box::new(server_io), plan));
    (Client::new(client_io), task)
}

async fn read_json(reader: &mut FrameStream, stream: &mut dyn IoStream) -> Value {
    match read_message(reader, stream).await.unwrap() {
        Some(WsMessage::Text(text)) => serde_json::from_str(&text).unwrap(),
        other => panic!("期望文本帧，得到 {other:?}"),
    }
}

async fn write_json(stream: &mut dyn IoStream, value: Value) {
    write_text(stream, &value.to_string(), false).await.unwrap();
}

// ---- 低-1：流式 setup 写 session.update 失败降级缓冲 ----

#[tokio::test]
async fn streaming_session_update_write_failure_downgrades_to_buffered() {
    let (upstream_io, peer) = tokio::io::duplex(1024);
    drop(peer); // 模拟上游 101 后立即断开：写 session.update 直接失败。
    let (_dir, state) = build_state("dictation-write-fail");
    let upstream = UpstreamConn {
        stream: Box::new(upstream_io),
        leftover: Vec::new(),
    };
    let (mut client, task) =
        start_io(Arc::clone(&state), Some(upstream), "http://127.0.0.1:1").await;
    client
        .send(session_start_value("ds-write-fail", 24000, 500))
        .await;
    let started = client.recv().await;
    assert_eq!(started["type"], "session.started");
    assert_eq!(started["sequence_no"], 1);
    assert_eq!(started["session"]["config"]["provider_mode"], "buffered");
    assert_eq!(
        started["session"]["config"]["transcript_delivery_mode"],
        "final_only"
    );
    client.send(json!({"type": "session.close"})).await;
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["session"]["status"], "closed");
    task.await.unwrap().unwrap();
    let log = std::fs::read_to_string(&state.config.log.file).unwrap_or_default();
    assert!(log.contains("dictation_fallback"), "应记录降级事件");
    assert!(
        log.contains("写入上游 session.update 失败"),
        "降级原因应写入 detail"
    );
}

// ---- 低-4：上游 error 事件后向客户端回 Close 帧 ----

#[tokio::test]
async fn upstream_error_sends_close_frame_to_client() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        assert_eq!(
            read_json(&mut reader, &mut tcp).await["type"],
            "session.update"
        );
        write_json(&mut tcp, json!({"type": "session.created"})).await;
        write_json(&mut tcp, json!({"type": "session.updated"})).await;
        write_json(
            &mut tcp,
            json!({"type": "error", "error": {"type": "server_error", "message": "boom"}}),
        )
        .await;
        assert_eq!(
            read_message(&mut reader, &mut tcp).await.unwrap(),
            Some(WsMessage::Close)
        );
    });
    let (_dir, state) = build_state("dictation-fatal-close");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(state, Some(upstream), &format!("http://{addr}")).await;
    client
        .send(session_start_value("ds-fatal-close", 24000, 500))
        .await;
    assert_eq!(client.recv().await["type"], "session.started");
    let err = client.recv().await;
    assert_eq!(err["type"], "session.error");
    assert_eq!(err["fatal"], true);
    assert_eq!(client.recv_msg().await, Some(WsMessage::Close));
    assert!(task.await.unwrap().is_err());
    upstream_task.await.unwrap();
}

#[tokio::test]
async fn close_phase_upstream_error_sends_close_frame_to_client() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        assert_eq!(
            read_json(&mut reader, &mut tcp).await["type"],
            "session.update"
        );
        write_json(&mut tcp, json!({"type": "session.updated"})).await;
        // 客户端发过音频，收尾会补静音 append；收到两次 append 后回 error 触发 Fatal。
        let first = read_json(&mut reader, &mut tcp).await;
        assert_eq!(first["type"], "input_audio_buffer.append");
        let second = read_json(&mut reader, &mut tcp).await;
        assert_eq!(second["type"], "input_audio_buffer.append");
        write_json(
            &mut tcp,
            json!({"type": "error", "error": {"code": "server_error", "message": "late boom"}}),
        )
        .await;
        assert_eq!(
            read_message(&mut reader, &mut tcp).await.unwrap(),
            Some(WsMessage::Close)
        );
    });
    let (_dir, state) = build_state("dictation-close-fatal");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(state, Some(upstream), &format!("http://{addr}")).await;
    client
        .send(session_start_value("ds-close-fatal", 24000, 500))
        .await;
    assert_eq!(client.recv().await["type"], "session.started");
    client
        .send(json!({"type": "audio.append", "audio": STANDARD.encode(vec![1u8; 32])}))
        .await;
    client.send(json!({"type": "session.close"})).await;
    let err = client.recv().await;
    assert_eq!(err["type"], "session.error");
    assert_eq!(err["fatal"], true);
    assert_eq!(client.recv_msg().await, Some(WsMessage::Close));
    assert!(task.await.unwrap().is_err());
    upstream_task.await.unwrap();
}
