use super::*;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig,
};
use http_body_util::BodyExt;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[rustfmt::skip]
fn test_config(dir: &Path, mode: UnmodeledMode) -> CodexsConfig {
    CodexsConfig {
        server: ServerConfig {
            chatgpt_listen: "127.0.0.2:18443".to_string(),
            ab_listen: "127.0.0.1:18443".to_string(),
            admin_listen: "127.0.0.1:18787".to_string(),
            tls: TlsConfig {
                ca_cert: dir.join("ca.crt"),
                ca_key: dir.join("ca.key"),
                chatgpt_cert: dir.join("backend.crt"),
                chatgpt_key: dir.join("backend.key"),
                ab_cert: dir.join("server.crt"),
                ab_key: dir.join("server.key"),
                chatgpt_san: vec!["chatgpt.com".to_string()],
                ab_san: vec!["ab.chatgpt.com".to_string()],
                validity_days: 1,
            },
        },
        data: DataConfig {
            dir: dir.join("data"),
            account: dir.join("data/account.json"),
            user_settings: dir.join("data/user_settings.json"),
            services: dir.join("data/services.json"),
            statsig_snapshot: dir.join("data/statsig.json"),
        },
        routes: RoutesConfig {
            manifest: dir.join("routes.toml"),
            responses_dir: dir.join("responses"),
        },
        plans: PlansConfig {
            catalog: dir.join("plans.toml"),
        },
        unmodeled: UnmodeledConfig { mode, status: 404 },
        log: LogConfig {
            file: dir.join("logs/server.jsonl"),
            level: "info".to_string(),
        },
        client: ClientConfig {
            codex_home: dir.join("codex-home"),
            hosts_file: dir.join("hosts"),
            codex_exe: dir.join("codex"),
            official_codex_home: Default::default(),
        },
        upstream: Default::default(),
    }
}

