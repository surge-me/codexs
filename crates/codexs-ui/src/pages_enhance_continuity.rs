//! 「压缩续接」页：上下文压缩后从「接续状态」继续未完成动作的开关、状态、错误与续接指令预览。
//!
//! 从 `pages_enhance.rs` 拆出（守住单文件 ≤800 行）；状态与动作派发共用 `EnhanceState` 与
//! `apply_enhance_action` / `spawn_enhance_load`。

use codexs_core::enhance::render_continuity_instruction;
use egui::{Frame, Label, Margin, RichText, Stroke, Ui};

use crate::app::App;
use crate::ff_ui::{self, CalloutKind};
use crate::pages_enhance::{
    CONTINUITY_INFO, EnhanceAction, can_start_apply, continuity_error_lines,
    continuity_status_line, continuity_status_pill,
};
use crate::theme;

/// 压缩续接关闭时的完整口径（进悬停 tip）。
pub(crate) const CONTINUITY_OFF_HINT: &str =
    "压缩续接已关闭：不会向 AGENTS.md 写入续接指令；打开开关后生效";
/// 压缩续接关闭时的短渲染句（≤30 字）。
pub(crate) const CONTINUITY_OFF_SHORT: &str = "已关闭：不写入续接指令，打开开关后生效";
/// 续接指令预览框的悬停说明。
const PREVIEW_TIP: &str = "将写入全局 AGENTS.md 压缩续接托管块的指令正文（只读）";
/// 本页「立即同步」的悬停说明（同步会同时校正个性化增强与压缩续接两个托管块）。
const SYNC_TIP: &str = "立即把压缩续接同步到全局 AGENTS.md 托管块（同时会校正个性化增强托管块；改动前自动备份；内容一致时不写不备份）";
/// 本页「刷新」的悬停说明。
const REFRESH_TIP: &str = "重新读取压缩续接状态与个性化设置（只读，不写文件）";

