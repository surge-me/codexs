//! 「个性化增强」页与共享状态：把 Codex 桌面端「个性化」设置翻译成风格指令、写入全局 AGENTS.md 托管块的开关、状态与守护。
//!
//! 「压缩续接」页的渲染在 `pages_enhance_continuity.rs`，与本页共用 `EnhanceState`、加载与动作派发。
//! 状态用 `codexs_core::enhance::status`（结构化 `EnhanceStatus`）；开关/同步/守护委托 `codexs_ctl::enhance`；
//! 当前个性化设置摘要与指令预览在后台读取个性化文档与用户设置后缓存，避免每帧读盘。

use std::path::Path;
use std::time::Instant;

use codexs_core::config::CodexsConfig;
use codexs_core::enhance::{
    ContinuityStatus, EnhanceStatus, continuity_status, response_presentation_mode,
    status as core_status,
};
use codexs_ctl::enhance;
use egui::{Frame, Label, Margin, RichText, Stroke, Ui};
use serde_json::{Map, Value};

use crate::app::{App, Page, TaskMessage};
use crate::ff_ui::{self, CalloutKind, PillKind};
pub(crate) use crate::pages_lab::{can_start_apply, guard_due, take_guard_error};
use crate::theme;

/// 顶部说明条口径：官方由 OpenAI 服务端套用，走 Magpie / 第三方模型不生效；Codexs 作为伪后端翻译成风格指令写入 AGENTS.md 托管块。
pub(crate) const INFO_BAR: &str = "Codex 桌面端『个性化』页的设置（基础风格和语气、温暖、热情、表情符号、可视化回答、条理清晰与自定义指令）官方由 OpenAI 服务端套用；走 Magpie / 第三方模型时不会生效。Codexs 作为伪后端（伪装的后端）把它们翻译成一段风格指令，写进全局 AGENTS.md 的托管块，让每次会话真正带上";

/// 压缩续接说明条口径：提示词级约束，新回合生效，不能保证 100%。
pub(crate) const CONTINUITY_INFO: &str = "上下文压缩后容易把旧用户消息当新消息重新回应、重做已完成事项；Codexs 作为伪后端（伪装的后端）在全局 AGENTS.md 追加压缩续接托管块，要求压缩摘要写「## 接续状态」，压缩后从它继续未完成动作。属于提示词级约束，新回合生效，不能保证 100%";

/// 指令预览为空时的提示。
pub(crate) const PREVIEW_EMPTY_HINT: &str =
    "当前个性化设置为默认，无需注入；在 Codex「个性化」里改动任意一项后会自动同步";
/// 个性化增强开关关闭时的预览提示。
pub(crate) const PREVIEW_DISABLED_HINT: &str =
    "个性化增强已关闭：不会向 AGENTS.md 写入个性化指令；打开开关后生效";
/// 个性化文档 `enabled=false`（Codex 里关闭了个性化）时的预览提示。
pub(crate) const PREVIEW_DOC_OFF_HINT: &str =
    "已在 Codex「个性化」里关闭个性化：不会注入风格指令；打开后生效";
/// 个性化文档或用户设置读取失败时的预览提示。
pub(crate) const PREVIEW_ERROR_HINT: &str =
    "个性化设置读取失败，暂时无法生成预览（原因见上方错误）";

/// 个性化设置摘要的固定行顺序。
pub(crate) const SUMMARY_LABELS: [&str; 7] = [
    "基础风格和语气",
    "温暖",
    "热情",
    "表情符号",
    "可视化回答",
    "条理清晰",
    "自定义指令",
];

const DEFAULT_VALUE: &str = "默认";
const PERSONALIZATION_FILE: &str = "fake_personalization.json";

