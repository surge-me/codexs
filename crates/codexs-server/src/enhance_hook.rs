//! 增强设置挂钩：用户设置/个性化文档写盘后同步到 `codex_home/AGENTS.md` 两个托管块。
//!
//! 口径见 `docs/specs/enhanced-settings.md`：同步成功且内容有变化记
//! `enhance_personalization_synced`（INFO，detail `target=<名> backup=<名|无>`）；
//! 失败记 `enhance_personalization_failed`（WARN，detail 原样）。
//! 不吞错、不影响 HTTP 200：用户设置已保存，状态与错误在 admin/UI 可见。

use std::path::Path;

use codexs_core::config::CodexsConfig;
use codexs_core::enhance;

use crate::state_store::{EVENT_ENHANCE_FAILED, EVENT_ENHANCE_SYNCED, log_event};

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 在用户设置/个性化文档写盘后调用：把个性化与压缩续接同步到 `codex_home/AGENTS.md`。
pub fn sync_after_change(cfg: &CodexsConfig) {
    match enhance::sync_all(cfg) {
        Ok(report) => {
            if report.changed {
                let backup = report
                    .backup
                    .as_deref()
                    .map(file_name)
                    .unwrap_or_else(|| "无".to_string());
                let detail = format!("target={} backup={backup}", file_name(&report.target));
                log_event(cfg, EVENT_ENHANCE_SYNCED, detail);
            }
        }
        Err(error) => log_event(cfg, EVENT_ENHANCE_FAILED, error),
    }
}
