//! 官方功能开关页的具名配置开关（`dynamic_configs` / `layer_configs`）、服务端静态响应开关与「模型与接口」预测三开关写动作。
//!
//! 顶层模块（`main.rs` 的 `mod feature_switches;`），`pages_features.rs` 与 `pages_services.rs` 共用。
//! 数据源：`docs/specs/feature-switch-inventory.md` §3.1、§3.2（6 个具名配置的顶层布尔参数）
//! 与 §4.1（服务端静态响应开关）。写快照与响应文件一律经 `codexs_ctl::files::write_with_backup`。

use std::path::PathBuf;
use std::sync::Arc;

use codexs_core::config::CodexsConfig;
use codexs_core::statsig::ConfigContainer::{Dynamic, Layer};
use codexs_core::statsig::{ConfigContainer, StatsigSnapshot};
use serde_json::Value;

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::pages::backup_text;

/// 快照里一个具名配置的顶层布尔参数开关。
pub(crate) struct ConfigSwitch {
    pub container: ConfigContainer,
    pub config_key: &'static str,
    pub param: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
}

const fn cs(
    container: ConfigContainer,
    config_key: &'static str,
    param: &'static str,
    label: &'static str,
    desc: &'static str,
) -> ConfigSwitch {
    ConfigSwitch {
        container,
        config_key,
        param,
        label,
        desc,
    }
}

const REALTIME_PROMPT: &str = "codex-app-realtime-conversation-prompt";
const INSTRUCTION_OVERRIDES: &str = "codex_apps_instruction_overrides";
const SPACES: &str = "spaces";
const FEATURE_OVERRIDES: &str = "codex_feature_overrides_exp_layer";
const SKYDIVE_PROMO: &str = "skydive_holiday_promo";
const CLIENT_SESSIONS: &str = "chatgpt_client_sessions";

/// 盘点 §3.1/§3.2 里 6 个含顶层布尔参数的具名配置，共 35 个布尔参数
/// （realtime 7、instruction_overrides 2、spaces 21、feature_overrides 2、skydive 2、client_sessions 1）。
/// 表格按行排布便于核对；`#[rustfmt::skip]` 防止每项被拆成 7 行而超出单文件 800 行上限。
#[rustfmt::skip]
pub(crate) const CONFIG_SWITCHES: &[ConfigSwitch] = &[
    // codex-app-realtime-conversation-prompt（dynamic_configs，7 个）
    cs(Dynamic, REALTIME_PROMPT, "aeon_voice_enabled", "Aeon 语音", "启用 Aeon 实时语音对话模式"),
    cs(Dynamic, REALTIME_PROMPT, "appshots_enabled", "实时语音截图", "实时语音对话时允许附带屏幕截图"),
    cs(Dynamic, REALTIME_PROMPT, "end_realtime_voice_call_enabled", "结束实时语音通话", "允许在实时语音对话里主动结束通话"),
    cs(Dynamic, REALTIME_PROMPT, "existing_thread_voice_enabled", "已有会话语音", "在已有会话里也能开启实时语音对话"),
    cs(Dynamic, REALTIME_PROMPT, "memory_enabled", "实时语音记忆", "实时语音对话中启用记忆（记住之前聊过的内容）"),
    cs(Dynamic, REALTIME_PROMPT, "realtime_continuity_enabled", "实时语音续聊", "实时语音通话中断后可以接着聊"),
    cs(Dynamic, REALTIME_PROMPT, "realtime_memory_summary_enabled", "实时语音记忆摘要", "实时语音对话中生成记忆摘要"),
    // codex_apps_instruction_overrides（layer_configs，2 个）
    cs(Layer, INSTRUCTION_OVERRIDES, "worktree_git_attach_enabled", "工作树自动关联 Git", "在工作树里自动关联 Git 仓库信息"),
    cs(Layer, INSTRUCTION_OVERRIDES, "worktree_instructions_included", "工作树附带指令", "把工作树相关的指令一并发给模型"),
    // spaces（layer_configs，21 个）
    cs(Layer, SPACES, "creation_enabled", "创建 Spaces", "允许创建新的 Space（空间 / 页面）"),
    cs(Layer, SPACES, "enabled", "Spaces 总开关", "启用 Spaces 页面功能"),
    cs(Layer, SPACES, "inline_page_previews_enabled", "页面内嵌预览", "在列表里直接预览页面内容"),
    cs(Layer, SPACES, "invitation_links_enabled", "邀请链接", "允许生成邀请链接邀请别人加入"),
    cs(Layer, SPACES, "ios_canvas_viewer_enabled", "iOS 画布查看", "iOS 端可查看画布内容"),
    cs(Layer, SPACES, "ios_native_dashboard_data_enabled", "iOS 原生仪表盘数据", "iOS 端使用原生仪表盘数据"),
    cs(Layer, SPACES, "ios_notifications_enabled", "iOS 通知", "iOS 端接收 Spaces 通知"),
    cs(Layer, SPACES, "ios_page_editor_download_enabled", "iOS 下载页面编辑器", "iOS 端允许下载页面编辑器"),
    cs(Layer, SPACES, "ios_page_webview_prewarm_enabled", "iOS 预加载网页", "iOS 端提前预热页面网页视图"),
    cs(Layer, SPACES, "ios_page_webview_reuse_enabled", "iOS 复用网页视图", "iOS 端复用已打开的网页视图"),
    cs(Layer, SPACES, "library_rename_enabled", "资料库重命名", "允许给资料库里的项目改名"),
    cs(Layer, SPACES, "mobile_pages_read_only", "移动端页面只读", "手机端只能查看页面，不能编辑"),
    cs(Layer, SPACES, "page_links_enabled", "页面链接", "允许在页面之间互相链接"),
    cs(Layer, SPACES, "pages_appear_in_all", "页面显示在“全部”", "页面出现在“全部”列表里"),
    cs(Layer, SPACES, "pages_appear_in_search", "页面可被搜索", "页面出现在搜索结果里"),
    cs(Layer, SPACES, "pages_appear_in_shared_with_me", "页面显示在“共享给我”", "别人共享的页面出现在“共享给我”里"),
    cs(Layer, SPACES, "pages_appear_in_suggested", "页面显示在推荐", "页面出现在推荐列表里"),
    cs(Layer, SPACES, "projects_rename_enabled", "项目重命名", "允许给项目改名"),
    cs(Layer, SPACES, "sender_sharing_enabled", "发送方共享", "允许发送方共享内容"),
    cs(Layer, SPACES, "tool_use_retrieval_search", "工具检索搜索", "启用工具调用里的检索搜索"),
    cs(Layer, SPACES, "webview_enabled", "网页视图", "在 Spaces 里使用网页视图"),
    // codex_feature_overrides_exp_layer（layer_configs，2 个）
    cs(Layer, FEATURE_OVERRIDES, "codex_dream_memory", "Dream 记忆", "启用 Codex Dream 记忆实验功能"),
    cs(Layer, FEATURE_OVERRIDES, "memories", "记忆", "启用记忆功能（跨会话记住关于你的信息）"),
    // skydive_holiday_promo（layer_configs，2 个）
    cs(Layer, SKYDIVE_PROMO, "enabled", "Skydive 节日活动", "显示 Skydive 节日活动入口"),
    cs(Layer, SKYDIVE_PROMO, "experiment_enabled", "Skydive 节日活动实验", "以实验方式开启 Skydive 节日活动"),
    // chatgpt_client_sessions（layer_configs，1 个）
    cs(Layer, CLIENT_SESSIONS, "enabled", "ChatGPT 客户端会话", "启用 ChatGPT 客户端会话功能"),
];

