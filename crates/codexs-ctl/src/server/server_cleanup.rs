//! 残留后端清理：界面启动/退出时停掉上次遗留的 `codexs-server` 进程与 pid 文件，
//! 并清理占用配置监听地址的旧 Python 假后端（仅限命令行明确指向 `local-init` 的已知脚本）。
//!
//! 判定顺序：常规停服（admin `/shutdown` → 等 `/health` 不可达）→ 等候选进程自己收尾（≤2 秒）→
//! pid 文件兜底（仅当该 pid 仍是 `codexs-server` 映像才终止，防 pid 复用误杀）→
//! 终止按映像名列出的残留进程（终止前逐个复核映像名）→ 删除残留 pid 文件。
//! 既没有 pid 文件也没有 `codexs-server` 进程时走快路径，不探测 admin（回环连未监听端口约 1 秒超时）。

use std::path::Path;
use std::time::{Duration, Instant};

use codexs_core::config::CodexsConfig;

use super::{
    AdminClient, CtlError, CtlResult, hidden_command, kill_pid, pid_file_path, process_alive,
    read_pid_file, wait_admin_down,
};

/// `codexs-server` 的映像名（正式产物用连字符；cargo 测试/中间产物用下划线）。
#[cfg(windows)]
const SERVER_IMAGES: [&str; 2] = ["codexs-server.exe", "codexs_server.exe"];

/// 非 Windows 下 `codexs-server` 的进程名（`comm` / `pgrep -x` 用）。
#[cfg(not(windows))]
const SERVER_NAMES: [&str; 2] = ["codexs-server", "codexs_server"];

/// 优雅停服后等进程自己退出的时长（admin 任务收尾、写 `server_stop` 日志还要一点时间）。
const GRACEFUL_EXIT_WAIT: Duration = Duration::from_secs(2);

/// 一次清理做了什么：界面据此在横幅里说明清理内容。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// admin `/shutdown` 成功且 `/health` 已不可达。
    pub graceful: bool,
    /// 被强制终止的进程 pid（pid 文件兜底 + 映像名清扫，去重）。
    pub killed: Vec<u32>,
    /// 删除了残留的 `run/server.pid`。
    pub removed_pid_file: bool,
}

impl CleanupReport {
    /// 是否真的清理到了东西（没有任何残留时为 `false`）。
    pub fn cleaned_anything(&self) -> bool {
        self.graceful || !self.killed.is_empty() || self.removed_pid_file
    }
}

/// 清理上次运行遗留的后端：停服 + 清扫残留进程 + 删除残留 pid 文件。
pub fn cleanup_leftovers(config_path: &Path, cfg: &CodexsConfig) -> CtlResult<CleanupReport> {
    let mut report = cleanup_leftovers_with(config_path, cfg, list_server_pids, pid_is_server)?;
    for pid in cleanup_legacy_port_blockers(cfg)? {
        if !report.killed.contains(&pid) {
            report.killed.push(pid);
        }
    }
    Ok(report)
}

