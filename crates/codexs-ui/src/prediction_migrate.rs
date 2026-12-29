//! 输入框预测：旧线程提供方迁移（magpie -> openai）按钮与结果横幅。
//!
//! 只在默认提供方为 `openai`（或未设置，等价默认 openai）时显示按钮；其它提供方显示一行
//! 弱提示。点击后在后台线程调用 [`codexs_ctl::threads::migrate_thread_provider`]（先备份再
//! 迁移 state_5.sqlite 与桌面线程目录 sqlite/codex.db），避免状态库/目录被占用时卡住界面；
//! 结果在后续帧取回并用 `App::set_banner` 报告（含警告）。

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use codexs_ctl::threads::MigrateReport;
use eframe::egui::{Context, Label, Ui};

use crate::app::App;
use crate::theme;

/// 可迁移时显示的按钮文案。
pub(crate) const MIGRATE_BUTTON_LABEL: &str = "迁移旧线程到 openai（先备份）";
/// 默认提供方不是 openai 时的弱提示。
pub(crate) const OTHER_PROVIDER_HINT: &str = "默认提供方改成 openai 后再迁移旧线程";
/// 默认提供方不是 openai 时补充：其它旧提供方可用 CLI `--from` 迁移（UI 按钮固定 magpie→openai）。
pub(crate) const OTHER_PROVIDER_CLI_HINT: &str =
    "其它旧提供方可用 `codexs threads migrate-provider --from <旧提供方> --to openai` 迁移";
/// 按钮悬停说明。
pub(crate) const MIGRATE_TOOLTIP: &str = "先备份 state_5.sqlite 与桌面线程目录 sqlite/codex.db，再同步迁移旧线程并递增 catalog_revision；已加载进运行中 Codex 的线程需重启 Codex 后重跑一次";
/// 无需迁移时的横幅文案。
pub(crate) const NOOP_MESSAGE: &str = "无需迁移（0 条）";
/// 后台迁移进行中的提示文案。
pub(crate) const PENDING_MESSAGE: &str = "正在迁移旧线程（先备份）…";
/// 后台迁移线程异常退出的横幅文案。
pub(crate) const WORKER_GONE_MESSAGE: &str =
    "迁移线程异常退出，请重试或改用 `codexs threads migrate-provider`";
/// 迁移槽不可用（锁中毒）时的横幅文案。
pub(crate) const SLOT_UNAVAILABLE_MESSAGE: &str =
    "迁移状态不可用，请改用 `codexs threads migrate-provider`";
/// 迁移来源提供方与目标提供方。
pub(crate) const FROM_PROVIDER: &str = "magpie";
pub(crate) const TO_PROVIDER: &str = "openai";
/// 轮询后台结果的间隔。
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 后台迁移线程的接收端（同一时刻只允许一次迁移）。
static PENDING: Mutex<Option<Receiver<Result<MigrateReport, String>>>> = Mutex::new(None);

/// 迁移行显示哪种控件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MigrateAction {
    Button,
    Hint,
}

/// 后台迁移槽一次轮询的结果。
#[derive(Debug)]
enum PendingPoll {
    Idle,
    Running,
    Done(Box<Result<MigrateReport, String>>),
    Gone,
}

/// 纯逻辑：按 `config.toml` 的 `model_provider` 决定显示迁移按钮还是弱提示。
pub(crate) fn migrate_action(provider: Option<&str>) -> MigrateAction {
    match provider.map(str::trim) {
        Some("") | Some(TO_PROVIDER) => MigrateAction::Button,
        _ => MigrateAction::Hint,
    }
}

/// 非 openai 默认提供方时，`OTHER_PROVIDER_HINT` 行的悬停说明（含 CLI `--from` 迁移命令）。
pub(crate) fn other_provider_tip() -> String {
    format!(
        "当前默认提供方不是 openai；先到「客户端配置」把 model_provider 改成 openai（或删除该项使用默认 openai），新建线程才会预测，再回来迁移旧线程；{OTHER_PROVIDER_CLI_HINT}"
    )
}

/// 把告警拼到横幅文案末尾（无告警时原样返回）。
fn with_warnings(mut msg: String, warnings: &[String]) -> String {
    if !warnings.is_empty() {
        msg.push_str("；警告：");
        msg.push_str(&warnings.join("；"));
    }
    msg
}

