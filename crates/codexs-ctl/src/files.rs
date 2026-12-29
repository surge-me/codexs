//! 文件层辅助：备份、原子写、hosts 条目判定、证书解析、Codex config.toml 点路径编辑。
//!
//! 所有会覆盖已有用户文件的写入都先调用 [`backup_file`]（同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`），
//! 再走 `CodexsError::write_atomic`（临时文件 + 替换）；备份失败则不写入。

use std::io::BufReader;
use std::path::{Component, Path, PathBuf};

use codexs_core::error::{CodexsError, Result};
use toml_edit::{InlineTable, Item, Table, Value};
use x509_parser::extensions::GeneralName;

// 备份函数（`backup_stamp` / `backup_path_with_stamp` / `backup_file` / `write_with_backup`）
// 已迁入 `codexs_core::backup`（TASK-242），此处保留同名再导出供 ctl / ui 继续使用。
pub use codexs_core::backup::{
    backup_file, backup_path_with_stamp, backup_stamp, write_with_backup,
};

/// 展开配置里的客户端路径占位符（`~` / `{system_root}`）。
///
/// 契约 §2 要求 `CodexsConfig` 展开这两类占位符；core 的 `resolve_paths` 目前只做相对路径拼接，
/// 因此 ctl 在消费 `client.hosts_file` / `client.codex_home` 时再补一次展开（已展开则原样返回）。
pub fn expand_client_path(path: &Path) -> PathBuf {
    let mut comps = path.components();
    while let Some(comp) = comps.next() {
        let Component::Normal(os) = comp else {
            continue;
        };
        let raw = if os == "~" {
            "~"
        } else if os == "{system_root}" {
            "{system_root}"
        } else {
            continue;
        };
        let Ok(mut base) = codexs_core::paths::expand(raw) else {
            return path.to_path_buf();
        };
        for rest in comps {
            base.push(rest.as_os_str());
        }
        return base;
    }
    path.to_path_buf()
}

/// hosts 必需条目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostsEntry {
    pub ip: &'static str,
    pub host: &'static str,
}

pub const REQUIRED_HOSTS: [HostsEntry; 3] = [
    HostsEntry {
        ip: "127.0.0.1",
        host: "ab.chatgpt.com",
    },
    HostsEntry {
        ip: "127.0.0.2",
        host: "chatgpt.com",
    },
    HostsEntry {
        ip: "127.0.0.2",
        host: "auth.openai.com",
    },
];

/// 判定某条 `ip host` 是否已在 hosts 文本中出现（忽略 `#` 注释、多空格、主机名大小写）。
pub fn hosts_entry_present(content: &str, entry: &HostsEntry) -> bool {
    content.lines().any(|line| {
        let code = line.split('#').next().unwrap_or("");
        let mut parts = code.split_whitespace();
        let Some(ip) = parts.next() else {
            return false;
        };
        ip == entry.ip && parts.any(|h| h.eq_ignore_ascii_case(entry.host))
    })
}

/// 返回 hosts 文本中缺失的必需条目（保持 [`REQUIRED_HOSTS`] 顺序）。
pub fn missing_hosts_entries(content: &str) -> Vec<HostsEntry> {
    REQUIRED_HOSTS
        .iter()
        .copied()
        .filter(|entry| !hosts_entry_present(content, entry))
        .collect()
}

/// 把缺失条目追加到 hosts 文本末尾；沿用原文换行风格（CRLF / LF）。
pub fn append_missing_hosts(content: &str, missing: &[HostsEntry]) -> String {
    if missing.is_empty() {
        return content.to_string();
    }
    let eol = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut out = content.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    for entry in missing {
        out.push_str(entry.ip);
        out.push(' ');
        out.push_str(entry.host);
        out.push_str(eol);
    }
    out
}

/// 证书摘要（PEM 解析后）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
    pub sans: Vec<String>,
}

