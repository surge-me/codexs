//! 应用状态、轮询、横幅与后台任务（侧栏与内容区外壳在 `shell.rs`）。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::plan::PlanCatalog;
use codexs_core::statsig::StatsigSnapshot;
use codexs_ctl::doctor::Check;
use egui::Ui;

use crate::actions::{
    self, CertSummary, CodexForm, Health, HostsStatus, LogEntry, SettingRow, UnmodeledData,
};
use crate::pages::{AccountField, AccountForm};
use crate::pages_diag::count_checks;
use crate::theme::Theme;

pub use crate::nav::Page;

#[derive(Debug, Clone)]
pub struct Banner {
    pub text: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

pub type TaskApply = Box<dyn FnOnce(&mut App) + Send>;

/// 后台任务回传：`apply` 在主线程应用到 [`App`]；空 `message` 不弹横幅（静默加载）。
pub struct TaskMessage {
    pub message: String,
    pub is_error: bool,
    pub clears_busy: bool,
    pub apply: Option<TaskApply>,
}

impl TaskMessage {
    fn apply(message: String, is_error: bool, f: impl FnOnce(&mut App) + Send + 'static) -> Self {
        Self {
            message,
            is_error,
            clears_busy: false,
            apply: Some(Box::new(f)),
        }
    }

