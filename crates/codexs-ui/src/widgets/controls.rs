//! 小部件：悬停提示、徽章、状态点、开关与紧凑开关行。

use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Frame, Label, Margin, Rect, Response, RichText,
    Sense, Stroke, Ui, Vec2,
};

use crate::theme::Theme;

use super::buttons::{ButtonKind, button};

/// 分组标题右侧的带提示按钮（禁用时同样显示提示）；返回是否被点击。
pub fn header_button(
    ui: &mut Ui,
    theme: &Theme,
    text: &str,
    kind: ButtonKind,
    enabled: bool,
    tip_text: &str,
) -> bool {
    let resp = ui
        .add_enabled_ui(enabled, |ui| button(ui, theme, text, kind))
        .inner;
    tip(resp, theme, tip_text).clicked()
}

/// 统一悬停说明：自绘 tooltip 样式（底 `raised`、1px `button_border` 描边、圆角 8、内边距 10×8、
/// 12.5px `ink`、最大宽 380 自动换行）；空文本不显示；禁用控件同样能显示说明。
pub fn tip(resp: Response, theme: &Theme, text: impl Into<String>) -> Response {
    let text = text.into();
    if text.is_empty() {
        return resp;
    }
    let frame = Frame::new()
        .fill(theme.raised)
        .stroke(Stroke::new(1.0, theme.button_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8));
    let ink = theme.ink;
    let content = move |ui: &mut Ui| {
        ui.set_max_width(380.0);
        ui.add(Label::new(RichText::new(&text).size(12.5).color(ink)).wrap());
    };
    let mut tooltip = if resp.enabled() {
        egui::Tooltip::for_enabled(&resp)
    } else {
        egui::Tooltip::for_disabled(&resp)
    };
    tooltip.popup = tooltip.popup.frame(frame).width(380.0);
    tooltip.show(content);
    resp
}

/// 圆角徽章（套餐名、正常/注意/异常、内部标记）：tinted 底 + `theme.ink` 字。
pub fn badge(ui: &mut Ui, theme: &Theme, text: &str, color: Color32) -> Response {
    crate::ff_ui::badge(ui, theme, text, color)
}

pub fn status_dot(ui: &mut Ui, color: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size / 2.0, color);
    response
}

/// 自绘开关：开启态 = canopy；返回响应，`.changed()` 表示本次点击切换了值。
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, theme: &Theme) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 19.0), Sense::hover());
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    paint_switch_with_id(ui, rect, on, theme, id)
}

/// 带固定 salt 的开关（动态行用，避免按位置碰撞）。
pub fn toggle_switch_salted(
    ui: &mut Ui,
    on: &mut bool,
    theme: &Theme,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 19.0), Sense::hover());
    let id = ui.make_persistent_id(("switch", salt));
    paint_switch_with_id(ui, rect, on, theme, id)
}

/// 在指定矩形内用给定 ID 绘制开关并响应点击。
pub fn paint_switch_with_id(
    ui: &mut Ui,
    rect: Rect,
    on: &mut bool,
    theme: &Theme,
    id: egui::Id,
) -> Response {
    paint_switch(ui, rect, on, theme, id, ui.is_enabled())
}

fn paint_switch(
    ui: &mut Ui,
    rect: Rect,
    on: &mut bool,
    theme: &Theme,
    id: egui::Id,
    enabled: bool,
) -> Response {
    let mut response = ui.interact(rect, id, Sense::click());
    if enabled && response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(id.with("anim"), *on, 0.18);
    let dim = if enabled { 1.0 } else { 0.45 };
    let radius = CornerRadius::same(10);
    let off = Color32::from_rgba_unmultiplied(theme.ink.r(), theme.ink.g(), theme.ink.b(), 31);
    let track = off.lerp_to_gamma(theme.accent, t).gamma_multiply(dim);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, track);
    let cx = rect.left() + 9.5 + (rect.width() - 19.0) * t;
    let knob = egui::pos2(cx, rect.center().y);
    painter.circle_filled(knob, 8.5, Color32::from_white_alpha((255.0 * dim) as u8));
    let ring = Stroke::new(1.0, Color32::from_black_alpha(40));
    painter.circle_stroke(knob, 8.5, ring);
    if enabled && ui.is_enabled() {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 虚拟滚动用的紧凑行：monospace 编号 + 右侧开关 + 底部 1px 分隔线（固定高 44）。
/// `enabled` 为 false 时禁用开关；`note` 非空时在开关左侧显示小字状态；`tip_text` 为整行悬停说明。
pub fn mono_switch_row(
    ui: &mut Ui,
    theme: &Theme,
    text: &str,
    on: &mut bool,
    enabled: bool,
    note: Option<&str>,
    tip_text: &str,
) -> bool {
    let full = ui.available_width();
    let (rect, row) = ui.allocate_exact_size(Vec2::new(full, 44.0), Sense::hover());
    tip(row, theme, tip_text);
    let center = egui::pos2(rect.right() - 20.0, rect.center().y);
    let switch_rect = Rect::from_center_size(center, Vec2::new(32.0, 19.0));
    let id = ui.make_persistent_id(("gate-switch", text));
    let switch = paint_switch(ui, switch_rect, on, theme, id, enabled && ui.is_enabled());
    let changed = tip(switch, theme, tip_text).changed();
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text.to_string(), FontId::monospace(13.0), theme.ink);
    let y = rect.center().y - galley.size().y / 2.0;
    painter.galley(egui::pos2(rect.left(), y), galley, theme.ink);
    if let Some(note) = note {
        let note_galley = painter.layout_no_wrap(
            note.to_string(),
            FontId::proportional(12.0),
            theme.text_weak,
        );
        let note_pos = egui::pos2(
            switch_rect.left() - 10.0 - note_galley.size().x,
            rect.center().y - note_galley.size().y / 2.0,
        );
        painter.galley(note_pos, note_galley, theme.text_weak);
    }
    let bottom = egui::pos2(rect.left(), rect.bottom() - 1.0);
    let line_rect = Rect::from_min_size(bottom, Vec2::new(full, 1.0));
    painter.rect_filled(line_rect, CornerRadius::ZERO, theme.line);
    changed
}
