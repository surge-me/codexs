//! Skydive 页「策略规划（Planner）」卡：常量与渲染（从 `pages_skydive.rs` 拆出，守单文件 800 行上限）。
//!
//! 字段照 freefall `config.rs:68-153`：`enabled`/`mode`/`tools`/`model`/`interval_seconds`/
//! `review_on_report`/`reasoning_effort`/`service_tier`/`instructions`/`brief`；不再有
//! `base_url`/`api_key`（旧「复用主控」语义已删除）。

use codexs_core::skydive_config::{
    PLANNER_DEFAULT_EFFORT, PLANNER_DEFAULT_TOOLS, PLANNER_MODES, PLANNER_TOOLS, PlannerConfig,
};
use egui::Ui;

use super::{SAVE_TIP, segmented_row};
use crate::ff_ui;
use crate::theme::{self, Theme, ff as sky};

/// 卡片标题。
pub(crate) const PLANNER_CARD_TITLE: &str = "策略规划（Planner）";
/// 卡片说明（≤30 字）。
pub(crate) const PLANNER_DESC: &str = "由规划模型看屏幕并决定下一步";
/// 启用开关说明（≤30 字）。
pub(crate) const PLANNER_ENABLED_DESC: &str = "开启后由规划模型规划并下达指令";
/// 模式说明（≤30 字）。
pub(crate) const PLANNER_MODE_DESC: &str = "逐步=一次一条指令；连续=指令+短队列";
/// 工具说明（≤30 字）。
pub(crate) const PLANNER_TOOLS_DESC: &str = "Full=本机 app-server；Limited=后端";
/// 模型说明（≤30 字）。
pub(crate) const PLANNER_MODEL_DESC: &str = "模型名；留空跟随本机 Codex 配置";
/// 间隔说明（≤30 字）。
pub(crate) const PLANNER_INTERVAL_DESC: &str = "多久做一次规划检查（秒，5–3600）";
/// 报告触发说明（≤30 字）。
pub(crate) const PLANNER_REVIEW_DESC: &str = "执行器报告后触发规划检查";
/// 思考强度说明（≤30 字）。
pub(crate) const PLANNER_EFFORT_DESC: &str = "思考强度，例如 low、medium、high";
/// 服务档位说明（≤30 字）。
pub(crate) const PLANNER_TIER_DESC: &str = "可空；fast=优先，default=默认";
/// 服务档位适用范围（仅 Codex 后端生效；本机 app-server 取决于网关）。
pub(crate) const PLANNER_TIER_NOTE: &str =
    "仅 Codex 后端（ChatGPT 后端）生效；本机 app-server 是否生效取决于网关（magpie 通常忽略）";
/// 常驻指令说明（≤30 字）。
pub(crate) const PLANNER_INSTRUCTIONS_DESC: &str = "常驻指令，可空（≤2000 字）";
/// 预研简报说明（≤30 字）。
pub(crate) const PLANNER_BRIEF_DESC: &str = "预研简报，可空（≤2000 字）";
/// 卡头长说明（按本机环境适配；不受 30 字短文案限制）。
pub(crate) const PLANNER_CARD_NOTE: &str = "默认关闭；Full（本机 app-server）走 Codex 配置与网关（magpie），无需 key；Limited（Codex 后端）需 ChatGPT 登录态直连 chatgpt.com，本机 hosts 可能受阻";
/// 模式分段控件选项（值、短标签）。
pub(crate) const PLANNER_SEGMENTS: [(&str, &str); 2] =
    [(PLANNER_MODES[0], "逐步"), (PLANNER_MODES[1], "连续")];
/// 工具分段控件选项（值、短标签；默认 full 在前）。
pub(crate) const PLANNER_TOOLS_SEGMENTS: [(&str, &str); 2] = [
    (PLANNER_DEFAULT_TOOLS, "本机 app-server"),
    (PLANNER_TOOLS[0], "Codex 后端"),
];

/// 服务档位字段说明：短说明 + 适用范围（渲染与测试共用）。
fn tier_desc() -> String {
    format!("{PLANNER_TIER_DESC}；{PLANNER_TIER_NOTE}")
}