    pub(crate) fn silent(apply: impl FnOnce(&mut App) + Send + 'static) -> Self {
        Self::apply(String::new(), false, apply)
    }
}

pub struct Diag {
    pub(crate) frames: u32,
    pub(crate) start: Option<Instant>,
    pub(crate) ui_start: Option<Instant>,
    pub(crate) ui_total_ms: f64,
    pub(crate) poll_ms: f64,
    pub(crate) poll_count: u32,
}

pub struct App {
    pub(crate) config_path: PathBuf,
    pub(crate) cfg: CodexsConfig,
    pub(crate) theme: Theme,
    pub(crate) page: Page,
    pub(crate) nav_search: String,
    pub(crate) banner: Option<Banner>,
    pub(crate) health: Option<Health>,
    pub(crate) last_poll: f64,
    pub(crate) health_inflight: bool,
    pub(crate) lifecycle_exiting: Arc<AtomicBool>,
    pub(crate) busy: Option<String>,
    pub(crate) account: Result<Account, String>,
    pub(crate) catalog: Result<PlanCatalog, String>,
    pub(crate) account_form: AccountForm,
    pub(crate) account_editing: Option<AccountField>,
    pub(crate) account_edit_buffer: String,
    pub(crate) routes_count: Result<usize, String>,
    pub(crate) snapshot: Option<Result<Arc<StatsigSnapshot>, String>>,
    pub(crate) pending_gate: Option<String>,
    pub(crate) pending_switch: Option<String>,
    pub(crate) lab: crate::pages_lab::LabState,
    pub(crate) enhance: crate::pages_enhance::EnhanceState,
    pub(crate) skydive: crate::pages_skydive::SkydiveState,
    pub(crate) mode: crate::pages_mode::ModeUiState,
    pub(crate) gate_search: String,
    pub(crate) server_switches: Option<Result<Vec<bool>, String>>,
    pub(crate) settings_rows: Result<Vec<SettingRow>, String>,
    pub(crate) settings_baseline: Vec<SettingRow>,
    pub(crate) settings_dirty: bool,
    pub(crate) settings_error: Option<String>,
    pub(crate) new_setting_key: String,
    pub(crate) new_setting_value: String,
    pub(crate) codex_form: Result<CodexForm, String>,
    pub(crate) models_top: Result<actions::ModelsTop, String>,
    pub(crate) providers: Result<Vec<actions::ProviderForm>, String>,
    pub(crate) provider_form: Option<actions::ProviderForm>,
    pub(crate) provider_confirm_delete: Option<String>,
    pub(crate) model_catalog: Vec<actions::ModelOption>,
    pub(crate) services_form: Result<actions::ServicesForm, String>,
    /// 各表单加载时的基线：保存时只写相对基线有变化的字段。
    pub(crate) baselines: crate::merge::Baselines,
    /// 本次会话里被切到「其他家的接口」的服务键（如 `prediction`）；与主模型原生开关无关。
    pub(crate) svc_custom: std::collections::HashSet<String>,
    pub(crate) doctor_checks: Option<Vec<Check>>,
    pub(crate) doctor_stale: bool,
    pub(crate) doctor_inflight: bool,
    pub(crate) diag_announce: bool,
    pub(crate) hosts: HostsStatus,
    pub(crate) certs: Vec<CertSummary>,
    pub(crate) hosts_inflight: bool,
    pub(crate) unmodeled: Option<Result<UnmodeledData, String>>,
    pub(crate) unmodeled_dirty: bool,
    pub(crate) unmodeled_inflight: bool,
    pub(crate) logs: Option<Result<Vec<LogEntry>, String>>,
    pub(crate) logs_only_problem: bool,
    pub(crate) action_tx: Sender<TaskMessage>,
    pub(crate) action_rx: Receiver<TaskMessage>,
    pub(crate) smoke: Option<crate::Smoke>,
    pub(crate) diag: Option<Diag>,
    pub(crate) mini: bool,
    pub(crate) tray: Option<crate::tray::TrayHandle>,
    pub(crate) instance: Option<crate::tray::InstanceGuard>,
    pub(crate) quitting: bool,
    pub(crate) last_show_poll: Instant,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config_path: PathBuf,
        cfg: CodexsConfig,
        theme: Theme,
        page: Page,
        smoke: Option<crate::Smoke>,
        instance: Option<crate::tray::InstanceGuard>,
    ) -> Self {
        let new_t0 = Instant::now();
        theme.apply(&cc.egui_ctx);
        let account = actions::load_account(&cfg);
        let catalog = actions::load_catalog(&cfg);
        let account_form = account
            .as_ref()
            .map(AccountForm::from_account)
            .unwrap_or_default();
        let routes_count = actions::count_routes(&cfg);
        let (settings_rows, settings_error) =
            match actions::load_setting_rows(&cfg.data.user_settings) {
                Ok(rows) => (Ok(rows), None),
                Err(e) => (Ok(Vec::new()), Some(e)),
            };
        let codex_form = actions::load_codex_form(&cfg);
        let models_top = actions::load_models_top(&cfg);
        let providers =
            actions::read_codex_text(&cfg).and_then(|text| actions::load_providers(&text));
        let model_catalog = actions::load_model_catalog(&cfg);
        let services_form = actions::load_services_form(&cfg.data.services);
        let hosts = actions::load_hosts_status(&cfg);
        let certs = actions::load_certs(&cfg);
        let mut mode = crate::pages_mode::ModeUiState::default();
        mode.refresh(&cfg);
        let (action_tx, action_rx) = mpsc::channel();
        let unmodeled_dirty = page == Page::Diagnostics;
        let lifecycle = crate::lifecycle::enabled(smoke.is_some());
        let lifecycle_exiting = Arc::new(AtomicBool::new(false));
        let (tx, ctx_bg) = (action_tx.clone(), cc.egui_ctx.clone());
        let (cfg_bg, path_bg) = (cfg.clone(), config_path.clone());
        let exiting_bg = lifecycle_exiting.clone();
        std::thread::spawn(move || {
            if lifecycle {
                let message = crate::lifecycle::run_startup(&path_bg, &cfg_bg, &exiting_bg);
                let _ = tx.send(message);
                ctx_bg.request_repaint();
            }
            let snapshot = actions::load_snapshot(&cfg_bg).map(Arc::new);
            let _ = tx.send(TaskMessage::silent(move |app| {
                app.snapshot = Some(snapshot)
            }));
            ctx_bg.request_repaint();
            let checks = actions::run_doctor(&path_bg, &cfg_bg);
            let _ = tx.send(TaskMessage::silent(move |app| {
                app.doctor_checks = Some(checks);
                app.doctor_stale = false;
                app.doctor_inflight = false;
            }));
            ctx_bg.request_repaint();
            let logs = actions::read_log_tail(&cfg_bg.log.file, 200);
            let _ = tx.send(TaskMessage::silent(move |app| app.logs = Some(logs)));
            ctx_bg.request_repaint();
            let switches = crate::pages_features::load_server_switches(&cfg_bg);
            let _ = tx.send(TaskMessage::silent(move |app| {
                app.server_switches = Some(switches)
            }));
            ctx_bg.request_repaint();
        });
        if std::env::var("CODEXS_UI_DIAG").is_ok() {
            eprintln!(
                "DIAG App::new took {:.1} ms",
                new_t0.elapsed().as_secs_f64() * 1000.0
            );
        }
        let tray = if smoke.is_some() {
            None
        } else {
            crate::tray::create_tray()
        };
        let baselines = crate::merge::Baselines {
            codex_form: codex_form.clone().unwrap_or_default(),
            models_top: models_top.clone().unwrap_or_default(),
            services_form: services_form.clone().unwrap_or_default(),
        };
        Self {
            config_path,
            cfg,
            theme,
            page,
            nav_search: String::new(),
            banner: None,
            health: None,
            last_poll: f64::NEG_INFINITY,
            health_inflight: false,
            lifecycle_exiting,
            busy: crate::lifecycle::initial_busy(smoke.is_some()),
            account,
            catalog,
            account_form,
            account_editing: None,
            account_edit_buffer: String::new(),
            routes_count,
            snapshot: None,
            pending_gate: None,
            pending_switch: None,
            lab: Default::default(),
            enhance: Default::default(),
            skydive: Default::default(),
            mode,
            gate_search: String::new(),
            server_switches: None,
            settings_baseline: settings_rows.clone().unwrap_or_default(),
            settings_dirty: false,
            settings_rows,
            settings_error,
            new_setting_key: String::new(),
            new_setting_value: String::new(),
            codex_form,
            models_top,
            providers,
            provider_form: None,
            provider_confirm_delete: None,
            model_catalog,
            services_form,
            baselines,
            svc_custom: std::collections::HashSet::new(),
            doctor_checks: None,
            doctor_stale: true,
            doctor_inflight: true,
            diag_announce: false,
            hosts,
            certs,
            hosts_inflight: false,
            unmodeled: None,
            unmodeled_dirty,
            unmodeled_inflight: false,
            logs: None,
            logs_only_problem: false,
            action_tx,
            action_rx,
            smoke,
            diag: Diag::from_env(),
            mini: false,
            tray,
            instance,
            quitting: false,
            last_show_poll: Instant::now(),
        }
    }

