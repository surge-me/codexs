//! pages_codex 的单元测试（从 pages_codex.rs 拆出，保持单文件 ≤800 行）。

use super::*;
use crate::actions::{apply_codex_form, parse_codex_form};
use crate::native_models::{
    NATIVE_MODE_WARNING, NATIVE_MODELS, is_native_model, is_native_slug, native_model_options,
    switch_to_native,
};

#[test]
fn codex_form_parses_and_applies_while_preserving_comments() {
    let source = "# top comment\nmodel_provider = \"magpie\"\nmodel = \"m1\"\n\n[features]\n# keep me\nmemories = false\nother = true\n\n[plugins.\"browser@openai-bundled\"]\nenabled = true\n";
    let form = parse_codex_form(source).expect("应能解析 Codex 配置");
    assert_eq!(form.model_provider, "magpie");
    assert_eq!(form.model, "m1");
    assert_eq!(form.features.len(), 2);
    assert!(!form.features[0].1 && form.features[1].1);
    assert_eq!(
        form.plugins,
        vec![("browser@openai-bundled".to_string(), true)]
    );
    let mut edited = form.clone();
    edited.model = "m2".to_string();
    edited.openai_base_url = "gateway.example.test/backend-api/codex".to_string();
    edited.features[0].1 = true;
    edited.plugins[0].1 = false;
    let output = apply_codex_form(source, &form, &edited).expect("应能应用表单");
    assert!(output.contains("# top comment"));
    assert!(output.contains("model = \"m2\""));
    assert!(output.contains("openai_base_url = \"gateway.example.test/backend-api/codex\""));
    let reparsed = parse_codex_form(&output).expect("输出应可再次解析");
    assert_eq!(reparsed.model, "m2");
    assert!(!reparsed.plugins[0].1);
    let mut cleared = edited.clone();
    cleared.model_catalog_json = String::new();
    cleared.model_provider = String::new();
    let output2 = apply_codex_form(&output, &edited, &cleared).expect("应能移除空字段");
    assert!(!output2.contains("model_provider"));
    assert!(parse_codex_form(&output2).is_ok());
    let numeric = parse_codex_form("model = 123\n").expect("应能解析非字符串标量");
    assert_eq!(numeric.model, "");
    assert_eq!(numeric.non_string_scalars, vec!["model".to_string()]);
    let kept = apply_codex_form("model = 123\n", &numeric, &numeric).expect("应能保留非字符串标量");
    assert!(kept.contains("model = 123"), "kept={kept}");
}

#[test]
fn plugin_and_feature_labels_prefer_plain_names() {
    for (id, expected) in [
        ("codex-app-tools@openai-bundled", "应用工具"),
        ("browser@openai-bundled", "浏览器"),
        ("unified-computer-use@openai-bundled", "电脑操控"),
        ("visualize@openai-bundled", "可视化图表"),
        ("github@openai-bundled", "github"),
        ("custom", "custom"),
    ] {
        assert_eq!(plugin_label(id), expected, "id={id}");
    }
    let name = |key| feature_label(key).map(|(name, _)| name);
    for (key, expected) in [
        ("memories", "记忆"),
        ("multi_agent_v2", "多智能体（v2）"),
        ("wake_on_agent_messages", "新消息唤醒"),
    ] {
        assert_eq!(name(key), Some(expected), "key={key}");
    }
    assert_eq!(name("other"), None);
}

#[test]
fn native_model_catalog_has_fifteen_models() {
    assert_eq!(NATIVE_MODELS.len(), 15);
    let options = native_model_options();
    assert_eq!(options.len(), 15);
    assert!(
        options
            .iter()
            .any(|m| m.slug == "gpt-6.2-sol" && m.display_name == "GPT-6.2-Sol"),
        "原生模型候选应包含 gpt-6.2-sol"
    );
    assert!(options.iter().all(|m| m.input_modalities.is_empty()));
    let mut slugs: Vec<&str> = options.iter().map(|m| m.slug.as_str()).collect();
    slugs.sort_unstable();
    slugs.dedup();
    assert_eq!(slugs.len(), 15, "原生模型 slug 不应重复");
    for ((slug, name, desc), opt) in NATIVE_MODELS.iter().zip(&options) {
        assert!(!slug.trim().is_empty(), "slug 不能为空");
        assert!(!name.trim().is_empty(), "显示名不能为空：{slug}");
        assert!(!desc.trim().is_empty(), "说明不能为空：{slug}");
        assert_eq!(opt.slug, *slug);
        assert_eq!(opt.display_name, *name);
        assert!(is_native_slug(slug), "is_native_slug 应识别 {slug}");
    }
    for slug in [
        "gpt-6.3-astra",
        "gpt-6.1-terra",
        "gpt-6-luna",
        "gpt-5.6-terra",
        "gpt-daybreak-blue-latest",
        "gpt-daybreak-red-latest",
        "gpt-5.5",
        "codex-auto-review",
    ] {
        assert!(is_native_slug(slug), "缺少原生模型 {slug}");
    }
    assert!(is_native_slug(" gpt-6.2-sol "));
    assert!(!is_native_slug("xiaoyiwork/DeepSeek_V4.1_Flash_VE"));
    assert!(!is_native_slug(""));
}