/// 读取并解析 PEM 证书，返回主题、签发者、有效期（Unix 秒）与 SAN。
pub fn inspect_cert(path: &Path) -> Result<CertInfo> {
    let text = CodexsError::read_to_string(path)?;
    let mut reader = BufReader::new(text.as_bytes());
    let der = rustls_pemfile::certs(&mut reader)
        .next()
        .ok_or_else(|| {
            CodexsError::Message(format!(
                "证书文件不含 PEM CERTIFICATE 段：{}",
                path.display()
            ))
        })?
        .map_err(|e| CodexsError::Message(format!("PEM 解析失败 {}：{e}", path.display())))?;
    let (_, cert) = x509_parser::parse_x509_certificate(der.as_ref())
        .map_err(|e| CodexsError::Message(format!("X.509 解析失败 {}：{e}", path.display())))?;
    let mut sans = Vec::new();
    match cert.subject_alternative_name() {
        Ok(Some(ext)) => {
            for name in &ext.value.general_names {
                match name {
                    GeneralName::DNSName(dns) => sans.push((*dns).to_string()),
                    GeneralName::IPAddress(bytes) if bytes.len() == 4 => {
                        sans.push(format!(
                            "{}.{}.{}.{}",
                            bytes[0], bytes[1], bytes[2], bytes[3]
                        ));
                    }
                    _ => {}
                }
            }
        }
        Ok(None) => {}
        Err(e) => {
            return Err(CodexsError::Message(format!(
                "SAN 解析失败 {}：{e}",
                path.display()
            )));
        }
    }
    Ok(CertInfo {
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        not_before: cert.validity().not_before.timestamp(),
        not_after: cert.validity().not_after.timestamp(),
        sans,
    })
}

/// Unix 秒 → 人类可读 UTC 时间。
pub fn format_unix_ts(ts: i64) -> String {
    match chrono::DateTime::from_timestamp(ts, 0) {
        Some(dt) => dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        None => format!("时间戳 {ts}"),
    }
}

/// 把单行 JSONL 日志格式化为人类可读一行；非 JSON 行原样返回（不吞错）。
pub fn format_log_line(line: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return line.to_string();
    };
    let ts = v
        .get("ts")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-");
    let event = v
        .get("event")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-");
    let method = v.get("method").and_then(serde_json::Value::as_str);
    let host = v.get("host").and_then(serde_json::Value::as_str);
    let path = v.get("path").and_then(serde_json::Value::as_str);
    if let (Some(method), Some(host), Some(path)) = (method, host, path) {
        let status = v
            .get("status")
            .and_then(serde_json::Value::as_u64)
            .map(|s| s.to_string())
            .unwrap_or_else(|| "-".to_string());
        let duration = v
            .get("duration_ms")
            .and_then(serde_json::Value::as_u64)
            .map(|d| format!("{d}ms"))
            .unwrap_or_else(|| "-".to_string());
        let route = v
            .get("route_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        let handler = v
            .get("handler")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        let error = v
            .get("error_code")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        format!(
            "{ts} {event} {method} {host}{path} -> {status} {duration} route={route} handler={handler} error={error}"
        )
    } else {
        let mut parts = vec![format!("{ts} {event}")];
        if let Some(obj) = v.as_object() {
            for (key, value) in obj {
                if key == "ts" || key == "event" {
                    continue;
                }
                parts.push(format!("{key}={value}"));
            }
        }
        parts.join(" ")
    }
}

/// 点路径 KEY → 段列表（如 `features.memories` → `["features", "memories"]`）。
pub fn key_segments(key: &str) -> std::result::Result<Vec<String>, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err("KEY 不能为空".to_string());
    }
    let segs: Vec<String> = trimmed.split('.').map(|s| s.trim().to_string()).collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(format!("KEY 含空路径段：{key:?}"));
    }
    Ok(segs)
}

/// 解析命令行给出的 TOML 值字面量（字符串需带引号，如 `"gpt-5"`、`true`、`[1, 2]`）。
pub fn parse_toml_value(raw: &str) -> std::result::Result<Value, String> {
    raw.trim()
        .parse::<Value>()
        .map_err(|e| format!("TOML_VALUE 解析失败：{e}"))
}

/// 解析 TOML 文档（保留原格式的 `toml_edit` 文档）。
pub fn parse_toml_document(text: &str) -> std::result::Result<toml_edit::DocumentMut, String> {
    text.parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("TOML 解析失败：{e}"))
}

enum Lookup<'a> {
    Item(&'a Item),
    Value(&'a Value),
}

/// 按点路径读取并渲染 TOML 值；不存在返回 `None`。
pub fn get_toml_path(table: &Table, segs: &[String]) -> Option<String> {
    let found = lookup_path(table, segs)?;
    let rendered = match found {
        Lookup::Value(value) => value.to_string(),
        Lookup::Item(item) => item.to_string(),
    };
    Some(rendered.trim().to_string())
}

fn lookup_path<'a>(table: &'a Table, segs: &[String]) -> Option<Lookup<'a>> {
    let (first, rest) = segs.split_first()?;
    let item = table.get(first)?;
    if rest.is_empty() {
        return Some(match item {
            Item::Value(value) => Lookup::Value(value),
            other => Lookup::Item(other),
        });
    }
    match item {
        Item::Table(t) => lookup_path(t, rest),
        Item::Value(Value::InlineTable(it)) => lookup_inline(it, rest),
        _ => None,
    }
}

