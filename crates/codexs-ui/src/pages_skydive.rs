//! Skydive 功能页：电脑操控助手的后端模式、主控/ASR/Guardian 模型与默认思考强度、速度配置。
//!
//! 配置存放在服务配置文件（`data/fake_services.json`）的 `skydive` 块；保存时读原文本、
//! 用 `SkydiveConfig::trimmed().apply_to_map` 只覆盖已知键（保留其它块、`_readme` 与块内未知键），
//! 经 `write_with_backup` 写盘，再通知本地服务重载。

use std::path::{Path, PathBuf};

use codexs_core::skydive_config::{
    AUDIO_ASR, AUDIO_NATIVE, AUDIO_NONE, GUARDIAN_MAIN, GUARDIAN_OFF, GUARDIAN_SEPARATE,
    MODE_NATIVE, MODE_PROXY, SkydiveConfig,
};
use codexs_ctl::files::write_with_backup;
use egui::Ui;
use serde_json::Value;

use crate::actions;
use crate::app::{App, Page, TaskMessage};
use crate::ff_ui::{self, CalloutKind};
use crate::pages_diag::backup_text;
use crate::theme::{self, ff as sky};

mod planner;

/// 保存中的后台任务标签（页头按钮与 `App::busy` 共用）。
const SAVE_BUSY: &str = "保存 Skydive 配置";

/// 顶部说明。
pub(crate) const INFO_BAR: &str = "Skydive 是 Codex 的电脑操控助手：平时用第三方模型（如 Magpie、OpenAI 兼容接口）选「Codexs 自己处理（用下面填的模型接口）」——Codexs 在本机接住电脑操控请求，再调用下面填的主控模型与语音识别接口；只有你另有一个实现了 Skydive 协议的外部服务端时，才选「转发给外部 Skydive 服务」。保存前自动备份，保存后通知本地服务重载";
/// 运行模式说明。
pub(crate) const MODE_DESC: &str = "由谁处理 Skydive 的电脑操控请求：「Codexs 自己处理（用下面填的模型接口）」= Codexs 在本机接住请求，用下面填的标准 OpenAI 兼容接口当主控模型（第三方模型网关如 Magpie 正是这种用法）——用第三方模型就选这个；「转发给外部 Skydive 服务」= 把请求原样转给另一个实现了 Skydive 协议的服务端（普通模型网关如 Magpie 不算，会 404）";
/// 主控模型说明。
pub(crate) const MAIN_MODEL_DESC: &str = "主控模型负责看屏幕、听声音并输出电脑操控命令；「Codexs 自己处理」= 真正调用你填的模型接口（视觉操控主控）；「转发给外部 Skydive 服务」= 只把模型名随请求头 X-Skydive-Model 发给外部服务";
/// 密钥说明。
pub(crate) const KEY_DESC: &str = "API Key，作为 Authorization: Bearer 发送；留空表示不带";
/// 模型说明。
pub(crate) const MODEL_DESC: &str = "模型名；「Codexs 自己处理」= 视觉操控主控；「转发给外部 Skydive 服务」= 转发目标（随请求头 X-Skydive-Model 发送）";
/// 视觉开关说明。
pub(crate) const VISION_DESC: &str =
    "主控模型能否接收屏幕截图帧（vision）；关闭后只发送文字与音频转写";
/// 音频处理方式说明。
pub(crate) const AUDIO_DESC: &str =
    "语音怎么交给主控模型：asr = 先语音识别再交给主控；native = 直接送模型；none = 忽略音频";
/// 抽帧间隔说明。
pub(crate) const FRAME_INTERVAL_DESC: &str = "每隔多久从屏幕画面抽一帧（毫秒，200–10000）";
/// 每轮最多帧数说明。
pub(crate) const MAX_FRAMES_DESC: &str = "每轮对话最多送多少帧画面（推荐 1–2，上限 32）";
/// ASR 区块说明。
pub(crate) const ASR_SECTION_DESC: &str = "语音识别（ASR）可选：音频处理方式选「先语音识别（ASR）」时必填；「Codexs 自己处理」模式走 /v1/audio/transcriptions";
/// ASR 模型说明。
pub(crate) const ASR_MODEL_DESC: &str = "转写模型，例如 whisper-1、gpt-4o-transcribe";
/// Guardian 区块说明。
pub(crate) const GUARDIAN_SECTION_DESC: &str = "安全审查 Guardian 在执行电脑操控动作前做安全检查：允许 / 阻断 / 取消 / 不可用；默认关闭，可设为复用主控模型或独立模型";
/// Guardian 模式说明。
pub(crate) const GUARDIAN_MODE_DESC: &str = "安全审查用哪个模型：main = 复用主控模型；separate = 独立模型；off = 关闭（不调模型，动作直接放行）";
/// Guardian 复用主控时的只读说明。
pub(crate) const GUARDIAN_MAIN_NOTE: &str =
    "复用主控模型：使用上面主控模型的接口地址、密钥与模型做安全审查";
