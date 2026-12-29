use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use codexs_core::upstream_config::UpstreamConfig;
use http_body_util::BodyExt;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{Notify, oneshot};

use crate::proxy_connect_tests::{
    TempDir, TestCa, build_state_with, header_get, http_roundtrip, official_marker, req,
    respond_raw, responder, start_backend, start_https_server, start_proxy_to,
};
use crate::router::ListenerKind;

fn official_cfg(proxy_url: String, ca: &TestCa, idle_ms: u64, max_body: u64) -> UpstreamConfig {
    UpstreamConfig {
        proxy_url,
        use_system_ca: false,
        ca_bundle: ca.ca_pem_path.clone(),
        connect_timeout_ms: 2000,
        tls_timeout_ms: 2000,
        response_header_timeout_ms: 2000,
        stream_idle_timeout_ms: idle_ms,
        max_request_body_bytes: max_body,
        ..UpstreamConfig::default()
    }
}

fn meta(target: &str, route_id: Option<&str>, identity: bool, unmodeled: bool) -> PassthroughMeta {
    PassthroughMeta {
        target_host: target.to_string(),
        route_id: route_id.map(str::to_string),
        identity,
        unmodeled,
    }
}

fn chunk(data: &[u8]) -> Vec<u8> {
    let mut out = format!("{:x}\r\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
    out
}

fn raw_request(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut out =
        format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n").into_bytes();
    for (name, value) in headers {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

fn log_text(state: &AppState) -> String {
    std::fs::read_to_string(&state.config.log.file).unwrap_or_default()
}

#[tokio::test]
async fn forwards_request_and_response_with_header_filtering() {
    let ca_dir = TempDir::new("ca-basic");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(
                200,
                "OK",
                &[
                    ("Content-Type", "application/json"),
                    ("Set-Cookie", "a=1"),
                    ("Set-Cookie", "b=2"),
                    ("Connection", "keep-alive"),
                    ("X-Upstream", "yes"),
                ],
                br#"{"ok":true}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) =
        build_state_with("passthrough-basic", "", cfg, Some(official_marker()), &[]);

    let mut request = req(
        "POST",
        "chatgpt.com",
        "/backend-api/codex/responses",
        "query=a=1&b=2",
        r#"{"input":"hi"}"#,
    );
    request.headers = crate::proxy_connect_tests::headers(&[
        ("Host", "wrong.example"),
        ("Authorization", "Bearer canary-auth"),
        ("Cookie", "session=canary-cookie"),
        ("OpenAI-Beta", "responses=1"),
        ("session_id", "sess-1"),
        ("conversation_id", "conv-1"),
        ("chatgpt-account-id", "acc-1"),
        ("Connection", "keep-alive"),
        ("Keep-Alive", "timeout=5"),
        ("Proxy-Authorization", "Basic canary-proxy"),
        ("TE", "trailers"),
        ("Trailer", "X-Trailer"),
        ("Transfer-Encoding", "chunked"),
        ("X-Custom", "kept"),
    ]);
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .expect("透传应成功");
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        header_get(&resp_headers(&resp), "content-type"),
        Some("application/json")
    );
    assert_eq!(header_get(&resp_headers(&resp), "x-upstream"), Some("yes"));
    assert!(header_get(&resp_headers(&resp), "cache-control").is_none());
    assert!(header_get(&resp_headers(&resp), "connection").is_none());
    let cookies: Vec<&str> = resp
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect();
    assert_eq!(cookies, vec!["a=1", "b=2"]);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), br#"{"ok":true}"#);

    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.method, "POST");
    assert_eq!(
        recorded.target,
        "/backend-api/codex/responses?query=a=1&b=2"
    );
    assert_eq!(recorded.header("host"), Some("chatgpt.com"));
    assert_eq!(recorded.header("authorization"), Some("Bearer canary-auth"));
    assert_eq!(recorded.header("cookie"), Some("session=canary-cookie"));
    assert_eq!(recorded.header("openai-beta"), Some("responses=1"));
    assert_eq!(recorded.header("session_id"), Some("sess-1"));
    assert_eq!(recorded.header("conversation_id"), Some("conv-1"));
    assert_eq!(recorded.header("chatgpt-account-id"), Some("acc-1"));
    assert_eq!(recorded.header("x-custom"), Some("kept"));
    assert_eq!(recorded.header("connection"), Some("close"));
    assert_eq!(
        recorded.header("content-length"),
        Some(request.body.len().to_string().as_str())
    );
    for stripped in [
        "keep-alive",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        assert!(
            recorded.header(stripped).is_none(),
            "逐跳头应剥离：{stripped}"
        );
    }
    assert_eq!(recorded.body, request.body.as_ref());

    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(log.contains("upstream=chatgpt.com identity=1"), "log={log}");
    assert!(
        log.contains("\"handler\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(log.contains("\"event\":\"request\""), "log={log}");
    assert!(!log.contains("canary-auth"), "日志不得含 Authorization 值");
    assert!(!log.contains("canary-cookie"), "日志不得含 Cookie 值");
}

fn resp_headers(resp: &HttpResponse<BoxBody<Bytes, io::Error>>) -> Vec<(String, String)> {
    resp.headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn sse_first_chunk_arrives_before_stream_end() {
    let ca_dir = TempDir::new("ca-sse");
    let ca = TestCa::generate(ca_dir.path());
    let first_sent = Arc::new(Notify::new());
    let allow_second = Arc::new(Notify::new());
    let sent = first_sent.clone();
    let allow = allow_second.clone();
    let backend = start_backend(
        &ca,
        responder(move |_req, mut stream| {
            let sent = sent.clone();
            let allow = allow.clone();
            async move {
                let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                let _ = stream.write_all(head).await;
                let _ = stream.write_all(&chunk(b"data: first\n\n")).await;
                let _ = stream.flush().await;
                sent.notify_one();
                allow.notified().await;
                let _ = stream.write_all(&chunk(b"data: second\n\n")).await;
                let _ = stream.write_all(b"0\r\n\r\n").await;
                let _ = stream.flush().await;
            }
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) = build_state_with("passthrough-sse", "", cfg, Some(official_marker()), &[]);
    let request = req(
        "POST",
        "chatgpt.com",
        "/backend-api/codex/responses",
        "",
        "{}",
    );
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let headers = resp_headers(&resp);
    assert_eq!(
        header_get(&headers, "content-type"),
        Some("text/event-stream")
    );
    assert!(header_get(&headers, "transfer-encoding").is_none());

    let mut body = resp.into_body();
    let first = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("首片应在流结束前到达")
        .expect("应有首帧")
        .expect("首帧不应出错");
    let first_data = first.into_data().expect("首帧应为数据帧");
    assert_eq!(first_data.as_ref(), b"data: first\n\n");
    allow_second.notify_one();

    let mut rest = Vec::new();
    while let Some(frame) = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .unwrap()
    {
        let frame = frame.unwrap();
        if let Ok(data) = frame.into_data() {
            rest.extend_from_slice(&data);
        }
    }
    assert_eq!(rest, b"data: second\n\n");
}

#[tokio::test]
async fn upstream_4xx_5xx_passthrough_unmodified() {
    let ca_dir = TempDir::new("ca-429");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(
                429,
                "Too Many Requests",
                &[("Retry-After", "1"), ("Content-Type", "application/json")],
                br#"{"error":"rate"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) = build_state_with("passthrough-429", "", cfg, Some(official_marker()), &[]);
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 429);
    let headers = resp_headers(&resp);
    assert_eq!(header_get(&headers, "retry-after"), Some("1"));
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), br#"{"error":"rate"}"#);
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(!log.contains("official_upstream_error"), "log={log}");
}

#[tokio::test]
async fn body_limit_413_does_not_connect_upstream() {
    let ca_dir = TempDir::new("ca-413");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(&ca, responder(|_req, _stream| async {})).await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 16);
    let (_dir, state) = build_state_with("passthrough-413", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_request(
        "POST",
        "chatgpt.com",
        "/backend-api/codex/responses",
        &[],
        b"01234567890123456789012345678901",
    );
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 413);
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"]["code"], "codexs.upstream_body_too_large");
    assert_eq!(proxy.connections.load(Ordering::SeqCst), 0);
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_body_rejected\""),
        "log={log}"
    );
    assert!(log.contains("limit=16"), "log={log}");
    assert!(log.contains("codexs.upstream_body_too_large"), "log={log}");
}

