//! Codex 原生模型清单与「Codex 原生模型（默认）」开关的纯逻辑。
//!
//! 清单取自已安装 codex.exe（0.180.0-alpha.5.1）内置 `models.json` 的 15 个模型，
//! 保留官方 slug、显示名与一句话说明。

use crate::actions::ModelOption;

/// Codex 内置 `models.json` 的原生模型：(slug, 显示名, 一句话说明)。
pub const NATIVE_MODELS: &[(&str, &str, &str)] = &[
    (
        "gpt-6.3-astra",
        "GPT-6.3-Astra",
        "Our most capable and intuitive model.",
    ),
    (
        "gpt-6.2-sol",
        "GPT-6.2-Sol",
        "Fast, go-to model for coding and everyday work.",
    ),
    (
        "gpt-6.2-astra",
        "GPT-6.2-Astra",
        "Previous generation model for complex coding and professional work.",
    ),
    (
        "gpt-6-astra",
        "GPT-6-Astra",
        "Previous generation model for complex coding and professional work.",
    ),
    (
        "gpt-6.1-sol",
        "GPT-6.1-Sol",
        "Previous generation model for coding and everyday work.",
    ),
    (
        "gpt-6.1-terra",
        "GPT-6.1 Terra",
        "Efficient model that excels at visual understanding and computer use.",
    ),
    (
        "gpt-6-sol",
        "GPT-6-Sol",
        "Legacy model for coding and everyday work.",
    ),
    (
        "gpt-6-luna",
        "GPT-6-Luna",
        "Fast and affordable model for easier tasks.",
    ),
    (
        "gpt-5.6-sol",
        "GPT-5.6-Sol",
        "Legacy model for coding and everyday work.",
    ),
    (
        "gpt-5.6-terra",
        "GPT-5.6-Terra",
        "Legacy balanced model for agentic coding.",
    ),
    (
        "gpt-5.6-luna",
        "GPT-5.6-Luna",
        "Legacy fast model for simpler tasks.",
    ),
    (
        "gpt-daybreak-blue-latest",
        "Daybreak Blue",
        "Latest frontier agentic coding model for broad defensive cybersecurity work.",
    ),
    (
        "gpt-daybreak-red-latest",
        "Daybreak Red",
        "Cyber-permissive variant of our latest frontier agentic coding model for advanced, authorized cybersecurity research.",
    ),
    ("gpt-5.5", "GPT-5.5", "Legacy coding model."),
    (
        "codex-auto-review",
        "Codex Auto Review",
        "Automatic approval review model for Codex.",
    ),
];

/// 原生模型的下拉候选项（`input_modalities` 留空，由 Codex 自己决定）。
pub fn native_model_options() -> Vec<ModelOption> {
    NATIVE_MODELS
        .iter()
        .map(|(slug, name, _desc)| ModelOption {
            slug: (*slug).to_string(),
            display_name: (*name).to_string(),
            input_modalities: Vec::new(),
        })
        .collect()
}

/// `slug` 是否属于 Codex 原生模型（忽略首尾空白）。
pub fn is_native_slug(slug: &str) -> bool {
    let s = slug.trim();
    NATIVE_MODELS.iter().any(|(slug, _, _)| *slug == s)
}

/// 打开「主模型：Codex 原生模型（默认）」时的警示：本机 hosts 把 chatgpt.com 指到 Codexs，
/// 打开会清空 model_provider / openai_base_url / model_catalog_json，之后主模型请求回到
/// chatgpt.com 的 `/backend-api/codex/responses`，Codexs 未建模该路由 → 404。
pub const NATIVE_MODE_WARNING: &str = "注意：本机 hosts 把 chatgpt.com 指到 Codexs，打开原生模型会清空自定义提供方/后端地址/模型目录；之后主模型请求走 chatgpt.com 的 /backend-api/codex/responses，Codexs 未建模 → 404（想继续用自定义提供方请保持关闭）";

/// 是否处于原生模型模式：提供方为空或 `openai`，且未覆盖后端地址与模型目录。
pub fn is_native_model(provider: &str, openai_base_url: &str, model_catalog_json: &str) -> bool {
    let p = provider.trim();
    (p.is_empty() || p == "openai")
        && openai_base_url.trim().is_empty()
        && model_catalog_json.trim().is_empty()
}

/// 打开「Codex 原生模型（默认）」：清空提供方/后端地址/模型目录；
/// 非原生模型名的 `model` 与 `review_model` 一并清空（留空=Codex 默认）。
pub fn switch_to_native(
    provider: &mut String,
    openai_base_url: &mut String,
    model_catalog_json: &mut String,
    model: &mut String,
    review_model: &mut String,
) {
    provider.clear();
    openai_base_url.clear();
    model_catalog_json.clear();
    if !model.trim().is_empty() && !is_native_slug(model) {
        model.clear();
    }
    if !review_model.trim().is_empty() && !is_native_slug(review_model) {
        review_model.clear();
    }
}