/// Guardian 关闭时的只读说明。
pub(crate) const GUARDIAN_OFF_NOTE: &str = "已关闭安全审查：不调用 Guardian 模型，每个动作仍按协议发 safety.started → safety.finished(allowed) 直接放行";
/// Guardian 顺序强校验说明。
pub(crate) const GUARDIAN_ORDER_NOTE: &str =
    "客户端强校验 started→finished 顺序；Guardian 失败按 unavailable 处理";
/// 默认思考强度说明。
pub(crate) const REASONING_DESC: &str = "默认思考强度（reasoning_effort），共 9 档：none / xlow / low / medium / high / xhigh / 2xhigh / 3xhigh / max；随主控请求作为 reasoning_effort 发送（xlow→minimal，2xhigh/3xhigh/max→xhigh）";
/// 默认速度说明。
pub(crate) const SPEED_DESC: &str = "默认速度（speed），共 3 档：deliberate / balanced / fast";
/// 保存后生效提示。
pub(crate) const SAVE_TIP: &str = "改完点右上角「保存 Skydive 配置」，保存时先自动备份原文件，保存后自动通知本地服务重载，立即生效";

/// 运行模式下拉选项（值、白话标签）。
pub(crate) const MODE_OPTIONS: [(&str, &str); 2] = [
    (MODE_PROXY, "转发给外部 Skydive 服务（需另有服务端）"),
    (MODE_NATIVE, "Codexs 自己处理（用下面填的模型接口）"),
];
/// 音频处理方式下拉选项。
pub(crate) const AUDIO_OPTIONS: [(&str, &str); 3] = [
    (AUDIO_ASR, "先语音识别（ASR）"),
    (AUDIO_NATIVE, "直接送模型（原生音频）"),
    (AUDIO_NONE, "忽略音频"),
];
/// Guardian 模式下拉选项。
pub(crate) const GUARDIAN_OPTIONS: [(&str, &str); 3] = [
    (GUARDIAN_MAIN, "复用主控模型"),
    (GUARDIAN_SEPARATE, "独立模型"),
    (GUARDIAN_OFF, "关闭（不审查，直接允许）"),
];
/// 默认思考强度 9 档下拉选项。
pub(crate) const REASONING_OPTIONS: [(&str, &str); 9] = [
    ("none", "none（不思考）"),
    ("xlow", "xlow（极低）"),
    ("low", "low（低，默认）"),
    ("medium", "medium（中）"),
    ("high", "high（高）"),
    ("xhigh", "xhigh（很高）"),
    ("2xhigh", "2xhigh（超高）"),
    ("3xhigh", "3xhigh（极高）"),
    ("max", "max（最大）"),
];
/// 默认速度 3 档下拉选项。
pub(crate) const SPEED_OPTIONS: [(&str, &str); 3] = [
    ("deliberate", "deliberate（深思熟虑）"),
    ("balanced", "balanced（均衡，默认）"),
    ("fast", "fast（快速）"),
];
/// 只读能力说明（标题、说明）。
pub(crate) const CAPABILITY_ROWS: [[&str; 2]; 4] = [
    [
        "无语音合成（TTS）",
        "Skydive 协议没有服务端语音承载，模型语音输出无处发送",
    ],
    [
        "不执行工具调用",
        "客户端不执行 tool.call，只执行 computer.commands 命令",
    ],
    [
        "Guardian 顺序强校验",
        "客户端强校验 started→finished 顺序；Guardian 失败按 unavailable 处理",
    ],
    [
        "「Codexs 自己处理」模式接口",
        "只支持标准 OpenAI 兼容接口（/v1/chat/completions、/v1/audio/transcriptions）",
    ],
];