/// 纯逻辑：把迁移结果转成横幅文案与是否错误（成功/noop 时把 `warnings` 一并展示）。
pub(crate) fn result_message(result: &Result<MigrateReport, String>) -> (String, bool) {
    match result {
        Err(e) => (e.clone(), true),
        Ok(rep) if rep.noop => (
            with_warnings(NOOP_MESSAGE.to_string(), &rep.warnings),
            false,
        ),
        Ok(rep) => {
            let total = rep.updated_paginated + rep.updated_other;
            let backup = rep
                .state_backup
                .as_ref()
                .or(rep.catalog_backup.as_ref())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "无".to_string());
            let revision = rep
                .catalog_revision
                .map(|r| r.to_string())
                .unwrap_or_else(|| "未变更".to_string());
            let msg = format!(
                "已迁移 {total} 条（paginated {} / 其它 {}），备份 {backup}；目录更新 {} 行，revision → {revision}",
                rep.updated_paginated, rep.updated_other, rep.catalog_rows
            );
            (with_warnings(msg, &rep.warnings), false)
        }
    }
}

/// 纯逻辑：轮询后台迁移槽（取走已到达的结果或断开的槽）。
fn poll_slot(slot: &Mutex<Option<Receiver<Result<MigrateReport, String>>>>) -> PendingPoll {
    let Ok(mut guard) = slot.lock() else {
        return PendingPoll::Idle;
    };
    let Some(rx) = guard.as_ref() else {
        return PendingPoll::Idle;
    };
    match rx.try_recv() {
        Ok(result) => {
            *guard = None;
            PendingPoll::Done(Box::new(result))
        }
        Err(TryRecvError::Empty) => PendingPoll::Running,
        Err(TryRecvError::Disconnected) => {
            *guard = None;
            PendingPoll::Gone
        }
    }
}

/// 启动后台迁移线程并立即返回；结果由 [`migrate_row`] 在后续帧取回。
fn start_migration(ctx: &Context, app: &mut App) {
    let Ok(mut slot) = PENDING.lock() else {
        app.set_banner(ctx, SLOT_UNAVAILABLE_MESSAGE.to_string(), true);
        return;
    };
    if slot.is_some() {
        return;
    }
    let home = codexs_ctl::files::expand_client_path(&app.cfg.client.codex_home);
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("codexs-migrate-provider".to_string())
        .spawn(move || {
            let result = codexs_ctl::threads::migrate_thread_provider(
                &home,
                FROM_PROVIDER,
                TO_PROVIDER,
                false,
            );
            let _ = tx.send(result);
        });
    match spawned {
        Ok(_) => {
            *slot = Some(rx);
            drop(slot);
            app.set_banner(ctx, PENDING_MESSAGE.to_string(), false);
            ctx.request_repaint_after(POLL_INTERVAL);
        }
        Err(e) => {
            drop(slot);
            app.set_banner(ctx, format!("无法启动迁移线程：{e}"), true);
        }
    }
}

/// 在预测提供方提示行下方渲染迁移按钮（或弱提示/进行中提示）。
///
/// 每帧先轮询后台迁移槽（不论当前默认提供方是否 openai），保证迁移中切走配置后结果仍会显示；
/// 进行中只显示弱提示且不显示按钮（不可重入）。
pub(crate) fn migrate_row(ui: &mut Ui, t: &theme::Theme, app: &mut App, provider: Option<&str>) {
    let ctx = ui.ctx().clone();
    let running = match poll_slot(&PENDING) {
        PendingPoll::Running => true,
        PendingPoll::Done(result) => {
            let (msg, is_err) = result_message(&result);
            app.set_banner(&ctx, msg, is_err);
            false
        }
        PendingPoll::Gone => {
            app.set_banner(&ctx, WORKER_GONE_MESSAGE.to_string(), true);
            false
        }
        PendingPoll::Idle => false,
    };
    if migrate_action(provider) == MigrateAction::Hint {
        if running {
            ui.add(Label::new(theme::weak(t, PENDING_MESSAGE)));
            ctx.request_repaint_after(POLL_INTERVAL);
        } else {
            let note = ui.add(Label::new(theme::weak(t, OTHER_PROVIDER_HINT)));
            theme::tip(note, t, other_provider_tip());
            let cli = ui.add(Label::new(theme::weak(t, OTHER_PROVIDER_CLI_HINT)));
            theme::tip(
                cli,
                t,
                "在终端运行；先备份 state_5.sqlite 与桌面线程目录 sqlite/codex.db，可加 --dry-run 预览",
            );
        }
        return;
    }
    if running {
        ui.add(Label::new(theme::weak(t, PENDING_MESSAGE)));
        ctx.request_repaint_after(POLL_INTERVAL);
        return;
    }
    let btn = theme::secondary_button(ui, MIGRATE_BUTTON_LABEL, t);
    if theme::tip(btn, t, MIGRATE_TOOLTIP).clicked() {
        start_migration(&ctx, app);
    }
}

#[cfg(test)]
#[path = "prediction_migrate_tests.rs"]
mod tests;
