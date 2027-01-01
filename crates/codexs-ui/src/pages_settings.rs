//! 用户设置页：偏好项列表、增删改与保存。

use egui::{ComboBox, Label, Response, RichText, Ui, Vec2};

use crate::actions::{self, SettingKind, SettingRow};
use crate::app::{App, TaskMessage};
use crate::pages::backup_text;
use crate::setting_switch_save::SettingSwitchChange;
use crate::theme::{self, ButtonKind, Theme};

const SAVE_BUSY: &str = "保存设置";
const REMOVE_TIP: &str = "从列表移除这一项；点保存后才会写入文件";
const HIVE_PREFIX: &str = "hive_referenced_in_internal_knowledge";
/// 已知偏好键的二级分类（顺序即页面展示顺序；`hive_referenced_in_internal_knowledge_*` 前缀命中「内部知识引用」）。
/// 每个已知键必须恰好出现一次。
const SETTING_CATEGORIES: [(&str, &[&str]); 3] = [
    (
        "隐私与权限",
        &[
            "training_allowed",
            "enable_flora_network_access",
            HIVE_PREFIX,
        ],
    ),
    (
        "界面与回答",
        &[
            "model_picker_reasoning_effort_visibility",
            "response_presentation",
        ],
    ),
    ("密码与语音", &["default_password_manager", "voice_enabled"]),
];
/// 默认密码管理器下拉选项（值, 显示名）。
const PASSWORD_MANAGERS: [(&str, &str); 5] = [
    ("openai_passwords", "openai_passwords（OpenAI 内置）"),
    ("1password", "1password"),
    ("chrome", "chrome"),
    ("bitwarden", "bitwarden"),
    ("none", "none（不保存）"),
];

/// 用户设置已知键 → (中文名, 对你的影响)；`hive_referenced_in_internal_knowledge_*` 前缀命中。
pub(crate) fn setting_label(key: &str) -> Option<(&'static str, &'static str)> {
    if key.starts_with(HIVE_PREFIX) {
        return Some(("内部知识引用", "允许 Codex 引用内部知识库（hive）的内容"));
    }
    match key {
        "default_password_manager" => {
            Some(("默认密码管理器", "浏览器自动填密码时用哪个密码管理器"))
        }
        "enable_flora_network_access" => Some((
            "Flora 网络访问",
            "允许 Codex 访问 Flora 网络（内部功能，一般保持关闭）",
        )),
        "model_picker_reasoning_effort_visibility" => Some((
            "思考档位显示",
            "模型选择器里显示哪些思考档位（JSON：enabled 列表；实验性功能「全档位」开关会写入全开）",
        )),
        "response_presentation" => Some((
            "回答展示风格",
            "回答的呈现方式（JSON：{\"mode\":\"rich\"} 富回答 / \"standard\" 普通）",
        )),
        "training_allowed" => Some((
            "允许改进模型",
            "允许用你的对话改进模型（隐私相关，介意就关掉）",
        )),
        "voice_enabled" => Some(("语音功能", "开启 Codex 的语音输入与语音对话")),
        _ => None,
    }
}

fn key_matches(order_key: &str, key: &str) -> bool {
    if order_key == HIVE_PREFIX {
        key.starts_with(HIVE_PREFIX)
    } else {
        key == order_key
    }
}

/// 某一分类的已知偏好行在列表里的下标，按分类里键的顺序排列。
fn category_indices(rows: &[SettingRow], keys: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    for order_key in keys {
        for (index, row) in rows.iter().enumerate() {
            if key_matches(order_key, &row.key) {
                out.push(index);
            }
        }
    }
    out
}

/// 已知偏好行在列表里的下标，按 [`SETTING_CATEGORIES`] 的分类与键顺序排列（仅测试核对顺序用）。
#[cfg(test)]
fn known_indices(rows: &[SettingRow]) -> Vec<usize> {
    SETTING_CATEGORIES
        .iter()
        .flat_map(|(_, keys)| category_indices(rows, keys))
        .collect()
}

/// 默认密码管理器选项；当前值不在列表时作为额外选项追加。
fn password_manager_options(current: &str) -> Vec<(String, String)> {
    let mut opts: Vec<(String, String)> = PASSWORD_MANAGERS
        .iter()
        .map(|(val, label)| ((*val).to_string(), (*label).to_string()))
        .collect();
    if !PASSWORD_MANAGERS.iter().any(|(val, _)| *val == current) {
        let label = if current.is_empty() {
            "（未设置）".to_string()
        } else {
            format!("{current}（当前值）")
        };
        opts.push((current.to_string(), label));
    }
    opts
}

