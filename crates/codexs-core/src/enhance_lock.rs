//! 个性化增强的跨进程同步锁（从 `enhance.rs` 拆出，守住单文件 ≤800 行）。
//!
//! server 挂钩 / admin / CLI / UI 守护共用同一把锁（`data.dir/.enhance_sync.lock`）；
//! Windows 下另一进程刚删除锁文件时 `create_new` 可能短暂报「拒绝访问」（os error 5），
//! 与「已存在」一样视为锁被占用，等待重试。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::CodexsConfig;

/// 跨进程同步互斥锁文件（位于 `data.dir` 下；持有进程异常退出超过阈值视为陈旧锁）。
pub(crate) const SYNC_LOCK_FILE: &str = ".enhance_sync.lock";
pub(crate) const SYNC_LOCK_STALE_SECS: u64 = 60;
/// 等锁上限：正式 5 秒；测试构建 600 毫秒，便于覆盖超时路径而不拖慢测试。
#[cfg(not(test))]
pub(crate) const SYNC_LOCK_WAIT: Duration = Duration::from_secs(5);
#[cfg(test)]
pub(crate) const SYNC_LOCK_WAIT: Duration = Duration::from_millis(600);

/// 同步锁守卫：离开作用域时删除锁文件。
pub(crate) struct SyncLock {
    path: PathBuf,
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 锁被占用类错误：已存在（含 Windows 删除挂起时的「拒绝访问」）。
pub(crate) fn lock_busy(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
    )
}

/// 用 `create_new` 原子占位获取同步锁；
/// 等锁超过 [`SYNC_LOCK_WAIT`] 报错，陈旧锁（修改时间超过 [`SYNC_LOCK_STALE_SECS`] 秒）清理后重试。
pub(crate) fn acquire_sync_lock(cfg: &CodexsConfig) -> Result<SyncLock, String> {
    let dir = &cfg.data.dir;
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("创建 {} 失败：{error}", dir.display()))?;
    let path = dir.join(SYNC_LOCK_FILE);
    let deadline = Instant::now() + SYNC_LOCK_WAIT;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(SyncLock { path }),
            Err(error) if lock_busy(&error) => {
                let stale = std::fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age.as_secs() >= SYNC_LOCK_STALE_SECS);
                // 陈旧锁清理成功立即重试；删除失败（被外部独占或 ACL 拒绝）走下面的超时与退避，避免空转。
                if stale && std::fs::remove_file(&path).is_ok() {
                    continue;
                }
                if Instant::now() >= deadline {
                    return Err(format!(
                        "等待同步锁 {} 超时（{} 秒），可能有其它进程正在同步，稍后重试",
                        path.display(),
                        SYNC_LOCK_WAIT.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return Err(format!("创建同步锁 {} 失败：{error}", path.display()));
            }
        }
    }
}