/// 增强设置页（个性化增强 / 压缩续接）的加载、操作与守护状态。
#[derive(Default)]
pub(crate) struct EnhanceState {
    pub status: Option<Result<EnhanceStatus, String>>,
    pub continuity: Option<Result<ContinuityStatus, String>>,
    pub pending: Option<EnhanceAction>,
    pub guard_inflight: bool,
    pub last_guard: Option<Instant>,
    /// 待显示的守护/操作错误（后台任务写入，`enhance_tick` 节流弹出）。
    pub guard_error: Option<String>,
    /// 上次弹出错误横幅的时间。
    pub last_guard_error: Option<Instant>,
    /// 最近一次操作（开关/同步）返回的提示。
    pub last_notice: Option<String>,
    /// 个性化设置摘要（后台加载，避免每帧读盘）。
    pub summary: Option<EnhanceSummary>,
}

impl EnhanceState {
    /// 个性化增强状态是否已真正返回（`Some(Err(""))` 是加载中占位，不算）；`--smoke-render` 就绪判定也用它。
    pub(crate) fn loaded(&self) -> bool {
        match &self.status {
            Some(Ok(_)) => true,
            Some(Err(e)) => !e.is_empty(),
            None => false,
        }
    }

    /// 压缩续接状态是否已真正返回；`--smoke-render` 就绪判定也用它。
    pub(crate) fn continuity_loaded(&self) -> bool {
        match &self.continuity {
            Some(Ok(_)) => true,
            Some(Err(e)) => !e.is_empty(),
            None => false,
        }
    }
}

/// 增强设置页可发起的操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnhanceAction {
    Enable(bool),
    EnableContinuity(bool),
    Sync,
}

impl EnhanceAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Enable(true) => "开启个性化增强",
            Self::Enable(false) => "关闭个性化增强",
            Self::EnableContinuity(true) => "开启压缩续接",
            Self::EnableContinuity(false) => "关闭压缩续接",
            Self::Sync => "同步增强设置",
        }
    }
}

/// 页面读取到的个性化设置摘要（以及个性化文档是否被关闭）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct EnhanceSummary {
    pub rows: Vec<(String, String)>,
    /// 个性化文档 `enabled == false`（Codex 里关闭了个性化）。
    pub doc_disabled: bool,
}

/// 个性化文档里的性格中文名（与 `codexs_core::enhance` 保持一致）。
fn personality_type_label(key: Option<&str>) -> String {
    let key = key.map(str::trim).filter(|key| !key.is_empty());
    match key {
        None | Some("default") => DEFAULT_VALUE.to_string(),
        Some("cynic") => "愤世嫉俗".to_string(),
        Some("robot") => "机器人".to_string(),
        Some("listener") => "倾听者".to_string(),
        Some("nerd") => "书呆子".to_string(),
        Some(other) => other.to_string(),
    }
}

fn trait_label(traits: Option<&Map<String, Value>>, key: &str) -> String {
    match traits
        .and_then(|traits| traits.get(key))
        .and_then(Value::as_str)
    {
        Some("less") => "更少".to_string(),
        Some("more") => "更多".to_string(),
        _ => DEFAULT_VALUE.to_string(),
    }
}

