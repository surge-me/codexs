use super::*;
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

use codexs_core::upstream_config::UpstreamConfig;
use serde_json::Value;

use crate::passthrough::{PassthroughMeta, forward_http};
use crate::proxy_connect_tests::{
    ProxyBehavior, TempDir, TestCa, build_state_with, official_marker, req, respond_raw, responder,
    start_backend, start_proxy, write_auth_json,
};

fn refresh_cfg(proxy_url: String, ca: &TestCa, client_id: &str) -> UpstreamConfig {
    UpstreamConfig {
        proxy_url,
        use_system_ca: false,
        ca_bundle: ca.ca_pem_path.clone(),
        oauth_client_id: client_id.to_string(),
        connect_timeout_ms: 2000,
        tls_timeout_ms: 2000,
        response_header_timeout_ms: 2000,
        stream_idle_timeout_ms: 2000,
        ..UpstreamConfig::default()
    }
}

fn auth_json(access: &str, refresh: &str) -> String {
    format!(
        r#"{{"OPENAI_API_KEY":null,"tokens":{{"id_token":"id-canary","access_token":"{access}","refresh_token":"{refresh}","account_id":"acc-1"}},"last_refresh":"2026-12-29T00:00:00Z"}}"#
    )
}

fn proxy_for(chatgpt: std::net::SocketAddr, auth: std::net::SocketAddr) -> ProxyBehavior {
    let mut targets = HashMap::new();
    targets.insert("chatgpt.com".to_string(), chatgpt);
    targets.insert("auth.openai.com".to_string(), auth);
    ProxyBehavior::Forward {
        targets,
        fallback: None,
        delay_ms: 0,
    }
}

fn request_with_auth(token: &str) -> crate::state::IncomingRequest {
    let mut request = req("GET", "chatgpt.com", "/backend-api/me", "", "");
    request.headers = crate::proxy_connect_tests::headers(&[(
        "Authorization",
        format!("Bearer {token}").as_str(),
    )]);
    request
}

fn meta_for(host: &str) -> PassthroughMeta {
    PassthroughMeta {
        target_host: host.to_string(),
        route_id: None,
        identity: true,
        unmodeled: false,
    }
}

fn log_text(state: &AppState) -> String {
    std::fs::read_to_string(&state.config.log.file).unwrap_or_default()
}

