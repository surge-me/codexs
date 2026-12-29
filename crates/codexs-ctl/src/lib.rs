//! codexs-ctl：Codexs 控制台库（CLI 与 codexs-ui 共用）。
//!
//! 子命令与退出码见 `docs/architecture/contracts.md` §7：
//! 0 成功；1 检查/操作失败；2 用法或配置错误。

pub mod admin_client;
pub mod certificates;
pub mod commands;
pub mod doctor;
pub mod enhance;
pub mod experimental;
pub mod files;
pub mod mode_cmd;
pub mod threads;

use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use codexs_core::CodexsError;

#[derive(Debug, Parser)]
#[command(
    name = "codexs",
    version,
    about = "Codexs 控制台：本地假后端生命周期与 Codex 客户端设置",
    propagate_version = true
)]
pub struct Cli {
    /// 配置文件路径（缺省按 CodexsConfig::discover 查找）
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// 显示配置、服务与数据概览
    Status,
    /// 运行环境体检（有 FAIL 时退出码 1）
    Doctor,
    /// 控制 codexs-server 生命周期
    Server {
        #[command(subcommand)]
        cmd: ServerCmd,
    },
    /// 查看服务日志
    Logs(LogsArgs),
    /// 调用 admin API
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
    /// 查看或修改假账号档案
    Account {
        #[command(subcommand)]
        cmd: AccountCmd,
    },
    /// 生成 Codex auth.json
    Auth {
        #[command(subcommand)]
        cmd: AuthCmd,
    },
    /// 查看或切换 Statsig 功能开关
    Feature {
        #[command(subcommand)]
        cmd: FeatureCmd,
    },
    /// 查看或修改 fake_user_settings.json
    Settings {
        #[command(subcommand)]
        cmd: SettingsCmd,
    },
    /// 检查或补齐 hosts 条目
    Hosts {
        #[command(subcommand)]
        cmd: HostsCmd,
    },
    /// 查看、初始化或重签 TLS 证书
    Cert {
        #[command(subcommand)]
        cmd: CertCmd,
    },
    /// 读取或修改 Codex config.toml
    CodexConfig {
        #[command(subcommand)]
        cmd: CodexConfigCmd,
    },
    /// 管理 Codex 线程（迁移旧线程的模型提供方）
    Threads {
        #[command(subcommand)]
        cmd: ThreadsCmd,
    },
    /// 管理个性化增强（写入 codex_home/AGENTS.md 托管块）
    Enhance {
        #[command(subcommand)]
        cmd: EnhanceCmd,
    },
    /// 查看或切换双模式（local / official）
    Mode {
        #[command(subcommand)]
        cmd: ModeCmd,
    },
    /// 管理 Codex 双 profile 目录
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// 显示最后 N 行
    #[arg(short = 'n', value_name = "N", default_value_t = 20)]
    pub n: usize,
    /// 原样输出 JSONL
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum ServerCmd {
    Start,
    Stop,
    Restart,
    Status,
    Reload,
}

#[derive(Debug, Subcommand)]
pub enum AdminCmd {
    Health,
    Routes,
    Requests {
        /// 最近 N 条（缺省由 server 决定，上限 500）
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },
    Unmodeled,
    Stats,
}

#[derive(Debug, Subcommand)]
pub enum AccountCmd {
    Show,
    Set {
        /// 档位（必须存在于 config/plans.toml）
        #[arg(long, value_name = "P")]
        plan: Option<String>,
        #[arg(long, value_name = "E")]
        email: Option<String>,
        #[arg(long, value_name = "N")]
        name: Option<String>,
        #[arg(long = "user-id", value_name = "U")]
        user_id: Option<String>,
        #[arg(long = "account-id", value_name = "A")]
        account_id: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthCmd {
    Write {
        /// Codex 主目录（缺省用配置的 client.codex_home）
        #[arg(long, value_name = "DIR")]
        codex_home: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum FeatureCmd {
    List {
        /// 显示全部 gate（含已关闭）
        #[arg(long)]
        all: bool,
    },
    Search {
        query: String,
        /// 最多返回条数
        #[arg(long, value_name = "N", default_value_t = 50)]
        limit: usize,
    },
    Get {
        key: String,
    },
    Enable {
        key: String,
    },
    Disable {
        key: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum SettingsCmd {
    List,
    Get { key: String },
    Set { key: String, value: String },
    Unset { key: String },
}

#[derive(Debug, Subcommand)]
pub enum HostsCmd {
    Check,
    Ensure,
}

#[derive(Debug, Subcommand)]
pub enum CertCmd {
    /// 显示证书状态
    Show,
    /// 生成缺失的证书
    Ensure,
    /// 初始化本地开发 CA，并签发或重签叶子证书
    Init {
        /// 强制重新生成本地 CA 与叶子证书（先备份旧文件）
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum CodexConfigCmd {
    Get {
        key: String,
        /// 目标 profile（缺省 local）
        #[arg(long, value_enum, default_value = "local")]
        profile: ProfileName,
    },
    Set {
        key: String,
        value: String,
        /// 目标 profile（缺省 local）
        #[arg(long, value_enum, default_value = "local")]
        profile: ProfileName,
    },
    Unset {
        key: String,
        /// 目标 profile（缺省 local）
        #[arg(long, value_enum, default_value = "local")]
        profile: ProfileName,
    },
}

/// 双模式控制（local / official）。
#[derive(Debug, Subcommand)]
pub enum ModeCmd {
    /// 显示当前模式（缺失视为 local）
    Show,
    /// 切换模式（校验 hosts、准备 profile、写 marker；不启停进程）
    Set {
        /// 目标模式
        #[arg(value_enum)]
        mode: ProfileName,
        /// 切换原因（审计用，≤120 字）
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
}

/// Codex 双 profile 管理。
#[derive(Debug, Subcommand)]
pub enum ProfileCmd {
    /// 校验/创建 profile 目录（仅 official；幂等，已存在文件不覆盖）
    Ensure {
        /// profile 名称
        #[arg(value_enum)]
        profile: ProfileName,
    },
}

/// profile 名称（= 模式取值，仅 local / official）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ProfileName {
    Local,
    Official,
}

impl ProfileName {
    pub fn as_mode(self) -> codexs_core::mode::Mode {
        match self {
            Self::Local => codexs_core::mode::Mode::Local,
            Self::Official => codexs_core::mode::Mode::Official,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Official => "official",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum ThreadsCmd {
    /// 迁移旧线程的 model_provider（默认 magpie -> openai），并同步桌面线程目录
    MigrateProvider {
        /// 原提供方
        #[arg(long, default_value = "magpie")]
        from: String,
        /// 目标提供方
        #[arg(long, default_value = "openai")]
        to: String,
        /// 只读预览，不写入、不备份
        #[arg(long)]
        dry_run: bool,
        /// Codex 主目录（缺省用配置的 client.codex_home）
        #[arg(long = "codex-home", value_name = "DIR")]
        codex_home: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum EnhanceCmd {
    /// 查看个性化增强状态
    Status,
    /// 立即同步个性化设置到 AGENTS.md
    Sync,
    /// 启用个性化增强
    On,
    /// 关闭个性化增强
    Off,
    /// 预览将注入的指令正文
    Preview,
    /// 管理上下文压缩续接（写入 AGENTS.md 续接托管块）
    Continuity {
        #[command(subcommand)]
        cmd: ContinuityCmd,
    },
}

#[derive(Debug, Subcommand)]
pub enum ContinuityCmd {
    /// 启用压缩续接
    On,
    /// 关闭压缩续接
    Off,
}

/// CLI 错误：按契约区分退出码（用法/配置错误 2，其余失败 1）。
#[derive(Debug, thiserror::Error)]
pub enum CtlError {
    #[error("用法错误：{0}")]
    Usage(String),
    #[error("配置错误：{0}")]
    Config(String),
    #[error("{0}")]
    Failed(String),
}

impl CtlError {
    pub fn usage(msg: impl Into<String>) -> Self {
        Self::Usage(msg.into())
    }

    pub fn config(msg: impl Into<String>) -> Self {
        Self::Config(msg.into())
    }

    pub fn failed(msg: impl Into<String>) -> Self {
        Self::Failed(msg.into())
    }

    pub fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Failed(format!("I/O 错误 {}：{source}", path.as_ref().display()))
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) | Self::Config(_) => 2,
            Self::Failed(_) => 1,
        }
    }
}

impl From<CodexsError> for CtlError {
    fn from(err: CodexsError) -> Self {
        match err {
            CodexsError::Config(msg) => Self::Config(msg),
            CodexsError::UnknownPlan(plan) => {
                Self::Config(format!("未知档位 {plan:?}：不在档位目录中"))
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

pub type CtlResult<T> = Result<T, CtlError>;

/// server 生命周期控制：start / stop / restart / status / reload。
pub mod server {
    use std::path::{Path, PathBuf};
    use std::process::{Command as ProcessCommand, Stdio};
    use std::time::{Duration, Instant};

    use codexs_core::config::CodexsConfig;
    use codexs_core::error::CodexsError;
    use serde_json::Value;

    use crate::admin_client::AdminClient;
    use crate::{CtlError, CtlResult, ServerCmd};

    #[path = "server_cleanup.rs"]
    mod cleanup;
    pub use cleanup::{CleanupReport, cleanup_leftovers};

    pub fn cmd_server(config_path: &Path, cfg: &CodexsConfig, cmd: ServerCmd) -> CtlResult<u8> {
        match cmd {
            ServerCmd::Start => server_start(config_path, cfg),
            ServerCmd::Stop => server_stop(config_path, cfg),
            ServerCmd::Restart => {
                server_stop(config_path, cfg)?;
                server_start(config_path, cfg)
            }
            ServerCmd::Status => server_status(config_path, cfg),
            ServerCmd::Reload => server_reload(cfg),
        }
    }

    fn absolutize(path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    }

    /// 起子进程（tasklist/taskkill/powershell 等）：Windows 下加 `CREATE_NO_WINDOW`，
    /// 免得 GUI 子系统（release `codexs-ui`）调用时闪出控制台黑窗。
    fn hidden_command(program: &str) -> ProcessCommand {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut command = ProcessCommand::new(program);
            command.creation_flags(CREATE_NO_WINDOW);
            command
        }
        #[cfg(not(windows))]
        {
            ProcessCommand::new(program)
        }
    }

    fn pid_file_path(config_path: &Path) -> PathBuf {
        let base = config_path.parent().unwrap_or_else(|| Path::new("."));
        base.join("run").join("server.pid")
    }

    pub fn read_pid_file(config_path: &Path) -> CtlResult<u32> {
        let path = pid_file_path(config_path);
        let text =
            CodexsError::read_to_string(&path).map_err(|e| CtlError::failed(e.to_string()))?;
        let trimmed = text.trim();
        trimmed.parse::<u32>().map_err(|_| {
            CtlError::failed(format!(
                "pid 文件内容非法（{}）：{trimmed:?}",
                path.display()
            ))
        })
    }

    fn write_pid_file(config_path: &Path, pid: u32) -> CtlResult<()> {
        let path = pid_file_path(config_path);
        CodexsError::write_atomic(&path, &format!("{pid}\n"))
            .map_err(|e| CtlError::failed(e.to_string()))
    }

    fn find_server_exe() -> PathBuf {
        let name = if cfg!(windows) {
            "codexs-server.exe"
        } else {
            "codexs-server"
        };
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let sibling = dir.join(name);
            if sibling.is_file() {
                return sibling;
            }
        }
        PathBuf::from(name)
    }

    fn server_start(config_path: &Path, cfg: &CodexsConfig) -> CtlResult<u8> {
        let admin_addr = cfg.admin_addr()?;
        let probe = AdminClient::with_timeout(admin_addr, Duration::from_secs(1));
        if let Ok(resp) = probe.get("/health")
            && resp.status == 200
        {
            match read_pid_file(config_path) {
                Ok(pid) => println!("server 已在运行（pid {pid}，admin {admin_addr}）"),
                Err(_) => println!("server 已在运行（admin {admin_addr}）"),
            }
            return Ok(0);
        }
        let abs_config = absolutize(config_path);
        let exe = find_server_exe();
        let pid = spawn_detached(&exe, &abs_config)?;
        if let Err(e) = write_pid_file(config_path, pid) {
            let _ = kill_pid(pid);
            return Err(e);
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        let client = AdminClient::with_timeout(admin_addr, Duration::from_secs(1));
        loop {
            if let Ok(resp) = client.get("/health")
                && resp.status == 200
            {
                println!("server 已启动：pid {pid}，config {}", abs_config.display());
                return Ok(0);
            }
            if Instant::now() >= deadline {
                let _ = kill_pid(pid);
                let _ = std::fs::remove_file(pid_file_path(config_path));
                return Err(CtlError::failed(format!(
                    "等待 admin {admin_addr}/health 超时（15 秒），已终止子进程 pid {pid}"
                )));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// 分离启动 codexs-server，返回子进程 pid。
    ///
    /// Windows：直接 `Command::spawn` 会让子进程继承调用方所有可继承句柄（例如 `codexs ... | tail`
    /// 的管道写端），调用方永远等不到 EOF 而挂住。改用 PowerShell `Start-Process`
    /// （bInheritHandles=FALSE）启动；路径经环境变量传入，避免命令行拼接注入。
    fn spawn_detached(exe: &Path, config: &Path) -> CtlResult<u32> {
        #[cfg(windows)]
        {
            const SCRIPT: &str = "$p = Start-Process -FilePath $env:CODEXS_SPAWN_EXE -ArgumentList @('--config', $env:CODEXS_SPAWN_CONFIG) -WindowStyle Hidden -PassThru; Write-Output $p.Id";
            let out = hidden_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
                .env("CODEXS_SPAWN_EXE", exe)
                .env("CODEXS_SPAWN_CONFIG", config)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| CtlError::failed(format!("调用 powershell 启动 server 失败：{e}")))?;
            if !out.status.success() {
                return Err(CtlError::failed(format!(
                    "Start-Process 启动 {} 失败：{}",
                    exe.display(),
                    String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
            let text = String::from_utf8_lossy(&out.stdout);
            text.split_whitespace()
                .last()
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or_else(|| {
                    CtlError::failed(format!("无法解析 Start-Process 返回的 pid：{text:?}"))
                })
        }
        #[cfg(not(windows))]
        {
            let child = ProcessCommand::new(exe)
                .arg("--config")
                .arg(config)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| CtlError::failed(format!("启动 {} 失败：{e}", exe.display())))?;
            Ok(child.id())
        }
    }

    fn wait_admin_down(client: &AdminClient, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if client.get("/health").is_err() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn server_stop(config_path: &Path, cfg: &CodexsConfig) -> CtlResult<u8> {
        let admin_addr = cfg.admin_addr()?;
        let client = AdminClient::with_timeout(admin_addr, Duration::from_secs(1));
        let pid_path = pid_file_path(config_path);
        let mut notified = false;
        match client.post("/shutdown") {
            Ok(resp) if (200..300).contains(&resp.status) => {
                notified = true;
                println!("已通过 admin /shutdown 请求停止");
            }
            Ok(resp) => println!(
                "admin /shutdown 返回 HTTP {}：{}",
                resp.status,
                resp.body.trim()
            ),
            Err(e) => println!("admin /shutdown 不可用：{e}"),
        }
        if notified && wait_admin_down(&client, Duration::from_secs(5)) {
            if pid_path.exists() {
                std::fs::remove_file(&pid_path).map_err(|e| CtlError::io(&pid_path, e))?;
            }
            println!("server 已停止");
            return Ok(0);
        }
        if !pid_path.exists() {
            if notified {
                return Err(CtlError::failed(
                    "admin /shutdown 已接受，但 /health 在 5 秒内仍可达且缺少 pid 文件",
                ));
            }
            if client.get("/health").is_ok() {
                return Err(CtlError::failed(format!(
                    "server 仍在运行（{admin_addr}），但缺少 pid 文件：{}",
                    pid_path.display()
                )));
            }
            println!("server 未运行（admin 不可达且无 pid 文件）");
            return Ok(0);
        }
        let pid = read_pid_file(config_path)?;
        if !process_alive(pid)? {
            let _ = std::fs::remove_file(&pid_path);
            println!("pid {pid} 已不存在，已清理 pid 文件");
            return Ok(0);
        }
        kill_pid(pid)?;
        let _ = std::fs::remove_file(&pid_path);
        let _ = wait_admin_down(&client, Duration::from_secs(3));
        println!("已按 pid {pid} 强制终止");
        Ok(0)
    }

    #[cfg(windows)]
    fn process_alive(pid: u32) -> CtlResult<bool> {
        let filter = format!("PID eq {pid}");
        let output = hidden_command("tasklist")
            .args(["/FI", filter.as_str(), "/NH", "/FO", "CSV"])
            .output()
            .map_err(|e| CtlError::failed(format!("执行 tasklist 失败：{e}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CtlError::failed(format!(
                "tasklist 退出码 {:?}：{}",
                output.status.code(),
                stderr.trim()
            )));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(stdout.contains(&format!("\"{pid}\"")))
    }

    #[cfg(not(windows))]
    fn process_alive(pid: u32) -> CtlResult<bool> {
        let status = ProcessCommand::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map_err(|e| CtlError::failed(format!("执行 kill -0 失败：{e}")))?;
        Ok(status.success())
    }

    #[cfg(windows)]
    fn kill_pid(pid: u32) -> CtlResult<()> {
        let pid_text = pid.to_string();
        let output = hidden_command("taskkill")
            .args(["/PID", pid_text.as_str(), "/F"])
            .output()
            .map_err(|e| CtlError::failed(format!("执行 taskkill 失败：{e}")))?;
        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CtlError::failed(format!(
                "taskkill /PID {pid} /F 失败（退出码 {:?}）：{} {}",
                output.status.code(),
                stdout.trim(),
                stderr.trim()
            )));
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn kill_pid(pid: u32) -> CtlResult<()> {
        let status = ProcessCommand::new("kill")
            .args(["-9", &pid.to_string()])
            .status()
            .map_err(|e| CtlError::failed(format!("执行 kill -9 失败：{e}")))?;
        if !status.success() {
            return Err(CtlError::failed(format!(
                "kill -9 {pid} 失败（退出码 {:?}）",
                status.code()
            )));
        }
        Ok(())
    }

    fn server_status(config_path: &Path, cfg: &CodexsConfig) -> CtlResult<u8> {
        let admin_addr = cfg.admin_addr()?;
        let client = AdminClient::with_timeout(admin_addr, Duration::from_secs(2));
        match client.get("/health") {
            Ok(resp) if resp.status == 200 => {
                println!("server: running（{admin_addr}）");
                match serde_json::from_str::<Value>(&resp.body) {
                    Ok(v) => print_health_summary(&v),
                    Err(_) => println!("{}", resp.body.trim()),
                }
                Ok(0)
            }
            Ok(resp) => {
                eprintln!(
                    "server: admin 返回 HTTP {}：{}",
                    resp.status,
                    resp.body.trim()
                );
                Ok(1)
            }
            Err(e) => {
                match read_pid_file(config_path) {
                    Ok(pid) => println!("server: stopped（{e}；残留 pid 文件：{pid}）"),
                    Err(_) => println!("server: stopped（{e}）"),
                }
                Ok(1)
            }
        }
    }

    fn print_health_summary(v: &Value) {
        let version = v.get("version").and_then(Value::as_str).unwrap_or("?");
        let uptime = v
            .get("uptime_ms")
            .and_then(Value::as_u64)
            .map(|u| u.to_string())
            .unwrap_or_else(|| "?".to_string());
        println!("  version: {version}");
        println!("  uptime_ms: {uptime}");
        if let Some(acct) = v.get("account") {
            let plan = acct.get("plan_type").and_then(Value::as_str).unwrap_or("?");
            let email = acct.get("email").and_then(Value::as_str).unwrap_or("?");
            println!("  account: {plan} <{email}>");
        }
        if let Some(routes) = v.get("routes") {
            println!("  routes: {routes}");
        }
        if let Some(count) = v.get("unmodeled_count") {
            println!("  unmodeled_count: {count}");
        }
        if let Some(listeners) = v.get("listeners").and_then(Value::as_array) {
            let joined = listeners
                .iter()
                .map(|l| {
                    l.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| l.to_string())
                })
                .collect::<Vec<_>>()
                .join(", ");
            println!("  listeners: {joined}");
        }
    }

    fn server_reload(cfg: &CodexsConfig) -> CtlResult<u8> {
        let client = AdminClient::new(cfg.admin_addr()?);
        let resp = client
            .post("/reload")
            .map_err(|e| CtlError::failed(format!("admin /reload 失败：{e}")))?;
        if (200..300).contains(&resp.status) {
            crate::admin_client::print_json_or_raw(&resp.body);
            Ok(0)
        } else {
            Err(CtlError::failed(format!(
                "admin /reload 返回 HTTP {}：{}",
                resp.status,
                resp.body.trim()
            )))
        }
    }
}

#[cfg(test)]
mod enhance_tests;

#[cfg(test)]
mod mode_cmd_tests;