/// 模型输入框占位：本机 Codex 配置有 model 时展示当前值，读不到时只提示跟随。
fn model_placeholder(local_model: &str) -> String {
    let local = local_model.trim();
    if local.is_empty() {
        "留空 = 跟随 Codex 配置".to_string()
    } else {
        format!("留空 = 跟随 Codex 配置（当前：{local}）")
    }
}

/// 本机 Codex 配置 model（只读一次，避免每帧读盘）。
fn local_codex_model_cached() -> &'static str {
    static MODEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MODEL.get_or_init(PlannerConfig::local_codex_model).as_str()
}

/// 多行文本字段行（与 `ff_ui::field` 同款布局：左列标签 + 悬停说明，右列 2 行文本框）。
#[allow(clippy::too_many_arguments)]
fn multiline_field(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    label: &str,
    desc: &str,
    hint: &str,
    ph: &str,
    value: &mut String,
    salt: &str,
) {
    let tip = wb(format!(
        "{PLANNER_CARD_TITLE} · {label}（{hint}）：{desc}；保存时先自动备份原文件；{SAVE_TIP}"
    ));
    theme::row_tip(ui, t, label, desc, Some(hint), &tip, 330.0, |ui| {
        let frame = egui::Frame::new()
            .fill(t.surface)
            .stroke(egui::Stroke::new(1.0, t.button_border))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 2));
        let r = ui.add(
            egui::TextEdit::multiline(value)
                .id_salt(("planner-text", salt))
                .frame(frame)
                .desired_rows(2)
                .desired_width(310.0)
                .font(egui::FontId::proportional(13.0))
                .text_color(t.ink)
                .hint_text(egui::RichText::new(ph).size(12.5).color(t.text_weak)),
        );
        theme::tip(r, t, &tip);
    });
}

