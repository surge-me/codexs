//! 主题：固定 freefall 深色 token（仿 `walidboulanouar/freefall` 设计语言），
//! 只从 Codex 客户端 `config.toml` 读取 `[desktop]` 字号（`sansFontSize`/`codeFontSize`）。
//!
//! 263 起停读 `[desktop.appearanceDarkChromeTheme]` 全部颜色键：全站共享一套固定深色 token，
//! 才能让 `ff_ui` 与 `widgets.rs` 只有单一真源，并保证主按钮、徽章、弱文字等
//! 对比度取舍在用户改 Codex 主题后仍然成立。逐值映射与对比度见 262 报告 §2.1。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Label, RichText, Stroke,
    TextStyle, Vec2, Visuals, style::WidgetVisuals,
};

// 固定深色 token（262 报告 §2.1）：与 `ff` 模块同值的项直接复用，保证单一真源。
const FIXED_SURFACE: Color32 = Color32::from_rgb(0x1D, 0x1F, 0x26); // #1D1F26（Theme.swift#L30）
const FIXED_HOVER: Color32 = Color32::from_rgb(0x2A, 0x2C, 0x33); // #2A2C33（surface→ink 6%）
const FIXED_SELECTED: Color32 = Color32::from_rgb(0x37, 0x39, 0x3F); // #37393F（surface→ink 12%）
const FIXED_INK: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF7); // #F3F4F7（Theme.swift#L25）
const FIXED_TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA4, 0xA9, 0xB5); // #A4A9B5（ink2，Theme.swift#L26）
const FIXED_DANGER_BG: Color32 = Color32::from_rgb(0x46, 0x29, 0x35); // #462935（surface→cutaway 18%）
const FIXED_DANGER_INK: Color32 = Color32::from_rgb(0xFB, 0x85, 0x9D); // #FB859D（cutaway→ink 30%）
const DEFAULT_SANS_SIZE: f32 = 14.0;
const DEFAULT_CODE_SIZE: f32 = 13.0;

/// 半粗字体族（优先 `msyhbd.ttc` / `msyhsb.ttc`，缺失时回落到正文字体）。
pub const BOLD_FAMILY: &str = "semibold";
pub(crate) const ROW_PAD_Y: f32 = 10.0;
pub(crate) const COL_GAP: f32 = 24.0;

/// 解析字号：整数、浮点或数字字符串，限定 8..=48；其它返回 `None`。
pub fn parse_font_size(value: &toml::Value) -> Option<f32> {
    let size = match value {
        toml::Value::Integer(i) => *i as f32,
        toml::Value::Float(f) => *f as f32,
        toml::Value::String(s) => s.trim().parse::<f32>().ok()?,
        _ => return None,
    };
    (size.is_finite() && (8.0..=48.0).contains(&size)).then_some(size)
}

fn nested<'a>(doc: &'a toml::Value, path: &[&str]) -> Option<&'a toml::Value> {
    let mut current = doc;
    for key in path {
        current = current.as_table()?.get(*key)?;
    }
    Some(current)
}

/// 界面主题：固定 freefall 深色 token（262 报告 §2.1）+ 用户字号偏好。
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub surface: Color32,
    pub sidebar: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub field: Color32,
    pub line: Color32,
    pub button_border: Color32,
    pub ink: Color32,
    pub text_secondary: Color32,
    pub text_weak: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_ink: Color32,
    pub sans_size: f32,
    pub code_size: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::fixed(DEFAULT_SANS_SIZE, DEFAULT_CODE_SIZE)
    }
}