fn combo(
    ui: &mut Ui,
    theme: &Theme,
    salt: &str,
    sel: &str,
    opts: &[(String, String)],
    v: &mut String,
    w: f32,
) -> Response {
    ComboBox::from_id_salt(salt)
        .width(w)
        .truncate()
        .selected_text(RichText::new(sel).size(13.0).color(theme.ink))
        .icon(|ui, rect, vis, _| {
            let ir = egui::Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            theme::paint_icon(
                ui.painter(),
                ir,
                theme::Icon::ChevronDown,
                vis.fg_stroke.color,
            );
        })
        .show_ui(ui, |ui| {
            for (val, label) in opts {
                ui.selectable_value(v, val.clone(), label);
            }
        })
        .response
}

impl App {
    /// 页头操作栏：主按钮「保存设置」。
    pub(crate) fn settings_actions(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let busy_note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let path = actions::display_path(&self.cfg.data.user_settings);
        let blocked = self.settings_error.is_some() || self.settings_rows.is_err();
        let save_tip = if blocked {
            format!(
                "设置文件当前读取失败，已禁止保存以免覆盖原文件；请先修复 {path} 后重新打开本页"
            )
        } else {
            match &busy_note {
                Some(note) => {
                    format!(
                        "把改动合并进 {path} 最新内容（先自动备份原文件）；保存后自动通知本地服务重载，立即生效（{note}）"
                    )
                }
                None => format!(
                    "把改动合并进 {path} 最新内容（先自动备份原文件）；保存后自动通知本地服务重载，立即生效"
                ),
            }
        };
        let save_text = if self.busy.as_deref() == Some(SAVE_BUSY) {
            "保存中…"
        } else {
            "保存设置"
        };
        let save = ui
            .add_enabled_ui(!busy && !blocked, |ui| {
                theme::primary_button(ui, save_text, &theme)
            })
            .inner;
        if theme::tip(save, &theme, &save_tip).clicked() {
            self.save_settings_from_rows(&ctx);
        }
    }