#[tokio::test]
async fn proxy_unreachable_responses_returns_502_not_local() {
    // Windows 上连接已关闭回环端口要 ~2s 才拒绝，会被 500ms 连接超时抢先（504）；
    // 用系统立即拒绝的 0.0.0.0:9 稳定触发代理连接失败。
    let cfg = UpstreamConfig {
        proxy_url: "http://0.0.0.0:9".to_string(),
        connect_timeout_ms: 500,
        ..UpstreamConfig::default()
    };
    let (_dir, state) = build_state_with("passthrough-502", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_request(
        "POST",
        "chatgpt.com",
        "/backend-api/codex/responses",
        &[],
        b"{}",
    );
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 502, "代理不可达必须 502，绝不回落本地");
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"]["code"], "codexs.upstream_proxy_error");
    assert_ne!(status, 200);
    assert_ne!(status, 404);
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_upstream_error\""),
        "log={log}"
    );
    assert!(log.contains("codexs.upstream_proxy_error"), "log={log}");
    assert!(
        log.contains("\"error_code\":\"codexs.upstream_proxy_error\""),
        "log={log}"
    );
}

#[tokio::test]
async fn proxy_not_configured_returns_503() {
    let (_dir, state) = build_state_with(
        "passthrough-503",
        "",
        UpstreamConfig::default(),
        Some(official_marker()),
        &[],
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_request("GET", "chatgpt.com", "/backend-api/me", &[], b"");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 503);
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"]["code"], "codexs.upstream_not_configured");
    let log = log_text(&state);
    assert!(log.contains("stage=not_configured"), "log={log}");
    assert!(log.contains("official_upstream_error"), "log={log}");
}