/// 停掉占用配置监听地址的旧 Python 假后端；只认命令行里明确出现
/// `local-init\\local_backend.py` 或 `local-init\\ab_server.py` 的进程，避免误杀其它 Python。
#[cfg(windows)]
fn cleanup_legacy_port_blockers(cfg: &CodexsConfig) -> CtlResult<Vec<u32>> {
    let targets = [cfg.chatgpt_addr()?, cfg.ab_addr()?, cfg.admin_addr()?];
    let output = hidden_command("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .map_err(|e| CtlError::failed(format!("执行 netstat 失败：{e}")))?;
    if !output.status.success() {
        return Err(CtlError::failed(format!(
            "netstat 退出码 {:?}：{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let listeners = parse_netstat_listeners(&String::from_utf8_lossy(&output.stdout));
    let me = std::process::id();
    let mut candidates = Vec::new();
    for (local, pid) in listeners {
        if pid == me || candidates.contains(&pid) || !listener_conflicts(&local, &targets) {
            continue;
        }
        let Some(command_line) = process_command_line(pid)? else {
            continue;
        };
        if is_legacy_fake_backend_cmdline(&command_line) {
            candidates.push(pid);
        }
    }
    let mut killed = Vec::new();
    for pid in candidates {
        if kill_if_alive(pid)? {
            killed.push(pid);
        }
    }
    if !killed.is_empty() {
        wait_pids_gone(&killed, Duration::from_secs(3))?;
    }
    Ok(killed)
}

#[cfg(not(windows))]
fn cleanup_legacy_port_blockers(_cfg: &CodexsConfig) -> CtlResult<Vec<u32>> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn process_command_line(pid: u32) -> CtlResult<Option<String>> {
    const SCRIPT: &str = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $p = Get-CimInstance Win32_Process -Filter \"ProcessId=$env:CODEXS_PID\" -ErrorAction SilentlyContinue; if ($p -and $p.CommandLine) { Write-Output $p.CommandLine }";
    let output = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("CODEXS_PID", pid.to_string())
        .output()
        .map_err(|e| CtlError::failed(format!("查询 PID {pid} 命令行失败：{e}")))?;
    if !output.status.success() {
        return Err(CtlError::failed(format!(
            "查询 PID {pid} 命令行退出码 {:?}：{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!text.is_empty()).then_some(text))
}

#[cfg(any(windows, test))]
fn parse_netstat_listeners(text: &str) -> Vec<(String, u32)> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 || !cols[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        let foreign = cols[2];
        if foreign != "0.0.0.0:0" && foreign != "[::]:0" {
            continue;
        }
        let Ok(pid) = cols[cols.len() - 1].parse::<u32>() else {
            continue;
        };
        if pid != 0 {
            rows.push((cols[1].to_string(), pid));
        }
    }
    rows
}

#[cfg(any(windows, test))]
fn listener_conflicts(local: &str, targets: &[std::net::SocketAddr]) -> bool {
    let Some((host, port_text)) = local.rsplit_once(':') else {
        return false;
    };
    let Ok(port) = port_text.parse::<u16>() else {
        return false;
    };
    let host = host.trim_matches(|c| c == '[' || c == ']');
    targets.iter().any(|target| {
        target.port() == port
            && (target.ip().is_unspecified()
                || host == target.ip().to_string()
                || host == "0.0.0.0"
                || host == "::")
    })
}

#[cfg(any(windows, test))]
fn is_legacy_fake_backend_cmdline(command_line: &str) -> bool {
    let normalized = command_line.replace('/', "\\").to_ascii_lowercase();
    normalized.contains("python")
        && (normalized.contains("local-init\\local_backend.py")
            || normalized.contains("local-init\\ab_server.py"))
}

fn cleanup_leftovers_with(
    config_path: &Path,
    cfg: &CodexsConfig,
    list: impl FnOnce() -> CtlResult<Vec<u32>>,
    is_server: impl Fn(u32) -> CtlResult<bool>,
) -> CtlResult<CleanupReport> {
    let pid_path = pid_file_path(config_path);
    let tracked = pid_path.exists();
    let listed = list()?;
    if !tracked && listed.is_empty() {
        return Ok(CleanupReport::default());
    }
    let me = std::process::id();
    let mut report = CleanupReport::default();
    let tracked_pid = if tracked {
        read_pid_file(config_path).ok().filter(|pid| *pid != me)
    } else {
        None
    };
    let admin_addr = cfg.admin_addr()?;
    let client = AdminClient::with_timeout(admin_addr, Duration::from_secs(1));
    if let Ok(resp) = client.post("/shutdown")
        && (200..300).contains(&resp.status)
        && wait_admin_down(&client, Duration::from_secs(5))
    {
        report.graceful = true;
    }
    // 优雅停服后进程收尾还要一点时间：先等候选 pid 自己退出，再决定是否强制终止
    // （否则刚停完又 /F，还会把同一 pid 同时记进 graceful 与 killed）。
    if report.graceful {
        let mut candidates = listed.clone();
        candidates.extend(tracked_pid);
        wait_gone_best_effort(&candidates, GRACEFUL_EXIT_WAIT)?;
    }
    if let Some(pid) = tracked_pid
        && is_server(pid)?
        && kill_if_alive(pid)?
    {
        report.killed.push(pid);
    }
    for pid in listed {
        if pid == me || report.killed.contains(&pid) || !is_server(pid)? {
            continue;
        }
        if kill_if_alive(pid)? {
            report.killed.push(pid);
        }
    }
    if !report.killed.is_empty() {
        wait_pids_gone(&report.killed, Duration::from_secs(3))?;
    }
    if pid_path.exists() {
        // 并发清理（如退出 Drop 与动作线程收尾同时进来）时对方可能已删掉：NotFound 不算失败。
        if let Err(e) = std::fs::remove_file(&pid_path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(CtlError::io(&pid_path, e));
        }
        report.removed_pid_file = true;
    }
    Ok(report)
}

/// 等这些 pid 自己退出（最多 `timeout`）；超时不报错，交给后面的强制终止判断。
fn wait_gone_best_effort(pids: &[u32], timeout: Duration) -> CtlResult<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut any_alive = false;
        for pid in pids {
            if process_alive(*pid)? {
                any_alive = true;
                break;
            }
        }
        if !any_alive || Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// pid 存活则强制终止；返回是否真的终止了进程（并发退出视为已不在）。
fn kill_if_alive(pid: u32) -> CtlResult<bool> {
    if !process_alive(pid)? {
        return Ok(false);
    }
    match kill_pid(pid) {
        Ok(()) => Ok(true),
        Err(e) => {
            if process_alive(pid)? {
                Err(e)
            } else {
                Ok(false)
            }
        }
    }
}

fn wait_pids_gone(pids: &[u32], timeout: Duration) -> CtlResult<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut alive = Vec::new();
        for pid in pids {
            if process_alive(*pid)? {
                alive.push(*pid);
            }
        }
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(CtlError::failed(format!(
                "等待残留进程退出超时（{} ms）：仍存活 {alive:?}",
                timeout.as_millis()
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 该 pid 当前是否仍是 `codexs-server`（防 pid 文件过期后 pid 被其它进程复用而误杀）。
#[cfg(windows)]
fn pid_is_server(pid: u32) -> CtlResult<bool> {
    Ok(process_image_name(pid)?.is_some_and(|name| is_server_image(&name)))
}

#[cfg(windows)]
fn is_server_image(name: &str) -> bool {
    SERVER_IMAGES
        .iter()
        .any(|image| name.eq_ignore_ascii_case(image))
}

#[cfg(windows)]
fn process_image_name(pid: u32) -> CtlResult<Option<String>> {
    let filter = format!("PID eq {pid}");
    let output = hidden_command("tasklist")
        .args(["/FI", filter.as_str(), "/FO", "CSV", "/NH"])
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
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_tasklist_rows(&text)
        .into_iter()
        .next()
        .map(|(name, _)| name))
}

/// 非 Windows：用 `ps -p <pid> -o comm=` 取进程名，比对 `codexs-server`。
#[cfg(not(windows))]
fn pid_is_server(pid: u32) -> CtlResult<bool> {
    if !process_alive(pid)? {
        return Ok(false);
    }
    let output = hidden_command("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .map_err(|e| CtlError::failed(format!("执行 ps 失败：{e}")))?;
    if !output.status.success() {
        return Ok(false);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let name = text.trim().rsplit('/').next().unwrap_or_default();
    Ok(SERVER_NAMES.contains(&name))
}

/// 列出本机所有 `codexs-server` 进程（按映像名）。
#[cfg(windows)]
fn list_server_pids() -> CtlResult<Vec<u32>> {
    let mut pids = Vec::new();
    for image in SERVER_IMAGES {
        let filter = format!("IMAGENAME eq {image}");
        let output = hidden_command("tasklist")
            .args(["/FI", filter.as_str(), "/FO", "CSV", "/NH"])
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
        for pid in parse_tasklist_pids(&String::from_utf8_lossy(&output.stdout)) {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    Ok(pids)
}

#[cfg(not(windows))]
fn list_server_pids() -> CtlResult<Vec<u32>> {
    let mut pids = Vec::new();
    for image in SERVER_NAMES {
        let output = hidden_command("pgrep")
            .args(["-x", image])
            .output()
            .map_err(|e| CtlError::failed(format!("执行 pgrep 失败：{e}")))?;
        if !output.status.success() && output.status.code() != Some(1) {
            return Err(CtlError::failed(format!(
                "pgrep 退出码 {:?}：{}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for pid in text
            .lines()
            .filter_map(|line| line.trim().parse::<u32>().ok())
        {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    Ok(pids)
}

/// 解析 `tasklist /FO CSV /NH` 输出：每行 `"映像名","pid",...`；跳过无匹配提示行与非法行。
#[cfg(any(windows, test))]
fn parse_tasklist_rows(csv: &str) -> Vec<(String, u32)> {
    let mut rows = Vec::new();
    for line in csv.lines() {
        let line = line.trim();
        if !line.starts_with('"') {
            continue;
        }
        let mut fields = line.split("\",\"");
        let name = fields.next().unwrap_or_default().trim_start_matches('"');
        let Some(pid) = fields
            .next()
            .and_then(|field| field.trim_matches('"').parse::<u32>().ok())
        else {
            continue;
        };
        if pid != 0 && !name.is_empty() {
            rows.push((name.to_string(), pid));
        }
    }
    rows
}

#[cfg(any(windows, test))]
fn parse_tasklist_pids(csv: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for (_, pid) in parse_tasklist_rows(csv) {
        if !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(test)]
#[path = "server_cleanup_tests.rs"]
mod tests;