    pub(crate) fn set_banner(
        &mut self,
        _ctx: &egui::Context,
        text: impl Into<String>,
        is_error: bool,
    ) {
        let expires_at = Instant::now() + Duration::from_secs(4);
        let text = text.into();
        self.banner = Some(Banner {
            text,
            is_error,
            expires_at,
        });
    }

    /// 后台任务：在线程里执行 `f`，结果经通道回到 `logic()` 应用并重绘。
    pub(crate) fn spawn_task(
        &mut self,
        ctx: &egui::Context,
        f: impl FnOnce() -> TaskMessage + Send + 'static,
    ) {
        let tx = self.action_tx.clone();
        let ctx_bg = ctx.clone();
        std::thread::spawn(move || {
            let message = f();
            let _ = tx.send(message);
            ctx_bg.request_repaint();
        });
        ctx.request_repaint();
    }

    /// 后台刷新体检、域名指向与证书；`diag_announce` 为真时完成后弹体检结果横幅。
    pub(crate) fn spawn_diagnostics_refresh(&mut self, ctx: &egui::Context) {
        let announce = std::mem::take(&mut self.diag_announce);
        if self.doctor_inflight {
            return;
        }
        self.doctor_inflight = true;
        self.doctor_stale = true;
        let (config_path, cfg) = (self.config_path.clone(), self.cfg.clone());
        self.spawn_task(ctx, move || {
            let checks = actions::run_doctor(&config_path, &cfg);
            let (hosts, certs) = (actions::load_hosts_status(&cfg), actions::load_certs(&cfg));
            let (message, is_error) = if announce {
                let (p, w, f) = count_checks(&checks);
                (
                    format!("体检完成：{p} 项正常 · {w} 项注意 · {f} 项异常"),
                    f > 0,
                )
            } else {
                (String::new(), false)
            };
            TaskMessage::apply(message, is_error, move |app| {
                app.doctor_checks = Some(checks);
                app.hosts = hosts;
                app.certs = certs;
                app.doctor_stale = false;
                app.doctor_inflight = false;
            })
        });
    }

