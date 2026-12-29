//! 「服务与诊断」页：体检结果（异常行可一键修复）、域名指向、证书与未识别请求；
//! 域名指向/证书/未识别请求三张卡片的环境渲染在 `pages_diag/env.rs`。

mod env;

use std::path::PathBuf;

use codexs_core::config::CodexsConfig;
use codexs_ctl::certificates::CertInitReport;
use codexs_ctl::doctor::CheckStatus;
use egui::{Align, Ui};

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::ff_ui;
use crate::theme::{self, Theme};

pub(crate) use crate::pages_logs::{LogEntry, read_log_tail};

impl crate::app::Diag {
    pub(crate) fn from_env() -> Option<Self> {
        std::env::var("CODEXS_UI_DIAG").ok().map(|_| Self {
            frames: 0,
            start: None,
            ui_start: None,
            ui_total_ms: 0.0,
            poll_ms: 0.0,
            poll_count: 0,
        })
    }
}

/// doctor 检查项原名 → 界面中文项名；未命中的保留原名。
pub(crate) fn doctor_label(name: &str) -> &str {
    match name {
        "配置可加载" => "配置文件",
        "hosts 条目" => "域名指向",
        "证书文件" => "证书文件",
        "server admin /health" => "本地服务",
        "账号档位 vs auth.json" => "账号与登录文件",
        "未建模请求计数" => "未识别请求",
        "数据文件可解析" => "数据文件",
        "Codex config.toml" => "Codex 配置",
        other => other,
    }
}

/// 体检项的二级分类（按原始检查名）；顺序即页面展示顺序，9 项检查必须各出现一次。
const CHECK_CATEGORIES: [(&str, &[&str]); 4] = [
    ("服务与连通", &["server admin /health", "上游连通性"]),
    ("域名与证书", &["hosts 条目", "证书文件"]),
    (
        "配置与数据",
        &["配置可加载", "Codex config.toml", "数据文件可解析"],
    ),
    ("账号与请求", &["账号档位 vs auth.json", "未建模请求计数"]),
];
/// 未登记分类的检查项统一归到这一组（显示在最后）。
const CHECK_OTHER_CATEGORY: &str = "其它检查";

/// 检查项所属的二级分类；未登记的归入 [`CHECK_OTHER_CATEGORY`]。
fn check_category(name: &str) -> &'static str {
    CHECK_CATEGORIES
        .iter()
        .find(|(_, names)| names.contains(&name))
        .map(|(category, _)| *category)
        .unwrap_or(CHECK_OTHER_CATEGORY)
}

/// 按 [`CHECK_CATEGORIES`] 的顺序重排体检项；未登记分类的检查排在最后。
fn order_checks_by_category(
    checks: &[codexs_ctl::doctor::Check],
) -> Vec<(&'static str, &codexs_ctl::doctor::Check)> {
    let mut out = Vec::with_capacity(checks.len());
    let mut categories: Vec<&'static str> = CHECK_CATEGORIES.iter().map(|(c, _)| *c).collect();
    categories.push(CHECK_OTHER_CATEGORY);
    for category in categories {
        for check in checks {
            if check_category(check.name) == category {
                out.push((category, check));
            }
        }
    }
    out
}

fn plain_row(ui: &mut Ui, theme: &Theme, label: &str, desc: &str) {
    theme::row(ui, theme, label, desc, None, 0.0, |_| ());
}

/// 体检结果卡片右上角的汇总徽章：正在检查 sky / 异常 cutaway / 注意 hold / 正常 landed。
pub(crate) fn diag_summary_badge(
    stale: bool,
    pass: usize,
    warn: usize,
    fail: usize,
) -> (String, egui::Color32) {
    if stale {
        ("正在检查…".to_string(), theme::ff::SKY)
    } else if fail > 0 {
        (format!("{fail} 项异常"), theme::ff::CUTAWAY)
    } else if warn > 0 {
        (format!("{warn} 项注意"), theme::ff::HOLD)
    } else {
        (format!("{pass} 项正常"), theme::ff::LANDED)
    }
}

/// 体检行右侧的修复动作；`(检查名, 状态) -> Option<FixAction>` 是纯函数，便于单测。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixAction {
    SyncAuth,
    StartServer,
    EnsureHosts,
    RegenCerts,
    ViewUnmodeled,
}

