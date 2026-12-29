//! dictation_translate 的单元与端到端测试（由 dictation_translate.rs 以 `#[path]` 引入）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::state::AppState;
use crate::ws_client::ws_accept;

// ---- 纯函数 ----

#[test]
fn ws_accept_matches_rfc6455_vector() {
    assert_eq!(
        ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

#[test]
fn resample_halves_48000_and_keeps_constant_signal() {
    let samples: Vec<i16> = vec![1000; 480];
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let out = resample_pcm16_to_24k(&bytes, 48000);
    assert_eq!(out.len(), bytes.len() / 2);
    let decoded: Vec<i16> = out
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(decoded.len(), 240);
    assert!(decoded.iter().all(|v| *v == 1000));
    // 奇数尾字节丢弃，不 panic。
    let odd = resample_pcm16_to_24k(&[1, 2, 3], 48000);
    assert_eq!(odd.len() % 2, 0);
    assert!(resample_pcm16_to_24k(&[1], 48000).is_empty());
}

#[test]
fn wav_header_has_riff_wave_fmt_data_and_sizes() {
    let pcm = vec![9u8; 160];
    let wav = build_wav(&pcm, 16000);
    assert_eq!(wav.len(), 44 + 160);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 160);
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
    assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
    assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 32000);
    assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 2);
    assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
    assert_eq!(&wav[36..40], b"data");
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 160);
    assert_eq!(&wav[44..], &pcm[..]);
}

#[test]
fn upstream_target_resolves_openai_bases_without_model_query() {
    for (base, scheme) in [
        ("https://api.openai.com", "https"),
        ("https://api.openai.com/v1", "https"),
        ("wss://api.openai.com/v1/realtime", "https"),
        ("ws://127.0.0.1:9000", "http"),
    ] {
        let parsed = upstream_target(base).unwrap();
        assert_eq!(parsed.scheme, scheme, "base={base}");
        assert_eq!(
            parsed.path_and_query, "/v1/realtime?intent=transcription",
            "base={base}"
        );
        assert!(!parsed.path_and_query.contains("model="), "base={base}");
    }
    let parsed = upstream_target("ws://127.0.0.1:9000").unwrap();
    assert_eq!((parsed.host.as_str(), parsed.port), ("127.0.0.1", 9000));
}

#[tokio::test]
async fn frame_codec_handles_fragments_masks_pings_and_leftover() {
    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    // 未掩码分片文本：FIN=0 文本 "hel" + 中间插入 ping + FIN=1 continuation "lo"；首帧作为 leftover 传入。
    let first = [0x01u8, 0x03, b'h', b'e', b'l'];
    let ping = [0x89u8, 0x02, b'p', b'p'];
    let second = [0x80u8, 0x02, b'l', b'o'];
    a.write_all(&ping).await.unwrap();
    a.write_all(&second).await.unwrap();
    let mut reader = FrameStream::new(first.to_vec());
    let msg = read_message(&mut reader, &mut b).await.unwrap();
    assert_eq!(msg, Some(WsMessage::Ping(b"pp".to_vec())));
    let msg = read_message(&mut reader, &mut b).await.unwrap();
    assert_eq!(msg, Some(WsMessage::Text("hello".to_string())));

    // 掩码 ping 与 126 长度掩码文本帧。
    write_frame(&mut a, crate::ws_client::WS_OP_PING, b"pp", true)
        .await
        .unwrap();
    write_text(&mut a, &"x".repeat(200), true).await.unwrap();
    assert_eq!(
        read_message(&mut reader, &mut b).await.unwrap(),
        Some(WsMessage::Ping(b"pp".to_vec()))
    );
    assert_eq!(
        read_message(&mut reader, &mut b).await.unwrap(),
        Some(WsMessage::Text("x".repeat(200)))
    );
    write_close(&mut a, true).await.unwrap();
    assert_eq!(
        read_message(&mut reader, &mut b).await.unwrap(),
        Some(WsMessage::Close)
    );
}

// ---- 端到端辅助 ----

