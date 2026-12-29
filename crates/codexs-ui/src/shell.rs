//! 应用外壳：左侧栏、内容区页头与 12 页状态胶囊（272 从 `app.rs` 拆出）。
//!
//! 侧栏 240 宽、底 `theme.sidebar` + 右侧 1px hairline；品牌行 DropMark 18 +「Codexs」15 半粗 + 版本；
//! 内容区 `CentralPanel` 填 `theme.surface`、列宽 760、顶部留白 28；非 Skydive 页页头走 `ff_ui::page_head`。

use egui::{Align, Frame, Label, Layout, Margin, RichText, Stroke, Ui, Vec2};

use crate::app::{App, Page};
use crate::ff_ui::{self, PillKind};
use crate::theme::{self, Theme};

impl App {
    /// 左侧栏：品牌行、搜索框（Ctrl+K 聚焦 / Esc 清空）、7 组导航与底部状态行。
    pub(crate) fn show_sidebar(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let (status_text, _, status_color) =
            crate::nav::sidebar_status(&self.health, self.last_poll, &self.theme);
        let dot_color = if self.health.is_some() {
            self.theme.success
        } else if self.last_poll == f64::NEG_INFINITY {
            theme::ff::SKY
        } else {
            self.theme.text_weak
        };
        let short_path = crate::app::short_config_path(&self.config_path);
        let full_path = crate::actions::display_path(&self.config_path);
        let status_tip = "本地服务状态，每 1 秒检查一次。运行中表示 Codexs 伪后端（伪装的后端）已启动，会接管 Codex 的请求；已停止时 Codex 无法连接";
        let frame = Frame::new()
            .fill(theme.sidebar)
            .inner_margin(Margin::symmetric(12, 14));
        let mut clicked: Option<Page> = None;
        let panel = egui::Panel::left("codexs-sidebar")
            .exact_size(SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ff_ui::drop_mark(ui, 18.0);
                    ui.add(Label::new(theme::bold("Codexs", 15.0, theme.ink)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let version = format!("v{}", codexs_core::VERSION);
                        ui.add(Label::new(
                            RichText::new(version).size(11.0).color(theme.text_weak),
                        ));
                    });
                });
                ui.add_space(12.0);
                let search = crate::widgets::search_box(
                    ui,
                    &theme,
                    &mut self.nav_search,
                    "搜索设置或操作",
                    ui.available_width(),
                    "sidebar-nav-search",
                );
                let search = theme::tip(
                    search,
                    &theme,
                    "输入关键字快速找到设置或操作（Ctrl+K 聚焦，Esc 清空）",
                );
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
                    search.request_focus();
                }
                if (search.has_focus() || search.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.nav_search.clear();
                }
                ui.add_space(12.0);
                if let Some(page) = crate::sidebar_nav::show_nav_list(self, ui, &theme) {
                    clicked = Some(page);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let path_label = ui.add(Label::new(
                        RichText::new(&short_path)
                            .monospace()
                            .size(11.0)
                            .color(theme.text_weak),
                    ));
                    theme::tip(
                        path_label,
                        &theme,
                        format!("当前使用的配置文件完整路径：{full_path}"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let dot = theme::status_dot(ui, dot_color, 8.0);
                        theme::tip(dot, &theme, status_tip);
                        let text = RichText::new(&status_text).size(12.0).color(status_color);
                        let label = ui.add(Label::new(text));
                        theme::tip(label, &theme, status_tip);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            crate::mini::sidebar_toggle(self, ui);
                        });
                    });
                });
            });
        let rect = panel.response.rect;
        ui.painter().vline(
            rect.right() - 0.5,
            rect.y_range(),
            Stroke::new(1.0, theme.line),
        );
        if let Some(page) = clicked {
            self.nav_search.clear();
            let ctx = ui.ctx().clone();
            self.set_page(&ctx, page);
        }
    }

    /// 内容区：顶部留白 28、横幅、页头（Skydive 跳过，由 hero 带承担）与 12 页分发、底部留白 48。
    pub(crate) fn show_content(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let page = self.page;
        let frame = Frame::new().fill(theme.surface);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("page-content", page))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let avail = ui.available_width();
                    let col_w = 760.0_f32.min(avail - 96.0).max(320.0);
                    let left = ((avail - col_w) * 0.5).max(0.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(left);
                        let column = Vec2::new(col_w, 0.0);
                        let layout = Layout::top_down(Align::LEFT);
                        ui.allocate_ui_with_layout(column, layout, |ui| {
                            ui.set_width(col_w);
                            ui.push_id(page, |ui| {
                                ui.add_space(28.0);
                                if let Some(banner) = &self.banner {
                                    theme::banner_widget(ui, &theme, &banner.text, banner.is_error);
                                    ui.add_space(16.0);
                                }
                                if shows_page_head(page) {
                                    let pill = self.page_pill(page);
                                    ff_ui::page_head(
                                        ui,
                                        &theme,
                                        page.title(),
                                        page.subtitle(),
                                        pill,
                                        |ui| self.page_actions(ui),
                                    );
                                }
                                match page {
                                    Page::Overview => self.show_overview(ui),
                                    Page::Account => self.show_account(ui),
                                    Page::Mode => self.show_mode(ui),
                                    Page::Features => self.show_features(ui),
                                    Page::Lab => self.show_lab(ui),
                                    Page::Personalization => self.show_personalization(ui),
                                    Page::Continuity => self.show_continuity(ui),
                                    Page::Settings => self.show_settings(ui),
                                    Page::Codex => self.show_codex(ui),
                                    Page::Models => self.show_models(ui),
                                    Page::Skydive => self.show_skydive(ui),
                                    Page::Diagnostics => self.show_diagnostics(ui),
                                    Page::Logs => self.show_logs(ui),
                                }
                                ui.add_space(48.0);
                            });
                        });
                    });
                });
        });
    }

    /// 页头右侧操作栏按页分发；概览、官方功能开关、实验性功能、个性化增强与压缩续接没有页头操作
    /// （Skydive 由页内 hero 带承载保存主按钮，也没有页头操作）。
    fn page_actions(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Overview | Page::Features | Page::Lab | Page::Skydive => {}
            Page::Personalization | Page::Continuity => {}
            Page::Account => self.account_actions(ui),
            Page::Mode => self.mode_actions(ui),
            Page::Settings => self.settings_actions(ui),
            Page::Codex => self.codex_actions(ui),
            Page::Models => self.models_actions(ui),
            Page::Diagnostics => self.diagnostics_actions(ui),
            Page::Logs => self.logs_actions(ui),
        }
    }

    /// 12 页页头状态胶囊调度；Skydive 由 hero 带自带胶囊，返回 `None`。
    /// 文案均 ≤10 字，颜色走 `PillKind`（landed / sky / hold / cutaway / neutral）。
    pub(crate) fn page_pill(&self, page: Page) -> Option<(&'static str, PillKind)> {
        let pill = match page {
            Page::Overview => {
                if self.health.is_some() {
                    ("运行中", PillKind::Landed)
                } else if self.last_poll == f64::NEG_INFINITY {
                    ("正在检测…", PillKind::Sky)
                } else {
                    ("已停止", PillKind::Neutral)
                }
            }
            Page::Mode => {
                let switching = self.busy.as_deref() == Some(crate::pages_mode::MODE_SWITCH_BUSY);
                crate::pages_mode::mode_pill(self.mode.status.as_ref(), switching)
            }
            Page::Account => match &self.account {
                Err(_) => ("读取失败", PillKind::Cutaway),
                Ok(saved) => {
                    let dirty = self.account_form.to_account(&self.account_form.plan) != *saved;
                    if dirty {
                        ("有未保存修改", PillKind::Hold)
                    } else {
                        ("已同步", PillKind::Landed)
                    }
                }
            },
            Page::Features => match &self.snapshot {
                None => ("正在读取快照…", PillKind::Sky),
                Some(Err(_)) => ("读取失败", PillKind::Cutaway),
                Some(Ok(_)) => ("快照已加载", PillKind::Landed),
            },
            Page::Lab => {
                if self.lab.pending.is_some() {
                    ("保存中…", PillKind::Sky)
                } else {
                    match &self.lab.status {
                        Some(Ok(_)) => ("已加载", PillKind::Landed),
                        Some(Err(e)) if !e.is_empty() => ("读取失败", PillKind::Cutaway),
                        _ => ("正在加载…", PillKind::Sky),
                    }
                }
            }
            Page::Personalization => {
                if self.enhance.pending.is_some() {
                    ("保存中…", PillKind::Sky)
                } else {
                    match &self.enhance.status {
                        Some(Ok(status)) => crate::pages_enhance::enhance_status_pill(status),
                        Some(Err(e)) if !e.is_empty() => ("读取失败", PillKind::Cutaway),
                        _ => ("正在加载…", PillKind::Sky),
                    }
                }
            }
            Page::Continuity => {
                if self.enhance.pending.is_some() {
                    ("保存中…", PillKind::Sky)
                } else {
                    match &self.enhance.continuity {
                        Some(Ok(cont)) => crate::pages_enhance::continuity_status_pill(cont),
                        Some(Err(e)) if !e.is_empty() => ("读取失败", PillKind::Cutaway),
                        _ => ("正在加载…", PillKind::Sky),
                    }
                }
            }
            Page::Settings => {
                if self.settings_error.is_some() || self.settings_rows.is_err() {
                    ("读取失败", PillKind::Cutaway)
                } else if self.settings_dirty {
                    ("有未保存改动", PillKind::Hold)
                } else {
                    ("与文件一致", PillKind::Landed)
                }
            }
            Page::Codex => {
                if self.busy.is_some() {
                    ("保存中…", PillKind::Sky)
                } else if self.codex_form.is_err() {
                    ("读取失败", PillKind::Cutaway)
                } else {
                    ("已加载", PillKind::Landed)
                }
            }
            Page::Models => {
                if self.busy.is_some() {
                    ("保存中…", PillKind::Sky)
                } else if self.models_top.is_err()
                    || self.services_form.is_err()
                    || self.providers.is_err()
                {
                    ("读取失败", PillKind::Cutaway)
                } else {
                    ("已加载", PillKind::Landed)
                }
            }
            Page::Skydive => return None,
            Page::Diagnostics => {
                let stale = self.doctor_stale || self.doctor_checks.is_none();
                if stale {
                    ("正在检查…", PillKind::Sky)
                } else {
                    let (_, warn, fail) = self
                        .doctor_checks
                        .as_deref()
                        .map(crate::pages_diag::count_checks)
                        .unwrap_or_default();
                    if fail > 0 {
                        ("异常", PillKind::Cutaway)
                    } else if warn > 0 {
                        ("注意", PillKind::Hold)
                    } else {
                        ("全部正常", PillKind::Landed)
                    }
                }
            }
            Page::Logs => match &self.logs {
                None => ("正在加载…", PillKind::Sky),
                Some(Err(_)) => ("读取失败", PillKind::Cutaway),
                Some(Ok(_)) => ("已加载", PillKind::Landed),
            },
        };
        Some(pill)
    }
}