/// 渲染「策略规划（Planner）」卡：启用开关、模式/工具分段、模型、间隔、报告触发、思考强度、
/// 服务档位、常驻指令与预研简报。
///
/// `interval_text` 是间隔秒输入框的原始文本；渲染后写回 `planner.interval_seconds`（解析失败按 0，
/// 由 `problems()` 报越界）。
pub(crate) fn planner_card(
    ui: &mut Ui,
    t: &Theme,
    wb: &dyn Fn(String) -> String,
    planner: &mut PlannerConfig,
    interval_text: &mut String,
) {
    let badge = if planner.enabled {
        "已启用"
    } else {
        "未启用"
    };
    let badge_color = if planner.enabled {
        sky::LANDED
    } else {
        sky::CANOPY
    };
    let card_tip = wb(format!(
        "策略规划（Planner）：{PLANNER_DESC}；{PLANNER_CARD_NOTE}；{SAVE_TIP}"
    ));
    ff_ui::card_tip(
        ui,
        t,
        theme::Icon::Sliders,
        PLANNER_CARD_TITLE,
        &card_tip,
        Some((badge, badge_color)),
        |ui| {
            let tip = wb(format!(
                "启用策略规划（planner.enabled）：{PLANNER_ENABLED_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
            ));
            theme::row_tip(
                ui,
                t,
                "启用策略规划",
                PLANNER_ENABLED_DESC,
                Some("planner.enabled"),
                &tip,
                330.0,
                |ui| {
                    let r = ff_ui::toggle_switch(
                        ui,
                        &mut planner.enabled,
                        t,
                        "skydive-planner-enabled",
                    );
                    theme::tip(r, t, &tip);
                },
            );
            let cur = ff_ui::segment_label(&PLANNER_SEGMENTS, &planner.mode).to_string();
            let tip = wb(format!(
                "策略规划模式（planner.mode）：{PLANNER_MODE_DESC}；当前：{cur}；保存时先自动备份原文件；{SAVE_TIP}"
            ));
            segmented_row(
                ui,
                t,
                "规划模式",
                PLANNER_MODE_DESC,
                "planner.mode",
                &tip,
                &PLANNER_SEGMENTS,
                &mut planner.mode,
            );
            let cur = ff_ui::segment_label(&PLANNER_TOOLS_SEGMENTS, &planner.tools).to_string();
            let tip = wb(format!(
                "策略规划工具（planner.tools）：{PLANNER_TOOLS_DESC}；当前：{cur}；{PLANNER_CARD_NOTE}；保存时先自动备份原文件；{SAVE_TIP}"
            ));
            segmented_row(
                ui,
                t,
                "工具集",
                PLANNER_TOOLS_DESC,
                "planner.tools",
                &tip,
                &PLANNER_TOOLS_SEGMENTS,
                &mut planner.tools,
            );
            let model_ph = model_placeholder(local_codex_model_cached());
            ff_ui::field(
                ui,
                t,
                wb,
                PLANNER_CARD_TITLE,
                "模型",
                PLANNER_MODEL_DESC,
                "planner.model",
                &model_ph,
                &mut planner.model,
                false,
            );
            ff_ui::field(
                ui,
                t,
                wb,
                PLANNER_CARD_TITLE,
                "规划间隔（秒）",
                PLANNER_INTERVAL_DESC,
                "planner.interval_seconds",
                "15",
                interval_text,
                true,
            );
            let tip = wb(format!(
                "报告触发规划检查（planner.review_on_report）：{PLANNER_REVIEW_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
            ));
            theme::row_tip(
                ui,
                t,
                "报告触发规划检查",
                PLANNER_REVIEW_DESC,
                Some("planner.review_on_report"),
                &tip,
                330.0,
                |ui| {
                    let r = ff_ui::toggle_switch(
                        ui,
                        &mut planner.review_on_report,
                        t,
                        "skydive-planner-review",
                    );
                    theme::tip(r, t, &tip);
                },
            );
            ff_ui::field(
                ui,
                t,
                wb,
                PLANNER_CARD_TITLE,
                "思考强度",
                PLANNER_EFFORT_DESC,
                "planner.reasoning_effort",
                PLANNER_DEFAULT_EFFORT,
                &mut planner.reasoning_effort,
                true,
            );
            let tier_desc = tier_desc();
            ff_ui::field(
                ui,
                t,
                wb,
                PLANNER_CARD_TITLE,
                "服务档位",
                &tier_desc,
                "planner.service_tier",
                "空/default/fast",
                &mut planner.service_tier,
                true,
            );
            multiline_field(
                ui,
                t,
                wb,
                "常驻指令",
                PLANNER_INSTRUCTIONS_DESC,
                "planner.instructions",
                "优先级、里程碑或经验教训…",
                &mut planner.instructions,
                "instructions",
            );
            multiline_field(
                ui,
                t,
                wb,
                "预研简报",
                PLANNER_BRIEF_DESC,
                "planner.brief",
                "参考材料，帮助决定下一步…",
                &mut planner.brief,
                "brief",
            );
        },
    );
    planner.interval_seconds = interval_text.trim().parse::<u64>().unwrap_or(0);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use codexs_core::skydive_config::SkydiveConfig;
    use serde_json::{Value, json};

    use super::*;
    use crate::pages_skydive::{load_skydive, problem_lines, save_skydive_config};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }

    #[test]
    fn planner_copy_is_short_and_clean() {
        assert_eq!(
            PLANNER_SEGMENTS
                .iter()
                .map(|(value, _)| *value)
                .collect::<Vec<_>>(),
            PLANNER_MODES.to_vec()
        );
        assert_eq!(
            PLANNER_SEGMENTS,
            [(PLANNER_MODES[0], "逐步"), (PLANNER_MODES[1], "连续")]
        );
        assert_eq!(
            PLANNER_TOOLS_SEGMENTS
                .iter()
                .map(|(value, _)| *value)
                .collect::<Vec<_>>(),
            vec!["full", "limited"]
        );
        assert_eq!(
            PLANNER_TOOLS_SEGMENTS,
            [
                (PLANNER_DEFAULT_TOOLS, "本机 app-server"),
                (PLANNER_TOOLS[0], "Codex 后端")
            ]
        );
        for text in [
            PLANNER_CARD_TITLE,
            PLANNER_DESC,
            PLANNER_ENABLED_DESC,
            PLANNER_MODE_DESC,
            PLANNER_TOOLS_DESC,
            PLANNER_MODEL_DESC,
            PLANNER_INTERVAL_DESC,
            PLANNER_REVIEW_DESC,
            PLANNER_EFFORT_DESC,
            PLANNER_TIER_DESC,
            PLANNER_INSTRUCTIONS_DESC,
            PLANNER_BRIEF_DESC,
        ] {
            assert!(text.chars().count() <= 30, "文案应 ≤30 字：{text}");
            assert!(!text.contains("原生"), "文案不应含「原生」：{text}");
            assert!(
                !text.contains("X-") && !text.contains('/'),
                "文案不应含路径/请求头：{text}"
            );
        }
        for (_, label) in PLANNER_SEGMENTS.iter().chain(PLANNER_TOOLS_SEGMENTS.iter()) {
            assert!(!label.is_empty());
            assert!(!label.contains("原生"), "分段标签不应含「原生」：{label}");
            assert!(!label.contains("X-") && !label.contains('/'));
        }
        for needle in [
            "默认关闭",
            "Limited",
            "ChatGPT",
            "chatgpt.com",
            "Full",
            "app-server",
            "Codex 配置",
            "magpie",
            "无需 key",
            "hosts",
        ] {
            assert!(
                PLANNER_CARD_NOTE.contains(needle),
                "卡头说明应含 freefall 语义「{needle}」：{PLANNER_CARD_NOTE}"
            );
        }
        for text in [
            PLANNER_DESC,
            PLANNER_CARD_NOTE,
            PLANNER_MODEL_DESC,
            PLANNER_TOOLS_DESC,
        ] {
            assert!(!text.contains("复用主控"), "不应再出现复用主控：{text}");
        }
        assert!(PLANNER_TIER_NOTE.contains("仅 Codex 后端"));
        assert!(PLANNER_TIER_NOTE.contains("ChatGPT 后端"));
        assert!(PLANNER_TIER_NOTE.contains("是否生效取决于网关"));
        let desc = tier_desc();
        assert!(desc.contains(PLANNER_TIER_DESC), "{desc}");
        assert!(desc.contains(PLANNER_TIER_NOTE), "{desc}");
    }

    #[test]
    fn planner_defaults_are_off_full_15_true() {
        let cfg = SkydiveConfig::default();
        assert!(!cfg.planner.enabled);
        assert_eq!(cfg.planner.mode, "step");
        assert_eq!(cfg.planner.tools, "full");
        assert_eq!(cfg.planner.tools, PLANNER_DEFAULT_TOOLS);
        assert!(cfg.planner.model.is_empty());
        assert_eq!(cfg.planner.interval_seconds, 15);
        assert!(cfg.planner.review_on_report);
        assert_eq!(cfg.planner.reasoning_effort, PLANNER_DEFAULT_EFFORT);
        assert_eq!(cfg.planner.reasoning_effort, "low");
        assert!(cfg.planner.service_tier.is_empty());
        assert!(cfg.planner.instructions.is_empty());
        assert!(cfg.planner.brief.is_empty());
        assert!(cfg.planner.problems().is_empty());
        assert!(cfg.problems().iter().any(|p| p.contains("base_url")));
    }

    #[test]
    fn planner_roundtrip_preserves_unknown_nested_keys() {
        let dir = temp_dir("planner-roundtrip");
        let path = dir.join("fake_services.json");
        let src = json!({
            "skydive": {
                "mode": "native",
                "base_url": "https://api.example.test/v1",
                "model": "m",
                "audio": "none",
                "planner": {
                    "mode": "on",
                    "custom": {"x": 1},
                    "model": "pm",
                    "interval_seconds": 30,
                    "review_on_report": true,
                    "p_extra": 4,
                    "nested": {"a": 1}
                }
            }
        });
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&src).expect("应能序列化测试数据"),
        )
        .expect("应能写临时文件");
        let mut form = load_skydive(&path).expect("应能读取 skydive 配置");
        // 旧自创 mode=on 兼容：enabled=true、mode 取默认 step；旧 base_url/api_key 不读。
        assert!(form.planner.enabled);
        assert_eq!(form.planner.mode, "step");
        assert_eq!(form.planner.tools, "full");
        assert_eq!(form.planner.model, "pm");
        assert_eq!(form.planner.interval_seconds, 30);
        assert!(form.planner.review_on_report);
        form.planner.enabled = true;
        form.planner.mode = "continuous".into();
        form.planner.tools = "full".into();
        form.planner.model = " pm2 ".into();
        form.planner.interval_seconds = 45;
        form.planner.review_on_report = false;
        form.planner.reasoning_effort = " high ".into();
        form.planner.service_tier = " fast ".into();
        form.planner.instructions = " 常驻指令 ".into();
        form.planner.brief = " 预研简报 ".into();
        let (backup, saved) = save_skydive_config(&path, &form).expect("应能保存");
        assert!(backup.is_some(), "应生成备份");
        assert!(saved.planner.enabled);
        assert_eq!(saved.planner.mode, "continuous");
        assert_eq!(saved.planner.tools, "full");
        assert_eq!(saved.planner.model, "pm2");
        assert_eq!(saved.planner.interval_seconds, 45);
        assert!(!saved.planner.review_on_report);
        assert_eq!(saved.planner.reasoning_effort, "high");
        assert_eq!(saved.planner.service_tier, "fast");
        assert_eq!(saved.planner.instructions, "常驻指令");
        assert_eq!(saved.planner.brief, "预研简报");
        let text = std::fs::read_to_string(&path).expect("应能读回");
        let doc: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        let p = &doc["skydive"]["planner"];
        assert_eq!(p["p_extra"], 4);
        assert_eq!(p["nested"], json!({"a": 1}));
        assert_eq!(p["enabled"], true);
        assert_eq!(p["mode"], "continuous");
        assert_eq!(p["tools"], "full");
        assert_eq!(p["model"], "pm2");
        assert_eq!(p["interval_seconds"], 45);
        assert_eq!(p["review_on_report"], false);
        assert_eq!(p["reasoning_effort"], "high");
        assert_eq!(p["service_tier"], "fast");
        assert_eq!(p["instructions"], "常驻指令");
        assert_eq!(p["brief"], "预研简报");
        // 未知嵌套键原样保留，不被读取也不被覆盖。
        assert_eq!(p["custom"], json!({"x": 1}));
        let reloaded = load_skydive(&path).expect("应能再读");
        assert_eq!(reloaded, saved);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn model_placeholder_shows_local_codex_model_when_available() {
        assert_eq!(model_placeholder(""), "留空 = 跟随 Codex 配置");
        assert_eq!(model_placeholder("  "), "留空 = 跟随 Codex 配置");
        assert_eq!(
            model_placeholder(" vendor/model-x "),
            "留空 = 跟随 Codex 配置（当前：vendor/model-x）"
        );
    }

    #[test]
    fn planner_problems_surface_in_validation_lines() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "none",
            "planner": {
                "mode": "auto",
                "tools": "bogus",
                "interval_seconds": 4,
                "model": "bad model",
                "reasoning_effort": "LOW",
                "service_tier": "bad-tier",
                "instructions": "字".repeat(2001),
                "brief": "简".repeat(2001)
            }
        }));
        let lines = problem_lines(&cfg);
        for needle in [
            "planner.mode",
            "planner.tools",
            "planner.interval_seconds",
            "planner.model",
            "planner.reasoning_effort",
            "planner.service_tier",
            "planner.instructions",
            "planner.brief",
        ] {
            assert!(
                lines.iter().any(|line| line.contains(needle)),
                "校验提示缺少 {needle}：{lines:?}"
            );
        }
        let ok = SkydiveConfig::from_value(&json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "none",
            "planner": {
                "enabled": true,
                "mode": "continuous",
                "tools": "full",
                "interval_seconds": 3600,
                "model": "pm",
                "reasoning_effort": "high",
                "service_tier": "fast",
                "instructions": "常驻指令",
                "brief": "预研简报"
            }
        }));
        assert!(ok.problems().is_empty(), "{:?}", ok.problems());
    }
}
