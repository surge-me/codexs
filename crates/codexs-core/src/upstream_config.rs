//! 官方透传上游配置（`config/codexs.toml` 的 `[upstream]` 段）。
//!
//! 口径见 `docs/specs/dual-mode-routing.md` §5.1：`proxy_url` 为空表示未配置（official 请求返回 503）；
//! P1 仅支持 `http://[user:pass@]host:port` 代理（HTTP CONNECT）。本模块只承载配置与默认值，不做连接。
//! 缺键或缺少整个 `[upstream]` 段时按 [`Default`] 补齐；未知键由 `deny_unknown_fields` 拒绝。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// 连接代理与 CONNECT 等待上限（毫秒）默认值。
pub const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 10_000;
/// 隧道内 TLS 握手超时（毫秒）默认值。
pub const DEFAULT_TLS_TIMEOUT_MS: u64 = 10_000;
/// 发出请求到收到上游响应头超时（毫秒）默认值。
pub const DEFAULT_RESPONSE_HEADER_TIMEOUT_MS: u64 = 60_000;
/// 流式响应两次数据之间的空闲上限（毫秒）默认值。
pub const DEFAULT_STREAM_IDLE_TIMEOUT_MS: u64 = 300_000;
/// 官方透传请求体上限（字节）默认值：32 MiB。
pub const DEFAULT_MAX_REQUEST_BODY_BYTES: u64 = 33_554_432;

/// `[upstream]` 配置段；`Default` 与规格 §5.1 默认值一致。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpstreamConfig {
    /// 用户配置代理；P1 仅支持 `http://[user:pass@]host:port`（HTTP CONNECT）；空 = 未配置。
    pub proxy_url: String,
    /// 连接代理与 CONNECT 等待上限（毫秒）。
    pub connect_timeout_ms: u64,
    /// 隧道内 TLS 握手超时（毫秒）。
    pub tls_timeout_ms: u64,
    /// 发出请求到收到上游响应头超时（毫秒）。
    pub response_header_timeout_ms: u64,
    /// 流式响应两次数据之间的空闲上限（毫秒）。
    pub stream_idle_timeout_ms: u64,
    /// 官方透传请求体上限（字节）；超出返回 413。
    pub max_request_body_bytes: u64,
    /// 用系统 CA 存储校验上游证书；不提供关闭校验的键。
    pub use_system_ca: bool,
    /// 可选额外 PEM 根证书路径（相对配置文件目录解析）；空 = 仅系统 CA。
    pub ca_bundle: PathBuf,
    /// DoH 实验开关（P2，默认关）。
    pub doh_enabled: bool,
    /// DoH 端点（`doh_enabled = true` 时使用）。
    pub doh_url: String,
    /// 空 = 不代刷新（401 原样透传）；非空 = 401 单飞刷新。
    pub oauth_client_id: String,
}