fn build_state(tag: &str) -> (crate::handlers_extra4_tests::TempDir, Arc<AppState>) {
    let (dir, cfg, runtime) = crate::handlers_extra4_tests::setup(tag);
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

fn make_plan(
    state: Arc<AppState>,
    upstream: Option<UpstreamConn>,
    base_url: &str,
    upstream_error: Option<String>,
    close_timeout: Duration,
) -> Plan {
    Plan {
        upstream,
        upstream_error,
        up: ServiceUpstream {
            base_url: base_url.to_string(),
            api_key: "sk-dict".to_string(),
            model: String::new(),
        },
        state,
        host: "chatgpt.com".to_string(),
        path: "/backend-api/dictation/stream".to_string(),
        route_id: "dictation_stream".to_string(),
        close_timeout,
    }
}

fn session_start_value(id: &str, rate: u32, delivery: &str, language: Option<&str>) -> Value {
    json!({
        "type": "session.start",
        "dictation_session_id": id,
        "attempt_id": "att-1",
        "conversation_id": "conv-1",
        "parent_message_id": "msg-1",
        "client_capabilities": {},
        "config": {
            "language": language,
            "context": "",
            "input_audio_format": "pcm16",
            "sample_rate_hz": rate,
            "num_channels": 1,
            "max_buffer_size_bytes": 4194304,
            "max_utterance_duration_ms": 30000,
            "session_ttl_ms": 300000,
            "provider_mode": "streaming_sse",
            "transcript_delivery_mode": delivery,
            "vad": {"type": "server_vad", "threshold": 0.5, "prefix_padding_ms": 300, "silence_duration_ms": 500},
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

    async fn recv(&mut self) -> Value {
        let msg = tokio::time::timeout(
            Duration::from_secs(5),
            read_message(&mut self.reader, self.stream.as_mut()),
        )
        .await
        .expect("等待客户端事件超时")
        .unwrap();
        match msg {
            Some(WsMessage::Text(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("期望文本事件，得到 {other:?}"),
        }
    }
}

async fn read_json_frame(reader: &mut FrameStream, stream: &mut dyn IoStream) -> Value {
    match read_message(reader, stream).await.unwrap() {
        Some(WsMessage::Text(text)) => serde_json::from_str(&text).unwrap(),
        other => panic!("期望文本帧，得到 {other:?}"),
    }
}

async fn write_json_frame(stream: &mut dyn IoStream, value: Value) {
    write_text(stream, &value.to_string(), false).await.unwrap();
}

struct HttpRequest {
    head: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> HttpRequest {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = stream.read(&mut chunk).await.unwrap();
        assert!(n > 0, "假上游未读到完整 HTTP 请求头");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let headers: Vec<(String, String)> = head
        .split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    while buf.len() < head_end + 4 + length {
        let n = stream.read(&mut chunk).await.unwrap();
        assert!(n > 0, "假上游未读到完整 HTTP 请求体");
        buf.extend_from_slice(&chunk[..n]);
    }
    HttpRequest {
        head,
        headers,
        body: buf[head_end + 4..head_end + 4 + length].to_vec(),
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

async fn respond_json(stream: &mut tokio::net::TcpStream, status_line: &str, body: &str) {
    let reply = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
    stream.shutdown().await.unwrap();
}

async fn start_io(
    state: Arc<AppState>,
    upstream: Option<UpstreamConn>,
    base_url: &str,
    upstream_error: Option<String>,
    close_timeout: Duration,
) -> (Client, tokio::task::JoinHandle<Result<(), String>>) {
    let plan = make_plan(state, upstream, base_url, upstream_error, close_timeout);
    let (client_io, server_io) = tokio::io::duplex(256 * 1024);
    let task = tokio::spawn(run_io(Box::new(server_io), plan));
    (Client::new(client_io), task)
}

// ---- 端到端：流式 ----

#[tokio::test]
async fn streaming_end_to_end_translates_events_and_finalizes_on_close() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let audio_b64 = STANDARD.encode(vec![7u8; 48]);
    let expected_audio = audio_b64.clone();
    let upstream_task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        let update = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(update["type"], "session.update");
        let session = &update["session"];
        assert_eq!(session["type"], "transcription");
        let input = &session["audio"]["input"];
        assert_eq!(input["format"]["type"], "audio/pcm");
        assert_eq!(input["format"]["rate"], 24000);
        assert_eq!(input["transcription"]["model"], "gpt-4o-mini-transcribe");
        assert_eq!(input["transcription"]["language"], "zh");
        assert_eq!(input["turn_detection"]["type"], "server_vad");
        assert_eq!(input["turn_detection"]["threshold"], 0.5);
        assert_eq!(input["turn_detection"]["prefix_padding_ms"], 300);
        assert_eq!(input["turn_detection"]["silence_duration_ms"], 500);
        write_json_frame(&mut tcp, json!({"type": "session.created", "session": {}})).await;
        write_json_frame(
            &mut tcp,
            json!({"type": "rate_limits.updated", "rate_limits": []}),
        )
        .await;
        write_json_frame(&mut tcp, json!({"type": "session.updated", "session": {}})).await;
        let append = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(append["type"], "input_audio_buffer.append");
        assert_eq!(append["audio"], expected_audio);
        write_json_frame(
            &mut tcp,
            json!({"type": "input_audio_buffer.speech_started", "item_id": "item_1"}),
        )
        .await;
        write_json_frame(&mut tcp, json!({"type": "conversation.item.input_audio_transcription.delta", "item_id": "item_1", "delta": "你"})).await;
        write_json_frame(&mut tcp, json!({"type": "conversation.item.input_audio_transcription.delta", "item_id": "item_1", "delta": "好"})).await;
        write_json_frame(&mut tcp, json!({"type": "conversation.item.input_audio_transcription.completed", "item_id": "item_1", "transcript": "你好"})).await;
        let silence = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(silence["type"], "input_audio_buffer.append");
        let decoded = STANDARD.decode(silence["audio"].as_str().unwrap()).unwrap();
        assert_eq!(decoded.len(), (500 + 150) * 24 * 2);
        assert!(decoded.iter().all(|b| *b == 0));
        write_json_frame(
            &mut tcp,
            json!({"type": "input_audio_buffer.committed", "item_id": "item_1"}),
        )
        .await;
        let _ = read_message(&mut reader, &mut tcp).await;
    });

    let (_dir, state) = build_state("dictation-stream");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(
        state,
        Some(upstream),
        &format!("http://{addr}"),
        None,
        Duration::from_millis(500),
    )
    .await;
    client
        .send(session_start_value(
            "ds-test",
            24000,
            "segment",
            Some("zh-CN"),
        ))
        .await;
    let started = client.recv().await;
    assert_eq!(started["type"], "session.started");
    assert_eq!(started["sequence_no"], 1);
    assert_eq!(started["frame_rtt_supported"], false);
    assert_eq!(started["session"]["session_id"], "ds-test");
    assert_eq!(started["session"]["status"], "active");
    assert_eq!(
        started["session"]["config"]["provider_mode"],
        "streaming_sse"
    );
    assert_eq!(
        started["session"]["config"]["transcript_delivery_mode"],
        "segment"
    );
    assert_eq!(started["session"]["config"]["session_asset_mode"], "none");

    client
        .send(json!({"type": "audio.append", "audio": audio_b64}))
        .await;
    assert_eq!(
        client.recv().await,
        json!({"type": "speech.started", "sequence_no": 2, "utterance_id": "item_1"})
    );
    assert_eq!(
        client.recv().await,
        json!({"type": "transcript.delta", "sequence_no": 3, "utterance_id": "item_1", "revision": 1, "text": "你"})
    );
    assert_eq!(
        client.recv().await,
        json!({"type": "transcript.segment", "sequence_no": 4, "utterance_id": "item_1", "revision": 1, "text": "你"})
    );
    assert_eq!(
        client.recv().await,
        json!({"type": "transcript.delta", "sequence_no": 5, "utterance_id": "item_1", "revision": 2, "text": "你好"})
    );
    assert_eq!(
        client.recv().await,
        json!({"type": "transcript.segment", "sequence_no": 6, "utterance_id": "item_1", "revision": 2, "text": "你好"})
    );
    assert_eq!(
        client.recv().await,
        json!({"type": "transcript.final", "sequence_no": 7, "utterance_id": "item_1", "revision": 3, "text": "你好"})
    );
    client.send(json!({"type": "session.close"})).await;
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["sequence_no"], 8);
    assert_eq!(closed["session"]["session_id"], "ds-test");
    assert_eq!(closed["session"]["status"], "closed");
    assert_eq!(
        closed["session"]["config"]["provider_mode"],
        "streaming_sse"
    );
    assert_eq!(
        closed["session"]["config"]["transcript_delivery_mode"],
        "segment"
    );
    task.await.unwrap().unwrap();
    upstream_task.await.unwrap();
}

#[tokio::test]
async fn streaming_close_finalizes_open_segment_utterance_at_deadline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        let update = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(update["type"], "session.update");
        write_json_frame(&mut tcp, json!({"type": "session.created", "session": {}})).await;
        write_json_frame(&mut tcp, json!({"type": "session.updated", "session": {}})).await;
        let append = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(append["type"], "input_audio_buffer.append");
        write_json_frame(
            &mut tcp,
            json!({"type": "input_audio_buffer.speech_started", "item_id": "item_1"}),
        )
        .await;
        write_json_frame(&mut tcp, json!({"type": "conversation.item.input_audio_transcription.delta", "item_id": "item_1", "delta": "你"})).await;
        write_json_frame(&mut tcp, json!({"type": "conversation.item.input_audio_transcription.delta", "item_id": "item_1", "delta": "好"})).await;
        let silence = read_json_frame(&mut reader, &mut tcp).await;
        assert_eq!(silence["type"], "input_audio_buffer.append");
        write_json_frame(
            &mut tcp,
            json!({"type": "input_audio_buffer.speech_stopped", "item_id": "item_1"}),
        )
        .await;
        write_json_frame(
            &mut tcp,
            json!({"type": "input_audio_buffer.committed", "item_id": "item_1"}),
        )
        .await;
        let _ = read_message(&mut reader, &mut tcp).await;
    });

    let (_dir, state) = build_state("dictation-unfinished");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(
        state,
        Some(upstream),
        &format!("http://{addr}"),
        None,
        Duration::from_millis(300),
    )
    .await;
    client
        .send(session_start_value("ds-open", 24000, "segment", None))
        .await;
    assert_eq!(client.recv().await["type"], "session.started");
    client
        .send(json!({"type": "audio.append", "audio": STANDARD.encode(vec![1u8; 32])}))
        .await;
    assert_eq!(client.recv().await["type"], "speech.started");
    assert_eq!(client.recv().await["type"], "transcript.delta");
    assert_eq!(client.recv().await["type"], "transcript.segment");
    assert_eq!(client.recv().await["type"], "transcript.delta");
    assert_eq!(client.recv().await["type"], "transcript.segment");

    let started_close = Instant::now();
    client.send(json!({"type": "session.close"})).await;
    assert_eq!(
        client.recv().await,
        json!({"type": "speech.stopped", "sequence_no": 7, "utterance_id": "item_1"})
    );
    let fin = client.recv().await;
    assert_eq!(fin["type"], "transcript.final");
    assert_eq!(fin["utterance_id"], "item_1");
    assert_eq!(fin["revision"], 3);
    assert_eq!(fin["text"], "你好");
    assert_eq!(fin["sequence_no"], 8);
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["sequence_no"], 9);
    assert_eq!(closed["session"]["status"], "closed");
    assert!(
        started_close.elapsed() < Duration::from_secs(3),
        "应在短截止时间内收尾"
    );
    task.await.unwrap().unwrap();
    upstream_task.await.unwrap();
}

#[tokio::test]
async fn streaming_setup_error_downgrades_to_buffered_upload() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        // 连接 1：WS，对 session.update 回 error 触发降级。
        let (mut ws, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        let update = read_json_frame(&mut reader, &mut ws).await;
        assert_eq!(update["type"], "session.update");
        write_json_frame(
            &mut ws,
            json!({"type": "error", "error": {"type": "invalid_request_error", "code": "model_not_found", "message": "bad model"}}),
        )
        .await;
        let _ = ws.shutdown().await;
        // 连接 2：HTTP multipart 上传。
        let (mut http, _) = listener.accept().await.unwrap();
        let request = read_http_request(&mut http).await;
        assert!(
            request
                .head
                .starts_with("POST /v1/audio/transcriptions HTTP/1.1\r\n")
        );
        assert_eq!(
            request.header("authorization").as_deref(),
            Some("Bearer sk-dict")
        );
        let content_type = request.header("content-type").unwrap();
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let boundary = content_type
            .trim_start_matches("multipart/form-data; boundary=")
            .to_string();
        let body = request.body;
        assert!(contains(&body, b"name=\"file\"; filename=\"audio.wav\""));
        assert!(contains(&body, b"Content-Type: audio/wav\r\n\r\nRIFF"));
        let pos = body.windows(4).position(|w| w == b"RIFF").unwrap();
        let wav = &body[pos..];
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4);
        assert!(contains(
            &body,
            b"name=\"model\"\r\n\r\ngpt-4o-mini-transcribe\r\n"
        ));
        assert!(contains(&body, b"name=\"language\"\r\n\r\nzh\r\n"));
        assert!(contains(&body, b"name=\"response_format\"\r\n\r\njson\r\n"));
        let tail = format!("--{boundary}--\r\n");
        assert!(body.ends_with(tail.as_bytes()));
        respond_json(&mut http, "200 OK", r#"{"text":"你好世界"}"#).await;
    });

    let (_dir, state) = build_state("dictation-downgrade");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(
        Arc::clone(&state),
        Some(upstream),
        &format!("http://{addr}"),
        None,
        Duration::from_millis(500),
    )
    .await;
    client
        .send(session_start_value(
            "ds-down",
            16000,
            "segment",
            Some("zh-CN"),
        ))
        .await;
    let started = client.recv().await;
    assert_eq!(started["type"], "session.started");
    assert_eq!(started["sequence_no"], 1);
    assert_eq!(started["session"]["config"]["provider_mode"], "buffered");
    assert_eq!(
        started["session"]["config"]["transcript_delivery_mode"],
        "final_only"
    );
    assert_eq!(started["session"]["config"]["session_asset_mode"], "none");
    client
        .send(json!({"type": "audio.append", "audio": STANDARD.encode([1u8, 2, 3, 4])}))
        .await;
    client.send(json!({"type": "session.close"})).await;
    let fin = client.recv().await;
    assert_eq!(fin["type"], "transcript.final");
    assert_eq!(fin["sequence_no"], 2);
    assert_eq!(fin["utterance_id"], "utt-1");
    assert_eq!(fin["revision"], 0);
    assert_eq!(fin["text"], "你好世界");
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["sequence_no"], 3);
    assert_eq!(closed["session"]["status"], "closed");
    assert_eq!(closed["session"]["config"]["provider_mode"], "buffered");
    assert_eq!(
        closed["session"]["config"]["transcript_delivery_mode"],
        "final_only"
    );
    task.await.unwrap().unwrap();
    upstream_task.await.unwrap();
    let log = std::fs::read_to_string(&state.config.log.file).unwrap_or_default();
    assert!(
        log.contains("dictation_fallback"),
        "应记录 dictation_fallback 事件"
    );
    assert!(log.contains("model_not_found"), "降级原因应写入事件 detail");
}