    pub(crate) fn show_settings(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let mut edited = false;
        let mut switch_change: Option<SettingSwitchChange> = None;
        theme::section_header(ui, &theme, "偏好项", |_| ());
        if let Some(err) = self.settings_error.clone() {
            let desc = format!(
                "原设置文件无法读取：{err}；已禁止保存（避免把原文件覆盖成空设置），修复后重新打开本页"
            );
            let tip_text = format!(
                "原设置文件无法读取：{err}；已禁止保存，避免把原文件覆盖成空设置；请先修复该文件再重新打开本页"
            );
            theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
        }
        let mut remove: Option<usize> = None;
        match &mut self.settings_rows {
            Err(e) => {
                let desc = format!("读取用户设置失败：{e}");
                let tip_text = format!("读取用户设置失败：{e}；可检查设置文件后重新打开本页");
                theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
            }
            Ok(rows) => {
                if rows.is_empty() {
                    theme::row(
                        ui,
                        &theme,
                        "暂无偏好项",
                        "可以在下方「高级：手动添加自定义项」里添加",
                        None,
                        0.0,
                        |_| (),
                    );
                }
                for (category, keys) in SETTING_CATEGORIES {
                    let indices = category_indices(rows, keys);
                    if indices.is_empty() {
                        continue;
                    }
                    theme::subsection_header(ui, &theme, category);
                    for index in indices {
                        let row = &mut rows[index];
                        let Some((name, desc)) = setting_label(&row.key) else {
                            continue;
                        };
                        let key = row.key.clone();
                        let is_pm = key == "default_password_manager";
                        let kind = &mut row.kind;
                        let is_bool = matches!(&*kind, SettingKind::Bool(_));
                        let right_width = if is_pm {
                            280.0
                        } else if !matches!(kind, SettingKind::Bool(_)) {
                            230.0
                        } else {
                            120.0
                        };
                        let base_tip = if is_bool {
                            format!("{name}：{desc}；切换后立即写入文件并通知本地服务重载")
                        } else {
                            format!("{name}：{desc}；修改后点「保存设置」才会写入文件")
                        };
                        let row_tip_text = theme::compose_row_tip(&base_tip, Some(&key), "");
                        let control_tip = if is_bool {
                            format!("切换“{name}”；立即写入文件并通知本地服务重载")
                        } else {
                            format!("修改“{name}”的值；点“保存设置”后才会写入文件")
                        };
                        theme::row_custom(
                            ui,
                            &theme,
                            right_width,
                            |ui| {
                                let title = theme::bold(name, 14.0, theme.ink);
                                let resp = ui.add(Label::new(title).wrap());
                                theme::tip(resp, &theme, &row_tip_text);
                            },
                            |ui| {
                                let bool_before = match kind {
                                    SettingKind::Bool(value) => Some(*value),
                                    _ => None,
                                };
                                let resp = ui
                                    .add_enabled_ui(!busy, |ui| {
                                        if is_pm {
                                            if let SettingKind::Text(raw) = kind {
                                                let current = raw.trim().to_string();
                                                let opts = password_manager_options(&current);
                                                let sel = opts
                                                    .iter()
                                                    .find(|(v, _)| *v == current)
                                                    .map(|(_, l)| l.clone())
                                                    .unwrap_or_else(|| current.clone());
                                                let salt = "setting-password-manager";
                                                let before = raw.clone();
                                                let resp = combo(
                                                    ui, &theme, salt, &sel, &opts, raw, 270.0,
                                                );
                                                if *raw != before {
                                                    edited = true;
                                                }
                                                resp
                                            } else {
                                                setting_control(ui, &theme, kind, &key)
                                            }
                                        } else {
                                            setting_control(ui, &theme, kind, &key)
                                        }
                                    })
                                    .inner;
                                let bool_after = match kind {
                                    SettingKind::Bool(value) => Some(*value),
                                    _ => None,
                                };
                                let resp = theme::tip(resp, &theme, &control_tip);
                                if resp.changed() {
                                    edited = true;
                                    if let (Some(previous), Some(value)) = (bool_before, bool_after)
                                    {
                                        switch_change = Some(SettingSwitchChange {
                                            key: key.clone(),
                                            label: name.to_string(),
                                            value,
                                            previous,
                                        });
                                    }
                                }
                            },
                        );
                    }
                }
                let custom: Vec<usize> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| setting_label(&row.key).is_none())
                    .map(|(index, _)| index)
                    .collect();
                if !custom.is_empty() {
                    let title = format!("高级：自定义项（{} 项）", custom.len());
                    theme::collapsing(ui, &theme, "settings-custom", &title, |ui| {
                        for index in custom {
                            let row = &mut rows[index];
                            let key = row.key.clone();
                            let kind = &mut row.kind;
                            let is_bool = matches!(&*kind, SettingKind::Bool(_));
                            let row_tip_text = if is_bool {
                                format!("自定义偏好项 {key}：切换后立即写入文件并通知本地服务重载")
                            } else {
                                format!("自定义偏好项 {key}：修改后点「保存设置」才会写入文件")
                            };
                            let control_tip = if is_bool {
                                format!("切换“{key}”；立即写入文件并通知本地服务重载")
                            } else {
                                format!("修改“{key}”的值；点“保存设置”后才会写入文件")
                            };
                            theme::row_custom(
                                ui,
                                &theme,
                                320.0,
                                |ui| {
                                    let text =
                                        RichText::new(&key).monospace().size(13.0).color(theme.ink);
                                    let resp = ui.add(Label::new(text).wrap());
                                    theme::tip(resp, &theme, &row_tip_text);
                                },
                                |ui| {
                                    let bool_before = match kind {
                                        SettingKind::Bool(value) => Some(*value),
                                        _ => None,
                                    };
                                    let resp = ui
                                        .add_enabled_ui(!busy, |ui| {
                                            let btn = theme::button(
                                                ui,
                                                &theme,
                                                "移除",
                                                ButtonKind::TextDanger,
                                            );
                                            let btn = theme::tip(btn, &theme, REMOVE_TIP);
                                            if btn.clicked() {
                                                remove = Some(index);
                                            }
                                            ui.add_space(12.0);
                                            setting_control(ui, &theme, kind, &key)
                                        })
                                        .inner;
                                    let bool_after = match kind {
                                        SettingKind::Bool(value) => Some(*value),
                                        _ => None,
                                    };
                                    let resp = theme::tip(resp, &theme, &control_tip);
                                    if resp.changed() {
                                        edited = true;
                                        if let (Some(previous), Some(value)) =
                                            (bool_before, bool_after)
                                        {
                                            switch_change = Some(SettingSwitchChange {
                                                key: key.clone(),
                                                label: key.clone(),
                                                value,
                                                previous,
                                            });
                                        }
                                    }
                                },
                            );
                        }
                    });
                }
                if let Some(index) = remove {
                    rows.remove(index);
                    edited = true;
                }
            }
        }

