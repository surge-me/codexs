//! 后端生命周期：界面启动时清理残留后端并拉起新后端，退出前停掉后端。
//!
//! `--smoke-render` 与 `CODEXS_UI_DIAG` 探针不接管后端（不改动正在运行的服务）。
//! 界面启动时先 `cleanup_leftovers`（停掉上次遗留的 `codexs-server` 与残留 pid 文件），再 `server start`；
//! 退出时 `Drop for App` 再清理一次（admin `/shutdown` → pid 兜底 → 按映像名清扫）。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use codexs_core::config::CodexsConfig;
use codexs_ctl::ServerCmd;
use codexs_ctl::server::CleanupReport;

use crate::app::{App, TaskMessage};

/// 启动序列、退出清理与界面动作（`run_server_action`）互斥：`Drop` 等启动序列/动作结束再清理，
/// 避免退出后残留刚拉起的后端；也避免两处同时清理同一份 pid 文件。
static LIFECYCLE_GATE: Mutex<()> = Mutex::new(());

fn lock_gate() -> MutexGuard<'static, ()> {
    LIFECYCLE_GATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 是否由界面接管后端生命周期（自检截图与诊断探针不接管）。
pub(crate) fn enabled(smoke: bool) -> bool {
    !smoke && std::env::var_os("CODEXS_UI_DIAG").is_none()
}

/// 启动阶段占用的忙标记；不接管后端时为 `None`。
pub(crate) fn initial_busy(smoke: bool) -> Option<String> {
    enabled(smoke).then(|| "启动后端".to_string())
}

/// 后台线程第一步：清理残留 → 启动后端；结果经 `TaskMessage` 回到界面线程弹横幅并解除忙状态。
pub(crate) fn run_startup(
    config_path: &Path,
    cfg: &CodexsConfig,
    exiting: &AtomicBool,
) -> TaskMessage {
    let (message, is_error) = match startup_sequence(config_path, cfg, exiting) {
        Ok(text) => (text, false),
        Err(e) => (format!("后端启动失败：{e}"), true),
    };
    TaskMessage {
        message,
        is_error,
        clears_busy: true,
        apply: None,
    }
}

fn startup_sequence(
    config_path: &Path,
    cfg: &CodexsConfig,
    exiting: &AtomicBool,
) -> Result<String, String> {
    let _gate = lock_gate();
    let report =
        codexs_ctl::server::cleanup_leftovers(config_path, cfg).map_err(|e| e.to_string())?;
    if exiting.load(Ordering::SeqCst) {
        return Ok("界面已退出，未启动后端".to_string());
    }
    let code = codexs_ctl::server::cmd_server(config_path, cfg, ServerCmd::Start)
        .map_err(|e| e.to_string())?;
    if exiting.load(Ordering::SeqCst) {
        codexs_ctl::server::cleanup_leftovers(config_path, cfg)
            .map_err(|e| format!("界面退出时停止后端失败：{e}"))?;
        return Ok("界面已退出，已停止后端".to_string());
    }
    if code != 0 {
        return Err(format!("启动后端退出码 {code}"));
    }
    Ok(startup_message(&report))
}

/// 启动完成横幅：有清理时写明清理了什么，否则只报已启动。
pub(crate) fn startup_message(report: &CleanupReport) -> String {
    let mut parts: Vec<String> = Vec::new();
    if report.graceful {
        parts.push("已停止上次的后端".to_string());
    }
    if !report.killed.is_empty() {
        parts.push(format!("强制终止残留进程 {} 个", report.killed.len()));
    }
    if parts.is_empty() && report.removed_pid_file {
        parts.push("已删除残留的 pid 文件".to_string());
    }
    if parts.is_empty() {
        "后端已启动".to_string()
    } else {
        format!("已清理残留（{}）并启动后端", parts.join("，"))
    }
}

/// 界面动作（启动/停止/重启/重载）在生命周期锁内执行：退出清理会等它结束再收尾；
/// 动作返回时若界面已开始退出，立刻把刚拉起的后端停掉（避免退出后残留）。
pub(crate) fn run_server_action(
    config_path: &Path,
    cfg: &CodexsConfig,
    cmd: ServerCmd,
    exiting: &AtomicBool,
) -> codexs_ctl::CtlResult<u8> {
    let _gate = lock_gate();
    if exiting.load(Ordering::SeqCst) {
        return Ok(0);
    }
    let outcome = codexs_ctl::server::cmd_server(config_path, cfg, cmd);
    if exiting.load(Ordering::SeqCst)
        && let Err(e) = codexs_ctl::server::cleanup_leftovers(config_path, cfg)
    {
        eprintln!("codexs-ui: 退出过程中停止后端失败：{e}");
    }
    outcome
}

/// 界面退出前停掉后端；失败时弹窗提示（退出过程没有横幅可用）。
impl Drop for App {
    fn drop(&mut self) {
        if !enabled(self.smoke.is_some()) {
            return;
        }
        self.lifecycle_exiting.store(true, Ordering::SeqCst);
        // 等正在进行的启动序列/动作收尾结束（它们看到 exiting 后不会留下后端），再清理一次。
        let _gate = lock_gate();
        match codexs_ctl::server::cleanup_leftovers(&self.config_path, &self.cfg) {
            Ok(report) => eprintln!(
                "codexs-ui: 退出前已检查后端（graceful={} killed={:?} removed_pid_file={}）",
                report.graceful, report.killed, report.removed_pid_file
            ),
            Err(e) => {
                eprintln!("codexs-ui: 退出前停止后端失败：{e}");
                crate::tray::show_error(
                    "Codexs",
                    &format!(
                        "退出前停止本地后端失败：{e}\n后端可能仍在运行，下次启动 Codexs 时会自动清理。"
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
