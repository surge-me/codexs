//! TASK-244 压缩续接回归测试：通用块函数、`sync_all`、`continuity_status` 与开关。
//! 全部使用临时目录，不触碰真实 `~/.codex` 与 `data/`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use crate::enhance::{
    BLOCK_BEGIN, BLOCK_END, CONTINUITY_BLOCK_BEGIN, CONTINUITY_BLOCK_END, agents_md_path,
    apply_block, apply_continuity_block, apply_managed_block, continuity_status, has_block,
    render_continuity_instruction, render_personalization_instruction, set_continuity_enabled,
    set_personalization_enabled, state_path, status, sync_all, sync_personalization,
};

const CYNIC_DOC: &str = r#"{"enabled": true, "personality_type_selection": "cynic"}"#;
const MARKER_ERROR_TEXT: &str = "AGENTS.md 中 Codexs 托管块标记异常";

fn cynic_body() -> String {
    let doc: Map<String, Value> = serde_json::from_str(CYNIC_DOC).expect("CYNIC_DOC 应为对象");
    render_personalization_instruction(&doc, Some("rich")).expect("应生成个性化正文")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-core-enhance-continuity-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_config(dir: &Path) -> CodexsConfig {
    let data_dir = dir.join("data");
    CodexsConfig {
        server: ServerConfig {
            chatgpt_listen: "127.0.0.2:18443".to_string(),
            ab_listen: "127.0.0.1:18443".to_string(),
            admin_listen: "127.0.0.1:18787".to_string(),
            tls: TlsConfig {
                ca_cert: dir.join("ca.crt"),
                ca_key: dir.join("ca.key"),
                chatgpt_cert: dir.join("backend.crt"),
                chatgpt_key: dir.join("backend.key"),
                ab_cert: dir.join("server.crt"),
                ab_key: dir.join("server.key"),
                chatgpt_san: vec!["chatgpt.com".to_string()],
                ab_san: vec!["ab.chatgpt.com".to_string()],
                validity_days: 1,
            },
        },
        data: DataConfig {
            dir: data_dir.clone(),
            account: data_dir.join("fake_account.json"),
            user_settings: data_dir.join("fake_user_settings.json"),
            services: data_dir.join("fake_services.json"),
            statsig_snapshot: data_dir.join("ab_initialize.json"),
        },
        routes: RoutesConfig {
            manifest: dir.join("routes.toml"),
            responses_dir: dir.join("responses"),
        },
        plans: PlansConfig {
            catalog: dir.join("plans.toml"),
        },
        unmodeled: UnmodeledConfig {
            mode: UnmodeledMode::Error,
            status: 404,
        },
        log: LogConfig {
            file: dir.join("logs/server.jsonl"),
            level: "info".to_string(),
        },
        client: ClientConfig {
            codex_home: dir.join("codex-home"),
            hosts_file: dir.join("hosts"),
            codex_exe: dir.join("codex"),
            official_codex_home: Default::default(),
        },
        upstream: Default::default(),
    }
}

fn setup(tag: &str, personalization: Option<&str>) -> (TempDir, CodexsConfig) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    fs::create_dir_all(&cfg.data.dir).unwrap();
    fs::create_dir_all(&cfg.client.codex_home).unwrap();
    if let Some(text) = personalization {
        fs::write(cfg.data.dir.join("fake_personalization.json"), text).unwrap();
    }
    fs::write(&cfg.data.user_settings, "{}").unwrap();
    (dir, cfg)
}

fn backups_in(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.bak-");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().starts_with(&prefix))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn render_continuity_instruction_contains_required_rules() {
    let text = render_continuity_instruction();
    assert!(text.starts_with("## 上下文压缩续接（Codexs）"), "{text}");
    for keyword in [
        "接续状态",
        "## 接续状态",
        "不要重新回应",
        "不要重做",
        "接着做什么",
        "取决于用户",
    ] {
        assert!(text.contains(keyword), "续接文案缺少「{keyword}」：{text}");
    }
    assert!(!text.contains(CONTINUITY_BLOCK_BEGIN), "{text}");
    assert!(!text.contains(BLOCK_BEGIN), "{text}");
}

