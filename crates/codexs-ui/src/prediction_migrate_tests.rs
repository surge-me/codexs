//! prediction_migrate 的单元测试：按钮可见性判据与横幅文案。

use super::*;
use codexs_ctl::threads::MigrateReport;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};

fn sample_report() -> MigrateReport {
    MigrateReport {
        state_path: PathBuf::from("state_5.sqlite"),
        catalog_path: PathBuf::from("sqlite/codex.db"),
        from: "magpie".to_string(),
        to: "openai".to_string(),
        dry_run: false,
        noop: false,
        state_before: vec![("magpie".to_string(), 4), ("openai".to_string(), 1)],
        paginated: 2,
        other: 2,
        updated_paginated: 0,
        updated_other: 0,
        state_after: Vec::new(),
        state_backup: None,
        catalog_before: Vec::new(),
        catalog_rows: 0,
        catalog_total: 0,
        catalog_backup: None,
        catalog_revision: None,
        bump_needed: false,
        warnings: Vec::new(),
    }
}

#[test]
fn migrate_action_shows_button_only_for_openai_or_unset() {
    assert_eq!(migrate_action(Some("openai")), MigrateAction::Button);
    assert_eq!(migrate_action(Some("  openai ")), MigrateAction::Button);
    assert_eq!(migrate_action(Some("")), MigrateAction::Button);
    assert_eq!(migrate_action(Some("   ")), MigrateAction::Button);
    assert_eq!(migrate_action(Some("magpie")), MigrateAction::Hint);
    assert_eq!(migrate_action(None), MigrateAction::Hint);
}

#[test]
fn labels_and_tooltip_match_contract() {
    assert_eq!(MIGRATE_BUTTON_LABEL, "迁移旧线程到 openai（先备份）");
    assert_eq!(OTHER_PROVIDER_HINT, "默认提供方改成 openai 后再迁移旧线程");
    assert_eq!((FROM_PROVIDER, TO_PROVIDER), ("magpie", "openai"));
    assert!(MIGRATE_TOOLTIP.contains("备份"), "{MIGRATE_TOOLTIP}");
    assert!(
        MIGRATE_TOOLTIP.contains("重启 Codex 后重跑一次"),
        "{MIGRATE_TOOLTIP}"
    );
    assert!(
        MIGRATE_TOOLTIP.contains("桌面线程目录"),
        "{MIGRATE_TOOLTIP}"
    );
}

#[test]
fn other_provider_cli_hint_names_from_and_to_flags() {
    for kw in [
        "其它旧提供方",
        "codexs threads migrate-provider",
        "--from <旧提供方>",
        "--to openai",
    ] {
        assert!(
            OTHER_PROVIDER_CLI_HINT.contains(kw),
            "非 openai 迁移提示缺少关键词 {kw}：{OTHER_PROVIDER_CLI_HINT}"
        );
    }
    let tip = other_provider_tip();
    assert!(tip.contains("默认提供方不是 openai"), "{tip}");
    assert!(tip.contains(OTHER_PROVIDER_CLI_HINT), "{tip}");
}

#[test]
fn result_message_formats_success_noop_and_error() {
    let mut rep = sample_report();
    rep.updated_paginated = 2;
    rep.updated_other = 2;
    rep.catalog_rows = 1;
    rep.catalog_revision = Some(42);
    rep.state_backup = Some(PathBuf::from("state_5.sqlite.bak-1"));
    let (msg, is_err) = result_message(&Ok(rep.clone()));
    assert!(!is_err);
    assert_eq!(
        msg,
        "已迁移 4 条（paginated 2 / 其它 2），备份 state_5.sqlite.bak-1；目录更新 1 行，revision → 42"
    );

    rep.noop = true;
    let (msg, is_err) = result_message(&Ok(rep));
    assert!(!is_err);
    assert_eq!(msg, "无需迁移（0 条）");

    let (msg, is_err) = result_message(&Err("桌面线程目录被占用".to_string()));
    assert!(is_err);
    assert_eq!(msg, "桌面线程目录被占用");
}

#[test]
fn result_message_falls_back_to_catalog_backup_and_revision() {
    let mut rep = sample_report();
    rep.catalog_rows = 1;
    rep.catalog_revision = Some(8);
    rep.catalog_backup = Some(PathBuf::from("codex.db.bak-1"));
    let (msg, is_err) = result_message(&Ok(rep.clone()));
    assert!(!is_err);
    assert!(msg.contains("已迁移 0 条"), "{msg}");
    assert!(msg.contains("备份 codex.db.bak-1"), "{msg}");
    assert!(msg.contains("目录更新 1 行"), "{msg}");
    assert!(msg.contains("revision → 8"), "{msg}");

    rep.catalog_revision = None;
    let (msg, _) = result_message(&Ok(rep));
    assert!(msg.contains("revision → 未变更"), "{msg}");
}

#[test]
fn result_message_appends_warnings_to_success_and_noop() {
    let mut rep = sample_report();
    rep.updated_paginated = 1;
    rep.state_backup = Some(PathBuf::from("state_5.sqlite.bak-1"));
    rep.warnings.push("桌面线程目录不在盘".to_string());
    let (msg, is_err) = result_message(&Ok(rep.clone()));
    assert!(!is_err);
    assert!(msg.ends_with("；警告：桌面线程目录不在盘"), "{msg}");

    rep.noop = true;
    rep.warnings = vec!["警告甲".to_string(), "警告乙".to_string()];
    let (msg, is_err) = result_message(&Ok(rep));
    assert!(!is_err);
    assert_eq!(msg, "无需迁移（0 条）；警告：警告甲；警告乙");
}

#[test]
fn poll_slot_reports_running_then_done() {
    let slot: Mutex<Option<Receiver<Result<MigrateReport, String>>>> = Mutex::new(None);
    assert!(matches!(poll_slot(&slot), PendingPoll::Idle));
    let (tx, rx) = mpsc::channel();
    *slot.lock().unwrap() = Some(rx);
    assert!(matches!(poll_slot(&slot), PendingPoll::Running));
    let mut rep = sample_report();
    rep.noop = true;
    tx.send(Ok(rep)).unwrap();
    match poll_slot(&slot) {
        PendingPoll::Done(result) => match *result {
            Ok(rep) => assert!(rep.noop),
            Err(e) => panic!("应为成功结果：{e}"),
        },
        other => panic!("应取回结果：{other:?}"),
    }
    assert!(
        matches!(poll_slot(&slot), PendingPoll::Idle),
        "取回后槽应清空"
    );
}

#[test]
fn poll_slot_reports_gone_when_worker_drops_sender() {
    let slot: Mutex<Option<Receiver<Result<MigrateReport, String>>>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel::<Result<MigrateReport, String>>();
    *slot.lock().unwrap() = Some(rx);
    drop(tx);
    assert!(matches!(poll_slot(&slot), PendingPoll::Gone));
    assert!(
        matches!(poll_slot(&slot), PendingPoll::Idle),
        "断开的槽应清空"
    );
}

#[test]
fn labels_for_pending_and_failure_are_stable() {
    assert!(PENDING_MESSAGE.contains("正在迁移"));
    assert!(WORKER_GONE_MESSAGE.contains("codexs threads migrate-provider"));
    assert!(SLOT_UNAVAILABLE_MESSAGE.contains("codexs threads migrate-provider"));
}
