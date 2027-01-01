//! 客户端配置页渲染（自 `pages_overview.rs` 原样迁出，TASK-270 起改 4 张 `ff_ui` 卡片）。

use egui::{ComboBox, Label, RichText, Ui};

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::codex_switch_save::{CodexSwitchChange, CodexSwitchSection};
use crate::desktop_switches::show_desktop_switches;
use crate::feature_labels::KNOWN_FEATURE_KEYS;
use crate::ff_ui;
use crate::pages_codex::{CODEX_SAVE_BUSY, feature_label, plugin_label};
use crate::pages_diag::backup_text;
use crate::theme;

impl App {
    pub(crate) fn show_codex(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let busy = self.busy.is_some();
        let ctx = ui.ctx().clone();
        let mut switch_change: Option<CodexSwitchChange> = None;
        let path_text = actions::display_path(&actions::codex_config_path(&self.cfg));
        let path_tip = format!("Codex 配置文件完整路径：{path_text}");

        match &mut self.codex_form {
            Err(e) => {
                ff_ui::card(ui, &theme, theme::Icon::Gear, "基础", None, |ui| {
                    let desc = format!("读取 Codex 配置失败：{e}");
                    let tip_text = format!("读取 Codex 配置失败：{e}；可点右上角「重新加载」再试");
                    theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
                });
            }
            Ok(form) => {
                ff_ui::card(ui, &theme, theme::Icon::Gear, "基础", None, |ui| {
                    theme::row_tip(
                        ui,
                        &theme,
                        "配置文件",
                        "",
                        None,
                        &path_tip,
                        430.0,
                        |ui| {
                            let resp = ui
                                .add(Label::new(theme::mono_value(&theme, &path_text)).truncate());
                            theme::tip(resp, &theme, &path_tip);
                        },
                    );
                    let scalars: [(&str, &str, &str); 4] = [
                        ("模型提供方", "Codex 用哪个提供方发请求", "model_provider"),
                        ("模型", "Codex 使用的模型名称", "model"),
                        ("接口地址", "请求发往的地址", "openai_base_url"),
                        ("模型目录", "模型目录文件的路径", "model_catalog_json"),
                    ];
                    for (label, desc, key) in scalars {
                        let non_string = form.non_string_scalars.iter().any(|item| item == key);
                        let hint = if non_string {
                            format!("{key} · 原值不是字符串，留空保持原样")
                        } else {
                            key.to_string()
                        };
                        let value = match key {
                            "model_provider" => &mut form.model_provider,
                            "model" => &mut form.model,
                            "openai_base_url" => &mut form.openai_base_url,
                            _ => &mut form.model_catalog_json,
                        };
                        let field_tip =
                            format!("{label}（{key}）：{desc}；修改后点「保存配置」才会写入文件");
                        theme::row_tip(
                            ui,
                            &theme,
                            label,
                            desc,
                            Some(&hint),
                            &field_tip,
                            330.0,
                            |ui| {
                                let resp = ui
                                    .add_enabled_ui(!busy, |ui| {
                                        theme::text_input(
                                            ui,
                                            &theme,
                                            value,
                                            310.0,
                                            "",
                                            false,
                                            ("codex", key),
                                        )
                                    })
                                    .inner;
                                theme::tip(resp, &theme, &field_tip);
                            },
                        );
                    }
                });

                if let Some(change) = show_desktop_switches(ui, &theme, form, busy) {
                    switch_change = Some(change);
                }

                let feature_badge = format!("{} 项", form.features.len());
                ff_ui::card(
                    ui,
                    &theme,
                    theme::Icon::List,
                    "客户端功能开关",
                    Some((feature_badge.as_str(), theme::ff::CANOPY)),
                    |ui| {
                        if form.features.is_empty() {
                            theme::row(
                                ui,
                                &theme,
                                "暂无功能开关",
                                "config.toml 里没有 [features] 配置",
                                None,
                                0.0,
                                |_| (),
                            );
                        }
                        let mut remove_idx: Option<usize> = None;
                        for (idx, (name, enabled)) in form.features.iter_mut().enumerate() {
                            let name_text = name.clone();
                            let known = feature_label(&name_text);
                            let (label, desc, hint) = match known {
                                Some((label, desc)) => (
                                    label.to_string(),
                                    desc.to_string(),
                                    format!("config.toml [features] · {name_text}"),
                                ),
                                None => (
                                    name_text.clone(),
                                    "config.toml [features]".to_string(),
                                    String::new(),
                                ),
                            };
                            let hint_opt = (!hint.is_empty()).then_some(hint.as_str());
                            let switch_tip = match known {
                                Some(_) => format!(
                                    "开启/关闭“{label}”：{desc}；切换后立即写入文件，重启 Codex 生效"
                                ),
                                None => format!(
                                    "开启/关闭 {label}：config.toml [features] 里的开关；切换后立即写入文件，重启 Codex 生效"
                                ),
                            };
                            let base_tip = format!(
                                "{label}：{desc}；右侧开关切换后立即写入文件，重启 Codex 生效"
                            );
                            let left_tip = theme::compose_row_tip(&base_tip, hint_opt, "");
                            let delete_tip = format!(
                                "从 config.toml 的 [features] 删除 {name_text}；点「保存配置」后写入文件"
                            );
                            theme::row_custom(
                                ui,
                                &theme,
                                120.0,
                                |ui| {
                                    feature_switch_label(
                                        ui,
                                        &theme,
                                        known.is_some(),
                                        &label,
                                        &left_tip,
                                    )
                                },
                                |ui| {
                                    let before = *enabled;
                                    let resp = ui
                                        .add_enabled_ui(!busy, |ui| {
                                            theme::toggle_switch_salted(
                                                ui,
                                                enabled,
                                                &theme,
                                                name_text.as_str(),
                                            )
                                        })
                                        .inner;
                                    let changed = resp.changed();
                                    theme::tip(resp, &theme, &switch_tip);
                                    if changed {
                                        switch_change = Some(CodexSwitchChange {
                                            section: CodexSwitchSection::Feature,
                                            key: name_text.clone(),
                                            value: !before,
                                            label: label.clone(),
                                            previous: Some(before),
                                        });
                                    }
                                    let del = ui
                                        .add_enabled_ui(!busy, |ui| {
                                            theme::button(
                                                ui,
                                                &theme,
                                                "删除",
                                                theme::ButtonKind::TextDanger,
                                            )
                                        })
                                        .inner;
                                    let del = theme::tip(del, &theme, &delete_tip);
                                    if del.clicked() {
                                        remove_idx = Some(idx);
                                    }
                                },
                            );
                        }
                        if let Some(idx) = remove_idx {
                            form.features.remove(idx);
                        }
                        feature_add_row(ui, &theme, form, busy);
                    },
                );

                let plugin_badge = format!("{} 项", form.plugins.len());
                ff_ui::card(
                    ui,
                    &theme,
                    theme::Icon::Plug,
                    "插件",
                    Some((plugin_badge.as_str(), theme::ff::CANOPY)),
                    |ui| {
                        if form.plugins.is_empty() {
                            theme::row(
                                ui,
                                &theme,
                                "暂无插件",
                                "config.toml 里没有 [plugins] 配置",
                                None,
                                0.0,
                                |_| (),
                            );
                        }
                        for (name, enabled) in form.plugins.iter_mut() {
                            let label = plugin_label(name);
                            let hint = name.clone();
                            let plugin_tip = format!(
                                "开启/关闭插件“{label}”（{hint}）；切换后立即写入文件，重启 Codex 生效"
                            );
                            theme::row_tip(
                                ui,
                                &theme,
                                &label,
                                "",
                                Some(&hint),
                                &plugin_tip,
                                64.0,
                                |ui| {
                                    let before = *enabled;
                                    let resp = ui
                                        .add_enabled_ui(!busy, |ui| {
                                            theme::toggle_switch_salted(
                                                ui,
                                                enabled,
                                                &theme,
                                                hint.as_str(),
                                            )
                                        })
                                        .inner;
                                    let changed = resp.changed();
                                    theme::tip(resp, &theme, &plugin_tip);
                                    if changed {
                                        switch_change = Some(CodexSwitchChange {
                                            section: CodexSwitchSection::Plugin,
                                            key: hint.clone(),
                                            value: !before,
                                            label: label.clone(),
                                            previous: Some(before),
                                        });
                                    }
                                },
                            );
                        }
                    },
                );
            }
        }
        if let Some(change) = switch_change {
            self.save_codex_switch(&ctx, change);
        }
    }

