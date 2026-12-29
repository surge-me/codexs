//! `ws_client` 的单元测试（由 `ws_client.rs` 以 `#[path]` 引入）：握手、帧编解码与取消安全。

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use super::*;

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        let key: http::HeaderName = name.parse().unwrap();
        map.insert(key, value.parse().unwrap());
    }
    map
}

#[test]
fn ws_target_maps_ws_schemes_and_joins_base_path_and_query() {
    let (parsed, target) = ws_target(
        "wss://api.example.test:8443/base/",
        "/backend-api/dictation/stream",
        "dictation_surface=composer&client_type=desktop",
    )
    .unwrap();
    assert_eq!(parsed.scheme, "https");
    assert_eq!(parsed.host, "api.example.test");
    assert_eq!(parsed.port, 8443);
    assert_eq!(
        target,
        "/base/backend-api/dictation/stream?dictation_surface=composer&client_type=desktop"
    );
    assert_eq!(host_header(&parsed), "api.example.test:8443");

    let (parsed, target) = ws_target("ws://127.0.0.1:9000", "/v2/stream", "").unwrap();
    assert_eq!((parsed.scheme.as_str(), parsed.port), ("http", 9000));
    assert_eq!(target, "/v2/stream");
    assert_eq!(host_header(&parsed), "127.0.0.1:9000");

    let (parsed, target) = ws_target("wss://chatgpt.com", "/x", "a=1").unwrap();
    assert_eq!(parsed.port, 443);
    assert_eq!(host_header(&parsed), "chatgpt.com");
    assert_eq!(target, "/x?a=1");
    assert!(ws_target("ftp://example.test", "/x", "").is_err());
}

#[test]
fn build_handshake_forwards_client_upgrade_headers() {
    let up = ServiceUpstream {
        base_url: "wss://api.example.test".to_string(),
        api_key: "sk-test".to_string(),
        model: "dictation-model".to_string(),
    };
    let req_headers = headers(&[
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        (
            "sec-websocket-protocol",
            "chatgpt-dictation, openai-bearer.tok, codex-desktop",
        ),
        ("sec-websocket-version", "13"),
        ("origin", "https://chatgpt.com"),
        ("user-agent", "Codex Desktop"),
        ("x-client-request-id", "req-1"),
    ]);
    let handshake = build_handshake(
        "/backend-api/dictation/stream?a=1",
        "api.example.test",
        &up,
        &req_headers,
    );
    let expected = [
        "GET /backend-api/dictation/stream?a=1 HTTP/1.1\r\nHost: api.example.test\r\n",
        "Upgrade: websocket\r\n",
        "Connection: Upgrade\r\n",
        "Sec-WebSocket-Version: 13\r\n",
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n",
        "Sec-WebSocket-Protocol: chatgpt-dictation, openai-bearer.tok, codex-desktop\r\n",
        "Origin: https://chatgpt.com\r\n",
        "User-Agent: Codex Desktop\r\n",
        "X-Client-Request-Id: req-1\r\n",
        "Authorization: Bearer sk-test\r\n",
        "X-Dictation-Model: dictation-model\r\n",
    ];
    for line in expected {
        assert!(handshake.contains(line), "缺少行：{line:?}");
    }
    assert!(handshake.ends_with("\r\n\r\n"));

    let empty = ServiceUpstream {
        base_url: "ws://127.0.0.1:9000".to_string(),
        api_key: String::new(),
        model: String::new(),
    };
    let handshake = build_handshake("/x", "127.0.0.1:9000", &empty, &HeaderMap::new());
    assert!(handshake.contains("Sec-WebSocket-Version: 13\r\n"));
    for absent in [
        "Sec-WebSocket-Key",
        "Sec-WebSocket-Protocol",
        "Authorization",
        "X-Dictation-Model",
    ] {
        assert!(!handshake.contains(absent), "不应出现 {absent}");
    }
}

type Fake = (HandshakeOutcome, JoinHandle<String>, Box<dyn IoStream>);

/// 起本地假上游：读握手请求 → 回 `reply`（可再写 `tail`）→ 可选回显 4 字节；返回握手结果、上游任务与客户端流。
async fn fake_handshake(reply: &'static [u8], tail: &'static [u8], echo: bool) -> Fake {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        while find_head_end(&buf).is_none() {
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        let request = String::from_utf8_lossy(&buf).into_owned();
        socket.write_all(reply).await.unwrap();
        if !tail.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
            socket.write_all(tail).await.unwrap();
        }
        if echo {
            let mut frame = [0u8; 4];
            socket.read_exact(&mut frame).await.unwrap();
            socket.write_all(&frame).await.unwrap();
        }
        request
    });
    let up = ServiceUpstream {
        base_url: format!("ws://{addr}"),
        api_key: "k".to_string(),
        model: "m".to_string(),
    };
    let (parsed, target) = ws_target(&up.base_url, "/stream", "a=1").unwrap();
    let req_headers = headers(&[("sec-websocket-key", "key-1")]);
    let handshake = build_handshake(&target, &host_header(&parsed), &up, &req_headers);
    let mut stream = connect_upstream(&parsed).await.unwrap();
    write_handshake(stream.as_mut(), &handshake).await.unwrap();
    let outcome = tokio::time::timeout(HANDSHAKE_TIMEOUT, perform_handshake(stream.as_mut()))
        .await
        .unwrap()
        .unwrap();
    (outcome, upstream_task, stream)
}