/// 从个性化文档与用户设置生成 7 行摘要（顺序同 [`SUMMARY_LABELS`]，空/默认显示「默认」）。
pub(crate) fn personalization_summary(
    doc: &Map<String, Value>,
    settings: &Map<String, Value>,
) -> Vec<(String, String)> {
    let traits = doc.get("personality_traits").and_then(Value::as_object);
    let personality = personality_type_label(
        doc.get("personality_type_selection")
            .and_then(Value::as_str),
    );
    let presentation = match response_presentation_mode(doc, settings).as_str() {
        "rich" => "丰富（默认）".to_string(),
        "standard" => "标准".to_string(),
        other => other.to_string(),
    };
    let custom = doc
        .get("traits_model_message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(DEFAULT_VALUE)
        .to_string();
    let values = [
        personality,
        trait_label(traits, "warm"),
        trait_label(traits, "enthusiastic"),
        trait_label(traits, "emoji"),
        presentation,
        trait_label(traits, "scannable"),
        custom,
    ];
    SUMMARY_LABELS
        .iter()
        .zip(values)
        .map(|(label, value)| (label.to_string(), value))
        .collect()
}

/// 预览区显示文本：有指令原样显示，否则显示全默认提示。
pub(crate) fn preview_display(instruction: Option<&str>) -> String {
    match instruction {
        Some(text) if !text.trim().is_empty() => text.to_string(),
        _ => PREVIEW_EMPTY_HINT.to_string(),
    }
}

/// 预览区文本：优先 `status.instruction`（启用且可注入时的正文，与真正写入托管块的内容同源）；
/// 为空时按原因给提示：开关已关闭 / 文档读取失败 / Codex 里关闭了个性化 / 全默认。
pub(crate) fn preview_for(status: &EnhanceStatus, summary: Option<&EnhanceSummary>) -> String {
    if status
        .instruction
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty())
    {
        return preview_display(status.instruction.as_deref());
    }
    if !status.enabled {
        return PREVIEW_DISABLED_HINT.to_string();
    }
    if status.doc_error.is_some() {
        return PREVIEW_ERROR_HINT.to_string();
    }
    if summary.is_some_and(|summary| summary.doc_disabled) {
        return PREVIEW_DOC_OFF_HINT.to_string();
    }
    PREVIEW_EMPTY_HINT.to_string()
}

/// 状态行文案：出错 / 已关闭 / 已生效并同步 / 已开启但未同步。
pub(crate) fn status_line(status: &EnhanceStatus) -> String {
    if let Some(error) = status
        .error
        .as_ref()
        .or(status.state_error.as_ref())
        .or(status.doc_error.as_ref())
    {
        return format!("出错：{error}");
    }
    if !status.enabled {
        return "已关闭：不会向 AGENTS.md 写入个性化指令".to_string();
    }
    if status.in_sync {
        return "已生效并同步：AGENTS.md 托管块与当前个性化设置一致".to_string();
    }
    if should_guard(status) {
        "已开启但 AGENTS.md 未同步（每 10 秒守护会自动补同步，也可点「立即同步」）".to_string()
    } else {
        "已开启但 AGENTS.md 未同步".to_string()
    }
}

/// 状态短词（≤10 字）与胶囊色：按 `status_line` / `continuity_status_line` 的前缀口径映射。
pub(crate) fn status_short(line: &str) -> (&'static str, PillKind) {
    if line.starts_with("出错：") {
        ("出错", PillKind::Cutaway)
    } else if line.starts_with("已关闭：") {
        ("已关闭", PillKind::Neutral)
    } else if line.starts_with("已生效并同步：") {
        ("已同步", PillKind::Landed)
    } else {
        ("未同步", PillKind::Hold)
    }
}

/// 个性化增强状态短词与胶囊色（状态行右列用）。
pub(crate) fn enhance_status_pill(status: &EnhanceStatus) -> (&'static str, PillKind) {
    status_short(&status_line(status))
}

/// 守护是否需要补同步：启用、未同步且无任何错误（与 `codexs_ctl::enhance::guard_tick` 的同步条件一致）。
pub(crate) fn should_guard(status: &EnhanceStatus) -> bool {
    status.enabled
        && !status.in_sync
        && status.error.is_none()
        && status.state_error.is_none()
        && status.doc_error.is_none()
}

/// 状态卡红字错误行（状态文件 / 个性化文档 / 托管块标记解析）。
pub(crate) fn error_lines(status: &EnhanceStatus) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(error) = &status.state_error {
        lines.push(format!("状态文件错误：{error}"));
    }
    if let Some(error) = &status.doc_error {
        lines.push(format!("个性化文档错误：{error}"));
    }
    if let Some(error) = &status.error {
        lines.push(format!("错误：{error}"));
    }
    lines
}

/// 压缩续接状态行：出错 / 已关闭 / 已生效并同步 / 未同步。
pub(crate) fn continuity_status_line(status: &ContinuityStatus) -> String {
    if let Some(error) = status.error.as_ref().or(status.state_error.as_ref()) {
        return format!("出错：{error}");
    }
    if !status.enabled {
        return "已关闭：不会向 AGENTS.md 写入压缩续接指令".to_string();
    }
    if status.in_sync {
        return "已生效并同步：AGENTS.md 续接托管块与当前规则一致".to_string();
    }
    if should_guard_continuity(status) {
        "已开启但 AGENTS.md 未同步（每 10 秒守护会自动补同步，也可点「立即同步」）".to_string()
    } else {
        "已开启但 AGENTS.md 未同步".to_string()
    }
}