#[tokio::test]
async fn streaming_upstream_error_emits_session_error_and_logs() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut reader = FrameStream::new(Vec::new());
        assert_eq!(
            read_json_frame(&mut reader, &mut tcp).await["type"],
            "session.update"
        );
        write_json_frame(&mut tcp, json!({"type": "session.created"})).await;
        write_json_frame(&mut tcp, json!({"type": "session.updated"})).await;
        write_json_frame(
            &mut tcp,
            json!({"type": "error", "error": {"type": "server_error", "message": "boom"}}),
        )
        .await;
        let _ = read_message(&mut reader, &mut tcp).await;
    });
    let (_dir, state) = build_state("dictation-error");
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let upstream = UpstreamConn {
        stream: Box::new(tcp),
        leftover: Vec::new(),
    };
    let (mut client, task) = start_io(
        Arc::clone(&state),
        Some(upstream),
        &format!("http://{addr}"),
        None,
        Duration::from_millis(300),
    )
    .await;
    client
        .send(session_start_value("ds-err", 24000, "segment", None))
        .await;
    assert_eq!(client.recv().await["type"], "session.started");
    let err = client.recv().await;
    assert_eq!(err["type"], "session.error");
    assert_eq!(err["sequence_no"], 2);
    assert_eq!(err["fatal"], true);
    assert_eq!(err["error"]["code"], "server_error");
    assert_eq!(err["error"]["message"], "boom");
    assert_eq!(err["error"]["retryable"], false);
    assert!(task.await.unwrap().is_err());
    upstream_task.await.unwrap();
    let log = std::fs::read_to_string(&state.config.log.file).unwrap_or_default();
    assert!(log.contains("dictation_stream_error"));
}

