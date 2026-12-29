//! `enhance` 与 `backup` 的单元测试：全部使用临时目录，不触碰真实 `~/.codex` 与 `data/`。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use crate::enhance::{
    BLOCK_BEGIN, BLOCK_END, ENHANCE_STATE_FILE, EnhanceState, agents_md_path, apply_managed_block,
    build_block, load_state, render_personalization_instruction, resolve_write_target,
    response_presentation_mode, set_personalization_enabled, state_path, status,
    sync_personalization,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-core-enhance-{tag}-{}-{nanos}",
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

fn setup(
    tag: &str,
    personalization: Option<&str>,
    user_settings: Option<&str>,
) -> (TempDir, CodexsConfig) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    fs::create_dir_all(&cfg.data.dir).unwrap();
    if let Some(text) = personalization {
        fs::write(cfg.data.dir.join("fake_personalization.json"), text).unwrap();
    }
    if let Some(text) = user_settings {
        fs::write(&cfg.data.user_settings, text).unwrap();
    }
    (dir, cfg)
}

fn doc(value: Value) -> Map<String, Value> {
    value.as_object().expect("应为 JSON 对象").clone()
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

fn try_symlink_file(link: &Path, target: &Path) -> bool {
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link).is_ok()
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

// ---------------------------------------------------------------------------
// render_personalization_instruction / response_presentation_mode
// ---------------------------------------------------------------------------

#[test]
fn render_full_mapping_in_fixed_order() {
    let doc = doc(json!({
        "enabled": true,
        "personality_type_selection": "cynic",
        "personality_traits": {
            "warm": "more",
            "enthusiastic": "less",
            "emoji": "more",
            "scannable": "less",
        },
        "name_user_message": "  小明  ",
        "role_user_message": " 后端工程师 ",
        "other_user_message": "喜欢简洁的回答",
        "traits_model_message": "  少用感叹号  ",
    }));
    let text = render_personalization_instruction(&doc, Some("standard")).expect("应生成正文");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "## 个性化增强（Codexs）");
    assert!(lines[1].starts_with("以下内容来自用户在本机的个性化设置"));
    assert_eq!(
        lines[2],
        "- 风格与语气：愤世嫉俗——带一点冷幽默和怀疑精神的犀利口吻。"
    );
    assert_eq!(lines[3], "- 温暖：更多——语气更友善、更体贴。");
    assert_eq!(lines[4], "- 热情：更少——语气更平静、少一些热情。");
    assert_eq!(lines[5], "- 表情符号：更多——更频繁地使用表情符号。");
    assert_eq!(
        lines[6],
        "- 条理清晰：更少——以连贯段落为主，减少列表和标题。"
    );
    assert_eq!(
        lines[7],
        "- 可视化回答：标准——回答以纯文本为主，不使用富媒体或交互式可视化内容"
    );
    assert_eq!(lines[8], "- 称呼：用户希望被称为「小明」");
    assert_eq!(lines[9], "- 用户背景：后端工程师");
    assert_eq!(lines[10], "- 其它需要知道的：喜欢简洁的回答");
    assert_eq!(lines[11], "- 自定义指令：少用感叹号");
    assert_eq!(lines.len(), 12);
}

#[test]
fn render_enabled_false_and_all_defaults_return_none() {
    let disabled = doc(json!({
        "enabled": false,
        "personality_type_selection": "cynic",
        "name_user_message": "小明",
    }));
    assert_eq!(
        render_personalization_instruction(&disabled, Some("standard")),
        None
    );

    let defaults = doc(json!({
        "enabled": true,
        "personality_type_selection": "default",
        "personality_traits": {
            "warm": "default",
            "enthusiastic": "default",
            "emoji": "default",
            "scannable": "default",
        },
        "name_user_message": "   ",
        "role_user_message": "",
        "other_user_message": "",
        "traits_model_message": "",
        "responsePresentation": "rich",
    }));
    assert_eq!(
        render_personalization_instruction(&defaults, Some("rich")),
        None
    );
    assert_eq!(render_personalization_instruction(&defaults, None), None);
    // 缺 enabled 字段按启用处理，但全默认仍不注入。
    assert_eq!(
        render_personalization_instruction(&doc(json!({})), Some("rich")),
        None
    );
}

