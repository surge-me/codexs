//! 备份辅助：同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`（本地时间），供 ctl 与 server 复用。
//!
//! 由 `codexs-ctl/src/files.rs` 原样迁入 core（TASK-242）：同一秒内重复备份不覆盖已有备份，
//! 依次尝试 `<stamp>-1`、`<stamp>-2` …；文件不存在返回 `Ok(None)`（新建文件无需备份）；
//! `copy` 失败清理半成品并返回带路径的 I/O 错误。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::error::{CodexsError, Result};

/// 备份时间戳（本地时间，`YYYYMMDD-HHMMSS`）。
pub fn backup_stamp(dt: DateTime<Local>) -> String {
    dt.format("%Y%m%d-%H%M%S").to_string()
}

/// 同目录备份路径：`<file>.bak-<stamp>`。
pub fn backup_path_with_stamp(path: &Path, stamp: &str) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bak_name = format!("{file_name}.bak-{stamp}");
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(bak_name),
        _ => PathBuf::from(bak_name),
    }
}

/// 备份已有文件；文件不存在时返回 `Ok(None)`（新建文件无需备份）。
///
/// 备份文件用 `create_new` 原子占位，同一秒内重复备份不覆盖已有备份（依次尝试 `<stamp>-1`、`<stamp>-2` …），
/// 并发备份也不会撞名；复制失败清理半成品备份并返回带路径的 I/O 错误。
pub fn backup_file(path: &Path) -> Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let stamp = backup_stamp(Local::now());
    let mut n = 0u32;
    loop {
        let suffix = if n == 0 {
            stamp.clone()
        } else {
            format!("{stamp}-{n}")
        };
        let bak = backup_path_with_stamp(path, &suffix);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&bak)
        {
            Ok(mut dest) => {
                let copied = std::fs::File::open(path)
                    .and_then(|mut source| std::io::copy(&mut source, &mut dest));
                if let Err(source) = copied {
                    // 复制失败（如半写）不留下半成品备份。
                    drop(dest);
                    let _ = std::fs::remove_file(&bak);
                    return Err(CodexsError::Io { path: bak, source });
                }
                drop(dest);
                if let Ok(meta) = std::fs::metadata(path) {
                    let _ = std::fs::set_permissions(&bak, meta.permissions());
                }
                return Ok(Some(bak));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(source) => return Err(CodexsError::Io { path: bak, source }),
        }
    }
}

/// 先备份（若存在）再原子写文本；返回备份路径（若有）。
pub fn write_with_backup(path: &Path, contents: &str) -> Result<Option<PathBuf>> {
    let bak = backup_file(path)?;
    CodexsError::write_atomic(path, contents)?;
    Ok(bak)
}