    pub(crate) fn save_codex_from_form(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let form = match &self.codex_form {
            Ok(form) => form.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存 Codex 配置失败：{e}"), true);
                return;
            }
        };
        let base = self.baselines.codex_form.clone();
        let cfg = self.cfg.clone();
        let cfg_after = cfg.clone();
        self.busy = Some(CODEX_SAVE_BUSY.to_string());
        self.spawn_task(ctx, move || {
            match actions::save_codex_form(&cfg, &base, &form) {
                Ok(backup) => TaskMessage {
                    message: format!(
                        "已保存 Codex 配置（备份：{}）；重启 Codex 生效",
                        backup_text(backup.as_ref())
                    ),
                    is_error: false,
                    clears_busy: true,
                    apply: Some(Box::new(move |app: &mut App| {
                        app.reload_codex_forms(&cfg_after, true, false)
                    })),
                },
                Err(e) => TaskMessage {
                    message: format!("保存 Codex 配置失败：{e}"),
                    is_error: true,
                    clears_busy: true,
                    apply: None,
                },
            }
        });
    }
}

/// 功能开关行左列：已知键画 14 半粗中文名，未知键画 13 等宽键名；说明与键名只进悬停 tip，不画行内小字。
fn feature_switch_label(
    ui: &mut Ui,
    theme: &theme::Theme,
    known: bool,
    label: &str,
    tip_text: &str,
) {
    let title = if known {
        theme::bold(label, 14.0, theme.ink)
    } else {
        RichText::new(label).monospace().size(13.0).color(theme.ink)
    };
    let resp = ui.add(Label::new(title).wrap());
    theme::tip(resp, theme, tip_text);
}

