//! `theme` 单元测试（从 `main.rs` 内联模块迁出并重写）：固定 freefall 深色 token 逐值、
//! WCAG 对比度实算、停读 Codex chrome 颜色、字号读取、缺失/损坏回落与 `Theme::apply` 同步。

use std::path::Path;

use egui::{Color32, Context, CornerRadius, FontId, TextStyle, Theme as EguiTheme};

use crate::theme::{Theme, ff as sky, parse_font_size};

fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

fn wcag_luminance(rgb: [u8; 3]) -> f64 {
    let channel = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

fn wcag_contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (wcag_luminance(a), wcag_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn fixed_tokens_match_freefall_dark_palette() {
    let t = Theme::default();
    let rgb = |r, g, b| Color32::from_rgb(r, g, b);
    assert_eq!(t.surface, rgb(0x1D, 0x1F, 0x26));
    assert_eq!(t.sidebar, rgb(0x15, 0x17, 0x1C));
    assert_eq!(t.field, rgb(0x15, 0x17, 0x1C));
    assert_eq!(t.card, rgb(0x22, 0x25, 0x2D));
    assert_eq!(t.raised, rgb(0x22, 0x25, 0x2D));
    assert_eq!(t.hover, rgb(0x2A, 0x2C, 0x33));
    assert_eq!(t.selected, rgb(0x37, 0x39, 0x3F));
    assert_eq!(
        t.line,
        Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 23)
    );
    assert_eq!(t.line.a(), 23);
    assert_eq!(
        t.button_border,
        Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 41)
    );
    assert_eq!(t.button_border.a(), 41);
    assert_eq!(t.ink, rgb(0xF3, 0xF4, 0xF7));
    assert_eq!(t.text_secondary, rgb(0xA4, 0xA9, 0xB5));
    assert_eq!(t.text_weak, rgb(0x8E, 0x94, 0xA1));
    assert_eq!(t.accent, rgb(0xFF, 0x72, 0x46));
    assert_eq!(t.success, rgb(0x38, 0xC9, 0x8B));
    assert_eq!(t.danger, rgb(0xFF, 0x55, 0x77));
    assert_eq!(t.danger_bg, rgb(0x46, 0x29, 0x35));
    assert_eq!(t.danger_ink, rgb(0xFB, 0x85, 0x9D));
    assert_eq!((t.sans_size, t.code_size), (14.0, 13.0));
    // 与 `ff` 模块同值 token 保持单一真源。
    assert_eq!(t.accent, sky::CANOPY);
    assert_eq!(t.success, sky::LANDED);
    assert_eq!(t.danger, sky::CUTAWAY);
    assert_eq!((t.card, t.raised), (sky::CARD, sky::CARD));
    assert_eq!(
        (t.sidebar, t.field),
        (sky::SURFACE_SUNKEN, sky::SURFACE_SUNKEN)
    );
    assert_eq!(t.text_weak, sky::NEUTRAL);
    assert_eq!(t.line, sky::HAIRLINE);
    assert_eq!(t.button_border, sky::HAIRLINE_STRONG);
    assert_eq!(sky::NEUTRAL, rgb(0x8E, 0x94, 0xA1));
    assert_eq!(sky::CARD, rgb(0x22, 0x25, 0x2D));
    assert_eq!(sky::SURFACE_SUNKEN, rgb(0x15, 0x17, 0x1C));
    assert_eq!(sky::HAIRLINE.a(), 23);
    assert_eq!(sky::HAIRLINE_STRONG.a(), 41);
}

#[test]
fn fixed_tokens_meet_wcag_aa_on_surface_and_field() {
    let t = Theme::default();
    for (name, fg) in [
        ("ink", t.ink),
        ("text_secondary", t.text_secondary),
        ("text_weak", t.text_weak),
        ("accent", t.accent),
        ("success", t.success),
        ("danger", t.danger),
    ] {
        for (bg_name, bg) in [("surface", t.surface), ("field", t.field)] {
            let c = wcag_contrast(rgb(fg), rgb(bg));
            assert!(c >= 4.5, "{name}/{bg_name} 应过 WCAG AA：{c:.3}");
        }
    }
}

