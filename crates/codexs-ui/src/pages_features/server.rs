//! 功能开关页的服务端功能开关区：读取响应文件里的开关并渲染「服务端功能开关」卡片。

use codexs_core::config::CodexsConfig;
use egui::{Label, RichText, Ui};

use crate::app::App;
use crate::feature_categories::{order_server_matched, server_category};
use crate::feature_switches::{
    SERVER_NOTE, SERVER_SWITCHES, SERVER_TIP, read_server_switch, server_switch_key,
    toggle_server_switch,
};
use crate::ff_ui;
use crate::theme;

/// 读全部服务端开关的当前值，顺序与 [`SERVER_SWITCHES`] 一致。
pub(crate) fn load_server_switches(cfg: &CodexsConfig) -> Result<Vec<bool>, String> {
    SERVER_SWITCHES
        .iter()
        .map(|sw| read_server_switch(cfg, sw))
        .collect()
}

/// 渲染「服务端功能开关」卡片；`matched` 是搜索过滤后的目录下标。
/// 说明行 `SERVER_NOTE` 不再常驻，改挂卡片标题悬停说明。
pub(crate) fn show_server_switches(
    app: &mut App,
    ui: &mut Ui,
    theme: &theme::Theme,
    matched: &[usize],
    pending_switch: Option<&str>,
    pending_any: bool,
) {
    let ctx = ui.ctx().clone();
    let badge = format!("{} 项", matched.len());
    let status = &app.server_switches;
    let mut pending_server: Option<(usize, bool)> = None;
    ff_ui::card_tip(
        ui,
        theme,
        theme::Icon::Plug,
        "服务端功能开关",
        SERVER_NOTE,
        Some((badge.as_str(), theme::ff::CANOPY)),
        |ui| match status {
            None => {
                theme::row(
                    ui,
                    theme,
                    "正在加载…",
                    "正在读取服务端响应文件里的开关，稍等片刻",
                    None,
                    0.0,
                    |_| (),
                );
            }
            Some(Err(e)) => {
                let desc = format!("无法读取服务端开关：{e}");
                theme::row(ui, theme, "读取失败", &desc, None, 0.0, |_| ());
            }
            Some(Ok(values)) => {
                if matched.is_empty() {
                    theme::row(
                        ui,
                        theme,
                        "没有匹配的功能",
                        "换个关键词试试",
                        None,
                        0.0,
                        |_| (),
                    );
                }
                let mut current_category = "";
                for idx in order_server_matched(matched) {
                    let category = server_category(idx);
                    if category != current_category {
                        theme::subsection_header(ui, theme, category);
                        current_category = category;
                    }
                    let sw = &SERVER_SWITCHES[idx];
                    let key = server_switch_key(sw);
                    let value = values.get(idx).copied();
                    let hint = format!("{} · {}", sw.files.join("、"), sw.field);
                    let is_pending = pending_switch == Some(key.as_str());
                    let switch_tip = if is_pending {
                        format!(
                            "正在保存“{}”的改动，完成后会自动更新，请不要重复点击",
                            sw.label
                        )
                    } else if pending_any {
                        "正在保存上一个开关的改动，完成后再操作".to_string()
                    } else {
                        SERVER_TIP.to_string()
                    };
                    theme::row_tip(
                        ui,
                        theme,
                        sw.label,
                        sw.desc,
                        Some(&hint),
                        SERVER_TIP,
                        110.0,
                        |ui| match value {
                            Some(flag) => {
                                let mut on = flag;
                                let mut changed = false;
                                let resp = ui
                                    .add_enabled_ui(!pending_any, |ui| {
                                        let resp = theme::toggle_switch_salted(
                                            ui,
                                            &mut on,
                                            theme,
                                            key.as_str(),
                                        );
                                        changed = resp.changed();
                                        resp
                                    })
                                    .inner;
                                theme::tip(resp, theme, &switch_tip);
                                if changed {
                                    pending_server = Some((idx, on));
                                }
                                if is_pending {
                                    let note = ui.add(Label::new(
                                        RichText::new("保存中…").size(12.0).color(theme.text_weak),
                                    ));
                                    theme::tip(
                                        note,
                                        theme,
                                        "正在写入服务端响应文件（先自动备份），稍等片刻",
                                    );
                                }
                            }
                            None => {
                                let resp = ui.add(Label::new(theme::weak(theme, "读取失败")));
                                theme::tip(resp, theme, "这个开关的当前值缺失，无法在这里切换");
                            }
                        },
                    );
                }
            }
        },
    );
    if let Some((idx, value)) = pending_server {
        toggle_server_switch(app, &ctx, idx, value);
    }
}
