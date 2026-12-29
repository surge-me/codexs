//! 后台健康轮询：`/health` 请求放到后台线程，界面线程不再因后端不可达而卡顿。
//!
//! 以前在 `App::tick` 里同步 `fetch_health`（350ms 超时），而后端没起时 Windows 回环连接要约 2 秒
//! 才失败，界面每秒卡约 2 秒。现在每 1 秒发起一次后台请求，结果经 `TaskMessage::silent` 回主线程。

use std::time::Instant;

use eframe::egui;

use crate::actions;
use crate::app::{App, Page, TaskMessage};

/// 主循环每帧调用：到点（每 1 秒）、界面活跃且空闲、没有在飞请求时，发起一次后台 `/health`。
pub(crate) fn poll_tick(app: &mut App, ctx: &egui::Context, active: bool, now: f64) {
    if !active || app.busy.is_some() || app.health_inflight || now - app.last_poll < 1.0 {
        return;
    }
    app.last_poll = now;
    app.health_inflight = true;
    let cfg = app.cfg.clone();
    let tx = app.action_tx.clone();
    let ctx_bg = ctx.clone();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let result = actions::fetch_health(&cfg);
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let message = TaskMessage::silent(move |app| {
            let was_running = app.health.is_some();
            app.health = result.ok();
            app.health_inflight = false;
            if let Some(d) = &mut app.diag {
                d.poll_ms += elapsed_ms;
                d.poll_count += 1;
            }
            if was_running != app.health.is_some() && app.page == Page::Diagnostics {
                app.unmodeled_dirty = true;
            }
        });
        let _ = tx.send(message);
        ctx_bg.request_repaint();
    });
    ctx.request_repaint();
}