/// 压缩续接状态短词与胶囊色（状态行右列用）。
pub(crate) fn continuity_status_pill(status: &ContinuityStatus) -> (&'static str, PillKind) {
    status_short(&continuity_status_line(status))
}

/// 续接守护是否需要补同步：启用、未同步且无任何错误。
pub(crate) fn should_guard_continuity(status: &ContinuityStatus) -> bool {
    status.enabled && !status.in_sync && status.error.is_none() && status.state_error.is_none()
}

/// 压缩续接红字错误行（续接状态文件 / 续接托管块标记解析）。
pub(crate) fn continuity_error_lines(status: &ContinuityStatus) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(error) = &status.state_error {
        lines.push(format!("续接状态文件错误：{error}"));
    }
    if let Some(error) = &status.error {
        lines.push(format!("续接错误：{error}"));
    }
    lines
}

fn normalize_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    text.strip_prefix("//?/")
        .unwrap_or(text.as_str())
        .to_string()
}

/// 目标文件与符号链接说明：去掉 Windows `\\?\` 前缀后真实写入路径与目标路径不同，注明「符号链接 → 真实文件」。
pub(crate) fn target_lines(status: &EnhanceStatus) -> (String, Option<String>) {
    let target = status.target_path.display().to_string();
    if normalize_path(&status.resolved_path) == normalize_path(&status.target_path) {
        return (target, None);
    }
    let note = format!("符号链接 → 真实文件：{}", status.resolved_path.display());
    (target, Some(note))
}

fn load_optional_object(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("读取 {} 失败：{error}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{} 顶层不是 JSON 对象", path.display())),
    }
}

/// 读取个性化文档与用户设置，生成摘要；读取失败时退回全默认（错误由状态卡的 `doc_error` 显示）。
pub(crate) fn load_personalization(cfg: &CodexsConfig) -> EnhanceSummary {
    let doc = load_optional_object(&cfg.data.dir.join(PERSONALIZATION_FILE)).unwrap_or_default();
    let settings = load_optional_object(&cfg.data.user_settings).unwrap_or_default();
    EnhanceSummary {
        rows: personalization_summary(&doc, &settings),
        doc_disabled: matches!(doc.get("enabled"), Some(Value::Bool(false))),
    }
}

impl App {
    /// 渲染「个性化增强」页：三张卡片（个性化增强、当前个性化设置、指令预览）与底部操作按钮。
    pub(crate) fn show_personalization(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let pending_any = self.enhance.pending.is_some();
        let pending_label = self.enhance.pending.map(EnhanceAction::label);
        let guard_inflight = self.enhance.guard_inflight;
        let summary_rows = self
            .enhance
            .summary
            .as_ref()
            .map(|summary| summary.rows.clone());
        // 预览与真正写入托管块的正文同源：优先 `status.instruction`，为空时按原因给提示。
        let preview: Option<(String, bool)> = match &self.enhance.status {
            Some(Ok(status)) => Some((
                preview_for(status, self.enhance.summary.as_ref()),
                status
                    .instruction
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty()),
            )),
            _ => None,
        };
        let last_notice = self.enhance.last_notice.clone();
        let mut chosen: Option<EnhanceAction> = None;
        let mut refresh = false;