fn write_data(dir: &Path) {
    write(
        &dir.join("data/account.json"),
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#,
    );
    write(
        &dir.join("data/user_settings.json"),
        r#"{"voice_enabled":true}"#,
    );
    write(&dir.join("data/services.json"), "{}");
    write(&dir.join("data/statsig.json"), r#"{"feature_gates":{}}"#);
    write(
        &dir.join("plans.toml"),
        r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 604800
reset_after_seconds = 604800
"#,
    );
}

fn build_state(tag: &str, routes_toml: &str, mode: UnmodeledMode) -> (TempDir, Arc<AppState>) {
    let dir = TempDir::new(tag);
    write_data(dir.path());
    write(&dir.path().join("routes.toml"), routes_toml);
    write(
        &dir.path().join("responses/hello.json"),
        r#"{"hello":true}"#,
    );
    let cfg = test_config(dir.path(), mode);
    let runtime = crate::state::RuntimeData::load(&cfg).unwrap();
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

fn req(method: &str, host: &str, path: &str, query: &str, body: &str) -> IncomingRequest {
    IncomingRequest {
        method: method.to_string(),
        host: host.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers: HeaderMap::new(),
        body: Bytes::from(body.to_string()),
    }
}

fn header<'a>(resp: &'a HttpResponse<Full<Bytes>>, name: &str) -> Option<&'a str> {
    resp.headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

async fn body_json(resp: HttpResponse<Full<Bytes>>) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

const ROUTES: &str = r#"
[[route]]
id = "hello"
path = "/hello"
handler = "static"
body = "hello.json"

[[route]]
id = "item"
path = "/items/{id}"
handler = "static"
body = "hello.json"

[[route]]
id = "me"
path = "/backend-api/me"
handler = "me"
"#;

#[tokio::test]
async fn dispatches_static_param_and_dynamic_routes() {
    let (_dir, state) = build_state("dispatch", ROUTES, UnmodeledMode::Error);
    let resp = handle_chatgpt(&state, req("GET", "chatgpt.com", "/hello", "", "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(header(&resp, "content-type"), Some("application/json"));
    assert_eq!(header(&resp, "cache-control"), Some("no-store"));
    assert_eq!(body_json(resp).await["hello"], true);

    let resp = handle_chatgpt(&state, req("GET", "chatgpt.com", "/items/42", "", "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(body_json(resp).await["hello"], true);

    let resp = handle_chatgpt(&state, req("GET", "chatgpt.com", "/backend-api/me", "", "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["id"], "user-0001");
    assert_eq!(body["email"], "dev@example.test");

    let recent = state.recent_requests(10);
    assert_eq!(recent.len(), 3);
    assert_eq!(recent[0].route_id.as_deref(), Some("hello"));
    assert_eq!(recent[1].route_id.as_deref(), Some("item"));
    assert_eq!(recent[2].route_id.as_deref(), Some("me"));
    assert_eq!(recent[2].handler.as_deref(), Some("me"));
    assert_eq!(recent[2].event, "request");
}

#[tokio::test]
async fn unmodeled_error_and_empty_modes() {
    let (_dir, state) = build_state("unmodeled-error", ROUTES, UnmodeledMode::Error);
    let resp = handle_chatgpt(
        &state,
        req("GET", "chatgpt.com", "/backend-api/nope", "", ""),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 404);
    let body = body_json(resp).await;
    assert_eq!(body["error"]["code"], "codexs.unmodeled_route");
    assert_eq!(body["error"]["method"], "GET");
    assert_eq!(body["error"]["host"], "chatgpt.com");
    assert_eq!(body["error"]["path"], "/backend-api/nope");
    let stats = state.stats_snapshot();
    assert_eq!(stats.unmodeled_total, 1);
    assert_eq!(stats.by_status.get("404"), Some(&1));
    let items = state.unmodeled_items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].event, "unmodeled_route");
    assert_eq!(
        items[0].error_code.as_deref(),
        Some("codexs.unmodeled_route")
    );
    assert!(items[0].route_id.is_none());

    let (_dir2, state2) = build_state("unmodeled-empty", ROUTES, UnmodeledMode::Empty);
    let resp = handle_chatgpt(
        &state2,
        req("GET", "chatgpt.com", "/backend-api/nope", "", ""),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(header(&resp, "x-codexs-unmodeled"), Some("1"));
    assert_eq!(body_json(resp).await, json!({}));
    let items = state2.unmodeled_items();
    assert_eq!(
        items[0].error_code.as_deref(),
        Some("codexs.unmodeled_empty")
    );
}

#[tokio::test]
async fn head_and_options_shapes() {
    let (_dir, state) = build_state("head-options", ROUTES, UnmodeledMode::Error);
    let get = handle_chatgpt(&state, req("GET", "chatgpt.com", "/hello", "", "")).await;
    let get_len = get.into_body().collect().await.unwrap().to_bytes().len();
    let expected_len = get_len.to_string();

    let resp = handle_chatgpt(&state, req("HEAD", "chatgpt.com", "/hello", "", "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(header(&resp, "content-length"), Some(expected_len.as_str()));
    assert_eq!(header(&resp, "content-type"), Some("application/json"));
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty());

    let resp = handle_chatgpt(
        &state,
        req("HEAD", "chatgpt.com", "/backend-api/me", "", ""),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty());

    let resp = handle_chatgpt(&state, req("OPTIONS", "chatgpt.com", "/anything", "", "")).await;
    assert_eq!(resp.status().as_u16(), 204);
    assert!(header(&resp, "content-type").is_none());
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.is_empty());
    let recent = state.recent_requests(10);
    assert_eq!(recent.last().unwrap().method, "OPTIONS");
    assert_eq!(recent.last().unwrap().status, 204);
}

#[tokio::test]
async fn unknown_handler_and_missing_static_return_500() {
    let routes = r#"
[[route]]
id = "bad"
path = "/bad"
handler = "no_such_handler"

[[route]]
id = "missing"
path = "/missing"
handler = "static"
body = "missing.json"
"#;
    let (_dir, state) = build_state("unknown-handler", routes, UnmodeledMode::Error);
    let resp = handle_chatgpt(&state, req("GET", "chatgpt.com", "/bad", "", "")).await;
    assert_eq!(resp.status().as_u16(), 500);
    let body = body_json(resp).await;
    assert_eq!(body["error"]["code"], "codexs.handler_error");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown handler: no_such_handler")
    );

    let resp = handle_chatgpt(&state, req("GET", "chatgpt.com", "/missing", "", "")).await;
    assert_eq!(resp.status().as_u16(), 500);
    let body = body_json(resp).await;
    assert_eq!(body["error"]["code"], "codexs.handler_error");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("missing.json")
    );

    let log_text = fs::read_to_string(&state.config.log.file).unwrap();
    assert!(log_text.contains("\"event\":\"handler_error\""));
    assert!(log_text.contains("unknown handler: no_such_handler"));
    assert!(log_text.contains("missing.json"));
    let recent = state.recent_requests(10);
    assert_eq!(recent.len(), 2);
    assert!(
        recent
            .iter()
            .all(|entry| entry.error_code.as_deref() == Some("codexs.handler_error"))
    );
}

#[tokio::test]
async fn settings_user_patch_persists_and_hides_underscore_keys() {
    let routes = r#"
[[route]]
id = "settings_user"
method = "*"
path = "/backend-api/settings/user"
handler = "settings_user"
"#;
    let (_dir, state) = build_state("settings", routes, UnmodeledMode::Error);
    let resp = handle_chatgpt(
        &state,
        req(
            "PATCH",
            "chatgpt.com",
            "/backend-api/settings/user",
            "",
            r#"{"voice_enabled":true,"_hidden":1}"#,
        ),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["settings"]["voice_enabled"], true);
    assert!(body["settings"].get("_hidden").is_none());
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&state.config.data.user_settings).unwrap())
            .unwrap();
    assert_eq!(saved["voice_enabled"], true);
    assert!(saved.get("_hidden").is_none());
}

#[tokio::test]
async fn ab_listener_serves_snapshot_bytes() {
    let (_dir, state) = build_state("ab", ROUTES, UnmodeledMode::Error);
    let resp = handle_ab(
        &state,
        req("GET", "ab.chatgpt.com", "/v1/initialize", "", ""),
    );
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(header(&resp, "content-type"), Some("application/json"));
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), br#"{"feature_gates":{}}"#);

    let resp = handle_ab(
        &state,
        req("POST", "ab.chatgpt.com", "/v1/initialize/extra", "", "{}"),
    );
    assert_eq!(resp.status().as_u16(), 200);

    let resp = handle_ab(&state, req("GET", "ab.chatgpt.com", "/v1/other", "", ""));
    assert_eq!(resp.status().as_u16(), 204);
}

// ---- 官方模式端到端路由测试（serve_https + 假 CONNECT 代理 + TLS 后端） ----

use crate::proxy_connect_tests::{
    TempDir as PxTempDir, TestCa, build_state_with, header_get, http_roundtrip, official_marker,
    respond_raw, responder, start_backend, start_https_server, start_proxy_to,
};
use codexs_core::upstream_config::UpstreamConfig;

fn raw_http(
    method: &str,
    host: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut out =
        format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n").into_bytes();
    for (name, value) in extra_headers {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

fn official_upstream(proxy_url: String, ca: &TestCa) -> UpstreamConfig {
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

fn log_text(state: &AppState) -> String {
    fs::read_to_string(&state.config.log.file).unwrap_or_default()
}

#[tokio::test]
async fn official_identity_paths_bypass_intercept_and_passthrough() {
    let ca_dir = PxTempDir::new("ca-official-identity");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(
                200,
                "OK",
                &[("Content-Type", "application/json")],
                br#"{"upstream":true}"#,
            );
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let routes = r#"
[[route]]
id = "me"
method = "*"
path = "/backend-api/me"
handler = "me"
"#;
    let extra = [(
        "data/official_routes.json",
        r#"{"schema":"codexs.official_routes.v1","master":true,"unmodeled_passthrough":true,"intercepts":{}}"#,
    )];
    let (_dir, state) = build_state_with(
        "official-identity",
        routes,
        official_upstream(proxy.url(), &ca),
        Some(official_marker()),
        &extra,
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http(
        "GET",
        "chatgpt.com",
        "/backend-api/me",
        &[("Authorization", "Bearer canary")],
        b"",
    );
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(body.as_slice(), br#"{"upstream":true}"#);
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.target, "/backend-api/me");
    assert_eq!(recorded.header("host"), Some("chatgpt.com"));
    let log = log_text(&state);
    assert!(log.contains("identity=1"), "log={log}");

    let raw = raw_http("POST", "auth.openai.com", "/oauth/token", &[], b"{}");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(body.as_slice(), br#"{"upstream":true}"#);
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.target, "/oauth/token");
    assert_eq!(recorded.header("host"), Some("auth.openai.com"));
    assert!(log_text(&state).contains("upstream=auth.openai.com"));
}

#[tokio::test]
async fn official_master_false_passes_intercept_route_through() {
    let ca_dir = PxTempDir::new("ca-official-master-off");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(200, "OK", &[], b"{\"sd\":\"upstream\"}");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let routes = r#"
[[route]]
id = "skydive_realtime"
host = "chatgpt.com"
method = "*"
path = "/realtime/sd"
handler = "skydive_proxy"
"#;
    let extra = [(
        "data/official_routes.json",
        r#"{"schema":"codexs.official_routes.v1","master":false,"unmodeled_passthrough":true,"intercepts":{"skydive_realtime":true}}"#,
    )];
    let (_dir, state) = build_state_with(
        "official-master-off",
        routes,
        official_upstream(proxy.url(), &ca),
        Some(official_marker()),
        &extra,
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("POST", "chatgpt.com", "/realtime/sd", &[], b"{}");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(body.as_slice(), b"{\"sd\":\"upstream\"}");
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.target, "/realtime/sd");
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_passthrough\""),
        "log={log}"
    );
    assert!(
        log.contains("\"route_id\":\"skydive_realtime\""),
        "log={log}"
    );
    assert!(!log.contains("official_intercept"), "log={log}");
}

#[tokio::test]
async fn official_intercept_enabled_runs_local_handler_and_never_falls_back() {
    let ca_dir = PxTempDir::new("ca-official-intercept");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(200, "OK", &[], b"{\"should\":\"not-reach\"}");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let routes = r#"
[[route]]
id = "skydive_realtime"
host = "chatgpt.com"
method = "*"
path = "/realtime/sd"
handler = "skydive_proxy"
"#;
    let extra = [(
        "data/official_routes.json",
        r#"{"schema":"codexs.official_routes.v1","master":true,"unmodeled_passthrough":true,"intercepts":{"skydive_realtime":true}}"#,
    )];
    let (_dir, state) = build_state_with(
        "official-intercept",
        routes,
        official_upstream(proxy.url(), &ca),
        Some(official_marker()),
        &extra,
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("POST", "chatgpt.com", "/realtime/sd", &[], b"{}");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 503, "拦截 handler 未配置应显式报错，不回落透传");
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"]["code"], "codexs.handler_error");
    assert_eq!(
        proxy.connections.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_intercept\""),
        "log={log}"
    );
    assert!(
        log.contains("\"route_id\":\"skydive_realtime\""),
        "log={log}"
    );
    assert!(log.contains("\"event\":\"handler_error\""), "log={log}");
    assert!(!log.contains("official_passthrough"), "log={log}");
}

#[tokio::test]
async fn official_unmodeled_default_passthrough_and_blocked() {
    let ca_dir = PxTempDir::new("ca-official-unmodeled");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(200, "OK", &[], b"upstream-unmodeled");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let (_dir, state) = build_state_with(
        "official-unmodeled-pass",
        "",
        official_upstream(proxy.url(), &ca),
        Some(official_marker()),
        &[],
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("GET", "chatgpt.com", "/not-modeled", &[], b"");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(body.as_slice(), b"upstream-unmodeled");
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.target, "/not-modeled");
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_unmodeled_passthrough\""),
        "log={log}"
    );
    assert!(log.contains("unmodeled=1"), "log={log}");

    let proxy2 = start_proxy_to(backend.addr).await;
    let extra = [(
        "data/official_routes.json",
        r#"{"schema":"codexs.official_routes.v1","master":false,"unmodeled_passthrough":false,"intercepts":{}}"#,
    )];
    let (_dir2, state2) = build_state_with(
        "official-unmodeled-blocked",
        "",
        official_upstream(proxy2.url(), &ca),
        Some(official_marker()),
        &extra,
    );
    let server2 = start_https_server(state2.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("GET", "chatgpt.com", "/not-modeled", &[], b"");
    let (status, _, body) = http_roundtrip(server2.addr, &raw).await;
    assert_eq!(status, 404);
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"]["code"], "codexs.unmodeled_route");
    assert_eq!(
        proxy2.connections.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    let log2 = log_text(&state2);
    assert!(
        log2.contains("\"event\":\"official_unmodeled_blocked\""),
        "log={log2}"
    );
    assert!(log2.contains("\"status\":404"), "log={log2}");
}

#[tokio::test]
async fn official_options_not_short_circuited() {
    let ca_dir = PxTempDir::new("ca-official-options");
    let ca = TestCa::generate(ca_dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let raw = respond_raw(200, "OK", &[], b"options-upstream");
            let _ = stream.write_all(&raw).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let (_dir, state) = build_state_with(
        "official-options",
        "",
        official_upstream(proxy.url(), &ca),
        Some(official_marker()),
        &[],
    );
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("OPTIONS", "chatgpt.com", "/anything", &[], b"");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200, "official 下 OPTIONS 不得短路 204");
    assert_eq!(body.as_slice(), b"options-upstream");
    let recorded = backend.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(recorded.method, "OPTIONS");
    assert_eq!(recorded.target, "/anything");
}

#[tokio::test]
async fn local_mode_serve_https_keeps_behavior() {
    let (_dir, state) = build_state("local-serve", ROUTES, UnmodeledMode::Error);
    let server = start_https_server(state.clone(), ListenerKind::Chatgpt).await;
    let raw = raw_http("GET", "chatgpt.com", "/hello", &[], b"");
    let (status, headers, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 200);
    assert_eq!(header_get(&headers, "cache-control"), Some("no-store"));
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["hello"], true);

    let raw = raw_http("OPTIONS", "chatgpt.com", "/anything", &[], b"");
    let (status, _, body) = http_roundtrip(server.addr, &raw).await;
    assert_eq!(status, 204);
    assert!(body.is_empty());
}
