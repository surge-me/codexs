//! 运行配置（`config/codexs.toml`）。
//!
//! 相对路径一律相对「配置文件所在目录」解析；`~` 与 `{system_root}` 由 [`crate::paths`] 展开。
//! `data.account` 等数据文件若写相对路径，则相对 `data.dir` 解析。

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CodexsError, Result};
use crate::paths;
use crate::upstream_config::UpstreamConfig;

/// `%APPDATA%\Codexs` 目录（取自环境变量，不写死用户名）；环境变量缺失或为空返回 `None`。
pub fn appdata_codexs_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(|value| PathBuf::from(value).join("Codexs"))
}

/// 配置指针文件 `%APPDATA%\Codexs\config-path.txt`：UI 首次选择配置后写入，discover 读取。
pub fn config_pointer_path() -> Option<PathBuf> {
    appdata_codexs_dir().map(|dir| dir.join("config-path.txt"))
}

/// `discover` 的候选来源；可从进程环境构造，也可在测试中注入，避免并行测试改 env 串扰。
#[derive(Debug, Default)]
struct DiscoveryEnv {
    config_env: Option<PathBuf>,
    cwd: Option<PathBuf>,
    exe: Option<PathBuf>,
    appdata: Option<PathBuf>,
    localappdata: Option<PathBuf>,
}

impl DiscoveryEnv {
    fn from_process() -> Self {
        let non_empty = |key: &str| {
            std::env::var_os(key)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            config_env: non_empty("CODEXS_CONFIG"),
            cwd: std::env::current_dir().ok(),
            exe: std::env::current_exe().ok(),
            appdata: non_empty("APPDATA"),
            localappdata: non_empty("LOCALAPPDATA"),
        }
    }
}

/// 读取指针文件的首个非空行（单行路径）。
fn pointer_target(pointer: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(pointer).ok()?;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(PathBuf::from(line))
}

