//! freefall 风格通用组件库（仿 `walidboulanouar/freefall` 设计语言）。
//!
//! 264 由 `skydive_ui.rs` 改名并拆出 `ff_ui/hero.rs`（hero 带与页头）与 `ff_ui/forms.rs`（表单行）；
//! `secondary_button`/`text_input` 继续委托 `widgets`，不重复实现。
use crate::pages_skydive::option_label;
use crate::theme::{self, Icon, Theme, bold, ff as sky, font_bold};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

mod forms;
mod hero;
#[allow(unused_imports)] // 265 起页面经 `ff_ui::secondary_button`/`text_input` 调用
pub use crate::widgets::{secondary_button, text_input};
pub use forms::*;
pub use hero::*;

pub type Opt = (&'static str, &'static str);

pub(super) fn rgba(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn panel_frame(theme: &Theme, radius: u8, margin: Margin) -> Frame {
    Frame::new()
        .fill(theme.field)
        .stroke(Stroke::new(1.0, theme.line))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(margin)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    Landed,
    Sky,
    Hold,
    Cutaway,
    #[allow(dead_code)] // 265 起「已关闭/已停止」等中性态使用
    Neutral,
}
impl PillKind {
    pub fn color(self) -> Color32 {
        [sky::LANDED, sky::SKY, sky::HOLD, sky::CUTAWAY, sky::NEUTRAL][self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    Info,
    Warn,
    Error,
}
impl CalloutKind {
    pub fn color(self) -> Color32 {
        [sky::CANOPY, sky::HOLD, sky::CUTAWAY][self as usize]
    }
}

const PILL_INK: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF7);

pub fn status_pill(ui: &mut Ui, text: &str, kind: PillKind) -> Response {
    let font = font_bold(12.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, PILL_INK);
    let size = Vec2::new(galley.size().x + 35.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let radius = CornerRadius::same(14);
    painter.rect_filled(rect, radius, rgba(sky::STRATOS, 180));
    let border = Stroke::new(1.0, Color32::from_white_alpha(40));
    painter.rect_stroke(rect, radius, border, StrokeKind::Inside);
    let dot = egui::pos2(rect.left() + 13.0, rect.center().y);
    painter.circle_filled(dot, 3.0, kind.color());
    let text_pos = egui::pos2(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_pos, galley, PILL_INK);
    response
}

/// 徽章底色：surface 混 20% 语义色（tinted 底，261 的 `card_badge` 口径）。
pub fn badge_fill(theme: &Theme, color: Color32) -> Color32 {
    theme.surface.lerp_to_gamma(color, 0.2)
}

/// 圆角徽章：tinted 底 + `theme.ink` 字、12 半粗、圆角 6、内边距 8×3。
pub fn badge(ui: &mut Ui, theme: &Theme, text: &str, color: Color32) -> Response {
    let font = font_bold(12.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, theme.ink);
    let size = galley.size() + Vec2::new(16.0, 6.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let fill = badge_fill(theme, color);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    let pos = rect.center() - galley.size() / 2.0;
    painter.galley(pos, galley, theme.ink);
    response
}

fn card_badge(ui: &mut Ui, theme: &Theme, text: &str, color: Color32) {
    badge(ui, theme, text, color);
}

/// 卡片：卡头图标 + 标题 + 右侧可选徽章（经 `card_with` 绘制，避免两份实现）。
pub fn card(
    ui: &mut Ui,
    theme: &Theme,
    icon: Icon,
    title: &str,
    trailing: Option<(&str, Color32)>,
    add_contents: impl FnOnce(&mut Ui),
) {
    card_with(
        ui,
        theme,
        icon,
        title,
        |ui| {
            if let Some((text, color)) = trailing {
                card_badge(ui, theme, text, color);
            }
        },
        add_contents,
    );
}

/// 带悬停说明的卡片：卡头标题挂 `tip_text`（卡片级说明不常驻卡内）；其余同 [`card`]。
#[allow(clippy::too_many_arguments)]
pub fn card_tip(
    ui: &mut Ui,
    theme: &Theme,
    icon: Icon,
    title: &str,
    tip_text: &str,
    trailing: Option<(&str, Color32)>,
    add_contents: impl FnOnce(&mut Ui),
) {
    card_with_tip(
        ui,
        theme,
        icon,
        title,
        tip_text,
        |ui| {
            if let Some((text, color)) = trailing {
                card_badge(ui, theme, text, color);
            }
        },
        add_contents,
    );
}

/// 卡片通用实现：卡头右侧闭包可放按钮或自定义控件，返回闭包结果。
pub fn card_with<R>(
    ui: &mut Ui,
    theme: &Theme,
    icon: Icon,
    title: &str,
    trailing: impl FnOnce(&mut Ui) -> R,
    add_contents: impl FnOnce(&mut Ui),
) -> R {
    card_with_tip(ui, theme, icon, title, "", trailing, add_contents)
}

/// 卡片通用实现（可挂卡头悬停说明）：`tip_text` 非空时挂到标题标签上。
fn card_with_tip<R>(
    ui: &mut Ui,
    theme: &Theme,
    icon: Icon,
    title: &str,
    tip_text: &str,
    trailing: impl FnOnce(&mut Ui) -> R,
    add_contents: impl FnOnce(&mut Ui),
) -> R {
    ui.add_space(12.0);
    let mut out = None;
    panel_frame(theme, 14, Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (bg, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            ui.painter()
                .rect_filled(bg, CornerRadius::same(7), sky::CANOPY_SOFT);
            let ir = egui::Rect::from_center_size(bg.center(), Vec2::splat(16.0));
            theme::paint_icon(ui.painter(), ir, icon, sky::CANOPY);
            let title_resp = ui.add(egui::Label::new(bold(title, 15.0, theme.ink)));
            crate::widgets::tip(title_resp, theme, tip_text);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                out = Some(trailing(ui));
            });
        });
        ui.add_space(6.0);
        add_contents(ui);
    });
    out.expect("卡片右侧闭包必须被调用")
}