    pub(crate) fn spawn_logs_load(&mut self, ctx: &egui::Context) {
        self.logs = None;
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let result = actions::read_log_tail(&cfg.log.file, 200);
            TaskMessage::silent(move |app| app.logs = Some(result))
        });
    }

    pub(crate) fn spawn_server_switches_load(&mut self, ctx: &egui::Context) {
        self.server_switches = None;
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let result = crate::pages_features::load_server_switches(&cfg);
            TaskMessage::silent(move |app| app.server_switches = Some(result))
        });
    }

    fn spawn_unmodeled_fetch(&mut self, ctx: &egui::Context) {
        self.unmodeled = None;
        self.unmodeled_inflight = true;
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let result = actions::fetch_unmodeled(&cfg);
            TaskMessage::silent(move |app| {
                app.unmodeled = Some(result);
                app.unmodeled_inflight = false;
            })
        });
    }

    pub(crate) fn set_page(&mut self, ctx: &egui::Context, page: Page) {
        if self.page == page {
            return;
        }
        self.page = page;
        self.account_editing = None;
        if page != Page::Mode {
            self.mode.confirm = None;
        }
        let page_t0 = Instant::now();
        match page {
            Page::Logs => self.spawn_logs_load(ctx),
            Page::Mode => {
                self.mode.refresh(&self.cfg);
                self.hosts = actions::load_hosts_status(&self.cfg);
            }
            Page::Features => {
                self.spawn_server_switches_load(ctx);
                self.spawn_snapshot_load(ctx);
            }
            Page::Models => self.spawn_snapshot_load(ctx),
            Page::Lab => self.spawn_lab_load(ctx),
            Page::Personalization | Page::Continuity => self.spawn_enhance_load(ctx),
            Page::Skydive => self.spawn_skydive_load(ctx),
            Page::Settings => self.spawn_settings_load(ctx),
            Page::Diagnostics => {
                self.unmodeled_dirty = true;
                self.spawn_diagnostics_refresh(ctx);
            }
            _ => {}
        }
        if self.diag.is_some() {
            eprintln!(
                "DIAG set_page({page:?}) took {:.1} ms",
                page_t0.elapsed().as_secs_f64() * 1000.0
            );
        }
        ctx.request_repaint();
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if self.smoke.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
        let now = ctx.input(|i| i.time);
        let expired = self
            .banner
            .as_ref()
            .is_some_and(|b| Instant::now() >= b.expires_at);
        if expired {
            self.banner = None;
        }
        let viewport = ctx.input(|i| i.viewport().clone());
        // 获得焦点或可见时轮询；自检截图时窗口通常在后台，也要轮询以反映真实服务状态。
        let active = self.smoke.is_some()
            || viewport.focused.unwrap_or(true)
            || viewport.visible().unwrap_or(true);
        crate::health::poll_tick(self, ctx, active, now);
        if self.page == Page::Diagnostics
            && self.unmodeled_dirty
            && self.busy.is_none()
            && !self.unmodeled_inflight
            && self.health.is_some()
        {
            self.unmodeled_dirty = false;
            self.spawn_unmodeled_fetch(ctx);
        }
        self.lab_tick(ctx);
        self.enhance_tick(ctx);
        self.skydive_tick(ctx);
        let delay = if self.banner.is_some() {
            0.1
        } else if self.busy.is_some() {
            0.2
        } else {
            1.0
        };
        ctx.request_repaint_after(Duration::from_secs_f32(delay));
    }

    pub(crate) fn spawn_server_action(&mut self, ctx: &egui::Context, cmd: codexs_ctl::ServerCmd) {
        if self.busy.is_some() {
            return;
        }
        let label = match &cmd {
            codexs_ctl::ServerCmd::Start => "启动",
            codexs_ctl::ServerCmd::Stop => "停止",
            codexs_ctl::ServerCmd::Restart => "重启",
            codexs_ctl::ServerCmd::Status => "状态",
            codexs_ctl::ServerCmd::Reload => "重载配置",
        };
        self.busy = Some(label.to_string());
        let cfg = self.cfg.clone();
        let config_path = self.config_path.clone();
        let tx = self.action_tx.clone();
        let ctx_bg = ctx.clone();
        let label = label.to_string();
        let exiting = self.lifecycle_exiting.clone();
        std::thread::spawn(move || {
            let outcome = crate::lifecycle::run_server_action(&config_path, &cfg, cmd, &exiting);
            let (message, is_error) = match outcome {
                Ok(0) => (format!("{label}：成功"), false),
                Ok(code) => (format!("{label}：退出码 {code}"), true),
                Err(e) => (format!("{label} 失败：{e}"), true),
            };
            let _ = tx.send(TaskMessage {
                message,
                is_error,
                clears_busy: true,
                apply: None,
            });
            ctx_bg.request_repaint();
        });
        ctx.request_repaint();
    }

    fn drive_smoke(&mut self, ctx: &egui::Context) {
        let ready = self.smoke_ready();
        let Some(smoke) = &mut self.smoke else {
            return;
        };
        if !ready {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
            return;
        }
        if let Some(result) = smoke.tick(ctx) {
            match result {
                Ok(()) => {
                    println!("codexs-ui: 截图已写入 {}", smoke.output.display());
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("codexs-ui: 截图失败：{e}");
                    std::process::exit(1);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::run_diag(self, ctx, frame);
        while let Ok(result) = self.action_rx.try_recv() {
            if result.clears_busy {
                self.busy = None;
                self.last_poll = f64::NEG_INFINITY;
            }
            if let Some(apply) = result.apply {
                apply(self);
            }
            if !result.message.is_empty() {
                self.set_banner(ctx, result.message, result.is_error);
            }
        }
        self.tick(ctx);
        crate::tray::desktop_logic(self, ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(d) = &mut self.diag {
            d.ui_start = Some(Instant::now());
        }
        if self.mini {
            crate::mini::show_mini(self, ui);
        } else {
            self.show_sidebar(ui);
            self.show_content(ui);
        }
        self.drive_smoke(ui.ctx());
        if let Some(d) = &mut self.diag {
            if let Some(s) = d.ui_start.take() {
                d.ui_total_ms += s.elapsed().as_secs_f64() * 1000.0;
            }
        }
    }
}

/// 侧栏底部显示的配置路径缩写：只保留最后两段。
pub(crate) fn short_config_path(path: &std::path::Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let len = parts.len();
    match len {
        0 => path.display().to_string(),
        1 => parts[0].clone(),
        _ => format!("{}/{}", parts[len - 2], parts[len - 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_config_path_keeps_last_two_segments() {
        let p = std::path::Path::new;
        assert_eq!(
            short_config_path(p("config/codexs.toml")),
            "config/codexs.toml"
        );
        assert_eq!(short_config_path(p("/a/b/c/codexs.toml")), "c/codexs.toml");
        assert_eq!(short_config_path(p("codexs.toml")), "codexs.toml");
    }

    #[test]
    fn account_form_converts_both_ways() {
        let json = r#"{"account_id":"acct-1","user_id":"user-1","account_user_id":"acct-user-1","email":"u@example.test","plan_type":"pro","structure":"personal","name":"Test"}"#;
        let account: Account = serde_json::from_str(json).expect("应能构造测试账号");
        let form = AccountForm::from_account(&account);
        assert_eq!(form.plan, "pro");
        assert_eq!(form.to_account("pro"), account);
        let mut edited = form.clone();
        edited.email = "  new@example.test ".to_string();
        assert_eq!(edited.to_account("plus").email, "new@example.test");
        assert_eq!(edited.to_account("plus").plan_type, "plus");
    }
}