#[test]
fn render_personality_types_known_and_unknown() {
    for (key, expect) in [
        ("cynic", "愤世嫉俗——带一点冷幽默和怀疑精神的犀利口吻。"),
        ("robot", "机器人——简洁直接、不带情绪的机械式回答。"),
        ("listener", "倾听者——耐心体贴，先理解你的处境再给出回应。"),
        ("nerd", "书呆子——乐于深入细节，喜欢补充知识背景和原理解释。"),
    ] {
        let text = render_personalization_instruction(
            &doc(json!({"personality_type_selection": key})),
            None,
        )
        .expect("应生成正文");
        assert!(
            text.contains(&format!("- 风格与语气：{expect}")),
            "{key}: {text}"
        );
    }
    let unknown = render_personalization_instruction(
        &doc(json!({"personality_type_selection": "pirate"})),
        None,
    )
    .expect("未知非默认值应生成一行");
    assert!(unknown.contains("- 风格与语气：pirate"), "{unknown}");
    assert!(!unknown.contains("pirate——"), "{unknown}");
}

#[test]
fn render_traits_skip_default_missing_and_invalid() {
    let text = render_personalization_instruction(
        &doc(json!({
            "personality_traits": {
                "warm": "default",
                "enthusiastic": "more",
                "emoji": "weird",
                "scannable": "less",
            }
        })),
        None,
    )
    .expect("应生成正文");
    assert!(!text.contains("温暖"), "{text}");
    assert!(
        text.contains("- 热情：更多——语气更有活力、更积极。"),
        "{text}"
    );
    assert!(!text.contains("表情符号"), "{text}");
    assert!(
        text.contains("- 条理清晰：更少——以连贯段落为主，减少列表和标题。"),
        "{text}"
    );

    let only_more = render_personalization_instruction(
        &doc(json!({"personality_traits": {"warm": "less"}})),
        None,
    )
    .expect("应生成正文");
    assert!(
        only_more.contains("- 温暖：更少——语气更克制，少一些情感表达。"),
        "{only_more}"
    );
    // personality_traits 不是对象时跳过。
    let bad_traits =
        render_personalization_instruction(&doc(json!({"personality_traits": "warm"})), None);
    assert_eq!(bad_traits, None);
}

#[test]
fn render_response_mode_and_custom_text_rules() {
    let base = doc(json!({"name_user_message": "  小明  "}));
    let rich = render_personalization_instruction(&base, Some("rich")).unwrap();
    assert!(!rich.contains("可视化回答"), "{rich}");
    let none = render_personalization_instruction(&base, None).unwrap();
    assert!(!none.contains("可视化回答"), "{none}");
    let standard = render_personalization_instruction(&base, Some("standard")).unwrap();
    assert!(
        standard.contains("- 可视化回答：标准——回答以纯文本为主，不使用富媒体或交互式可视化内容"),
        "{standard}"
    );
    assert!(
        standard.contains("- 称呼：用户希望被称为「小明」"),
        "{standard}"
    );
    // 仅空白与缺失字段不写行。
    let blank = doc(json!({
        "name_user_message": " \t ",
        "role_user_message": "\n",
        "other_user_message": 5,
        "traits_model_message": null,
    }));
    assert_eq!(
        render_personalization_instruction(&blank, Some("rich")),
        None
    );
}

