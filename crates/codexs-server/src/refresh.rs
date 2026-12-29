//! 数据文件变更自动刷新：每次取运行时快照前比对 6 个数据/配置文件的 `(mtime, len)`，
//! 有变化才整体重载 `RuntimeData`；加载失败保留旧快照，同一组失败指纹在冷却期内不重试不重记日志，
//! 冷却期过后静默重试一次（失败只更新时刻，不重复记 `auto_reload_failed`）。

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use codexs_core::config::CodexsConfig;

use crate::state::{
    AppState, EVENT_AUTO_RELOAD, EVENT_AUTO_RELOAD_FAILED, RequestLog, RuntimeData,
};

/// 同一组失败指纹的静默重试冷却期（生产 10s；测试缩短以便验证冷却期行为）。
#[cfg(not(test))]
pub const FAILED_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
#[cfg(test)]
pub const FAILED_RETRY_COOLDOWN: Duration = Duration::from_secs(1);

/// 单个文件的变更指纹：修改时间 + 文件长度；文件不存在时两者皆 `None`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    modified: Option<SystemTime>,
    len: Option<u64>,
}

impl FileStamp {
    pub fn capture(path: &Path) -> Self {
        match std::fs::metadata(path) {
            Ok(meta) => Self {
                modified: meta.modified().ok(),
                len: Some(meta.len()),
            },
            Err(_) => Self {
                modified: None,
                len: None,
            },
        }
    }
}

/// 6 个文件的 stamps：4 个数据文件 + 路由清单 + 档位目录（`RuntimeData::load` 都会解析）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataStamps {
    pub account: FileStamp,
    pub user_settings: FileStamp,
    pub statsig_snapshot: FileStamp,
    pub services: FileStamp,
    pub routes_manifest: FileStamp,
    pub plans_catalog: FileStamp,
}

impl DataStamps {
    pub fn capture(cfg: &CodexsConfig) -> Self {
        Self {
            account: FileStamp::capture(&cfg.data.account),
            user_settings: FileStamp::capture(&cfg.data.user_settings),
            statsig_snapshot: FileStamp::capture(&cfg.data.statsig_snapshot),
            services: FileStamp::capture(&cfg.data.services),
            routes_manifest: FileStamp::capture(&cfg.routes.manifest),
            plans_catalog: FileStamp::capture(&cfg.plans.catalog),
        }
    }

    /// 变化的文件名（取路径 basename，便于日志直接定位磁盘文件）。
    pub fn changed_files(&self, cfg: &CodexsConfig, other: &Self) -> Vec<String> {
        let mut names = Vec::new();
        if self.account != other.account {
            names.push(file_label(&cfg.data.account, "account"));
        }
        if self.user_settings != other.user_settings {
            names.push(file_label(&cfg.data.user_settings, "user_settings"));
        }
        if self.statsig_snapshot != other.statsig_snapshot {
            names.push(file_label(&cfg.data.statsig_snapshot, "statsig_snapshot"));
        }
        if self.services != other.services {
            names.push(file_label(&cfg.data.services, "services"));
        }
        if self.routes_manifest != other.routes_manifest {
            names.push(file_label(&cfg.routes.manifest, "routes_manifest"));
        }
        if self.plans_catalog != other.plans_catalog {
            names.push(file_label(&cfg.plans.catalog, "plans_catalog"));
        }
        names
    }
}

fn file_label(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(fallback)
        .to_string()
}

/// 最近一次失败重载的指纹与时刻（用于冷却期内抑制重试与日志）。
#[derive(Debug, Clone, Copy)]
pub struct FailedStamp {
    pub stamps: DataStamps,
    pub at: Instant,
}

impl FailedStamp {
    /// 同一组失败指纹且仍在冷却期内时返回 `true`。
    fn in_cooldown(&self, stamps: DataStamps, now: Instant) -> bool {
        self.stamps == stamps && now.saturating_duration_since(self.at) < FAILED_RETRY_COOLDOWN
    }
}

/// `AppState` 保存的 stamps：当前快照对应的 stamps 与最近一次失败的指纹/时刻。
#[derive(Debug, Clone, Copy)]
pub struct StampsState {
    pub current: DataStamps,
    pub failed: Option<FailedStamp>,
}

impl StampsState {
    pub fn initial(cfg: &CodexsConfig) -> Self {
        Self {
            current: DataStamps::capture(cfg),
            failed: None,
        }
    }
}

fn snapshot(state: &AppState) -> Arc<RuntimeData> {
    state
        .runtime
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// `AppState::runtime()` 的实现：stamps 一致直接返回现有快照；失败指纹冷却期内同样直接返回；
/// 其余情况取写锁复查后整体重载（成功替换快照并记 `auto_reload`，失败保留旧快照并记录失败指纹）。
pub fn runtime_with_auto_reload(state: &AppState) -> Arc<RuntimeData> {
    let observed = DataStamps::capture(&state.config);
    {
        let stamps = state.stamps.lock().unwrap_or_else(|e| e.into_inner());
        let suppressed = stamps
            .failed
            .is_some_and(|failed| failed.in_cooldown(observed, Instant::now()));
        if stamps.current == observed || suppressed {
            drop(stamps);
            return snapshot(state);
        }
    }

    let mut guard = state.runtime.write().unwrap_or_else(|e| e.into_inner());
    let recheck = DataStamps::capture(&state.config);
    let previous = {
        let stamps = state.stamps.lock().unwrap_or_else(|e| e.into_inner());
        let suppressed = stamps
            .failed
            .is_some_and(|failed| failed.in_cooldown(recheck, Instant::now()));
        if stamps.current == recheck || suppressed {
            drop(stamps);
            return guard.clone();
        }
        stamps.current
    };

    match RuntimeData::load(&state.config) {
        Ok(fresh) => {
            let changed = previous.changed_files(&state.config, &recheck);
            *guard = Arc::new(fresh);
            state.clear_static_cache();
            {
                let mut stamps = state.stamps.lock().unwrap_or_else(|e| e.into_inner());
                stamps.current = recheck;
                stamps.failed = None;
            }
            let current = guard.clone();
            drop(guard);
            state.log_event(RequestLog::event(
                EVENT_AUTO_RELOAD,
                Some(format!("changed: {}", changed.join(","))),
            ));
            current
        }
        Err(err) => {
            let log_failure = {
                let mut stamps = state.stamps.lock().unwrap_or_else(|e| e.into_inner());
                let retry_same = stamps.failed.is_some_and(|failed| failed.stamps == recheck);
                stamps.failed = Some(FailedStamp {
                    stamps: recheck,
                    at: Instant::now(),
                });
                !retry_same
            };
            let current = guard.clone();
            drop(guard);
            if log_failure {
                state.log_event(RequestLog::event(
                    EVENT_AUTO_RELOAD_FAILED,
                    Some(format!("auto reload failed: {err}")),
                ));
            }
            current
        }
    }
}
