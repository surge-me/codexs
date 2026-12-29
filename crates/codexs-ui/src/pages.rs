//! 账号与套餐页，以及账号表单模型。

use codexs_core::account::Account;
use egui::{ComboBox, Key, Label, RichText, Sense, Ui, Vec2};

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::ff_ui::{self, CalloutKind};
use crate::theme::{self, Icon};

const PLAN_TIP: &str = "选择 Codex 显示的套餐：只影响界面显示的套餐名与用量额度";
const SAVE_BUSY: &str = "保存账号";
const AUTH_BUSY: &str = "写入登录文件";
/// 账号页底部 Info 提示短句（≤30 字；完整口径作悬停 tip）。
const ACCOUNT_EFFECT_NOTE: &str = "修改后重启 Codex 客户端生效";

/// 账号信息页可编辑的字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountField {
    Name,
    Email,
    UserId,
    AccountId,
    AccountUserId,
    Structure,
}

#[derive(Debug, Clone, Default)]
pub struct AccountForm {
    pub plan: String,
    pub email: String,
    pub name: String,
    pub user_id: String,
    pub account_id: String,
    pub account_user_id: String,
    pub structure: String,
}

impl AccountForm {
    pub fn from_account(account: &Account) -> Self {
        Self {
            plan: account.plan_type.clone(),
            email: account.email.clone(),
            name: account.name.clone(),
            user_id: account.user_id.clone(),
            account_id: account.account_id.clone(),
            account_user_id: account.account_user_id.clone(),
            structure: account.structure.clone(),
        }
    }

    pub fn to_account(&self, plan_id: &str) -> Account {
        Account {
            account_id: self.account_id.trim().to_string(),
            user_id: self.user_id.trim().to_string(),
            account_user_id: self.account_user_id.trim().to_string(),
            email: self.email.trim().to_string(),
            plan_type: plan_id.to_string(),
            structure: self.structure.trim().to_string(),
            name: self.name.trim().to_string(),
        }
    }

    pub fn field_mut(&mut self, field: AccountField) -> &mut String {
        match field {
            AccountField::Name => &mut self.name,
            AccountField::Email => &mut self.email,
            AccountField::UserId => &mut self.user_id,
            AccountField::AccountId => &mut self.account_id,
            AccountField::AccountUserId => &mut self.account_user_id,
            AccountField::Structure => &mut self.structure,
        }
    }

    pub fn field(&self, field: AccountField) -> &str {
        match field {
            AccountField::Name => &self.name,
            AccountField::Email => &self.email,
            AccountField::UserId => &self.user_id,
            AccountField::AccountId => &self.account_id,
            AccountField::AccountUserId => &self.account_user_id,
            AccountField::Structure => &self.structure,
        }
    }
}

const ACCOUNT_FIELDS: [(&str, &str, AccountField, bool); 6] = [
    ("名字", "Codex 界面上显示的名字", AccountField::Name, false),
    ("邮箱", "Codex 账号的邮箱地址", AccountField::Email, false),
    (
        "用户 ID",
        "Codex 识别这个用户的编号",
        AccountField::UserId,
        true,
    ),
    (
        "账号 ID",
        "Codex 识别这个账号的编号",
        AccountField::AccountId,
        true,
    ),
    (
        "账号用户 ID",
        "账号下的用户编号",
        AccountField::AccountUserId,
        true,
    ),
    (
        "账号类型",
        "账号类型，例如 personal",
        AccountField::Structure,
        false,
    ),
];

