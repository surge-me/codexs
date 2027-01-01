//! server_cleanup 的单元测试（由 server_cleanup.rs 以 `#[cfg(test)] #[path]` 引入）。

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use codexs_core::config::CodexsConfig;

use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-ctl-cleanup-{tag}-{}-{nanos}",
            std::process::id()
        ));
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

fn write_config(dir: &Path, admin_listen: &str) -> (PathBuf, CodexsConfig) {
    let path = dir.join("codexs.toml");
    let text = format!(
        "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"{admin_listen}\"\n\
[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\n\
chatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 1\n\
[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"s.json\"\nstatsig_snapshot = \"snap.json\"\n\
[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n\
[plans]\ncatalog = \"plans.toml\"\n\
[unmodeled]\nmode = \"error\"\nstatus = 404\n\
[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n\
[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n"
    );
    fs::write(&path, text).unwrap();
    let cfg = CodexsConfig::load(&path).expect("临时配置应可加载");
    (path, cfg)
}

fn write_pid_file(dir: &Path, pid: u32) {
    let run = dir.join("run");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("server.pid"), format!("{pid}\n")).unwrap();
}

#[cfg(windows)]
fn closed_admin_addr() -> String {
    // 绑定后立刻释放端口：之后的连接没有监听者。
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr.to_string()
}

/// 假 admin：`POST /shutdown` 回 200 后关闭监听（模拟后端退出）；其余路径回 200 `{}`。
fn spawn_fake_admin(shutdown_hits: Arc<AtomicUsize>) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = if request.starts_with("POST /shutdown") {
                shutdown_hits.fetch_add(1, Ordering::SeqCst);
                "{\"ok\":true}"
            } else {
                "{}"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if request.starts_with("POST /shutdown") {
                break;
            }
        }
    });
    (addr, handle)
}

#[cfg(windows)]
fn spawn_sleeper() -> std::process::Child {
    std::process::Command::new("ping")
        .args(["-n", "20", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("应能启动 ping")
}

#[test]
fn parse_tasklist_pids_reads_csv_and_skips_no_match_lines() {
    assert!(parse_tasklist_pids("").is_empty());
    assert!(parse_tasklist_pids("信息: 没有运行的任务匹配指定标准。\r\n").is_empty());
    let csv = "\"codexs-server.exe\",\"8808\",\"Console\",\"1\",\"25,000 K\"\r\n\
               \"codexs_server.exe\",\"1234\",\"Console\",\"1\",\"1,000 K\"\r\n\
               \"codexs-server.exe\",\"8808\",\"Console\",\"1\",\"25,000 K\"\r\n\
               \"codexs-server.exe\",\"abc\",\"Console\",\"1\",\"1 K\"\r\n\
               \"codexs-server.exe\",\"0\",\"Console\",\"1\",\"1 K\"\r\n\
               \"\",\"42\",\"Console\",\"1\",\"1 K\"\r\n";
    assert_eq!(parse_tasklist_pids(csv), vec![8808, 1234]);
    assert_eq!(
        parse_tasklist_rows(csv)[0],
        ("codexs-server.exe".to_string(), 8808)
    );
}

#[test]
fn cleanup_fast_path_skips_admin_when_nothing_to_clean() {
    let dir = TempDir::new("fastpath");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let (path, cfg) = write_config(dir.path(), &addr.to_string());
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(Vec::new()), |_| Ok(false)).unwrap();
    assert_eq!(report, CleanupReport::default());
    assert!(!report.cleaned_anything());
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        listener.accept().is_err(),
        "快路径不应向 admin 发请求（负控：假 admin 收不到连接）"
    );
}

#[test]
fn cleanup_graceful_shutdown_removes_stale_pid_file_without_double_count() {
    let dir = TempDir::new("graceful");
    let hits = Arc::new(AtomicUsize::new(0));
    let (addr, handle) = spawn_fake_admin(hits.clone());
    let (path, cfg) = write_config(dir.path(), &addr.to_string());
    write_pid_file(dir.path(), 999_999_999);
    // lister 与 pid 文件都指向同一个已不存在的 pid，且 is_server 恒真：优雅停服后不应再计入 killed。
    let report =
        cleanup_leftovers_with(&path, &cfg, || Ok(vec![999_999_999]), |_| Ok(true)).unwrap();
    handle.join().unwrap();
    assert!(report.graceful);
    assert!(report.killed.is_empty(), "已退出的 pid 不应被强制终止/双计");
    assert!(report.removed_pid_file);
    assert!(report.cleaned_anything());
    assert_eq!(hits.load(Ordering::SeqCst), 1, "应且只应发一次 /shutdown");
    assert!(!dir.path().join("run").join("server.pid").exists());
}

#[cfg(windows)]
#[test]
fn cleanup_after_graceful_kills_surviving_listed_process() {
    let dir = TempDir::new("graceful-survivor");
    let hits = Arc::new(AtomicUsize::new(0));
    let (addr, handle) = spawn_fake_admin(hits.clone());
    let (path, cfg) = write_config(dir.path(), &addr.to_string());
    let mut child = spawn_sleeper();
    let pid = child.id();
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(vec![pid]), |_| Ok(true)).unwrap();
    handle.join().unwrap();
    assert!(report.graceful);
    assert_eq!(
        report.killed,
        vec![pid],
        "优雅停服后仍存活的进程应被强制终止"
    );
    let status = child.wait().unwrap();
    assert!(!status.success(), "被 taskkill /F 终止的进程退出码应非 0");
}