#[test]
fn weak_text_and_danger_text_contrast_stay_readable() {
    let t = Theme::default();
    let weak = rgb(t.text_weak);
    for (name, bg) in [
        ("surface", t.surface),
        ("field", t.field),
        ("card", t.card),
        ("hover", t.hover),
    ] {
        let c = wcag_contrast(weak, rgb(bg));
        assert!(c >= 4.5, "text_weak/{name} 应过 AA：{c:.3}");
    }
    // 原 ink3 `#6D7380` 在 surface 上仅约 3.46:1 不过 AA，故 text_weak 提亮到 `#8E94A1`（约 5.41:1）。
    let ink3 = wcag_contrast([0x6D, 0x73, 0x80], rgb(t.surface));
    assert!(ink3 < 4.5, "ink3 原值不应过 AA：{ink3:.3}");
    let source = include_str!("theme.rs");
    assert!(source.contains("3.46") && source.contains("5.41") && source.contains("AA"));
    let c = wcag_contrast(rgb(t.danger_ink), rgb(t.danger_bg));
    assert!(c >= 4.5, "danger_ink/danger_bg 应过 AA：{c:.3}");
}

#[test]
fn primary_action_contrast_tradeoff_matches_comment() {
    let white = [255, 255, 255];
    let action = wcag_contrast(rgb(sky::ACTION), white);
    let canopy = wcag_contrast(rgb(sky::CANOPY), white);
    assert!(action >= 4.5, "ACTION 白字应过 AA：{action:.3}");
    assert!(canopy < 4.5, "canopy 白字不应过 AA：{canopy:.3}");
    assert!(
        (action - 5.08).abs() < 0.05,
        "ACTION 白字约 5.08:1：{action:.3}"
    );
    assert!(
        (canopy - 2.71).abs() < 0.05,
        "canopy 白字约 2.71:1：{canopy:.3}"
    );
    for (name, pressed, hovered) in [
        ("base", false, false),
        ("hover", false, true),
        ("pressed", true, false),
    ] {
        let fill = crate::ff_ui::primary_fill(true, pressed, hovered);
        let c = wcag_contrast(rgb(fill), white);
        assert!(c >= 4.5, "主按钮 {name} 白字应过 AA：{c:.3}");
    }
    let source = include_str!("theme.rs");
    assert!(source.contains("5.08") && source.contains("2.71") && source.contains("AA"));
    assert!(source.contains("6.05") && source.contains("7.29"));
}

#[test]
fn tinted_badge_text_meets_wcag_aa() {
    let t = Theme::default();
    for (name, color) in [
        ("CANOPY", sky::CANOPY),
        ("HOLD", sky::HOLD),
        ("CUTAWAY", sky::CUTAWAY),
        ("SKY", sky::SKY),
        ("LANDED", sky::LANDED),
        ("NEUTRAL", sky::NEUTRAL),
    ] {
        let fill = crate::ff_ui::badge_fill(&t, color);
        assert_eq!(fill, t.surface.lerp_to_gamma(color, 0.2));
        let c = wcag_contrast(rgb(fill), rgb(t.ink));
        assert!(c >= 4.5, "{name} 徽章 ink 字/底应过 AA：{c:.3}");
    }
}

#[test]
fn theme_apply_sets_freefall_visuals() {
    let ctx = Context::default();
    let t = Theme::default();
    t.apply(&ctx);
    assert_eq!(ctx.theme(), EguiTheme::Dark);
    let style = ctx.style_of(EguiTheme::Dark);
    let v = &style.visuals;
    assert_eq!(v.panel_fill, t.surface);
    assert_eq!(v.window_fill, t.card);
    assert_eq!(v.hyperlink_color, t.accent);
    assert_eq!(v.warn_fg_color, sky::HOLD);
    assert_eq!(v.error_fg_color, t.danger);
    assert_eq!(v.window_corner_radius, CornerRadius::same(12));
    assert_eq!(v.menu_corner_radius, CornerRadius::same(10));
    assert_eq!(
        v.widgets.noninteractive.corner_radius,
        CornerRadius::same(8)
    );
    assert_eq!(v.selection.bg_fill, t.surface.lerp_to_gamma(t.accent, 0.45));
    assert_eq!(
        style.text_styles.get(&TextStyle::Body),
        Some(&FontId::proportional(t.sans_size))
    );
    assert_eq!(
        style.text_styles.get(&TextStyle::Monospace),
        Some(&FontId::monospace(t.code_size))
    );
}