#[test]
fn apply_block_two_blocks_roundtrip_and_corrupt_marker() {
    let p_body = "## 个性化增强（Codexs）\n- 风格与语气：机器人";
    let c_body = render_continuity_instruction();
    let original = "原有说明\n";

    let with_personalization = apply_managed_block(original, Some(p_body)).unwrap();
    let both = apply_continuity_block(&with_personalization, Some(&c_body)).unwrap();
    assert!(has_block(&both, BLOCK_BEGIN, BLOCK_END));
    assert!(has_block(
        &both,
        CONTINUITY_BLOCK_BEGIN,
        CONTINUITY_BLOCK_END
    ));
    assert!(!has_block(original, BLOCK_BEGIN, BLOCK_END));
    assert!(!has_block(
        original,
        CONTINUITY_BLOCK_BEGIN,
        CONTINUITY_BLOCK_END
    ));

    // 重复应用同一块幂等。
    assert_eq!(apply_continuity_block(&both, Some(&c_body)).unwrap(), both);
    assert_eq!(apply_managed_block(&both, Some(p_body)).unwrap(), both);

    // 替换个性化块：续接块原样保留。
    let replaced_personalization =
        apply_block(&both, BLOCK_BEGIN, BLOCK_END, Some("新个性化正文")).unwrap();
    assert!(replaced_personalization.contains("新个性化正文"));
    assert!(!replaced_personalization.contains("机器人"));
    assert!(replaced_personalization.contains(CONTINUITY_BLOCK_BEGIN));
    assert_eq!(
        replaced_personalization
            .matches(CONTINUITY_BLOCK_BEGIN)
            .count(),
        1
    );

    // 替换续接块：个性化块原样保留。
    let replaced_continuity =
        apply_continuity_block(&replaced_personalization, Some("续接新正文")).unwrap();
    assert!(replaced_continuity.contains("续接新正文"));
    assert!(replaced_continuity.contains("新个性化正文"));
    assert!(!replaced_continuity.contains("## 接续状态"));

    // 后加的续接块先移除，再移除个性化块：精确还原原文。
    let only_personalization = apply_continuity_block(&both, None).unwrap();
    assert_eq!(only_personalization, with_personalization);
    assert_eq!(
        apply_managed_block(&only_personalization, None).unwrap(),
        original
    );

    // CRLF：两块都保持 CRLF 并可精确往返。
    let crlf_original = "原有说明\r\n";
    let crlf_p = apply_managed_block(crlf_original, Some(p_body)).unwrap();
    let crlf_both = apply_continuity_block(&crlf_p, Some(&c_body)).unwrap();
    assert!(crlf_both.contains("\r\n"));
    assert!(!crlf_both.replace("\r\n", "").contains('\n'));
    assert_eq!(
        apply_managed_block(&apply_continuity_block(&crlf_both, None).unwrap(), None).unwrap(),
        crlf_original
    );

    // 续接块标记损坏：报错且不产出新内容，错误末尾指明损坏的标记对。
    let corrupted_continuity = format!("{both}{CONTINUITY_BLOCK_BEGIN}\n");
    for body in [Some(c_body.as_str()), None] {
        let error = apply_continuity_block(&corrupted_continuity, body).expect_err("应报错");
        assert!(error.contains(MARKER_ERROR_TEXT), "error={error}");
        assert!(error.contains("未修改文件"), "error={error}");
        assert!(
            error.contains(&format!(
                "（标记：{CONTINUITY_BLOCK_BEGIN} / {CONTINUITY_BLOCK_END}）"
            )),
            "error={error}"
        );
    }
    assert!(!has_block(
        &corrupted_continuity,
        CONTINUITY_BLOCK_BEGIN,
        CONTINUITY_BLOCK_END
    ));

    // 个性化块标记损坏：同样报错并指明个性化标记对。
    let corrupted_personalization = format!("{both}{BLOCK_BEGIN}\n");
    for body in [Some(p_body), None] {
        let error = apply_managed_block(&corrupted_personalization, body).expect_err("应报错");
        assert!(error.contains(MARKER_ERROR_TEXT), "error={error}");
        assert!(
            error.contains(&format!("（标记：{BLOCK_BEGIN} / {BLOCK_END}）")),
            "error={error}"
        );
    }
}