#[test]
fn render_escapes_managed_block_markers_in_custom_text() {
    let text = render_personalization_instruction(
        &doc(json!({"traits_model_message": format!("前 {BLOCK_BEGIN} 后 {BLOCK_END}")})),
        None,
    )
    .expect("应生成正文");
    assert!(!text.contains(BLOCK_BEGIN), "{text}");
    assert!(!text.contains(BLOCK_END), "{text}");
    assert!(
        text.contains("[codexs:enhance:personalization:begin]"),
        "{text}"
    );
    assert!(
        text.contains("[codexs:enhance:personalization:end]"),
        "{text}"
    );
}

#[test]
fn response_presentation_mode_precedence() {
    let empty = Map::new();
    assert_eq!(response_presentation_mode(&empty, &empty), "rich");

    let doc_standard = doc(json!({"responsePresentation": "standard"}));
    assert_eq!(
        response_presentation_mode(&doc_standard, &empty),
        "standard"
    );

    let settings_obj = doc(json!({"response_presentation": {"mode": "standard"}}));
    let doc_rich = doc(json!({"responsePresentation": "rich"}));
    assert_eq!(
        response_presentation_mode(&doc_rich, &settings_obj),
        "standard"
    );

    let settings_str = doc(json!({"response_presentation": "standard"}));
    assert_eq!(
        response_presentation_mode(&empty, &settings_str),
        "standard"
    );

    let settings_empty_mode = doc(json!({"response_presentation": {"mode": ""}}));
    assert_eq!(
        response_presentation_mode(&doc_standard, &settings_empty_mode),
        "standard"
    );
    let settings_bad = doc(json!({"response_presentation": 42}));
    let doc_bad = doc(json!({"responsePresentation": 7}));
    assert_eq!(response_presentation_mode(&doc_bad, &settings_bad), "rich");
    let doc_empty = doc(json!({"responsePresentation": ""}));
    assert_eq!(response_presentation_mode(&doc_empty, &empty), "rich");
}

// ---------------------------------------------------------------------------
// build_block / apply_managed_block
// ---------------------------------------------------------------------------

#[test]
fn build_block_uses_eol_and_keeps_body_lines() {
    assert_eq!(
        build_block("第一行\n第二行", "\n"),
        format!("{BLOCK_BEGIN}\n第一行\n第二行\n{BLOCK_END}")
    );
    assert_eq!(
        build_block("第一行\n第二行", "\r\n"),
        format!("{BLOCK_BEGIN}\r\n第一行\r\n第二行\r\n{BLOCK_END}")
    );
    assert_eq!(
        build_block("第一行\r\n第二行", "\r\n"),
        format!("{BLOCK_BEGIN}\r\n第一行\r\n第二行\r\n{BLOCK_END}")
    );
}

#[test]
fn apply_managed_block_roundtrips_variants() {
    let body = "## 个性化增强（Codexs）\n- 风格与语气：机器人";
    for original in [
        "",
        "原有内容",
        "原有内容\n",
        "原有内容\n\n",
        "# 标题\n\n正文\n",
        "第一行\r\n第二行\r\n",
        "\n",
    ] {
        let appended = apply_managed_block(original, Some(body)).expect("追加应成功");
        assert!(appended.contains(BLOCK_BEGIN), "original={original:?}");
        assert!(appended.contains(BLOCK_END), "original={original:?}");
        if original.contains("\r\n") {
            assert!(appended.contains("\r\n"), "CRLF 应保持：{appended:?}");
            assert!(!appended.replace("\r\n", "").contains('\n'), "不应混入 LF");
        }
        let removed = apply_managed_block(&appended, None).expect("移除应成功");
        assert_eq!(removed, original, "append→remove 应精确还原：{original:?}");
        // 重复应用同一块幂等。
        let again = apply_managed_block(&appended, Some(body)).expect("重复应用应成功");
        assert_eq!(again, appended, "幂等：{original:?}");
    }
    // 空原文追加：block + eol。
    let appended = apply_managed_block("", Some(body)).unwrap();
    assert_eq!(appended, format!("{}\n", build_block(body, "\n")));
    // 非空原文：固定两个换行分隔。
    let appended = apply_managed_block("abc", Some(body)).unwrap();
    assert_eq!(appended, format!("abc\n\n{}\n", build_block(body, "\n")));
    // CRLF 原文：块内换行也用 CRLF。
    let appended = apply_managed_block("a\r\n", Some("x\ny")).unwrap();
    assert_eq!(
        appended,
        format!("a\r\n\r\n\r\n{BLOCK_BEGIN}\r\nx\r\ny\r\n{BLOCK_END}\r\n")
    );
}