impl FixAction {
    fn label(self) -> &'static str {
        match self {
            Self::SyncAuth => "同步登录文件",
            Self::StartServer => "启动服务",
            Self::EnsureHosts => "自动补齐",
            Self::RegenCerts => "重新生成证书",
            Self::ViewUnmodeled => "查看",
        }
    }

    fn is_primary(self) -> bool {
        !matches!(self, Self::ViewUnmodeled)
    }

    fn tip(self) -> &'static str {
        match self {
            Self::SyncAuth => {
                "按当前账号重新写入 Codex 登录文件 auth.json（先自动备份），修好后自动重新体检"
            }
            Self::StartServer => "启动 Codexs 本地服务（后台运行），修好后自动重新体检",
            Self::EnsureHosts => {
                "把缺少的域名指向追加写入 hosts 文件（先自动备份；写入 hosts 需要管理员权限），修好后自动重新体检"
            }
            Self::RegenCerts => {
                "缺少本地 CA 时先生成仅用于开发环境的本地 CA，再按配置签发或重签 chatgpt 与 ab 服务证书；已有文件先备份，修好后自动重新体检"
            }
            Self::ViewUnmodeled => "跳到下方「未识别请求」分组查看具体请求",
        }
    }

    fn right_width(self) -> f32 {
        match self {
            Self::ViewUnmodeled => 120.0,
            _ => 180.0,
        }
    }
}

fn fix_action(name: &str, status: CheckStatus) -> Option<FixAction> {
    if status == CheckStatus::Pass {
        return None;
    }
    match name {
        "账号档位 vs auth.json" => Some(FixAction::SyncAuth),
        "server admin /health" => Some(FixAction::StartServer),
        "hosts 条目" => Some(FixAction::EnsureHosts),
        "证书文件" => Some(FixAction::RegenCerts),
        "未建模请求计数" => Some(FixAction::ViewUnmodeled),
        _ => None,
    }
}

impl App {
    /// 页头操作栏：次按钮「重新体检」。
    pub(crate) fn diagnostics_actions(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let stale = self.doctor_stale || self.doctor_checks.is_none();
        let rerun_tip = if stale {
            "正在检查，请稍候…"
        } else {
            "重新运行全部体检项（配置、域名指向、证书、本地服务、账号、数据文件）；只读，不改任何文件"
        };
        let kind = theme::ButtonKind::Secondary;
        if theme::header_button(ui, &theme, "重新体检", kind, !stale, rerun_tip) {
            self.diag_announce = true;
            self.unmodeled_dirty = true;
            self.last_poll = f64::NEG_INFINITY;
            self.spawn_diagnostics_refresh(&ctx);
        }
    }

    /// 执行体检行里的修复动作：后台跑同款 CLI 函数，完成后刷新诊断并弹横幅。
    fn run_fix(&mut self, ctx: &egui::Context, action: FixAction) {
        if self.busy.is_some() || action == FixAction::ViewUnmodeled {
            return;
        }
        self.busy = Some(action.label().to_string());
        if action == FixAction::EnsureHosts {
            self.hosts_inflight = true;
        }
        let ctx_bg = ctx.clone();
        match action {
            FixAction::ViewUnmodeled => {}
            FixAction::SyncAuth => {
                let cfg = self.cfg.clone();
                self.spawn_task(ctx, move || {
                    let (message, is_error, ok) = match actions::write_auth_json(&cfg) {
                        Ok((path, backup)) => (
                            format!(
                                "已同步登录文件 {}（备份：{}）；重启 Codex 生效",
                                actions::display_path(&path),
                                backup_text(backup.as_ref())
                            ),
                            false,
                            true,
                        ),
                        Err(e) => (format!("同步登录文件失败：{e}"), true, false),
                    };
                    fix_task_message(message, is_error, ok, action, ctx_bg)
                });
            }
            FixAction::StartServer => {
                let cfg = self.cfg.clone();
                let config_path = self.config_path.clone();
                self.spawn_task(ctx, move || {
                    let (message, is_error, ok) = match codexs_ctl::server::cmd_server(
                        &config_path,
                        &cfg,
                        codexs_ctl::ServerCmd::Start,
                    ) {
                        Ok(0) => ("已启动本地服务".to_string(), false, true),
                        Ok(code) => (format!("启动服务失败：退出码 {code}"), true, false),
                        Err(e) => (format!("启动服务失败：{e}"), true, false),
                    };
                    fix_task_message(message, is_error, ok, action, ctx_bg)
                });
            }
            FixAction::EnsureHosts => {
                let cfg = self.cfg.clone();
                self.spawn_task(ctx, move || {
                    let (message, is_error, ok) = match actions::ensure_hosts(&cfg) {
                        Ok(result) if result.added.is_empty() => {
                            ("域名指向已齐全，无需改动".to_string(), false, true)
                        }
                        Ok(result) => {
                            let count = result.added.len();
                            let backup = backup_text(result.backup.as_ref());
                            (
                                format!("已补齐 {count} 条域名指向（备份：{backup}）"),
                                false,
                                true,
                            )
                        }
                        Err(e) => (format!("补齐域名指向失败：{e}"), true, false),
                    };
                    fix_task_message(message, is_error, ok, action, ctx_bg)
                });
            }
            FixAction::RegenCerts => {
                let cfg = self.cfg.clone();
                self.spawn_task(ctx, move || {
                    let (message, is_error, ok) = match regen_certs(&cfg) {
                        Ok(message) => (message, false, true),
                        Err(e) => (format!("初始化或重新生成证书失败：{e}"), true, false),
                    };
                    fix_task_message(message, is_error, ok, action, ctx_bg)
                });
            }
        }
    }