#[test]
fn sync_all_default_personalization_writes_only_continuity_block() {
    let (_dir, cfg) = setup("only-continuity", Some("{}"));
    let agents = agents_md_path(&cfg);
    fs::write(&agents, "原有说明\n").unwrap();

    let first = sync_all(&cfg).expect("同步应成功");
    assert!(first.changed);
    assert!(first.enabled);
    assert!(!first.block_applied);
    assert!(first.continuity_applied);
    let backup = first.backup.expect("覆盖原文前应备份");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "原有说明\n");

    let content = fs::read_to_string(&agents).unwrap();
    assert!(!content.contains(BLOCK_BEGIN), "{content}");
    assert!(!content.contains(BLOCK_END), "{content}");
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains(CONTINUITY_BLOCK_END), "{content}");
    assert!(content.contains("## 接续状态"), "{content}");
    assert_eq!(backups_in(&cfg.client.codex_home, "AGENTS.md").len(), 1);

    // 无变化：不写不备份。
    let second = sync_all(&cfg).expect("再次同步应成功");
    assert!(!second.changed);
    assert_eq!(second.backup, None);
    assert!(second.continuity_applied);
    assert_eq!(fs::read_to_string(&agents).unwrap(), content);
    assert_eq!(backups_in(&cfg.client.codex_home, "AGENTS.md").len(), 1);
}

#[test]
fn sync_all_both_blocks_single_write_single_backup() {
    let (_dir, cfg) = setup("both", Some(CYNIC_DOC));
    let agents = agents_md_path(&cfg);
    fs::write(&agents, "原有说明\n").unwrap();

    let first = sync_all(&cfg).expect("首次同步应成功");
    assert!(first.changed && first.block_applied && first.continuity_applied);
    assert_eq!(
        backups_in(&cfg.client.codex_home, "AGENTS.md").len(),
        1,
        "两块同时写入只备份一次"
    );
    let content = fs::read_to_string(&agents).unwrap();
    let personalization_pos = content.find(BLOCK_BEGIN).unwrap();
    let continuity_pos = content.find(CONTINUITY_BLOCK_BEGIN).unwrap();
    assert!(
        personalization_pos < continuity_pos,
        "个性化块应在续接块之前：{content}"
    );
    assert!(content.contains("- 风格与语气：愤世嫉俗"), "{content}");

    let second = sync_all(&cfg).expect("再次同步应成功");
    assert!(!second.changed);
    assert_eq!(second.backup, None);
    assert_eq!(backups_in(&cfg.client.codex_home, "AGENTS.md").len(), 1);

    // 改个性化设置：两块都保留，仍只写一次、只备份一次。
    fs::write(
        cfg.data.dir.join("fake_personalization.json"),
        r#"{"enabled": true, "personality_type_selection": "robot"}"#,
    )
    .unwrap();
    let third = sync_all(&cfg).expect("改设置后同步应成功");
    assert!(third.changed && third.block_applied && third.continuity_applied);
    let backup = third.backup.expect("替换前应备份");
    assert_eq!(fs::read_to_string(&backup).unwrap(), content);
    assert_eq!(backups_in(&cfg.client.codex_home, "AGENTS.md").len(), 2);
    let updated = fs::read_to_string(&agents).unwrap();
    assert!(updated.contains("- 风格与语气：机器人"), "{updated}");
    assert!(!updated.contains("愤世嫉俗"), "{updated}");
    assert_eq!(updated.matches(CONTINUITY_BLOCK_BEGIN).count(), 1);
    assert_eq!(updated.matches(BLOCK_BEGIN).count(), 1);
}

