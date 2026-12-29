//! 功能开关页：Codex 专属功能开关、具名配置开关、服务端功能开关、其余开关与切换动作。

mod server;

use std::collections::HashSet;
use std::sync::Arc;

use codexs_core::statsig::GateInfo;
use egui::{Align, Label, Layout, RichText, Ui};

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::feature_categories::{config_category, gate_entries};
use crate::feature_switches::{
    CONFIG_SWITCHES, ConfigSwitch, SERVER_SWITCHES, config_switch_value, server_switch_matches,
    set_config_switch,
};
use crate::ff_ui;
use crate::pages::backup_text;
use crate::theme;

pub(crate) use crate::feature_labels::{
    CODEX_GATE_NAMES, EXTRA_NAMED_GATES, GATE_LABELS, PREDICTION_GATE_ID, gate_label_for_id,
    named_gate_ids,
};
pub(crate) use server::{load_server_switches, show_server_switches};

/// 专属功能分组里的一行：额外具名 gate 或 33 条具名 gate。
struct CodexGateRow {
    category: &'static str,
    label: &'static str,
    desc: &'static str,
    hint: String,
    id: String,
    value: Option<bool>,
}
/// 开关悬停说明统一口径（不再重复每条功能的描述）。
const SWITCH_TIP: &str = "打开 / 关闭这个功能。改动会立即写入本地开关快照（自动备份），保存后自动通知本地服务重载，立即生效";
/// 专属功能分组下方的小字提醒。
const GROUP_NOTE: &str = "这些是 Codex 官方功能开关，不确定时保持默认即可";
/// 具名配置开关分组下方的小字提醒。
const CONFIG_NOTE: &str = "这些是 Codex 客户端的动态配置 / 层级配置开关，不确定时保持默认即可";
/// 具名配置开关分组常驻短句（≤30 字；完整口径 `CONFIG_NOTE` 进悬停 tip）。
const CONFIG_NOTE_SHORT: &str = "这些是动态 / 层级配置开关，不确定时保持默认即可";
/// 具名配置开关的稳定键：用于 `pending_switch` 去重与开关控件 salt。
fn config_switch_key(sw: &ConfigSwitch) -> String {
    format!("config:{}:{}", sw.config_key, sw.param)
}
/// 折叠区：与 `theme::collapsing` 同口径（默认收起），并把说明挂到折叠标题悬停 tip。
fn collapsing_tip(
    ui: &mut Ui,
    theme: &theme::Theme,
    salt: &str,
    title: &str,
    tip_text: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let title = RichText::new(title).size(13.0).color(theme.text_secondary);
    let resp = egui::CollapsingHeader::new(title)
        .id_salt(salt)
        .default_open(false)
        .show(ui, add_contents);
    theme::tip(resp.header_response, theme, tip_text);
}

