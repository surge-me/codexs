//! 保存后通知运行中的本地服务重载配置（`POST /reload`）。
//!
//! 本地服务未运行时不算失败：文件已写入，下次启动会读到新值。

use std::time::Duration;

use codexs_core::config::CodexsConfig;
use codexs_ctl::admin_client::{AdminClient, AdminError};

/// 通知重载的超时时间：保存动作在后台线程里执行，不能让界面久等。
const RELOAD_TIMEOUT: Duration = Duration::from_millis(1500);

/// 通知本地 admin 服务重载配置。
///
/// - 2xx：`Ok("已通知本地服务重载，立即生效")`
/// - 连接失败（服务未运行）：`Ok("本地服务未运行，下次启动生效")`
/// - 其它错误或非 2xx：`Err("通知本地服务重载失败：…")`
pub fn notify_server_reload(cfg: &CodexsConfig) -> Result<&'static str, String> {
    let addr = cfg
        .admin_addr()
        .map_err(|e| format!("通知本地服务重载失败：{e}"))?;
    let client = AdminClient::with_timeout(addr, RELOAD_TIMEOUT);
    match client.post("/reload") {
        Ok(resp) if (200..300).contains(&resp.status) => Ok("已通知本地服务重载，立即生效"),
        Ok(resp) => Err(format!(
            "通知本地服务重载失败：HTTP {}：{}",
            resp.status,
            resp.body.trim()
        )),
        Err(AdminError::Connect { .. }) => Ok("本地服务未运行，下次启动生效"),
        Err(e) => Err(format!("通知本地服务重载失败：{e}")),
    }
}

/// 把重载通知结果拼到保存成功文案后面；返回 (横幅文案, 是否错误)。
///
/// 重载失败时 `is_error=true`，但调用方的 `apply` 仍应更新本地快照并复位 pending。
pub(crate) fn with_reload_notice(
    base: String,
    result: Result<&'static str, String>,
) -> (String, bool) {
    match result {
        Ok(note) => (format!("{base}；{note}"), false),
        Err(e) => (
            format!("{base}；已写入文件，但{e}（可点「重载配置」重试）"),
            true,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::path::{Path, PathBuf};

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }

    fn write_test_cfg(dir: &Path, admin_listen: SocketAddr) -> CodexsConfig {
        let text = format!(
            "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"{admin_listen}\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 3650\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"fake_services.json\"\nstatsig_snapshot = \"s.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n"
        );
        let path = dir.join("codexs.toml");
        std::fs::write(&path, text).expect("应能写测试配置");
        CodexsConfig::load(&path).expect("应能加载测试配置")
    }

    /// 起一个只应答一次的假 admin，返回监听地址与请求原文。
    fn serve_once(status: &str, body: &str) -> (SocketAddr, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("应能监听回环临时端口");
        let addr = listener.local_addr().expect("应有本地地址");
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("应能接受连接");
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).expect("应能读取请求");
            stream.write_all(response.as_bytes()).expect("应能写响应");
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        (addr, handle)
    }

    #[test]
    fn notify_reload_posts_and_accepts_2xx() {
        let (addr, handle) = serve_once("200 OK", r#"{"ok":true}"#);
        let dir = temp_dir("reload-200");
        let cfg = write_test_cfg(&dir, addr);
        assert_eq!(
            notify_server_reload(&cfg),
            Ok("已通知本地服务重载，立即生效")
        );
        let request = handle.join().expect("测试线程应正常结束");
        assert!(request.starts_with("POST /reload "), "request={request}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notify_reload_reports_not_running_when_connect_fails() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("应能监听回环临时端口");
        let addr = listener.local_addr().expect("应有本地地址");
        drop(listener);
        let dir = temp_dir("reload-down");
        let cfg = write_test_cfg(&dir, addr);
        assert_eq!(
            notify_server_reload(&cfg),
            Ok("本地服务未运行，下次启动生效")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notify_reload_reports_error_on_non_2xx() {
        let (addr, handle) = serve_once("500 Internal Server Error", r#"{"error":"boom"}"#);
        let dir = temp_dir("reload-500");
        let cfg = write_test_cfg(&dir, addr);
        let err = notify_server_reload(&cfg).expect_err("500 应报错");
        assert!(err.starts_with("通知本地服务重载失败："), "err={err}");
        assert!(err.contains("500") && err.contains("boom"), "err={err}");
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_reload_notice_appends_note_and_marks_failure() {
        let (ok_msg, ok_err) =
            with_reload_notice("已保存".into(), Ok("已通知本地服务重载，立即生效"));
        assert_eq!(ok_msg, "已保存；已通知本地服务重载，立即生效");
        assert!(!ok_err);
        let (down_msg, down_err) =
            with_reload_notice("已保存".into(), Ok("本地服务未运行，下次启动生效"));
        assert_eq!(down_msg, "已保存；本地服务未运行，下次启动生效");
        assert!(!down_err);
        let (err_msg, is_err) = with_reload_notice(
            "已保存".into(),
            Err("通知本地服务重载失败：HTTP 500：boom".into()),
        );
        assert_eq!(
            err_msg,
            "已保存；已写入文件，但通知本地服务重载失败：HTTP 500：boom（可点「重载配置」重试）"
        );
        assert!(is_err);
    }
}