impl Theme {
    /// 读取 `<codex_home>/config.toml`；只取 `[desktop]` 字号，文件缺失或解析失败时回落缺省字号。
    pub fn load(codex_config: &Path) -> Self {
        let doc = std::fs::read_to_string(codex_config)
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok());
        Self::from_toml(doc.as_ref())
    }

    /// 从已解析的 TOML 读取 `[desktop] sansFontSize/codeFontSize`（缺省 14/13）；
    /// 停读 `[desktop.appearanceDarkChromeTheme]` 全部颜色键，颜色固定为 freefall 深色 token。
    pub fn from_toml(doc: Option<&toml::Value>) -> Self {
        let get = |path: &[&str]| doc.and_then(|d| nested(d, path));
        let size = |key: &str, default: f32| {
            get(&["desktop", key])
                .and_then(parse_font_size)
                .unwrap_or(default)
        };
        let sans = size("sansFontSize", DEFAULT_SANS_SIZE);
        let code = size("codeFontSize", DEFAULT_CODE_SIZE);
        Self::fixed(sans, code)
    }

    /// 固定深色 token + 指定字号（`Theme::default()` 即此值）。
    fn fixed(sans_size: f32, code_size: f32) -> Self {
        Self {
            surface: FIXED_SURFACE,               // #1D1F26
            sidebar: ff::SURFACE_SUNKEN,          // #15171C
            hover: FIXED_HOVER,                   // #2A2C33
            selected: FIXED_SELECTED,             // #37393F
            card: ff::CARD,                       // #22252D
            raised: ff::CARD,                     // #22252D
            field: ff::SURFACE_SUNKEN,            // #15171C
            line: ff::HAIRLINE,                   // #FFFFFF@0.09（alpha 23）
            button_border: ff::HAIRLINE_STRONG,   // #FFFFFF@0.16（alpha 41）
            ink: FIXED_INK,                       // #F3F4F7
            text_secondary: FIXED_TEXT_SECONDARY, // #A4A9B5
            text_weak: ff::NEUTRAL,               // #8E94A1（提亮自 ink3 #6D7380）
            accent: ff::CANOPY,                   // #FF7246
            success: ff::LANDED,                  // #38C98B
            danger: ff::CUTAWAY,                  // #FF5577
            danger_bg: FIXED_DANGER_BG,           // #462935
            danger_ink: FIXED_DANGER_INK,         // #FB859D
            sans_size,
            code_size,
        }
    }

    /// 应用字体与全局 `Visuals`/`Style`：window 圆角 12、menu 10、widget 8；
    /// selection/hyperlink 用 canopy、warn 用 hold、error 用 cutaway，固定深色偏好。
    pub fn apply(&self, ctx: &egui::Context) {
        setup_fonts(ctx);
        let mut v = Visuals::dark();
        v.override_text_color = Some(self.ink);
        v.weak_text_color = Some(self.text_secondary);
        v.hyperlink_color = self.accent; // canopy
        v.error_fg_color = self.danger; // cutaway
        v.warn_fg_color = ff::HOLD; // hold
        v.panel_fill = self.surface;
        v.window_fill = self.card;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.faint_bg_color = self.card;
        v.extreme_bg_color = self.field;
        v.code.bg_color = self.card;
        v.code.stroke = Stroke::NONE;
        v.code.corner_radius = CornerRadius::same(6);
        v.selection.bg_fill = self.surface.lerp_to_gamma(self.accent, 0.45); // 选中底用 canopy
        v.selection.stroke = Stroke::new(1.0, self.ink);
        let widget = |fill: Color32, border: Color32| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::new(1.0, border),
            corner_radius: CornerRadius::same(8),
            fg_stroke: Stroke::new(1.0, self.ink),
            expansion: 0.0,
        };
        v.widgets.noninteractive = widget(self.surface, self.line);
        v.widgets.inactive = widget(self.field, self.line);
        v.widgets.hovered = widget(self.hover, self.button_border);
        v.widgets.active = widget(self.selected, self.accent);
        v.widgets.open = widget(self.field, self.line);
        ctx.set_theme(egui::ThemePreference::Dark);
        let theme = self.clone();
        ctx.all_styles_mut(move |style| {
            style.visuals = v.clone();
            style.spacing.item_spacing = Vec2::new(8.0, 6.0);
            style.spacing.button_padding = Vec2::new(12.0, 6.0);
            style.spacing.interact_size.y = 28.0;
            style.spacing.scroll.bar_width = 8.0;
            style.text_styles.extend([
                (TextStyle::Body, FontId::proportional(theme.sans_size)),
                (TextStyle::Button, FontId::proportional(theme.sans_size)),
                (TextStyle::Small, FontId::proportional(12.0)),
                (TextStyle::Heading, font_bold(20.0)),
                (TextStyle::Monospace, FontId::monospace(theme.code_size)),
            ]);
        });
    }
}