fn lookup_inline<'a>(table: &'a InlineTable, segs: &[String]) -> Option<Lookup<'a>> {
    let (first, rest) = segs.split_first()?;
    let value = table.get(first)?;
    if rest.is_empty() {
        return Some(Lookup::Value(value));
    }
    match value {
        Value::InlineTable(it) => lookup_inline(it, rest),
        _ => None,
    }
}

/// 按点路径设置 TOML 值；缺失的中间表自动创建，非表路径段报错。
pub fn set_toml_path(
    table: &mut Table,
    segs: &[String],
    value: Value,
) -> std::result::Result<(), String> {
    set_in_table(table, segs, value)
}

fn set_in_table(
    table: &mut Table,
    segs: &[String],
    value: Value,
) -> std::result::Result<(), String> {
    let (first, rest) = segs.split_first().ok_or_else(|| "KEY 为空".to_string())?;
    if rest.is_empty() {
        if let Some(Item::Value(old)) = table.get_mut(first.as_str()) {
            let mut new_value = value;
            *new_value.decor_mut() = old.decor().clone();
            *old = new_value;
        } else {
            table.insert(first, Item::Value(value));
        }
        return Ok(());
    }
    let item = table
        .entry(first.as_str())
        .or_insert_with(|| Item::Table(Table::new()));
    match item {
        Item::Table(t) => set_in_table(t, rest, value),
        Item::Value(Value::InlineTable(it)) => set_in_inline(it, rest, value),
        _ => Err(format!("路径段 {first:?} 不是表，无法设置子键")),
    }
}

fn set_in_inline(
    table: &mut InlineTable,
    segs: &[String],
    value: Value,
) -> std::result::Result<(), String> {
    let (first, rest) = segs.split_first().ok_or_else(|| "KEY 为空".to_string())?;
    if rest.is_empty() {
        if let Some(old) = table.get_mut(first.as_str()) {
            let mut new_value = value;
            *new_value.decor_mut() = old.decor().clone();
            *old = new_value;
        } else {
            table.insert(first.as_str(), value);
        }
        return Ok(());
    }
    let next = table
        .entry(first.as_str())
        .or_insert_with(|| Value::InlineTable(InlineTable::new()));
    match next {
        Value::InlineTable(it) => set_in_inline(it, rest, value),
        _ => Err(format!("路径段 {first:?} 不是表，无法设置子键")),
    }
}

/// 按点路径删除 TOML 键；命中返回 `true`。
pub fn remove_toml_path(table: &mut Table, segs: &[String]) -> bool {
    remove_in_table(table, segs)
}

fn remove_in_table(table: &mut Table, segs: &[String]) -> bool {
    let Some((first, rest)) = segs.split_first() else {
        return false;
    };
    if rest.is_empty() {
        return table.remove(first).is_some();
    }
    match table.get_mut(first) {
        Some(Item::Table(t)) => remove_in_table(t, rest),
        Some(Item::Value(Value::InlineTable(it))) => remove_in_inline(it, rest),
        _ => false,
    }
}