#[test]
fn is_native_model_detects_official_defaults() {
    assert!(is_native_model("", "", ""));
    assert!(is_native_model("openai", "", ""));
    assert!(is_native_model(" openai ", " ", ""));
    assert!(!is_native_model("magpie", "", ""));
    assert!(!is_native_model(
        "openai",
        "https://gateway.example.test/v1",
        ""
    ));
    assert!(!is_native_model("", "", "models.json"));
    assert!(!is_native_model("custom", "", ""));
}

#[test]
fn switch_to_native_clears_custom_provider_and_keeps_native_slugs() {
    let mut provider = "magpie".to_string();
    let mut base_url = "https://gateway.example.test/backend-api/codex".to_string();
    let mut catalog = "magpie-models.json".to_string();
    let mut model = "xiaoyiwork/DeepSeek_V4.1_Flash_VE".to_string();
    let mut review = "custom-review".to_string();
    switch_to_native(
        &mut provider,
        &mut base_url,
        &mut catalog,
        &mut model,
        &mut review,
    );
    assert!(provider.is_empty() && base_url.is_empty() && catalog.is_empty());
    assert!(model.is_empty(), "非原生 model 应清空");
    assert!(review.is_empty(), "非原生 review_model 应清空");
    assert!(is_native_model(&provider, &base_url, &catalog));

    let mut provider = "magpie".to_string();
    let mut base_url = "https://gateway.example.test/v1".to_string();
    let mut catalog = "models.json".to_string();
    let mut model = "gpt-6.2-sol".to_string();
    let mut review = "gpt-6.3-astra".to_string();
    switch_to_native(
        &mut provider,
        &mut base_url,
        &mut catalog,
        &mut model,
        &mut review,
    );
    assert!(provider.is_empty() && base_url.is_empty() && catalog.is_empty());
    assert_eq!(model, "gpt-6.2-sol", "原生 slug 应保留");
    assert_eq!(review, "gpt-6.3-astra", "原生 slug 应保留");
    assert!(is_native_model(&provider, &base_url, &catalog));

    let mut empty = String::new();
    let mut keep = "gpt-5.5".to_string();
    switch_to_native(
        &mut provider,
        &mut base_url,
        &mut catalog,
        &mut empty,
        &mut keep,
    );
    assert!(empty.is_empty(), "空 model 保持为空");
    assert_eq!(keep, "gpt-5.5", "原生 review_model 应保留");
}

#[test]
fn native_mode_warning_and_base_url_note_name_consequences() {
    for kw in ["/backend-api/codex/responses", "404", "自定义提供方"] {
        assert!(
            NATIVE_MODE_WARNING.contains(kw),
            "原生模型警示缺少关键词 {kw}：{NATIVE_MODE_WARNING}"
        );
    }
    assert!(
        NATIVE_MODE_WARNING.contains("chatgpt.com"),
        "{NATIVE_MODE_WARNING}"
    );
    for kw in ["/backend-api/codex/responses", "404", "chatgpt.com"] {
        assert!(
            BASE_URL_EMPTY_NOTE.contains(kw),
            "后端地址留空提示缺少关键词 {kw}：{BASE_URL_EMPTY_NOTE}"
        );
    }
}

#[test]
fn auth_segments_cover_two_provider_auth_modes() {
    assert_eq!(AUTH_SEGMENTS.len(), 2);
    assert_eq!(AUTH_SEGMENTS[0], ("token", "固定令牌"));
    assert_eq!(AUTH_SEGMENTS[1], ("env_key", "环境变量名"));
    assert_eq!(auth_segment_value(actions::ProviderAuth::Token), "token");
    assert_eq!(auth_segment_value(actions::ProviderAuth::EnvKey), "env_key");
    assert_eq!(auth_from_segment("token"), actions::ProviderAuth::Token);
    assert_eq!(auth_from_segment("env_key"), actions::ProviderAuth::EnvKey);
    assert_eq!(
        auth_from_segment("unknown"),
        actions::ProviderAuth::Token,
        "未知分段值回落固定令牌"
    );
    assert_eq!(
        crate::ff_ui::segment_selected(&AUTH_SEGMENTS, "token"),
        Some(0)
    );
    assert_eq!(
        crate::ff_ui::segment_selected(&AUTH_SEGMENTS, "env_key"),
        Some(1)
    );
    assert_eq!(
        crate::ff_ui::segment_label(&AUTH_SEGMENTS, "env_key"),
        "环境变量名"
    );
    let src = include_str!("pages_codex.rs");
    assert!(
        src.contains("ff_ui::segmented(") && src.contains("\"p-auth\""),
        "鉴权方式应走 ff_ui::segmented"
    );
    assert!(
        !src.contains("combo(ui, &t, \"p-auth\""),
        "鉴权方式不应再使用 ComboBox"
    );
}

#[test]
fn provider_auth_badges_cover_secret_and_openai_auth_states() {
    let labels = |secret: &str, auth: bool| -> Vec<&'static str> {
        provider_auth_badges(secret, auth)
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    assert_eq!(labels("", false), vec!["无需密钥"]);
    assert_eq!(labels("   ", false), vec!["无需密钥"]);
    assert_eq!(labels("sk-x", false), vec!["密钥已设置"]);
    assert_eq!(labels("", true), vec!["需要 OpenAI 登录"]);
    assert_eq!(labels("sk-x", true), vec!["密钥已设置", "需要 OpenAI 登录"]);
}