/// 注册中文字体：`msyh.ttc` 作为 Proportional 首选、Monospace 末尾回退；
/// `msyhbd.ttc`（半粗）注册为 [`BOLD_FAMILY`]。找不到文件时退回 egui 默认字体（不崩）。
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir"));
    let read = |name: &str| {
        root.as_ref()
            .and_then(|r| std::fs::read(PathBuf::from(r).join("Fonts").join(name)).ok())
    };
    if let Some(bytes) = read("msyh.ttc") {
        fonts
            .font_data
            .insert("msyh".into(), Arc::new(FontData::from_owned(bytes)));
        let prop = FontFamily::Proportional;
        fonts
            .families
            .entry(prop)
            .or_default()
            .insert(0, "msyh".into());
        let mono = FontFamily::Monospace;
        fonts.families.entry(mono).or_default().push("msyh".into());
    }
    if let Some(bytes) = ["msyhbd.ttc", "msyhsb.ttc"].into_iter().find_map(read) {
        fonts
            .font_data
            .insert("semibold".into(), Arc::new(FontData::from_owned(bytes)));
        let bold = FontFamily::Name(BOLD_FAMILY.into());
        fonts
            .families
            .entry(bold)
            .or_default()
            .insert(0, "semibold".into());
    }
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let bold = fonts
        .families
        .entry(FontFamily::Name(BOLD_FAMILY.into()))
        .or_default();
    let missing: Vec<String> = fallback.into_iter().filter(|n| !bold.contains(n)).collect();
    bold.extend(missing);
    ctx.set_fonts(fonts);
}

// ---- 字号与文字 ----

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD_FAMILY.into()))
}

pub fn bold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .font(font_bold(size))
        .color(color)
}

pub fn weak(theme: &Theme, text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(12.0).color(theme.text_weak)
}

pub fn value(theme: &Theme, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .size(13.0)
        .color(theme.text_secondary)
}

pub fn mono_value(theme: &Theme, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .monospace()
        .size(12.5)
        .color(theme.text_secondary)
}

/// 二级分类标题：上间距 14、12px 半粗弱文字 caption（262 §3.3），用来在页面里把一组功能再按主题分开。
pub fn subsection_header(ui: &mut egui::Ui, theme: &Theme, title: &str) {
    ui.add_space(14.0);
    ui.add(Label::new(bold(title, 12.0, theme.text_weak)));
    ui.add_space(2.0);
}

pub use crate::widgets::*;

/// freefall 设计 token（仿 `walidboulanouar/freefall` 设计语言）。
///
/// 261 起供 Skydive 页使用；263 起全站固定深色 `Theme` 复用其中同值项（单一真源）；
/// 264 起改名 `ff`，供 `ff_ui` 与 `widgets` 换肤共用。
/// 取值来源（深色口径）：
/// - 调色板：`walidboulanouar/freefall app/Sources/FreefallClient/UI/Theme.swift#L16-L33`；
/// - Onboarding 卡 / 主按钮 / 天空渐变：`walidboulanouar/freefall app/Sources/FreefallApp/OnboardingStyle.swift#L12-L26`、`#L60-L66`。
pub mod ff {
    use egui::Color32;

