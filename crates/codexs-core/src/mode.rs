//! 双模式 marker（`<data.dir>/mode.json`）与跨进程写锁（`<data.dir>/.mode.lock`）。
//!
//! 口径见 `docs/specs/dual-mode-routing.md` §2：`codexs-server` 只读、不加锁；`codexs-ui` 与 `codexs` CLI
//! 经 [`set_mode`] 持锁完成「读旧值 → 备份 → 原子写（`epoch + 1`）→ 释放锁」。锁用 `create_new` 原子占位，
//! 陈旧阈值 60 秒、等锁上限 5 秒；Windows 删除挂起导致的「拒绝访问」按占用处理并退避重试（与
//! `enhance_lock.rs` 的同步锁同型）。解析失败一律带原因返回，不用默认值掩盖。

use std::fmt;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::backup;
use crate::error::{CodexsError, Result};

/// marker 的固定 schema 值。
pub const MODE_SCHEMA: &str = "codexs.mode.v1";
/// marker 文件名（位于 `data.dir` 下）。
pub const MODE_FILE: &str = "mode.json";
/// 写锁文件名（位于 `data.dir` 下）。
pub const MODE_LOCK_FILE: &str = ".mode.lock";
/// 陈旧锁阈值（秒）：超过该时长未释放视为持有进程已异常退出。
pub const MODE_LOCK_STALE_SECS: u64 = 60;
/// `reason` 最大字符数（按 Unicode 标量计）。
pub const MODE_REASON_MAX_CHARS: usize = 120;

/// 等锁上限：正式 5 秒；测试构建 1 秒，便于覆盖超时路径而不拖慢测试。
#[cfg(not(test))]
pub const MODE_LOCK_WAIT: Duration = Duration::from_secs(5);
#[cfg(test)]
pub const MODE_LOCK_WAIT: Duration = Duration::from_millis(1000);

/// 运行模式；只有 `local` / `official` 两个取值，不存在 `auto`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Local,
    Official,
}

impl Mode {
    /// 稳定的小写字符串表示（写入 marker / 日志 / CLI 输出）。
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Local => "local",
            Mode::Official => "official",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mode {
    type Err = String;

    fn from_str(raw: &str) -> std::result::Result<Self, Self::Err> {
        match raw {
            "local" => Ok(Mode::Local),
            "official" => Ok(Mode::Official),
            other => Err(format!("非法模式 {other:?}（可选 local / official）")),
        }
    }
}

/// `mode.json` 的完整内容（未知键读取时忽略）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeFile {
    pub schema: String,
    pub mode: Mode,
    pub epoch: u64,
    pub updated_at: String,
    pub updated_by: String,
    pub reason: String,
}

/// [`read_mode`] 的结果：缺失 / 有效 / 非法（非法带原因，不吞错）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeRead {
    /// marker 文件不存在（向后兼容：视为 `local`）。
    Missing,
    /// marker 有效。
    Valid(ModeFile),
    /// marker 非法（读失败 / JSON 语法 / 字段类型 / schema / mode 取值），带原因。
    Invalid { reason: String },
}

impl ModeRead {
    /// 有效 marker 的模式；缺失或非法返回 `None`（调用方按规格保留最近有效，启动时回落 `local`）。
    pub fn mode(&self) -> Option<Mode> {
        match self {
            ModeRead::Valid(file) => Some(file.mode),
            ModeRead::Missing | ModeRead::Invalid { .. } => None,
        }
    }

    /// 缺失按 `local`；有效按 marker；非法也回落 `local`（仅用于启动无最近有效值与「缺失 → local」口径）。
    pub fn mode_or_local(&self) -> Mode {
        self.mode().unwrap_or(Mode::Local)
    }
}

/// `<data_dir>/mode.json`。
pub fn mode_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MODE_FILE)
}

/// `<data_dir>/.mode.lock`。
pub fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MODE_LOCK_FILE)
}