/// 按优先级拼出候选路径：旧候选在前，新增的 APPDATA / LOCALAPPDATA / 指针 / exe 同级在后。
fn candidate_paths(env: &DiscoveryEnv) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |path: PathBuf| {
        if !out.contains(&path) {
            out.push(path);
        }
    };
    if let Some(path) = &env.config_env {
        push(path.clone());
    }
    if let Some(cwd) = &env.cwd {
        push(cwd.join("config").join("codexs.toml"));
    }
    if let Some(exe) = &env.exe {
        if let Some(dir) = exe.parent() {
            push(dir.join("config").join("codexs.toml"));
            if let Some(parent) = dir.parent() {
                push(parent.join("config").join("codexs.toml"));
            }
        }
    }
    if let Some(appdata) = &env.appdata {
        push(appdata.join("Codexs").join("config").join("codexs.toml"));
    }
    if let Some(local) = &env.localappdata {
        push(local.join("Codexs").join("config").join("codexs.toml"));
    }
    if let Some(appdata) = &env.appdata {
        if let Some(target) = pointer_target(&appdata.join("Codexs").join("config-path.txt")) {
            push(target);
        }
    }
    if let Some(exe) = &env.exe {
        if let Some(dir) = exe.parent() {
            push(dir.join("codexs.toml"));
        }
    }
    out
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CodexsConfig {
    pub server: ServerConfig,
    pub data: DataConfig,
    pub routes: RoutesConfig,
    pub plans: PlansConfig,
    pub unmodeled: UnmodeledConfig,
    pub log: LogConfig,
    pub client: ClientConfig,
    /// 官方透传上游配置；旧配置缺 `[upstream]` 段时取默认值。
    #[serde(default)]
    pub upstream: UpstreamConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// chatgpt.com / auth.openai.com 监听地址（如 `127.0.0.2:443`）。
    pub chatgpt_listen: String,
    /// ab.chatgpt.com 监听地址（如 `127.0.0.1:443`）。
    pub ab_listen: String,
    /// 管理 API 监听地址（仅回环，如 `127.0.0.1:8787`）。
    pub admin_listen: String,
    pub tls: TlsConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TlsConfig {
    pub ca_cert: PathBuf,
    pub ca_key: PathBuf,
    pub chatgpt_cert: PathBuf,
    pub chatgpt_key: PathBuf,
    pub ab_cert: PathBuf,
    pub ab_key: PathBuf,
    /// chatgpt 叶子证书的 SAN 列表。
    pub chatgpt_san: Vec<String>,
    /// ab 叶子证书的 SAN 列表。
    pub ab_san: Vec<String>,
    /// 自动生成叶子证书时的有效期（天）。
    pub validity_days: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DataConfig {
    pub dir: PathBuf,
    pub account: PathBuf,
    pub user_settings: PathBuf,
    pub services: PathBuf,
    pub statsig_snapshot: PathBuf,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoutesConfig {
    pub manifest: PathBuf,
    pub responses_dir: PathBuf,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlansConfig {
    pub catalog: PathBuf,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UnmodeledMode {
    /// 404 + 显式错误体（默认；让未建模请求立刻可见）。
    Error,
    /// 200 `{}`（仅兼容旧行为；仍记日志并计数）。
    Empty,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnmodeledConfig {
    pub mode: UnmodeledMode,
    /// `mode = "error"` 时的 HTTP 状态码。
    pub status: u16,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LogConfig {
    pub file: PathBuf,
    pub level: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClientConfig {
    /// Codex 主目录（`~/.codex`）。
    pub codex_home: PathBuf,
    /// 系统 hosts 文件（`{system_root}/System32/drivers/etc/hosts`）。
    pub hosts_file: PathBuf,
    /// Codex 可执行文件（支持 `{program_files}` 与路径段内 `*` 通配）；旧配置缺省为空。
    #[serde(default)]
    pub codex_exe: PathBuf,
    /// 官方 profile 的 Codex 主目录；空串或缺省 = 派生 `<codex_home>-official`。
    #[serde(default)]
    pub official_codex_home: PathBuf,
}

impl CodexsConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let mut cfg: CodexsConfig = toml::from_str(&text).map_err(|source| CodexsError::Toml {
            path: path.to_path_buf(),
            source,
        })?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        cfg.resolve_paths(base)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// 查找配置：显式参数 → 环境变量 `CODEXS_CONFIG` → 当前目录 `config/codexs.toml`
    /// → 可执行文件目录/上级目录 `config/codexs.toml` → `%APPDATA%\Codexs\config\codexs.toml`
    /// → `%LOCALAPPDATA%\Codexs\config\codexs.toml` → `%APPDATA%\Codexs\config-path.txt` 指向的路径
    /// → 可执行文件同目录 `codexs.toml`。
    pub fn discover(explicit: Option<&Path>) -> Result<(PathBuf, Self)> {
        Self::discover_in(&DiscoveryEnv::from_process(), explicit)
    }

    fn discover_in(env: &DiscoveryEnv, explicit: Option<&Path>) -> Result<(PathBuf, Self)> {
        // 显式指定的路径不做回退：不存在就直接报错（防止 --config 写错时静默改用别的配置）。
        if let Some(p) = explicit {
            if !p.is_file() {
                return Err(CodexsError::Config(format!(
                    "找不到配置文件：显式指定的路径不存在：{}（不回退到其它候选）",
                    p.display()
                )));
            }
            let cfg = CodexsConfig::load(p)?;
            return Ok((p.to_path_buf(), cfg));
        }
        let mut tried: Vec<PathBuf> = Vec::new();
        for c in candidate_paths(env) {
            if c.is_file() {
                let cfg = CodexsConfig::load(&c)?;
                return Ok((c, cfg));
            }
            tried.push(c);
        }
        let list = tried
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("；");
        Err(CodexsError::Config(format!(
            "找不到配置文件，已尝试：{list}"
        )))
    }

    fn resolve_paths(&mut self, base: &Path) -> Result<()> {
        // 所有路径字段都经 paths::resolve_str：展开 `~` 与 `{system_root}` 后再按 base 解析相对路径。
        fn r(base: &Path, p: &Path) -> Result<PathBuf> {
            paths::resolve_str(base, &p.to_string_lossy())
        }
        let tls = &mut self.server.tls;
        tls.ca_cert = r(base, &tls.ca_cert)?;
        tls.ca_key = r(base, &tls.ca_key)?;
        tls.chatgpt_cert = r(base, &tls.chatgpt_cert)?;
        tls.chatgpt_key = r(base, &tls.chatgpt_key)?;
        tls.ab_cert = r(base, &tls.ab_cert)?;
        tls.ab_key = r(base, &tls.ab_key)?;

        let data_dir = r(base, &self.data.dir)?;
        self.data.dir = data_dir.clone();
        self.data.account = r(&data_dir, &self.data.account)?;
        self.data.user_settings = r(&data_dir, &self.data.user_settings)?;
        self.data.services = r(&data_dir, &self.data.services)?;
        self.data.statsig_snapshot = r(&data_dir, &self.data.statsig_snapshot)?;
        self.routes.manifest = r(base, &self.routes.manifest)?;
        self.routes.responses_dir = r(base, &self.routes.responses_dir)?;
        self.plans.catalog = r(base, &self.plans.catalog)?;
        self.log.file = r(base, &self.log.file)?;
        self.client.codex_home = r(base, &self.client.codex_home)?;
        self.client.hosts_file = r(base, &self.client.hosts_file)?;
        if !self.client.codex_exe.as_os_str().is_empty() {
            self.client.codex_exe = r(base, &self.client.codex_exe)?;
        }
        if !self.client.official_codex_home.as_os_str().is_empty() {
            self.client.official_codex_home = r(base, &self.client.official_codex_home)?;
        }
        if !self.upstream.ca_bundle.as_os_str().is_empty() {
            self.upstream.ca_bundle = r(base, &self.upstream.ca_bundle)?;
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        for (name, addr) in [
            ("server.chatgpt_listen", &self.server.chatgpt_listen),
            ("server.ab_listen", &self.server.ab_listen),
            ("server.admin_listen", &self.server.admin_listen),
        ] {
            addr.parse::<SocketAddr>().map_err(|e| {
                CodexsError::Config(format!("{name} 不是合法 SocketAddr：{addr:?}（{e}）"))
            })?;
        }
        if !(100..=599).contains(&self.unmodeled.status) {
            return Err(CodexsError::Config(format!(
                "unmodeled.status 超出范围：{}",
                self.unmodeled.status
            )));
        }
        match self.log.level.as_str() {
            "trace" | "debug" | "info" | "warn" | "error" => {}
            other => {
                return Err(CodexsError::Config(format!(
                    "log.level 非法：{other:?}（可选 trace/debug/info/warn/error）"
                )));
            }
        }
        if self.server.tls.chatgpt_san.is_empty() || self.server.tls.ab_san.is_empty() {
            return Err(CodexsError::Config("tls 的 SAN 列表不能为空".into()));
        }
        Ok(())
    }

    pub fn chatgpt_addr(&self) -> Result<SocketAddr> {
        self.server
            .chatgpt_listen
            .parse()
            .map_err(|e| CodexsError::Config(format!("chatgpt_listen 非法：{e}")))
    }

    pub fn ab_addr(&self) -> Result<SocketAddr> {
        self.server
            .ab_listen
            .parse()
            .map_err(|e| CodexsError::Config(format!("ab_listen 非法：{e}")))
    }

    pub fn admin_addr(&self) -> Result<SocketAddr> {
        self.server
            .admin_listen
            .parse()
            .map_err(|e| CodexsError::Config(format!("admin_listen 非法：{e}")))
    }

    /// 官方 profile 的 `CODEX_HOME`：`[client].official_codex_home` 非空用配置值，否则派生 `<codex_home>-official`。
    pub fn official_codex_home(&self) -> PathBuf {
        if self.client.official_codex_home.as_os_str().is_empty() {
            let mut derived = self.client.codex_home.as_os_str().to_os_string();
            derived.push("-official");
            PathBuf::from(derived)
        } else {
            self.client.official_codex_home.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("codexs-core-config-{tag}-{pid}-{nanos}"));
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

    const VALID_TOML: &str = r#"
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
chatgpt_san = ["chatgpt.com", "*.chatgpt.com"]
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

    fn write_config(dir: &TempDir, text: &str) -> PathBuf {
        let path = dir.path().join("codexs.toml");
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn load_resolves_relative_paths() {
        let dir = TempDir::new("resolve");
        let path = write_config(&dir, VALID_TOML);
        let cfg = CodexsConfig::load(&path).unwrap();
        let base = dir.path();
        assert_eq!(cfg.server.tls.ca_cert, base.join("certs").join("ca.crt"));
        assert_eq!(cfg.server.tls.ca_key, base.join("certs").join("ca.key"));
        assert_eq!(
            cfg.server.tls.chatgpt_cert,
            base.join("certs").join("backend.crt")
        );
        assert_eq!(
            cfg.server.tls.chatgpt_key,
            base.join("certs").join("backend.key")
        );
        assert_eq!(
            cfg.server.tls.ab_cert,
            base.join("certs").join("server.crt")
        );
        assert_eq!(cfg.server.tls.ab_key, base.join("certs").join("server.key"));
        assert_eq!(cfg.data.dir, base.join("data"));
        assert_eq!(
            cfg.data.account,
            base.join("data").join("fake_account.json")
        );
        assert_eq!(
            cfg.data.user_settings,
            base.join("data").join("fake_user_settings.json")
        );
        assert_eq!(
            cfg.data.services,
            base.join("data").join("fake_services.json")
        );
        assert_eq!(
            cfg.data.statsig_snapshot,
            base.join("data").join("ab_initialize.json")
        );
        assert_eq!(cfg.routes.manifest, base.join("config").join("routes.toml"));
        assert_eq!(
            cfg.routes.responses_dir,
            base.join("config").join("responses")
        );
        assert_eq!(cfg.plans.catalog, base.join("config").join("plans.toml"));
        assert_eq!(cfg.log.file, base.join("logs").join("server.jsonl"));
        assert_eq!(cfg.client.codex_home, base.join("codex-home"));
        assert_eq!(cfg.client.hosts_file, base.join("etc").join("hosts"));
        assert!(cfg.client.codex_exe.as_os_str().is_empty());
        assert_eq!(cfg.server.tls.chatgpt_san.len(), 2);
        assert_eq!(cfg.server.tls.ab_san, vec!["ab.chatgpt.com".to_string()]);
        assert_eq!(cfg.server.tls.validity_days, 3650);
        assert_eq!(cfg.unmodeled.mode, UnmodeledMode::Error);
        assert_eq!(cfg.unmodeled.status, 404);
        assert_eq!(cfg.log.level, "info");
        assert_eq!(cfg.chatgpt_addr().unwrap().to_string(), "127.0.0.2:443");
        assert_eq!(cfg.ab_addr().unwrap().to_string(), "127.0.0.1:443");
        assert_eq!(cfg.admin_addr().unwrap().to_string(), "127.0.0.1:8787");
    }

    #[test]
    fn load_keeps_absolute_paths() {
        let dir = TempDir::new("absolute");
        let abs = dir.path().join("abs").join("server.jsonl");
        let abs_toml = abs.display().to_string().replace('\\', "/");
        let text = VALID_TOML.replace("logs/server.jsonl", &abs_toml);
        let path = write_config(&dir, &text);
        let cfg = CodexsConfig::load(&path).unwrap();
        assert_eq!(cfg.log.file, abs);
    }

    #[test]
    fn load_rejects_unknown_key() {
        let dir = TempDir::new("unknown-nested");
        let nested = VALID_TOML.replace("level = \"info\"", "level = \"info\"\nbogus_key = 1");
        let path = write_config(&dir, &nested);
        let err = CodexsConfig::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Toml { .. }),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("bogus_key"), "unexpected message: {msg}");

        let dir = TempDir::new("unknown-top");
        let top = format!("{VALID_TOML}\n[extra]\nfoo = 1\n");
        let path = write_config(&dir, &top);
        let err = CodexsConfig::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Toml { .. }),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("extra"), "unexpected message: {msg}");
    }

    #[test]
    fn load_rejects_invalid_listen() {
        let dir = TempDir::new("listen");
        for (field, original) in [
            ("chatgpt_listen", "chatgpt_listen = \"127.0.0.2:443\""),
            ("ab_listen", "ab_listen = \"127.0.0.1:443\""),
            ("admin_listen", "admin_listen = \"127.0.0.1:8787\""),
        ] {
            let text = VALID_TOML.replace(original, &format!("{field} = \"not-an-address\""));
            let path = write_config(&dir, &text);
            let err = CodexsConfig::load(&path).unwrap_err();
            let msg = err.to_string();
            assert!(
                matches!(err, CodexsError::Config(_)),
                "unexpected error: {msg}"
            );
            assert!(msg.contains(field), "unexpected message: {msg}");
            assert!(msg.contains("SocketAddr"), "unexpected message: {msg}");
        }
    }

    #[test]
    fn load_validates_unmodeled_status_range() {
        let dir = TempDir::new("status");
        for status in ["99", "600"] {
            let text = VALID_TOML.replace("status = 404", &format!("status = {status}"));
            let path = write_config(&dir, &text);
            let err = CodexsConfig::load(&path).unwrap_err();
            let msg = err.to_string();
            assert!(
                matches!(err, CodexsError::Config(_)),
                "unexpected error: {msg}"
            );
            assert!(
                msg.contains("unmodeled.status"),
                "unexpected message: {msg}"
            );
        }
        for status in ["100", "599"] {
            let text = VALID_TOML.replace("status = 404", &format!("status = {status}"));
            let path = write_config(&dir, &text);
            let cfg = CodexsConfig::load(&path).unwrap();
            assert_eq!(cfg.unmodeled.status, status.parse::<u16>().unwrap());
        }
    }

    #[test]
    fn load_rejects_invalid_log_level_and_empty_san() {
        let dir = TempDir::new("level");
        let text = VALID_TOML.replace("level = \"info\"", "level = \"verbose\"");
        let path = write_config(&dir, &text);
        let err = CodexsConfig::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("log.level"), "unexpected message: {msg}");

        let text = VALID_TOML.replace("ab_san = [\"ab.chatgpt.com\"]", "ab_san = []");
        let path = write_config(&dir, &text);
        let err = CodexsConfig::load(&path).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("SAN"), "unexpected message: {msg}");
    }

    #[test]
    fn discover_returns_explicit_existing_config() {
        let dir = TempDir::new("discover-hit");
        let path = write_config(&dir, VALID_TOML);
        let (found, cfg) = CodexsConfig::discover(Some(&path)).unwrap();
        assert_eq!(found, path);
        assert_eq!(cfg.data.dir, dir.path().join("data"));
    }

    #[test]
    fn discover_missing_lists_tried_paths() {
        let dir = TempDir::new("discover-miss");
        let missing = dir.path().join("missing").join("codexs.toml");
        let err = CodexsConfig::discover(Some(&missing)).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("找不到配置文件"), "unexpected message: {msg}");
        assert!(msg.contains("显式指定"), "unexpected message: {msg}");
        assert!(msg.contains("不回退"), "unexpected message: {msg}");
        assert!(
            msg.contains(&missing.display().to_string()),
            "missing explicit candidate in: {msg}"
        );
        assert!(msg.contains("codexs.toml"), "unexpected message: {msg}");
    }

    #[test]
    fn tilde_and_system_root_expand() {
        let dir = TempDir::new("expand");
        let text = VALID_TOML
            .replace("codex_home = \"codex-home\"", "codex_home = \"~/.codex\"")
            .replace(
                "hosts_file = \"etc/hosts\"",
                "hosts_file = \"{system_root}/System32/drivers/etc/hosts\"",
            );
        let path = write_config(&dir, &text);
        let cfg = CodexsConfig::load(&path).unwrap();
        let home = paths::home_dir().expect("home dir");
        assert_eq!(cfg.client.codex_home, home.join(".codex"));
        let sysroot = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("windir"))
            .expect("system root");
        let expect = PathBuf::from(sysroot)
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts");
        assert_eq!(cfg.client.hosts_file, expect);
    }

    fn injected_env(root: &Path) -> DiscoveryEnv {
        DiscoveryEnv {
            config_env: None,
            cwd: Some(root.join("cwd")),
            exe: Some(root.join("exe").join("codexs-ui.exe")),
            appdata: Some(root.join("appdata")),
            localappdata: Some(root.join("local")),
        }
    }

    fn write_at(path: &Path, text: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn discover_candidates_append_appdata_local_pointer_and_exe_sibling() {
        let dir = TempDir::new("discover-order");
        let env = injected_env(dir.path());
        let target = dir.path().join("picked").join("codexs.toml");
        write_at(
            &dir.path()
                .join("appdata")
                .join("Codexs")
                .join("config-path.txt"),
            &format!("{}\n", target.display()),
        );
        let candidates = candidate_paths(&env);
        let expected = vec![
            dir.path().join("cwd").join("config").join("codexs.toml"),
            dir.path().join("exe").join("config").join("codexs.toml"),
            dir.path().join("config").join("codexs.toml"),
            dir.path()
                .join("appdata")
                .join("Codexs")
                .join("config")
                .join("codexs.toml"),
            dir.path()
                .join("local")
                .join("Codexs")
                .join("config")
                .join("codexs.toml"),
            target.clone(),
            dir.path().join("exe").join("codexs.toml"),
        ];
        assert_eq!(candidates, expected);
    }

    #[test]
    fn discover_in_prefers_existing_candidates_in_documented_order() {
        let dir = TempDir::new("discover-precedence");
        let env = injected_env(dir.path());
        let local = write_at(
            &dir.path()
                .join("local")
                .join("Codexs")
                .join("config")
                .join("codexs.toml"),
            VALID_TOML,
        );
        let (found, _) = CodexsConfig::discover_in(&env, None).unwrap();
        assert_eq!(found, local);

        let appdata = write_at(
            &dir.path()
                .join("appdata")
                .join("Codexs")
                .join("config")
                .join("codexs.toml"),
            VALID_TOML,
        );
        let (found, _) = CodexsConfig::discover_in(&env, None).unwrap();
        assert_eq!(found, appdata);

        let env_cfg = write_at(&dir.path().join("env").join("codexs.toml"), VALID_TOML);
        let mut with_env = injected_env(dir.path());
        with_env.config_env = Some(env_cfg.clone());
        let (found, _) = CodexsConfig::discover_in(&with_env, None).unwrap();
        assert_eq!(found, env_cfg);
    }

    #[test]
    fn discover_in_uses_pointer_when_no_config_candidate_exists() {
        let dir = TempDir::new("discover-pointer");
        let env = injected_env(dir.path());
        let target = write_at(
            &dir.path().join("elsewhere").join("codexs.toml"),
            VALID_TOML,
        );
        let pointer = dir
            .path()
            .join("appdata")
            .join("Codexs")
            .join("config-path.txt");
        write_at(&pointer, &format!("  {}\r\n\n", target.display()));
        let (found, cfg) = CodexsConfig::discover_in(&env, None).unwrap();
        assert_eq!(found, target);
        assert_eq!(cfg.data.dir, dir.path().join("elsewhere").join("data"));
    }

    #[test]
    fn discover_in_falls_back_to_exe_sibling_config() {
        let dir = TempDir::new("discover-exe-sibling");
        let env = injected_env(dir.path());
        let sibling = write_at(&dir.path().join("exe").join("codexs.toml"), VALID_TOML);
        let (found, _) = CodexsConfig::discover_in(&env, None).unwrap();
        assert_eq!(found, sibling);
    }

    #[test]
    fn discover_in_skips_missing_pointer_target_and_lists_it_in_error() {
        let dir = TempDir::new("discover-pointer-missing");
        let env = injected_env(dir.path());
        let missing = dir.path().join("gone").join("codexs.toml");
        write_at(
            &dir.path()
                .join("appdata")
                .join("Codexs")
                .join("config-path.txt"),
            &missing.display().to_string(),
        );
        let err = CodexsConfig::discover_in(&env, None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("找不到配置文件"), "unexpected message: {msg}");
        assert!(
            msg.contains(&missing.display().to_string()),
            "missing pointer target not listed: {msg}"
        );
        assert!(msg.contains("codexs.toml"), "unexpected message: {msg}");
    }
}