/// 运行模式分段控件选项（值、短标签；完整标签见 [`MODE_OPTIONS`]）。
pub(crate) const MODE_SEGMENTS: [(&str, &str); 2] = [
    (MODE_PROXY, "转发给外部服务"),
    (MODE_NATIVE, "Codexs 自己处理"),
];
/// 音频处理方式分段控件选项。
pub(crate) const AUDIO_SEGMENTS: [(&str, &str); 3] = [
    (AUDIO_ASR, "先 ASR"),
    (AUDIO_NATIVE, "直接送模型"),
    (AUDIO_NONE, "忽略音频"),
];
/// Guardian 模式分段控件选项。
pub(crate) const GUARDIAN_SEGMENTS: [(&str, &str); 3] = [
    (GUARDIAN_MAIN, "复用主控"),
    (GUARDIAN_SEPARATE, "独立模型"),
    (GUARDIAN_OFF, "关闭"),
];

/// hero 状态胶囊文案（四态 + 加载中 / 读取失败）。
pub(crate) const STATUS_LOADING: &str = "正在加载…";
pub(crate) const STATUS_LOADED: &str = "已加载 · 与配置一致";
pub(crate) const STATUS_DIRTY: &str = "有未保存改动";
pub(crate) const STATUS_SAVING: &str = "保存中…";
pub(crate) const STATUS_LOAD_FAILED: &str = "读取失败";

/// 校验问题胶囊文案（N 项问题）。
pub(crate) fn status_problems(count: usize) -> String {
    format!("校验 {count} 项问题")
}

/// hero 状态胶囊状态：加载中 / 已加载 / 有未保存改动 / 校验 N 项问题 / 保存中 / 读取失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageStatus {
    Loading,
    Loaded,
    Dirty,
    Problems(usize),
    Saving,
    LoadFailed,
}

impl PageStatus {
    /// 状态胶囊文案。
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Loading => STATUS_LOADING.to_string(),
            Self::Loaded => STATUS_LOADED.to_string(),
            Self::Dirty => STATUS_DIRTY.to_string(),
            Self::Problems(n) => status_problems(*n),
            Self::Saving => STATUS_SAVING.to_string(),
            Self::LoadFailed => STATUS_LOAD_FAILED.to_string(),
        }
    }

    /// 状态胶囊色映射：landed / sky / hold / cutaway。
    pub(crate) fn kind(&self) -> ff_ui::PillKind {
        match self {
            Self::Loading | Self::Saving => ff_ui::PillKind::Sky,
            Self::Loaded => ff_ui::PillKind::Landed,
            Self::Dirty => ff_ui::PillKind::Hold,
            Self::Problems(_) | Self::LoadFailed => ff_ui::PillKind::Cutaway,
        }
    }
}

/// 按优先级决定 hero 状态：保存中 > 读取失败 > 加载中 > 校验问题 > 未保存改动 > 已加载。
pub(crate) fn page_status(
    loaded: bool,
    load_failed: bool,
    saving: bool,
    problems: usize,
    dirty: bool,
) -> PageStatus {
    if saving {
        PageStatus::Saving
    } else if load_failed {
        PageStatus::LoadFailed
    } else if !loaded {
        PageStatus::Loading
    } else if problems > 0 {
        PageStatus::Problems(problems)
    } else if dirty {
        PageStatus::Dirty
    } else {
        PageStatus::Loaded
    }
}

/// Skydive 功能页的加载与保存状态。
#[derive(Default)]
pub(crate) struct SkydiveState {
    /// 加载是否已结束（成功或失败）；`true` 时页面不再显示「正在加载…」。
    pub loaded: bool,
    /// 后台读取是否在途（避免每帧重复派发）。
    pub loading: bool,
    pub form: Option<SkydiveConfig>,
    pub load_error: Option<String>,
    pub dirty: bool,
    pub pending: bool,
    /// 数字输入框的原始文本（解析失败时按 0 处理并显示校验提示）。
    pub frame_interval_text: String,
    pub max_frames_text: String,
    pub planner_interval_text: String,
}

impl SkydiveState {
    pub(crate) fn start_loading(&mut self) {
        self.loading = true;
        self.loaded = false;
        self.form = None;
        self.load_error = None;
        self.dirty = false;
    }