/// 服务端静态响应文件里的一个布尔开关；`files` 相对 `cfg.routes.responses_dir`。
pub(crate) struct ServerSwitch {
    pub files: &'static [&'static str],
    pub field: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
}

const fn ss(
    files: &'static [&'static str],
    field: &'static str,
    label: &'static str,
    desc: &'static str,
) -> ServerSwitch {
    ServerSwitch {
        files,
        field,
        label,
        desc,
    }
}

const CREDENTIAL_FILES: &[&str] = &[
    "flora_browser_credential_availability.json",
    "flora_browser_credential_candidates.json",
];

/// 盘点 §4.1 的 10 条服务端静态开关（含用户点名的输入框预测）。
#[rustfmt::skip]
pub(crate) const SERVER_SWITCHES: &[ServerSwitch] = &[
    ss(&["wham_predictions_config.json"], "is_enabled", "输入框预测", "打开后 Codex 会在输入框预测下一条消息；还需在「模型与接口」页配好「输入框预测」接口，并打开桌面端「输入框预测」开关"),
    ss(&["subscriptions_auto_top_up_settings.json"], "is_enabled", "自动充值设置", "允许 Codex 使用自动充值设置（额度低于阈值时自动充值）"),
    ss(&["subscriptions_auto_top_up_wildcard.json"], "is_enabled", "自动充值通配设置", "自动充值接口的兜底 / 通配响应开关，与自动充值设置保持一致"),
    ss(&["trusted_contact_enabled.json"], "enabled", "信任联系人", "打开后可在账号安全里设置信任联系人，用于账号找回"),
    ss(&["wham_rate_limit_reset_credits.json"], "history_enabled", "重置额度历史", "显示重置额度的历史记录入口"),
    ss(&["flora_browser_config.json"], "email_otp_enabled", "浏览器邮箱验证码", "Flora 浏览器自动填充时可用邮箱验证码认证"),
    ss(&["flora_browser_config.json"], "webauthn_enabled", "浏览器 WebAuthn", "Flora 浏览器自动填充时可用 WebAuthn（指纹 / 安全密钥）认证"),
    ss(&["flora_browser_config.json"], "disable_auto_review", "关闭自动审查", "打开后 Flora 浏览器操作不再自动审查，直接放行"),
    ss(CREDENTIAL_FILES, "save_enabled", "浏览器凭据保存", "允许 Flora 浏览器保存登录凭据（同时写入可用性与候选两个响应文件）"),
    ss(CREDENTIAL_FILES, "reuse_enabled", "浏览器凭据复用", "允许 Flora 浏览器复用已保存的登录凭据（同时写入可用性与候选两个响应文件）"),
];

