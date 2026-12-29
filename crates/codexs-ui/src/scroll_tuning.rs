//! 滚轮手感调整：把 `MouseWheelUnit::Line` 步长提到 96 点，并绕开 egui 0.38.1 的 0.1s 指数平滑。
//!
//! 依据（egui 0.38.1 源码）：
//! - `WheelState::on_wheel_event` 把 `Line` 事件乘以 `InputOptions::line_scroll_speed`（默认 40 点/行），
//!   非平滑事件累加进 `unprocessed_wheel_delta`；`WheelState::after_events` 再用
//!   `exponential_smooth_factor(0.90, 0.1, dt)` 把剩余量按帧摊开（60fps 首帧只走约 31.9%）。
//! - `InputState::begin_pass` 在每帧开头把平滑后的 `wheel.smooth_wheel_delta` 抄进
//!   `InputState::smooth_scroll_delta`（`pub` 字段；`ScrollArea` 只读它并在消费后清零）。
//! - `Context::run_ui` 先调用插件 `on_begin_pass` 回调，再执行 `App::logic` / `App::ui`
//!   （eframe 的 `update` 走 `run_ui`），因此回调里覆盖 `smooth_scroll_delta` 能先于界面生效。
//! - 与 egui 对齐的边界：只有 `TouchPhase::Move` 累加位移（`Start` 只设状态、`End`/`Cancel` 清零）；
//!   本帧 `zoom_delta() != 1.0`（Ctrl/Command + 滚轮缩放）时 `smooth_scroll_delta` 写零，
//!   与 egui 用锁存修饰键判整帧 `is_zoom` 的口径一致，避免同帧混合修饰键既缩放又滚动。
//!
//! 本模块不改 `InputOptions::line_scroll_speed`（避免连带放大 Ctrl+滚轮缩放步长），
//! 也不改 `ScrollStyle` / `KineticScrollStyle`。

use std::sync::Arc;

use egui::{Event, InputOptions, MouseWheelUnit, Vec2, vec2};

/// `MouseWheelUnit::Line` 每行换算的点数；egui 默认 40 点/行，这里约 2.4 倍。
pub const WHEEL_LINE_SPEED: f32 = 96.0;

/// 在 egui 上下文上注册每帧 pass 开头的滚轮调整钩子。
pub fn install(ctx: &egui::Context) {
    ctx.on_begin_pass("codexs-wheel-tuning", Arc::new(|ui| apply(ui.ctx())));
}

/// 按本帧 `MouseWheel` 事件重算位移并覆盖 `smooth_scroll_delta`；无滚轮事件时写零，丢掉平滑尾巴。
/// 本帧有缩放（`zoom_delta() != 1.0`）时写零，与 egui 整帧 `is_zoom` 口径一致。
fn apply(ctx: &egui::Context) {
    let delta = if ctx.input(|i| i.zoom_delta()) != 1.0 {
        Vec2::ZERO
    } else {
        let opts = ctx.options(|o| o.input_options);
        ctx.input(|i| wheel_delta(&i.events, i.viewport_rect().height(), &opts))
    };
    ctx.input_mut(|i| i.smooth_scroll_delta = delta);
}

