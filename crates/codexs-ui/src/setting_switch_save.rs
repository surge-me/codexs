//! 用户设置布尔开关的点击即保存。
//!
//! 只把被点击的键相对磁盘基线写入，保留其它尚未保存的表单改动。

use crate::actions::{self, SettingKind, SettingRow};
use crate::app::{App, TaskMessage};
use crate::pages::backup_text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingSwitchChange {
    pub key: String,
    pub label: String,
    pub value: bool,
    pub previous: bool,
}

pub(crate) fn bool_value(rows: &[SettingRow], key: &str) -> Option<bool> {
    rows.iter().find_map(|row| {
        if row.key != key {
            return None;
        }
        match row.kind {
            SettingKind::Bool(value) => Some(value),
            _ => None,
        }
    })
}

pub(crate) fn set_bool(rows: &mut [SettingRow], key: &str, value: bool) -> bool {
    let Some(row) = rows.iter_mut().find(|row| row.key == key) else {
        return false;
    };
    let SettingKind::Bool(slot) = &mut row.kind else {
        return false;
    };
    *slot = value;
    true
}

pub(crate) fn set_or_insert_bool(rows: &mut Vec<SettingRow>, key: &str, value: bool) {
    if !set_bool(rows, key, value) {
        rows.push(SettingRow {
            key: key.to_string(),
            kind: SettingKind::Bool(value),
        });
    }
}

pub(crate) fn rows_for_single_switch(
    base: &[SettingRow],
    change: &SettingSwitchChange,
) -> Vec<SettingRow> {
    let mut rows = base.to_vec();
    set_or_insert_bool(&mut rows, &change.key, change.value);
    rows
}

pub(crate) fn apply_saved_bool(
    current: &mut Vec<SettingRow>,
    baseline: &mut Vec<SettingRow>,
    key: &str,
    value: bool,
) {
    set_or_insert_bool(current, key, value);
    set_or_insert_bool(baseline, key, value);
}

impl App {
    pub(crate) fn save_setting_switch(&mut self, ctx: &egui::Context, change: SettingSwitchChange) {
        if self.busy.is_some() {
            return;
        }
        if let Some(error) = self.settings_error.as_deref() {
            self.set_banner(
                ctx,
                format!("设置文件当前读取失败，已禁止保存以免覆盖原文件：{error}"),
                true,
            );
            return;
        }
        let base = self.settings_baseline.clone();
        let previous = change.previous;
        let save_rows = rows_for_single_switch(&base, &change);
        let cfg = self.cfg.clone();
        let busy = format!("保存「{}」", change.label);
        self.busy = Some(busy);
        self.spawn_task(ctx, move || {
            match actions::save_setting_rows(&cfg, &base, &save_rows) {
                Ok((backup, text)) => {
                    let base_message = format!(
                        "「{}」已{}并立即写入（备份：{}）",
                        change.label,
                        if change.value { "开启" } else { "关闭" },
                        backup_text(backup.as_ref())
                    );
                    let (message, is_error) = crate::reload_notice::with_reload_notice(
                        base_message,
                        actions::notify_server_reload(&cfg),
                    );
                    let merged = crate::pages_settings::parse_setting_rows_from_text(&text);
                    TaskMessage {
                        message,
                        is_error,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            let Ok(merged) = merged else { return };
                            app.settings_error = None;
                            let saved = bool_value(&merged, &change.key).unwrap_or(change.value);
                            if let Ok(rows) = &mut app.settings_rows {
                                apply_saved_bool(
                                    rows,
                                    &mut app.settings_baseline,
                                    &change.key,
                                    saved,
                                );
                            } else {
                                set_or_insert_bool(&mut app.settings_baseline, &change.key, saved);
                            }
                            app.settings_dirty = app
                                .settings_rows
                                .as_ref()
                                .is_ok_and(|rows| *rows != app.settings_baseline);
                        })),
                    }
                }
                Err(e) => {
                    let label = change.label.clone();
                    TaskMessage {
                        message: format!("切换「{label}」失败：{e}"),
                        is_error: true,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            if let Ok(rows) = &mut app.settings_rows {
                                set_or_insert_bool(rows, &change.key, previous);
                            }
                            app.settings_dirty = app
                                .settings_rows
                                .as_ref()
                                .is_ok_and(|rows| *rows != app.settings_baseline);
                        })),
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<SettingRow> {
        vec![
            SettingRow {
                key: "voice_enabled".to_string(),
                kind: SettingKind::Bool(false),
            },
            SettingRow {
                key: "display".to_string(),
                kind: SettingKind::Text("unsaved".to_string()),
            },
        ]
    }

    #[test]
    fn single_switch_rows_keep_other_unsaved_edits_out() {
        let base = rows();
        let mut current = base.clone();
        current[1].kind = SettingKind::Text("edited".to_string());
        let change = SettingSwitchChange {
            key: "voice_enabled".to_string(),
            label: "语音功能".to_string(),
            value: true,
            previous: false,
        };

        let save_rows = rows_for_single_switch(&base, &change);

        assert_eq!(bool_value(&save_rows, "voice_enabled"), Some(true));
        assert_eq!(save_rows[1], base[1]);
        assert_eq!(current[1].kind, SettingKind::Text("edited".to_string()));
    }

    #[test]
    fn missing_baseline_row_is_saved_as_one_new_bool() {
        let base = rows();
        let change = SettingSwitchChange {
            key: "new_custom_switch".to_string(),
            label: "新开关".to_string(),
            value: true,
            previous: false,
        };

        let save_rows = rows_for_single_switch(&base, &change);

        assert_eq!(bool_value(&save_rows, "new_custom_switch"), Some(true));
        assert_eq!(save_rows.len(), base.len() + 1);
    }

    #[test]
    fn saved_bool_preserves_other_unsaved_edits_and_updates_only_target_baseline() {
        let mut baseline = rows();
        let mut current = baseline.clone();
        current[0].kind = SettingKind::Bool(true);
        current[1].kind = SettingKind::Text("edited".to_string());

        apply_saved_bool(&mut current, &mut baseline, "voice_enabled", true);

        assert_eq!(bool_value(&baseline, "voice_enabled"), Some(true));
        assert_eq!(baseline[1], rows()[1]);
        assert_eq!(current[1].kind, SettingKind::Text("edited".to_string()));
        assert_ne!(current, baseline);
    }
}