/// 读取并校验 marker；缺失返回 [`ModeRead::Missing`]，非法返回带原因的 [`ModeRead::Invalid`]。
pub fn read_mode(data_dir: &Path) -> ModeRead {
    let path = mode_path(data_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return ModeRead::Missing,
        Err(error) => {
            return ModeRead::Invalid {
                reason: format!("io: 读取 {} 失败：{error}", path.display()),
            };
        }
    };
    parse_mode_text(&text)
}

fn parse_mode_text(text: &str) -> ModeRead {
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            return ModeRead::Invalid {
                reason: format!("parse: {error}"),
            };
        }
    };
    let Some(object) = value.as_object() else {
        return ModeRead::Invalid {
            reason: "parse: 顶层不是 JSON 对象".to_string(),
        };
    };
    match object.get("schema") {
        Some(Value::String(schema)) if schema == MODE_SCHEMA => {}
        Some(Value::String(schema)) => {
            return ModeRead::Invalid {
                reason: format!("schema: 期望 {MODE_SCHEMA}，实际 {schema:?}"),
            };
        }
        Some(_) => {
            return ModeRead::Invalid {
                reason: format!("schema: 非字符串（期望 {MODE_SCHEMA}）"),
            };
        }
        None => {
            return ModeRead::Invalid {
                reason: format!("schema: 缺失（期望 {MODE_SCHEMA}）"),
            };
        }
    }
    match object.get("mode") {
        Some(Value::String(raw)) if raw == "local" || raw == "official" => {}
        Some(Value::String(raw)) => {
            return ModeRead::Invalid {
                reason: format!("mode: 非法取值 {raw:?}（可选 local / official）"),
            };
        }
        Some(_) => {
            return ModeRead::Invalid {
                reason: "mode: 非字符串".to_string(),
            };
        }
        None => {
            return ModeRead::Invalid {
                reason: "mode: 缺失".to_string(),
            };
        }
    }
    match serde_json::from_value::<ModeFile>(value) {
        Ok(file) => ModeRead::Valid(file),
        Err(error) => ModeRead::Invalid {
            reason: format!("parse: {error}"),
        },
    }
}

/// 切换模式：持 `.mode.lock` → 读旧值（缺失 `epoch = 0`）→ 备份旧文件并原子写新 marker（`epoch + 1`）→ 释放锁。
///
/// 旧 marker 非法时返回带原因的错且不覆盖；写失败（备份失败或原子写失败）不改动原文件。
pub fn set_mode(data_dir: &Path, target: Mode, actor: &str, reason: &str) -> Result<ModeFile> {
    let actor = actor.trim();
    if actor.is_empty() {
        return Err(CodexsError::Config("updated_by（actor）不能为空".into()));
    }
    if reason.chars().count() > MODE_REASON_MAX_CHARS {
        return Err(CodexsError::Config(format!(
            "reason 超过 {MODE_REASON_MAX_CHARS} 字"
        )));
    }
    std::fs::create_dir_all(data_dir).map_err(|source| CodexsError::Io {
        path: data_dir.to_path_buf(),
        source,
    })?;
    let _lock = acquire_mode_lock(data_dir)?;
    let path = mode_path(data_dir);
    let old_epoch = match read_mode(data_dir) {
        ModeRead::Missing => 0,
        ModeRead::Valid(file) => file.epoch,
        ModeRead::Invalid { reason } => {
            return Err(CodexsError::Message(format!(
                "现有 {} 非法（{reason}），拒绝覆盖",
                path.display()
            )));
        }
    };
    let epoch = old_epoch
        .checked_add(1)
        .ok_or_else(|| CodexsError::Message("mode.json 的 epoch 已溢出".to_string()))?;
    let new_file = ModeFile {
        schema: MODE_SCHEMA.to_string(),
        mode: target,
        epoch,
        updated_at: utc_now_rfc3339_millis(),
        updated_by: actor.to_string(),
        reason: reason.to_string(),
    };
    let json = serde_json::to_string_pretty(&new_file)
        .map_err(|error| CodexsError::Message(format!("序列化 mode.json 失败：{error}")))?;
    backup::write_with_backup(&path, &format!("{json}\n"))?;
    Ok(new_file)
}