#[test]
fn apply_managed_block_replaces_range_and_keeps_surroundings() {
    let original = format!("前言\n\n{BLOCK_BEGIN}\n旧内容\n{BLOCK_END}\n尾巴\n");
    let updated = apply_managed_block(&original, Some("新内容\n第二行")).expect("替换应成功");
    assert_eq!(
        updated,
        format!("前言\n\n{BLOCK_BEGIN}\n新内容\n第二行\n{BLOCK_END}\n尾巴\n")
    );
    // 无块时移除为原样返回。
    assert_eq!(apply_managed_block("没有块\n", None).unwrap(), "没有块\n");
    assert_eq!(apply_managed_block("", None).unwrap(), "");
}

#[test]
fn apply_managed_block_rejects_abnormal_markers() {
    let cases = [
        format!("{BLOCK_BEGIN}\n只有开始\n"),
        format!("只有结束\n{BLOCK_END}\n"),
        format!("{BLOCK_BEGIN}\n{BLOCK_BEGIN}\n{BLOCK_END}\n"),
        format!("{BLOCK_BEGIN}\n{BLOCK_END}\n{BLOCK_END}\n"),
        format!("{BLOCK_END}\n{BLOCK_BEGIN}\n"),
    ];
    for original in cases {
        let error = apply_managed_block(&original, Some("正文")).expect_err("标记异常应报错");
        assert!(
            error.contains("AGENTS.md 中 Codexs 托管块标记异常"),
            "error={error}"
        );
        let error = apply_managed_block(&original, None).expect_err("移除也应报错");
        assert!(
            error.contains("AGENTS.md 中 Codexs 托管块标记异常"),
            "error={error}"
        );
    }
}

// ---------------------------------------------------------------------------
// 状态文件 / 路径解析
// ---------------------------------------------------------------------------

#[test]
fn load_state_missing_default_and_corrupt_error() {
    let dir = TempDir::new("state-load");
    let missing = dir.path().join(ENHANCE_STATE_FILE);
    assert_eq!(load_state(&missing).unwrap(), EnhanceState::default());

    let valid = dir.path().join("valid.json");
    fs::write(&valid, "{\"personalization_enabled\": false}\n").unwrap();
    assert_eq!(
        load_state(&valid).unwrap().personalization_enabled,
        Some(false)
    );

    let empty_obj = dir.path().join("empty.json");
    fs::write(&empty_obj, "{}").unwrap();
    assert_eq!(
        load_state(&empty_obj).unwrap().personalization_enabled,
        None
    );

    let corrupt = dir.path().join("corrupt.json");
    fs::write(&corrupt, "{bad").unwrap();
    let error = load_state(&corrupt).expect_err("损坏应报错");
    assert!(error.contains("解析"), "error={error}");
}

#[test]
fn resolve_write_target_follows_symlink_and_keeps_link() {
    let dir = TempDir::new("resolve");
    let missing = dir.path().join("missing/AGENTS.md");
    assert_eq!(resolve_write_target(&missing).unwrap(), missing);

    let real_dir = dir.path().join("real");
    fs::create_dir_all(&real_dir).unwrap();
    let real = real_dir.join("AGENTS.md");
    fs::write(&real, "原文\n").unwrap();
    let link = dir.path().join("AGENTS.md");
    if !try_symlink_file(&link, &real) {
        eprintln!("跳过符号链接断言：当前环境无创建符号链接权限");
        return;
    }
    let resolved = resolve_write_target(&link).expect("应解析到真实目标");
    assert_eq!(resolved, fs::canonicalize(&real).unwrap());
    assert_ne!(resolved, link);
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "解析不应替换链接本身"
    );
}