#[test]
fn continuity_off_removes_block_and_restores_original_exactly() {
    let (_dir, cfg) = setup("off-restore", Some("{}"));
    let agents = agents_md_path(&cfg);
    fs::write(&agents, "原有说明\n").unwrap();
    sync_all(&cfg).unwrap();
    assert!(
        fs::read_to_string(&agents)
            .unwrap()
            .contains(CONTINUITY_BLOCK_BEGIN)
    );

    let (off, notice) = set_continuity_enabled(&cfg, false).expect("关闭应成功");
    assert!(notice.is_none());
    assert!(off.changed);
    assert!(!off.continuity_applied);
    assert!(!off.block_applied);
    assert_eq!(
        fs::read_to_string(&agents).unwrap(),
        "原有说明\n",
        "移除续接块应精确还原原文"
    );
    let state: Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["continuity_enabled"], false);

    let (on, notice) = set_continuity_enabled(&cfg, true).expect("开启应成功");
    assert!(notice.is_none());
    assert!(on.changed && on.continuity_applied);
    let restored = fs::read_to_string(&agents).unwrap();
    assert!(restored.contains(CONTINUITY_BLOCK_BEGIN), "{restored}");
    assert_eq!(restored.matches(CONTINUITY_BLOCK_BEGIN).count(), 1);
}

#[test]
fn sync_all_errors_on_corrupt_markers_without_modifying_file() {
    // 续接块标记损坏：个性化块能应用，但续接块报错 → 整体报错不写。
    let (_dir, cfg) = setup("corrupt-continuity", Some(CYNIC_DOC));
    let agents = agents_md_path(&cfg);
    let broken = format!("保留原文\n{CONTINUITY_BLOCK_BEGIN}\n");
    fs::write(&agents, &broken).unwrap();
    let error = sync_all(&cfg).expect_err("续接块标记异常应报错");
    assert!(error.contains(MARKER_ERROR_TEXT), "error={error}");
    assert_eq!(fs::read_to_string(&agents).unwrap(), broken);
    assert!(backups_in(&cfg.client.codex_home, "AGENTS.md").is_empty());

    // 个性化块标记损坏：同样报错不写。
    let (_dir2, cfg2) = setup("corrupt-personalization", Some(CYNIC_DOC));
    let agents2 = agents_md_path(&cfg2);
    let broken2 = format!("保留原文\n{BLOCK_BEGIN}\n");
    fs::write(&agents2, &broken2).unwrap();
    let error = sync_all(&cfg2).expect_err("个性化块标记异常应报错");
    assert!(error.contains(MARKER_ERROR_TEXT), "error={error}");
    assert_eq!(fs::read_to_string(&agents2).unwrap(), broken2);
    assert!(backups_in(&cfg2.client.codex_home, "AGENTS.md").is_empty());
}

#[test]
fn continuity_status_covers_enabled_block_present_in_sync_and_errors() {
    let (_dir, cfg) = setup("continuity-status", Some(CYNIC_DOC));
    let initial = continuity_status(&cfg);
    assert!(initial.enabled);
    assert!(!initial.block_present);
    assert!(!initial.in_sync);
    assert_eq!(initial.state_error, None);
    assert_eq!(initial.error, None);

    sync_all(&cfg).unwrap();
    let synced = continuity_status(&cfg);
    assert!(synced.enabled);
    assert!(synced.block_present);
    assert!(synced.in_sync);
    assert_eq!(synced.state_error, None);
    assert_eq!(synced.error, None);

    // 改个性化设置只让个性化块未同步，续接块不受影响。
    fs::write(
        cfg.data.dir.join("fake_personalization.json"),
        r#"{"enabled": true, "personality_type_selection": "robot"}"#,
    )
    .unwrap();
    assert!(!status(&cfg).in_sync, "个性化块应变为未同步");
    let continuity_after_doc_change = continuity_status(&cfg);
    assert!(
        continuity_after_doc_change.in_sync,
        "个性化变化不应误判续接块未同步：{continuity_after_doc_change:?}"
    );
    assert!(continuity_after_doc_change.block_present);

    // 关闭续接：无块且已同步。
    let (off, _) = set_continuity_enabled(&cfg, false).unwrap();
    assert!(off.changed);
    let disabled = continuity_status(&cfg);
    assert!(!disabled.enabled);
    assert!(!disabled.block_present);
    assert!(disabled.in_sync);
    assert_eq!(disabled.state_error, None);
    assert_eq!(disabled.error, None);

    // 状态文件损坏：按默认启用，state_error 非空且未同步。
    let (_dir2, cfg2) = setup("continuity-state-error", Some(CYNIC_DOC));
    fs::write(state_path(&cfg2), "{bad").unwrap();
    let bad_state = continuity_status(&cfg2);
    assert!(bad_state.enabled, "状态损坏时按默认启用");
    assert!(
        bad_state
            .state_error
            .as_deref()
            .unwrap_or("")
            .contains("解析")
    );
    assert!(!bad_state.block_present);
    assert!(!bad_state.in_sync);
    assert_eq!(bad_state.error, None);

    // 续接块标记损坏：error 非空、block_present=false。
    let (_dir3, cfg3) = setup("continuity-marker-error", Some(CYNIC_DOC));
    fs::write(agents_md_path(&cfg3), format!("{CONTINUITY_BLOCK_BEGIN}\n")).unwrap();
    let bad_marker = continuity_status(&cfg3);
    assert!(!bad_marker.block_present);
    assert!(
        bad_marker
            .error
            .as_deref()
            .unwrap_or("")
            .contains(MARKER_ERROR_TEXT)
    );
    assert!(!bad_marker.in_sync);
    assert_eq!(bad_marker.state_error, None);

    // 续接块标记损坏不误判个性化块（两块互不覆盖、互不误判）。
    let (_dir4, cfg4) = setup("continuity-isolated", Some(CYNIC_DOC));
    sync_all(&cfg4).unwrap();
    let content = fs::read_to_string(agents_md_path(&cfg4)).unwrap();
    fs::write(
        agents_md_path(&cfg4),
        format!("{content}{CONTINUITY_BLOCK_BEGIN}\n"),
    )
    .unwrap();
    let personalization = status(&cfg4);
    assert!(personalization.block_present);
    assert!(
        personalization.in_sync,
        "续接块标记损坏不应误判个性化块：{personalization:?}"
    );
    assert_eq!(personalization.error, None);
    let continuity = continuity_status(&cfg4);
    assert!(continuity.error.is_some());
    assert!(!continuity.in_sync);
}

