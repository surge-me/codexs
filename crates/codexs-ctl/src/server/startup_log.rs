use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use codexs_core::config::CodexsConfig;

use crate::{CtlError, CtlResult};

fn run_dir(config_path: &Path) -> PathBuf {
    let base = config_path.parent().unwrap_or_else(|| Path::new("."));
    base.join("run")
}

pub(super) fn launch_pid_path(config_path: &Path) -> PathBuf {
    run_dir(config_path).join("server-launch.pid")
}

pub(super) fn prepare(config_path: &Path) -> CtlResult<()> {
    let dir = run_dir(config_path);
    fs::create_dir_all(&dir).map_err(|e| CtlError::io(&dir, e))?;
    for name in [
        "server-launch.pid",
        "server-startup.stderr.log",
        "server-startup.stdout.log",
    ] {
        let path = dir.join(name);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(CtlError::io(&path, e)),
        }
    }
    Ok(())
}

/// 启动前用短生命周期 `--check` 捕获配置、数据与路由清单错误。
pub(super) fn validate(exe: &Path, config: &Path) -> CtlResult<()> {
    let output = std::process::Command::new(exe)
        .arg("--config")
        .arg(config)
        .arg("--check")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| CtlError::failed(format!("运行服务端预检失败：{e}")))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        "无错误输出".to_string()
    };
    Err(CtlError::failed(format!(
        "服务端预检失败（退出码 {:?}）：{detail}",
        output.status.code()
    )))
}

/// 启动前试绑全部监听地址，端口被其它进程占用时直接报出地址与系统错误。
pub(super) fn preflight(cfg: &CodexsConfig) -> CtlResult<()> {
    let targets = [
        ("chatgpt", cfg.chatgpt_addr()?),
        ("ab", cfg.ab_addr()?),
        ("admin", cfg.admin_addr()?),
    ];
    for (label, addr) in targets {
        if let Err(e) = std::net::TcpListener::bind(addr) {
            return Err(CtlError::failed(format!(
                "无法绑定 {label} 监听 {addr}：{e}（端口可能已被其它进程占用）"
            )));
        }
    }
    Ok(())
}

pub(super) fn spawn_detached(exe: &Path, config: &Path) -> CtlResult<u32> {
    #[cfg(windows)]
    {
        const SCRIPT: &str = "$ErrorActionPreference='Stop'; try { $p = Start-Process -FilePath $env:CODEXS_SPAWN_EXE -ArgumentList @('--config', $env:CODEXS_SPAWN_CONFIG) -WindowStyle Hidden -PassThru; Set-Content -LiteralPath $env:CODEXS_SPAWN_PIDFILE -Value $p.Id -Encoding Ascii } catch { Set-Content -LiteralPath $env:CODEXS_SPAWN_PIDFILE -Value ('ERROR: ' + $_.Exception.Message) -Encoding UTF8; exit 1 }";
        let pid_path = launch_pid_path(config);
        let status = super::hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("CODEXS_SPAWN_EXE", exe)
            .env("CODEXS_SPAWN_CONFIG", config)
            .env("CODEXS_SPAWN_PIDFILE", &pid_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| CtlError::failed(format!("调用 powershell 启动 server 失败：{e}")))?;
        let text = fs::read_to_string(&pid_path).unwrap_or_default();
        let _ = fs::remove_file(&pid_path);
        let text = text.trim();
        if !status.success() {
            let detail = if text.is_empty() {
                "无错误输出"
            } else {
                text
            };
            return Err(CtlError::failed(format!(
                "Start-Process 启动 {} 失败（退出码 {:?}）：{detail}",
                exe.display(),
                status.code()
            )));
        }
        text.parse::<u32>()
            .map_err(|_| CtlError::failed(format!("无法解析 Start-Process 写入的 pid：{text:?}")))
    }
    #[cfg(not(windows))]
    {
        let child = std::process::Command::new(exe)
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

pub(super) fn exited_error(pid: u32) -> CtlError {
    CtlError::failed(format!(
        "服务进程启动后立即退出（pid {pid}）；请查看 logs/server.jsonl，或手动运行 codexs-server --config <配置> --check"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "codexs-startup-log-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn prepare_clears_launch_pid_and_old_logs() {
        let dir = TempDir::new("prepare");
        let config = dir.0.join("codexs.toml");
        fs::create_dir_all(run_dir(&config)).unwrap();
        for name in [
            "server-launch.pid",
            "server-startup.stderr.log",
            "server-startup.stdout.log",
        ] {
            fs::write(run_dir(&config).join(name), "stale").unwrap();
        }

        prepare(&config).unwrap();
        assert!(!launch_pid_path(&config).exists());
        assert!(!run_dir(&config).join("server-startup.stderr.log").exists());
        assert!(!run_dir(&config).join("server-startup.stdout.log").exists());
    }

    #[test]
    fn exited_error_names_pid_and_diagnostics_hint() {
        let message = exited_error(5376).to_string();
        assert!(message.contains("pid 5376"));
        assert!(message.contains("server.jsonl"));
        assert!(message.contains("--check"));
    }
}