/// 纯函数：按 egui `WheelState::on_wheel_event` 的同一套换算求本帧滚轮位移。
fn wheel_delta(events: &[Event], page_height: f32, opts: &InputOptions) -> Vec2 {
    let mut total = Vec2::ZERO;
    for event in events {
        let Event::MouseWheel {
            unit,
            delta,
            phase,
            modifiers,
            ..
        } = event
        else {
            continue;
        };
        if !matches!(phase, egui::TouchPhase::Move) {
            continue;
        }
        if modifiers.matches_any(opts.zoom_modifier) {
            continue;
        }
        let mut step = match unit {
            MouseWheelUnit::Point => *delta,
            MouseWheelUnit::Line => *delta * WHEEL_LINE_SPEED,
            MouseWheelUnit::Page => *delta * page_height,
        };
        let is_horizontal = modifiers.matches_any(opts.horizontal_scroll_modifier);
        let is_vertical = modifiers.matches_any(opts.vertical_scroll_modifier);
        if is_horizontal && !is_vertical {
            step = vec2(step.x + step.y, 0.0);
        }
        if !is_horizontal && is_vertical {
            step = vec2(0.0, step.x + step.y);
        }
        total += step;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, MouseWheelSource, RawInput, TouchPhase};

    fn wheel(unit: MouseWheelUnit, delta: Vec2, modifiers: Modifiers) -> Event {
        wheel_in(TouchPhase::Move, unit, delta, modifiers)
    }

    fn wheel_in(
        phase: TouchPhase,
        unit: MouseWheelUnit,
        delta: Vec2,
        modifiers: Modifiers,
    ) -> Event {
        Event::MouseWheel {
            unit,
            delta,
            phase,
            source: MouseWheelSource::Unknown,
            modifiers,
        }
    }

    #[test]
    fn line_uses_tuned_speed() {
        let opts = InputOptions::default();
        let events = [wheel(
            MouseWheelUnit::Line,
            vec2(0.0, -1.0),
            Modifiers::NONE,
        )];
        assert_eq!(
            wheel_delta(&events, 600.0, &opts),
            vec2(0.0, -WHEEL_LINE_SPEED)
        );
    }

    #[test]
    fn point_is_one_to_one() {
        let opts = InputOptions::default();
        let events = [wheel(
            MouseWheelUnit::Point,
            vec2(3.0, -5.0),
            Modifiers::NONE,
        )];
        assert_eq!(wheel_delta(&events, 600.0, &opts), vec2(3.0, -5.0));
    }

    #[test]
    fn page_uses_viewport_height() {
        let opts = InputOptions::default();
        let events = [wheel(
            MouseWheelUnit::Page,
            vec2(0.0, -1.0),
            Modifiers::NONE,
        )];
        assert_eq!(wheel_delta(&events, 700.0, &opts), vec2(0.0, -700.0));
    }

    #[test]
    fn shift_scrolls_horizontally() {
        let opts = InputOptions::default();
        let events = [wheel(
            MouseWheelUnit::Line,
            vec2(0.0, -1.0),
            Modifiers::SHIFT,
        )];
        assert_eq!(
            wheel_delta(&events, 600.0, &opts),
            vec2(-WHEEL_LINE_SPEED, 0.0)
        );
    }

    #[test]
    fn alt_scrolls_vertically() {
        let opts = InputOptions::default();
        let events = [wheel(MouseWheelUnit::Line, vec2(1.0, 0.0), Modifiers::ALT)];
        assert_eq!(
            wheel_delta(&events, 600.0, &opts),
            vec2(0.0, WHEEL_LINE_SPEED)
        );
    }

    #[test]
    fn ctrl_zoom_is_skipped() {
        let opts = InputOptions::default();
        let events = [wheel(
            MouseWheelUnit::Line,
            vec2(0.0, -1.0),
            Modifiers::COMMAND,
        )];
        assert_eq!(wheel_delta(&events, 600.0, &opts), Vec2::ZERO);
    }

    #[test]
    fn multiple_events_sum() {
        let opts = InputOptions::default();
        let events = [
            wheel(MouseWheelUnit::Line, vec2(0.0, -1.0), Modifiers::NONE),
            wheel(MouseWheelUnit::Line, vec2(0.0, -0.5), Modifiers::NONE),
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ];
        assert_eq!(
            wheel_delta(&events, 600.0, &opts),
            vec2(0.0, -1.5 * WHEEL_LINE_SPEED)
        );
    }

    #[test]
    fn non_move_phases_are_ignored() {
        let opts = InputOptions::default();
        for phase in [TouchPhase::Start, TouchPhase::End, TouchPhase::Cancel] {
            let events = [wheel_in(
                phase,
                MouseWheelUnit::Line,
                vec2(0.0, -1.0),
                Modifiers::NONE,
            )];
            assert_eq!(wheel_delta(&events, 600.0, &opts), Vec2::ZERO, "{phase:?}");
        }
        let events = [wheel_in(
            TouchPhase::Move,
            MouseWheelUnit::Line,
            vec2(0.0, -1.0),
            Modifiers::NONE,
        )];
        assert_eq!(
            wheel_delta(&events, 600.0, &opts),
            vec2(0.0, -WHEEL_LINE_SPEED)
        );
    }

    #[test]
    fn zoom_frame_suppresses_scroll() {
        let ctx = egui::Context::default();
        install(&ctx);
        let input = RawInput {
            time: Some(0.0),
            events: vec![wheel(
                MouseWheelUnit::Line,
                vec2(0.0, -1.0),
                Modifiers::COMMAND,
            )],
            ..Default::default()
        };
        let mut seen = None;
        let out = ctx.run_ui(input, |ui| {
            seen = Some(ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta())));
        });
        out.drop_without_applying_deltas();
        let (scroll, zoom) = seen.expect("run_ui 执行了闭包");
        assert_eq!(scroll, Vec2::ZERO, "缩放帧不得同时滚动");
        assert_ne!(zoom, 1.0, "Ctrl+滚轮仍由 egui 走缩放");
    }

    #[test]
    fn install_overrides_smooth_scroll_delta() {
        let ctx = egui::Context::default();
        install(&ctx);
        let input = RawInput {
            time: Some(0.0),
            events: vec![wheel(
                MouseWheelUnit::Line,
                vec2(0.0, -1.0),
                Modifiers::NONE,
            )],
            ..Default::default()
        };
        let mut first = None;
        let out = ctx.run_ui(input, |ui| {
            first = Some(ui.input(|i| i.smooth_scroll_delta));
        });
        out.drop_without_applying_deltas();
        assert_eq!(first, Some(vec2(0.0, -WHEEL_LINE_SPEED)));

        let mut second = None;
        let out = ctx.run_ui(RawInput::default(), |ui| {
            second = Some(ui.input(|i| i.smooth_scroll_delta));
        });
        out.drop_without_applying_deltas();
        assert_eq!(second, Some(Vec2::ZERO), "下一帧不得残留平滑尾巴");
    }
}