fn utc_now_rfc3339_millis() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

struct ModeLock {
    path: PathBuf,
}

impl Drop for ModeLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 锁被占用类错误：已存在（含 Windows 删除挂起时的「拒绝访问」）。
fn lock_busy(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
    )
}

fn acquire_mode_lock(data_dir: &Path) -> Result<ModeLock> {
    let path = lock_path(data_dir);
    let deadline = Instant::now() + MODE_LOCK_WAIT;
    loop {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(ModeLock { path }),
            Err(error) if lock_busy(&error) => {
                let stale = std::fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age.as_secs() >= MODE_LOCK_STALE_SECS);
                // 陈旧锁清理成功立即重试；删除失败（被外部独占或 ACL 拒绝）走下面的超时与退避，避免空转。
                if stale && std::fs::remove_file(&path).is_ok() {
                    continue;
                }
                if Instant::now() >= deadline {
                    return Err(CodexsError::Message(format!(
                        "等待模式锁 {} 超时（{} 毫秒），可能有其它进程正在切换模式，稍后重试",
                        path.display(),
                        MODE_LOCK_WAIT.as_millis()
                    )));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return Err(CodexsError::Io {
                    path,
                    source: error,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;

    // 仅测试夹具清理只读属性（Windows 只读文件/备份）；非产品代码。
    #[allow(clippy::permissions_set_readonly_false)]
    fn clear_readonly(path: &Path) {
        if let Ok(meta) = fs::metadata(path) {
            if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
            if meta.is_dir() {
                if let Ok(entries) = fs::read_dir(path) {
                    for entry in entries.flatten() {
                        clear_readonly(&entry.path());
                    }
                }
            }
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("codexs-core-mode-{tag}-{pid}-{nanos}"));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            clear_readonly(&self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn count_backups(dir: &Path) -> usize {
        fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .filter(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with("mode.json.bak-")
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    struct ReadonlyGuard {
        path: PathBuf,
        is_dir: bool,
    }

    impl ReadonlyGuard {
        #[cfg(windows)]
        fn file(path: &Path) -> Self {
            set_readonly(path, true);
            Self {
                path: path.to_path_buf(),
                is_dir: false,
            }
        }

        #[cfg(not(windows))]
        fn dir(path: &Path) -> Self {
            set_readonly(path, true);
            Self {
                path: path.to_path_buf(),
                is_dir: true,
            }
        }
    }

    impl Drop for ReadonlyGuard {
        fn drop(&mut self) {
            if self.is_dir {
                clear_readonly(&self.path);
            } else {
                set_readonly(&self.path, false);
            }
        }
    }

    fn set_readonly(path: &Path, readonly: bool) {
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_readonly(readonly);
        fs::set_permissions(path, perms).unwrap();
    }

    #[test]
    fn missing_marker_maps_to_local() {
        let dir = TempDir::new("missing");
        let read = read_mode(dir.path());
        assert_eq!(read, ModeRead::Missing);
        assert_eq!(read.mode(), None);
        assert_eq!(read.mode_or_local(), Mode::Local);
        assert_eq!(mode_path(dir.path()), dir.path().join("mode.json"));
        assert_eq!(lock_path(dir.path()), dir.path().join(".mode.lock"));
    }

    #[test]
    fn invalid_markers_report_reasons() {
        let dir = TempDir::new("invalid");
        let path = mode_path(dir.path());
        for (content, needle) in [
            ("{not json", "parse"),
            ("[]", "parse"),
            (
                r#"{"schema":"other","mode":"local","epoch":1,"updated_at":"x","updated_by":"ui","reason":""}"#,
                "schema",
            ),
            (
                r#"{"schema":"codexs.mode.v1","mode":"auto","epoch":1,"updated_at":"x","updated_by":"ui","reason":""}"#,
                "mode",
            ),
            (
                r#"{"schema":"codexs.mode.v1","mode":"local","epoch":"one","updated_at":"x","updated_by":"ui","reason":""}"#,
                "parse",
            ),
            (
                r#"{"schema":"codexs.mode.v1","mode":"local","epoch":1}"#,
                "parse",
            ),
        ] {
            fs::write(&path, content).unwrap();
            match read_mode(dir.path()) {
                ModeRead::Invalid { reason } => {
                    assert!(reason.contains(needle), "content={content} reason={reason}");
                }
                other => panic!("content={content} 应为 Invalid，实际 {other:?}"),
            }
        }
    }

    #[test]
    fn unknown_keys_are_ignored_on_read() {
        let dir = TempDir::new("unknown-keys");
        let content = r#"{"schema":"codexs.mode.v1","mode":"official","epoch":3,"updated_at":"2026-12-29T00:00:00.000Z","updated_by":"ui","reason":"r","extra":true}"#;
        fs::write(mode_path(dir.path()), content).unwrap();
        match read_mode(dir.path()) {
            ModeRead::Valid(file) => {
                assert_eq!(file.mode, Mode::Official);
                assert_eq!(file.epoch, 3);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn mode_parses_and_displays() {
        assert_eq!("local".parse::<Mode>().unwrap(), Mode::Local);
        assert_eq!("official".parse::<Mode>().unwrap(), Mode::Official);
        assert!("auto".parse::<Mode>().is_err());
        assert_eq!(Mode::Official.to_string(), "official");
        assert_eq!(Mode::Local.as_str(), "local");
    }

    #[test]
    fn set_mode_writes_expected_fields_and_increments_epoch() {
        let dir = TempDir::new("set");
        let first = set_mode(dir.path(), Mode::Local, "cli", "user_switch").unwrap();
        assert_eq!(first.schema, MODE_SCHEMA);
        assert_eq!(first.mode, Mode::Local);
        assert_eq!(first.epoch, 1);
        assert_eq!(first.updated_by, "cli");
        assert_eq!(first.reason, "user_switch");
        assert_eq!(first.updated_at.len(), 24, "{}", first.updated_at);
        assert!(first.updated_at.ends_with('Z'), "{}", first.updated_at);
        match read_mode(dir.path()) {
            ModeRead::Valid(file) => assert_eq!(file, first),
            other => panic!("unexpected: {other:?}"),
        }
        let second = set_mode(dir.path(), Mode::Official, "ui", "switch").unwrap();
        assert_eq!(second.epoch, 2);
        assert_eq!(second.mode, Mode::Official);
    }

    #[test]
    fn overwrite_creates_backup_of_previous_marker() {
        let dir = TempDir::new("backup");
        let first = set_mode(dir.path(), Mode::Local, "cli", "one").unwrap();
        let old_text = fs::read_to_string(mode_path(dir.path())).unwrap();
        let second = set_mode(dir.path(), Mode::Official, "ui", "two").unwrap();
        assert_eq!(second.epoch, first.epoch + 1);
        let backups: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("mode.json.bak-"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "backups={backups:?}");
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), old_text);
    }

    #[test]
    fn concurrent_set_mode_serializes_and_increments_epoch() {
        let dir = TempDir::new("concurrent");
        let data = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|idx| {
                let data = data.clone();
                std::thread::spawn(move || {
                    let target = if idx % 2 == 0 {
                        Mode::Official
                    } else {
                        Mode::Local
                    };
                    set_mode(&data, target, "ui", &format!("t{idx}")).map(|file| file.epoch)
                })
            })
            .collect();
        let mut epochs: Vec<u64> = Vec::new();
        for handle in handles {
            epochs.push(handle.join().unwrap().expect("并发 set_mode 应成功"));
        }
        epochs.sort_unstable();
        assert_eq!(epochs, (1..=8).collect::<Vec<u64>>());
        match read_mode(dir.path()) {
            ModeRead::Valid(file) => assert_eq!(file.epoch, 8),
            other => panic!("unexpected: {other:?}"),
        }
        assert_eq!(count_backups(dir.path()), 7, "每次覆盖旧文件都应生成备份");
        assert!(!lock_path(dir.path()).exists(), "锁应在作用域结束后释放");
    }

    #[test]
    fn stale_lock_is_taken_over() {
        let dir = TempDir::new("stale");
        let lock = lock_path(dir.path());
        fs::write(&lock, b"stale").unwrap();
        let file = fs::File::options().write(true).open(&lock).unwrap();
        let old = SystemTime::now() - Duration::from_secs(MODE_LOCK_STALE_SECS + 60);
        file.set_modified(old).unwrap();
        drop(file);
        let file = set_mode(dir.path(), Mode::Official, "ui", "stale").unwrap();
        assert_eq!(file.epoch, 1);
        assert!(!lock.exists(), "陈旧锁被接管后应随守卫释放");
        match read_mode(dir.path()) {
            ModeRead::Valid(read) => assert_eq!(read.mode, Mode::Official),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn held_fresh_lock_times_out_and_keeps_mode() {
        let dir = TempDir::new("lock-timeout");
        set_mode(dir.path(), Mode::Local, "cli", "init").unwrap();
        let lock = lock_path(dir.path());
        fs::write(&lock, b"held").unwrap();
        let err = set_mode(dir.path(), Mode::Official, "cli", "switch").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("超时"), "unexpected message: {msg}");
        match read_mode(dir.path()) {
            ModeRead::Valid(file) => {
                assert_eq!(file.mode, Mode::Local);
                assert_eq!(file.epoch, 1);
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(lock.exists(), "外部持有的新鲜锁不应被删除");
    }

    #[test]
    fn write_failure_keeps_existing_mode() {
        let dir = TempDir::new("write-fail");
        let first = set_mode(dir.path(), Mode::Local, "cli", "init").unwrap();
        assert_eq!(first.epoch, 1);
        let path = mode_path(dir.path());
        #[cfg(windows)]
        let guard = ReadonlyGuard::file(&path);
        #[cfg(not(windows))]
        let guard = ReadonlyGuard::dir(dir.path());
        let err = set_mode(dir.path(), Mode::Official, "cli", "switch").unwrap_err();
        assert!(!err.to_string().is_empty());
        match read_mode(dir.path()) {
            ModeRead::Valid(file) => {
                assert_eq!(file.mode, Mode::Local);
                assert_eq!(file.epoch, 1);
            }
            other => panic!("原 mode.json 应保持有效且不变：{other:?}"),
        }
        drop(guard);
    }

    #[test]
    fn invalid_existing_marker_refuses_overwrite() {
        let dir = TempDir::new("invalid-refuse");
        let path = mode_path(dir.path());
        let corrupt = "{broken";
        fs::write(&path, corrupt).unwrap();
        let err = set_mode(dir.path(), Mode::Official, "cli", "x").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("非法"), "unexpected message: {msg}");
        assert_eq!(fs::read_to_string(&path).unwrap(), corrupt);
        assert_eq!(count_backups(dir.path()), 0);
    }

    #[test]
    fn actor_and_reason_are_validated() {
        let dir = TempDir::new("validate");
        assert!(set_mode(dir.path(), Mode::Local, "  ", "r").is_err());
        let too_long = "x".repeat(MODE_REASON_MAX_CHARS + 1);
        assert!(set_mode(dir.path(), Mode::Local, "cli", &too_long).is_err());
        let ok = "y".repeat(MODE_REASON_MAX_CHARS);
        assert!(set_mode(dir.path(), Mode::Local, "cli", &ok).is_ok());
    }
}
