//! 「模型与接口」页的「模型列表上游（magpie）」折叠块。
//!
//! 从 `pages_services.rs` 拆出（守住单文件 800 行）；文案常量仍在 `pages_services.rs`。

use egui::Ui;

use crate::pages_codex::tr;
use crate::pages_services::{
    MAGPIE_DESC, MAGPIE_PH, MAGPIE_TITLE, MAGPIE_TOKEN_DESC, SAVE_TIP, magpie_preview, svc_title,
};
use crate::theme;

/// 模型列表上游（magpie）折叠块：接口地址、访问令牌与将请求预览。
pub(crate) fn magpie_block(
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    form: &mut crate::actions::ServicesForm,
) {
    let configured =
        !form.magpie.base_url.trim().is_empty() || !form.magpie.token.trim().is_empty();
    let title = svc_title(MAGPIE_TITLE, configured);
    theme::collapsing(ui, t, "svc-magpie", &title, |ui| {
        let desc = MAGPIE_DESC;
        let tip = wb(format!(
            "{MAGPIE_TITLE} · 接口地址（magpie.base_url）：{desc}；留空则不转发模型列表请求；保存时先自动备份原文件；{SAVE_TIP}"
        ));
        tr(
            ui,
            t,
            "接口地址",
            desc,
            "magpie.base_url",
            &tip,
            &mut form.magpie.base_url,
            MAGPIE_PH,
            true,
        );
        let desc = MAGPIE_TOKEN_DESC;
        let tip = wb(format!(
            "{MAGPIE_TITLE} · 访问令牌（magpie.token）：{desc}；保存时先自动备份原文件；{SAVE_TIP}"
        ));
        tr(
            ui,
            t,
            "访问令牌",
            desc,
            "magpie.token",
            &tip,
            &mut form.magpie.token,
            "",
            true,
        );
        let preview = magpie_preview(&form.magpie.base_url);
        let ptip = wb(format!("magpie · 将请求：{preview}；{SAVE_TIP}"));
        theme::row_tip(ui, t, "将请求", &preview, None, &ptip, 0.0, |_| ());
    });
}