// ---- 端到端：缓冲 ----

#[tokio::test]
async fn buffered_direct_uploads_wav_and_returns_transcript() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut http, _) = listener.accept().await.unwrap();
        let request = read_http_request(&mut http).await;
        assert!(
            request
                .head
                .starts_with("POST /v1/audio/transcriptions HTTP/1.1\r\n")
        );
        let body = request.body;
        let pos = body.windows(4).position(|w| w == b"RIFF").unwrap();
        assert_eq!(&body[pos + 8..pos + 12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(body[pos + 24..pos + 28].try_into().unwrap()),
            16000
        );
        assert_eq!(
            u32::from_le_bytes(body[pos + 40..pos + 44].try_into().unwrap()),
            8
        );
        respond_json(&mut http, "200 OK", r#"{"text":"直连结果"}"#).await;
    });
    let (_dir, state) = build_state("dictation-buffered");
    let (mut client, task) = start_io(
        Arc::clone(&state),
        None,
        &format!("http://{addr}"),
        Some("上游握手返回 HTTP 503".to_string()),
        Duration::from_millis(500),
    )
    .await;
    client
        .send(session_start_value(
            "ds-buf",
            16000,
            "segment",
            Some("en-US"),
        ))
        .await;
    let started = client.recv().await;
    assert_eq!(started["type"], "session.started");
    assert_eq!(started["sequence_no"], 1);
    assert_eq!(started["session"]["config"]["provider_mode"], "buffered");
    assert_eq!(
        started["session"]["config"]["transcript_delivery_mode"],
        "final_only"
    );
    client
        .send(json!({"type": "audio.append", "audio": STANDARD.encode([1u8; 8])}))
        .await;
    client.send(json!({"type": "session.close"})).await;
    let fin = client.recv().await;
    assert_eq!(fin["type"], "transcript.final");
    assert_eq!(fin["utterance_id"], "utt-1");
    assert_eq!(fin["revision"], 0);
    assert_eq!(fin["text"], "直连结果");
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["session"]["status"], "closed");
    task.await.unwrap().unwrap();
    upstream_task.await.unwrap();
    let log = std::fs::read_to_string(&state.config.log.file).unwrap_or_default();
    assert!(log.contains("dictation_fallback"));
    assert!(log.contains("上游握手返回 HTTP 503"));
}

