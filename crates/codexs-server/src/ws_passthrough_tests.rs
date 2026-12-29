use super::*;
use std::time::Duration;

use codexs_core::upstream_config::UpstreamConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::proxy_connect_tests::{
    TempDir, TestCa, build_state_with, connect, header_get, official_marker, read_head,
    read_to_eof, respond_raw, responder, start_backend, start_https_server, start_proxy_to,
};
use crate::router::ListenerKind;

fn ws_cfg(proxy_url: String, ca: &TestCa) -> UpstreamConfig {
    UpstreamConfig {
        proxy_url,
        use_system_ca: false,
        ca_bundle: ca.ca_pem_path.clone(),
        connect_timeout_ms: 2000,
        tls_timeout_ms: 2000,
        response_header_timeout_ms: 2000,
        stream_idle_timeout_ms: 2000,
        ..UpstreamConfig::default()
    }
}

fn ws_request(path: &str) -> Vec<u8> {
    format!(
        "GET {path} HTTP/1.1\r\nHost: chatgpt.com\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: responses_websockets\r\nAuthorization: Bearer ws-canary\r\n\r\n"
    )
    .into_bytes()
}

fn log_text(state: &AppState) -> String {
    std::fs::read_to_string(&state.config.log.file).unwrap_or_default()
}

#[tokio::test]
async fn ws_101_bidirectional_echo_and_upgrade_headers() {
    let ca_dir = TempDir::new("ca-ws-101");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|request, mut stream| async move {
            let key = request
                .header("sec-websocket-key")
                .unwrap_or("")
                .to_string();
            let accept = crate::ws_client::ws_accept(&key);
            let head = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: responses_websockets\r\n\r\n"
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.flush().await;
            let mut buf = [0u8; 1024];
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if stream.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                        let _ = stream.flush().await;
                    }
                }
            }
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = ws_cfg(proxy.url(), &ca);
    let (_dir, state) = build_state_with("ws-101", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;

    let mut client = connect(server.addr).await;
    client
        .write_all(&ws_request("/backend-api/codex/responses"))
        .await
        .unwrap();
    let mut buf = Vec::new();
    let (status, headers) = read_head(&mut client, &mut buf).await;
    assert_eq!(status, 101);
    assert_eq!(
        crate::proxy_connect_tests::header_get(&headers, "upgrade"),
        Some("websocket")
    );
    assert!(
        crate::proxy_connect_tests::header_get(&headers, "connection")
            .is_some_and(|v| v.eq_ignore_ascii_case("upgrade"))
    );
    let expected_accept = crate::ws_client::ws_accept("dGhlIHNhbXBsZSBub25jZQ==");
    assert_eq!(
        crate::proxy_connect_tests::header_get(&headers, "sec-websocket-accept"),
        Some(expected_accept.as_str())
    );
    assert_eq!(
        crate::proxy_connect_tests::header_get(&headers, "sec-websocket-protocol"),
        Some("responses_websockets")
    );

    client.write_all(b"hello-ws").await.unwrap();
    let mut echoed = vec![0u8; 8];
    tokio::time::timeout(Duration::from_secs(2), client.read_exact(&mut echoed))
        .await
        .expect("应收到上游回显")
        .unwrap();
    assert_eq!(&echoed, b"hello-ws");

    client.shutdown().await.unwrap();
    let mut tail = [0u8; 8];
    let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut tail))
        .await
        .expect("半关闭后应收到 EOF")
        .unwrap();
    assert_eq!(n, 0);

    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.method, "GET");
    assert_eq!(recorded.target, "/backend-api/codex/responses");
    assert_eq!(recorded.header("host"), Some("chatgpt.com"));
    assert_eq!(recorded.header("upgrade"), Some("websocket"));
    assert_eq!(recorded.header("connection"), Some("Upgrade"));
    assert_eq!(
        recorded.header("sec-websocket-key"),
        Some("dGhlIHNhbXBsZSBub25jZQ==")
    );
    assert_eq!(
        recorded.header("sec-websocket-protocol"),
        Some("responses_websockets")
    );
    assert_eq!(recorded.header("authorization"), Some("Bearer ws-canary"));
    assert!(recorded.header("content-length").is_none());
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(log.contains("identity=1"), "log={log}");
    assert!(!log.contains("ws-canary"), "日志不得含 Authorization 值");
}

