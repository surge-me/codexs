//! 个性化增强控制台：查看状态、手动同步、开关、预览正文与守护补同步。
//!
//! 口径见 `docs/specs/enhanced-settings.md`：读写都委托 `codexs_core::enhance`；
//! 写 `codex_home/AGENTS.md` 前先备份再原子写，无变化不写不备份，失败带原因返回不吞错。

use codexs_core::config::CodexsConfig;
use codexs_core::enhance::{
    SyncReport, continuity_status, render_personalization_instruction, response_presentation_mode,
    set_continuity_enabled, set_personalization_enabled, status as core_status, sync_all,
};
use serde_json::{Map, Value};

/// 设置页个性化文档文件名（位于 `data.dir` 下，与 `codexs_core::enhance` 同步读取的一致）。
const PERSONALIZATION_FILE: &str = "fake_personalization.json";

fn load_optional_object(path: &std::path::Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("读取 {} 失败：{error}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{} 顶层不是 JSON 对象", path.display())),
    }
}

fn format_report(report: &SyncReport, include_continuity: bool) -> String {
    let target = report.target.display();
    if !report.changed {
        return format!("增强设置已同步，无需改动（目标：{target}）");
    }
    let mut parts = vec![if report.block_applied {
        "已写入个性化托管块".to_string()
    } else {
        "已移除个性化托管块".to_string()
    }];
    if include_continuity || report.continuity_applied {
        parts.push(if report.continuity_applied {
            "已写入压缩续接托管块".to_string()
        } else {
            "已移除压缩续接托管块".to_string()
        });
    }
    let mut out = format!("{}：{target}", parts.join("，"));
    if let Some(backup) = &report.backup {
        out.push_str(&format!("\n备份：{}", backup.display()));
    }
    out
}

/// 状态摘要（人话多行）；问题体现在文字里，不返回 `Err`。
pub fn status(cfg: &CodexsConfig) -> String {
    let st = core_status(cfg);
    let cont = continuity_status(cfg);
    let mut lines = vec![
        format!(
            "个性化增强：{}",
            if st.enabled { "已启用" } else { "已关闭" }
        ),
        format!("目标文件：{}", st.target_path.display()),
        format!("实际写入：{}", st.resolved_path.display()),
        format!(
            "托管块：{}",
            if st.block_present {
                "存在"
            } else {
                "不存在"
            }
        ),
        format!("同步状态：{}", if st.in_sync { "已同步" } else { "未同步" }),
        match &st.instruction {
            Some(text) => format!("注入指令：有（{} 行）", text.lines().count()),
            None => "注入指令：无".to_string(),
        },
        format!(
            "压缩续接：{}",
            if cont.enabled {
                "已启用"
            } else {
                "已关闭"
            }
        ),
        format!(
            "续接块：{}",
            if cont.block_present {
                "存在"
            } else {
                "不存在"
            }
        ),
        format!(
            "续接同步：{}",
            if cont.in_sync {
                "已同步"
            } else {
                "未同步"
            }
        ),
    ];
    if let Some(error) = &st.state_error {
        lines.push(format!("状态文件错误：{error}"));
    }
    if let Some(error) = &st.doc_error {
        lines.push(format!("个性化文档错误：{error}"));
    }
    if let Some(error) = &st.error {
        lines.push(format!("错误：{error}"));
    }
    if let Some(error) = &cont.state_error {
        lines.push(format!("续接状态文件错误：{error}"));
    }
    if let Some(error) = &cont.error {
        lines.push(format!("续接错误：{error}"));
    }
    lines.join("\n")
}

/// 立即同步两个托管块到 `codex_home/AGENTS.md`。
pub fn sync(cfg: &CodexsConfig) -> Result<String, String> {
    let report = sync_all(cfg)?;
    Ok(format_report(&report, true))
}

/// 启用/关闭个性化增强并立即同步。
pub fn set_enabled(cfg: &CodexsConfig, enabled: bool) -> Result<String, String> {
    let (report, notice) = set_personalization_enabled(cfg, enabled)?;
    let mut lines = vec![if enabled {
        "已启用个性化增强".to_string()
    } else {
        "已关闭个性化增强".to_string()
    }];
    if let Some(notice) = notice {
        lines.push(notice);
    }
    lines.push(format_report(&report, false));
    Ok(lines.join("\n"))
}

fn set_continuity(cfg: &CodexsConfig, enabled: bool) -> Result<String, String> {
    let (report, notice) = set_continuity_enabled(cfg, enabled)?;
    let mut lines = vec![if enabled {
        "已启用压缩续接".to_string()
    } else {
        "已关闭压缩续接".to_string()
    }];
    if let Some(notice) = notice {
        lines.push(notice);
    }
    lines.push(format_report(&report, true));
    Ok(lines.join("\n"))
}

/// 启用压缩续接并立即同步。
pub fn continuity_on(cfg: &CodexsConfig) -> Result<String, String> {
    set_continuity(cfg, true)
}

/// 关闭压缩续接并立即同步。
pub fn continuity_off(cfg: &CodexsConfig) -> Result<String, String> {
    set_continuity(cfg, false)
}

/// 预览将写入托管块的正文；全默认时返回「当前个性化设置为默认，无需注入」。
pub fn preview(cfg: &CodexsConfig) -> Result<String, String> {
    let doc = load_optional_object(&cfg.data.dir.join(PERSONALIZATION_FILE))?;
    let settings = load_optional_object(&cfg.data.user_settings)?;
    let mode = response_presentation_mode(&doc, &settings);
    match render_personalization_instruction(&doc, Some(mode.as_str())) {
        Some(body) => Ok(body),
        None => Ok("当前个性化设置为默认，无需注入".to_string()),
    }
}

/// 守护补同步：任一块启用且未同步且无错误时同步并返回提示；有错误返回 `Err`；否则 `Ok(None)`。
pub fn guard_tick(cfg: &CodexsConfig) -> Result<Option<String>, String> {
    let st = core_status(cfg);
    if let Some(error) = st.error.or(st.state_error).or(st.doc_error) {
        return Err(error);
    }
    let cont = continuity_status(cfg);
    if let Some(error) = cont.error.or(cont.state_error) {
        return Err(error);
    }
    let personalization_due = st.enabled && !st.in_sync;
    let continuity_due = cont.enabled && !cont.in_sync;
    if !personalization_due && !continuity_due {
        return Ok(None);
    }
    let report = sync_all(cfg)?;
    if !report.changed {
        return Ok(None);
    }
    Ok(Some(format_report(&report, true)))
}
