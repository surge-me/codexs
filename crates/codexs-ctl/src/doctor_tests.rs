//! doctor 的单元测试（由 doctor.rs 以 #[cfg(test)] #[path] 引入）。

use super::*;
use chrono::{DateTime, Utc};

fn sample_account() -> Account {
    Account {
        account_id: "acct-1".to_string(),
        user_id: "user-1".to_string(),
        account_user_id: "acct-1-user-1".to_string(),
        email: "u@example.test".to_string(),
        plan_type: "pro".to_string(),
        structure: "personal".to_string(),
        name: "Test".to_string(),
    }
}

#[test]
fn plan_consistency_compares_exact_values() {
    let (status, detail) = evaluate_plan_consistency("pro", Some("pro"));
    assert_eq!(status, CheckStatus::Pass);
    assert!(detail.contains("pro"));

    let (status, detail) = evaluate_plan_consistency("pro", Some("plus"));
    assert_eq!(status, CheckStatus::Fail);
    assert!(detail.contains("account=pro") && detail.contains("auth.json JWT=plus"));

    let (status, _) = evaluate_plan_consistency("pro", None);
    assert_eq!(status, CheckStatus::Fail);
}

#[test]
fn expiry_classification_covers_expired_warn_pass() {
    let now = 1_700_000_000_i64;
    let (status, detail) = evaluate_expiry(now - 1, now);
    assert_eq!(status, CheckStatus::Fail);
    assert!(detail.contains("已过期"));
    let (status, _) = evaluate_expiry(now, now);
    assert_eq!(status, CheckStatus::Fail);

    let (status, detail) = evaluate_expiry(now + 10 * 86_400, now);
    assert_eq!(status, CheckStatus::Warn);
    assert!(detail.contains("剩余 10 天"));

    let (status, detail) = evaluate_expiry(now + 100 * 86_400, now);
    assert_eq!(status, CheckStatus::Pass);
    assert!(detail.contains("剩余 100 天"));
}

#[test]
fn unmodeled_classification_distinguishes_zero_positive_and_unknown() {
    assert_eq!(classify_unmodeled(Some(0)).0, CheckStatus::Pass);
    assert_eq!(classify_unmodeled(Some(3)).0, CheckStatus::Warn);
    assert_eq!(classify_unmodeled(None).0, CheckStatus::Warn);
    assert!(classify_unmodeled(Some(3)).1.contains("3"));
}

#[test]
fn codex_config_parse_accepts_valid_and_rejects_invalid() {
    assert!(parse_codex_config("model = \"gpt-5\"\n[features]\nmemories = true\n").is_ok());
    assert!(parse_codex_config("model = [").is_err());
}

#[test]
fn plan_from_auth_json_reads_jwt_claim() {
    let acct = sample_account();
    let now = DateTime::parse_from_rfc3339("2026-12-25T04:15:00Z")
        .expect("固定时间应可解析")
        .with_timezone(&Utc);
    let token = jwt::make_jwt_now(&acct, now);
    let auth = serde_json::json!({
        "auth_mode": "chatgpt",
        "tokens": {"id_token": token, "access_token": token}
    });
    assert_eq!(plan_from_auth_json(&auth.to_string()).as_deref(), Ok("pro"));

    let no_tokens = serde_json::json!({"auth_mode": "chatgpt"});
    assert!(plan_from_auth_json(&no_tokens.to_string()).is_err());
    assert!(plan_from_auth_json("not-json").is_err());
    let bad_jwt = serde_json::json!({"tokens": {"id_token": "a.b"}});
    assert!(plan_from_auth_json(&bad_jwt.to_string()).is_err());
}

#[test]
fn hosts_evaluation_reports_missing_entries() {
    let all = "127.0.0.1 ab.chatgpt.com\n127.0.0.2 chatgpt.com\n127.0.0.2 auth.openai.com\n";
    assert_eq!(evaluate_hosts(all).0, CheckStatus::Pass);
    let partial = "127.0.0.1 ab.chatgpt.com\n";
    let (status, detail) = evaluate_hosts(partial);
    assert_eq!(status, CheckStatus::Fail);
    assert!(detail.contains("缺少 2 条"));
}