#[tokio::test]
async fn ab_listener_official_passthroughs_all_paths_and_options() {
    let ca_dir = TempDir::new("ca-ab");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(200, "OK", &[("Content-Type", "text/plain")], b"upstream-ab");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) = build_state_with("passthrough-ab", "", cfg, Some(official_marker()), &[]);
    let server = start_https_server(state.clone(), ListenerKind::Ab).await;
    let raw = raw_request("GET", "ab.chatgpt.com", "/v1/initialize", &[], b"");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(body.as_slice(), b"upstream-ab");
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.target, "/v1/initialize");
    assert_eq!(recorded.header("host"), Some("ab.chatgpt.com"));

    let raw = raw_request("OPTIONS", "ab.chatgpt.com", "/anything", &[], b"");
    let (status, _, _) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200, "official 下 OPTIONS 不短路");
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.method, "OPTIONS");
    assert_eq!(recorded.target, "/anything");
}

#[tokio::test]
async fn cancellation_aborts_upstream_and_logs() {
    let ca_dir = TempDir::new("ca-cancel");
    let ca = TestCa::generate(ca_dir.path());
    let (closed_tx, closed_rx) = oneshot::channel::<()>();
    let closed_tx = Arc::new(Mutex::new(Some(closed_tx)));
    let tx_slot = closed_tx.clone();
    let backend = start_backend(
        &ca,
        responder(move |_req, mut stream| {
            let tx_slot = tx_slot.clone();
            async move {
                let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                let _ = stream.write_all(head).await;
                let _ = stream.write_all(&chunk(b"data: first\n\n")).await;
                let _ = stream.flush().await;
                let mut buf = [0u8; 1];
                loop {
                    match tokio::time::timeout(Duration::from_millis(30), stream.read(&mut buf)).await {
                        Ok(Ok(0)) | Ok(Err(_)) => break,
                        Ok(Ok(_)) => {}
                        Err(_) => {
                            if stream.write_all(&chunk(b"data: ping\n\n")).await.is_err() {
                                break;
                            }
                        }
                    }
                }
                if let Some(tx) = tx_slot.lock().unwrap().take() {
                    let _ = tx.send(());
                }
            }
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 5000, 32 * 1024 * 1024);
    let (_dir, state) =
        build_state_with("passthrough-cancel", "", cfg, Some(official_marker()), &[]);
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let mut resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), resp.body_mut().frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(first.into_data().unwrap().starts_with(b"data: first"));
    drop(resp);
    tokio::time::timeout(Duration::from_secs(3), closed_rx)
        .await
        .expect("客户端断开后上游应关闭")
        .unwrap();
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_stream_aborted\""),
        "log={log}"
    );
    assert!(log.contains("reason=cancelled"), "log={log}");
    assert!(log.contains("bytes=13"), "log={log}");
}

#[tokio::test]
async fn idle_timeout_aborts_stream_and_logs() {
    let ca_dir = TempDir::new("ca-idle");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = stream.write_all(head).await;
            let _ = stream.write_all(&chunk(b"data: first\n\n")).await;
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            let _ = stream.write_all(&chunk(b"data: late\n\n")).await;
            let _ = stream.write_all(b"0\r\n\r\n").await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 100, 32 * 1024 * 1024);
    let (_dir, state) = build_state_with("passthrough-idle", "", cfg, Some(official_marker()), &[]);
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    let mut body = resp.into_body();
    let first = tokio::time::timeout(Duration::from_secs(1), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(first.into_data().unwrap().starts_with(b"data: first"));
    let second = tokio::time::timeout(Duration::from_secs(1), body.frame())
        .await
        .expect("空闲超时应中止流")
        .expect("应返回错误帧");
    assert!(second.is_err(), "空闲超时应返回错误而非干净 EOF");
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_stream_aborted\""),
        "log={log}"
    );
    assert!(log.contains("reason=idle"), "log={log}");
}

