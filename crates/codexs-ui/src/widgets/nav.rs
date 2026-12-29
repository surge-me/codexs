//! 侧栏导航项、搜索命中行与顶部结果横幅。

use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Label, Layout, Margin, Response,
    RichText, Sense, Ui, Vec2,
    text::{LayoutJob, TextFormat, TextWrapping},
};

use crate::theme::Theme;

use super::controls::{status_dot, tip};
use super::icons::paint_icon;

/// 侧栏导航项：高 32、圆角 7；选中 `theme.selected` 底 + canopy 图标 + ink 字，未选 ink2。
pub fn nav_item(ui: &mut Ui, theme: &Theme, page: crate::app::Page, selected: bool) -> Response {
    let desired = Vec2::new(ui.available_width(), 32.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if selected || response.hovered() {
        let fill = [theme.hover, theme.selected][usize::from(selected)];
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    }
    let color = [theme.text_secondary, theme.ink][usize::from(selected)];
    let icon_color = [theme.text_secondary, theme.accent][usize::from(selected)];
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 10.0, rect.center().y - 8.0),
        Vec2::splat(16.0),
    );
    paint_icon(ui.painter(), icon_rect, page.icon(), icon_color);
    let galley = ui.painter().layout_no_wrap(
        page.nav_label().to_string(),
        FontId::proportional(14.0),
        color,
    );
    let pos = egui::pos2(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 单行文字排版：超过 `max_width` 时截断并加省略号。
fn single_line_galley(
    ui: &Ui,
    text: &str,
    size: f32,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(
        text.to_string(),
        TextFormat::simple(FontId::proportional(size), color),
    );
    job.wrap = TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    ui.painter().layout_job(job)
}

/// 侧栏搜索结果行：可点击，高 36、圆角 8；悬停底 `theme.hover`；左 14px ink 标题 + 右 11px `text_weak` 页面名，超宽截断。
pub fn search_hit(ui: &mut Ui, theme: &Theme, title: &str, page_label: &str) -> Response {
    let desired = Vec2::new(ui.available_width(), 36.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), theme.hover);
    }
    let pad_x = 10.0;
    let gap = 8.0;
    let max_label_w = (rect.width() * 0.45).max(40.0);
    let label_galley = single_line_galley(ui, page_label, 11.0, theme.text_weak, max_label_w);
    let label_size = label_galley.size();
    let label_pos = egui::pos2(
        rect.right() - pad_x - label_size.x,
        rect.center().y - label_size.y / 2.0,
    );
    ui.painter()
        .galley(label_pos, label_galley, theme.text_weak);
    let title_max = (rect.width() - pad_x * 2.0 - label_size.x - gap).max(24.0);
    let title_galley = single_line_galley(ui, title, 14.0, theme.ink, title_max);
    let title_pos = egui::pos2(
        rect.left() + pad_x,
        rect.center().y - title_galley.size().y / 2.0,
    );
    ui.painter().galley(title_pos, title_galley, theme.ink);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 顶部操作结果横幅：居中圆角 14（成功底 surface→landed 18%、失败底 `danger_bg`；
/// 字 ink / danger_ink，dot 6）；超宽截断，悬停看全文。
pub fn banner_widget(ui: &mut Ui, theme: &Theme, text: &str, is_error: bool) {
    let ok = theme.surface.lerp_to_gamma(theme.success, 0.18);
    let err = (theme.danger_bg, theme.danger_ink, theme.danger_ink);
    let (fill, dot, fg) = [(ok, theme.success, theme.ink), err][usize::from(is_error)];
    let full = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(full, 0.0),
        Layout::top_down(Align::Center),
        |ui| {
            ui.set_max_width(full);
            let frame = Frame::new().fill(fill);
            let frame = frame.corner_radius(CornerRadius::same(14));
            frame.inner_margin(Margin::symmetric(18, 8)).show(ui, |ui| {
                ui.set_max_width((full - 36.0).max(120.0));
                ui.horizontal(|ui| {
                    status_dot(ui, dot, 6.0);
                    let r = ui.add(Label::new(RichText::new(text).size(13.0).color(fg)).truncate());
                    tip(r, theme, text);
                });
            });
        },
    );
}
