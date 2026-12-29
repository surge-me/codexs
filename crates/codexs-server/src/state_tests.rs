use super::*;
use std::time::Instant;

use codexs_core::upstream_config::UpstreamConfig;
use http_body_util::BodyExt;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::passthrough::{PassthroughMeta, forward_http};
use crate::proxy_connect_tests::{
    TempDir, TestCa, build_state_with, headers, http_roundtrip, official_marker, req, respond_raw,
    responder, start_backend, start_proxy_to, write_auth_json,
};

#[test]
fn request_log_serializes_common_fields() {
    let entry = RequestLog::request(
        EVENT_REQUEST,
        "chatgpt.com",
        "GET",
        "/backend-api/me",
        200,
        12,
        Some("me".to_string()),
        Some("me".to_string()),
        None,
    );
    let value = serde_json::to_value(&entry).unwrap();
    assert!(value["ts"].as_str().unwrap().ends_with('Z'));
    assert_eq!(value["event"], "request");
    assert_eq!(value["host"], "chatgpt.com");
    assert_eq!(value["method"], "GET");
    assert_eq!(value["path"], "/backend-api/me");
    assert_eq!(value["status"], 200);
    assert_eq!(value["duration_ms"], 12);
    assert_eq!(value["route_id"], "me");
    assert_eq!(value["handler"], "me");
    assert!(value["error_code"].is_null());
    assert!(value.get("detail").is_none());

    let unmodeled = RequestLog::request(
        EVENT_UNMODELED,
        "chatgpt.com",
        "GET",
        "/backend-api/x",
        404,
        1,
        None,
        None,
        Some(CODE_UNMODELED_ROUTE.to_string()),
    );
    let value = serde_json::to_value(&unmodeled).unwrap();
    assert!(value["route_id"].is_null());
    assert!(value["handler"].is_null());
    assert_eq!(value["error_code"], CODE_UNMODELED_ROUTE);

    let event = RequestLog::event(EVENT_SERVER_START, Some("listeners".to_string()));
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value["event"], "server_start");
    assert_eq!(value["status"], 0);
    assert!(value["route_id"].is_null());
    assert_eq!(value["detail"], "listeners");
}

#[test]
fn ring_buffer_caps_and_keeps_latest() {
    let mut ring = RingBuffer::new(2);
    assert!(ring.is_empty());
    ring.push(1);
    ring.push(2);
    ring.push(3);
    assert_eq!(ring.len(), 2);
    assert_eq!(ring.last_n(10), vec![&2, &3]);
    assert_eq!(ring.last_n(1), vec![&3]);
    assert!(ring.last_n(0).is_empty());

    let mut unmodeled = RingBuffer::new(UNMODELED_RING_CAP);
    for i in 0..(UNMODELED_RING_CAP + 30) {
        unmodeled.push(i);
    }
    assert_eq!(unmodeled.len(), UNMODELED_RING_CAP);
    assert_eq!(unmodeled.last_n(1), vec![&(UNMODELED_RING_CAP + 29)]);
}

#[test]
fn log_level_orders_and_parses() {
    assert!(LogLevel::Error > LogLevel::Info);
    assert_eq!(LogLevel::parse("info"), Some(LogLevel::Info));
    assert_eq!(LogLevel::parse("verbose"), None);
}

fn scan_canaries(texts: &[String], canaries: &[&str]) -> usize {
    let mut hits = 0;
    for text in texts {
        for canary in canaries {
            hits += text.matches(canary).count();
        }
    }
    hits
}

async fn admin_bodies(state: Arc<AppState>) -> (String, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = super::admin::admin_router(state);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let requests_raw =
        b"GET /requests?limit=500 HTTP/1.1\r\nHost: admin\r\nConnection: close\r\n\r\n";
    let (_, _, requests_body) = http_roundtrip(addr, requests_raw).await;
    let unmodeled_raw = b"GET /unmodeled HTTP/1.1\r\nHost: admin\r\nConnection: close\r\n\r\n";
    let (_, _, unmodeled_body) = http_roundtrip(addr, unmodeled_raw).await;
    task.abort();
    (
        String::from_utf8_lossy(&requests_body).to_string(),
        String::from_utf8_lossy(&unmodeled_body).to_string(),
    )
}