#[tokio::test]
async fn handshake_captures_leftover_and_streams_bytes() {
    let reply = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\nSec-WebSocket-Protocol: chatgpt-dictation\r\n\r\nearly";
    let (outcome, upstream_task, mut stream) = fake_handshake(reply, b"", true).await;
    let HandshakeOutcome::Upgrade {
        accept,
        protocol,
        leftover,
    } = outcome
    else {
        panic!("期望 101 升级响应");
    };
    assert_eq!(accept, "dummy");
    assert_eq!(protocol.as_deref(), Some("chatgpt-dictation"));
    assert_eq!(leftover, b"early".to_vec());
    stream.write_all(b"ping").await.unwrap();
    let mut echo = [0u8; 4];
    stream.read_exact(&mut echo).await.unwrap();
    assert_eq!(&echo, b"ping");
    let request = upstream_task.await.unwrap();
    assert!(request.starts_with("GET /stream?a=1 HTTP/1.1\r\n"));
    assert!(request.contains("Authorization: Bearer k\r\n"));
    assert!(request.contains("X-Dictation-Model: m\r\n"));
}

#[tokio::test]
async fn non_101_handshake_passes_through_upstream_response() {
    let head = b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: 12\r\n\r\n";
    let (outcome, _, _) = fake_handshake(head, br#"{"ok":false}"#, false).await;
    let HandshakeOutcome::Passthrough {
        status,
        content_type,
        body,
    } = outcome
    else {
        panic!("期望透传响应");
    };
    assert_eq!(status, 503);
    assert_eq!(content_type, "application/json");
    assert_eq!(body, br#"{"ok":false}"#.to_vec());
}

// ---- 取消安全（高-1）：select! 取消读帧后字节不丢 ----

/// 手搓 RFC6455 帧字节（可指定 FIN/opcode/掩码），供分段写入测试使用。
fn raw_frame(fin: bool, opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = vec![if fin { 0x80 } else { 0 } | opcode];
    let mask_bit = if mask.is_some() { 0x80 } else { 0 };
    let len = payload.len();
    if len < 126 {
        out.push(mask_bit | len as u8);
    } else if len <= u16::MAX as usize {
        out.push(mask_bit | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(mask_bit | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mut body = payload.to_vec();
    if let Some(key) = mask {
        out.extend_from_slice(&key);
        for (i, byte) in body.iter_mut().enumerate() {
            *byte ^= key[i % 4];
        }
    }
    out.extend_from_slice(&body);
    out
}

/// 在 `select!` 里等 `read_message`，由定时器分支取消；返回是否确实被取消。
async fn read_until_cancelled(reader: &mut FrameStream, stream: &mut dyn IoStream) -> bool {
    tokio::select! {
        _ = read_message(reader, stream) => false,
        _ = tokio::time::sleep(Duration::from_millis(10)) => true,
    }
}

#[tokio::test]
async fn cancelled_read_keeps_partial_frame_bytes() {
    let (mut writer, mut reader_io) = tokio::io::duplex(64 * 1024);
    let frame = raw_frame(true, WS_OP_TEXT, b"cancellation-safe", Some([1, 2, 3, 4]));
    // 帧头 2 + 掩码 4 = 6；split=8 落在载荷中途。
    let split = 8;
    writer.write_all(&frame[..split]).await.unwrap();
    let mut reader = FrameStream::new(Vec::new());
    assert!(read_until_cancelled(&mut reader, &mut reader_io).await);
    writer.write_all(&frame[split..]).await.unwrap();
    let msg = tokio::time::timeout(
        Duration::from_secs(2),
        read_message(&mut reader, &mut reader_io),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(msg, Some(WsMessage::Text("cancellation-safe".to_string())));
}

type SplitCase = (Vec<u8>, Option<[u8; 4]>, Vec<usize>);

#[tokio::test]
async fn cancelled_read_at_every_frame_stage_preserves_payload() {
    let cases: Vec<SplitCase> = vec![
        // 7 位长度：帧头中途、帧头后、载荷中途、末字节前。
        (b"short".to_vec(), None, vec![1, 2, 3, 5, 6]),
        (
            b"short".to_vec(),
            Some([9, 8, 7, 6]),
            vec![1, 2, 3, 5, 6, 7, 10],
        ),
        // 126 扩展长度（2 字节）与掩码。
        (vec![0x5A; 300], None, vec![1, 2, 3, 4, 5, 100, 303]),
        (
            vec![0x5A; 300],
            Some([4, 3, 2, 1]),
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 200, 307],
        ),
        // 127 扩展长度（8 字节）与掩码。
        (
            vec![0x33; 70_000],
            None,
            vec![1, 2, 3, 5, 9, 10, 11, 35_000, 70_009],
        ),
        (
            vec![0x33; 70_000],
            Some([7, 6, 5, 4]),
            vec![1, 2, 3, 5, 9, 10, 11, 13, 14, 15, 35_000, 70_013],
        ),
    ];
    for (payload, mask, splits) in cases {
        let frame = raw_frame(true, WS_OP_BINARY, &payload, mask);
        for split in splits {
            assert!(split < frame.len(), "split={split} 应落在帧内");
            let (mut writer, mut reader_io) = tokio::io::duplex(256 * 1024);
            writer.write_all(&frame[..split]).await.unwrap();
            let mut reader = FrameStream::new(Vec::new());
            assert!(
                read_until_cancelled(&mut reader, &mut reader_io).await,
                "split={split} 应在半帧处被取消"
            );
            writer.write_all(&frame[split..]).await.unwrap();
            let msg = tokio::time::timeout(
                Duration::from_secs(5),
                read_message(&mut reader, &mut reader_io),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                msg,
                Some(WsMessage::Binary(payload.clone())),
                "split={split}"
            );
        }
    }
}

#[tokio::test]
async fn cancelled_read_preserves_multiple_frames_and_leftover() {
    let (mut writer, mut reader_io) = tokio::io::duplex(256 * 1024);
    let mut reader = FrameStream::new(Vec::new());
    let f1 = raw_frame(true, WS_OP_TEXT, b"one", None);
    let f2 = raw_frame(true, WS_OP_BINARY, &[1, 2, 3, 4, 5], Some([9, 8, 7, 6]));
    let f3 = raw_frame(true, WS_OP_TEXT, b"three", None);
    let f4 = raw_frame(true, WS_OP_TEXT, b"four", None);

    let mut first = f1.clone();
    first.extend_from_slice(&f2[..3]);
    writer.write_all(&first).await.unwrap();
    assert_eq!(
        read_message(&mut reader, &mut reader_io).await.unwrap(),
        Some(WsMessage::Text("one".to_string()))
    );
    assert!(read_until_cancelled(&mut reader, &mut reader_io).await);

    let cut = f4.len() - 2;
    let mut rest = f2[3..].to_vec();
    rest.extend_from_slice(&f3);
    rest.extend_from_slice(&f4[..cut]);
    writer.write_all(&rest).await.unwrap();
    assert_eq!(
        read_message(&mut reader, &mut reader_io).await.unwrap(),
        Some(WsMessage::Binary(vec![1, 2, 3, 4, 5]))
    );
    assert_eq!(
        read_message(&mut reader, &mut reader_io).await.unwrap(),
        Some(WsMessage::Text("three".to_string()))
    );
    assert!(read_until_cancelled(&mut reader, &mut reader_io).await);

    writer.write_all(&f4[cut..]).await.unwrap();
    assert_eq!(
        read_message(&mut reader, &mut reader_io).await.unwrap(),
        Some(WsMessage::Text("four".to_string()))
    );
}

#[tokio::test]
async fn eof_at_frame_boundary_is_none_and_partial_frame_is_error() {
    let (writer, mut reader_io) = tokio::io::duplex(1024);
    drop(writer);
    let mut reader = FrameStream::new(Vec::new());
    assert_eq!(
        read_message(&mut reader, &mut reader_io).await.unwrap(),
        None
    );

    let (mut writer, mut reader_io) = tokio::io::duplex(1024);
    writer.write_all(&[0x81]).await.unwrap();
    drop(writer);
    let mut reader = FrameStream::new(Vec::new());
    assert!(read_message(&mut reader, &mut reader_io).await.is_err());
}

#[tokio::test]
async fn oversized_length_and_invalid_frames_error_before_payload() {
    let (_writer, mut reader_io) = tokio::io::duplex(1024);
    let too_big = (MAX_WS_PAYLOAD as u64 + 1).to_be_bytes();
    let mut head = vec![0x82, 127];
    head.extend_from_slice(&too_big);
    let mut reader = FrameStream::new(head);
    let err = read_message(&mut reader, &mut reader_io).await.unwrap_err();
    assert!(err.contains("超过上限"), "err={err}");

    // RSV 位非 0。
    let mut reader = FrameStream::new(vec![0xC1, 0x00]);
    assert!(read_message(&mut reader, &mut reader_io).await.is_err());
    // 控制帧分片（FIN=0）与载荷超过 125 字节。
    let mut reader = FrameStream::new(vec![0x09, 0x00]);
    assert!(read_message(&mut reader, &mut reader_io).await.is_err());
    let mut reader = FrameStream::new(vec![0x89, 126, 0x00, 0x7E]);
    assert!(read_message(&mut reader, &mut reader_io).await.is_err());
    // 未知 opcode。
    let mut reader = FrameStream::new(vec![0x83, 0x00]);
    assert!(read_message(&mut reader, &mut reader_io).await.is_err());
}
