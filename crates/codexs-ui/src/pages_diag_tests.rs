//! pages_diag 的单元测试：体检项中文名、修复动作、白话说明与分类覆盖。

use super::*;

#[test]
fn doctor_names_map_to_plain_chinese() {
    for (raw, expected) in [
        ("配置可加载", "配置文件"),
        ("hosts 条目", "域名指向"),
        ("证书文件", "证书文件"),
        ("server admin /health", "本地服务"),
        ("账号档位 vs auth.json", "账号与登录文件"),
        ("未建模请求计数", "未识别请求"),
        ("数据文件可解析", "数据文件"),
        ("Codex config.toml", "Codex 配置"),
        ("新检查项", "新检查项"),
    ] {
        assert_eq!(doctor_label(raw), expected, "raw={raw}");
    }
}

#[test]
fn fix_action_maps_repairable_checks_and_leaves_others_none() {
    use CheckStatus::{Fail, Pass, Warn};
    for status in [Warn, Fail] {
        assert_eq!(
            fix_action("账号档位 vs auth.json", status),
            Some(FixAction::SyncAuth)
        );
        assert_eq!(
            fix_action("server admin /health", status),
            Some(FixAction::StartServer)
        );
        assert_eq!(
            fix_action("hosts 条目", status),
            Some(FixAction::EnsureHosts)
        );
        assert_eq!(fix_action("证书文件", status), Some(FixAction::RegenCerts));
        assert_eq!(
            fix_action("未建模请求计数", status),
            Some(FixAction::ViewUnmodeled)
        );
        for name in [
            "配置可加载",
            "数据文件可解析",
            "Codex config.toml",
            "未知检查",
        ] {
            assert_eq!(
                fix_action(name, status),
                None,
                "name={name} status={status:?}"
            );
        }
    }
    for name in [
        "账号档位 vs auth.json",
        "server admin /health",
        "hosts 条目",
        "证书文件",
        "未建模请求计数",
    ] {
        assert_eq!(fix_action(name, Pass), None, "name={name}");
    }
    assert_eq!(FixAction::SyncAuth.label(), "同步登录文件");
    assert_eq!(FixAction::StartServer.label(), "启动服务");
    assert_eq!(FixAction::EnsureHosts.label(), "自动补齐");
    assert_eq!(FixAction::RegenCerts.label(), "重新生成证书");
    assert_eq!(FixAction::ViewUnmodeled.label(), "查看");
    assert!(!FixAction::ViewUnmodeled.is_primary());
    assert!(FixAction::SyncAuth.is_primary());
}

#[test]
fn plain_check_detail_covers_every_doctor_check() {
    use CheckStatus::{Fail, Pass, Warn};
    let rows = [
        (
            "配置可加载",
            "Codexs 的配置文件读取正常",
            "Codexs 的配置文件读不出来，请检查文件是否被改坏",
        ),
        (
            "hosts 条目",
            "Codex 的域名已指向 Codexs，请求会被接管",
            "有域名没指向 Codexs，Codex 会连到官方或连不上（点「自动补齐」修复）",
        ),
        (
            "证书文件",
            "HTTPS 证书有效，Codex 可以正常建立连接",
            "证书缺失或已过期，Codex 会报证书错误（点「重新生成证书」初始化本地 CA 并修复）",
        ),
        (
            "server admin /health",
            "Codexs 本地服务正在运行",
            "Codexs 本地服务没有运行，Codex 现在连不上（点「启动服务」修复）",
        ),
        (
            "账号档位 vs auth.json",
            "账号信息和登录文件一致",
            "账号信息和登录文件对不上，Codex 会显示成旧账号（点「同步登录文件」修复）",
        ),
        (
            "未建模请求计数",
            "没有 Codex 发出的未知请求",
            "有请求 Codexs 不认识，Codex 里可能显示报错；下方列出了具体请求",
        ),
        (
            "数据文件可解析",
            "账号、设置、模型目录等数据文件都能正常读取",
            "有数据文件损坏或缺失，相关页面会读不到数据",
        ),
        (
            "Codex config.toml",
            "Codex 客户端配置文件能正常读取",
            "Codex 客户端配置文件读不出来，请检查是否被改坏",
        ),
    ];
    for (name, pass, problem) in rows {
        assert_eq!(plain_check_detail(name, Pass), pass, "name={name}");
        assert_eq!(plain_check_detail(name, Warn), problem, "name={name}");
        assert_eq!(plain_check_detail(name, Fail), problem, "name={name}");
    }
    assert_eq!(plain_check_detail("unknown", CheckStatus::Pass), "");
}

