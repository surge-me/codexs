//! 通用布局：分隔线、页头、折叠区、分组标题与行布局。

use egui::{Align, Color32, CornerRadius, Label, Layout, RichText, Sense, Ui, Vec2};

use crate::theme::{COL_GAP, ROW_PAD_Y, Theme, bold};

use super::controls::tip;

/// 1px 行分隔线。
pub fn rule(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme.line);
}

/// 页头：26px 半粗标题 + 8px 间距 + 14px 次要色副标题（无操作栏版本，保留给后续调用点）。
#[allow(dead_code)]
pub fn page_header(ui: &mut Ui, theme: &Theme, title: &str, subtitle: &str) {
    ui.add(Label::new(bold(title, 26.0, theme.ink)));
    ui.add_space(8.0);
    let sub = RichText::new(subtitle)
        .size(14.0)
        .color(theme.text_secondary);
    ui.add(Label::new(sub).wrap());
}

/// 页头 + 右侧操作栏：左侧 26px 半粗标题与 14px 次要色副标题（在剩余宽度内换行），
/// 右侧顶部对齐操作按钮（按钮间距 8；调用方按视觉从右往左添加，例如先次按钮后主按钮）。
pub fn page_header_with<R>(
    ui: &mut Ui,
    theme: &Theme,
    title: &str,
    subtitle: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let full = ui.available_width();
    let actions_w = 240.0_f32.min(full * 0.5);
    let title_w = (full - actions_w - 24.0).max(160.0);
    let mut out = None;
    ui.allocate_ui_with_layout(Vec2::new(full, 0.0), Layout::top_down(Align::LEFT), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                Vec2::new(title_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(title_w);
                    ui.add(Label::new(bold(title, 26.0, theme.ink)));
                    ui.add_space(8.0);
                    let sub = RichText::new(subtitle)
                        .size(14.0)
                        .color(theme.text_secondary);
                    ui.add(Label::new(sub).wrap());
                },
            );
            ui.add_space(24.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                out = Some(actions(ui));
            });
        });
    });
    out.expect("页头操作栏闭包必须被调用")
}

/// 默认收起的折叠区：13px 次要色标题，`salt` 区分同页同名折叠。
pub fn collapsing(ui: &mut Ui, theme: &Theme, salt: &str, title: &str, f: impl FnOnce(&mut Ui)) {
    let title = RichText::new(title).size(13.0).color(theme.text_secondary);
    let header = egui::CollapsingHeader::new(title).id_salt(salt);
    header.default_open(false).show(ui, f);
}

/// 分组标题行：上间距 24、标题 12px 半粗弱文字 caption、右侧可选控件、下间距 8 + 首行上方 hairline。
pub fn section_header<R>(
    ui: &mut Ui,
    theme: &Theme,
    title: &str,
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.add_space(24.0);
    let mut out = None;
    let full = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(full, 0.0), Layout::top_down(Align::LEFT), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add(Label::new(bold(title, 12.0, theme.text_weak)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                out = Some(right(ui));
            });
        });
        ui.add_space(8.0);
        rule(ui, theme);
    });
    out.expect("分组标题右侧闭包必须被调用")
}

/// 通用行：左列标签（说明与键名只进悬停提示，不画行内小字），右列右对齐控件，上下留白 10，底部 1px 分隔线。
pub fn row_custom<R>(
    ui: &mut Ui,
    theme: &Theme,
    right_width: f32,
    add_left: impl FnOnce(&mut Ui),
    add_right: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let full = ui.available_width();
    let gap = if right_width > 0.0 { COL_GAP } else { 0.0 };
    let left_w = (full - right_width - gap).max(140.0);
    let mut out = None;
    ui.allocate_ui_with_layout(Vec2::new(full, 0.0), Layout::top_down(Align::LEFT), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add_space(ROW_PAD_Y);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left = ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(left_w);
                    add_left(ui);
                },
            );
            if right_width > 0.0 {
                ui.add_space(gap);
                let height = left.response.rect.height().max(30.0);
                let right = ui.allocate_ui_with_layout(
                    Vec2::new(right_width, height),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.set_width(right_width);
                        add_right(ui)
                    },
                );
                out = Some(right.inner);
            }
        });
        ui.add_space(ROW_PAD_Y);
        rule(ui, theme);
    });
    out
}

