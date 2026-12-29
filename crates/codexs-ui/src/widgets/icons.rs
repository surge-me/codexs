//! 线框图标（16px 网格，1.5px 线宽）。

use egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    User,
    Sliders,
    Gear,
    Shield,
    List,
    Search,
    Pencil,
    ChevronDown,
    Plug,
}

pub fn icon(ui: &mut Ui, kind: Icon, color: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_icon(ui.painter(), rect, kind, color);
    response
}

pub fn paint_icon(painter: &Painter, rect: Rect, kind: Icon, color: Color32) {
    let s = rect.width() / 16.0;
    let stroke = Stroke::new(1.5, color);
    let p = |x: f32, y: f32| rect.min + Vec2::new(x, y) * s;
    let line = |pts: &[(f32, f32)]| {
        let points: Vec<Pos2> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    let circle = |cx: f32, cy: f32, r: f32| painter.circle_stroke(p(cx, cy), r * s, stroke);
    match kind {
        Icon::Home => {
            line(&[(2., 7.5), (8., 2.), (14., 7.5)]);
            line(&[(3.5, 6.8), (3.5, 14.), (12.5, 14.), (12.5, 6.8)]);
            line(&[(6.5, 14.), (6.5, 10.), (9.5, 10.), (9.5, 14.)]);
        }
        Icon::User => {
            circle(8., 5.2, 2.7);
            line(&[(2.8, 14.), (4.4, 10.), (11.6, 10.), (13.2, 14.)]);
        }
        Icon::Sliders => {
            for (y, kx) in [(3.5, 10.5), (8., 5.5), (12.5, 11.5)] {
                line(&[(1.5, y), (kx - 2.2, y)]);
                line(&[(kx + 2.2, y), (14.5, y)]);
                circle(kx, y, 2.);
            }
        }
        Icon::Gear => {
            circle(8., 8., 2.2);
            circle(8., 8., 4.6);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                let (sin, cos) = a.sin_cos();
                line(&[
                    (8. + cos * 4.8, 8. + sin * 4.8),
                    (8. + cos * 6.6, 8. + sin * 6.6),
                ]);
            }
        }
        Icon::Shield => {
            line(&[(8., 1.6), (13.2, 3.8), (13.2, 7.8), (8., 14.4)]);
            line(&[(8., 14.4), (2.8, 7.8), (2.8, 3.8), (8., 1.6)]);
            line(&[(5.4, 8.), (7.2, 9.8), (10.6, 6.2)]);
        }
        Icon::List => {
            for y in [3.5, 8., 12.5] {
                painter.circle_filled(p(2.6, y), s, color);
                line(&[(5.4, y), (14., y)]);
            }
        }
        Icon::Search => {
            circle(7., 7., 4.2);
            line(&[(10.2, 10.2), (14., 14.)]);
        }
        Icon::Pencil => {
            line(&[(2.6, 13.4), (3.4, 10.4), (10.6, 3.2), (12.8, 5.4)]);
            line(&[(12.8, 5.4), (2.6, 13.4)]);
            line(&[(9.4, 4.4), (11.6, 6.6)]);
        }
        Icon::ChevronDown => line(&[(3.6, 6.2), (8., 10.6), (12.4, 6.2)]),
        Icon::Plug => {
            line(&[(5.0, 2.0), (5.0, 5.5)]);
            line(&[(11.0, 2.0), (11.0, 5.5)]);
            line(&[(3.5, 5.5), (12.5, 5.5)]);
            line(&[
                (4.5, 5.5),
                (4.5, 9.0),
                (5.5, 10.5),
                (10.5, 10.5),
                (11.5, 9.0),
                (11.5, 5.5),
            ]);
            line(&[(8.0, 10.5), (8.0, 14.5)]);
        }
    }
}