impl App {
    /// 渲染「压缩续接」页：两张卡片（压缩续接、续接指令预览）与底部操作按钮。
    pub(crate) fn show_continuity(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let pending_any = self.enhance.pending.is_some();
        let pending_label = self.enhance.pending.map(EnhanceAction::label);
        let guard_inflight = self.enhance.guard_inflight;
        let last_notice = self.enhance.last_notice.clone();
        let mut chosen: Option<EnhanceAction> = None;
        let mut refresh = false;

        // `continuity_status` 不会失败，加载任务只写 `Some(Ok(..))`；`None`（含占位）即加载中。
        let cont = self
            .enhance
            .continuity
            .as_ref()
            .and_then(|result| result.as_ref().ok());
        let badge: Option<(&'static str, egui::Color32)> = match cont {
            Some(cont) if cont.enabled => Some(("已开启", theme::ff::LANDED)),
            Some(_) => Some(("已关闭", theme::ff::NEUTRAL)),
            None => None,
        };
        ff_ui::card_tip(
            ui,
            &theme,
            theme::Icon::Shield,
            "压缩续接",
            CONTINUITY_INFO,
            badge,
            |ui| match cont {
                Some(cont) => {
                    let editable = can_start_apply(pending_any, guard_inflight);
                    let hint = continuity_status_line(cont);
                    let switch_tip = if let Some(label) = pending_label {
                        format!("正在执行「{label}」，完成后会自动更新，请不要重复点击")
                    } else if guard_inflight {
                        "守护正在补同步，稍等片刻".to_string()
                    } else if cont.enabled {
                        "关闭后立即从全局 AGENTS.md 移除 Codexs 压缩续接托管块（改动前自动备份）；可随时重新开启"
                            .to_string()
                    } else {
                        "开启后在全局 AGENTS.md 追加压缩续接托管块：要求压缩摘要写「## 接续状态」，压缩后从它继续未完成动作（改动前自动备份）"
                            .to_string()
                    };
                    theme::row_tip(
                        ui,
                        &theme,
                        "压缩续接",
                        "上下文压缩后从「接续状态」继续未完成动作",
                        None,
                        &switch_tip,
                        120.0,
                        |ui| {
                            let mut on = cont.enabled;
                            let mut changed = false;
                            let resp = ui
                                .add_enabled_ui(editable, |ui| {
                                    let resp = theme::toggle_switch_salted(
                                        ui,
                                        &mut on,
                                        &theme,
                                        "enhance-continuity",
                                    );
                                    changed = resp.changed();
                                    resp
                                })
                                .inner;
                            theme::tip(resp, &theme, &switch_tip);
                            if changed {
                                chosen = Some(EnhanceAction::EnableContinuity(on));
                            }
                            if let Some(label) = pending_label {
                                let note = ui.add(Label::new(
                                    RichText::new(format!("{label}中…"))
                                        .size(12.0)
                                        .color(theme.text_weak),
                                ));
                                theme::tip(note, &theme, "正在写入改动（先自动备份），稍等片刻");
                            }
                        },
                    );
                    let (word, kind) = continuity_status_pill(cont);
                    theme::row_tip(ui, &theme, "状态", &hint, None, &hint, 200.0, |ui| {
                        let resp = ff_ui::status_pill(ui, word, kind);
                        theme::tip(resp, &theme, &hint);
                    });
                    let errors = continuity_error_lines(cont);
                    if !errors.is_empty() {
                        ui.add_space(8.0);
                        for line in errors {
                            ff_ui::callout(ui, &theme, CalloutKind::Error, &line);
                            ui.add_space(6.0);
                        }
                    }
                }
                None => {
                    theme::row(
                        ui,
                        &theme,
                        "正在加载…",
                        "正在读取压缩续接状态，稍等片刻",
                        None,
                        0.0,
                        |_| (),
                    );
                }
            },
        );

        ff_ui::card(
            ui,
            &theme,
            theme::Icon::List,
            "续接指令预览",
            None,
            |ui| match cont {
                Some(cont) if cont.enabled => {
                    let mut text = render_continuity_instruction();
                    let width = ui.available_width();
                    let rows = text.lines().count().clamp(3, 12);
                    let frame = Frame::new()
                        .fill(theme.field)
                        .stroke(Stroke::new(1.0, theme.line))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 8));
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .id_salt("enhance-continuity-preview")
                            .frame(frame)
                            .interactive(false)
                            .desired_rows(rows)
                            .desired_width(width)
                            .font(egui::FontId::monospace(theme.code_size))
                            .text_color(theme.ink),
                    );
                    theme::tip(resp, &theme, PREVIEW_TIP);
                }
                Some(_) => {
                    let text = RichText::new(CONTINUITY_OFF_SHORT)
                        .size(13.0)
                        .color(theme.text_secondary);
                    let resp = ui.add(Label::new(text).wrap());
                    theme::tip(resp, &theme, CONTINUITY_OFF_HINT);
                }
                None => {
                    theme::row(
                        ui,
                        &theme,
                        "正在加载…",
                        "正在读取压缩续接状态，稍等片刻",
                        None,
                        0.0,
                        |_| (),
                    );
                }
            },
        );

        ui.add_space(16.0);
        let busy = pending_any || guard_inflight;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let sync_tip = if let Some(label) = pending_label {
                format!("正在执行「{label}」，完成后再操作")
            } else if guard_inflight {
                "守护正在补同步，稍等片刻".to_string()
            } else {
                SYNC_TIP.to_string()
            };
            let sync = ui
                .add_enabled_ui(!busy, |ui| theme::primary_button(ui, "立即同步", &theme))
                .inner;
            if theme::tip(sync, &theme, &sync_tip).clicked() {
                chosen = Some(EnhanceAction::Sync);
            }
            let refresh_resp = ui
                .add_enabled_ui(!busy, |ui| theme::secondary_button(ui, "刷新", &theme))
                .inner;
            if theme::tip(refresh_resp, &theme, REFRESH_TIP).clicked() {
                refresh = true;
            }
        });
        if let Some(notice) = last_notice {
            ui.add_space(8.0);
            let text = theme::weak(&theme, format!("最近操作：{notice}"));
            let resp = ui.add(Label::new(text).wrap());
            theme::tip(resp, &theme, notice);
        }
        if refresh {
            self.spawn_enhance_load(&ctx);
        }
        if let Some(action) = chosen {
            self.apply_enhance_action(&ctx, action);
        }
    }
}