#[test]
fn resolve_write_target_rejects_dangling_symlink() {
    let dir = TempDir::new("dangling");
    let link = dir.path().join("AGENTS.md");
    let target = dir.path().join("gone/AGENTS.md");
    if !try_symlink_file(&link, &target) {
        eprintln!("跳过悬空链接断言：当前环境无创建符号链接权限");
        return;
    }
    let error = resolve_write_target(&link).expect_err("悬空链接应报错");
    assert!(error.contains("悬空"), "error={error}");
}

// ---------------------------------------------------------------------------
// sync_personalization / set_personalization_enabled / status
// ---------------------------------------------------------------------------

const CYNIC_DOC: &str = r#"{
  "enabled": true,
  "personality_type_selection": "cynic",
  "personality_traits": {"warm": "more"},
  "name_user_message": "  小明  "
}"#;

#[test]
fn sync_writes_block_replaces_with_backup_and_disables_to_remove() {
    let (dir, cfg) = setup("sync", Some(CYNIC_DOC), Some("{}"));
    let agents = agents_md_path(&cfg);
    assert!(!agents.exists());

    let report = sync_personalization(&cfg).expect("首次同步应成功");
    assert!(report.changed);
    assert!(report.block_applied);
    assert!(report.enabled);
    assert_eq!(report.backup, None, "新建文件不备份");
    assert_eq!(report.target, agents);
    let first = fs::read_to_string(&agents).unwrap();
    assert!(first.starts_with(BLOCK_BEGIN), "{first}");
    assert!(first.contains("- 风格与语气：愤世嫉俗"), "{first}");
    assert!(first.contains("- 温暖：更多"), "{first}");
    assert!(first.contains("- 称呼：用户希望被称为「小明」"), "{first}");
    assert!(backups_in(&cfg.client.codex_home, "AGENTS.md").is_empty());

    // 无变化：不写不备份。
    let second = sync_personalization(&cfg).expect("再次同步应成功");
    assert!(!second.changed);
    assert_eq!(second.backup, None);
    assert!(second.block_applied);
    assert_eq!(fs::read_to_string(&agents).unwrap(), first);
    assert!(backups_in(&cfg.client.codex_home, "AGENTS.md").is_empty());

    // 改设置：替换并备份原文。
    fs::write(
        cfg.data.dir.join("fake_personalization.json"),
        r#"{"enabled": true, "personality_type_selection": "robot"}"#,
    )
    .unwrap();
    let third = sync_personalization(&cfg).expect("改设置后同步应成功");
    assert!(third.changed);
    assert!(third.block_applied);
    let backup = third.backup.expect("替换前应备份原文");
    assert_eq!(
        backup.parent(),
        Some(fs::canonicalize(&cfg.client.codex_home).unwrap().as_path())
    );
    assert_eq!(fs::read_to_string(&backup).unwrap(), first);
    let replaced = fs::read_to_string(&agents).unwrap();
    assert!(replaced.contains("- 风格与语气：机器人"), "{replaced}");
    assert!(!replaced.contains("愤世嫉俗"), "{replaced}");
    assert_eq!(backups_in(&cfg.client.codex_home, "AGENTS.md").len(), 1);

    // 关闭：移除块并备份。
    let (off_report, notice) = set_personalization_enabled(&cfg, false).expect("关闭应成功");
    assert!(notice.is_none());
    assert!(off_report.changed);
    assert!(!off_report.block_applied);
    assert!(!off_report.enabled);
    let off_backup = off_report.backup.expect("移除前应备份");
    assert_eq!(fs::read_to_string(&off_backup).unwrap(), replaced);
    assert_eq!(fs::read_to_string(&agents).unwrap(), "");
    let state_text = fs::read_to_string(state_path(&cfg)).unwrap();
    let state: Value = serde_json::from_str(&state_text).unwrap();
    assert_eq!(state["personalization_enabled"], false);
    let _ = dir;
}