#[cfg(windows)]
#[test]
fn cleanup_after_graceful_waits_for_exiting_listed_process() {
    // 假 admin 收到 /shutdown 后 1.5s 模拟后端自然退出（自行结束 ping 进程）：优雅等待（2s）会等到它退出；
    // 若没有等待，会立即把仍存活的 pid 当残留 taskkill 并计入 killed。
    let dir = TempDir::new("graceful-self-exit");
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = hits.clone();
    let mut child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("应能启动 ping");
    let pid = child.id();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = if request.starts_with("POST /shutdown") {
                hits_bg.fetch_add(1, Ordering::SeqCst);
                "{\"ok\":true}"
            } else {
                "{}"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if request.starts_with("POST /shutdown") {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(1500));
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
    let (path, cfg) = write_config(dir.path(), &addr.to_string());
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(vec![pid]), |_| Ok(true)).unwrap();
    handle.join().unwrap();
    assert!(report.graceful);
    assert!(
        report.killed.is_empty(),
        "等待期内自行退出的进程不应被强制终止"
    );
    let status = child.wait().unwrap();
    assert!(!status.success(), "进程应由模拟的自然退出结束");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[cfg(windows)]
#[test]
fn cleanup_does_not_kill_live_non_server_pid_file_process() {
    let dir = TempDir::new("recycled");
    let (path, cfg) = write_config(dir.path(), &closed_admin_addr());
    let mut child = spawn_sleeper();
    write_pid_file(dir.path(), child.id());
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(Vec::new()), pid_is_server).unwrap();
    assert!(!report.graceful);
    assert!(report.killed.is_empty(), "非 codexs-server 进程不应被误杀");
    assert!(report.removed_pid_file);
    assert!(
        child.try_wait().unwrap().is_none(),
        "pid 被复用的其它进程应仍存活"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
#[test]
fn cleanup_does_not_kill_listed_non_server_process() {
    let dir = TempDir::new("listed-other");
    let (path, cfg) = write_config(dir.path(), &closed_admin_addr());
    let mut child = spawn_sleeper();
    let pid = child.id();
    // lister 返回了非 codexs-server 进程（模拟 pid 被复用）：强制终止前复核映像名，不能误杀。
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(vec![pid]), pid_is_server).unwrap();
    assert!(report.killed.is_empty());
    assert!(
        child.try_wait().unwrap().is_none(),
        "非 codexs-server 进程应仍存活"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
#[test]
fn cleanup_kills_listed_orphan_processes() {
    let dir = TempDir::new("sweep");
    let (path, cfg) = write_config(dir.path(), &closed_admin_addr());
    let mut child = spawn_sleeper();
    let pid = child.id();
    let report = cleanup_leftovers_with(&path, &cfg, || Ok(vec![pid]), |_| Ok(true)).unwrap();
    assert!(!report.graceful);
    assert_eq!(report.killed, vec![pid]);
    assert!(!report.removed_pid_file);
    let status = child.wait().unwrap();
    assert!(!status.success(), "被 taskkill /F 终止的进程退出码应非 0");
    assert!(
        !kill_if_alive(pid).unwrap(),
        "已退出的 pid 不应再报告已终止"
    );
}

#[test]
fn parse_netstat_listeners_keeps_only_tcp_listening_rows() {
    let sample = "活动连接\n\
  协议  本地地址          外部地址        状态           PID\n\
  TCP    127.0.0.2:443          0.0.0.0:0              LISTENING       26796\n\
  TCP    127.0.0.1:443          0.0.0.0:0              LISTENING       17248\n\
  TCP    127.0.0.1:8787         0.0.0.0:0              LISTENING       1234\n\
  TCP    127.0.0.1:60000        127.0.0.1:443          ESTABLISHED     9999\n\
  UDP    127.0.0.1:5353         *:*                                    4321\n";
    assert_eq!(
        parse_netstat_listeners(sample),
        vec![
            ("127.0.0.2:443".to_string(), 26796),
            ("127.0.0.1:443".to_string(), 17248),
            ("127.0.0.1:8787".to_string(), 1234),
        ]
    );
}

#[test]
fn listener_conflicts_matches_configured_and_wildcard_addresses() {
    let targets = [
        "127.0.0.2:443".parse::<SocketAddr>().unwrap(),
        "127.0.0.1:8787".parse::<SocketAddr>().unwrap(),
    ];
    assert!(listener_conflicts("127.0.0.2:443", &targets));
    assert!(listener_conflicts("0.0.0.0:443", &targets));
    assert!(listener_conflicts("127.0.0.1:8787", &targets));
    assert!(!listener_conflicts("127.0.0.3:443", &targets));
    assert!(!listener_conflicts("127.0.0.1:9999", &targets));
}

#[test]
fn legacy_fake_backend_command_line_detection_is_narrow() {
    let windows_cmd = format!(
        "\"{}\" {}",
        Path::new("runtime").join("python.exe").display(),
        Path::new("legacy")
            .join("local-init")
            .join("local_backend.py")
            .display()
    );
    assert!(is_legacy_fake_backend_cmdline(&windows_cmd));
    assert!(is_legacy_fake_backend_cmdline(
        "python.exe legacy/local-init/ab_server.py"
    ));
    assert!(!is_legacy_fake_backend_cmdline(
        "python.exe legacy/local-init/other.py"
    ));
    assert!(!is_legacy_fake_backend_cmdline(
        "python.exe other/local_backend.py"
    ));
    assert!(!is_legacy_fake_backend_cmdline(
        "python.exe -m http.server 443"
    ));
}