impl App {
    /// 页头操作栏：主按钮「保存账号」，次按钮「写入登录文件」。
    pub(crate) fn account_actions(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let busy_note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let with_busy = |normal: String| match &busy_note {
            Some(note) => format!("{normal}（{note}）"),
            None => normal,
        };
        let auth_path =
            codexs_ctl::files::expand_client_path(&self.cfg.client.codex_home).join("auth.json");
        let auth_shown = actions::display_path(&auth_path);
        let auth_tip = with_busy(format!(
            "把已保存的账号写入 ~/.codex/auth.json（{auth_shown}，先自动备份原文件）；重启 Codex 生效；表单有未保存修改时会提示先保存账号"
        ));
        let auth_text = if self.busy.as_deref() == Some(AUTH_BUSY) {
            "写入中…"
        } else {
            "写入登录文件"
        };
        let auth = ui
            .add_enabled_ui(!busy, |ui| theme::secondary_button(ui, auth_text, &theme))
            .inner;
        if theme::tip(auth, &theme, &auth_tip).clicked() {
            self.write_auth_from_form(&ctx);
        }
        let account_path = actions::display_path(&self.cfg.data.account);
        let save_tip = with_busy(format!(
            "把账号写入 {account_path}（先自动备份原文件）；重启 Codex 生效"
        ));
        let save_text = if self.busy.as_deref() == Some(SAVE_BUSY) {
            "保存中…"
        } else {
            "保存账号"
        };
        let save = ui
            .add_enabled_ui(!busy, |ui| theme::primary_button(ui, save_text, &theme))
            .inner;
        if theme::tip(save, &theme, &save_tip).clicked() {
            self.save_account_from_form(&ctx);
        }
    }