#[test]
fn sync_no_change_when_all_default_does_not_create_file() {
    let (_dir, cfg) = setup("default", Some("{}"), Some("{}"));
    let report = sync_personalization(&cfg).expect("默认设置同步应成功");
    assert!(!report.changed);
    assert!(!report.block_applied);
    assert!(report.enabled);
    assert!(!agents_md_path(&cfg).exists(), "无内容时不应创建 AGENTS.md");
    assert!(!cfg.client.codex_home.exists(), "不应创建 codex_home");
}

#[test]
fn sync_disabled_without_block_is_noop() {
    let (dir, cfg) = setup("disabled-noop", Some(CYNIC_DOC), Some("{}"));
    fs::write(state_path(&cfg), "{\"personalization_enabled\": false}\n").unwrap();
    let report = sync_personalization(&cfg).expect("关闭状态下同步应成功");
    assert!(!report.changed);
    assert!(!report.enabled);
    assert!(!report.block_applied);
    assert!(!agents_md_path(&cfg).exists());
    let _ = dir;
}

#[test]
fn sync_errors_on_corrupt_docs_and_abnormal_markers_without_modifying() {
    // 个性化文档损坏。
    let (_dir, cfg) = setup("corrupt-doc", Some("{broken"), Some("{}"));
    let error = sync_personalization(&cfg).expect_err("损坏文档应报错");
    assert!(error.contains("fake_personalization.json"), "error={error}");
    assert!(!agents_md_path(&cfg).exists());

    // 用户设置损坏。
    let (_dir2, cfg2) = setup("corrupt-settings", Some(CYNIC_DOC), Some("{broken"));
    let error = sync_personalization(&cfg2).expect_err("损坏用户设置应报错");
    assert!(error.contains("fake_user_settings.json"), "error={error}");
    assert!(!agents_md_path(&cfg2).exists());

    // 标记异常：报错且不改文件。
    let (dir3, cfg3) = setup("bad-markers", Some(CYNIC_DOC), Some("{}"));
    fs::create_dir_all(&cfg3.client.codex_home).unwrap();
    let agents = agents_md_path(&cfg3);
    let broken = format!("保留原文\n{BLOCK_BEGIN}\n");
    fs::write(&agents, &broken).unwrap();
    let error = sync_personalization(&cfg3).expect_err("标记异常应报错");
    assert!(
        error.contains("AGENTS.md 中 Codexs 托管块标记异常"),
        "error={error}"
    );
    assert_eq!(fs::read_to_string(&agents).unwrap(), broken);
    assert!(backups_in(&cfg3.client.codex_home, "AGENTS.md").is_empty());
    let _ = dir3;
}

#[test]
fn sync_follows_symlink_and_writes_real_file() {
    let (dir, cfg) = setup("symlink", Some(CYNIC_DOC), Some("{}"));
    let real_dir = dir.path().join("real");
    fs::create_dir_all(&real_dir).unwrap();
    let real = real_dir.join("AGENTS.md");
    fs::write(&real, "原有说明\n").unwrap();
    fs::create_dir_all(&cfg.client.codex_home).unwrap();
    let link = agents_md_path(&cfg);
    if !try_symlink_file(&link, &real) {
        eprintln!("跳过符号链接同步断言：当前环境无创建符号链接权限");
        return;
    }
    let report = sync_personalization(&cfg).expect("经符号链接同步应成功");
    assert!(report.changed);
    assert_eq!(report.target, fs::canonicalize(&real).unwrap());
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "不应替换符号链接本身"
    );
    let content = fs::read_to_string(&real).unwrap();
    assert!(content.starts_with("原有说明\n\n"), "{content}");
    assert!(content.contains("- 风格与语气：愤世嫉俗"), "{content}");
    let backup = report.backup.expect("覆盖真实文件前应备份");
    assert_eq!(
        backup.parent(),
        Some(fs::canonicalize(&real_dir).unwrap().as_path())
    );
    assert_eq!(fs::read_to_string(&backup).unwrap(), "原有说明\n");

    // 悬空链接：报错且不创建目标。
    let dangling = dir.path().join("dangling/AGENTS.md");
    let missing_target = dir.path().join("missing/AGENTS.md");
    if try_symlink_file(&dangling, &missing_target) {
        let error = resolve_write_target(&dangling).expect_err("悬空链接应报错");
        assert!(error.contains("悬空"), "error={error}");
    }
}