/// 读具名配置 `value.<param>` 的当前布尔值。
pub(crate) fn config_switch_value(
    snapshot: &StatsigSnapshot,
    sw: &ConfigSwitch,
) -> Result<bool, String> {
    snapshot
        .config_bool(sw.container, sw.config_key, sw.param)
        .map_err(|e| e.to_string())
}

/// 改具名配置的布尔参数：先从磁盘重读最新快照（不拿界面内存旧快照整份写回），只改目标参数，
/// 经 `write_with_backup` 备份并原子保存；返回新快照与备份路径。
pub(crate) fn set_config_switch(
    cfg: &CodexsConfig,
    sw: &ConfigSwitch,
    value: bool,
) -> Result<(StatsigSnapshot, Option<PathBuf>), String> {
    let mut next = crate::actions::load_snapshot(cfg)?;
    next.set_config_bool(sw.container, sw.config_key, sw.param, value)
        .map_err(|e| e.to_string())?;
    let text =
        serde_json::to_string(next.raw()).map_err(|e| format!("序列化功能开关快照失败：{e}"))?;
    let backup = codexs_ctl::files::write_with_backup(&cfg.data.statsig_snapshot, &text)
        .map_err(|e| e.to_string())?;
    Ok((next, backup))
}

/// 读服务端开关当前值（读 `files[0]`）；缺文件、缺字段或字段非布尔都报错并带文件名与字段。
pub(crate) fn read_server_switch(cfg: &CodexsConfig, sw: &ServerSwitch) -> Result<bool, String> {
    let file = sw
        .files
        .first()
        .ok_or_else(|| format!("服务端开关「{}」没有配置响应文件", sw.label))?;
    let path = cfg.routes.responses_dir.join(file);
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("读取响应文件 {file} 失败：{e}"))?;
    let doc: Value =
        serde_json::from_str(&text).map_err(|e| format!("解析响应文件 {file} 失败：{e}"))?;
    let slot = doc
        .as_object()
        .and_then(|map| map.get(sw.field))
        .ok_or_else(|| format!("响应文件 {file} 缺少字段 {}（{}）", sw.field, sw.label))?;
    slot.as_bool().ok_or_else(|| {
        format!(
            "响应文件 {file} 的字段 {} 不是布尔值（{}）",
            sw.field, sw.label
        )
    })
}

/// 改服务端开关：先校验全部响应文件，再逐个改字段、格式化输出并 `write_with_backup`，返回备份路径。
pub(crate) fn set_server_switch(
    cfg: &CodexsConfig,
    sw: &ServerSwitch,
    value: bool,
) -> Result<Vec<PathBuf>, String> {
    if sw.files.is_empty() {
        return Err(format!("服务端开关「{}」没有配置响应文件", sw.label));
    }
    // 先全部读入并校验，确认每个文件都能改再写，避免只改一半。
    let mut prepared: Vec<(PathBuf, &'static str, Value)> = Vec::with_capacity(sw.files.len());
    for file in sw.files {
        let path = cfg.routes.responses_dir.join(file);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("读取响应文件 {file} 失败：{e}"))?;
        let mut doc: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析响应文件 {file} 失败：{e}"))?;
        let slot = doc
            .as_object_mut()
            .ok_or_else(|| format!("响应文件 {file} 的顶层不是 JSON 对象"))?
            .get_mut(sw.field)
            .ok_or_else(|| format!("响应文件 {file} 缺少字段 {}（{}）", sw.field, sw.label))?;
        if !slot.is_boolean() {
            return Err(format!(
                "响应文件 {file} 的字段 {} 不是布尔值（{}）",
                sw.field, sw.label
            ));
        }
        *slot = Value::Bool(value);
        prepared.push((path, *file, doc));
    }
    let mut backups = Vec::with_capacity(prepared.len());
    for (path, file, doc) in prepared {
        let mut text = serde_json::to_string_pretty(&doc)
            .map_err(|e| format!("序列化响应文件 {file} 失败：{e}"))?;
        text.push('\n');
        if let Some(bak) = codexs_ctl::files::write_with_backup(&path, &text)
            .map_err(|e| format!("写入响应文件 {file} 失败：{e}"))?
        {
            backups.push(bak);
        }
    }
    Ok(backups)
}

