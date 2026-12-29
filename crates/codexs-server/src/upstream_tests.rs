//! `proxy_connect` 的连接/代理/TLS/超时测试（共享夹具在 `proxy_connect_tests.rs`）。

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::path::PathBuf;
use std::time::Duration;

use codexs_core::upstream_config::UpstreamConfig;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

use crate::proxy_connect::{
    UpstreamErrorKind, build_root_store, exchange_head, open_tunnel, parse_proxy_url,
};
use crate::proxy_connect_tests::{
    ProxyBehavior, TempDir, TestCa, responder, start_backend, start_proxy, start_proxy_to, write,
};

// ---- proxy_connect 测试 ----

fn cfg_for_proxy(proxy_url: String) -> UpstreamConfig {
    UpstreamConfig {
        proxy_url,
        connect_timeout_ms: 2000,
        tls_timeout_ms: 2000,
        ..UpstreamConfig::default()
    }
}

#[test]
fn parse_proxy_url_accepts_http_and_rejects_other_schemes() {
    assert!(parse_proxy_url("  ", "chatgpt.com").unwrap().is_none());
    let endpoint = parse_proxy_url("http://user:pass@proxy.test:8080", "chatgpt.com")
        .unwrap()
        .unwrap();
    assert_eq!(endpoint.host, "proxy.test");
    assert_eq!(endpoint.port, 8080);
    assert_eq!(
        endpoint.auth.as_deref(),
        Some(format!("Basic {}", STANDARD.encode("user:pass")).as_str())
    );
    let plain = parse_proxy_url("http://127.0.0.1:7890/", "chatgpt.com")
        .unwrap()
        .unwrap();
    assert_eq!(plain.host, "127.0.0.1");
    assert_eq!(plain.port, 7890);
    assert!(plain.auth.is_none());
    for bad in [
        "socks5://127.0.0.1:1080",
        "https://127.0.0.1:443",
        "127.0.0.1:8080",
        "http://host",
    ] {
        let err = parse_proxy_url(bad, "chatgpt.com").unwrap_err();
        assert_eq!(err.kind, UpstreamErrorKind::ProxyUnsupported, "bad={bad}");
        assert_eq!(err.status(), 503);
        assert_eq!(err.code(), "codexs.upstream_proxy_unsupported");
    }
}

#[tokio::test]
async fn empty_proxy_url_is_503_not_configured() {
    let cfg = cfg_for_proxy(String::new());
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::NotConfigured);
    assert_eq!(err.status(), 503);
    assert_eq!(err.code(), "codexs.upstream_not_configured");
}

#[tokio::test]
async fn socks5_proxy_is_503_unsupported() {
    let cfg = cfg_for_proxy("socks5://127.0.0.1:1080".to_string());
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.status(), 503);
    assert_eq!(err.code(), "codexs.upstream_proxy_unsupported");
}

#[tokio::test]
async fn connect_sends_connect_line_host_auth_and_tls_sni_alpn() {
    let dir = TempDir::new("ca-sni");
    let ca = TestCa::generate(dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let mut buf = [0u8; 1];
            let _ = stream.read(&mut buf).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let proxy_url = format!("http://user:pass@{}:{}", proxy.addr.ip(), proxy.addr.port());
    for use_system_ca in [false, true] {
        let mut cfg = cfg_for_proxy(proxy_url.clone());
        cfg.use_system_ca = use_system_ca;
        cfg.ca_bundle = ca.ca_pem_path.clone();
        let _stream = open_tunnel(&cfg, "chatgpt.com").await.unwrap();
        let record = proxy.records.lock().unwrap().last().cloned().unwrap();
        assert_eq!(record.line, "CONNECT chatgpt.com:443 HTTP/1.1");
        assert_eq!(record.header("host"), Some("chatgpt.com:443"));
        assert_eq!(
            record.header("proxy-authorization"),
            Some(format!("Basic {}", STANDARD.encode("user:pass")).as_str())
        );
        let sni = backend.sni.lock().unwrap().last().cloned().unwrap();
        assert_eq!(sni.as_deref(), Some("chatgpt.com"));
        let alpn = backend.alpn.lock().unwrap().last().cloned().unwrap();
        assert_eq!(alpn, vec![b"http/1.1".to_vec()]);
    }
}

#[tokio::test]
async fn proxy_407_maps_to_502_proxy_error() {
    let proxy = start_proxy(ProxyBehavior::Reject { status: 407 }).await;
    let cfg = cfg_for_proxy(proxy.url());
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::ProxyError);
    assert_eq!(err.status(), 502);
    assert_eq!(err.code(), "codexs.upstream_proxy_error");
    assert!(err.message.contains("407"), "message={}", err.message);
}

#[tokio::test]
async fn unreachable_proxy_maps_to_502_proxy_error() {
    // Windows 上连接已关闭的 127.0.0.1 端口要 ~2s 才回 RST，会先撞连接超时（504）；
    // 用系统立即拒绝的 0.0.0.0:9 稳定触发 TCP connect 失败分支。
    let cfg = cfg_for_proxy("http://0.0.0.0:9".to_string());
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::ProxyError);
    assert_eq!(err.status(), 502);
    assert_eq!(err.code(), "codexs.upstream_proxy_error");
}

