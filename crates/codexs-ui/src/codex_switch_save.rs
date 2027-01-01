//! Codex `config.toml` 布尔开关的点击即保存。
//!
//! 只把被点击的一个键相对磁盘基线写入，保留同一表单里尚未保存的文本编辑。

use crate::actions::{self, CodexForm};
use crate::app::{App, TaskMessage};
use crate::pages::backup_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodexSwitchSection {
    Desktop,
    Feature,
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodexSwitchChange {
    pub section: CodexSwitchSection,
    pub key: String,
    pub value: bool,
    pub label: String,
    pub previous: Option<bool>,
}

fn entries_mut(form: &mut CodexForm, section: CodexSwitchSection) -> &mut Vec<(String, bool)> {
    match section {
        CodexSwitchSection::Desktop => &mut form.desktop,
        CodexSwitchSection::Feature => &mut form.features,
        CodexSwitchSection::Plugin => &mut form.plugins,
    }
}

#[cfg(test)]
fn entries(form: &CodexForm, section: CodexSwitchSection) -> &[(String, bool)] {
    match section {
        CodexSwitchSection::Desktop => &form.desktop,
        CodexSwitchSection::Feature => &form.features,
        CodexSwitchSection::Plugin => &form.plugins,
    }
}

#[cfg(test)]
pub(crate) fn toggle_value(
    form: &CodexForm,
    section: CodexSwitchSection,
    key: &str,
) -> Option<bool> {
    entries(form, section)
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| *value)
}

pub(crate) fn set_toggle(
    form: &mut CodexForm,
    section: CodexSwitchSection,
    key: &str,
    value: bool,
) {
    match entries_mut(form, section)
        .iter_mut()
        .find(|(name, _)| name == key)
    {
        Some((_, slot)) => *slot = value,
        None => entries_mut(form, section).push((key.to_string(), value)),
    }
}

pub(crate) fn remove_toggle(form: &mut CodexForm, section: CodexSwitchSection, key: &str) {
    entries_mut(form, section).retain(|(name, _)| name != key);
}

pub(crate) fn form_for_single_toggle(base: &CodexForm, change: &CodexSwitchChange) -> CodexForm {
    let mut form = base.clone();
    set_toggle(&mut form, change.section, &change.key, change.value);
    form
}

fn restore_explicit(form: &mut CodexForm, change: &CodexSwitchChange, previous: Option<bool>) {
    match previous {
        Some(value) => set_toggle(form, change.section, &change.key, value),
        None => remove_toggle(form, change.section, &change.key),
    }
}

impl App {
    pub(crate) fn save_codex_switch(&mut self, ctx: &egui::Context, change: CodexSwitchChange) {
        if self.busy.is_some() {
            return;
        }
        let base = self.baselines.codex_form.clone();
        let previous = change.previous;
        let save_form = form_for_single_toggle(&base, &change);
        let cfg = self.cfg.clone();
        let busy = format!("保存「{}」", change.label);
        self.busy = Some(busy);
        self.spawn_task(ctx, move || {
            match actions::save_codex_form(&cfg, &base, &save_form) {
                Ok(backup) => TaskMessage {
                    message: format!(
                        "「{}」已{}并立即写入（备份：{}）；重启 Codex 后生效",
                        change.label,
                        if change.value { "开启" } else { "关闭" },
                        backup_text(backup.as_ref())
                    ),
                    is_error: false,
                    clears_busy: true,
                    apply: Some(Box::new(move |app: &mut App| {
                        if let Ok(form) = &mut app.codex_form {
                            set_toggle(form, change.section, &change.key, change.value);
                        }
                        set_toggle(
                            &mut app.baselines.codex_form,
                            change.section,
                            &change.key,
                            change.value,
                        );
                    })),
                },
                Err(e) => {
                    let label = change.label.clone();
                    TaskMessage {
                        message: format!("切换「{label}」失败：{e}"),
                        is_error: true,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            if let Ok(form) = &mut app.codex_form {
                                restore_explicit(form, &change, previous);
                            }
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

    fn base_form() -> CodexForm {
        CodexForm {
            model: "disk-model".to_string(),
            desktop: vec![("show-full-url".to_string(), false)],
            features: vec![("memories".to_string(), false)],
            plugins: vec![("browser@openai-bundled".to_string(), true)],
            ..CodexForm::default()
        }
    }

    #[test]
    fn single_toggle_form_keeps_other_unsaved_edits_out() {
        let base = base_form();
        let mut current = base.clone();
        current.model = "unsaved-model".to_string();
        let change = CodexSwitchChange {
            section: CodexSwitchSection::Desktop,
            key: "show-full-url".to_string(),
            value: true,
            label: "显示完整网址".to_string(),
            previous: Some(false),
        };

        let save_form = form_for_single_toggle(&base, &change);

        assert_eq!(save_form.model, "disk-model");
        assert_eq!(
            toggle_value(&save_form, change.section, &change.key),
            Some(true)
        );
        assert_eq!(current.model, "unsaved-model");
    }

    #[test]
    fn restore_explicit_removes_default_only_toggle() {
        let mut form = base_form();
        let change = CodexSwitchChange {
            section: CodexSwitchSection::Feature,
            key: "wake_on_agent_messages".to_string(),
            value: true,
            label: "代理消息唤醒".to_string(),
            previous: None,
        };
        set_toggle(&mut form, change.section, &change.key, true);

        restore_explicit(&mut form, &change, None);

        assert_eq!(toggle_value(&form, change.section, &change.key), None);
        assert!(form.features.iter().all(|(key, _)| key != &change.key));
    }

    #[test]
    fn set_toggle_updates_existing_key_without_duplicates() {
        let mut form = base_form();
        set_toggle(
            &mut form,
            CodexSwitchSection::Plugin,
            "browser@openai-bundled",
            false,
        );

        assert_eq!(form.plugins.len(), 1);
        assert_eq!(
            toggle_value(&form, CodexSwitchSection::Plugin, "browser@openai-bundled"),
            Some(false)
        );
    }

    #[test]
    fn failed_toggle_restores_unsaved_new_feature_row() {
        let mut form = base_form();
        set_toggle(
            &mut form,
            CodexSwitchSection::Feature,
            "wake_on_agent_messages",
            true,
        );
        let change = CodexSwitchChange {
            section: CodexSwitchSection::Feature,
            key: "wake_on_agent_messages".to_string(),
            value: false,
            label: "代理消息唤醒".to_string(),
            previous: Some(true),
        };
        set_toggle(&mut form, change.section, &change.key, false);

        restore_explicit(&mut form, &change, change.previous);

        assert_eq!(
            toggle_value(&form, CodexSwitchSection::Feature, &change.key),
            Some(true)
        );
    }
}