#[test]
fn set_continuity_enabled_backs_up_corrupt_state_and_reports_notice() {
    let (_dir, cfg) = setup("continuity-corrupt-state", Some(CYNIC_DOC));
    fs::write(state_path(&cfg), "{broken").unwrap();

    let (report, notice) = set_continuity_enabled(&cfg, false).expect("应修复状态并同步");
    let notice = notice.expect("损坏应返回提示语");
    assert!(notice.contains("损坏"), "notice={notice}");
    assert!(report.changed);
    assert!(report.block_applied);
    assert!(!report.continuity_applied);
    let backups = backups_in(&cfg.data.dir, "enhance_state.json");
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), "{broken");
    let state: Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["continuity_enabled"], false);
    assert_eq!(state["personalization_enabled"], Value::Null);
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(content.contains(BLOCK_BEGIN), "{content}");
    assert!(!content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
}

#[test]
fn sync_personalization_leaves_continuity_block_untouched() {
    let (_dir, cfg) = setup("personalization-only", Some(CYNIC_DOC));
    sync_all(&cfg).unwrap();
    let with_both = fs::read_to_string(agents_md_path(&cfg)).unwrap();

    let report = sync_personalization(&cfg).expect("同步应成功");
    assert!(!report.changed);
    assert!(!report.continuity_applied);
    assert_eq!(fs::read_to_string(agents_md_path(&cfg)).unwrap(), with_both);

    let (off, _) = set_personalization_enabled(&cfg, false).unwrap();
    assert!(off.changed);
    assert!(!off.block_applied);
    assert!(!off.continuity_applied);
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(!content.contains(BLOCK_BEGIN), "{content}");
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    let continuity = continuity_status(&cfg);
    assert!(
        continuity.block_present && continuity.in_sync,
        "移除个性化块后续接块仍应同步：{continuity:?}"
    );
}