fn remove_in_inline(table: &mut InlineTable, segs: &[String]) -> bool {
    let Some((first, rest)) = segs.split_first() else {
        return false;
    };
    if rest.is_empty() {
        return table.remove(first).is_some();
    }
    match table.get_mut(first) {
        Some(Value::InlineTable(it)) => remove_in_inline(it, rest),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 Unix 纪元")
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("codexs-ctl-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("应能创建临时目录");
        dir
    }

    #[test]
    fn backup_path_appends_stamp_in_same_dir() {
        let nested = backup_path_with_stamp(Path::new("/tmp/data/hosts"), "20261225-041500");
        assert_eq!(nested, PathBuf::from("/tmp/data/hosts.bak-20261225-041500"));
        let rel = backup_path_with_stamp(Path::new("config.toml"), "20261225-041500");
        assert_eq!(rel, PathBuf::from("config.toml.bak-20261225-041500"));
    }

    #[test]
    fn backup_file_copies_original_and_skips_missing() {
        let dir = temp_dir("backup");
        let file = dir.join("hosts");
        fs::write(&file, "127.0.0.1 ab.chatgpt.com\n").expect("应能写入测试文件");
        let bak = backup_file(&file).expect("备份应成功").expect("应生成备份");
        assert_eq!(bak.parent(), Some(dir.as_path()));
        let name = bak
            .file_name()
            .expect("备份应有文件名")
            .to_string_lossy()
            .into_owned();
        assert!(
            name.starts_with("hosts.bak-"),
            "备份名应以 hosts.bak- 开头：{name}"
        );
        assert_eq!(name.len(), "hosts.bak-".len() + 15);
        assert_eq!(
            fs::read_to_string(&bak).expect("应能读备份"),
            "127.0.0.1 ab.chatgpt.com\n"
        );
        assert!(
            backup_file(&dir.join("missing"))
                .expect("缺失文件不应报错")
                .is_none()
        );
        fs::remove_dir_all(&dir).expect("应能清理临时目录");
    }

    #[test]
    fn write_with_backup_replaces_and_keeps_backup() {
        let dir = temp_dir("writebackup");
        let file = dir.join("data.txt");
        fs::write(&file, "old\n").expect("应能写入测试文件");
        let bak = write_with_backup(&file, "new\n")
            .expect("写入应成功")
            .expect("应生成备份");
        assert_eq!(fs::read_to_string(&file).expect("应能读新文件"), "new\n");
        assert_eq!(fs::read_to_string(&bak).expect("应能读备份"), "old\n");
        let fresh = dir.join("fresh.txt");
        assert!(
            write_with_backup(&fresh, "v1\n")
                .expect("新建应成功")
                .is_none()
        );
        assert_eq!(fs::read_to_string(&fresh).expect("应能读新文件"), "v1\n");
        fs::remove_dir_all(&dir).expect("应能清理临时目录");
    }

    #[test]
    fn hosts_entry_detection_handles_comments_and_multi_host_lines() {
        let content = "\
# codex local init
127.0.0.1\tab.chatgpt.com   # ab
127.0.0.2 chatgpt.com auth.openai.com
127.0.0.9 CHATGPT.COM.EVIL
";
        assert!(hosts_entry_present(content, &REQUIRED_HOSTS[0]));
        assert!(hosts_entry_present(content, &REQUIRED_HOSTS[1]));
        assert!(hosts_entry_present(content, &REQUIRED_HOSTS[2]));
        assert!(missing_hosts_entries(content).is_empty());

        let partial = "127.0.0.2 chatgpt.com\n# 127.0.0.1 ab.chatgpt.com\n";
        let missing = missing_hosts_entries(partial);
        assert_eq!(missing, vec![REQUIRED_HOSTS[0], REQUIRED_HOSTS[2]]);
    }

    #[test]
    fn hosts_entry_requires_matching_ip() {
        let content =
            "127.0.0.1 chatgpt.com\n127.0.0.2 ab.chatgpt.com\n127.0.0.2 auth.openai.com\n";
        let missing = missing_hosts_entries(content);
        assert_eq!(missing, vec![REQUIRED_HOSTS[0], REQUIRED_HOSTS[1]]);
    }

    #[test]
    fn append_missing_hosts_is_idempotent_and_keeps_crlf() {
        let content = "127.0.0.1 localhost\r\n";
        let missing = missing_hosts_entries(content);
        assert_eq!(missing.len(), 3);
        let updated = append_missing_hosts(content, &missing);
        assert!(updated.starts_with("127.0.0.1 localhost\r\n"));
        assert!(updated.contains("127.0.0.1 ab.chatgpt.com\r\n"));
        assert!(updated.contains("127.0.0.2 chatgpt.com\r\n"));
        assert!(updated.contains("127.0.0.2 auth.openai.com\r\n"));
        assert!(missing_hosts_entries(&updated).is_empty());

        let no_newline = "127.0.0.1 localhost";
        let missing2 = missing_hosts_entries(no_newline);
        let updated2 = append_missing_hosts(no_newline, &missing2);
        assert!(updated2.contains("localhost\n127.0.0.1 ab.chatgpt.com\n"));
        assert_eq!(append_missing_hosts(&updated2, &[]), updated2);
    }

    #[test]
    fn toml_path_helpers_edit_dotted_keys_and_keep_comments() {
        let src = "# top comment\nmodel = \"gpt-5\"\n\n[features]\n# keep me\nmemories = false\n";
        let mut doc = parse_toml_document(src).expect("应能解析 TOML");
        let segs = key_segments("features.memories").expect("KEY 应合法");
        assert_eq!(
            get_toml_path(doc.as_table(), &segs).as_deref(),
            Some("false")
        );
        let value = parse_toml_value("true").expect("true 应是合法 TOML 值");
        set_toml_path(doc.as_table_mut(), &segs, value).expect("设置应成功");
        let out = doc.to_string();
        assert!(out.contains("# top comment"));
        assert!(out.contains("# keep me"));
        assert_eq!(
            get_toml_path(doc.as_table(), &segs).as_deref(),
            Some("true")
        );

        let new_segs = key_segments("features.new_switch").expect("KEY 应合法");
        set_toml_path(
            doc.as_table_mut(),
            &new_segs,
            parse_toml_value("\"on\"").expect("字符串应是合法 TOML 值"),
        )
        .expect("设置应成功");
        assert_eq!(
            get_toml_path(doc.as_table(), &new_segs).as_deref(),
            Some("\"on\"")
        );

        let nested = key_segments("a.b.c").expect("KEY 应合法");
        set_toml_path(
            doc.as_table_mut(),
            &nested,
            parse_toml_value("7").expect("数字应是合法 TOML 值"),
        )
        .expect("嵌套设置应成功");
        assert_eq!(get_toml_path(doc.as_table(), &nested).as_deref(), Some("7"));

        assert!(remove_toml_path(doc.as_table_mut(), &new_segs));
        assert_eq!(get_toml_path(doc.as_table(), &new_segs), None);
        assert!(!remove_toml_path(doc.as_table_mut(), &new_segs));
        assert!(key_segments("a..b").is_err());
        assert!(key_segments("  ").is_err());
        assert!(parse_toml_value("not toml").is_err());
    }

    #[test]
    fn format_log_line_handles_request_and_non_json() {
        let line = r#"{"ts":"2026-12-25T04:00:00Z","event":"request","host":"chatgpt.com","method":"GET","path":"/backend-api/models","status":200,"duration_ms":12,"route_id":"models","handler":"models_catalog","error_code":null}"#;
        let rendered = format_log_line(line);
        assert!(rendered.contains("GET chatgpt.com/backend-api/models -> 200 12ms"));
        assert!(rendered.contains("route=models handler=models_catalog"));
        assert_eq!(format_log_line("not-json"), "not-json");
        let start = format_log_line(
            r#"{"ts":"2026-12-25T04:00:00Z","event":"server_start","detail":"boot"}"#,
        );
        assert!(start.contains("server_start"));
        assert!(start.contains("detail=\"boot\""));
    }

    #[test]
    fn expand_client_path_resolves_placeholders_when_available() {
        if let Some(home) = codexs_core::paths::home_dir() {
            let expanded = expand_client_path(Path::new("base/~/codex"));
            assert_eq!(expanded, home.join("codex"));
        }
        if std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("windir"))
            .is_some()
        {
            let expanded =
                expand_client_path(Path::new("base/{system_root}/System32/drivers/etc/hosts"));
            assert!(!expanded.to_string_lossy().contains("{system_root}"));
            assert!(expanded.ends_with("drivers/etc/hosts"));
        }
        assert_eq!(
            expand_client_path(Path::new("plain/hosts")),
            PathBuf::from("plain/hosts")
        );
    }

    #[test]
    fn inspect_cert_reads_subject_and_sans() {
        let dir = temp_dir("cert");
        let key = rcgen::KeyPair::generate().expect("应能生成测试私钥");
        let mut params = rcgen::CertificateParams::new(vec![
            "chatgpt.com".to_string(),
            "*.chatgpt.com".to_string(),
        ])
        .expect("SAN 应合法");
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "chatgpt.com");
        let cert = params.self_signed(&key).expect("应能自签测试证书");
        let path = dir.join("test.crt");
        fs::write(&path, cert.pem()).expect("应能写入测试证书");
        let info = inspect_cert(&path).expect("应能解析测试证书");
        assert!(
            info.subject.contains("chatgpt.com"),
            "subject={}",
            info.subject
        );
        assert!(info.sans.contains(&"chatgpt.com".to_string()));
        assert!(info.sans.contains(&"*.chatgpt.com".to_string()));
        assert!(info.not_after > info.not_before);
        fs::remove_dir_all(&dir).expect("应能清理临时目录");
    }
}