        let badge: Option<(&'static str, egui::Color32)> = match &self.enhance.status {
            Some(Ok(status)) if status.enabled => Some(("已开启", theme::ff::LANDED)),
            Some(Ok(_)) => Some(("已关闭", theme::ff::NEUTRAL)),
            _ => None,
        };
        ff_ui::card_tip(
            ui,
            &theme,
            theme::Icon::Sliders,
            "个性化增强",
            INFO_BAR,
            badge,
            |ui| match &self.enhance.status {
                Some(Ok(status)) => {
                    let editable = can_start_apply(pending_any, guard_inflight);
                    let hint = status_line(status);
                    let switch_tip = if let Some(label) = pending_label {
                        format!("正在执行「{label}」，完成后会自动更新，请不要重复点击")
                    } else if guard_inflight {
                        "守护正在补同步，稍等片刻".to_string()
                    } else if status.enabled {
                        "关闭后立即从全局 AGENTS.md 移除 Codexs 个性化托管块（改动前自动备份）；可随时重新开启"
                            .to_string()
                    } else {
                        "开启后把 Codex 桌面端『个性化』设置翻译成风格指令写入全局 AGENTS.md 托管块（改动前自动备份）"
                            .to_string()
                    };
                    theme::row_tip(
                        ui,
                        &theme,
                        "个性化增强",
                        "把 Codex 桌面端『个性化』设置翻译成风格指令，写进全局 AGENTS.md 的托管块",
                        None,
                        &switch_tip,
                        120.0,
                        |ui| {
                            let mut on = status.enabled;
                            let mut changed = false;
                            let resp = ui
                                .add_enabled_ui(editable, |ui| {
                                    let resp = theme::toggle_switch_salted(
                                        ui,
                                        &mut on,
                                        &theme,
                                        "enhance-personalization",
                                    );
                                    changed = resp.changed();
                                    resp
                                })
                                .inner;
                            theme::tip(resp, &theme, &switch_tip);
                            if changed {
                                chosen = Some(EnhanceAction::Enable(on));
                            }
                            if let Some(label) = pending_label {
                                let note = ui.add(Label::new(
                                    RichText::new(format!("{label}中…"))
                                        .size(12.0)
                                        .color(theme.text_weak),
                                ));
                                theme::tip(note, &theme, "正在写入改动（先自动备份），稍等片刻");
                            }
                        },
                    );

                    let (word, kind) = enhance_status_pill(status);
                    theme::row_tip(ui, &theme, "状态", &hint, None, &hint, 200.0, |ui| {
                        let resp = ff_ui::status_pill(ui, word, kind);
                        theme::tip(resp, &theme, &hint);
                    });

                    let (target, link_note) = target_lines(status);
                    let target_desc = match &link_note {
                        Some(note) => format!("{target}（{note}）"),
                        None => target.clone(),
                    };
                    let target_tip = format!(
                        "全局 AGENTS.md 目标文件：{target_desc}；Codex 每个会话/回合会把它作为用户指令注入"
                    );
                    theme::row_tip(
                        ui,
                        &theme,
                        "目标文件",
                        &target_tip,
                        None,
                        &target_tip,
                        430.0,
                        |ui| {
                            let label = theme::mono_value(&theme, &target);
                            let resp = ui.add(Label::new(label).wrap());
                            theme::tip(resp, &theme, &target_tip);
                        },
                    );
                    let (block_text, block_color) = if status.block_present {
                        ("存在", theme::ff::LANDED)
                    } else {
                        ("缺失", theme::ff::NEUTRAL)
                    };
                    let block_tip = "AGENTS.md 里由 Codexs 管理的个性化托管块（begin/end 标记之间）；关闭增强或个性化全默认时会移除";
                    theme::row_tip(
                        ui,
                        &theme,
                        "托管块",
                        block_tip,
                        None,
                        block_tip,
                        120.0,
                        |ui| {
                            let resp = ff_ui::badge(ui, &theme, block_text, block_color);
                            theme::tip(resp, &theme, block_tip);
                        },
                    );
                    let errors = error_lines(status);
                    if !errors.is_empty() {
                        ui.add_space(8.0);
                        for line in errors {
                            ff_ui::callout(ui, &theme, CalloutKind::Error, &line);
                            ui.add_space(6.0);
                        }
                    }
                }
                Some(Err(e)) if !e.is_empty() => {
                    let desc = format!("无法读取增强设置状态：{e}");
                    theme::row_tip(ui, &theme, "读取失败", &desc, None, &desc, 0.0, |_| ());
                }
                _ => {
                    theme::row(
                        ui,
                        &theme,
                        "正在加载…",
                        "正在读取增强设置状态与个性化设置，稍等片刻",
                        None,
                        0.0,
                        |_| (),
                    );
                }
            },
        );