        theme::collapsing(
            ui,
            &theme,
            "settings-add",
            "高级：手动添加自定义项",
            |ui| {
                let note = "一般用不到；这里直接填设置文件里的原始键和值（开关类写 true/false）";
                theme::row_tip(ui, &theme, "说明", note, None, note, 0.0, |_| ());
                let add_tip =
                    "把输入的键和值加到列表里；只改当前列表，点「保存设置」后才会写入文件";
                theme::row_tip(
                    ui,
                    &theme,
                    "新增一项",
                    "填键和值",
                    None,
                    add_tip,
                    430.0,
                    |ui| {
                        let add = theme::secondary_button(ui, "添加", &theme);
                        let add = theme::tip(add, &theme, add_tip);
                        if add.clicked() {
                            if self.settings_error.is_some() {
                                self.set_banner(
                                    &ctx,
                                    "设置文件读取失败，已禁止编辑；请先修复文件后重新打开本页"
                                        .to_string(),
                                    true,
                                );
                            } else {
                                let outcome = match actions::new_setting_row(
                                    &self.new_setting_key,
                                    &self.new_setting_value,
                                ) {
                                    Ok(row) => match &mut self.settings_rows {
                                        Ok(rows) if rows.iter().any(|e| e.key == row.key) => {
                                            Err(format!("键已存在：{}", row.key))
                                        }
                                        Ok(rows) => {
                                            rows.push(row);
                                            Ok(())
                                        }
                                        Err(e) => Err(format!("设置列表不可用：{e}")),
                                    },
                                    Err(e) => Err(e),
                                };
                                match outcome {
                                    Ok(()) => {
                                        edited = true;
                                        self.new_setting_key.clear();
                                        self.new_setting_value.clear();
                                    }
                                    Err(e) => {
                                        self.set_banner(&ctx, format!("新增偏好项失败：{e}"), true)
                                    }
                                }
                            }
                        }
                        ui.add_space(8.0);
                        let value = &mut self.new_setting_value;
                        let resp =
                            theme::text_input(ui, &theme, value, 150.0, "值", false, "new-value");
                        theme::tip(
                            resp,
                            &theme,
                            "新偏好项的值：true/false 会变成开关，数字按数字保存，其余按文本保存",
                        );
                        ui.add_space(8.0);
                        let key = &mut self.new_setting_key;
                        let resp =
                            theme::text_input(ui, &theme, key, 190.0, "键", false, "new-key");
                        theme::tip(
                            resp,
                            &theme,
                            "新偏好项的键名（英文标识，例如 voice_enabled）；键不能为空且不能重复",
                        );
                    },
                );
            },
        );

        if edited {
            self.settings_dirty = true;
        }
        if let Some(change) = switch_change {
            self.save_setting_switch(&ctx, change);
        }
        let path = actions::display_path(&self.cfg.data.user_settings);
        let hint = format!(
            "修改后点右上角「保存设置」，只把改过的键合并进 {path} 最新内容（先自动备份原文件）；保存后自动通知本地服务重载，立即生效"
        );
        theme::row_tip(
            ui,
            &theme,
            "保存到设置文件",
            &hint,
            None,
            &hint,
            0.0,
            |_| (),
        );
    }

    fn save_settings_from_rows(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        if self.settings_error.is_some() {
            self.set_banner(
                ctx,
                "设置文件当前读取失败，已禁止保存以免覆盖原文件".to_string(),
                true,
            );
            return;
        }
        let rows = match &self.settings_rows {
            Ok(rows) => rows.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存用户设置失败：{e}"), true);
                return;
            }
        };
        let base = self.settings_baseline.clone();
        let rows_for_check = rows.clone();
        let cfg = self.cfg.clone();
        self.busy = Some(SAVE_BUSY.to_string());
        self.spawn_task(ctx, move || {
            match actions::save_setting_rows(&cfg, &base, &rows) {
                Ok((backup, text)) => {
                    let base = format!("已保存用户设置（备份：{}）", backup_text(backup.as_ref()));
                    let (message, is_error) = crate::reload_notice::with_reload_notice(
                        base,
                        actions::notify_server_reload(&cfg),
                    );
                    let merged = parse_setting_rows_from_text(&text);
                    TaskMessage {
                        message,
                        is_error,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            app.settings_error = None;
                            let Ok(merged) = merged else { return };
                            app.settings_baseline = merged.clone();
                            // 保存期间用户又改过（内存行已变）：保留新编辑与 dirty，不覆盖。
                            let unchanged = app
                                .settings_rows
                                .as_ref()
                                .is_ok_and(|current| *current == rows_for_check);
                            if unchanged {
                                app.settings_rows = Ok(merged);
                                app.settings_dirty = false;
                            }
                        })),
                    }
                }
                Err(e) => TaskMessage {
                    message: format!("保存用户设置失败：{e}"),
                    is_error: true,
                    clears_busy: true,
                    apply: None,
                },
            }
        });
    }

    /// 进入设置页时后台单次读盘：用户没有未保存修改时采用磁盘新行（外部改动可见）并刷新基线；
    /// 有未保存修改时保留内存行；读盘失败按「空列表 + 错误提示」处理（此时禁止保存）。
    pub(crate) fn spawn_settings_load(&mut self, ctx: &egui::Context) {
        let path = self.cfg.data.user_settings.clone();
        self.spawn_task(ctx, move || {
            let loaded = load_setting_rows_once(&path);
            TaskMessage {
                message: String::new(),
                is_error: false,
                clears_busy: false,
                apply: Some(Box::new(move |app: &mut App| {
                    let (rows, error, baseline) = apply_settings_load(
                        &app.settings_rows,
                        app.settings_error.as_deref(),
                        app.settings_dirty,
                        loaded,
                    );
                    app.settings_rows = rows;
                    app.settings_error = error;
                    if let Some(baseline) = baseline {
                        app.settings_baseline = baseline;
                    }
                })),
            }
        });
    }
}