/// 服务端功能开关分组说明（保存后自动通知本地服务重载）。
pub(crate) const SERVER_NOTE: &str =
    "改动写入 config/responses 下的响应文件（先自动备份）；保存后自动通知本地服务重载，立即生效";
/// 服务端功能开关悬停说明。
pub(crate) const SERVER_TIP: &str =
    "切换后会写入对应响应文件（先自动备份）；保存后自动通知本地服务重载，立即生效";

/// 服务端功能开关的稳定键：用于 `pending_switch` 去重与开关控件 salt。
pub(crate) fn server_switch_key(sw: &ServerSwitch) -> String {
    format!(
        "server:{}:{}",
        sw.files.first().copied().unwrap_or(""),
        sw.field
    )
}

/// 搜索过滤：命中中文名、说明、响应文件名或字段名。
pub(crate) fn server_switch_matches(sw: &ServerSwitch, query: &str) -> bool {
    query.is_empty()
        || sw.label.to_lowercase().contains(query)
        || sw.desc.to_lowercase().contains(query)
        || sw.field.to_ascii_lowercase().contains(query)
        || sw
            .files
            .iter()
            .any(|file| file.to_ascii_lowercase().contains(query))
}

/// 多个备份路径拼成一句提示；无备份时说明是新建文件。
fn backup_paths_text(backups: &[PathBuf]) -> String {
    if backups.is_empty() {
        "无（新建文件）".to_string()
    } else {
        backups
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("；")
    }
}

/// 按响应文件名找服务端开关并切换；找不到时横幅报错。
pub(crate) fn toggle_server_switch_for_file(
    app: &mut App,
    ctx: &egui::Context,
    file: &str,
    value: bool,
) {
    let Some(idx) = SERVER_SWITCHES
        .iter()
        .position(|sw| sw.files.contains(&file))
    else {
        app.set_banner(
            ctx,
            format!("切换服务端开关失败：找不到响应文件 {file} 对应的开关"),
            true,
        );
        return;
    };
    toggle_server_switch(app, ctx, idx, value);
}

/// 按目录下标切换服务端开关（`pending_switch` 去重、自动备份、通知重载与 `app.server_switches` 回写）。
pub(crate) fn toggle_server_switch(app: &mut App, ctx: &egui::Context, idx: usize, value: bool) {
    if app.pending_gate.is_some() || app.pending_switch.is_some() {
        return;
    }
    let Some(sw) = SERVER_SWITCHES.get(idx) else {
        return;
    };
    let label = sw.label.to_string();
    let key = server_switch_key(sw);
    let cfg = app.cfg.clone();
    app.pending_switch = Some(key);
    app.spawn_task(ctx, move || match set_server_switch(&cfg, sw, value) {
        Ok(backups) => {
            let backup = backup_paths_text(&backups);
            let base = format!(
                "「{label}」已{}（备份：{backup}）",
                if value { "开启" } else { "关闭" }
            );
            let (message, is_error) = crate::reload_notice::with_reload_notice(
                base,
                crate::actions::notify_server_reload(&cfg),
            );
            TaskMessage {
                message,
                is_error,
                clears_busy: false,
                apply: Some(Box::new(move |app: &mut App| {
                    if let Some(Ok(values)) = &mut app.server_switches {
                        if let Some(slot) = values.get_mut(idx) {
                            *slot = value;
                        }
                    }
                    app.pending_switch = None;
                })),
            }
        }
        Err(e) => TaskMessage {
            message: format!("切换「{label}」失败：{e}"),
            is_error: true,
            clears_busy: false,
            apply: Some(Box::new(|app: &mut App| app.pending_switch = None)),
        },
    });
}

/// 「全部打开」保存中标记（`pending_switch`）。
pub(crate) const PREDICTION_PENDING_ALL: &str = "prediction:all";
/// 桌面端「输入框预测」保存中标记（`pending_switch`）。
pub(crate) const PREDICTION_PENDING_DESKTOP: &str = "prediction:desktop";
/// 预测开关写 config.toml 期间的 `busy` 标签。
pub(crate) const PREDICTION_BUSY: &str = "保存输入框预测开关";
/// 预测三开关在缺失清单 / 失败项里的名字。
pub(crate) const PREDICTION_PART_DESKTOP: &str = "桌面端开关";
pub(crate) const PREDICTION_PART_SERVER: &str = "服务端开关";
pub(crate) const PREDICTION_PART_GATE: &str = "功能开关";

/// 「全部打开」要写入的项（true = 需要写）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[rustfmt::skip]
pub(crate) struct PredictionOpenPlan { pub gate: bool, pub server: bool, pub desktop: bool }