#[tokio::test]
async fn refresh_after_401_updates_auth_json_with_backup_and_retries_once() {
    let ca_dir = TempDir::new("ca-refresh");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(
        &ca,
        responder(|request, mut stream| async move {
            let auth = request.header("authorization").unwrap_or("").to_string();
            let raw = if auth.contains("old-access-canary") {
                respond_raw(
                    401,
                    "Unauthorized",
                    &[("Content-Type", "application/json")],
                    br#"{"error":"unauthorized"}"#,
                )
            } else {
                respond_raw(
                    200,
                    "OK",
                    &[("Content-Type", "application/json")],
                    br#"{"ok":true}"#,
                )
            };
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let auth = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(
                200,
                "OK",
                &[("Content-Type", "application/json")],
                br#"{"access_token":"new-access-canary","refresh_token":"refresh-canary-2"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
    let cfg = refresh_cfg(proxy.url(), &ca, "client-xyz");
    let (_dir, state) = build_state_with("refresh-ok", "", cfg, Some(official_marker()), &[]);
    write_auth_json(&state, &auth_json("old-access-canary", "refresh-canary-1"));

    let request = request_with_auth("old-access-canary");
    let resp = forward_http(&state, &request, &meta_for("chatgpt.com"), Instant::now())
        .await
        .expect("刷新后重试应成功");
    assert_eq!(resp.status().as_u16(), 200);
    let body = http_body_util::BodyExt::collect(resp.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(body.as_ref(), br#"{"ok":true}"#);

    let chat_requests = chatgpt.requests.lock().unwrap().clone();
    assert_eq!(chat_requests.len(), 2);
    assert_eq!(
        chat_requests[0].header("authorization"),
        Some("Bearer old-access-canary")
    );
    assert_eq!(
        chat_requests[1].header("authorization"),
        Some("Bearer new-access-canary")
    );

    let auth_requests = auth.requests.lock().unwrap().clone();
    assert_eq!(auth_requests.len(), 1);
    assert_eq!(auth_requests[0].method, "POST");
    assert_eq!(auth_requests[0].target, "/oauth/token");
    assert_eq!(auth_requests[0].header("host"), Some("auth.openai.com"));
    assert_eq!(
        auth_requests[0].header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    let form = String::from_utf8_lossy(&auth_requests[0].body).to_string();
    assert!(form.contains("grant_type=refresh_token"), "form={form}");
    assert!(
        form.contains("refresh_token=refresh-canary-1"),
        "form={form}"
    );
    assert!(form.contains("client_id=client-xyz"), "form={form}");

    let path = state.config.official_codex_home().join("auth.json");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["tokens"]["access_token"], "new-access-canary");
    assert_eq!(saved["tokens"]["refresh_token"], "refresh-canary-2");
    assert_eq!(saved["tokens"]["id_token"], "id-canary");
    assert_eq!(saved["tokens"]["account_id"], "acc-1");
    let backups: Vec<String> = std::fs::read_dir(state.config.official_codex_home())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("auth.json.bak-"))
        .collect();
    assert_eq!(backups.len(), 1, "覆盖 auth.json 前应生成备份：{backups:?}");

    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_token_refresh\""),
        "log={log}"
    );
    assert!(log.contains("result=ok profile=official"), "log={log}");
    for canary in [
        "old-access-canary",
        "new-access-canary",
        "refresh-canary-1",
        "refresh-canary-2",
        "id-canary",
    ] {
        assert!(!log.contains(canary), "日志不得含 token：{canary}");
    }
}

#[tokio::test]
async fn concurrent_401s_share_one_refresh() {
    let ca_dir = TempDir::new("ca-refresh-concurrent");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(
        &ca,
        responder(|request, mut stream| async move {
            let auth = request.header("authorization").unwrap_or("").to_string();
            let raw = if auth.contains("old-access-canary") {
                respond_raw(401, "Unauthorized", &[], b"{}")
            } else {
                respond_raw(200, "OK", &[], b"{\"ok\":true}")
            };
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let auth = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let raw = respond_raw(
                200,
                "OK",
                &[("Content-Type", "application/json")],
                br#"{"access_token":"new-access-canary","refresh_token":"refresh-canary-2"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
    let cfg = refresh_cfg(proxy.url(), &ca, "client-xyz");
    let (_dir, state) =
        build_state_with("refresh-concurrent", "", cfg, Some(official_marker()), &[]);
    write_auth_json(&state, &auth_json("old-access-canary", "refresh-canary-1"));

    let mut handles = Vec::new();
    for _ in 0..4 {
        let state = state.clone();
        handles.push(tokio::spawn(async move {
            let request = request_with_auth("old-access-canary");
            let resp = forward_http(&state, &request, &meta_for("chatgpt.com"), Instant::now())
                .await
                .unwrap();
            resp.status().as_u16()
        }));
    }
    for handle in handles {
        assert_eq!(handle.await.unwrap(), 200);
    }
    let auth_requests = auth.requests.lock().unwrap().clone();
    assert_eq!(auth_requests.len(), 1, "并发 401 只应触发一次刷新");
    let chat_requests = chatgpt.requests.lock().unwrap().clone();
    assert_eq!(chat_requests.len(), 8);
    let old_count = chat_requests
        .iter()
        .filter(|r| r.header("authorization") == Some("Bearer old-access-canary"))
        .count();
    let new_count = chat_requests
        .iter()
        .filter(|r| r.header("authorization") == Some("Bearer new-access-canary"))
        .count();
    assert_eq!(old_count, 4);
    assert_eq!(new_count, 4);
}

#[tokio::test]
async fn refresh_failure_passes_original_401_and_shares_failure() {
    let ca_dir = TempDir::new("ca-refresh-fail");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(
                401,
                "Unauthorized",
                &[("Content-Type", "application/json")],
                br#"{"error":"unauthorized","n":1}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let auth = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let raw = respond_raw(
                400,
                "Bad Request",
                &[("Content-Type", "application/json")],
                br#"{"error":"invalid_grant"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
    let cfg = refresh_cfg(proxy.url(), &ca, "client-xyz");
    let (_dir, state) = build_state_with("refresh-fail", "", cfg, Some(official_marker()), &[]);
    write_auth_json(&state, &auth_json("old-access-canary", "refresh-canary-1"));

    let mut handles = Vec::new();
    for _ in 0..3 {
        let state = state.clone();
        handles.push(tokio::spawn(async move {
            let request = request_with_auth("old-access-canary");
            let resp = forward_http(&state, &request, &meta_for("chatgpt.com"), Instant::now())
                .await
                .unwrap();
            let status = resp.status().as_u16();
            let body = http_body_util::BodyExt::collect(resp.into_body())
                .await
                .unwrap()
                .to_bytes();
            (status, body)
        }));
    }
    for handle in handles {
        let (status, body) = handle.await.unwrap();
        assert_eq!(status, 401);
        assert_eq!(body.as_ref(), br#"{"error":"unauthorized","n":1}"#);
    }
    assert_eq!(auth.requests.lock().unwrap().len(), 1);
    assert_eq!(chatgpt.requests.lock().unwrap().len(), 3);
    let log = log_text(&state);
    assert_eq!(
        log.matches("\"event\":\"official_token_refresh\"").count(),
        1
    );
    assert!(log.contains("result=fail profile=official"), "log={log}");
    assert!(!log.contains("refresh-canary-1"), "log={log}");
}

#[tokio::test]
async fn retry_still_401_passes_through_without_loop() {
    let ca_dir = TempDir::new("ca-refresh-retry401");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(401, "Unauthorized", &[], b"{\"still\":401}");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let auth = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(
                200,
                "OK",
                &[("Content-Type", "application/json")],
                br#"{"access_token":"new-access-canary","refresh_token":"refresh-canary-2"}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
    let cfg = refresh_cfg(proxy.url(), &ca, "client-xyz");
    let (_dir, state) = build_state_with("refresh-retry401", "", cfg, Some(official_marker()), &[]);
    write_auth_json(&state, &auth_json("old-access-canary", "refresh-canary-1"));
    let request = request_with_auth("old-access-canary");
    let resp = forward_http(&state, &request, &meta_for("chatgpt.com"), Instant::now())
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 401);
    let body = http_body_util::BodyExt::collect(resp.into_body())
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(body.as_ref(), br#"{"still":401}"#);
    assert_eq!(chatgpt.requests.lock().unwrap().len(), 2);
    assert_eq!(auth.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn auth_host_401_does_not_trigger_refresh() {
    let ca_dir = TempDir::new("ca-refresh-authhost");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(&ca, responder(|_request, _stream| async {})).await;
    let auth = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(401, "Unauthorized", &[], b"{\"auth\":401}");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
    let cfg = refresh_cfg(proxy.url(), &ca, "client-xyz");
    let (_dir, state) = build_state_with("refresh-authhost", "", cfg, Some(official_marker()), &[]);
    write_auth_json(&state, &auth_json("old-access-canary", "refresh-canary-1"));
    let mut request = req("GET", "auth.openai.com", "/api/accounts", "", "");
    request.headers =
        crate::proxy_connect_tests::headers(&[("Authorization", "Bearer old-access-canary")]);
    let resp = forward_http(
        &state,
        &request,
        &meta_for("auth.openai.com"),
        Instant::now(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status().as_u16(), 401);
    assert_eq!(
        auth.requests.lock().unwrap().len(),
        1,
        "不得对 auth.openai.com 触发刷新"
    );
    assert_eq!(chatgpt.requests.lock().unwrap().len(), 0);
    assert!(!log_text(&state).contains("official_token_refresh"));
}

#[tokio::test]
async fn empty_client_id_or_missing_refresh_token_skips_refresh() {
    let ca_dir = TempDir::new("ca-refresh-disabled");
    let ca = TestCa::generate(ca_dir.path());
    let chatgpt = start_backend(
        &ca,
        responder(|_request, mut stream| async move {
            let raw = respond_raw(401, "Unauthorized", &[], b"{\"no\":401}");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let auth = start_backend(&ca, responder(|_request, _stream| async {})).await;

    for (tag, client_id, auth_content) in [
        (
            "no-client-id",
            "",
            auth_json("old-access-canary", "refresh-canary-1"),
        ),
        (
            "no-refresh-token",
            "client-xyz",
            r#"{"tokens":{"access_token":"old-access-canary","refresh_token":""}}"#.to_string(),
        ),
    ] {
        let proxy = start_proxy(proxy_for(chatgpt.addr, auth.addr)).await;
        let cfg = refresh_cfg(proxy.url(), &ca, client_id);
        let (_dir, state) = build_state_with(tag, "", cfg, Some(official_marker()), &[]);
        write_auth_json(&state, &auth_content);
        let request = request_with_auth("old-access-canary");
        let resp = forward_http(&state, &request, &meta_for("chatgpt.com"), Instant::now())
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 401, "tag={tag}");
        assert_eq!(auth.requests.lock().unwrap().len(), 0, "tag={tag}");
        assert!(
            !log_text(&state).contains("official_token_refresh"),
            "tag={tag}"
        );
    }
}