impl Default for UpstreamConfig {
    fn default() -> Self {
        Self {
            proxy_url: String::new(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            tls_timeout_ms: DEFAULT_TLS_TIMEOUT_MS,
            response_header_timeout_ms: DEFAULT_RESPONSE_HEADER_TIMEOUT_MS,
            stream_idle_timeout_ms: DEFAULT_STREAM_IDLE_TIMEOUT_MS,
            max_request_body_bytes: DEFAULT_MAX_REQUEST_BODY_BYTES,
            use_system_ca: true,
            ca_bundle: PathBuf::new(),
            doh_enabled: false,
            doh_url: String::new(),
            oauth_client_id: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CodexsConfig;
    use std::fs;
    use std::path::Path;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let pid = std::process::id();
            let dir =
                std::env::temp_dir().join(format!("codexs-core-upstream-{tag}-{pid}-{nanos}"));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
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

    /// 不含 `[upstream]` 与 `official_codex_home` 的旧配置（除本卡新增键外与 VALID_TOML 同形）。
    const LEGACY_TOML: &str = r#"
[server]
chatgpt_listen = "127.0.0.2:443"
ab_listen = "127.0.0.1:443"
admin_listen = "127.0.0.1:8787"

[server.tls]
ca_cert = "certs/ca.crt"
ca_key = "certs/ca.key"
chatgpt_cert = "certs/backend.crt"
chatgpt_key = "certs/backend.key"
ab_cert = "certs/server.crt"
ab_key = "certs/server.key"
chatgpt_san = ["chatgpt.com"]
ab_san = ["ab.chatgpt.com"]
validity_days = 3650

[data]
dir = "data"
account = "fake_account.json"
user_settings = "fake_user_settings.json"
services = "fake_services.json"
statsig_snapshot = "ab_initialize.json"

[routes]
manifest = "config/routes.toml"
responses_dir = "config/responses"

[plans]
catalog = "config/plans.toml"

[unmodeled]
mode = "error"
status = 404

[log]
file = "logs/server.jsonl"
level = "info"

[client]
codex_home = "codex-home"
hosts_file = "etc/hosts"
"#;

    fn load(dir: &TempDir, text: &str) -> Result<CodexsConfig, crate::error::CodexsError> {
        let path = dir.path().join("codexs.toml");
        fs::write(&path, text).unwrap();
        CodexsConfig::load(&path)
    }

    #[test]
    fn defaults_match_spec() {
        let cfg = UpstreamConfig::default();
        assert_eq!(cfg.proxy_url, "");
        assert_eq!(cfg.connect_timeout_ms, 10_000);
        assert_eq!(cfg.tls_timeout_ms, 10_000);
        assert_eq!(cfg.response_header_timeout_ms, 60_000);
        assert_eq!(cfg.stream_idle_timeout_ms, 300_000);
        assert_eq!(cfg.max_request_body_bytes, 33_554_432);
        assert!(cfg.use_system_ca);
        assert_eq!(cfg.ca_bundle, PathBuf::new());
        assert!(!cfg.doh_enabled);
        assert_eq!(cfg.doh_url, "");
        assert_eq!(cfg.oauth_client_id, "");
    }

    #[test]
    fn legacy_config_without_upstream_and_official_home_loads() {
        let dir = TempDir::new("legacy");
        let cfg = load(&dir, LEGACY_TOML).expect("缺 [upstream] 的旧配置应可加载");
        assert_eq!(cfg.upstream, UpstreamConfig::default());
        assert!(cfg.client.official_codex_home.as_os_str().is_empty());
        assert_eq!(
            cfg.official_codex_home(),
            dir.path().join("codex-home-official")
        );
    }

    #[test]
    fn partial_upstream_section_uses_defaults_for_missing_keys() {
        let dir = TempDir::new("partial");
        let text = format!(
            "{LEGACY_TOML}\n[upstream]\nproxy_url = \"http://127.0.0.1:7890\"\nconnect_timeout_ms = 1500\n"
        );
        let cfg = load(&dir, &text).expect("部分 [upstream] 应可加载");
        assert_eq!(cfg.upstream.proxy_url, "http://127.0.0.1:7890");
        assert_eq!(cfg.upstream.connect_timeout_ms, 1500);
        assert_eq!(cfg.upstream.tls_timeout_ms, 10_000);
        assert_eq!(cfg.upstream.max_request_body_bytes, 33_554_432);
        assert!(cfg.upstream.use_system_ca);
        assert!(!cfg.upstream.doh_enabled);
    }

    #[test]
    fn upstream_unknown_key_is_rejected() {
        let dir = TempDir::new("unknown");
        let text = format!("{LEGACY_TOML}\n[upstream]\nbogus_key = 1\n");
        let err = load(&dir, &text).expect_err("未知键应被拒绝");
        let msg = err.to_string();
        assert!(matches!(err, crate::error::CodexsError::Toml { .. }));
        assert!(msg.contains("bogus_key"), "unexpected message: {msg}");
    }

    #[test]
    fn upstream_wrong_type_is_rejected() {
        let dir = TempDir::new("wrong-type");
        let text = format!("{LEGACY_TOML}\n[upstream]\nconnect_timeout_ms = \"fast\"\n");
        let err = load(&dir, &text).expect_err("类型错误应被拒绝");
        assert!(matches!(err, crate::error::CodexsError::Toml { .. }));
    }

    #[test]
    fn official_codex_home_override_and_empty_derivation() {
        let dir = TempDir::new("official-home");
        let explicit = format!("{LEGACY_TOML}official_codex_home = \"custom-official\"\n");
        let cfg = load(&dir, &explicit).expect("显式 official_codex_home 应可加载");
        assert_eq!(
            cfg.client.official_codex_home,
            dir.path().join("custom-official")
        );
        assert_eq!(
            cfg.official_codex_home(),
            dir.path().join("custom-official")
        );

        let empty = format!("{LEGACY_TOML}official_codex_home = \"\"\n");
        let cfg = load(&dir, &empty).expect("空 official_codex_home 应可加载");
        assert!(cfg.client.official_codex_home.as_os_str().is_empty());
        assert_eq!(
            cfg.official_codex_home(),
            dir.path().join("codex-home-official")
        );
    }

    #[test]
    fn ca_bundle_relative_path_is_resolved() {
        let dir = TempDir::new("ca-bundle");
        let text = format!("{LEGACY_TOML}\n[upstream]\nca_bundle = \"certs/extra.pem\"\n");
        let cfg = load(&dir, &text).expect("ca_bundle 应可加载");
        assert_eq!(
            cfg.upstream.ca_bundle,
            dir.path().join("certs").join("extra.pem")
        );
    }
}