    pub(crate) fn show_account(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let busy = self.busy.is_some();
        let catalog_error = self.catalog.as_ref().err().cloned();
        let plans: Vec<(String, String, String)> = match &self.catalog {
            Ok(catalog) => catalog
                .plans
                .iter()
                .map(|spec| {
                    let summary = actions::plan_window_summary(spec);
                    (spec.id.clone(), spec.display_name.clone(), summary)
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        let selected = self.account_form.plan.clone();
        let current = plans
            .iter()
            .find(|(id, _, _)| id.eq_ignore_ascii_case(&selected));
        let badge_text: Option<String> = match current {
            Some((_, name, _)) => Some(name.clone()),
            None if !selected.is_empty() => Some(selected.clone()),
            None => None,
        };
        let plan_badge = badge_text.as_deref().map(|text| (text, theme::ff::CANOPY));
        ff_ui::card(ui, &theme, Icon::Sliders, "套餐", plan_badge, |ui| {
            if let Some(e) = &catalog_error {
                let desc = format!("套餐目录读取失败：{e}");
                let tip_text = format!(
                    "套餐目录读取失败：{e}；请检查配置 [plans] catalog 指向的文件是否存在且格式正确"
                );
                theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
            } else if !plans.is_empty() {
                let selected_text = match current {
                    Some((id, name, _)) => format!("{name} ({id})"),
                    None if selected.is_empty() => "（未选择）".to_string(),
                    None => selected.clone(),
                };
                let window_summary = current.map(|(_, _, s)| s.clone()).unwrap_or_default();
                theme::row_tip(
                    ui,
                    &theme,
                    "当前套餐",
                    "决定 Codex 里显示的用量额度",
                    Some(&window_summary),
                    PLAN_TIP,
                    240.0,
                    |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            let resp = ComboBox::from_id_salt("account-plan")
                                .width(220.0)
                                .selected_text(
                                    RichText::new(&selected_text).size(13.0).color(theme.ink),
                                )
                                .icon(|ui, rect, visuals, _open| {
                                    let icon_rect = egui::Rect::from_center_size(
                                        rect.center(),
                                        Vec2::splat(16.0),
                                    );
                                    theme::paint_icon(
                                        ui.painter(),
                                        icon_rect,
                                        Icon::ChevronDown,
                                        visuals.fg_stroke.color,
                                    );
                                })
                                .show_ui(ui, |ui| {
                                    for (id, name, summary) in &plans {
                                        let label = format!("{name} ({id}) — {summary}");
                                        ui.selectable_value(
                                            &mut self.account_form.plan,
                                            id.clone(),
                                            label,
                                        );
                                    }
                                });
                            theme::tip(resp.response, &theme, PLAN_TIP);
                        });
                    },
                );
            }
        });

        ff_ui::card(ui, &theme, Icon::User, "账号信息", None, |ui| {
            if let Err(e) = &self.account {
                let desc = format!("读取账号档案失败：{e}；可在下方填写信息后保存");
                let tip_text = format!(
                    "读取账号档案失败：{e}；可在下方填写信息后点右上角「保存账号」重建（保存前会先自动备份原文件）"
                );
                theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
            }
            let mut start_edit: Option<AccountField> = None;
            let mut confirm_field: Option<AccountField> = None;
            let mut cancel_edit = false;
            for (label, desc, field, mono) in ACCOUNT_FIELDS {
                let editing = self.account_editing == Some(field);
                let current = self.account_form.field(field).to_string();
                let row_tip_text = format!(
                    "{label}：{desc}；点右侧铅笔或当前值即可修改，改完点「保存账号」才会写入文件"
                );
                let edit_tip = format!("点击修改“{label}”");
                let confirm_tip =
                    format!("确认修改“{label}”，写回表单（点「保存账号」后才会写入文件）");
                let cancel_tip = format!("放弃这次修改，保留原来的“{label}”");
                let input_tip = format!(
                    "修改“{label}”：{desc}；按 Enter 或点「确定」确认，按 Esc 或点「取消」放弃"
                );
                theme::row_custom(
                    ui,
                    &theme,
                    420.0,
                    |ui| theme::left_text_tip(ui, &theme, label, desc, None, &row_tip_text),
                    |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            if editing {
                                let confirm = theme::primary_button(ui, "确定", &theme);
                                let confirm = theme::tip(confirm, &theme, &confirm_tip);
                                if confirm.clicked() {
                                    confirm_field = Some(field);
                                }
                                ui.add_space(8.0);
                                let cancel = theme::secondary_button(ui, "取消", &theme);
                                let cancel = theme::tip(cancel, &theme, &cancel_tip);
                                if cancel.clicked() {
                                    cancel_edit = true;
                                }
                                ui.add_space(8.0);
                                let buf = &mut self.account_edit_buffer;
                                let resp =
                                    theme::text_input(ui, &theme, buf, 280.0, "", mono, label);
                                let resp = theme::tip(resp, &theme, &input_tip);
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    confirm_field = Some(field);
                                }
                                if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                                    cancel_edit = true;
                                }
                            } else {
                                let pencil = theme::icon_button(
                                    ui,
                                    &theme,
                                    Icon::Pencil,
                                    theme.text_secondary,
                                );
                                let pencil = theme::tip(pencil, &theme, &edit_tip);
                                if pencil.clicked() {
                                    start_edit = Some(field);
                                }
                                let text = if mono {
                                    theme::mono_value(&theme, &current)
                                } else {
                                    theme::value(&theme, &current)
                                };
                                let value_resp = ui.add(Label::new(text).sense(Sense::click()));
                                let value_resp = theme::tip(value_resp, &theme, &edit_tip);
                                if value_resp.clicked() {
                                    start_edit = Some(field);
                                }
                            }
                        });
                    },
                );
                if let Some(field) = start_edit.take() {
                    self.account_editing = Some(field);
                    self.account_edit_buffer = self.account_form.field(field).to_string();
                }
                if let Some(field) = confirm_field.take() {
                    let value = self.account_edit_buffer.trim().to_string();
                    *self.account_form.field_mut(field) = value;
                    self.account_editing = None;
                    self.account_edit_buffer.clear();
                }
                if cancel_edit {
                    cancel_edit = false;
                    self.account_editing = None;
                    self.account_edit_buffer.clear();
                }
            }
        });

        ui.add_space(12.0);
        let effect = ff_ui::callout(ui, &theme, CalloutKind::Info, ACCOUNT_EFFECT_NOTE);
        theme::tip(
            effect,
            &theme,
            "账号和登录文件保存后，需要重启 Codex 客户端才会用上新值",
        );
    }

    fn save_account_from_form(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let catalog = match &self.catalog {
            Ok(catalog) => catalog.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存账号失败：套餐目录不可用：{e}"), true);
                return;
            }
        };
        let spec = match catalog.lookup(&self.account_form.plan) {
            Ok(spec) => spec.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存账号失败：{e}"), true);
                return;
            }
        };
        let account = self.account_form.to_account(&spec.id);
        if let Err(e) = account.validate() {
            self.set_banner(ctx, format!("保存账号失败：{e}"), true);
            return;
        }
        let (cfg, account_bg) = (self.cfg.clone(), account);
        self.busy = Some(SAVE_BUSY.to_string());
        self.spawn_task(ctx, move || {
            match actions::save_account(&cfg, &account_bg) {
                Ok(backup) => {
                    let backup = backup_text(backup.as_ref());
                    let base = format!("已保存账号（备份：{backup}）；重启 Codex 生效");
                    let (message, is_error) = crate::reload_notice::with_reload_notice(
                        base,
                        actions::notify_server_reload(&cfg),
                    );
                    TaskMessage {
                        message,
                        is_error,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            app.account = Ok(account_bg.clone());
                            app.account_form = AccountForm::from_account(&account_bg);
                            app.account_editing = None;
                            app.account_edit_buffer.clear();
                        })),
                    }
                }
                Err(e) => TaskMessage {
                    message: format!("保存账号失败：{e}"),
                    is_error: true,
                    clears_busy: true,
                    apply: None,
                },
            }
        });
    }

    fn write_auth_from_form(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let dirty = match &self.account {
            Ok(saved) => self.account_form.to_account(&self.account_form.plan) != *saved,
            Err(_) => true,
        };
        if dirty {
            let msg =
                "按已保存的账号写入：账号有未保存的修改，请先点「保存账号」再点「写入登录文件」";
            self.set_banner(ctx, msg, true);
            return;
        }
        let cfg = self.cfg.clone();
        self.busy = Some(AUTH_BUSY.to_string());
        self.spawn_task(ctx, move || match actions::write_auth_json(&cfg) {
            Ok((path, backup)) => {
                let message = format!(
                    "已写入 {}（备份：{}）；重启 Codex 生效",
                    path.display(),
                    backup_text(backup.as_ref())
                );
                TaskMessage {
                    message,
                    is_error: false,
                    clears_busy: true,
                    apply: None,
                }
            }
            Err(e) => TaskMessage {
                message: format!("写入登录文件失败：{e}"),
                is_error: true,
                clears_busy: true,
                apply: None,
            },
        });
    }
}

pub(crate) fn backup_text(backup: Option<&std::path::PathBuf>) -> String {
    match backup {
        Some(path) => path.display().to_string(),
        None => "无（新建文件）".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use codexs_core::plan::{PlanSpec, WindowSpec};

    use crate::actions::plan_window_summary;

    fn spec(id: &str, primary: u64, secondary: Option<u64>) -> PlanSpec {
        let window = |seconds: u64| WindowSpec {
            limit_window_seconds: seconds,
            reset_after_seconds: seconds,
            used_percent: 0.0,
        };
        PlanSpec {
            id: id.to_string(),
            display_name: id.to_string(),
            family: id.to_string(),
            primary: window(primary),
            secondary: secondary.map(window),
        }
    }

    #[test]
    fn plan_window_summary_matches_documented_text() {
        let s = |id, p, sec| plan_window_summary(&spec(id, p, sec));
        assert_eq!(s("pro", 604_800, None), "仅周窗口 7 天");
        assert_eq!(s("plus", 18_000, Some(604_800)), "5 小时 + 周窗口 7 天");
        assert_eq!(s("odd", 3600, None), "仅 1 小时");
        assert_eq!(s("odd2", 90, Some(86_400)), "90 秒 + 24 小时");
    }
}