    pub(crate) fn show_diagnostics(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let stale = self.doctor_stale || self.doctor_checks.is_none();
        let counts = self
            .doctor_checks
            .as_deref()
            .map(count_checks)
            .unwrap_or_default();
        let (pass, warn, fail) = counts;
        let badge = diag_summary_badge(stale, pass, warn, fail);
        let mut pending_fix: Option<FixAction> = None;
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::Shield,
            "体检结果",
            Some((badge.0.as_str(), badge.1)),
            |ui| {
                if stale {
                    plain_row(
                        ui,
                        &theme,
                        "正在检查…",
                        "正在检查配置文件、域名指向、证书和本地服务，稍等片刻",
                    );
                } else if let Some(checks) = &self.doctor_checks {
                    let busy = self.busy.clone();
                    let mut current_category = "";
                    for (category, check) in order_checks_by_category(checks) {
                        if category != current_category {
                            theme::subsection_header(ui, &theme, category);
                            current_category = category;
                        }
                        let (color, label, badge_base) = match check.status {
                            CheckStatus::Pass => (
                                theme::ff::LANDED,
                                "正常",
                                "正常：这一项检查通过，不需要处理",
                            ),
                            CheckStatus::Warn => (
                                theme::ff::HOLD,
                                "注意",
                                "注意：这一项有小问题，通常不影响使用；按左侧说明处理",
                            ),
                            CheckStatus::Fail => (
                                theme::ff::CUTAWAY,
                                "异常",
                                "异常：这一项没通过，可能导致 Codex 无法正常连接；按左侧说明或右侧按钮处理",
                            ),
                        };
                        let name = doctor_label(check.name);
                        let plain = plain_check_detail(check.name, check.status);
                        let desc = if plain.is_empty() {
                            check.detail.as_str()
                        } else {
                            plain
                        };
                        let action = fix_action(check.name, check.status);
                        let unfixable = if check.status != CheckStatus::Pass && action.is_none() {
                            "\n这一项无法自动修复，请按左侧说明检查对应文件"
                        } else {
                            ""
                        };
                        let badge_tip =
                            format!("{badge_base}\n技术细节：{}{unfixable}", check.detail);
                        let left_tip = format!("{name}：{desc}{unfixable}");
                        let right_w = action.map_or(72.0, FixAction::right_width);
                        let busy_label = busy.as_deref();
                        theme::row_tip(ui, &theme, name, desc, None, &left_tip, right_w, |ui| {
                            let badge = theme::badge(ui, &theme, label, color);
                            theme::tip(badge, &theme, &badge_tip);
                            if let Some(action) = action {
                                ui.add_space(8.0);
                                let busy_here = busy_label == Some(action.label());
                                let enabled =
                                    action == FixAction::ViewUnmodeled || busy_label.is_none();
                                let text = if busy_here {
                                    "修复中…"
                                } else {
                                    action.label()
                                };
                                let kind = if action.is_primary() {
                                    theme::ButtonKind::Primary
                                } else {
                                    theme::ButtonKind::Secondary
                                };
                                let resp = ui
                                    .add_enabled_ui(enabled, |ui| {
                                        theme::button(ui, &theme, text, kind)
                                    })
                                    .inner;
                                let resp = theme::tip(resp, &theme, action.tip());
                                if resp.clicked() {
                                    pending_fix = Some(action);
                                }
                            }
                        });
                    }
                }
            },
        );
        let mut scroll_to_unmodeled = false;
        if let Some(action) = pending_fix {
            match action {
                FixAction::ViewUnmodeled => scroll_to_unmodeled = true,
                other => self.run_fix(&ctx, other),
            }
        }

        self.show_hosts_card(ui, &theme, &ctx);
        self.show_certs_card(ui, &theme);
        let unmodeled_card = ui.scope(|ui| self.show_unmodeled_card(ui, &theme, &ctx));
        if scroll_to_unmodeled {
            unmodeled_card.response.scroll_to_me(Some(Align::TOP));
        }
    }
}

