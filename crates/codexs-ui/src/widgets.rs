//! 通用小部件门面：线框图标、分隔线、行布局、开关、按钮与输入框。
//!
//! 由 `theme.rs` 拆出；`theme` 末尾 `pub use crate::widgets::*;` 保持现有调用点不变。
//! 实现按主题拆到 `widgets/` 子目录（Rust 2018 子目录解析：`widgets.rs` + `widgets/*.rs`），
//! 本文件只声明子模块并重导出，所有原 `pub` 项在 `crate::widgets::X` 与 `theme::X` 下仍可用；
//! 签名、行为、样式与拆分前一致，私有辅助随所属子模块走。

mod buttons; // ButtonKind、button、primary/secondary/danger/icon_button
mod controls; // header_button、tip、badge、status_dot、开关与 mono_switch_row
mod icons; // Icon、icon、paint_icon
mod inputs; // field_frame、focus_ring、text_input、search_box
mod layout; // rule、page_header*、collapsing、section_header、row* 与 mono_pair_row
mod nav; // nav_item、single_line_galley、search_hit、banner_widget

pub use buttons::*;
pub use controls::*;
pub use icons::*;
pub use inputs::*;
pub use layout::*;
pub use nav::*;