#[test]
fn continuity_markers_in_custom_text_and_unknown_selection_are_escaped() {
    let marker_text = format!("{CONTINUITY_BLOCK_BEGIN} {CONTINUITY_BLOCK_END}");
    let cases = [
        serde_json::json!({"enabled": true, "name_user_message": marker_text}).to_string(),
        serde_json::json!({"enabled": true, "personality_type_selection": marker_text}).to_string(),
    ];
    for (index, doc_text) in cases.iter().enumerate() {
        let (_dir, cfg) = setup(&format!("escape-{index}"), Some(doc_text));
        let agents = agents_md_path(&cfg);
        fs::write(&agents, "原有说明\n").unwrap();

        let report = sync_all(&cfg).expect("含续接标记原串的个性化文本不应让同步失败");
        assert!(report.changed && report.block_applied && report.continuity_applied);
        let content = fs::read_to_string(&agents).unwrap();
        assert_eq!(content.matches(BLOCK_BEGIN).count(), 1, "{content}");
        assert_eq!(content.matches(BLOCK_END).count(), 1, "{content}");
        assert_eq!(
            content.matches(CONTINUITY_BLOCK_BEGIN).count(),
            1,
            "{content}"
        );
        assert_eq!(
            content.matches(CONTINUITY_BLOCK_END).count(),
            1,
            "{content}"
        );
        assert!(
            content.contains("[codexs:enhance:continuity:begin]"),
            "{content}"
        );
        assert!(
            content.contains("[codexs:enhance:continuity:end]"),
            "{content}"
        );

        let second = sync_all(&cfg).expect("再次同步应成功");
        assert!(!second.changed, "转义后二次同步应幂等");

        let (off_personalization, _) =
            set_personalization_enabled(&cfg, false).expect("关闭个性化应成功");
        assert!(off_personalization.changed);
        let (off_continuity, _) = set_continuity_enabled(&cfg, false).expect("关闭续接应成功");
        assert!(off_continuity.changed);
        assert_eq!(
            fs::read_to_string(&agents).unwrap(),
            "原有说明\n",
            "关闭两块应精确还原原文"
        );
    }
}

#[test]
fn closing_blocks_in_either_order_matches_canonical_and_restores_original() {
    let variants = ["原文", "原文\n", "原文\n\n", "原文\r\n"];
    let continuity_body = render_continuity_instruction();
    let personalization_body = cynic_body();

    for original in variants {
        // 顺序 A：两块开 → 关个性化 → 仅续接块规范结果 → 关续接 → 精确原文。
        let (_dir_a, cfg_a) = setup("close-order-a", Some(CYNIC_DOC));
        let agents_a = agents_md_path(&cfg_a);
        fs::write(&agents_a, original).unwrap();
        let first = sync_all(&cfg_a).expect("首次同步应成功");
        assert!(
            first.block_applied && first.continuity_applied,
            "{original:?}"
        );

        let (off_personalization, _) =
            set_personalization_enabled(&cfg_a, false).expect("关闭个性化应成功");
        assert!(off_personalization.changed);
        assert!(!off_personalization.block_applied);
        assert!(!off_personalization.continuity_applied);
        let continuity_only = apply_continuity_block(original, Some(&continuity_body)).unwrap();
        assert_eq!(
            fs::read_to_string(&agents_a).unwrap(),
            continuity_only,
            "顺序 A 关个性化后应等于仅续接块规范结果：{original:?}"
        );

        let (off_continuity, _) = set_continuity_enabled(&cfg_a, false).expect("关闭续接应成功");
        assert!(off_continuity.changed);
        assert_eq!(
            fs::read_to_string(&agents_a).unwrap(),
            original,
            "顺序 A 再关续接应精确还原：{original:?}"
        );

        // 顺序 B：两块开 → 关续接 → 仅个性化块规范结果 → 关个性化 → 精确原文。
        let (_dir_b, cfg_b) = setup("close-order-b", Some(CYNIC_DOC));
        let agents_b = agents_md_path(&cfg_b);
        fs::write(&agents_b, original).unwrap();
        sync_all(&cfg_b).expect("首次同步应成功");

        let (off_continuity, _) = set_continuity_enabled(&cfg_b, false).expect("关闭续接应成功");
        assert!(off_continuity.changed);
        assert!(off_continuity.block_applied);
        assert!(!off_continuity.continuity_applied);
        let personalization_only =
            apply_managed_block(original, Some(&personalization_body)).unwrap();
        assert_eq!(
            fs::read_to_string(&agents_b).unwrap(),
            personalization_only,
            "顺序 B 关续接后应等于仅个性化块规范结果：{original:?}"
        );

        let (off_personalization, _) =
            set_personalization_enabled(&cfg_b, false).expect("关闭个性化应成功");
        assert!(off_personalization.changed);
        assert!(!off_personalization.block_applied);
        assert_eq!(
            fs::read_to_string(&agents_b).unwrap(),
            original,
            "顺序 B 再关个性化应精确还原：{original:?}"
        );
    }
}