impl App {
    pub(crate) fn show_features(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let query = self.gate_search.trim().to_ascii_lowercase();
        let snapshot = match &self.snapshot {
            None => {
                ff_ui::card(ui, &theme, theme::Icon::List, "功能开关", None, |ui| {
                    theme::row(
                        ui,
                        &theme,
                        "正在加载…",
                        "正在读取功能开关快照（约 7.7 MB），稍等片刻",
                        None,
                        0.0,
                        |_| (),
                    );
                });
                return;
            }
            Some(Err(e)) => {
                let desc = format!("无法加载功能开关快照：{e}");
                ff_ui::card(ui, &theme, theme::Icon::List, "功能开关", None, |ui| {
                    theme::row(ui, &theme, "读取失败", &desc, None, 0.0, |_| ());
                });
                return;
            }
            Some(Ok(snapshot)) => snapshot,
        };
        let total = snapshot.gate_count();
        let mut codex_rows: Vec<CodexGateRow> = Vec::new();
        for entry in gate_entries() {
            if !query.is_empty()
                && !entry.id.contains(&query)
                && !entry.hint.to_lowercase().contains(&query)
                && !entry.label.to_lowercase().contains(&query)
                && !entry.desc.to_lowercase().contains(&query)
            {
                continue;
            }
            let value = snapshot.gate(&entry.id).ok().map(|gate| gate.value);
            codex_rows.push(CodexGateRow {
                category: entry.category,
                label: entry.label,
                desc: entry.desc,
                hint: entry.hint,
                id: entry.id,
                value,
            });
        }
        let codex_ids: HashSet<String> = named_gate_ids().into_iter().collect();
        let all_others: Vec<GateInfo> = snapshot
            .all_gates()
            .into_iter()
            .filter(|gate| !codex_ids.contains(&gate.id))
            .collect();
        let others_total = all_others.len();
        let matched: Vec<GateInfo> = all_others
            .into_iter()
            .filter(|gate| query.is_empty() || gate.id.contains(&query))
            .collect();
        let matched_total = matched.len();
        let others: Vec<GateInfo> = matched.into_iter().take(300).collect();
        let config_rows: Vec<(usize, Result<bool, String>)> = CONFIG_SWITCHES
            .iter()
            .enumerate()
            .filter(|(_, sw)| {
                query.is_empty()
                    || sw.label.to_lowercase().contains(&query)
                    || sw.desc.to_lowercase().contains(&query)
                    || sw.config_key.to_ascii_lowercase().contains(&query)
                    || sw.param.to_ascii_lowercase().contains(&query)
            })
            .map(|(idx, sw)| (idx, config_switch_value(snapshot, sw)))
            .collect();
        let server_matched: Vec<usize> = SERVER_SWITCHES
            .iter()
            .enumerate()
            .filter(|(_, sw)| server_switch_matches(sw, &query))
            .map(|(idx, _)| idx)
            .collect();
        let pending_gate = self.pending_gate.clone();
        let pending_switch = self.pending_switch.clone();
        let pending_any = pending_gate.is_some() || pending_switch.is_some();

        ui.add_space(20.0);
        let search_w = (ui.available_width() - 92.0).max(200.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let search = theme::search_box(
                ui,
                &theme,
                &mut self.gate_search,
                "搜索功能名称、编号或配置项",
                search_w,
                "features",
            );
            theme::tip(
                search,
                &theme,
                "按中文名、原始名称、编号、配置键或服务端开关筛选；边输边过滤，不用按回车",
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = format!("共 {total} 项");
                let resp = ui.add(Label::new(
                    RichText::new(count).size(12.0).color(theme.text_weak),
                ));
                theme::tip(
                    resp,
                    &theme,
                    format!("当前功能开关快照里共有 {total} 项开关（含「高级：全部开关」）"),
                );
            });
        });

        let codex_badge = format!("{} 项", codex_rows.len());
        let mut pending: Option<(String, bool)> = None;
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::Shield,
            "Codex 专属功能",
            Some((codex_badge.as_str(), theme::ff::CANOPY)),
            |ui| {
                if codex_rows.is_empty() {
                    theme::row(
                        ui,
                        &theme,
                        "没有匹配的功能",
                        "换个关键词试试",
                        None,
                        0.0,
                        |_| (),
                    );
                }
                let mut current_category = "";
                for row in &codex_rows {
                    if row.category != current_category {
                        theme::subsection_header(ui, &theme, row.category);
                        current_category = row.category;
                    }
                    let (label, desc, id, value) =
                        (row.label, row.desc, row.id.as_str(), row.value);
                    let hint = row.hint.as_str();
                    let is_pending = pending_gate.as_deref() == Some(id);
                    let switch_tip = if is_pending {
                        format!("正在保存“{label}”的改动，完成后会自动更新，请不要重复点击")
                    } else if pending_any {
                        "正在保存上一个开关的改动，完成后再操作".to_string()
                    } else {
                        SWITCH_TIP.to_string()
                    };
                    theme::row_tip(
                        ui,
                        &theme,
                        label,
                        desc,
                        Some(hint),
                        SWITCH_TIP,
                        110.0,
                        |ui| match value {
                            Some(flag) => {
                                let mut on = flag;
                                let mut changed = false;
                                let resp = ui
                                    .add_enabled_ui(!pending_any, |ui| {
                                        let resp =
                                            theme::toggle_switch_salted(ui, &mut on, &theme, id);
                                        changed = resp.changed();
                                        resp
                                    })
                                    .inner;
                                theme::tip(resp, &theme, &switch_tip);
                                if changed {
                                    pending = Some((id.to_string(), on));
                                }
                                if is_pending {
                                    let note = ui.add(Label::new(
                                        RichText::new("保存中…").size(12.0).color(theme.text_weak),
                                    ));
                                    theme::tip(
                                        note,
                                        &theme,
                                        "正在把改动写入功能开关快照（先自动备份），稍等片刻",
                                    );
                                }
                            }
                            None => {
                                let resp = ui.add(Label::new(theme::weak(&theme, "快照缺失")));
                                theme::tip(
                                    resp,
                                    &theme,
                                    "这个开关在当前功能开关快照里找不到（可能是快照版本不匹配），无法在这里切换",
                                );
                            }
                        },
                    );
                }
                ui.add_space(10.0);
                let note = ui.add(Label::new(theme::weak(&theme, GROUP_NOTE)));
                theme::tip(
                    note,
                    &theme,
                    "这些是 Codex 官方功能开关；不确定作用时保持默认即可",
                );
            },
        );
        if let Some((id, value)) = pending {
            self.toggle_gate(&ctx, &id, value);
        }

        let config_badge = format!("{} 项", config_rows.len());
        let mut pending_config: Option<(usize, bool)> = None;
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::Sliders,
            "具名配置开关",
            Some((config_badge.as_str(), theme::ff::CANOPY)),
            |ui| {
                if config_rows.is_empty() {
                    theme::row(
                        ui,
                        &theme,
                        "没有匹配的功能",
                        "换个关键词试试",
                        None,
                        0.0,
                        |_| (),
                    );
                }
                let mut current_config_category = "";
                for (idx, value) in &config_rows {
                    let sw = &CONFIG_SWITCHES[*idx];
                    let category = config_category(sw.config_key);
                    if category != current_config_category {
                        theme::subsection_header(ui, &theme, category);
                        current_config_category = category;
                    }
                    let key = config_switch_key(sw);
                    let hint = format!("{} · {} · {}", sw.config_key, sw.param, sw.container.key());
                    let is_pending = pending_switch.as_deref() == Some(key.as_str());
                    let switch_tip = if is_pending {
                        format!(
                            "正在保存“{}”的改动，完成后会自动更新，请不要重复点击",
                            sw.label
                        )
                    } else if pending_any {
                        "正在保存上一个开关的改动，完成后再操作".to_string()
                    } else {
                        SWITCH_TIP.to_string()
                    };
                    theme::row_tip(
                        ui,
                        &theme,
                        sw.label,
                        sw.desc,
                        Some(&hint),
                        SWITCH_TIP,
                        110.0,
                        |ui| match value {
                            Ok(flag) => {
                                let mut on = *flag;
                                let mut changed = false;
                                let resp = ui
                                    .add_enabled_ui(!pending_any, |ui| {
                                        let resp = theme::toggle_switch_salted(
                                            ui,
                                            &mut on,
                                            &theme,
                                            key.as_str(),
                                        );
                                        changed = resp.changed();
                                        resp
                                    })
                                    .inner;
                                theme::tip(resp, &theme, &switch_tip);
                                if changed {
                                    pending_config = Some((*idx, on));
                                }
                                if is_pending {
                                    let note = ui.add(Label::new(
                                        RichText::new("保存中…").size(12.0).color(theme.text_weak),
                                    ));
                                    theme::tip(
                                        note,
                                        &theme,
                                        "正在把改动写入功能开关快照（先自动备份），稍等片刻",
                                    );
                                }
                            }
                            Err(e) => {
                                let resp = ui.add(Label::new(theme::weak(&theme, "快照缺失")));
                                theme::tip(
                                    resp,
                                    &theme,
                                    format!(
                                        "这个配置项在当前功能开关快照里找不到或不是布尔值：{e}"
                                    ),
                                );
                            }
                        },
                    );
                }
                ui.add_space(8.0);
                let note = ui.add(Label::new(theme::weak(&theme, CONFIG_NOTE_SHORT)));
                theme::tip(
                    note,
                    &theme,
                    format!("{CONFIG_NOTE}；不确定作用时保持默认即可"),
                );
            },
        );
        if let Some((idx, value)) = pending_config {
            self.toggle_config_switch(&ctx, idx, value);
        }

        show_server_switches(
            self,
            ui,
            &theme,
            &server_matched,
            pending_switch.as_deref(),
            pending_any,
        );

        let others_badge = format!("{others_total} 项");
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::List,
            "高级：全部开关",
            Some((others_badge.as_str(), theme::ff::CANOPY)),
            |ui| {
                if !query.is_empty() && matched_total > 0 {
                    let hint = format!("高级里有 {matched_total} 项匹配");
                    let resp = ui.add(Label::new(
                        RichText::new(hint.as_str())
                            .size(12.0)
                            .color(theme.text_secondary),
                    ));
                    theme::tip(
                        resp,
                        &theme,
                        "搜索命中了高级开关里的编号；点下方「高级：全部开关」展开查看",
                    );
                }
                let note = "Codex 客户端里其余的开关，只有编号没有名字；一般不需要动";
                let note_tip = "其他开关按编号列出，多为 Codex 客户端内部灰度开关；不确定作用时不要改动。改动同样写入功能开关快照（先自动备份），保存后自动通知本地服务重载，立即生效";
                let fold_tip = format!("{note}\n{note_tip}");
                collapsing_tip(
                    ui,
                    &theme,
                    "features-others",
                    "展开按编号查看全部开关",
                    &fold_tip,
                    |ui| {
                        if matched_total > others.len() {
                            let more = format!(
                                "共 {matched_total} 项，只显示前 {} 项；输入更精确的编号可缩小范围",
                                others.len()
                            );
                            theme::row_tip(ui, &theme, "提示", &more, None, &more, 0.0, |_| ());
                        }
                        if others.is_empty() {
                            theme::row(
                                ui,
                                &theme,
                                "没有匹配的开关",
                                "换个关键词试试",
                                None,
                                0.0,
                                |_| (),
                            );
                            return;
                        }
                        let mut pending: Option<(String, bool)> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("features-others")
                            .max_height(420.0)
                            .min_scrolled_height(420.0)
                            .auto_shrink([false, true])
                            .show_rows(ui, 44.0, others.len(), |ui, range| {
                                for gate in &others[range] {
                                    let is_pending =
                                        pending_gate.as_deref() == Some(gate.id.as_str());
                                    let mut on = gate.value;
                                    let tip_text = if is_pending {
                                        format!("正在保存开关 {} 的改动，完成后会自动更新", gate.id)
                                    } else if pending_any {
                                        "正在保存上一个开关的改动，完成后再操作".to_string()
                                    } else {
                                        SWITCH_TIP.to_string()
                                    };
                                    let note = is_pending.then_some("保存中…");
                                    let changed = theme::mono_switch_row(
                                        ui,
                                        &theme,
                                        &gate.id,
                                        &mut on,
                                        !pending_any,
                                        note,
                                        &tip_text,
                                    );
                                    if changed {
                                        pending = Some((gate.id.clone(), on));
                                    }
                                }
                            });
                        if let Some((id, value)) = pending {
                            self.toggle_gate(&ctx, &id, value);
                        }
                    },
                );
            },
        );
    }

    /// 进功能开关页/模型与接口页时重读磁盘快照，让外部（CLI/脚本）对快照的改动可见。
    pub(crate) fn spawn_snapshot_load(&mut self, ctx: &egui::Context) {
        self.snapshot = None;
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let snapshot = actions::load_snapshot(&cfg).map(Arc::new);
            TaskMessage::silent(move |app| app.snapshot = Some(snapshot))
        });
    }

    pub(crate) fn toggle_gate(&mut self, ctx: &egui::Context, id: &str, value: bool) {
        let label = gate_label_for_id(id);
        if self.pending_gate.is_some() || self.pending_switch.is_some() {
            return;
        }
        let (id, cfg) = (id.to_string(), self.cfg.clone());
        self.pending_gate = Some(id.clone());
        self.spawn_task(ctx, move || match actions::set_gate(&cfg, &id, value) {
            Ok((next, backup)) => {
                let backup = backup_text(backup.as_ref());
                let base = format!(
                    "「{label}」已{}（备份：{backup}）",
                    if value { "开启" } else { "关闭" }
                );
                let (message, is_error) = crate::reload_notice::with_reload_notice(
                    base,
                    actions::notify_server_reload(&cfg),
                );
                TaskMessage {
                    message,
                    is_error,
                    clears_busy: false,
                    apply: Some(Box::new(move |app: &mut App| {
                        app.snapshot = Some(Ok(Arc::new(next)));
                        app.pending_gate = None;
                    })),
                }
            }
            Err(e) => TaskMessage {
                message: format!("切换「{label}」失败：{e}"),
                is_error: true,
                clears_busy: false,
                apply: Some(Box::new(|app: &mut App| app.pending_gate = None)),
            },
        });
    }

    fn toggle_config_switch(&mut self, ctx: &egui::Context, idx: usize, value: bool) {
        if self.pending_gate.is_some() || self.pending_switch.is_some() {
            return;
        }
        let Some(sw) = CONFIG_SWITCHES.get(idx) else {
            return;
        };
        let label = sw.label.to_string();
        let (key, cfg) = (config_switch_key(sw), self.cfg.clone());
        self.pending_switch = Some(key);
        self.spawn_task(ctx, move || match set_config_switch(&cfg, sw, value) {
            Ok((next, backup)) => {
                let backup = backup_text(backup.as_ref());
                let base = format!(
                    "「{label}」已{}（备份：{backup}）",
                    if value { "开启" } else { "关闭" }
                );
                let (message, is_error) = crate::reload_notice::with_reload_notice(
                    base,
                    actions::notify_server_reload(&cfg),
                );
                TaskMessage {
                    message,
                    is_error,
                    clears_busy: false,
                    apply: Some(Box::new(move |app: &mut App| {
                        app.snapshot = Some(Ok(Arc::new(next)));
                        app.pending_switch = None;
                    })),
                }
            }
            Err(e) => TaskMessage {
                message: format!("切换「{label}」失败：{e}"),
                is_error: true,
                clears_busy: false,
                apply: Some(Box::new(|app: &mut App| app.pending_switch = None)),
            },
        });
    }
}

#[cfg(test)]
#[path = "pages_features_tests.rs"]
mod tests;