// `widgets::page_header_with` 自 272 起不再被外壳调用（页头统一走 `ff_ui::page_head`）；
// `widgets/*` 不在本卡写区，这里保留一处引用，避免私有模块里的 pub 项触发 `dead_code`。
#[allow(dead_code)]
fn legacy_page_header_with(ui: &mut Ui, theme: &Theme, title: &str, subtitle: &str) {
    crate::theme::page_header_with(ui, theme, title, subtitle, |_| ());
}

/// 侧栏宽度（freefall 版式 240，262 报告 §4.1）。
pub(crate) const SIDEBAR_WIDTH: f32 = 240.0;

/// 是否给该页画统一页头；Skydive 由页内 hero 带承担，跳过 `page_head`。
pub(crate) fn shows_page_head(page: Page) -> bool {
    page != Page::Skydive
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_pages() -> Vec<Page> {
        Page::NAV_GROUPS
            .iter()
            .flat_map(|(_, pages)| pages.iter().copied())
            .collect()
    }

    /// 取 `signature` 起按花括号配对的函数体原文（保留字符串字面量，供文案配对断言）。
    fn fn_source<'a>(source: &'a str, signature: &str) -> &'a str {
        let start = source
            .find(signature)
            .unwrap_or_else(|| panic!("shell.rs 应有 {signature}"));
        let open = start + source[start..].find('{').expect("函数应有函数体");
        let mut depth = 0usize;
        for (i, b) in source.bytes().enumerate().skip(open) {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &source[open..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("{signature} 花括号未闭合");
    }

    #[test]
    fn sidebar_width_and_mini_size_match_freefall_layout() {
        assert_eq!(SIDEBAR_WIDTH, 240.0, "侧栏宽度应为 240（262 报告 §4.1）");
        assert_eq!(
            crate::mini::MINI_SIZE,
            Vec2::new(380.0, 240.0),
            "托盘小窗应保持 380×240"
        );
    }

    /// 状态提示统一称 codexs-server 为「伪后端（伪装的后端）」，不再出现旧称。
    #[test]
    fn status_tip_uses_pseudo_backend_wording() {
        let old_word = format!("{}后端", '\u{5047}');
        let shell = fn_source(include_str!("shell.rs"), "fn show_sidebar(");
        let overview = include_str!("pages_overview.rs");
        let overview_tip = overview
            .lines()
            .find(|line| line.starts_with("const STATUS_TIP"))
            .expect("pages_overview.rs 应有 STATUS_TIP 常量");
        for (name, text) in [
            ("shell.rs status_tip", shell),
            ("pages_overview.rs STATUS_TIP", overview_tip),
        ] {
            assert!(
                text.contains("伪后端（伪装的后端）"),
                "{name} 应写「伪后端（伪装的后端）」"
            );
            assert!(!text.contains(&old_word), "{name} 不应出现旧称");
        }
    }

    #[test]
    fn only_skydive_skips_the_page_head() {
        let pages = all_pages();
        assert_eq!(pages.len(), 13, "NAV_GROUPS 应覆盖 13 页");
        let skipped: Vec<Page> = pages.into_iter().filter(|p| !shows_page_head(*p)).collect();
        assert_eq!(skipped, vec![Page::Skydive], "仅 Skydive 跳过统一页头");
        let content = fn_source(include_str!("shell.rs"), "fn show_content(");
        assert!(
            content.contains("if shows_page_head(page)"),
            "show_content 应通过 shows_page_head 跳过 Skydive 页头"
        );
    }

    #[test]
    fn page_pill_source_covers_twelve_pages_and_skydive_is_none() {
        let body = fn_source(include_str!("shell.rs"), "fn page_pill(");
        assert!(
            body.contains("Page::Skydive => return None"),
            "Skydive 页头由 hero 带承担，page_pill 必须返回 None"
        );
        for variant in [
            "Page::Overview",
            "Page::Account",
            "Page::Mode",
            "Page::Features",
            "Page::Lab",
            "Page::Personalization",
            "Page::Continuity",
            "Page::Settings",
            "Page::Codex",
            "Page::Models",
            "Page::Diagnostics",
            "Page::Logs",
        ] {
            assert!(
                body.contains(&format!("{variant} =>")),
                "page_pill 应有 {variant} 分支"
            );
        }
        assert!(
            body.contains("crate::pages_mode::mode_pill("),
            "page_pill 的 Page::Mode 分支应调用 mode_pill"
        );
        for pair in [
            "(\"运行中\", PillKind::Landed)",
            "(\"正在检测…\", PillKind::Sky)",
            "(\"已停止\", PillKind::Neutral)",
            "(\"有未保存修改\", PillKind::Hold)",
            "(\"快照已加载\", PillKind::Landed)",
            "(\"与文件一致\", PillKind::Landed)",
            "(\"有未保存改动\", PillKind::Hold)",
            "(\"全部正常\", PillKind::Landed)",
            "(\"注意\", PillKind::Hold)",
            "(\"异常\", PillKind::Cutaway)",
            "(\"已加载\", PillKind::Landed)",
            "(\"读取失败\", PillKind::Cutaway)",
            "(\"保存中…\", PillKind::Sky)",
            "(\"正在检查…\", PillKind::Sky)",
            "(\"正在加载…\", PillKind::Sky)",
        ] {
            assert!(body.contains(pair), "page_pill 应保留 {pair}");
        }
    }
}