/// 按三处当前值算「全部打开」计划：桌面端未设置（None，默认开）与已开都不写，只有显式关才写。
#[rustfmt::skip]
pub(crate) fn prediction_open_plan(desktop: Option<bool>, server: bool, gate: bool) -> PredictionOpenPlan {
    PredictionOpenPlan { gate: !gate, server: !server, desktop: matches!(desktop, Some(false)) }
}

/// 写盘成功后回写内存表单：`Ok(current)` 时只原地更新该键，`Err` 才整体替换为写盘用的表单。
#[rustfmt::skip]
pub(crate) fn apply_prediction_form(current: &mut Result<actions::CodexForm, String>, value: bool, saved: actions::CodexForm) {
    match current {
        Ok(form) => crate::pages_services::set_desktop_switch(form, value),
        Err(_) => *current = Ok(saved),
    }
}

/// 「全部打开」结果文案：全失败不写备份/已成功说明；部分成功列已打开项、实际备份与失败项。
#[rustfmt::skip]
pub(crate) fn prediction_open_base(opened: &[&'static str], backups: &[PathBuf], failures: &[String]) -> String {
    if failures.is_empty() {
        format!("已打开「输入框预测」的三处开关（备份：{}）；重启 Codex 后生效", backup_paths_text(backups))
    } else if opened.is_empty() {
        format!("打开「输入框预测」失败：{}", failures.join("；"))
    } else {
        format!("打开「输入框预测」未完成，已打开：{}；失败项：{}（备份：{}）；重启 Codex 后生效", opened.join("、"), failures.join("；"), backup_paths_text(backups))
    }
}

/// 切换桌面端「输入框预测」：写 Codex config.toml 的 `[desktop]` 布尔键。
pub(crate) fn toggle_prediction_desktop(app: &mut App, ctx: &egui::Context, value: bool) {
    if app.pending_gate.is_some() || app.pending_switch.is_some() || app.busy.is_some() {
        return;
    }
    if let Err(e) = &app.codex_form {
        app.set_banner(ctx, format!("切换「输入框预测」失败：{e}"), true);
        return;
    }
    let base = app.baselines.codex_form.clone();
    // 只带桌面端这一个键去 diff，避免把其它页未保存的编辑顺带写盘。
    let mut form = base.clone();
    crate::pages_services::set_desktop_switch(&mut form, value);
    let cfg = app.cfg.clone();
    app.pending_switch = Some(PREDICTION_PENDING_DESKTOP.to_string());
    app.busy = Some(PREDICTION_BUSY.to_string());
    app.spawn_task(ctx, move || {
        match actions::save_codex_form(&cfg, &base, &form) {
            Ok(backup) => TaskMessage {
                message: format!(
                    "已{}「输入框预测」（桌面端设置，备份：{}）；重启 Codex 后生效",
                    if value { "开启" } else { "关闭" },
                    backup_text(backup.as_ref())
                ),
                is_error: false,
                clears_busy: true,
                apply: Some(Box::new(move |app: &mut App| {
                    apply_prediction_form(&mut app.codex_form, value, form);
                    crate::pages_services::set_desktop_switch(&mut app.baselines.codex_form, value);
                    app.pending_switch = None;
                })),
            },
            Err(e) => TaskMessage {
                message: format!("切换「输入框预测」失败：{e}"),
                is_error: true,
                clears_busy: true,
                apply: Some(Box::new(|app: &mut App| app.pending_switch = None)),
            },
        }
    });
}

/// 「全部打开」：后台按顺序只开缺的项（功能开关 → 服务端开关 → 桌面端），部分失败也回写已成功的。
pub(crate) fn enable_all_prediction_switches(app: &mut App, ctx: &egui::Context) {
    if app.pending_gate.is_some() || app.pending_switch.is_some() || app.busy.is_some() {
        return;
    }
    let cfg = app.cfg.clone();
    let snap = app.snapshot.clone();
    let form = app.codex_form.clone();
    let base_form = app.baselines.codex_form.clone();
    let server_before = app.server_switches.clone();
    app.pending_switch = Some(PREDICTION_PENDING_ALL.to_string());
    app.busy = Some(PREDICTION_BUSY.to_string());
    app.spawn_task(ctx, move || {
        let gate_on = matches!(
            &snap,
            Some(Ok(s)) if s.gate(crate::pages_features::PREDICTION_GATE_ID).is_ok_and(|g| g.value)
        );
        let server_idx = crate::pages_services::prediction_server_index();
        let server_on = matches!(
            &server_before,
            Some(Ok(values)) if server_idx.and_then(|i| values.get(i).copied()) == Some(true)
        );
        let desktop_now = base_form
            .desktop
            .iter()
            .find(|(key, _)| key == crate::pages_services::PREDICTION_DESKTOP_KEY)
            .map(|(_, value)| *value);
        let plan = prediction_open_plan(desktop_now, server_on, gate_on);
        let mut failures: Vec<String> = Vec::new();
        let mut opened: Vec<&'static str> = Vec::new();
        let mut backups: Vec<PathBuf> = Vec::new();
        let (mut snap_after, mut server_after, mut form_after) = (None, None, None);
        if plan.gate {
            match actions::set_gate(&cfg, crate::pages_features::PREDICTION_GATE_ID, true) {
                Ok((next, backup)) => {
                    backups.extend(backup);
                    snap_after = Some(next);
                    opened.push(PREDICTION_PART_GATE);
                }
                Err(e) => failures.push(format!("{PREDICTION_PART_GATE}：{e}")),
            }
        }
        match server_idx {
            Some(idx) => {
                if plan.server {
                    let sw = &SERVER_SWITCHES[idx];
                    match set_server_switch(&cfg, sw, true) {
                        Ok(paths) => {
                            backups.extend(paths);
                            let values = match server_before {
                                Some(Ok(mut values)) => {
                                    if let Some(slot) = values.get_mut(idx) {
                                        *slot = true;
                                    }
                                    Ok(values)
                                }
                                _ => crate::pages_features::load_server_switches(&cfg),
                            };
                            server_after = Some(values);
                            opened.push(PREDICTION_PART_SERVER);
                        }
                        Err(e) => failures.push(format!("{PREDICTION_PART_SERVER}：{e}")),
                    }
                }
            }
            None => failures.push(format!(
                "{PREDICTION_PART_SERVER}：找不到「输入框预测」开关"
            )),
        }
        match form {
            Ok(_) => {
                if plan.desktop {
                    let mut save_form = base_form.clone();
                    crate::pages_services::set_desktop_switch(&mut save_form, true);
                    match actions::save_codex_form(&cfg, &base_form, &save_form) {
                        Ok(backup) => {
                            backups.extend(backup);
                            form_after = Some(save_form);
                            opened.push(PREDICTION_PART_DESKTOP);
                        }
                        Err(e) => failures.push(format!("{PREDICTION_PART_DESKTOP}：{e}")),
                    }
                }
            }
            Err(e) => failures.push(format!("{PREDICTION_PART_DESKTOP}：{e}")),
        }
        let base = prediction_open_base(&opened, &backups, &failures);
        let (message, reload_err) = crate::reload_notice::with_reload_notice(
            base,
            crate::actions::notify_server_reload(&cfg),
        );
        TaskMessage {
            message,
            is_error: !failures.is_empty() || reload_err,
            clears_busy: true,
            apply: Some(Box::new(move |app: &mut App| {
                if let Some(next) = snap_after {
                    app.snapshot = Some(Ok(Arc::new(next)));
                }
                if let Some(values) = server_after {
                    app.server_switches = Some(values);
                }
                if let Some(form) = form_after {
                    apply_prediction_form(&mut app.codex_form, true, form);
                    crate::pages_services::set_desktop_switch(&mut app.baselines.codex_form, true);
                }
                app.pending_switch = None;
            })),
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use codexs_core::statsig::gate_id_for_name;

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }

    fn write_test_cfg(dir: &Path) -> PathBuf {
        let text = "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"127.0.0.1:8787\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 3650\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"fake_services.json\"\nstatsig_snapshot = \"s.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n";
        let path = dir.join("codexs.toml");
        std::fs::write(&path, text).expect("应能写测试配置");
        path
    }

    fn find_config(config_key: &str, param: &str) -> &'static ConfigSwitch {
        CONFIG_SWITCHES
            .iter()
            .find(|sw| sw.config_key == config_key && sw.param == param)
            .expect("目录里应有该配置开关")
    }

    fn find_server(file: &str, field: &str) -> &'static ServerSwitch {
        SERVER_SWITCHES
            .iter()
            .find(|sw| sw.files.first() == Some(&file) && sw.field == field)
            .expect("目录里应有该服务端开关")
    }

    #[test]
    fn catalogs_are_complete_and_unique() {
        assert_eq!(CONFIG_SWITCHES.len(), 35);
        let mut keys: HashSet<(&str, &str, &str)> = HashSet::new();
        for sw in CONFIG_SWITCHES {
            let key = (sw.container.key(), sw.config_key, sw.param);
            assert!(keys.insert(key), "重复的配置开关：{key:?}");
            assert!(!sw.label.trim().is_empty(), "{} 缺中文名", sw.param);
            assert!(!sw.desc.trim().is_empty(), "{} 缺说明", sw.param);
        }
        let count = |key: &str| {
            CONFIG_SWITCHES
                .iter()
                .filter(|sw| sw.config_key == key)
                .count()
        };
        assert_eq!(count("codex-app-realtime-conversation-prompt"), 7);
        assert_eq!(count("codex_apps_instruction_overrides"), 2);
        assert_eq!(count("spaces"), 21);
        assert_eq!(count("codex_feature_overrides_exp_layer"), 2);
        assert_eq!(count("skydive_holiday_promo"), 2);
        assert_eq!(count("chatgpt_client_sessions"), 1);
        assert!(
            CONFIG_SWITCHES
                .iter()
                .any(|sw| sw.container == ConfigContainer::Dynamic)
        );
        assert!(
            CONFIG_SWITCHES
                .iter()
                .any(|sw| sw.container == ConfigContainer::Layer)
        );

        assert_eq!(SERVER_SWITCHES.len(), 10);
        let mut server_keys: HashSet<(&str, &str)> = HashSet::new();
        for sw in SERVER_SWITCHES {
            let first = *sw.files.first().expect("服务端开关缺响应文件");
            assert!(
                server_keys.insert((first, sw.field)),
                "重复：{} {}",
                first,
                sw.field
            );
            assert!(!sw.label.trim().is_empty(), "{} 缺中文名", sw.field);
            assert!(!sw.desc.trim().is_empty(), "{} 缺说明", sw.field);
        }
        let pred = find_server("wham_predictions_config.json", "is_enabled");
        assert_eq!(pred.label, "输入框预测");
        assert!(pred.desc.contains("模型与接口") && pred.desc.contains("输入框预测"));
    }

    #[test]
    fn server_switch_reads_writes_preserves_fields_and_backs_up() {
        let dir = temp_dir("server-switch");
        let cfg = CodexsConfig::load(&write_test_cfg(&dir)).expect("应能加载测试配置");
        let responses = dir.join("responses");
        std::fs::create_dir_all(&responses).expect("应能建 responses 目录");
        let pred_file = responses.join("wham_predictions_config.json");
        std::fs::write(&pred_file, r#"{"is_enabled": false, "note": "keep"}"#)
            .expect("应能写响应文件");
        let pred = find_server("wham_predictions_config.json", "is_enabled");

        assert!(!read_server_switch(&cfg, pred).expect("应能读取输入框预测开关"));
        let backups = set_server_switch(&cfg, pred, true).expect("应能写入输入框预测开关");
        assert_eq!(backups.len(), 1, "应生成一个备份");
        assert!(backups[0].is_file(), "备份文件应存在");
        let text = std::fs::read_to_string(&pred_file).expect("应能读回响应文件");
        assert!(text.ends_with('\n'), "写出的 JSON 应以换行结尾");
        let saved: Value = serde_json::from_str(&text).expect("应能解析写出的 JSON");
        assert_eq!(saved["is_enabled"], true);
        assert_eq!(saved["note"], "keep", "其它字段应保留");
        assert!(read_server_switch(&cfg, pred).expect("应能再读"));
        set_server_switch(&cfg, pred, false).expect("应能关闭输入框预测开关");
        assert!(!read_server_switch(&cfg, pred).expect("应能读回关闭状态"));

        // 缺字段、非布尔、缺文件都报错并带文件名与字段。
        let tc_file = responses.join("trusted_contact_enabled.json");
        std::fs::write(&tc_file, r#"{"other": true}"#).expect("应能写响应文件");
        let tc = find_server("trusted_contact_enabled.json", "enabled");
        let err = read_server_switch(&cfg, tc).expect_err("缺字段应报错");
        assert!(
            err.contains("trusted_contact_enabled.json") && err.contains("enabled"),
            "{err}"
        );
        let err = set_server_switch(&cfg, tc, true).expect_err("缺字段应报错");
        assert!(
            err.contains("trusted_contact_enabled.json") && err.contains("enabled"),
            "{err}"
        );
        std::fs::write(&tc_file, r#"{"enabled": "yes"}"#).expect("应能写响应文件");
        assert!(read_server_switch(&cfg, tc).is_err(), "非布尔应报错");
        assert!(set_server_switch(&cfg, tc, true).is_err(), "非布尔应报错");
        let top_up = find_server("subscriptions_auto_top_up_settings.json", "is_enabled");
        let err = read_server_switch(&cfg, top_up).expect_err("缺文件应报错");
        assert!(
            err.contains("subscriptions_auto_top_up_settings.json"),
            "{err}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn server_switch_multi_file_validates_before_writing() {
        let dir = temp_dir("server-switch-multi");
        let cfg = CodexsConfig::load(&write_test_cfg(&dir)).expect("应能加载测试配置");
        let responses = dir.join("responses");
        std::fs::create_dir_all(&responses).expect("应能建 responses 目录");
        let availability = responses.join("flora_browser_credential_availability.json");
        let candidates = responses.join("flora_browser_credential_candidates.json");
        std::fs::write(
            &availability,
            r#"{"save_enabled": false, "reuse_enabled": false}"#,
        )
        .expect("应能写响应文件");
        std::fs::write(&candidates, r#"{"reuse_enabled": false}"#).expect("应能写响应文件");
        let save = find_server("flora_browser_credential_availability.json", "save_enabled");
        assert_eq!(save.files.len(), 2);

        assert!(
            set_server_switch(&cfg, save, true).is_err(),
            "第二个文件缺字段时应报错"
        );
        let first: Value = serde_json::from_str(
            &std::fs::read_to_string(&availability).expect("应能读回第一个文件"),
        )
        .expect("应能解析第一个文件");
        assert_eq!(first["save_enabled"], false, "校验失败时不应只改第一个文件");

        std::fs::write(
            &candidates,
            r#"{"save_enabled": false, "reuse_enabled": false}"#,
        )
        .expect("应能写响应文件");
        let backups = set_server_switch(&cfg, save, true).expect("两个文件都应写入");
        assert_eq!(backups.len(), 2, "两个文件各生成一个备份");
        for file in [&availability, &candidates] {
            let doc: Value =
                serde_json::from_str(&std::fs::read_to_string(file).expect("应能读回"))
                    .expect("应能解析");
            assert_eq!(doc["save_enabled"], true);
            assert_eq!(doc["reuse_enabled"], false, "同文件其它开关应保留");
        }
        assert!(read_server_switch(&cfg, save).expect("应能读取"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_switch_reads_writes_sample_snapshot() {
        let dir = temp_dir("config-switch");
        let cfg = CodexsConfig::load(&write_test_cfg(&dir)).expect("应能加载测试配置");
        let realtime_id = gate_id_for_name("codex-app-realtime-conversation-prompt");
        let spaces_id = gate_id_for_name("spaces");
        let sessions_id = gate_id_for_name("chatgpt_client_sessions");
        let sample = format!(
            r#"{{"feature_gates":{{}},"dynamic_configs":{{"{realtime_id}":{{"value":{{"aeon_voice_enabled":true,"memory_enabled":false,"prompt":"keep"}}}}}},"layer_configs":{{"{spaces_id}":{{"value":{{"enabled":false,"webview_enabled":true}}}},"{sessions_id}":{{"value":{{"enabled":true}}}}}}}}"#
        );
        std::fs::create_dir_all(dir.join("data")).expect("应能建 data 目录");
        std::fs::write(&cfg.data.statsig_snapshot, &sample).expect("应能写样例快照");
        let snapshot = StatsigSnapshot::load(&cfg.data.statsig_snapshot).expect("应能加载样例快照");

        let memory = find_config("codex-app-realtime-conversation-prompt", "memory_enabled");
        assert!(!config_switch_value(&snapshot, memory).expect("应能读取 dynamic 配置"));
        let (snapshot, backup) = set_config_switch(&cfg, memory, true).expect("应能写入配置开关");
        assert!(backup.is_some(), "应生成快照备份");
        assert!(config_switch_value(&snapshot, memory).expect("应能读回"));
        let reloaded = StatsigSnapshot::load(&cfg.data.statsig_snapshot).expect("应能重新加载快照");
        assert!(config_switch_value(&reloaded, memory).expect("落盘后应能读回"));
        let raw = reloaded.raw();
        assert_eq!(
            raw["dynamic_configs"][&realtime_id]["value"]["prompt"], "keep",
            "同配置其它字段应保留"
        );
        assert_eq!(
            raw["dynamic_configs"][&realtime_id]["value"]["aeon_voice_enabled"],
            true
        );

        let spaces_enabled = find_config("spaces", "enabled");
        assert!(!config_switch_value(&snapshot, spaces_enabled).expect("应能读取 layer 配置"));
        let (snapshot, _) =
            set_config_switch(&cfg, spaces_enabled, true).expect("应能写入 layer 配置");
        assert!(config_switch_value(&snapshot, spaces_enabled).expect("应能读回 layer 配置"));
        assert_eq!(
            snapshot.raw()["layer_configs"][&spaces_id]["value"]["webview_enabled"],
            true,
            "同配置其它字段应保留"
        );
        let sessions = find_config("chatgpt_client_sessions", "enabled");
        assert!(config_switch_value(&snapshot, sessions).expect("应能读取单参数配置"));

        let missing_param = ConfigSwitch {
            container: ConfigContainer::Layer,
            config_key: "spaces",
            param: "no_such_param",
            label: "x",
            desc: "x",
        };
        assert!(config_switch_value(&snapshot, &missing_param).is_err());
        assert!(set_config_switch(&cfg, &missing_param, true).is_err());
        let missing_key = ConfigSwitch {
            container: ConfigContainer::Dynamic,
            config_key: "no_such_config",
            param: "enabled",
            label: "x",
            desc: "x",
        };
        assert!(config_switch_value(&snapshot, &missing_key).is_err());
        assert!(set_config_switch(&cfg, &missing_key, true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
