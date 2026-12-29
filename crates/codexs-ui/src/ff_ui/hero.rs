//! freefall hero 带与页头：天空渐变、DropMark、状态胶囊与 `page_head`。

use super::{PillKind, primary_button, status_pill};
use crate::theme::{self, Theme, bold, ff as sky};
use egui::{Color32, CornerRadius, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

/// hero 带高度（132–160；分配高=绘制高=148）与圆角 14。
pub const HERO_HEIGHT: f32 = 148.0;
pub const HERO_RADIUS: u8 = 14;
const HERO_INK: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF7);
const HERO_INK2: Color32 = Color32::from_rgba_unmultiplied_const(0xF3, 0xF4, 0xF7, 190);

fn corners(nw: u8, ne: u8, sw: u8, se: u8) -> CornerRadius {
    CornerRadius { nw, ne, sw, se }
}

pub fn drop_mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    let k = size / 28.0;
    let p = |x: f32, y: f32| rect.min + Vec2::new(x * k, y * k);
    let (c, r) = (p(16.0, 16.0), 9.0 * k);
    let a0 = (7.34_f32 - 16.0).atan2(18.43 - 16.0);
    let a1 = (18.43_f32 - 16.0).atan2(7.34 - 16.0);
    let mut pts = vec![p(3.0, 3.0)];
    for i in 0..=20 {
        let a = a0 + (a1 - a0) * (i as f32 / 20.0);
        pts.push(egui::pos2(c.x + r * a.cos(), c.y + r * a.sin()));
    }
    let stroke = Stroke::new(1.6 * k, Color32::from_white_alpha(242));
    painter.add(egui::Shape::convex_polygon(pts, sky::CANOPY, stroke));
    let highlight = p(12.5, 12.5);
    let radius = Vec2::new(4.5 * k, 3.0 * k);
    let fill = Color32::from_white_alpha(90);
    painter.add(egui::Shape::ellipse_filled(highlight, radius, fill));
}

fn paint_sky(painter: &egui::Painter, rect: egui::Rect) {
    let h = rect.height() / sky::SKY_GRADIENT.len() as f32;
    let top = corners(HERO_RADIUS, HERO_RADIUS, 0, 0);
    let bottom = corners(0, 0, HERO_RADIUS, HERO_RADIUS);
    let radii = [top, CornerRadius::ZERO, CornerRadius::ZERO, bottom];
    for (i, rgb) in sky::SKY_GRADIENT.iter().enumerate() {
        let min = egui::pos2(rect.left(), rect.top() + h * i as f32);
        let size = Vec2::new(rect.width(), h);
        let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let radius = radii[i.min(3)];
        painter.rect_filled(egui::Rect::from_min_size(min, size), radius, color);
    }
    let border = Stroke::new(1.0, Color32::from_white_alpha(28));
    let radius = CornerRadius::same(HERO_RADIUS);
    painter.rect_stroke(rect, radius, border, StrokeKind::Inside);
}

pub fn hero_band(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    pill: (&str, PillKind),
    button: Option<(&str, bool)>,
) -> Option<Response> {
    let full = ui.available_width();
    let mut clicked = None;
    let layout = egui::Layout::top_down(egui::Align::LEFT);
    ui.allocate_ui_with_layout(Vec2::new(full, HERO_HEIGHT), layout, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_min_size(Vec2::new(full, HERO_HEIGHT));
        paint_sky(ui.painter(), ui.max_rect());
        ui.add_space(46.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add_space(22.0);
            drop_mark(ui, 28.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add(egui::Label::new(bold(title, 26.0, HERO_INK)));
                ui.add(egui::Label::new(
                    RichText::new(subtitle).size(14.0).color(HERO_INK2),
                ));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_space(22.0);
                if let Some((text, enabled)) = button {
                    let r = ui.add_enabled_ui(enabled, |ui| primary_button(ui, text));
                    clicked = Some(r.inner);
                }
                status_pill(ui, pill.0, pill.1);
            });
        });
    });
    clicked
}

/// 通用页头（265 轮接入各页）：左 DropMark 24 + 26px 半粗标题 + 14px 次要色副标题；
/// 右侧可选状态胶囊与操作栏闭包；底部 1px hairline。分配高度按内容实际，不裁切。
#[allow(dead_code)] // 265 轮 app.rs 接入
pub fn page_head<R>(
    ui: &mut Ui,
    theme: &Theme,
    title: &str,
    subtitle: &str,
    pill: Option<(&str, PillKind)>,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let full = ui.available_width();
    let actions_w = 280.0_f32.min(full * 0.5);
    let title_w = (full - actions_w - 24.0).max(160.0);
    let mut out = None;
    let layout = egui::Layout::top_down(egui::Align::LEFT);
    ui.allocate_ui_with_layout(Vec2::new(full, 0.0), layout, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                Vec2::new(title_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(title_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        drop_mark(ui, 24.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.add(egui::Label::new(bold(title, 26.0, theme.ink)));
                            let sub = RichText::new(subtitle)
                                .size(14.0)
                                .color(theme.text_secondary);
                            ui.add(egui::Label::new(sub).wrap());
                        });
                    });
                },
            );
            ui.add_space(24.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                out = Some(actions(ui));
                if let Some((text, kind)) = pill {
                    status_pill(ui, text, kind);
                }
            });
        });
        ui.add_space(12.0);
        theme::rule(ui, theme);
    });
    out.expect("页头操作闭包必须被调用")
}