pub fn segment_selected(options: &[(&str, &str)], value: &str) -> Option<usize> {
    let normalized = value.trim().to_ascii_lowercase();
    options
        .iter()
        .position(|(val, _)| *val == normalized.as_str())
}

pub fn segment_label<'a>(options: &[(&'a str, &'a str)], value: &'a str) -> &'a str {
    let idx = segment_selected(options, value);
    idx.map(|i| options[i].1).unwrap_or_else(|| value.trim())
}

pub fn segment_track(theme: &Theme) -> Color32 {
    theme.surface
}

/// 分段底色纯函数：选中 `CARD_ON`；未选中悬停（且可用）`theme.hover`；否则轨道底 `theme.surface`。
pub fn segment_bg(on: bool, hover: bool, enabled: bool, theme: &Theme) -> Color32 {
    if on {
        sky::CARD_ON
    } else if hover && enabled {
        theme.hover
    } else {
        segment_track(theme)
    }
}

pub fn segment_rects(inner: egui::Rect, n: usize) -> Vec<egui::Rect> {
    let gap = 2.0;
    let w = (inner.width() - gap * n.saturating_sub(1) as f32) / n.max(1) as f32;
    (0..n)
        .map(|i| {
            let min = egui::pos2(inner.left() + i as f32 * (w + gap), inner.top());
            egui::Rect::from_min_size(min, Vec2::new(w, inner.height()))
        })
        .collect()
}

pub fn segmented(ui: &mut Ui, theme: &Theme, id: &str, opts: &[Opt], value: &mut String) -> bool {
    let mut changed = false;
    let track = Frame::new()
        .fill(segment_track(theme))
        .stroke(Stroke::new(1.0, theme.line))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(2));
    track.show(ui, |ui| {
        let full = ui.available_width();
        let ltr = egui::Layout::left_to_right(egui::Align::Min);
        ui.allocate_ui_with_layout(Vec2::new(full, 28.0), ltr, |ui| {
            let (inner, _) = ui.allocate_exact_size(Vec2::new(full, 28.0), Sense::hover());
            let rects = segment_rects(inner, opts.len());
            for (i, ((val, label), rect)) in opts.iter().zip(rects).enumerate() {
                let on = segment_selected(opts, value) == Some(i);
                let seg_id = egui::Id::unique(("segment", id, i));
                let mut resp = ui.interact(rect, seg_id, Sense::click());
                if resp.clicked() && !on {
                    *value = (*val).to_string();
                    resp.mark_changed();
                    changed = true;
                }
                let hover = ui.is_enabled() && resp.hovered() && !on;
                let bg = segment_bg(on, resp.hovered(), ui.is_enabled(), theme);
                let border = [theme.line, sky::CANOPY][usize::from(on)];
                let painter = ui.painter();
                painter.rect_filled(rect, CornerRadius::same(7), bg);
                let stroke = Stroke::new(1.0, border);
                painter.rect_stroke(rect, CornerRadius::same(7), stroke, StrokeKind::Inside);
                let color = [theme.text_secondary, theme.ink][usize::from(on)];
                let fonts = [FontId::proportional(12.0), font_bold(12.0)];
                let font = fonts[usize::from(on)].clone();
                painter.text(rect.center(), Align2::CENTER_CENTER, *label, font, color);
                if hover {
                    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                }
            }
        });
    });
    changed
}