#[tokio::test]
async fn ws_upstream_non_101_passthrough() {
    let ca_dir = TempDir::new("ca-ws-403");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(
                403,
                "Forbidden",
                &[("Content-Type", "application/json")],
                br#"{"error":"forbidden"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = ws_cfg(proxy.url(), &ca);
    let (_dir, state) = build_state_with("ws-403", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let mut client = connect(server.addr).await;
    client
        .write_all(&ws_request("/backend-api/codex/responses"))
        .await
        .unwrap();
    let mut buf = Vec::new();
    let (status, headers) =
        tokio::time::timeout(Duration::from_secs(2), read_head(&mut client, &mut buf))
            .await
            .expect("非 101 应原样返回响应头");
    assert_eq!(status, 403);
    let length: usize = header_get(&headers, "content-length")
        .expect("403 响应需带 content-length")
        .parse()
        .unwrap();
    let mut chunk = [0u8; 1024];
    while buf.len() < length {
        let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut chunk))
            .await
            .expect("读取 403 响应体超时")
            .unwrap();
        assert!(n > 0, "403 响应体提前结束");
        buf.extend_from_slice(&chunk[..n]);
    }
    assert_eq!(&buf[..length], br#"{"error":"forbidden"}"#);
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(log.contains("\"status\":403"), "log={log}");
    assert!(!log.contains("official_upstream_error"), "log={log}");
}

#[tokio::test]
async fn ws_missing_upgrade_handle_returns_501_error() {
    let (_dir, state) = build_state_with(
        "ws-501",
        "",
        UpstreamConfig::default(),
        Some(official_marker()),
        &[],
    );
    let request = IncomingRequest {
        method: "GET".to_string(),
        host: "chatgpt.com".to_string(),
        path: "/backend-api/codex/responses".to_string(),
        query: String::new(),
        headers: http::HeaderMap::new(),
        body: Bytes::new(),
    };
    let info = PassthroughMeta {
        target_host: "chatgpt.com".to_string(),
        route_id: None,
        identity: true,
        unmodeled: false,
    };
    let err = forward_ws(&state, &request, None, &info, Instant::now())
        .await
        .expect_err("缺少升级句柄应返回错误");
    assert_eq!(
        err.kind,
        crate::proxy_connect::UpstreamErrorKind::WsUnsupported
    );
    assert_eq!(err.status(), 501);
    assert_eq!(err.code(), "codexs.ws_passthrough_unsupported");
}

#[tokio::test]
async fn ws_half_close_forwards_final_bytes_from_upstream() {
    let ca_dir = TempDir::new("ca-ws-half");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|request, mut stream| async move {
            let key = request
                .header("sec-websocket-key")
                .unwrap_or("")
                .to_string();
            let accept = crate::ws_client::ws_accept(&key);
            let head = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let mut buf = [0u8; 64];
            // 读到客户端半关闭（EOF）后再回写尾包。
            loop {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = stream.write_all(b"bye").await;
            let _ = stream.flush().await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = ws_cfg(proxy.url(), &ca);
    let (_dir, state) = build_state_with("ws-half", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let mut client = connect(server.addr).await;
    client
        .write_all(&ws_request("/backend-api/codex/responses"))
        .await
        .unwrap();
    let mut buf = Vec::new();
    let (status, _) = read_head(&mut client, &mut buf).await;
    assert_eq!(status, 101);
    client.write_all(b"ping").await.unwrap();
    client.shutdown().await.unwrap();
    let rest = tokio::time::timeout(Duration::from_secs(2), read_to_eof(&mut client, buf))
        .await
        .expect("上游尾包应在客户端半关闭后送达");
    assert_eq!(rest, b"bye");
}