/// 单次读盘并解析设置行：读到的原文与解析出的行来自同一段文本，避免两次读盘错配。
fn load_setting_rows_once(path: &std::path::Path) -> Result<(Vec<SettingRow>, String), String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("I/O 错误 {}: {e}", path.display()))?;
    let rows = parse_setting_rows_from_text(&text)?;
    Ok((rows, text))
}

/// 从设置文件原文解析行：解析规则与 `actions::load_setting_rows` 一致（顶层 JSON 对象，逐键 `setting_row_from_value`）。
pub(crate) fn parse_setting_rows_from_text(text: &str) -> Result<Vec<SettingRow>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let map = value
        .as_object()
        .ok_or_else(|| "配置错误：用户设置顶层不是 JSON 对象".to_string())?;
    Ok(map
        .iter()
        .map(|(key, value)| actions::setting_row_from_value(key, value))
        .collect())
}

/// 把一次后台读盘结果应用到设置页状态：返回 (新 `settings_rows`, 新 `settings_error`, 新基线)。
///
/// - `dirty == true`（用户有未保存修改）：保留内存行、错误与基线不变（第三项 `None`）。
/// - 否则：`Ok((rows, _))` 采用磁盘行（外部改动可见）并刷新基线；`Err(e)` 置空列表 + 错误提示（此时禁止保存）。
#[allow(clippy::type_complexity)]
fn apply_settings_load(
    current_rows: &Result<Vec<SettingRow>, String>,
    current_error: Option<&str>,
    dirty: bool,
    loaded: Result<(Vec<SettingRow>, String), String>,
) -> (
    Result<Vec<SettingRow>, String>,
    Option<String>,
    Option<Vec<SettingRow>>,
) {
    if !should_apply_loaded_rows(dirty) {
        return (
            current_rows.clone(),
            current_error.map(str::to_string),
            None,
        );
    }
    match loaded {
        Ok((rows, _disk_text)) => (Ok(rows.clone()), None, Some(rows)),
        Err(e) => (Ok(Vec::new()), Some(e), Some(Vec::new())),
    }
}

/// 进页读盘结果是否采用磁盘新行：用户有未保存修改（`dirty`）时不采用，保留内存行。
pub(crate) fn should_apply_loaded_rows(dirty: bool) -> bool {
    !dirty
}

fn setting_control(ui: &mut Ui, theme: &Theme, kind: &mut SettingKind, key: &str) -> Response {
    match kind {
        SettingKind::Bool(flag) => theme::toggle_switch_salted(ui, flag, theme, key),
        SettingKind::Number(raw) => {
            theme::text_input(ui, theme, raw, 220.0, "", true, ("setting", key))
        }
        SettingKind::Text(text) => {
            theme::text_input(ui, theme, text, 220.0, "", false, ("setting", key))
        }
        SettingKind::Json(raw) => {
            theme::text_input(ui, theme, raw, 220.0, "", true, ("setting", key))
        }
    }
}

#[cfg(test)]
#[path = "pages_settings_tests.rs"]
mod tests;