#[test]
fn theme_ignores_codex_chrome_colors_and_keeps_font_sizes() {
    let text = "[desktop]\nsansFontSize = 16\ncodeFontSize = 12\n\
[desktop.appearanceDarkChromeTheme]\nsurface = \"#202020\"\nink = \"#ffffff\"\naccent = \"#112233\"\n\
[desktop.appearanceDarkChromeTheme.semanticColors]\ndiffAdded = \"#00ff00\"\ndiffRemoved = \"#ff0000\"\nskill = \"#abcdef\"\n";
    let doc: toml::Value = toml::from_str(text).expect("测试 TOML 应可解析");
    let t = Theme::from_toml(Some(&doc));
    let fixed = Theme::default();
    assert_eq!(t.surface, fixed.surface);
    assert_eq!(t.surface, Color32::from_rgb(0x1D, 0x1F, 0x26));
    assert_eq!(t.ink, fixed.ink);
    assert_eq!(t.accent, fixed.accent);
    assert_eq!(t.accent, Color32::from_rgb(0xFF, 0x72, 0x46));
    assert_eq!(t.success, fixed.success);
    assert_eq!(t.danger, fixed.danger);
    assert_eq!(t.card, fixed.card);
    assert_eq!(t.line, fixed.line);
    assert_eq!((t.sans_size, t.code_size), (16.0, 12.0));
}

#[test]
fn theme_load_missing_or_corrupt_file_uses_fixed_defaults() {
    let missing = Theme::load(Path::new("definitely-missing-codex-config.toml"));
    assert_eq!(missing, Theme::default());
    assert_eq!(Theme::from_toml(None), Theme::default());
    // 损坏 TOML：读取失败回落固定主题与缺省字号。
    let path =
        std::env::temp_dir().join(format!("codexs-theme-corrupt-{}.toml", std::process::id()));
    std::fs::write(&path, "[desktop\nsansFontSize = ").expect("应能写入临时配置");
    let corrupt = Theme::load(&path);
    let _ = std::fs::remove_file(&path);
    assert_eq!(corrupt, Theme::default());
    // 非法字号（越界 / 非数字）回落 14/13。
    let doc: toml::Value =
        toml::from_str("[desktop]\nsansFontSize = 99\ncodeFontSize = \"bad\"\n").expect("应可解析");
    assert_eq!(Theme::from_toml(Some(&doc)), Theme::default());
}

#[test]
fn font_size_parsing_handles_int_float_string_and_range() {
    let int = |n| toml::Value::Integer(n);
    assert_eq!(parse_font_size(&int(14)), Some(14.0));
    assert_eq!(parse_font_size(&toml::Value::Float(13.5)), Some(13.5));
    let text = toml::Value::String("15".into());
    assert_eq!(parse_font_size(&text), Some(15.0));
    for bad in [int(0), int(100), toml::Value::Boolean(true)] {
        assert_eq!(parse_font_size(&bad), None, "bad={bad:?}");
    }
}

// ---- ff_ui / widgets 换肤（264） ----

fn headless_input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    }
}

#[test]
fn pill_kind_neutral_uses_neutral_token() {
    use crate::ff_ui::PillKind;
    assert_eq!(PillKind::Landed.color(), sky::LANDED);
    assert_eq!(PillKind::Sky.color(), sky::SKY);
    assert_eq!(PillKind::Hold.color(), sky::HOLD);
    assert_eq!(PillKind::Cutaway.color(), sky::CUTAWAY);
    assert_eq!(PillKind::Neutral.color(), sky::NEUTRAL);
    assert_eq!(sky::NEUTRAL, Color32::from_rgb(0x8E, 0x94, 0xA1));
    for kind in [
        PillKind::Landed,
        PillKind::Sky,
        PillKind::Hold,
        PillKind::Cutaway,
        PillKind::Neutral,
    ] {
        let c = wcag_contrast(rgb(kind.color()), rgb(sky::STRATOS));
        assert!(c >= 4.5, "{kind:?} 状态点/字在 STRATOS 上应过 AA：{c:.3}");
    }
}

#[test]
fn segment_bg_covers_selected_hover_and_disabled() {
    use crate::ff_ui::{segment_bg, segment_track};
    let theme = Theme::default();
    assert_eq!(segment_bg(true, false, true, &theme), sky::CARD_ON);
    assert_eq!(segment_bg(true, true, true, &theme), sky::CARD_ON);
    assert_eq!(segment_bg(true, false, false, &theme), sky::CARD_ON);
    assert_eq!(segment_bg(false, true, true, &theme), theme.hover);
    assert_eq!(
        segment_bg(false, false, true, &theme),
        segment_track(&theme)
    );
    assert_eq!(
        segment_bg(false, true, false, &theme),
        segment_track(&theme),
        "禁用态悬停不应换底"
    );
    assert_ne!(segment_bg(false, true, true, &theme), segment_track(&theme));
    assert_eq!(segment_track(&theme), theme.surface);
}