    pub(crate) fn set_loaded(&mut self, form: SkydiveConfig) {
        self.frame_interval_text = form.frame_interval_ms.to_string();
        self.max_frames_text = form.max_frames.to_string();
        self.planner_interval_text = form.planner.interval_seconds.to_string();
        self.form = Some(form);
        self.load_error = None;
        self.loaded = true;
        self.loading = false;
        self.dirty = false;
    }

    pub(crate) fn set_error(&mut self, error: String) {
        self.form = None;
        self.load_error = Some(error);
        self.loaded = true;
        self.loading = false;
        self.dirty = false;
    }
}

/// 读取服务配置文件里的 `skydive` 块；文件缺失或为空返回默认配置。
pub(crate) fn load_skydive(path: &Path) -> Result<SkydiveConfig, String> {
    let text = actions::read_optional_text(path)?;
    if text.trim().is_empty() {
        return Ok(SkydiveConfig::default());
    }
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    if !value.is_object() {
        return Err("服务配置根节点必须是 JSON 对象".into());
    }
    Ok(SkydiveConfig::from_services(&value))
}

/// 把表单合并进原 JSON 文本：只更新 `skydive` 块的已知键，保留其它块、`_readme` 与块内未知键。
pub(crate) fn apply_skydive_form(doc_text: &str, form: &SkydiveConfig) -> Result<String, String> {
    let mut root: Value = if doc_text.trim().is_empty() {
        Value::Object(serde_json::Map::new())
    } else {
        serde_json::from_str(doc_text).map_err(|e| format!("服务配置 JSON 解析失败：{e}"))?
    };
    let Some(map) = root.as_object_mut() else {
        return Err("服务配置根节点必须是 JSON 对象".into());
    };
    let entry = map
        .entry("skydive".to_string())
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(serde_json::Map::new());
    }
    let Some(block) = entry.as_object_mut() else {
        return Err("skydive 块不是 JSON 对象".into());
    };
    form.trimmed().apply_to_map(block);
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| format!("序列化失败：{e}"))?;
    text.push('\n');
    Ok(text)
}

/// 读取原文件、应用表单并经 `write_with_backup` 写盘；返回（备份路径，规范化后的配置）。
pub(crate) fn save_skydive_config(
    path: &Path,
    form: &SkydiveConfig,
) -> Result<(Option<PathBuf>, SkydiveConfig), String> {
    let text = actions::read_optional_text(path)?;
    let output = apply_skydive_form(&text, form)?;
    let backup = write_with_backup(path, &output).map_err(|e| e.to_string())?;
    Ok((backup, form.trimmed()))
}

/// 配置校验提示行（直接取 `SkydiveConfig::problems()`；空 = 通过）。
pub(crate) fn problem_lines(form: &SkydiveConfig) -> Vec<String> {
    form.problems()
}

/// 当前是否要求填 ASR（仅原生模式且音频处理方式为 asr 时）。
pub(crate) fn asr_required(form: &SkydiveConfig) -> bool {
    let cfg = form.trimmed();
    cfg.is_native() && cfg.audio == AUDIO_ASR
}

/// Guardian 是否使用独立模型。
pub(crate) fn guardian_uses_separate(form: &SkydiveConfig) -> bool {
    form.trimmed().guardian.mode == GUARDIAN_SEPARATE
}

/// Guardian 是否已关闭（不调模型直接放行）。
pub(crate) fn guardian_is_off(form: &SkydiveConfig) -> bool {
    form.trimmed().guardian.mode == GUARDIAN_OFF
}

/// 下拉选项当前值对应的白话标签；未知值原样显示。
pub(crate) fn option_label(options: &[(&str, &str)], value: &str) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    options
        .iter()
        .find(|(val, _)| *val == normalized.as_str())
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| value.trim().to_string())
}

/// 后台任务在途时的备注。
fn running_note(busy: &Option<String>) -> Option<String> {
    busy.as_ref()
        .map(|b| format!("正在执行：{b}…，完成后可操作"))
}

/// 给悬停说明追加「正在执行…」备注。
fn with_note(note: &Option<String>, text: String) -> String {
    match note {
        Some(n) => format!("{text}（{n}）"),
        None => text,
    }
}