/// 提示条：只留给需立即处理的短提示（可见文本 ≤30 字；长说明改挂卡片标题或控件悬停 tip）。
pub fn callout(ui: &mut Ui, theme: &Theme, kind: CalloutKind, text: &str) -> Response {
    let frame = panel_frame(theme, 10, Margin::symmetric(14, 10));
    let label = RichText::new(text).size(12.5).color(theme.text_secondary);
    let resp = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(label).wrap());
        })
        .response;
    let rect = resp.rect;
    let min = egui::pos2(rect.left() + 1.0, rect.top() + 8.0);
    let size = Vec2::new(3.0, (rect.height() - 16.0).max(4.0));
    let bar = egui::Rect::from_min_size(min, size);
    let fill = kind.color();
    ui.painter().rect_filled(bar, CornerRadius::same(2), fill);
    resp
}

pub fn primary_fill(enabled: bool, pressed: bool, hovered: bool) -> Color32 {
    let state = usize::from(pressed) * 2 + usize::from(hovered);
    let mix = [0.0, 0.12, 0.24, 0.24][state];
    let fill = sky::ACTION.lerp_to_gamma(sky::STRATOS, mix);
    [fill, sky::ACTION.gamma_multiply(0.45)][usize::from(!enabled)]
}

const DISABLED_FG: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 120);

pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let fg = [DISABLED_FG, Color32::WHITE][usize::from(enabled)];
    let font = font_bold(13.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, fg);
    let size = Vec2::new((galley.size().x + 28.0).max(64.0), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let pressed = response.is_pointer_button_down_on();
    let fill = primary_fill(enabled, pressed, response.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    let cursor = switch_cursor(enabled);
    response.on_hover_cursor(cursor)
}

pub fn switch_dim(enabled: bool) -> f32 {
    [1.0, 0.45][usize::from(!enabled)]
}

pub fn switch_cursor(enabled: bool) -> CursorIcon {
    [CursorIcon::Default, CursorIcon::PointingHand][usize::from(enabled)]
}

pub fn toggle_switch(ui: &mut Ui, on: &mut bool, theme: &Theme, salt: &str) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 19.0), Sense::hover());
    let id = ui.make_persistent_id(("sky-switch", salt));
    let enabled = ui.is_enabled();
    let mut response = ui.interact(rect, id, Sense::click());
    if enabled && response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(id.with("anim"), *on, 0.18);
    let dim = switch_dim(enabled);
    let off = rgba(theme.ink, 31);
    let track = off.lerp_to_gamma(sky::CANOPY, t).gamma_multiply(dim);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), track);
    let cx = rect.left() + 9.5 + (rect.width() - 19.0) * t;
    let knob = egui::pos2(cx, rect.center().y);
    painter.circle_filled(knob, 8.5, Color32::from_white_alpha((255.0 * dim) as u8));
    let ring = Stroke::new(1.0, Color32::from_black_alpha(40));
    painter.circle_stroke(knob, 8.5, ring);
    let cursor = switch_cursor(enabled);
    response.on_hover_cursor(cursor)
}

pub fn combo_str(ui: &mut Ui, t: &Theme, salt: &str, v: &mut String, opts: &[Opt]) -> Response {
    let selected = option_label(opts, v);
    let text = RichText::new(selected).size(13.0).color(t.ink);
    let combo = egui::ComboBox::from_id_salt(salt)
        .width(310.0)
        .truncate()
        .selected_text(text)
        .icon(|ui, rect, vis, _| {
            let ir = egui::Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            theme::paint_icon(ui.painter(), ir, Icon::ChevronDown, vis.fg_stroke.color);
        });
    let ui_out = combo.show_ui(ui, |ui| {
        for (val, label) in opts {
            ui.selectable_value(v, (*val).to_string(), *label);
        }
    });
    ui_out.response
}