#[test]
fn optional_state_files_cover_extra5_and_extra7_state_files() {
    for name in [
        "fake_automations.json",
        "fake_pins.json",
        "fake_record.json",
        "fake_skill_state.json",
        "fake_browser_settings.json",
        "fake_automation_runs.json",
    ] {
        assert!(
            OPTIONAL_STATE_FILES.contains(&name),
            "缺状态文件校验：{name}"
        );
    }
    assert_eq!(OPTIONAL_STATE_FILES.len(), 11);
}

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-ctl-doctor-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config_with_services(dir: &Path, services: &str) -> CodexsConfig {
    use codexs_core::config::{
        ClientConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig, TlsConfig,
        UnmodeledConfig, UnmodeledMode,
    };
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let services_path = data_dir.join("fake_services.json");
    std::fs::write(&services_path, services).unwrap();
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
            dir: data_dir.clone(),
            account: data_dir.join("fake_account.json"),
            user_settings: data_dir.join("fake_user_settings.json"),
            services: services_path,
            statsig_snapshot: data_dir.join("ab_initialize.json"),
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

fn unused_local_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn upstreams_pass_when_reachable_and_skip_unconfigured() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let dir = TempDir::new("upstream-ok");
    let services =
        format!(r#"{{"magpie":{{"base_url":"http://{addr}"}},"prediction":{{"base_url":""}}}}"#);
    let cfg = config_with_services(dir.path(), &services);
    let item = check_upstreams(&cfg);
    assert_eq!(item.status, CheckStatus::Pass, "detail={}", item.detail);
    assert!(item.detail.contains(&format!("magpie http://{addr} 可达")));
    assert!(item.detail.contains("prediction：未配置"));
    drop(listener);
}

#[test]
fn upstreams_warn_when_unreachable_with_address_and_consequence() {
    let port = unused_local_port();
    let dir = TempDir::new("upstream-down");
    let url = format!("http://127.0.0.1:{port}");
    let services =
        format!(r#"{{"magpie":{{"base_url":"{url}"}},"prediction":{{"base_url":"{url}"}}}}"#);
    let cfg = config_with_services(dir.path(), &services);
    let item = check_upstreams(&cfg);
    assert_eq!(item.status, CheckStatus::Warn, "detail={}", item.detail);
    assert!(item.detail.contains(&format!("magpie {url} 不可达")));
    assert!(item.detail.contains("模型列表/预测转发会 500/502"));
    assert!(item.detail.contains(&format!("prediction {url} 不可达")));
    assert!(item.detail.contains("输入框预测转发会 502"));
    assert!(item.detail.contains("fake_services.json"));
}

#[test]
fn upstreams_warn_on_parse_failure_with_raw_text() {
    let dir = TempDir::new("upstream-bad");
    let services =
        r#"{"magpie":{"base_url":"ftp://127.0.0.1:3425"},"prediction":{"base_url":"http://[::1"}}"#;
    let cfg = config_with_services(dir.path(), services);
    let item = check_upstreams(&cfg);
    assert_eq!(item.status, CheckStatus::Warn, "detail={}", item.detail);
    assert!(item.detail.contains("ftp://127.0.0.1:3425"));
    assert!(item.detail.contains("http://[::1"));
    assert!(item.detail.contains("无法解析"));
}

#[test]
fn upstreams_skip_all_when_services_blocks_missing() {
    let dir = TempDir::new("upstream-none");
    let cfg = config_with_services(dir.path(), r#"{}"#);
    let item = check_upstreams(&cfg);
    assert_eq!(item.status, CheckStatus::Pass, "detail={}", item.detail);
    assert!(item.detail.contains("magpie：未配置"));
    assert!(item.detail.contains("prediction：未配置"));
}

#[test]
fn parse_host_port_defaults_ports_and_rejects_invalid() {
    assert_eq!(
        parse_host_port("http://127.0.0.1"),
        Ok(("127.0.0.1".to_string(), 80))
    );
    assert_eq!(
        parse_host_port("https://example.test/v1"),
        Ok(("example.test".to_string(), 443))
    );
    assert_eq!(
        parse_host_port("http://localhost:3425/path?x=1"),
        Ok(("localhost".to_string(), 3425))
    );
    assert_eq!(
        parse_host_port("http://[::1]:8080/x"),
        Ok(("::1".to_string(), 8080))
    );
    assert_eq!(
        parse_host_port("http://user:pass@127.0.0.1:9"),
        Ok(("127.0.0.1".to_string(), 9))
    );
    for bad in [
        "ftp://127.0.0.1:3425",
        "127.0.0.1:3425",
        "http://",
        "http://:80",
        "http://127.0.0.1:0",
        "http://127.0.0.1:abc",
        "http://[::1",
    ] {
        assert!(parse_host_port(bad).is_err(), "应拒绝：{bad:?}");
    }
}

#[test]
fn redact_url_strips_userinfo_and_keeps_rest() {
    assert_eq!(
        redact_url("http://user:pass@127.0.0.1:3425"),
        "http://127.0.0.1:3425"
    );
    assert_eq!(
        redact_url("https://u:p@example.test/v1?x=1"),
        "https://example.test/v1?x=1"
    );
    assert_eq!(
        redact_url("http://127.0.0.1:3425/v1"),
        "http://127.0.0.1:3425/v1"
    );
    assert_eq!(redact_url("http://[::1]:3425"), "http://[::1]:3425");
    assert_eq!(redact_url("  http://a@b@host:1  "), "http://host:1");
}

#[test]
fn upstreams_redact_userinfo_in_output() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let dir = TempDir::new("upstream-redact");
    let services = format!(
        r#"{{"magpie":{{"base_url":"http://user:secret@127.0.0.1:{port}"}},"prediction":{{"base_url":"http://user:secret@127.0.0.1:{port}"}}}}"#
    );
    let cfg = config_with_services(dir.path(), &services);
    let item = check_upstreams(&cfg);
    assert_eq!(item.status, CheckStatus::Pass, "detail={}", item.detail);
    assert!(
        item.detail
            .contains(&format!("magpie http://127.0.0.1:{port} 可达")),
        "{}",
        item.detail
    );
    assert!(!item.detail.contains("user:secret"), "{}", item.detail);
    drop(listener);
}

#[test]
fn probe_tcp_localhost_tries_all_addresses() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let addrs: Vec<_> = ("localhost", port)
        .to_socket_addrs()
        .map(|it| it.collect())
        .unwrap_or_default();
    if !addrs.iter().any(|a| a.is_ipv4()) {
        return; // 本机 localhost 不解析到 IPv4，无法构造该场景
    }
    assert!(
        probe_tcp("localhost", port, Duration::from_millis(800)),
        "localhost 应能连到 127.0.0.1 监听（addrs={addrs:?}）"
    );
    drop(listener);
}
