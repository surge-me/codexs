//! freefall 表单行：带说明/提示/输入框的字段、接口地址组与数字字段组（264 从 `skydive_ui.rs` 迁入）。

use crate::pages_skydive::{FRAME_INTERVAL_DESC, KEY_DESC, MAX_FRAMES_DESC, SAVE_TIP};
use crate::theme::{self, Theme};
use codexs_core::skydive_config::{PlannerConfig, local_codex_provider_base_url};
use egui::Ui;

/// 读不到本机 Codex provider 地址时的回落占位。
const FALLBACK_BASE_URL: &str = "https://api.openai.com/v1";
pub(crate) const KEY_PH: &str = "sk-…";
const FRAME_LABEL: &str = "抽帧间隔（毫秒）";
const MAX_LABEL: &str = "每轮最多帧数";
/// 接口地址说明前缀（后接本机 provider 地址或回落地址）。
pub(crate) const BASE_DESC_PREFIX: &str = "OpenAI 兼容接口地址，例如 ";
/// 每轮最多帧数偏高时的短句（≤30 字）。
pub(crate) const MAX_FRAMES_HIGH_NOTE: &str = "当前值偏高，推荐 1–2";
/// 主控模型占位回落值（本机 Codex 配置无 model 时）。
const FALLBACK_MAIN_MODEL: &str = "gpt-5";

/// 接口地址取值：本机地址优先，读不到回落官方地址。
pub(crate) fn resolve_base_url(local: Option<String>) -> String {
    local.unwrap_or_else(|| FALLBACK_BASE_URL.to_string())
}

/// 接口地址占位（纯函数，供测试注入本机地址）。
pub(crate) fn base_ph_from(local: Option<String>) -> String {
    resolve_base_url(local)
}

/// 接口地址说明（纯函数，供测试注入本机地址）。
pub(crate) fn base_desc_from(local: Option<String>) -> String {
    format!("{BASE_DESC_PREFIX}{}", resolve_base_url(local))
}

/// 本机 Codex provider 地址（只读一次，避免每帧读盘）；读不到回落官方地址。
pub(crate) fn provider_base_url() -> &'static str {
    static BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BASE.get_or_init(|| base_ph_from(local_codex_provider_base_url()))
        .as_str()
}

/// 接口地址占位：优先本机 Codex provider 地址，读不到回落 `https://api.openai.com/v1`。
pub(crate) fn base_ph() -> &'static str {
    provider_base_url()
}

/// 接口地址说明：示例优先显示本机 Codex provider 地址，读不到回落官方地址。
pub(crate) fn base_desc() -> String {
    base_desc_from(Some(provider_base_url().to_string()))
}

/// 主控模型占位（纯函数）：本机 Codex 配置 model 非空用它，否则回落 `gpt-5`。
fn main_model_ph_from(local_model: &str) -> String {
    let model = local_model.trim();
    if model.is_empty() {
        FALLBACK_MAIN_MODEL.to_string()
    } else {
        model.to_string()
    }
}

/// 主控模型占位：读本机 Codex 配置 model（只读一次，避免每帧读盘），空则回落 `gpt-5`。
pub(crate) fn main_model_ph() -> &'static str {
    static PH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PH.get_or_init(|| main_model_ph_from(&PlannerConfig::local_codex_model()))
        .as_str()
}

/// `max_frames > 2` 时返回偏高短句；只提示，不改值、不写 `data/`。
pub(crate) fn max_frames_high_note(max_frames: usize) -> Option<&'static str> {
    (max_frames > 2).then_some(MAX_FRAMES_HIGH_NOTE)
}

#[allow(clippy::too_many_arguments)]
pub fn field(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    section: &str,
    label: &str,
    desc: &str,
    hint: &str,
    ph: &str,
    value: &mut String,
    mono: bool,
) {
    let tip = wb(format!(
        "{section} · {label}（{hint}）：{desc}；保存时先自动备份原文件；{SAVE_TIP}"
    ));
    theme::row_tip(ui, t, label, desc, Some(hint), &tip, 330.0, |ui| {
        // 聚焦描边由 `theme::text_input` 自绘（canopy 60% 1.5px），此处不再重复绘制。
        let r = theme::text_input(ui, t, value, 310.0, ph, mono, ("field", hint));
        theme::tip(r, t, &tip);
    });
}

