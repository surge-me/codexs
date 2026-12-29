//! 按钮：主/次/危险/文字危险与图标按钮（264 换 freefall 口径，签名与调用点不变）。

use egui::{
    Color32, CornerRadius, CursorIcon, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::theme::{Theme, font_bold};

use super::icons::{Icon, paint_icon};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
    TextDanger,
}

/// 自绘按钮分发：主按钮走 `ff_ui::primary_button`；次按钮 = surface 底 + 1px 描边 + ink 字；
/// 危险按钮 = `danger_bg` 底 + `danger_ink` 字；文字危险按钮 = 无底、cutaway 字。高度 30（文字危险 24）。
pub fn button(ui: &mut Ui, theme: &Theme, text: &str, kind: ButtonKind) -> Response {
    match kind {
        ButtonKind::Primary => crate::ff_ui::primary_button(ui, text),
        ButtonKind::Secondary => paint_secondary(ui, text, theme),
        ButtonKind::Danger => paint_danger(ui, text, theme),
        ButtonKind::TextDanger => paint_text_danger(ui, text, theme),
    }
}

/// 主按钮：委托 `ff_ui::primary_button`（ACTION 底白字 13 半粗、高 30、圆角 9）。
pub fn primary_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, theme, text, ButtonKind::Primary)
}

/// 次按钮：surface 底 + 1px `button_border` + ink 13 半粗、高 30、圆角 9。
pub fn secondary_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, theme, text, ButtonKind::Secondary)
}

fn paint_secondary(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    let enabled = ui.is_enabled();
    let fg = [theme.text_weak, theme.ink][usize::from(enabled)];
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_bold(13.0), fg);
    let size = Vec2::new((galley.size().x + 28.0).max(64.0), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let pressed = response.is_pointer_button_down_on();
    let fill = if pressed {
        theme.selected
    } else if enabled && response.hovered() {
        theme.hover
    } else {
        theme.surface
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    let stroke = Stroke::new(1.0, theme.button_border);
    painter.rect_stroke(rect, CornerRadius::same(9), stroke, StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 危险按钮：`danger_bg` 底 + `danger_ink` 字、高 30、圆角 9。
pub fn danger_button(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    button(ui, theme, text, ButtonKind::Danger)
}

fn paint_danger(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    let enabled = ui.is_enabled();
    let fg = [theme.text_weak, theme.danger_ink][usize::from(enabled)];
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_bold(13.0), fg);
    let size = Vec2::new((galley.size().x + 28.0).max(64.0), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let fill = if !enabled {
        theme.raised
    } else if pressed {
        theme.danger_bg.lerp_to_gamma(theme.danger, 0.2)
    } else if hovered {
        theme.danger_bg.lerp_to_gamma(theme.danger, 0.1)
    } else {
        theme.danger_bg
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), fill);
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 文字危险按钮：无底、cutaway 字（悬停淡 `danger_bg` 底）。
fn paint_text_danger(ui: &mut Ui, text: &str, theme: &Theme) -> Response {
    let enabled = ui.is_enabled();
    let fg = [theme.text_weak, theme.danger][usize::from(enabled)];
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_bold(13.0), fg);
    let size = Vec2::new((galley.size().x + 20.0).max(30.0), 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if enabled && (response.hovered() || response.is_pointer_button_down_on()) {
        let fill = theme.danger_bg.lerp_to_gamma(theme.danger, 0.12);
        painter.rect_filled(rect, CornerRadius::same(7), fill);
    }
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 24×24 图标按钮（铅笔等），悬停提亮。
pub fn icon_button(ui: &mut Ui, theme: &Theme, kind: Icon, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), theme.hover);
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    paint_icon(ui.painter(), icon_rect, kind, color);
    if ui.is_enabled() {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}