fn both_blocks_with_tail(original: &str, tail: &str) -> String {
    let with_p = apply_managed_block(original, Some(&cynic_body())).unwrap();
    let with_both =
        apply_continuity_block(&with_p, Some(&render_continuity_instruction())).unwrap();
    format!("{with_both}{tail}")
}

#[test]
fn trailing_user_content_keeps_both_blocks_before_tail() {
    let (_dir, cfg) = setup("trailing-both", Some(CYNIC_DOC));
    let agents = agents_md_path(&cfg);
    let tail = "尾部\n";
    let seeded = both_blocks_with_tail("原文\n", tail);
    fs::write(&agents, &seeded).unwrap();

    let first = sync_all(&cfg).expect("同步应成功");
    assert!(!first.changed, "块已同步且有尾部内容时不应改写");
    assert_eq!(fs::read_to_string(&agents).unwrap(), seeded);

    fs::write(
        cfg.data.dir.join("fake_personalization.json"),
        r#"{"enabled": true, "personality_type_selection": "robot"}"#,
    )
    .unwrap();
    let updated = sync_all(&cfg).expect("改设置后同步应成功");
    assert!(updated.changed);
    let content = fs::read_to_string(&agents).unwrap();
    assert!(content.contains("- 风格与语气：机器人"), "{content}");
    assert!(content.ends_with(tail), "尾部应原样留在末尾：{content}");
    let tail_pos = content.find(tail).unwrap();
    assert!(content.find(BLOCK_END).unwrap() < tail_pos, "{content}");
    assert!(
        content.find(CONTINUITY_BLOCK_END).unwrap() < tail_pos,
        "{content}"
    );
    assert_eq!(content.matches(CONTINUITY_BLOCK_BEGIN).count(), 1);

    let again = sync_all(&cfg).expect("再次同步应成功");
    assert!(!again.changed);
    assert_eq!(fs::read_to_string(&agents).unwrap(), content);
}