#[test]
fn page_head_allocates_actual_height_and_draws_hairline() {
    use crate::ff_ui::{PillKind, page_head};
    let theme = Theme::default();
    let ctx = Context::default();
    let mut advanced = 0.0_f32;
    let mut actions_called = false;
    let mut returned = 0_u32;
    let output = ctx.run_ui(headless_input(), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let before = ui.cursor().top();
        returned = page_head(
            ui,
            &theme,
            "页面标题",
            "页面副标题",
            Some(("已加载", PillKind::Landed)),
            |ui| {
                actions_called = true;
                ui.label("操作");
                42_u32
            },
        );
        advanced = ui.cursor().top() - before;
    });
    let (mut hairline, mut hairline_w, mut has_title, mut has_sub) = (false, 0.0_f32, false, false);
    for cs in &output.shapes {
        match &cs.shape {
            egui::Shape::Rect(r)
                if r.fill == theme.line && (r.rect.height() - 1.0).abs() < 0.01 =>
            {
                hairline = true;
                hairline_w = hairline_w.max(r.rect.width());
            }
            egui::Shape::Text(t) => {
                let text = t.galley.job.text.as_str();
                has_title |= text.contains("页面标题");
                has_sub |= text.contains("页面副标题");
            }
            _ => {}
        }
    }
    output.drop_without_applying_deltas();

    let ctx2 = Context::default();
    let mut called = false;
    let out2 = ctx2.run_ui(headless_input(), |ui| {
        page_head(ui, &theme, "无胶囊", "副标题", None, |_| {
            called = true;
        });
    });
    out2.drop_without_applying_deltas();

    assert_eq!(returned, 42);
    assert!(actions_called, "actions 闭包应被调用");
    assert!(
        (40.0..120.0).contains(&advanced),
        "page_head 游标推进应≈内容实际高度：{advanced}"
    );
    assert!(hairline, "page_head 底部应绘制 1px hairline");
    assert!(hairline_w > 300.0, "hairline 应铺满列宽：{hairline_w}");
    assert!(has_title && has_sub, "page_head 应绘制标题与副标题");
    assert!(called);
}

#[test]
fn badge_renders_tinted_fill_and_ink_text() {
    use crate::ff_ui::badge_fill;
    let theme = Theme::default();
    let ctx = Context::default();
    let output = ctx.run_ui(headless_input(), |ui| {
        crate::widgets::badge(ui, &theme, "正常", sky::LANDED);
    });
    let expected = badge_fill(&theme, sky::LANDED);
    let (mut fill_ok, mut ink_ok) = (false, false);
    for cs in &output.shapes {
        match &cs.shape {
            egui::Shape::Rect(r)
                if r.fill == expected && r.corner_radius == CornerRadius::same(6) =>
            {
                fill_ok = true;
            }
            egui::Shape::Text(t)
                if t.galley.job.text.contains("正常")
                    && t.galley
                        .job
                        .sections
                        .iter()
                        .any(|s| s.format.color == theme.ink) =>
            {
                ink_ok = true;
            }
            _ => {}
        }
    }
    output.drop_without_applying_deltas();
    assert_eq!(expected, theme.surface.lerp_to_gamma(sky::LANDED, 0.2));
    assert!(fill_ok, "badge 应绘制 tinted 底与圆角 6");
    assert!(ink_ok, "badge 文字应为 theme.ink");
}

#[test]
fn widgets_primary_button_uses_same_fill_as_ff_ui() {
    use crate::ff_ui::primary_fill;
    let theme = Theme::default();
    let expected = primary_fill(true, false, false);
    assert_eq!(expected, sky::ACTION);
    let render = |widgets: bool| -> Vec<Color32> {
        let ctx = Context::default();
        let output = ctx.run_ui(headless_input(), |ui| {
            if widgets {
                crate::widgets::primary_button(ui, "保存", &theme);
            } else {
                crate::ff_ui::primary_button(ui, "保存");
            }
        });
        let fills = output
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.corner_radius == CornerRadius::same(9) => Some(r.fill),
                _ => None,
            })
            .collect();
        output.drop_without_applying_deltas();
        fills
    };
    assert_eq!(render(true), vec![expected]);
    assert_eq!(render(false), vec![expected]);
}