/// 分段控件行（2–3 段胶囊分段）。
#[allow(clippy::too_many_arguments)]
fn segmented_row(
    ui: &mut Ui,
    t: &theme::Theme,
    label: &str,
    desc: &str,
    hint: &str,
    tip: &str,
    options: &[(&'static str, &'static str)],
    value: &mut String,
) {
    theme::row_tip(ui, t, label, desc, Some(hint), tip, 330.0, |ui| {
        ff_ui::segmented(ui, t, hint, options, value);
    });
}

/// 下沉下拉行（思考强度 / 速度保留）。
#[allow(clippy::too_many_arguments)]
fn combo_row(
    ui: &mut Ui,
    t: &theme::Theme,
    label: &str,
    desc: &str,
    hint: &str,
    tip: &str,
    salt: &str,
    value: &mut String,
    options: &[(&'static str, &'static str)],
) {
    theme::row_tip(ui, t, label, desc, Some(hint), tip, 330.0, |ui| {
        let r = ff_ui::combo_str(ui, t, salt, value, options);
        theme::tip(r, t, tip);
    });
}

impl App {
    pub(crate) fn show_skydive(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let sd = &self.skydive;
        let saving = sd.pending || self.busy.as_deref() == Some(SAVE_BUSY);
        let problems = sd.form.as_ref().map_or(0, |f| f.problems().len());
        let failed = sd.load_error.is_some();
        let status = page_status(sd.loaded, failed, saving, problems, sd.dirty);
        self.skydive_hero(ui, &t, status);
        if !self.skydive.loaded {
            ui.add_space(12.0);
            let desc = "正在读取服务配置里的 Skydive 设置，稍等片刻";
            ff_ui::callout(ui, &t, CalloutKind::Info, desc);
            return;
        }
        if let Some(err) = self.skydive.load_error.clone() {
            ui.add_space(12.0);
            let desc = format!("无法读取 Skydive 配置：{err}");
            let tip = format!("读取服务配置失败：{err}；请检查服务配置文件是否为合法 JSON");
            let r = ff_ui::callout(ui, &t, CalloutKind::Error, &desc);
            theme::tip(r, &t, &tip);
            ui.add_space(8.0);
            let ctx = ui.ctx().clone();
            let retry = theme::secondary_button(ui, "重新读取", &t);
            if theme::tip(retry, &t, "重新读取服务配置里的 Skydive 设置").clicked() {
                self.spawn_skydive_load(&ctx);
            }
            return;
        }
        let Some(form) = self.skydive.form.clone() else {
            return;
        };
        self.show_skydive_form(ui, &t, form);
    }

    /// hero 带：标题、副标题、状态胶囊与「保存 Skydive 配置」主按钮。
    fn skydive_hero(&mut self, ui: &mut Ui, t: &theme::Theme, status: PageStatus) {
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some() || self.skydive.pending;
        let ready = self.skydive.loaded && self.skydive.form.is_some();
        let note = running_note(&self.busy);
        let wb = |s: String| with_note(&note, s);
        let path = actions::display_path(&self.cfg.data.services);
        let tip = if !self.skydive.loaded {
            "正在读取 Skydive 配置，稍等片刻".to_string()
        } else if self.skydive.load_error.is_some() {
            "读取 Skydive 配置失败，无法保存；请先修复服务配置文件".to_string()
        } else {
            wb(format!(
                "把 Skydive 设置写入 {path}（先自动备份原文件）；保存后自动通知本地服务重载，立即生效；{SAVE_TIP}"
            ))
        };
        let saving = self.skydive.pending || self.busy.as_deref() == Some(SAVE_BUSY);
        let text = if saving { "保存中…" } else { SAVE_BUSY };
        let resp = ff_ui::hero_band(
            ui,
            "Skydive",
            Page::Skydive.subtitle(),
            (&status.text(), status.kind()),
            Some((text, ready && !busy)),
        );
        let Some(resp) = resp else {
            return;
        };
        if theme::tip(resp, t, &tip).clicked() {
            self.save_skydive(&ctx);
        }
    }