#[test]
fn trailing_user_content_keeps_personalization_block_in_place() {
    let (_dir, cfg) = setup("trailing-personalization", Some(CYNIC_DOC));
    let agents = agents_md_path(&cfg);
    let seeded = format!(
        "{}尾部\n",
        apply_managed_block("原文\n", Some(&cynic_body())).unwrap()
    );
    fs::write(&agents, &seeded).unwrap();

    let report = sync_personalization(&cfg).expect("同步应成功");
    assert!(!report.changed, "仅个性化块 + 尾部应原位不动");
    assert_eq!(fs::read_to_string(&agents).unwrap(), seeded);

    fs::write(state_path(&cfg), r#"{"continuity_enabled": false}"#).unwrap();
    let report = sync_all(&cfg).expect("同步应成功");
    assert!(!report.changed);
    assert_eq!(fs::read_to_string(&agents).unwrap(), seeded);
    let content = fs::read_to_string(&agents).unwrap();
    assert!(content.contains(BLOCK_BEGIN), "{content}");
    assert!(content.ends_with("尾部\n"), "{content}");
    assert!(content.find(BLOCK_END).unwrap() < content.find("尾部").unwrap());
}

#[test]
fn trailing_user_content_close_personalization_keeps_continuity_before_tail() {
    let tail = "尾部\n";
    let seeded = both_blocks_with_tail("原文\n", tail);
    let continuity_suffix = format!("{CONTINUITY_BLOCK_END}\n{tail}");

    let (_dir_a, cfg_a) = setup("trailing-off-p-a", Some(CYNIC_DOC));
    let agents_a = agents_md_path(&cfg_a);
    fs::write(&agents_a, &seeded).unwrap();
    let (report_a, notice_a) =
        set_personalization_enabled(&cfg_a, false).expect("关闭个性化应成功");
    assert!(notice_a.is_none());
    assert!(report_a.changed && !report_a.block_applied);
    let content_a = fs::read_to_string(&agents_a).unwrap();
    assert!(!content_a.contains(BLOCK_BEGIN), "{content_a}");
    assert!(content_a.contains(CONTINUITY_BLOCK_BEGIN), "{content_a}");
    assert!(content_a.ends_with(&continuity_suffix), "{content_a}");
    assert!(content_a.find(CONTINUITY_BLOCK_END).unwrap() < content_a.find(tail).unwrap());

    let (_dir_b, cfg_b) = setup("trailing-off-p-b", Some(CYNIC_DOC));
    let agents_b = agents_md_path(&cfg_b);
    fs::write(&agents_b, &seeded).unwrap();
    fs::write(state_path(&cfg_b), r#"{"personalization_enabled": false}"#).unwrap();
    let report_b = sync_all(&cfg_b).expect("同步应成功");
    assert!(report_b.changed && !report_b.block_applied && report_b.continuity_applied);
    let content_b = fs::read_to_string(&agents_b).unwrap();
    assert!(!content_b.contains(BLOCK_BEGIN), "{content_b}");
    assert!(content_b.ends_with(&continuity_suffix), "{content_b}");
}

#[test]
fn trailing_user_content_close_continuity_keeps_personalization_before_tail() {
    let tail = "尾部\n";
    let seeded = both_blocks_with_tail("原文\n", tail);
    let (_dir, cfg) = setup("trailing-off-c", Some(CYNIC_DOC));
    let agents = agents_md_path(&cfg);
    fs::write(&agents, &seeded).unwrap();

    let (report, notice) = set_continuity_enabled(&cfg, false).expect("关闭续接应成功");
    assert!(notice.is_none());
    assert!(report.changed && report.block_applied && !report.continuity_applied);
    let content = fs::read_to_string(&agents).unwrap();
    assert!(!content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains(BLOCK_BEGIN), "{content}");
    assert!(content.ends_with(tail), "尾部应原样留在末尾：{content}");
    assert!(content.find(BLOCK_END).unwrap() < content.find(tail).unwrap());
}

#[test]
fn trailing_blank_line_is_user_content_and_single_eol_is_not() {
    let p_body = cynic_body();
    let c_body = render_continuity_instruction();
    for (original, extra) in [
        ("原文\n", "\n"),
        ("原文\n", "  \n"),
        ("原文\r\n", "\r\n"),
        ("原文\r\n", "  \r\n"),
    ] {
        let (_dir, cfg) = setup("trailing-blank", Some(CYNIC_DOC));
        let agents = agents_md_path(&cfg);
        let seeded = both_blocks_with_tail(original, extra);
        fs::write(&agents, &seeded).unwrap();
        let first = sync_all(&cfg).expect("同步应成功");
        assert!(
            !first.changed,
            "空白行尾部应原位不动：{original:?} {extra:?}"
        );
        let second = sync_all(&cfg).expect("再次同步应成功");
        assert!(!second.changed);
        assert_eq!(fs::read_to_string(&agents).unwrap(), seeded);
    }
    let original = "原文\n";
    let continuity_only = apply_continuity_block(original, Some(&c_body)).unwrap();
    let personalization_only = apply_managed_block(original, Some(&p_body)).unwrap();
    let (_dir_a, cfg_a) = setup("trailing-single-a", Some(CYNIC_DOC));
    let agents_a = agents_md_path(&cfg_a);
    fs::write(&agents_a, both_blocks_with_tail(original, "")).unwrap();
    assert!(!sync_all(&cfg_a).expect("同步应成功").changed);
    let (off_p, _) = set_personalization_enabled(&cfg_a, false).expect("关闭个性化应成功");
    assert!(off_p.changed);
    assert_eq!(fs::read_to_string(&agents_a).unwrap(), continuity_only);
    let (_dir_b, cfg_b) = setup("trailing-single-b", Some(CYNIC_DOC));
    let agents_b = agents_md_path(&cfg_b);
    fs::write(&agents_b, both_blocks_with_tail(original, "")).unwrap();
    let (off_c, _) = set_continuity_enabled(&cfg_b, false).expect("关闭续接应成功");
    assert!(off_c.changed);
    assert_eq!(fs::read_to_string(&agents_b).unwrap(), personalization_only);
}