fn fix_task_message(
    message: String,
    is_error: bool,
    ok: bool,
    action: FixAction,
    ctx: egui::Context,
) -> TaskMessage {
    TaskMessage {
        message,
        is_error,
        clears_busy: true,
        apply: Some(Box::new(move |app: &mut App| {
            if action == FixAction::EnsureHosts {
                app.hosts_inflight = false;
            }
            if ok {
                app.unmodeled_dirty = true;
                app.last_poll = f64::NEG_INFINITY;
                app.spawn_diagnostics_refresh(&ctx);
            }
        })),
    }
}

/// 初始化或重签本地证书：缺少 CA 时先创建，已有 CA 时按配置校验并重签叶子证书。
fn regen_certs(cfg: &CodexsConfig) -> Result<String, String> {
    codexs_ctl::certificates::ensure_or_init(cfg, false)
        .map(|report| cert_report_message(&report))
        .map_err(|e| e.to_string())
}

/// 把共享证书初始化报告转换为诊断页横幅文案。
fn cert_report_message(report: &CertInitReport) -> String {
    let leaves: Vec<&str> = report
        .leaves_generated
        .iter()
        .map(String::as_str)
        .filter(|label| !label.trim().is_empty())
        .collect();
    let mut message = if report.ca_generated {
        if leaves.is_empty() {
            "已初始化本地 CA（私钥仅用于本地开发，请勿分发）".to_string()
        } else {
            format!(
                "已初始化本地 CA 与证书：{}（私钥仅用于本地开发，请勿分发）",
                leaves.join("、")
            )
        }
    } else if leaves.is_empty() {
        "证书已符合要求，无需重新生成".to_string()
    } else {
        format!("已重新生成证书：{}", leaves.join("、"))
    };
    if !report.backups.is_empty() {
        let backups: Vec<String> = report
            .backups
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        message.push_str(&format!("；备份：{}", backups.join("、")));
    }
    message
}

pub(crate) fn backup_text(backup: Option<&PathBuf>) -> String {
    match backup {
        Some(path) => path.display().to_string(),
        None => "无（新建文件）".to_string(),
    }
}

/// 体检项的白话说明（按原始检查名 + 状态）：是什么 + 对你有什么影响；未命中的返回空串，由调用方回退到原始 detail。
fn plain_check_detail(name: &str, status: CheckStatus) -> &'static str {
    use CheckStatus::Pass;
    match (name, status) {
        ("配置可加载", Pass) => "Codexs 的配置文件读取正常",
        ("配置可加载", _) => "Codexs 的配置文件读不出来，请检查文件是否被改坏",
        ("hosts 条目", Pass) => "Codex 的域名已指向 Codexs，请求会被接管",
        ("hosts 条目", _) => {
            "有域名没指向 Codexs，Codex 会连到官方或连不上（点「自动补齐」修复）"
        }
        ("证书文件", Pass) => "HTTPS 证书有效，Codex 可以正常建立连接",
        ("证书文件", _) => {
            "证书缺失或已过期，Codex 会报证书错误（点「重新生成证书」初始化本地 CA 并修复）"
        }
        ("server admin /health", Pass) => "Codexs 本地服务正在运行",
        ("server admin /health", _) => {
            "Codexs 本地服务没有运行，Codex 现在连不上（点「启动服务」修复）"
        }
        ("账号档位 vs auth.json", Pass) => "账号信息和登录文件一致",
        ("账号档位 vs auth.json", _) => {
            "账号信息和登录文件对不上，Codex 会显示成旧账号（点「同步登录文件」修复）"
        }
        ("未建模请求计数", Pass) => "没有 Codex 发出的未知请求",
        ("未建模请求计数", _) => {
            "有请求 Codexs 不认识，Codex 里可能显示报错；下方列出了具体请求"
        }
        ("数据文件可解析", Pass) => "账号、设置、模型目录等数据文件都能正常读取",
        ("数据文件可解析", _) => "有数据文件损坏或缺失，相关页面会读不到数据",
        ("Codex config.toml", Pass) => "Codex 客户端配置文件能正常读取",
        ("Codex config.toml", _) => "Codex 客户端配置文件读不出来，请检查是否被改坏",
        _ => "",
    }
}

pub(crate) fn count_checks(checks: &[codexs_ctl::doctor::Check]) -> (usize, usize, usize) {
    let mut pass = 0;
    let mut warn = 0;
    let mut fail = 0;
    for check in checks {
        match check.status {
            CheckStatus::Pass => pass += 1,
            CheckStatus::Warn => warn += 1,
            CheckStatus::Fail => fail += 1,
        }
    }
    (pass, warn, fail)
}

#[cfg(test)]
#[path = "pages_diag_tests.rs"]
mod tests;