/// 「添加功能开关」行：从 `KNOWN_FEATURE_KEYS` 里挑一个尚未出现在表单中的键，以开启状态加入。
fn feature_add_row(ui: &mut Ui, theme: &theme::Theme, form: &mut actions::CodexForm, busy: bool) {
    let candidates: Vec<&'static str> = KNOWN_FEATURE_KEYS
        .iter()
        .copied()
        .filter(|key| !form.features.iter().any(|(name, _)| name == key))
        .collect();
    let empty = candidates.is_empty();
    let selected_text = if empty {
        "全部已知键都已添加"
    } else {
        "选择要添加的功能开关…"
    };
    let tip_text = "从内置功能开关清单选择一个尚未在 config.toml [features] 里的键；选中后以开启状态加入表单，点「保存配置」后写入文件，重启 Codex 生效";
    let mut picked: Option<&'static str> = None;
    theme::row_tip(
        ui,
        theme,
        "添加功能开关",
        "从内置功能开关清单里添加一个 [features] 键",
        None,
        tip_text,
        300.0,
        |ui| {
            ui.add_enabled_ui(!busy && !empty, |ui| {
                let resp = ComboBox::from_id_salt("codex-feature-add")
                    .width(280.0)
                    .truncate()
                    .selected_text(RichText::new(selected_text).size(13.0).color(theme.ink))
                    .icon(|ui, rect, visuals, _open| {
                        let icon_rect =
                            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0));
                        theme::paint_icon(
                            ui.painter(),
                            icon_rect,
                            theme::Icon::ChevronDown,
                            visuals.fg_stroke.color,
                        );
                    })
                    .show_ui(ui, |ui| {
                        for key in &candidates {
                            let text = match feature_label(key) {
                                Some((label, _)) => format!("{label}（{key}）"),
                                None => (*key).to_string(),
                            };
                            if ui.selectable_label(false, text).clicked() {
                                picked = Some(*key);
                            }
                        }
                    });
                theme::tip(resp.response, theme, tip_text);
            });
        },
    );
    if let Some(key) = picked {
        form.features.push((key.to_string(), true));
    }
}