        ff_ui::card(
            ui,
            &theme,
            theme::Icon::List,
            "当前个性化设置",
            None,
            |ui| match &summary_rows {
                Some(rows) => {
                    for (label, value) in rows {
                        let tip = format!("{label}：{value}");
                        theme::row_tip(ui, &theme, label, &tip, None, &tip, 280.0, |ui| {
                            let resp = ui.add(Label::new(theme::value(&theme, value)).wrap());
                            theme::tip(resp, &theme, &tip);
                        });
                    }
                }
                None => {
                    theme::row(
                        ui,
                        &theme,
                        "正在读取…",
                        "正在读取个性化文档与用户设置",
                        None,
                        0.0,
                        |_| (),
                    );
                }
            },
        );

        ff_ui::card(ui, &theme, theme::Icon::Search, "指令预览", None, |ui| {
            theme::collapsing(
                ui,
                &theme,
                "enhance-preview-fold",
                "展开指令预览",
                |ui| match &preview {
                    Some((text, true)) => {
                        let mut text = text.clone();
                        let width = ui.available_width();
                        let rows = text.lines().count().clamp(3, 18);
                        let frame = Frame::new()
                            .fill(theme.field)
                            .stroke(Stroke::new(1.0, theme.line))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 8));
                        let resp = ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .id_salt("enhance-instruction-preview")
                                .frame(frame)
                                .interactive(false)
                                .desired_rows(rows)
                                .desired_width(width)
                                .font(egui::FontId::monospace(theme.code_size))
                                .text_color(theme.ink),
                        );
                        theme::tip(
                            resp,
                            &theme,
                            "将写入全局 AGENTS.md 托管块的指令正文（只读）",
                        );
                    }
                    Some((text, false)) => {
                        let label = RichText::new(text).size(13.0).color(theme.text_secondary);
                        let resp = ui.add(Label::new(label).wrap());
                        theme::tip(resp, &theme, "当前没有需要注入的指令");
                    }
                    None => {
                        theme::row(
                            ui,
                            &theme,
                            "正在加载…",
                            "正在读取个性化设置，稍等片刻",
                            None,
                            0.0,
                            |_| (),
                        );
                    }
                },
            );
        });

        ui.add_space(16.0);
        let busy = pending_any || guard_inflight;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let sync_tip = if let Some(label) = pending_label {
                format!("正在执行「{label}」，完成后再操作")
            } else if guard_inflight {
                "守护正在补同步，稍等片刻".to_string()
            } else {
                "立即把个性化增强与压缩续接同步到全局 AGENTS.md 托管块（改动前自动备份；内容一致时不写不备份）"
                    .to_string()
            };
            let sync = ui
                .add_enabled_ui(!busy, |ui| theme::primary_button(ui, "立即同步", &theme))
                .inner;
            if theme::tip(sync, &theme, &sync_tip).clicked() {
                chosen = Some(EnhanceAction::Sync);
            }
            let refresh_resp = ui
                .add_enabled_ui(!busy, |ui| theme::secondary_button(ui, "刷新", &theme))
                .inner;
            if theme::tip(
                refresh_resp,
                &theme,
                "重新读取增强设置状态、个性化设置与压缩续接状态（只读，不写文件）",
            )
            .clicked()
            {
                refresh = true;
            }
        });
        if let Some(notice) = last_notice {
            ui.add_space(8.0);
            let text = theme::weak(&theme, format!("最近操作：{notice}"));
            let resp = ui.add(Label::new(text).wrap());
            theme::tip(resp, &theme, notice);
        }
        if refresh {
            self.spawn_enhance_load(&ctx);
        }
        if let Some(action) = chosen {
            self.apply_enhance_action(&ctx, action);
        }
    }

    pub(crate) fn spawn_enhance_load(&mut self, ctx: &egui::Context) {
        // 占位 `Some(Err(""))` 表示加载中，避免 `enhance_tick` 每帧重复派发。
        self.enhance.status = Some(Err(String::new()));
        self.enhance.continuity = Some(Err(String::new()));
        self.enhance.summary = None;
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let status = core_status(&cfg);
            let continuity = continuity_status(&cfg);
            let summary = load_personalization(&cfg);
            TaskMessage::silent(move |app: &mut App| {
                app.enhance.status = Some(Ok(status));
                app.enhance.continuity = Some(Ok(continuity));
                app.enhance.summary = Some(summary);
            })
        });
    }

    pub(crate) fn enhance_tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if let Some(message) = take_guard_error(
            &mut self.enhance.guard_error,
            &mut self.enhance.last_guard_error,
            now,
        ) {
            self.set_banner(ctx, message, true);
        }
        let on_enhance_page = matches!(self.page, Page::Personalization | Page::Continuity);
        if on_enhance_page
            && (self.enhance.status.is_none() || self.enhance.continuity.is_none())
            && self.enhance.pending.is_none()
        {
            self.spawn_enhance_load(ctx);
        }
        if guard_due(
            self.enhance.last_guard,
            now,
            self.enhance.guard_inflight,
            self.enhance.pending.is_some(),
            self.busy.is_some(),
        ) {
            self.enhance.guard_inflight = true;
            self.enhance.last_guard = Some(now);
            let cfg = self.cfg.clone();
            self.spawn_task(ctx, move || match enhance::guard_tick(&cfg) {
                Ok(Some(message)) => TaskMessage {
                    message,
                    is_error: false,
                    clears_busy: false,
                    apply: Some(Box::new(|app: &mut App| {
                        app.enhance.guard_inflight = false;
                        if matches!(app.page, Page::Personalization | Page::Continuity) {
                            app.enhance.status = None;
                            app.enhance.continuity = None;
                            app.enhance.summary = None;
                        }
                    })),
                },
                Ok(None) => TaskMessage::silent(|app: &mut App| app.enhance.guard_inflight = false),
                Err(e) => TaskMessage::silent(move |app: &mut App| {
                    app.enhance.guard_inflight = false;
                    app.enhance.guard_error = Some(format!("增强设置守护失败：{e}"));
                }),
            });
        }
    }

    pub(crate) fn apply_enhance_action(&mut self, ctx: &egui::Context, action: EnhanceAction) {
        if !can_start_apply(self.enhance.pending.is_some(), self.enhance.guard_inflight) {
            return;
        }
        let label = action.label();
        let cfg = self.cfg.clone();
        self.enhance.pending = Some(action);
        self.spawn_task(ctx, move || {
            let result = match action {
                EnhanceAction::Enable(enabled) => enhance::set_enabled(&cfg, enabled),
                EnhanceAction::EnableContinuity(enabled) => {
                    if enabled {
                        enhance::continuity_on(&cfg)
                    } else {
                        enhance::continuity_off(&cfg)
                    }
                }
                EnhanceAction::Sync => enhance::sync(&cfg),
            };
            match result {
                Ok(message) => {
                    let notice = message.clone();
                    TaskMessage {
                        message,
                        is_error: false,
                        clears_busy: false,
                        apply: Some(Box::new(move |app: &mut App| {
                            app.enhance.pending = None;
                            app.enhance.status = None;
                            app.enhance.continuity = None;
                            app.enhance.summary = None;
                            app.enhance.last_notice = Some(notice);
                        })),
                    }
                }
                Err(e) => {
                    let error = format!("{label}失败：{e}");
                    TaskMessage::silent(move |app: &mut App| {
                        app.enhance.pending = None;
                        app.enhance.status = None;
                        app.enhance.continuity = None;
                        app.enhance.summary = None;
                        app.enhance.guard_error = Some(error);
                    })
                }
            }
        });
    }
}
