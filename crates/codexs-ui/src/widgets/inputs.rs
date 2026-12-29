//! 输入框：文本框与搜索框（264 换 freefall 口径：surface 底 + 1px button_border、圆角 8、聚焦 canopy）。

use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Rect, Response, RichText, Stroke, StrokeKind,
    TextEdit, Ui,
};

use crate::theme::Theme;

use super::icons::{Icon, icon};

fn field_frame(theme: &Theme, radius: u8, pad_x: i8, pad_y: i8) -> Frame {
    Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.button_border))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(Margin::symmetric(pad_x, pad_y))
}

/// 聚焦描边：canopy 60% 透明、1.5px。
pub fn focus_stroke(theme: &Theme) -> Stroke {
    let accent = theme.accent;
    let color = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 153);
    Stroke::new(1.5, color)
}

fn focus_ring(ui: &Ui, rect: Rect, radius: u8, theme: &Theme) {
    let stroke = focus_stroke(theme);
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(radius), stroke, StrokeKind::Inside);
}

/// 文本输入框：底 `surface`、圆角 8、1px `button_border` 描边（聚焦时 canopy 60% 1.5px）、
/// 内边距 8×10、14px ink。
pub fn text_input(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut String,
    width: f32,
    hint: &str,
    mono: bool,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> Response {
    let font = if mono {
        FontId::monospace(theme.code_size)
    } else {
        FontId::proportional(theme.sans_size)
    };
    let edit = TextEdit::singleline(value)
        .id_salt(("input", salt))
        .frame(field_frame(theme, 8, 10, 8))
        .hint_text(RichText::new(hint).size(14.0).color(theme.text_weak))
        .desired_width(width)
        .font(font)
        .text_color(theme.ink);
    let response = ui.add(edit);
    if response.has_focus() {
        focus_ring(ui, response.rect, 8, theme);
    }
    response
}

/// 圆角 8 的搜索框（放大镜图标 16 `text_weak` + 占位文字），surface 底 + 1px `button_border`、
/// 高约 32，聚焦时 canopy 60% 1.5px 描边。
pub fn search_box(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut String,
    hint: &str,
    width: f32,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> Response {
    let inner_width = (width - 24.0 - 22.0).max(60.0);
    let output = field_frame(theme, 8, 12, 1).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            icon(ui, Icon::Search, theme.text_weak, 16.0);
            let edit = TextEdit::singleline(value)
                .id_salt(("search", salt))
                .frame(Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .hint_text(RichText::new(hint).size(14.0).color(theme.text_weak))
                .desired_width(inner_width)
                .font(FontId::proportional(theme.sans_size))
                .text_color(theme.ink);
            ui.add(edit)
        })
        .inner
    });
    if output.inner.has_focus() {
        focus_ring(ui, output.response.rect, 8, theme);
    }
    output.inner
}