pub fn left_text(ui: &mut Ui, theme: &Theme, label: &str, desc: &str, hint: Option<&str>) {
    left_text_tip(ui, theme, label, desc, hint, "");
}

/// 行左列悬停说明拼接（265 报告 §3 R1–R2、§5）：非空段按 desc → tip_text → hint 用换行拼接；
/// `tip_text` 为空时由 `desc` 兜底；`tip_text` 已包含 desc（trim 后子串）时不再前置 desc，
/// `tip_text` 或 `desc` 已包含 hint 时不再追加 hint；全空返回空串（`tip` 对空文本不显示）。
pub fn compose_row_tip(desc: &str, hint: Option<&str>, tip_text: &str) -> String {
    let desc = desc.trim();
    let tip_text = tip_text.trim();
    let hint = hint.map(str::trim).filter(|hint| !hint.is_empty());
    let mut parts: Vec<&str> = Vec::new();
    if !desc.is_empty() && !tip_text.contains(desc) {
        parts.push(desc);
    }
    if !tip_text.is_empty() {
        parts.push(tip_text);
    }
    if let Some(hint) = hint {
        if !tip_text.contains(hint) && !desc.contains(hint) {
            parts.push(hint);
        }
    }
    parts.join("\n")
}

/// 与 [`left_text`] 相同，但整行左列只画 14 半粗标签；`desc`、`hint` 与 `tip_text`
/// 一起经 [`compose_row_tip`] 拼进标签的悬停说明，不再画成行内小字。
pub fn left_text_tip(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    desc: &str,
    hint: Option<&str>,
    tip_text: &str,
) {
    let title = ui.add(Label::new(bold(label, 14.0, theme.ink)).wrap());
    tip(title, theme, compose_row_tip(desc, hint, tip_text));
}

/// 普通文本行（无右列时传 `right_width = 0.0` 与 `|_| ()`）。
pub fn row<R>(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    desc: &str,
    hint: Option<&str>,
    right_width: f32,
    add_right: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    row_custom(
        ui,
        theme,
        right_width,
        |ui| left_text(ui, theme, label, desc, hint),
        add_right,
    )
}

/// 带悬停提示的通用行：左列文字悬停时显示 `tip_text`；右列控件各自再挂提示。
#[allow(clippy::too_many_arguments)]
pub fn row_tip<R>(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    desc: &str,
    hint: Option<&str>,
    tip_text: &str,
    right_width: f32,
    add_right: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    row_custom(
        ui,
        theme,
        right_width,
        |ui| left_text_tip(ui, theme, label, desc, hint, tip_text),
        add_right,
    )
}

/// 两列提示行：左侧等宽文本 + 右侧短文本，两侧共用一段悬停说明；`right` 为空时只画左列。
#[allow(clippy::too_many_arguments)]
pub fn mono_pair_row(
    ui: &mut Ui,
    theme: &Theme,
    left: &str,
    left_size: f32,
    right: &str,
    right_color: Color32,
    right_width: f32,
    tip_text: &str,
) {
    let (left_tip, right_tip) = (tip_text.to_string(), tip_text.to_string());
    row_custom(
        ui,
        theme,
        right_width,
        |ui| {
            let label = RichText::new(left)
                .monospace()
                .size(left_size)
                .color(theme.ink);
            let resp = ui.add(Label::new(label).wrap());
            tip(resp, theme, left_tip);
        },
        |ui| {
            if !right.is_empty() {
                let resp = ui.add(Label::new(
                    RichText::new(right).size(13.0).color(right_color),
                ));
                tip(resp, theme, right_tip);
            }
        },
    );
}