#[allow(clippy::too_many_arguments)]
fn endpoint_fields_with(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    section: &str,
    prefix: &str,
    base: &mut String,
    key: &mut String,
    model: &mut String,
    model_desc: &str,
    model_ph: &str,
    base_ph: &str,
    base_desc: &str,
) {
    let mut row =
        |label: &str, desc: &str, suffix: &str, ph: &str, value: &mut String, mono: bool| {
            let hint = format!("{prefix}{suffix}");
            field(ui, t, wb, section, label, desc, &hint, ph, value, mono);
        };
    row("接口地址", base_desc, "base_url", base_ph, base, true);
    row("密钥", KEY_DESC, "api_key", KEY_PH, key, true);
    row("模型", model_desc, "model", model_ph, model, false);
}

/// 主控模型接口地址组：占位/说明跟随本机 Codex provider。
#[allow(clippy::too_many_arguments)]
pub fn endpoint_fields(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    section: &str,
    prefix: &str,
    base: &mut String,
    key: &mut String,
    model: &mut String,
    model_desc: &str,
    model_ph: &str,
) {
    let desc = base_desc();
    endpoint_fields_with(
        ui,
        t,
        wb,
        section,
        prefix,
        base,
        key,
        model,
        model_desc,
        model_ph,
        base_ph(),
        &desc,
    );
}

/// 通用接口地址组：占位/说明用静态示例（供 ASR/Guardian 使用，不跟随本机主控 provider）。
#[allow(clippy::too_many_arguments)]
pub fn endpoint_fields_generic(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    section: &str,
    prefix: &str,
    base: &mut String,
    key: &mut String,
    model: &mut String,
    model_desc: &str,
    model_ph: &str,
) {
    let desc = base_desc_from(None);
    endpoint_fields_with(
        ui,
        t,
        wb,
        section,
        prefix,
        base,
        key,
        model,
        model_desc,
        model_ph,
        FALLBACK_BASE_URL,
        &desc,
    );
}

pub fn numeric_fields(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    frame: &mut String,
    max: &mut String,
) {
    let mut row = |label: &str, desc: &str, hint: &str, ph: &str, value: &mut String| {
        field(ui, t, wb, "主控模型", label, desc, hint, ph, value, true);
    };
    row(
        FRAME_LABEL,
        FRAME_INTERVAL_DESC,
        "frame_interval_ms",
        "200",
        frame,
    );
    row(MAX_LABEL, MAX_FRAMES_DESC, "max_frames", "1", max);
    if let Some(note) = max_frames_high_note(max.trim().parse::<usize>().unwrap_or(0)) {
        let r = super::callout(ui, t, super::CalloutKind::Warn, note);
        theme::tip(r, t, wb(format!("{note}；不自动改值，保存时按当前值写入")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_placeholder_and_desc_distinguish_local_and_fallback() {
        let local = "http://127.0.0.1:3425/v1".to_string();
        assert_eq!(base_ph_from(Some(local.clone())), local);
        assert_eq!(
            base_desc_from(Some(local.clone())),
            format!("{BASE_DESC_PREFIX}{local}")
        );
        assert_eq!(base_ph_from(None), FALLBACK_BASE_URL);
        assert_eq!(
            base_desc_from(None),
            format!("{BASE_DESC_PREFIX}{FALLBACK_BASE_URL}")
        );
        assert!(!base_desc_from(None).contains("/backend-api"));
        assert!(!base_ph().contains("/backend-api"), "{}", base_ph());
        assert!(!base_desc().contains("/backend-api"), "{}", base_desc());
    }

    #[test]
    fn main_model_placeholder_follows_local_codex_model() {
        assert!(!main_model_ph().is_empty());
        assert_eq!(main_model_ph_from(" tmp-model "), "tmp-model");
        assert_eq!(main_model_ph_from(""), FALLBACK_MAIN_MODEL);
        assert_eq!(main_model_ph_from("   "), FALLBACK_MAIN_MODEL);
    }

    #[test]
    fn max_frames_high_note_boundary() {
        for n in [0, 1, 2] {
            assert_eq!(max_frames_high_note(n), None);
        }
        for n in [3, 8, 32] {
            assert_eq!(max_frames_high_note(n), Some(MAX_FRAMES_HIGH_NOTE));
        }
    }
}