#[tokio::test]
async fn upstream_abort_mid_stream_logs_reason_upstream() {
    let ca_dir = TempDir::new("ca-upstream-abort");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            let _ = stream.write_all(head).await;
            let _ = stream.write_all(&chunk(b"data: first\n\n")).await;
            let _ = stream.flush().await;
            // 不写终止块 `0\r\n\r\n` 直接断开，模拟流中上游中断。
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) = build_state_with(
        "passthrough-upstream-abort",
        "",
        cfg,
        Some(official_marker()),
        &[],
    );
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let mut body = resp.into_body();
    let first = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("首片应到达")
        .expect("应有首帧")
        .expect("首帧不应出错");
    assert_eq!(
        first.into_data().expect("首帧应为数据帧").as_ref(),
        b"data: first\n\n"
    );
    let next = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("上游断开后应尽快出结果");
    assert!(matches!(next, Some(Err(_))), "流中上游中断应返回错误帧");
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_stream_aborted\""),
        "log={log}"
    );
    assert!(log.contains("reason=upstream"), "log={log}");
    assert!(log.contains("bytes=13"), "log={log}");
}

#[tokio::test]
async fn chunked_response_and_trailers_are_forwarded() {
    let ca_dir = TempDir::new("ca-trailers");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/plain\r\n\r\n";
            let _ = stream.write_all(head).await;
            let _ = stream.write_all(&chunk(b"hello ")).await;
            let _ = stream.write_all(&chunk(b"world")).await;
            let _ = stream
                .write_all(b"0\r\nX-Trailer: yes\r\n\r\n")
                .await;
            let _ = stream.flush().await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let cfg = official_cfg(proxy.url(), &ca, 2000, 32 * 1024 * 1024);
    let (_dir, state) =
        build_state_with("passthrough-chunked", "", cfg, Some(official_marker()), &[]);
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let resp = forward_http(&state, &request, &info, Instant::now())
        .await
        .unwrap();
    let headers = resp_headers(&resp);
    assert!(header_get(&headers, "transfer-encoding").is_none());
    assert_eq!(header_get(&headers, "content-type"), Some("text/plain"));
    let mut body = resp.into_body();
    let mut data = Vec::new();
    let mut trailer = None;
    while let Some(frame) = body.frame().await {
        let frame = frame.unwrap();
        match frame.into_data() {
            Ok(bytes) => data.extend_from_slice(&bytes),
            Err(frame) => {
                if let Ok(map) = frame.into_trailers() {
                    trailer = map
                        .get("x-trailer")
                        .map(|v| v.to_str().unwrap().to_string());
                }
            }
        }
    }
    assert_eq!(data, b"hello world");
    assert_eq!(trailer.as_deref(), Some("yes"));
}

struct MockStream {
    read_bytes: Arc<AtomicUsize>,
    limit: usize,
}

impl AsyncRead for MockStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let done = this.read_bytes.load(Ordering::SeqCst);
        if done >= this.limit {
            return std::task::Poll::Ready(Ok(()));
        }
        let n = buf
            .remaining()
            .min(super::BODY_CHUNK_MAX)
            .min(this.limit - done);
        buf.put_slice(&vec![0u8; n]);
        this.read_bytes.fetch_add(n, Ordering::SeqCst);
        std::task::Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for MockStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn backpressure_is_bounded_to_channel_and_high_water() {
    let (_dir, state) = build_state_with(
        "passthrough-backpressure",
        "",
        UpstreamConfig::default(),
        Some(official_marker()),
        &[],
    );
    let total = 10 * 1024 * 1024;
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let stream = MockStream {
        read_bytes: read_bytes.clone(),
        limit: total,
    };
    let (tx, rx) = mpsc::channel(BODY_CHANNEL_CAPACITY);
    let request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    let info = meta("chatgpt.com", None, true, false);
    let audit = Arc::new(StreamAudit::new(
        state.clone(),
        &request,
        &info,
        200,
        Instant::now(),
    ));
    let task = tokio::spawn(super::pump_body(
        Box::new(stream),
        Vec::new(),
        BodyFraming::Length(total as u64),
        tx,
        audit,
        5000,
    ));
    tokio::time::sleep(Duration::from_millis(150)).await;
    let buffered = read_bytes.load(Ordering::SeqCst);
    let bound = (BODY_CHANNEL_CAPACITY + 1) * super::BODY_CHUNK_MAX;
    assert!(buffered <= bound, "背压应限制已读字节 {buffered} ≤ {bound}");
    assert!(buffered < 2 * 1024 * 1024, "不得无限缓冲：{buffered}");
    drop(rx);
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .expect("接收端关闭后读任务应退出")
        .unwrap();
}
