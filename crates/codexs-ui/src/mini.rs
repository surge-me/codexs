//! 小窗模式：紧凑置顶视口（约 380×240）+ 后端状态与启动/停止/重载快捷按钮。
//!
//! 版式改 freefall popover（272）：surface 底、内边距 14；头部 DropMark 16 + Codexs 13 半粗 + 版本 +
//! 次按钮「回到主窗口」；第二行状态胶囊；PID/路由/管理地址放进 1 张 `field` 小卡；底部主「启动」/次「停止」「重载」。
//! `--smoke-render` 不进入小窗：`set_mini` 在冒烟模式下直接忽略。

use eframe::egui::{
    self, Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui, Vec2,
};

use crate::app::App;
use crate::theme;

pub const MINI_SIZE: Vec2 = Vec2::new(380.0, 240.0);
pub const MAIN_SIZE: Vec2 = Vec2::new(1280.0, 820.0);
pub const MAIN_MIN_SIZE: Vec2 = Vec2::new(980.0, 640.0);

/// 主界面侧栏底部状态行的「小窗」开关（状态文字在左，按钮靠右）。
pub fn sidebar_toggle(app: &mut App, ui: &mut Ui) {
    let theme = app.theme.clone();
    let resp = crate::widgets::secondary_button(ui, "小窗", &theme);
    let resp = crate::widgets::tip(resp, &theme, "切换到紧凑置顶小窗（状态 + 启动/停止/重载）");
    if resp.clicked() {
        let ctx = ui.ctx().clone();
        set_mini(app, &ctx, true);
    }
}

pub fn toggle_mini(app: &mut App, ctx: &egui::Context) {
    set_mini(app, ctx, !app.mini);
}

/// 切换小窗/主窗口视口：小窗 380×240 置顶且固定大小，主窗口 1280×820 可调整。
pub fn set_mini(app: &mut App, ctx: &egui::Context, on: bool) {
    if app.smoke.is_some() || app.mini == on {
        return;
    }
    app.mini = on;
    if on {
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(MINI_SIZE));
        ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(MINI_SIZE));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(MINI_SIZE));
        ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::AlwaysOnTop,
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Codexs 小窗".to_string()));
    } else {
        ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(Vec2::new(
            f32::INFINITY,
            f32::INFINITY,
        )));
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(MAIN_MIN_SIZE));
        ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(MAIN_SIZE));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::Normal,
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Codexs".to_string()));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// 显示主窗口并置前：若当前在小窗则恢复 1280×820 普通窗口。
pub fn show_main(app: &mut App, ctx: &egui::Context) {
    if app.mini {
        set_mini(app, ctx, false);
        return;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

fn status(app: &App) -> (String, egui::Color32, egui::Color32) {
    let theme = &app.theme;
    match &app.health {
        Some(h) => (format!("运行中 · {}", h.version), theme.success, theme.ink),
        None if app.last_poll == f64::NEG_INFINITY => (
            "正在检测服务…".to_string(),
            theme::ff::SKY,
            theme.text_secondary,
        ),
        None => (
            "服务已停止".to_string(),
            theme.text_weak,
            theme.text_secondary,
        ),
    }
}

/// 小窗内容：头部（DropMark + 标题 + 版本 + 回到主窗口）、状态胶囊、信息小卡、横幅与快捷按钮。
pub fn show_mini(app: &mut App, ui: &mut Ui) {
    let theme = app.theme.clone();
    let ctx = ui.ctx().clone();
    let frame = Frame::new()
        .fill(theme.surface)
        .inner_margin(Margin::same(14));
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            crate::ff_ui::drop_mark(ui, 16.0);
            ui.add(Label::new(theme::bold("Codexs", 13.0, theme.ink)));
            ui.add(Label::new(
                RichText::new(format!("v{}", codexs_core::VERSION))
                    .size(11.0)
                    .color(theme.text_weak),
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let back = crate::widgets::secondary_button(ui, "回到主窗口", &theme);
                if back.clicked() {
                    show_main(app, &ctx);
                }
            });
        });
        let (status_text, dot_color, status_color) = status(app);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let dot = theme::status_dot(ui, dot_color, 6.0);
            theme::tip(dot, &theme, "本地服务状态，每 1 秒检查一次");
            ui.add(Label::new(
                RichText::new(status_text).size(13.0).color(status_color),
            ));
            if let Some(busy) = &app.busy {
                ui.add(Label::new(
                    RichText::new(format!("正在执行：{busy}…"))
                        .size(12.5)
                        .color(theme::ff::SKY),
                ));
            }
        });
        let running = app.health.is_some();
        let pid = if running {
            codexs_ctl::server::read_pid_file(&app.config_path)
                .ok()
                .map(|pid| pid.to_string())
                .unwrap_or_else(|| "—".to_string())
        } else {
            "—".to_string()
        };
        let routes = app
            .health
            .as_ref()
            .and_then(|h| h.routes)
            .or_else(|| app.routes_count.as_ref().ok().map(|n| *n as u64))
            .map_or_else(|| "—".to_string(), |n| format!("{n} 条"));
        let info_card = Frame::new()
            .fill(theme.field)
            .stroke(Stroke::new(1.0, theme.line))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8));
        info_card.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(14.0, 4.0);
            let mono = |text: String| {
                RichText::new(text)
                    .monospace()
                    .size(12.0)
                    .color(theme.text_weak)
            };
            ui.horizontal(|ui| {
                ui.add(Label::new(mono(format!("PID {pid}"))));
                ui.add(Label::new(mono(format!("路由 {routes}"))));
            });
            ui.add(Label::new(mono(format!(
                "管理 {}",
                app.cfg.server.admin_listen
            ))));
        });
        if let Some(banner) = &app.banner {
            let color = if banner.is_error {
                theme.danger_ink
            } else {
                theme.text_secondary
            };
            ui.add(Label::new(
                RichText::new(&banner.text).size(12.5).color(color),
            ));
        }
        ui.add_space(4.0);
        let busy = app.busy.is_some();
        ui.horizontal(|ui| {
            let start = ui
                .add_enabled_ui(!busy && !running, |ui| {
                    crate::ff_ui::primary_button(ui, "启动")
                })
                .inner;
            if start.clicked() {
                app.spawn_server_action(&ctx, codexs_ctl::ServerCmd::Start);
            }
            let stop = ui
                .add_enabled_ui(!busy && running, |ui| {
                    crate::widgets::secondary_button(ui, "停止", &theme)
                })
                .inner;
            if stop.clicked() {
                app.spawn_server_action(&ctx, codexs_ctl::ServerCmd::Stop);
            }
            let reload = ui
                .add_enabled_ui(!busy, |ui| {
                    crate::widgets::secondary_button(ui, "重载", &theme)
                })
                .inner;
            if reload.clicked() {
                app.spawn_server_action(&ctx, codexs_ctl::ServerCmd::Reload);
            }
        });
    });
}