#[test]
fn set_enabled_backs_up_corrupt_state_and_reports_notice() {
    let (_dir, cfg) = setup("state-corrupt", Some(CYNIC_DOC), Some("{}"));
    fs::create_dir_all(&cfg.data.dir).unwrap();
    fs::write(state_path(&cfg), "{broken").unwrap();

    let st = status(&cfg);
    assert!(st.state_error.is_some(), "损坏状态应体现在 state_error");
    assert!(!st.in_sync, "状态损坏时不应判为已同步");
    assert!(sync_personalization(&cfg).is_err(), "损坏状态同步应报错");

    let (report, notice) = set_personalization_enabled(&cfg, true).expect("应修复状态并同步");
    let notice = notice.expect("损坏应返回提示语");
    assert!(notice.contains("损坏"), "notice={notice}");
    assert!(report.changed);
    let state_backups = backups_in(&cfg.data.dir, ENHANCE_STATE_FILE);
    assert_eq!(
        state_backups.len(),
        1,
        "应备份损坏的状态文件：{state_backups:?}"
    );
    assert_eq!(fs::read_to_string(&state_backups[0]).unwrap(), "{broken");
    let state: Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["personalization_enabled"], true);
    assert!(agents_md_path(&cfg).exists());
    assert!(status(&cfg).in_sync);
}

#[test]
fn status_reports_enabled_sync_and_paths() {
    let (dir, cfg) = setup("status", Some(CYNIC_DOC), Some("{}"));
    let st = status(&cfg);
    assert!(st.enabled);
    assert_eq!(st.state_error, None);
    assert_eq!(st.doc_error, None);
    assert_eq!(st.error, None);
    assert_eq!(st.target_path, agents_md_path(&cfg));
    assert_eq!(st.resolved_path, st.target_path, "目标不存在时为原路径");
    assert!(!st.block_present);
    assert!(!st.in_sync, "有可注入内容但未写入时不处于同步状态");
    let instruction = st.instruction.expect("应给出正文");
    assert!(instruction.starts_with("## 个性化增强（Codexs）"));

    sync_personalization(&cfg).unwrap();
    let synced = status(&cfg);
    assert!(synced.in_sync);
    assert!(synced.block_present);
    assert_eq!(
        synced.resolved_path,
        fs::canonicalize(agents_md_path(&cfg)).unwrap()
    );

    // 文档损坏：doc_error 有值、instruction 为空、in_sync=false。
    fs::write(cfg.data.dir.join("fake_personalization.json"), "{bad").unwrap();
    let broken = status(&cfg);
    assert!(broken.doc_error.is_some());
    assert!(broken.instruction.is_none());
    assert!(!broken.in_sync);

    // 关闭后：instruction 为空、无块时同步。
    let (_dir2, cfg2) = setup("status-off", Some(CYNIC_DOC), Some("{}"));
    set_personalization_enabled(&cfg2, false).unwrap();
    let off = status(&cfg2);
    assert!(!off.enabled);
    assert!(off.instruction.is_none());
    assert!(!off.block_present);
    assert!(off.in_sync);
    let _ = dir;
}
