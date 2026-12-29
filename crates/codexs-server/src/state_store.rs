//! 服务端状态文件读写：损坏/不可读/含将被丢弃内容的文件在写回前先备份并记 `state_file_backup` 事件。
//!
//! 备份命名与 `codexs_core::backup` 一致：同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`，
//! 同秒冲突依次加 `-1`、`-2`；备份失败则不写盘并返回 500。

use std::path::{Path, PathBuf};

use codexs_core::config::CodexsConfig;
use codexs_core::error::CodexsError;
use serde_json::{Map, Value};

use crate::state::{HandlerError, LogSink, RequestLog};

/// 状态文件写回前备份的日志事件名（WARN 级）。
pub const EVENT_STATE_FILE_BACKUP: &str = "state_file_backup";

/// 个性化增强同步成功事件名（INFO 级）。
pub const EVENT_ENHANCE_SYNCED: &str = "enhance_personalization_synced";

/// 个性化增强同步失败事件名（WARN 级）。
pub const EVENT_ENHANCE_FAILED: &str = "enhance_personalization_failed";

/// 进程级日志行写锁：主 `AppState.log` 与备份事件各自打开的 `LogSink` 句柄共用，避免并发写行交错。
pub static LOG_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 取进程级日志写锁（忽略毒化）。
pub fn lock_log() -> std::sync::MutexGuard<'static, ()> {
    LOG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 读取状态文件时发现的问题；`Some` 表示写回前必须先备份原文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadIssue {
    Unreadable(String),
    Corrupt(String),
    Lossy(String),
}

impl LoadIssue {
    pub fn reason(&self) -> String {
        match self {
            LoadIssue::Unreadable(detail) => format!("读取失败（{detail}）"),
            LoadIssue::Corrupt(detail) => format!("JSON 损坏（{detail}）"),
            LoadIssue::Lossy(detail) => format!("含将被丢弃的内容：{detail}"),
        }
    }
}

/// 日志文件级别是否为 WARN（`LogSink::write` 用）。
pub fn is_file_warn_event(event: &str) -> bool {
    event == crate::state::EVENT_AUTO_RELOAD_FAILED
        || event == EVENT_STATE_FILE_BACKUP
        || event == EVENT_ENHANCE_FAILED
}