#[tokio::test]
async fn redaction_redline_scans_all_log_surfaces_and_negative_control() {
    let canaries = [
        "canary-auth-123",
        "canary-cookie-123",
        "canary-proxy-123",
        "canary-query-123",
        "canary-proxyurl-123",
        "canary-authjson-123",
        "canary-refreshjson-123",
        "canary-sse-123",
        "canary-detail-123",
        "canary-admin-123",
        "canary-unmodeled-123",
        "canary-stdout-123",
    ];
    let routes = r#"
[[route]]
id = "boom"
path = "/boom"
handler = "Bearer canary-detail-123"

[[route]]
id = "me"
path = "/backend-api/me"
handler = "me"
"#;
    let (_dir, state) = build_state_with(
        "redline-local",
        routes,
        UpstreamConfig::default(),
        None,
        &[],
    );

    // 错误 detail（handler 名带 Bearer canary）→ 日志与错误体均脱敏。
    let boom =
        crate::router::handle_chatgpt(&state, req("GET", "chatgpt.com", "/boom", "", "")).await;
    assert_eq!(boom.status().as_u16(), 500);
    let body = boom.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap();
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("canary-detail-123"), "message={message}");
    assert!(message.contains("<redacted>"), "message={message}");

    // 头与 query canary 不进日志。
    let mut request = req(
        "GET",
        "chatgpt.com",
        "/backend-api/me",
        "code=canary-query-123",
        "",
    );
    request.headers = headers(&[
        ("Authorization", "Bearer canary-auth-123"),
        ("Cookie", "session=canary-cookie-123"),
        ("Proxy-Authorization", "Basic canary-proxy-123"),
    ]);
    let ok = crate::router::handle_chatgpt(&state, request).await;
    assert_eq!(ok.status().as_u16(), 200);

    // 环形缓冲里的自由文本（模拟任意写入路径）在 admin 返回前必须脱敏。
    state.log_request(RequestLog {
        ts: RequestLog::now_ts(),
        event: EVENT_REQUEST.to_string(),
        host: "chatgpt.com".to_string(),
        method: "GET".to_string(),
        path: "/synthetic".to_string(),
        status: 200,
        duration_ms: 1,
        route_id: None,
        handler: None,
        error_code: None,
        detail: Some("token=canary-admin-123".to_string()),
    });
    state.log_request(RequestLog {
        ts: RequestLog::now_ts(),
        event: EVENT_UNMODELED.to_string(),
        host: "chatgpt.com".to_string(),
        method: "GET".to_string(),
        path: "/synthetic-unmodeled".to_string(),
        status: 404,
        duration_ms: 1,
        route_id: None,
        handler: None,
        error_code: Some(CODE_UNMODELED_ROUTE.to_string()),
        detail: Some("password=canary-unmodeled-123".to_string()),
    });

    // 官方 SSE 响应体、auth.json、代理 URL userinfo 均不得入日志。
    let ca_dir = TempDir::new("ca-redline");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(
                200,
                "OK",
                &[("Content-Type", "text/event-stream")],
                b"data: canary-sse-123\n\n",
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let official_cfg = UpstreamConfig {
        proxy_url: format!(
            "http://canary-user:canary-proxyurl-123@{}:{}",
            proxy.addr.ip(),
            proxy.addr.port()
        ),
        use_system_ca: false,
        ca_bundle: ca.ca_pem_path.clone(),
        connect_timeout_ms: 2000,
        tls_timeout_ms: 2000,
        response_header_timeout_ms: 2000,
        stream_idle_timeout_ms: 2000,
        ..UpstreamConfig::default()
    };
    let (_odir, ostate) = build_state_with(
        "redline-official",
        "",
        official_cfg,
        Some(official_marker()),
        &[],
    );
    write_auth_json(
        &ostate,
        r#"{"tokens":{"access_token":"canary-authjson-123","refresh_token":"canary-refreshjson-123"}}"#,
    );
    let mut oreq = req(
        "POST",
        "chatgpt.com",
        "/backend-api/codex/responses",
        "code=canary-query-123",
        "{}",
    );
    oreq.headers = headers(&[
        ("Authorization", "Bearer canary-auth-123"),
        ("Cookie", "session=canary-cookie-123"),
        ("Proxy-Authorization", "Basic canary-proxy-123"),
    ]);
    let meta = PassthroughMeta {
        target_host: "chatgpt.com".to_string(),
        route_id: None,
        identity: true,
        unmodeled: false,
    };
    let resp = forward_http(&ostate, &oreq, &meta, Instant::now())
        .await
        .unwrap();
    let sse_body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&sse_body).contains("canary-sse-123"));

    let log_local = std::fs::read_to_string(&state.config.log.file).unwrap_or_default();
    let log_official = std::fs::read_to_string(&ostate.config.log.file).unwrap_or_default();
    assert!(log_local.contains("<redacted>"), "log_local={log_local}");
    assert!(log_official.contains("<redacted>") || !log_official.is_empty());

    let (requests_body, unmodeled_body) = admin_bodies(state.clone()).await;
    assert!(
        requests_body.contains("<redacted>"),
        "admin={requests_body}"
    );
    assert!(
        unmodeled_body.contains("<redacted>"),
        "admin={unmodeled_body}"
    );

    let stdout_line = human_line(&RequestLog {
        ts: RequestLog::now_ts(),
        event: EVENT_REQUEST.to_string(),
        host: "chatgpt.com".to_string(),
        method: "GET".to_string(),
        path: "/stdout".to_string(),
        status: 200,
        duration_ms: 1,
        route_id: None,
        handler: None,
        error_code: None,
        detail: Some("Bearer canary-stdout-123".to_string()),
    });
    assert!(stdout_line.contains("<redacted>"), "stdout={stdout_line}");

    let surfaces = vec![
        log_local,
        log_official,
        requests_body,
        unmodeled_body,
        stdout_line,
    ];
    assert_eq!(
        scan_canaries(&surfaces, &canaries),
        0,
        "canary 不得出现在任何日志面"
    );

    // 负向对照：绕过脱敏直接序列化必须能被同一个扫描器抓出。
    let raw = RequestLog {
        ts: RequestLog::now_ts(),
        event: EVENT_REQUEST.to_string(),
        host: "chatgpt.com".to_string(),
        method: "GET".to_string(),
        path: "/raw".to_string(),
        status: 200,
        duration_ms: 1,
        route_id: None,
        handler: None,
        error_code: None,
        detail: Some("token=canary-neg-123".to_string()),
    };
    let unsanitized = serde_json::to_string(&raw).unwrap();
    assert!(scan_canaries(&[unsanitized], &["canary-neg-123"]) > 0);
}

#[test]
fn sanitized_redacts_every_string_field() {
    let entry = RequestLog {
        ts: "2026-12-29T00:00:00.000Z".to_string(),
        event: "request".to_string(),
        host: "chatgpt.com".to_string(),
        method: "GET".to_string(),
        path: "/x?code=canary-path".to_string(),
        status: 200,
        duration_ms: 1,
        route_id: Some("token=canary-route".to_string()),
        handler: Some("Bearer canary-handler".to_string()),
        error_code: Some("codexs.test".to_string()),
        detail: Some("password=canary-detail".to_string()),
    };
    let clean = entry.sanitized();
    let text = serde_json::to_string(&clean).unwrap();
    for canary in [
        "canary-path",
        "canary-route",
        "canary-handler",
        "canary-detail",
    ] {
        assert!(!text.contains(canary), "text={text}");
    }
    assert!(text.contains("<redacted>"), "text={text}");
    assert_eq!(clean.error_code.as_deref(), Some("codexs.test"));
}