    fn show_skydive_form(&mut self, ui: &mut Ui, t: &theme::Theme, mut form: SkydiveConfig) {
        let before = form.clone();
        let mut frame_text = self.skydive.frame_interval_text.clone();
        let mut max_text = self.skydive.max_frames_text.clone();
        let mut planner_text = self.skydive.planner_interval_text.clone();
        let (before_frame, before_max) = (frame_text.clone(), max_text.clone());
        let busy = self.busy.is_some() || self.skydive.pending;
        let dirty = self.skydive.dirty;
        let busy_note = running_note(&self.busy);
        let wb = |s: String| with_note(&busy_note, s);
        ui.add_space(12.0);
        let initial_problems = problem_lines(&form);
        if !initial_problems.is_empty() {
            let text = format!("校验有 {} 项问题，仍可保存", initial_problems.len());
            let r = ff_ui::callout(ui, t, CalloutKind::Warn, &text);
            theme::tip(
                r,
                t,
                "建议先修正校验提示里的问题；仍可保存，保存时先自动备份原文件",
            );
            ui.add_space(8.0);
        }
        if dirty {
            ui.add_space(8.0);
            let dirty_text = "未保存的改动：点右上角「保存 Skydive 配置」";
            let dirty_tip = wb(format!(
                "改动尚未写入服务配置文件，点右上角保存后写入（先自动备份）；{SAVE_TIP}"
            ));
            let r = ff_ui::callout(ui, t, CalloutKind::Warn, dirty_text);
            theme::tip(r, t, &dirty_tip);
        }
        ui.add_enabled_ui(!busy, |ui| {
            planner::planner_card(ui, t, &wb, &mut form.planner, &mut planner_text);
            let mode_card_tip = wb(format!("{INFO_BAR}；{SAVE_TIP}"));
            ff_ui::card_tip(
                ui,
                t,
                theme::Icon::Sliders,
                "运行模式",
                &mode_card_tip,
                None,
                |ui| {
                    let cur = option_label(&MODE_OPTIONS, &form.mode);
                    let tip = wb(format!("运行模式（mode）：{MODE_DESC}；当前：{cur}；保存时先自动备份原文件；{SAVE_TIP}"));
                    segmented_row(ui, t, "处理方", MODE_DESC, "mode", &tip, &MODE_SEGMENTS, &mut form.mode);
                },
            );
            let cfg = form.trimmed();
            let missing = usize::from(cfg.is_native() && cfg.base_url.is_empty())
                + usize::from(cfg.is_native() && cfg.model.is_empty());
            let main_badge = match (cfg.is_native(), missing > 0) {
                (false, _) => "转发模式".to_string(),
                (true, true) => format!("待填 {missing} 项"),
                (true, false) => "已配置".to_string(),
            };
            let main_badge_color = if missing > 0 { sky::HOLD } else { sky::LANDED };
            let main_card_tip = wb(format!("主控模型：{MAIN_MODEL_DESC}；{SAVE_TIP}"));
            ff_ui::card_tip(
                ui,
                t,
                theme::Icon::Plug,
                "主控模型",
                &main_card_tip,
                Some((&main_badge, main_badge_color)),
                |ui| {
                    ff_ui::endpoint_fields(
                        ui,
                        t,
                        &wb,
                        "主控模型",
                        "",
                        &mut form.base_url,
                        &mut form.api_key,
                        &mut form.model,
                        MODEL_DESC,
                        ff_ui::main_model_ph(),
                    );
                    let tip = wb(format!(
                        "支持图像输入（vision）：{VISION_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
                    ));
                    theme::row_tip(
                        ui,
                        t,
                        "支持图像输入",
                        VISION_DESC,
                        Some("vision"),
                        &tip,
                        330.0,
                        |ui| {
                            let r =
                                ff_ui::toggle_switch(ui, &mut form.vision, t, "skydive-vision");
                            theme::tip(r, t, &tip);
                        },
                    );
                    let cur = option_label(&AUDIO_OPTIONS, &form.audio);
                    let tip = wb(format!("音频处理方式（audio）：{AUDIO_DESC}；当前：{cur}；保存时先自动备份原文件；{SAVE_TIP}"));
                    segmented_row(ui, t, "音频处理方式", AUDIO_DESC, "audio", &tip, &AUDIO_SEGMENTS, &mut form.audio);
                    ff_ui::numeric_fields(ui, t, &wb, &mut frame_text, &mut max_text);
                },
            );
            let required = asr_required(&form);
            let asr_desc = format!("{ASR_SECTION_DESC}{}", if required { "（当前必填）" } else { "" });
            let asr_badge = if required { "必填" } else { "可选" };
            let asr_badge_color = if required { sky::HOLD } else { sky::CANOPY };
            let asr_desc_tip = wb(format!("语音识别（ASR）：{asr_desc}；{SAVE_TIP}"));
            ff_ui::card_tip(
                ui,
                t,
                theme::Icon::Search,
                "语音识别（ASR，可选）",
                &asr_desc_tip,
                Some((asr_badge, asr_badge_color)),
                |ui| {
                    ff_ui::endpoint_fields_generic(
                        ui,
                        t,
                        &wb,
                        "语音识别（ASR）",
                        "asr.",
                        &mut form.asr.base_url,
                        &mut form.asr.api_key,
                        &mut form.asr.model,
                        ASR_MODEL_DESC,
                        "whisper-1",
                    );
                },
            );
            let guardian_badge =
                ff_ui::segment_label(&GUARDIAN_SEGMENTS, &form.guardian.mode).to_string();
            let separate = guardian_uses_separate(&form);
            let off = guardian_is_off(&form);
            let guardian_card_tip = wb(format!(
                "安全审查 Guardian：{GUARDIAN_SECTION_DESC}；{GUARDIAN_ORDER_NOTE}；{SAVE_TIP}"
            ));
            ff_ui::card_tip(
                ui,
                t,
                theme::Icon::Shield,
                "安全审查 Guardian",
                &guardian_card_tip,
                Some((&guardian_badge, sky::CANOPY)),
                |ui| {
                    let cur = option_label(&GUARDIAN_OPTIONS, &form.guardian.mode);
                    let tip = wb(format!("Guardian 模式（guardian.mode）：{GUARDIAN_MODE_DESC}；当前：{cur}；保存时先自动备份原文件；{SAVE_TIP}"));
                    segmented_row(ui, t, "Guardian 模式", GUARDIAN_MODE_DESC, "guardian.mode", &tip, &GUARDIAN_SEGMENTS, &mut form.guardian.mode);
                    if separate {
                        ff_ui::endpoint_fields_generic(
                            ui,
                            t,
                            &wb,
                            "安全审查 Guardian",
                            "guardian.",
                            &mut form.guardian.base_url,
                            &mut form.guardian.api_key,
                            &mut form.guardian.model,
                            MODEL_DESC,
                            "gpt-5-mini",
                        );
                    } else {
                        let (label, note) = match off {
                            true => ("已关闭安全审查", GUARDIAN_OFF_NOTE),
                            false => ("复用主控模型", GUARDIAN_MAIN_NOTE),
                        };
                        let tip = wb(format!("{note}；{SAVE_TIP}"));
                        let kind = if off { CalloutKind::Warn } else { CalloutKind::Info };
                        let r = ff_ui::callout(ui, t, kind, label);
                        theme::tip(r, t, &tip);
                    }
                },
            );
            let speed_badge = form.speed.trim().to_string();
            let speed_card_tip = wb(format!(
                "默认思考强度（reasoning_effort）：{REASONING_DESC}；默认速度（speed）：{SPEED_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
            ));
            ff_ui::card_tip(
                ui,
                t,
                theme::Icon::Gear,
                "默认思考强度与速度",
                &speed_card_tip,
                Some((&speed_badge, sky::CANOPY)),
                |ui| {
                    let tip = wb(format!(
                        "默认思考强度（reasoning_effort）：{REASONING_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
                    ));
                    combo_row(ui, t, "默认思考强度", REASONING_DESC, "reasoning_effort", &tip, "skydive-reasoning", &mut form.reasoning_effort, &REASONING_OPTIONS);
                    let tip = wb(format!(
                        "默认速度（speed）：{SPEED_DESC}；保存时先自动备份原文件；{SAVE_TIP}"
                    ));
                    combo_row(ui, t, "默认速度", SPEED_DESC, "speed", &tip, "skydive-speed", &mut form.speed, &SPEED_OPTIONS);
                },
            );
        });

        form.frame_interval_ms = frame_text.trim().parse::<u64>().unwrap_or(0);
        form.max_frames = max_text.trim().parse::<usize>().unwrap_or(0);
        let problems = problem_lines(&form);
        if !problems.is_empty() {
            ff_ui::card(
                ui,
                t,
                theme::Icon::List,
                "校验提示",
                Some((&format!("{} 项", problems.len()), sky::CUTAWAY)),
                |ui| {
                    for line in &problems {
                        let tip = wb(format!("{line}；{SAVE_TIP}"));
                        theme::row_tip(ui, t, "配置问题", line, None, &tip, 0.0, |_| ());
                    }
                },
            );
        }
        let capability_tip =
            wb("Skydive 协议能力边界（只读）；展开查看 4 条说明，悬停每条可看详情".to_string());
        ff_ui::card_tip(
            ui,
            t,
            theme::Icon::List,
            "能力说明（只读）",
            &capability_tip,
            None,
            |ui| {
                theme::collapsing(ui, t, "skydive-capability", "展开 4 条说明", |ui| {
                    for row in CAPABILITY_ROWS {
                        let [label, desc] = row;
                        let tip = wb(format!("{label}：{desc}"));
                        theme::row_tip(ui, t, label, desc, None, &tip, 0.0, |_| ());
                    }
                });
            },
        );

        let changed = form != before || frame_text != before_frame || max_text != before_max;
        if changed {
            self.skydive.form = Some(form);
            self.skydive.dirty = true;
        }
        self.skydive.frame_interval_text = frame_text;
        self.skydive.max_frames_text = max_text;
        self.skydive.planner_interval_text = planner_text;
    }