/// 控制台人类可读行级别是否为 WARN（`state::human_line` 用）。
pub fn is_console_warn_event(event: &str) -> bool {
    event == crate::state::EVENT_UNMODELED || is_file_warn_event(event)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 备份已有文件到同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`；文件不存在返回 `Ok(None)`。
///
/// 委托 `codexs_core::backup::backup_file`（TASK-242 从 ctl 迁入 core，命名与同秒冲突规则一致）。
pub fn backup_file(path: &Path) -> std::result::Result<Option<PathBuf>, CodexsError> {
    codexs_core::backup::backup_file(path)
}

/// 读 JSON：缺失 `(None, None)`；IO 错（非 NotFound）`Unreadable`；解析失败 `Corrupt`。
pub fn load_json(path: &Path) -> (Option<Value>, Option<LoadIssue>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (None, None),
        Err(error) => return (None, Some(LoadIssue::Unreadable(error.to_string()))),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => (Some(value), None),
        Err(error) => (None, Some(LoadIssue::Corrupt(error.to_string()))),
    }
}

/// 读顶层为对象的 JSON；根节点非对象记 `Corrupt`。
pub fn load_json_object(path: &Path) -> (Option<Map<String, Value>>, Option<LoadIssue>) {
    let (value, issue) = load_json(path);
    if issue.is_some() {
        return (None, issue);
    }
    match value {
        Some(Value::Object(map)) => (Some(map), None),
        Some(_) => (
            None,
            Some(LoadIssue::Corrupt("根节点不是 JSON 对象".to_string())),
        ),
        None => (None, None),
    }
}

/// 标记 Lossy（已有 issue 不覆盖）。
pub fn flag_lossy(issue: &mut Option<LoadIssue>, reason: impl Into<String>) {
    if issue.is_none() {
        *issue = Some(LoadIssue::Lossy(reason.into()));
    }
}

/// 对象含 `known` 之外的键则标 Lossy（已有 issue 不覆盖）。
pub fn flag_unknown_keys(
    issue: &mut Option<LoadIssue>,
    doc: &Map<String, Value>,
    known: &[&str],
    what: &str,
) {
    if issue.is_some() {
        return;
    }
    let unknown: Vec<&str> = doc
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        flag_lossy(issue, format!("{what}未知键：{}", unknown.join(", ")));
    }
}

/// `doc[key]` 存在但不满足 `ok` 则标 Lossy（已有 issue 不覆盖）。
pub fn flag_wrong_type(
    issue: &mut Option<LoadIssue>,
    doc: &Map<String, Value>,
    key: &str,
    ok: fn(&Value) -> bool,
    expect: &str,
) {
    if issue.is_some() {
        return;
    }
    if let Some(value) = doc.get(key)
        && !ok(value)
    {
        flag_lossy(issue, format!("{key} 应为{expect}"));
    }
}

/// `doc[key]` 存在且不是数组则标 Lossy（已有 issue 不覆盖）。
pub fn flag_not_array(issue: &mut Option<LoadIssue>, doc: &Map<String, Value>, key: &str) {
    flag_wrong_type(issue, doc, key, |v: &Value| v.is_array(), "数组");
}

/// `doc[key]` 存在且不是对象则标 Lossy（已有 issue 不覆盖）。
pub fn flag_not_object(issue: &mut Option<LoadIssue>, doc: &Map<String, Value>, key: &str) {
    flag_wrong_type(issue, doc, key, |v: &Value| v.is_object(), "对象");
}

/// `doc[key]` 存在且不是 u64 则标 Lossy（已有 issue 不覆盖）。
pub fn flag_not_u64(issue: &mut Option<LoadIssue>, doc: &Map<String, Value>, key: &str) {
    flag_wrong_type(
        issue,
        doc,
        key,
        |v: &Value| v.as_u64().is_some(),
        "无符号整数",
    );
}

fn log_backup(cfg: &CodexsConfig, path: &Path, issue: &LoadIssue, backup: &Path) {
    let detail = format!(
        "file={} reason={} backup={}",
        file_name(path),
        issue.reason(),
        file_name(backup)
    );
    log_event(cfg, EVENT_STATE_FILE_BACKUP, detail);
}

/// 写一条非请求日志事件（打开 `LogSink` 失败时 `eprintln!` 兜底，不静默）。
pub fn log_event(cfg: &CodexsConfig, event: &str, detail: String) {
    let entry = RequestLog::event(event, Some(detail));
    match LogSink::open(&cfg.log.file, &cfg.log.level) {
        Ok(sink) => sink.write(&entry),
        Err(error) => eprintln!(
            "[state_store] 打开日志 {} 失败：{error}；{} {}",
            cfg.log.file.display(),
            entry.event,
            entry.detail.as_deref().unwrap_or("")
        ),
    }
}

/// 写文本：`issue` 为 `Some` 时先备份并记事件；备份失败返回 500 且不写盘。
pub fn write_state(
    cfg: &CodexsConfig,
    path: &Path,
    text: &str,
    issue: Option<&LoadIssue>,
) -> Result<Option<PathBuf>, HandlerError> {
    let backup = match issue {
        None => None,
        Some(issue) => {
            let backup = backup_file(path).map_err(|error| {
                HandlerError::internal(format!(
                    "{} 备份失败，未覆盖原文件：{error}",
                    file_name(path)
                ))
            })?;
            if let Some(backup_path) = &backup {
                log_backup(cfg, path, issue, backup_path);
            }
            backup
        }
    };
    CodexsError::write_atomic(path, text).map_err(|error| {
        HandlerError::internal(format!("保存 {} 失败：{error}", path.display()))
    })?;
    Ok(backup)
}

/// 序列化 pretty JSON（末尾换行）后按 [`write_state`] 写回。
pub fn write_json<T: serde::Serialize>(
    cfg: &CodexsConfig,
    path: &Path,
    value: &T,
    issue: Option<&LoadIssue>,
) -> Result<Option<PathBuf>, HandlerError> {
    let mut text = serde_json::to_string_pretty(value).map_err(|error| {
        HandlerError::internal(format!("序列化 {} 失败：{error}", path.display()))
    })?;
    text.push('\n');
    write_state(cfg, path, &text, issue)
}