#[test]
fn cert_report_message_covers_init_reissue_noop_and_backups() {
    let initialized = CertInitReport {
        ca_generated: true,
        leaves_generated: vec!["chatgpt 服务".to_string(), "ab 服务".to_string()],
        backups: Vec::new(),
    };
    let message = cert_report_message(&initialized);
    assert!(message.contains("已初始化本地 CA 与证书"));
    assert!(message.contains("chatgpt 服务、ab 服务"));
    assert!(message.contains("仅用于本地开发"));
    assert!(message.contains("请勿分发"));

    let ca_only = CertInitReport {
        ca_generated: true,
        leaves_generated: Vec::new(),
        backups: Vec::new(),
    };
    let message = cert_report_message(&ca_only);
    assert!(message.starts_with("已初始化本地 CA（"));

    let reissued = CertInitReport {
        ca_generated: false,
        leaves_generated: vec!["chatgpt 服务".to_string()],
        backups: Vec::new(),
    };
    assert_eq!(
        cert_report_message(&reissued),
        "已重新生成证书：chatgpt 服务"
    );

    let unchanged = CertInitReport::default();
    assert_eq!(
        cert_report_message(&unchanged),
        "证书已符合要求，无需重新生成"
    );

    let with_backups = CertInitReport {
        ca_generated: false,
        leaves_generated: vec!["ab 服务".to_string()],
        backups: vec![
            PathBuf::from("backend.crt.bak-1"),
            PathBuf::from("backend.key.bak-1"),
        ],
    };
    let message = cert_report_message(&with_backups);
    assert_eq!(
        message,
        "已重新生成证书：ab 服务；备份：backend.crt.bak-1、backend.key.bak-1"
    );
}

#[test]
fn cert_fix_tip_mentions_first_run_ca_and_dev_only_key() {
    let tip = FixAction::RegenCerts.tip();
    assert!(tip.contains("缺少本地 CA"));
    assert!(tip.contains("开发环境"));
    assert!(tip.contains("先备份"));
}

#[test]
fn check_categories_cover_all_doctor_checks_once() {
    let mut listed: Vec<&str> = CHECK_CATEGORIES
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    let total = listed.len();
    listed.sort_unstable();
    listed.dedup();
    assert_eq!(listed.len(), total, "分类里不应有重复检查名");
    let mut want = vec![
        "配置可加载",
        "hosts 条目",
        "未建模请求计数",
        "证书文件",
        "server admin /health",
        "账号档位 vs auth.json",
        "数据文件可解析",
        "上游连通性",
        "Codex config.toml",
    ];
    want.sort_unstable();
    assert_eq!(listed, want, "分类应恰好覆盖 9 项体检");
    assert_eq!(check_category("新检查项"), CHECK_OTHER_CATEGORY);
    assert_eq!(check_category("上游连通性"), "服务与连通");
    assert_eq!(check_category("证书文件"), "域名与证书");
}

#[test]
fn summary_badge_maps_check_state_to_word_and_color() {
    use crate::theme::ff;
    assert_eq!(
        diag_summary_badge(true, 0, 0, 0),
        ("正在检查…".to_string(), ff::SKY)
    );
    assert_eq!(
        diag_summary_badge(false, 9, 0, 0),
        ("9 项正常".to_string(), ff::LANDED)
    );
    assert_eq!(
        diag_summary_badge(false, 8, 1, 0),
        ("1 项注意".to_string(), ff::HOLD)
    );
    assert_eq!(
        diag_summary_badge(false, 7, 1, 1),
        ("1 项异常".to_string(), ff::CUTAWAY)
    );
}

#[test]
fn short_notes_stay_under_thirty_chars() {
    use super::env::{HOSTS_NOTE_SHORT, UNMODELED_NOTE_SHORT};
    for note in [HOSTS_NOTE_SHORT, UNMODELED_NOTE_SHORT] {
        let len = note.chars().count();
        assert!(len <= 30, "常驻短句应 ≤30 字，实得 {len}：{note}");
    }
    assert!(HOSTS_NOTE_SHORT.contains("Codex") && HOSTS_NOTE_SHORT.contains("Codexs"));
    assert!(UNMODELED_NOTE_SHORT.contains("Codex") && UNMODELED_NOTE_SHORT.contains("重启"));
}

#[test]
fn diagnostics_and_logs_pages_render_as_cards_without_plain_notes() {
    let diag = include_str!("pages_diag.rs");
    let env = include_str!("pages_diag/env.rs");
    let logs = include_str!("pages_logs.rs");
    assert!(diag.contains("ff_ui::card("), "体检结果应使用 ff_ui 卡片");
    assert!(
        diag.contains("show_hosts_card")
            && diag.contains("show_certs_card")
            && diag.contains("show_unmodeled_card"),
        "诊断页应调用 env.rs 的三张环境卡片"
    );
    for source in [diag, env, logs] {
        assert!(
            !source.contains("theme::section_header("),
            "诊断与日志页应改为卡片分区，不再用 section_header"
        );
        assert!(!source.contains("\"说明\""), "不应再保留「说明」裸标签行");
    }
    assert!(
        env.matches("ff_ui::card_with(").count() >= 2,
        "域名指向与未识别请求卡头右侧应放操作按钮"
    );
    assert!(
        env.contains("theme::Icon::Plug")
            && env.contains("theme::Icon::Shield")
            && env.contains("theme::Icon::List"),
        "三张环境卡片图标应为 Plug / Shield / List"
    );
    assert!(logs.contains("ff_ui::card(") && logs.contains("mono_pair_row("));
    assert!(
        logs.contains(".size(11.0)") && logs.contains("theme.text_weak"),
        "日志路径行应为 mono 11 弱字"
    );
}