    /// 品牌主色 canopy `#FF7246`：卡片图标、状态点、选中描边、开关轨道。
    pub const CANOPY: Color32 = Color32::from_rgb(0xFF, 0x72, 0x46);
    /// 主按钮悬停高亮 canopyHi `#FF9C73`（`Theme.swift#L17`；保留 token，按钮三态改向 `STRATOS` 混色保 AA）。
    #[allow(dead_code)]
    pub const CANOPY_HI: Color32 = Color32::from_rgb(0xFF, 0x9C, 0x73);
    /// 主按钮按下态 canopyDeep `#F0582B`（`Theme.swift#L18`；保留 token，按钮三态改向 `STRATOS` 混色保 AA）。
    #[allow(dead_code)]
    pub const CANOPY_DEEP: Color32 = Color32::from_rgb(0xF0, 0x58, 0x2B);
    /// canopy `#FF7246` 的 16% 透明：卡片图标底（选中段底是 `CARD_ON`；`Theme.swift#L19`）。
    pub const CANOPY_SOFT: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0x72, 0x46, 41);
    /// Onboarding 主按钮底 `#C93C12`（`OnboardingStyle.swift#L17-L24`）。
    ///
    /// 对比度取舍：白字在 `#C93C12` 上约 5.08:1，过 WCAG AA（4.5:1）；白字在 canopy `#FF7246`
    /// 上仅约 2.71:1 不过 AA，所以主按钮底取 `ACTION` 而不是 `CANOPY`（同 `OnboardingStyle.swift#L70-L81`）。
    /// 悬停/按下向 `STRATOS` 混色（≤24%），白字对比度约 6.05:1 / 7.29:1，三态均过 AA。
    pub const ACTION: Color32 = Color32::from_rgb(0xC9, 0x3C, 0x12);
    /// 进行中 / 保存中 sky `#7EAFFF`（`Theme.swift#L20`）。
    pub const SKY: Color32 = Color32::from_rgb(0x7E, 0xAF, 0xFF);
    /// 等待 / 未保存 hold `#FFBB2E`（`Theme.swift#L21`）。
    pub const HOLD: Color32 = Color32::from_rgb(0xFF, 0xBB, 0x2E);
    /// 错误 / 校验问题 cutaway `#FF5577`（`Theme.swift#L23`）。
    pub const CUTAWAY: Color32 = Color32::from_rgb(0xFF, 0x55, 0x77);
    /// 成功 / 已加载 landed `#38C98B`（`Theme.swift#L24`）。
    pub const LANDED: Color32 = Color32::from_rgb(0x38, 0xC9, 0x8B);
    /// 最深夜空底 stratos `#0E1222`（`Theme.swift#L33`）。
    pub const STRATOS: Color32 = Color32::from_rgb(0x0E, 0x12, 0x22);
    /// 选中卡片 / 分段选中底 cardOn `#3A2620`（`OnboardingStyle.swift#L16`）。
    pub const CARD_ON: Color32 = Color32::from_rgb(0x3A, 0x26, 0x20);
    /// 深色 hero 天空 4 段渐变：`#121A33 → #1E2747 → #3B2E4A → #5A3542`
    /// （`OnboardingStyle.swift#L60-L66` 的 `skyDark`）。
    pub const SKY_GRADIENT: [[u8; 3]; 4] = [
        [0x12, 0x1A, 0x33],
        [0x1E, 0x27, 0x47],
        [0x3B, 0x2E, 0x4A],
        [0x5A, 0x35, 0x42],
    ];
    /// 中性态（已关闭 / 已停止）与全站弱文字 `text_weak` `#8E94A1`：提亮自 freefall ink3 `#6D7380`
    /// （`Theme.swift#L27`）。原 ink3 在 surface `#1D1F26` 上仅约 3.46:1，不过 WCAG AA（4.5:1）；
    /// 提亮后 surface 约 5.41:1、field 约 5.89:1、card 约 5.04:1、hover 约 4.58:1，均过 AA。
    pub const NEUTRAL: Color32 = Color32::from_rgb(0x8E, 0x94, 0xA1);
    /// 窗口 / 代码块底 card `#22252D`（`OnboardingStyle.swift#L15` cardHex）；同时作 `Theme::card` 与 `Theme::raised`。
    pub const CARD: Color32 = Color32::from_rgb(0x22, 0x25, 0x2D);
    /// 下沉底 surfaceSunken `#15171C`（`Theme.swift#L31`）：侧栏与输入框/下沉输入底（`Theme::sidebar`/`Theme::field`）。
    pub const SURFACE_SUNKEN: Color32 = Color32::from_rgb(0x15, 0x17, 0x1C);
    /// 0.5–1px 分隔/卡片描边 hairline：`#FFFFFF` 9% 透明（alpha 23，`Theme.swift#L28`）。
    pub const HAIRLINE: Color32 = Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 23);
    /// 次按钮/输入框/开关描边 hairlineStrong：`#FFFFFF` 16% 透明（alpha 41，`Theme.swift#L29`）。
    pub const HAIRLINE_STRONG: Color32 =
        Color32::from_rgba_unmultiplied_const(0xFF, 0xFF, 0xFF, 41);
}