#[tokio::test]
async fn connect_timeout_maps_to_504_timeout() {
    let proxy = start_proxy(ProxyBehavior::Hang).await;
    let mut cfg = cfg_for_proxy(proxy.url());
    cfg.connect_timeout_ms = 100;
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::Timeout);
    assert_eq!(err.status(), 504);
    assert_eq!(err.code(), "codexs.upstream_timeout");
    assert!(err.audit_detail().contains("timeout_ms=100"));
}

#[tokio::test]
async fn tls_failures_map_to_502_tls_error() {
    let dir = TempDir::new("ca-fail");
    let ca = TestCa::generate(dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, mut stream| async move {
            let mut buf = [0u8; 1];
            let _ = stream.read(&mut buf).await;
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    // 不注入测试 CA：自签上游必须握手失败（系统根也不信任随机 CA）。
    for use_system_ca in [false, true] {
        let mut cfg = cfg_for_proxy(proxy.url());
        cfg.use_system_ca = use_system_ca;
        let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
        assert_eq!(err.kind, UpstreamErrorKind::TlsError);
        assert_eq!(err.status(), 502);
        assert_eq!(err.code(), "codexs.upstream_tls_error");
    }
}

#[tokio::test]
async fn tls_handshake_timeout_maps_to_504() {
    let dir = TempDir::new("ca-tls-timeout");
    let ca = TestCa::generate(dir.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_addr = listener.local_addr().unwrap();
    let hold = tokio::spawn(async move {
        if let Ok((tcp, _)) = listener.accept().await {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(tcp);
        }
    });
    let proxy = start_proxy_to(silent_addr).await;
    let mut cfg = cfg_for_proxy(proxy.url());
    cfg.use_system_ca = false;
    cfg.ca_bundle = ca.ca_pem_path.clone();
    cfg.tls_timeout_ms = 100;
    let err = open_tunnel(&cfg, "chatgpt.com").await.err().unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::Timeout);
    assert_eq!(err.status(), 504);
    assert_eq!(err.code(), "codexs.upstream_timeout");
    hold.abort();
}

#[tokio::test]
async fn response_header_timeout_maps_to_504_timeout() {
    let dir = TempDir::new("ca-header-timeout");
    let ca = TestCa::generate(dir.path());
    let backend = start_backend(
        &ca,
        responder(|_req, stream| async move {
            tokio::time::sleep(Duration::from_millis(800)).await;
            drop(stream);
        }),
    )
    .await;
    let proxy = start_proxy_to(backend.addr).await;
    let mut cfg = cfg_for_proxy(proxy.url());
    cfg.use_system_ca = false;
    cfg.ca_bundle = ca.ca_pem_path.clone();
    cfg.response_header_timeout_ms = 100;
    let mut stream = open_tunnel(&cfg, "chatgpt.com").await.unwrap();
    let request = b"GET / HTTP/1.1\r\nHost: chatgpt.com\r\nConnection: close\r\n\r\n";
    let err = exchange_head(stream.as_mut(), request, &cfg, "chatgpt.com")
        .await
        .err()
        .unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::Timeout);
    assert_eq!(err.status(), 504);
    assert_eq!(err.code(), "codexs.upstream_timeout");
    assert!(
        err.audit_detail().contains("stage=response_header"),
        "detail={}",
        err.audit_detail()
    );
    assert!(
        err.audit_detail().contains("timeout_ms=100"),
        "detail={}",
        err.audit_detail()
    );
}

#[tokio::test]
async fn upstream_disconnect_before_response_head_maps_to_502_upstream_error() {
    let dir = TempDir::new("ca-header-eof");
    let ca = TestCa::generate(dir.path());
    let backend = start_backend(&ca, responder(|_req, _stream| async move {})).await;
    let proxy = start_proxy_to(backend.addr).await;
    let mut cfg = cfg_for_proxy(proxy.url());
    cfg.use_system_ca = false;
    cfg.ca_bundle = ca.ca_pem_path.clone();
    cfg.response_header_timeout_ms = 2000;
    let mut stream = open_tunnel(&cfg, "chatgpt.com").await.unwrap();
    let request = b"GET / HTTP/1.1\r\nHost: chatgpt.com\r\nConnection: close\r\n\r\n";
    let err = exchange_head(stream.as_mut(), request, &cfg, "chatgpt.com")
        .await
        .err()
        .unwrap();
    assert_eq!(err.kind, UpstreamErrorKind::UpstreamError);
    assert_eq!(err.status(), 502);
    assert_eq!(err.code(), "codexs.upstream_error");
    assert!(
        err.audit_detail().contains("stage=upstream_read"),
        "detail={}",
        err.audit_detail()
    );
}

#[tokio::test]
async fn build_root_store_handles_missing_and_bad_bundles() {
    let mut cfg = UpstreamConfig {
        use_system_ca: false,
        ..UpstreamConfig::default()
    };
    assert!(build_root_store(&cfg, "chatgpt.com").is_ok());
    cfg.ca_bundle = PathBuf::from("no-such-ca-bundle-file.pem");
    let err = build_root_store(&cfg, "chatgpt.com").unwrap_err();
    assert_eq!(err.kind, UpstreamErrorKind::TlsError);
    let dir = TempDir::new("bad-bundle");
    let bad = dir.path().join("bad.pem");
    write(&bad, "not a pem");
    cfg.ca_bundle = bad;
    assert_eq!(
        build_root_store(&cfg, "chatgpt.com").unwrap_err().kind,
        UpstreamErrorKind::TlsError
    );
}