#[test]
fn toggle_switch_is_32x19_and_marks_changed_on_click() {
    let theme = Theme::default();
    let ctx = Context::default();
    let mut on = false;
    let mut size = egui::Vec2::ZERO;
    let mut rect = egui::Rect::NOTHING;
    let mut changed = false;
    let out1 = ctx.run_ui(headless_input(), |ui| {
        let r = crate::widgets::toggle_switch_salted(ui, &mut on, &theme, "test-toggle");
        size = r.rect.size();
        rect = r.rect;
        changed = r.changed();
    });
    out1.drop_without_applying_deltas();
    let (changed1, on1) = (changed, on);
    let pos = rect.center();
    let press = egui::RawInput {
        screen_rect: headless_input().screen_rect,
        events: vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            },
        ],
        ..Default::default()
    };
    let out2 = ctx.run_ui(press, |ui| {
        let r = crate::widgets::toggle_switch_salted(ui, &mut on, &theme, "test-toggle");
        changed = r.changed();
    });
    out2.drop_without_applying_deltas();
    let (changed2, on2) = (changed, on);
    let release = egui::RawInput {
        screen_rect: headless_input().screen_rect,
        events: vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }],
        ..Default::default()
    };
    let out3 = ctx.run_ui(release, |ui| {
        let r = crate::widgets::toggle_switch_salted(ui, &mut on, &theme, "test-toggle");
        changed = r.changed();
    });
    out3.drop_without_applying_deltas();
    let (changed3, on3) = (changed, on);
    assert_eq!(size, egui::vec2(32.0, 19.0));
    assert!(!changed1 && !on1);
    assert!(!changed2 && !on2, "按下未松开不应切换");
    assert!(changed3 && on3, "释放后应切换并标记 changed");
}

#[test]
fn input_focus_stroke_is_canopy_60_percent() {
    let theme = Theme::default();
    let stroke = crate::widgets::focus_stroke(&theme);
    assert_eq!(stroke.width, 1.5);
    assert_eq!(
        stroke.color,
        Color32::from_rgba_unmultiplied(0xFF, 0x72, 0x46, 153)
    );
    assert_eq!(stroke.color.a(), 153);
    for (name, text_input) in [("text_input", true), ("search_box", false)] {
        let ctx = Context::default();
        theme.apply(&ctx); // 与真实窗口一致：interact_size.y = 28 决定 TextEdit 最小高度
        let mut value = String::new();
        let output = ctx.run_ui(headless_input(), |ui| {
            if text_input {
                crate::widgets::text_input(ui, &theme, &mut value, 200.0, "占位", true, "t");
            } else {
                crate::widgets::search_box(ui, &theme, &mut value, "搜索", 200.0, "s");
            }
        });
        let (mut has_frame, mut frame_h) = (false, 0.0_f32);
        for cs in &output.shapes {
            if let egui::Shape::Rect(r) = &cs.shape {
                if r.fill == theme.surface
                    && r.stroke.color == theme.button_border
                    && r.corner_radius == CornerRadius::same(8)
                {
                    has_frame = true;
                    frame_h = frame_h.max(r.rect.height());
                }
            }
        }
        output.drop_without_applying_deltas();
        assert!(
            has_frame,
            "{name} 应为 surface 底 + 1px button_border + 圆角 8"
        );
        if name == "search_box" {
            assert!(
                (28.0..=36.0).contains(&frame_h),
                "search_box 高度应 28..=36（约 32）：{frame_h}"
            );
        }
    }
}

#[test]
fn card_with_returns_trailing_closure_value() {
    use crate::ff_ui::card_with;
    let theme = Theme::default();
    let ctx = Context::default();
    let mut got = 0_u8;
    let output = ctx.run_ui(headless_input(), |ui| {
        got = card_with(
            ui,
            &theme,
            crate::theme::Icon::Sliders,
            "卡片",
            |ui| {
                ui.label("右侧");
                7_u8
            },
            |ui| {
                ui.label("正文");
            },
        );
    });
    output.drop_without_applying_deltas();
    assert_eq!(got, 7);
}

#[test]
fn row_padding_and_section_header_follow_freefall_caption() {
    assert_eq!(crate::theme::ROW_PAD_Y, 10.0);
    let theme = Theme::default();
    let ctx = Context::default();
    let output = ctx.run_ui(headless_input(), |ui| {
        crate::theme::section_header(ui, &theme, "分组", |_| ());
    });
    let caption = output.shapes.iter().any(|cs| {
        matches!(&cs.shape, egui::Shape::Text(t)
            if t.galley.job.text == "分组"
                && t.galley
                    .job
                    .sections
                    .iter()
                    .any(|s| s.format.color == theme.text_weak))
    });
    output.drop_without_applying_deltas();
    assert!(caption, "section_header 应为 caption 弱文字色");
}