    pub(crate) fn spawn_skydive_load(&mut self, ctx: &egui::Context) {
        if self.skydive.loading || self.skydive.pending {
            return;
        }
        self.skydive.start_loading();
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let result = load_skydive(&cfg.data.services);
            TaskMessage::silent(move |app: &mut App| match result {
                Ok(form) => app.skydive.set_loaded(form),
                Err(e) => app.skydive.set_error(e),
            })
        });
    }

    pub(crate) fn skydive_tick(&mut self, ctx: &egui::Context) {
        if self.page == Page::Skydive
            && !self.skydive.loaded
            && !self.skydive.loading
            && !self.skydive.pending
        {
            self.spawn_skydive_load(ctx);
        }
    }

    fn save_skydive(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() || self.skydive.pending {
            return;
        }
        let Some(form) = self.skydive.form.clone() else {
            return;
        };
        let form = form.trimmed();
        let problems = form.problems();
        let cfg = self.cfg.clone();
        self.skydive.pending = true;
        self.busy = Some(SAVE_BUSY.to_string());
        self.spawn_task(ctx, move || {
            match save_skydive_config(&cfg.data.services, &form) {
                Ok((backup, saved)) => {
                    let base = format!(
                        "已保存 Skydive 配置（备份：{}）",
                        backup_text(backup.as_ref())
                    );
                    let base = if problems.is_empty() {
                        base
                    } else {
                        format!("{base}；注意：{}", problems.join("；"))
                    };
                    let (message, reload_error) = crate::reload_notice::with_reload_notice(
                        base,
                        actions::notify_server_reload(&cfg),
                    );
                    let is_error = reload_error || !problems.is_empty();
                    TaskMessage {
                        message,
                        is_error,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            app.skydive.pending = false;
                            app.skydive.set_loaded(saved);
                        })),
                    }
                }
                Err(e) => TaskMessage {
                    message: format!("保存 Skydive 配置失败：{e}"),
                    is_error: true,
                    clears_busy: true,
                    apply: Some(Box::new(|app: &mut App| {
                        app.skydive.pending = false;
                    })),
                },
            }
        });
    }

    /// 自检截图前的就绪判定：初始后台加载与当前页数据都到位后再拍，避免截到「正在加载…」。
    /// （为守住 app.rs ≤800 行从 app.rs 移入本模块。）
    pub(crate) fn smoke_ready(&self) -> bool {
        let loaded = self.snapshot.is_some()
            && self.logs.is_some()
            && self.doctor_checks.is_some()
            && !self.doctor_stale
            && !self.unmodeled_inflight;
        let unmodeled_ok =
            self.page != Page::Diagnostics || self.unmodeled.is_some() || self.health.is_none();
        let page_ok = (self.page != Page::Lab || self.lab.loaded())
            && (self.page != Page::Skydive || self.skydive.loaded)
            && (self.page != Page::Personalization || self.enhance.loaded())
            && (self.page != Page::Continuity || self.enhance.continuity_loaded());
        loaded && unmodeled_ok && page_ok
    }
}

#[cfg(test)]
#[path = "pages_skydive_tests.rs"]
mod tests;
