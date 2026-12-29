//! crl_admin 单元测试：admin 路由 `GET /codexs/crl` 返回 CA 现签 CRL；CA 缺失时 500 且带错误信息。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::to_bytes;
use axum::extract::State;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use http::StatusCode;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose};
use x509_parser::prelude::*;
use x509_parser::revocation_list::CertificateRevocationList;

use crate::crl_admin::get_crl;
use crate::state::{AppState, RuntimeData};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-crl-{tag}-{}-{nanos}",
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

fn write_test_ca(dir: &Path) {
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
        .distinguished_name
        .push(DnType::CommonName, "codexs-crl-test-ca");
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    write(&dir.join("ca.crt"), &cert.pem());
    write(&dir.join("ca.key"), &key.serialize_pem());
}

fn test_config(dir: &Path) -> CodexsConfig {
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
            account: dir.join("data/fake_account.json"),
            user_settings: dir.join("data/fake_user_settings.json"),
            services: dir.join("data/fake_services.json"),
            statsig_snapshot: dir.join("data/ab_initialize.json"),
        },
        routes: RoutesConfig {
            manifest: dir.join("routes.toml"),
            responses_dir: dir.join("responses"),
        },
        plans: PlansConfig {
            catalog: dir.join("plans.toml"),
        },
        unmodeled: UnmodeledConfig {
            mode: UnmodeledMode::Error,
            status: 404,
        },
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

fn build_state(tag: &str) -> (TempDir, Arc<AppState>) {
    let dir = TempDir::new(tag);
    write_test_ca(dir.path());
    write(
        &dir.path().join("data/fake_account.json"),
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#,
    );
    write(
        &dir.path().join("data/fake_user_settings.json"),
        r#"{"voice_enabled":true}"#,
    );
    write(&dir.path().join("data/fake_services.json"), "{}");
    write(
        &dir.path().join("data/ab_initialize.json"),
        r#"{"feature_gates":{}}"#,
    );
    write(
        &dir.path().join("plans.toml"),
        "[[plans]]\nid = \"pro\"\ndisplay_name = \"Pro\"\nfamily = \"pro\"\n[plans.primary]\nlimit_window_seconds = 604800\nreset_after_seconds = 604800\n",
    );
    write(
        &dir.path().join("routes.toml"),
        "[[route]]\nid = \"settings_user\"\nmethod = \"GET\"\npath = \"/backend-api/settings/user\"\nhandler = \"settings_user\"\n",
    );
    let cfg = test_config(dir.path());
    let runtime = RuntimeData::load(&cfg).unwrap();
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

#[tokio::test]
async fn admin_crl_route_serves_ca_signed_crl() {
    let (dir, state) = build_state("ok");
    // admin router 能挂载 CRL 路由（merge 编译/构造检查）。
    let _router = crate::state::admin::admin_router(state.clone());

    let resp = get_crl(State(state.clone())).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/pkix-crl")
    );
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let (_rem, crl) = CertificateRevocationList::from_der(&body).unwrap();

    let ca_pem = fs::read_to_string(dir.path().join("ca.crt")).unwrap();
    let mut reader = std::io::Cursor::new(ca_pem.as_bytes());
    let ca_der = rustls_pemfile::certs(&mut reader).next().unwrap().unwrap();
    let (_rem, ca) = X509Certificate::from_der(&ca_der).unwrap();
    assert_eq!(crl.issuer().to_string(), ca.subject().to_string());
    assert_eq!(crl.iter_revoked_certificates().count(), 0);
}

#[tokio::test]
async fn admin_crl_route_reports_500_when_ca_missing() {
    let (dir, state) = build_state("missing");
    fs::remove_file(dir.path().join("ca.key")).unwrap();
    let resp = get_crl(State(state)).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("生成 CRL 失败"), "{text}");
    assert!(text.contains("ca.key"), "{text}");
}