#[tokio::test]
async fn buffered_upload_failure_emits_transcript_failed() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut http, _) = listener.accept().await.unwrap();
        let _request = read_http_request(&mut http).await;
        respond_json(
            &mut http,
            "500 Internal Server Error",
            r#"{"error":{"message":"boom"}}"#,
        )
        .await;
    });
    let (_dir, state) = build_state("dictation-failed");
    let (mut client, task) = start_io(
        state,
        None,
        &format!("http://{addr}"),
        Some("未建立流式连接".to_string()),
        Duration::from_millis(500),
    )
    .await;
    client
        .send(session_start_value("ds-fail", 24000, "final_only", None))
        .await;
    assert_eq!(client.recv().await["type"], "session.started");
    client
        .send(json!({"type": "audio.append", "audio": STANDARD.encode([1u8; 4])}))
        .await;
    client.send(json!({"type": "session.close"})).await;
    let failed = client.recv().await;
    assert_eq!(failed["type"], "transcript.failed");
    assert_eq!(failed["sequence_no"], 2);
    assert!(failed["utterance_id"].is_null());
    assert_eq!(failed["error"]["code"], "transcription_failed");
    assert_eq!(failed["error"]["retryable"], false);
    let message = failed["error"]["message"].as_str().unwrap();
    assert!(message.contains("500"), "message={message}");
    assert!(message.contains("boom"), "message={message}");
    assert!(message.chars().count() <= 300, "message 应 ≤300 字");
    let closed = client.recv().await;
    assert_eq!(closed["type"], "session.updated");
    assert_eq!(closed["sequence_no"], 3);
    assert_eq!(closed["session"]["status"], "closed");
    task.await.unwrap().unwrap();
    upstream_task.await.unwrap();
}
