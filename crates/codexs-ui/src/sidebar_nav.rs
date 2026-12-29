//! 侧栏导航列表与搜索结果渲染（从 `app.rs` 拆出，守住单文件 ≤800 行）。
//!
//! 列表放进可滚动区域并给底部状态行预留固定高度，避免 12 页在默认 1280×820 下压住底部状态行。

use egui::{Label, RichText, Ui};

use crate::app::{App, Page};
use crate::theme::{self, Theme};

/// 底部状态行（服务状态 + 配置路径）预留高度。
const BOTTOM_RESERVE: f32 = 56.0;
/// 分组标题上间距。
const GROUP_TOP_SPACE: f32 = 12.0;
/// 分组标题与首项间距。
const GROUP_LABEL_GAP: f32 = 4.0;
/// 导航项之间的间距。
const ITEM_GAP: f32 = 2.0;

/// 渲染侧栏导航列表：无搜索词时按 7 组列出 12 页，有搜索词时列出命中条目；返回被点击的页面。
pub(crate) fn show_nav_list(app: &mut App, ui: &mut Ui, theme: &Theme) -> Option<Page> {
    let mut clicked: Option<Page> = None;
    let max_h = (ui.available_height() - BOTTOM_RESERVE).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt("sidebar-nav")
        .max_height(max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            if app.nav_search.trim().is_empty() {
                for (group, pages) in Page::NAV_GROUPS {
                    if !group.is_empty() {
                        ui.add_space(GROUP_TOP_SPACE);
                        ui.add(Label::new(
                            RichText::new(group).size(11.0).color(theme.text_weak),
                        ));
                        ui.add_space(GROUP_LABEL_GAP);
                    }
                    for page in pages {
                        let resp = theme::nav_item(ui, theme, *page, app.page == *page);
                        let resp = theme::tip(resp, theme, page.subtitle());
                        if resp.clicked() {
                            clicked = Some(*page);
                        }
                        ui.add_space(ITEM_GAP);
                    }
                }
            } else {
                let hits = crate::nav::search(&app.nav_search, 12);
                if hits.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(10.0);
                        ui.add(Label::new(
                            RichText::new("没有找到匹配的设置或操作")
                                .size(13.0)
                                .color(theme.text_weak),
                        ));
                    });
                }
                for entry in hits {
                    let resp =
                        crate::widgets::search_hit(ui, theme, entry.label, entry.page.nav_label());
                    if resp.clicked() {
                        clicked = Some(entry.page);
                    }
                    ui.add_space(ITEM_GAP);
                }
            }
        });
    clicked
}
