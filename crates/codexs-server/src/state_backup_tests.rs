//! handler 级状态文件备份测试：11 个状态文件损坏/含丢弃内容/干净写入/备份失败四类路径。

use std::fs;
use std::path::{Path, PathBuf};

use codexs_core::config::CodexsConfig;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::handlers_extra4_tests::setup;
use crate::state::{
    HandlerCtx, HandlerError, HandlerResponse, RequestLog, RuntimeData, human_line,
};
use crate::state_store::EVENT_STATE_FILE_BACKUP;

const ALL_FILES: [&str; 11] = [
    "fake_cloud_prefs.json",
    "fake_notifications.json",
    "fake_personalization.json",
    "fake_plugins.json",
    "fake_user_rules.json",
    "fake_automations.json",
    "fake_pins.json",
    "fake_record.json",
    "fake_skill_state.json",
    "fake_automation_runs.json",
    "fake_browser_settings.json",
];

/// 9 个卡列「含将被丢弃内容」文件 + 通知设置（未知顶层键/未知渠道）共 10 类。
const LOSSY_CASES: [(&str, &str); 10] = [
    (
        "fake_cloud_prefs.json",
        r#"{"custom_instructions":"旧","legacy_key":1}"#,
    ),
    (
        "fake_notifications.json",
        r#"{"settings":[{"category":"responses","options":[{"channel":"sms","name":"短信","enabled":true}],"legacy":1}],"legacy_top":true}"#,
    ),
    (
        "fake_personalization.json",
        r#"{"enabled":true,"legacy_flag":true,"personality_traits":{"warm":"x","extra":"y"}}"#,
    ),
    (
        "fake_plugins.json",
        r#"{"installed":true,"enabled":true,"installed_at":123,"legacy":1}"#,
    ),
    (
        "fake_user_rules.json",
        r#"{"rules":{"d1":{"dotId":"d1","instructions":"旧","revision":1}},"legacy":true}"#,
    ),
    (
        "fake_automations.json",
        r#"{"automations":"oops","next_id":"x","keep_me":{"a":1}}"#,
    ),
    ("fake_pins.json", r#"{"pins":[],"legacy":"x"}"#),
    (
        "fake_skill_state.json",
        r#"{"disabled":["p1/s1",5],"legacy":1}"#,
    ),
    (
        "fake_automation_runs.json",
        r#"{"runs":"oops","next_id":-1}"#,
    ),
    (
        "fake_browser_settings.json",
        r#"{"preferences":"oops","rules":[],"revision":"x"}"#,
    ),
];

async fn dispatch_raw(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> Result<HandlerResponse, HandlerError> {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method,
        path,
        query: "",
        headers: &headers,
        body: body.as_bytes(),
    };
    handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
}

/// 按状态文件名触发一次写 handler（与各文件的真实写路由/载荷一致）。
async fn trigger(
    file: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
) -> Result<HandlerResponse, HandlerError> {
    let (name, method, path, body) = match file {
        "fake_cloud_prefs.json" => (
            "wham_settings_user",
            "PATCH",
            "/backend-api/wham/settings/user",
            r#"{"custom_instructions":"改后"}"#,
        ),
        "fake_notifications.json" => (
            "notifications_settings",
            "PATCH",
            "/backend-api/notifications/settings",
            r#"{"page_slack":{"enabled":true}}"#,
        ),
        "fake_personalization.json" => (
            "user_system_messages",
            "PATCH",
            "/backend-api/user_system_messages",
            r#"{"name_user_message":"改后"}"#,
        ),
        "fake_plugins.json" => (
            "ps_plugins_enable",
            "POST",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/enable",
            "",
        ),
        "fake_user_rules.json" => (
            "wham_user_rules",
            "PUT",
            "/backend-api/wham/user-rules",
            r#"{"dotId":"d1","instructions":"改后"}"#,
        ),
        "fake_automations.json" => (
            "automations",
            "POST",
            "/backend-api/automations/save",
            r#"{"title":"t","prompt":"p","schedule":"FREQ=DAILY"}"#,
        ),
        "fake_pins.json" => ("pins", "POST", "/backend-api/pins/feature/alpha", ""),
        "fake_record.json" => (
            "record_voice",
            "POST",
            "/backend-api/record/settings/preferences",
            r#"{"featureEnabled":true}"#,
        ),
        "fake_skill_state.json" => (
            "ps_skill",
            "POST",
            "/backend-api/ps/plugins/p1/skills/s1/disable",
            "",
        ),
        "fake_automation_runs.json" => (
            "automation_runs",
            "POST",
            "/backend-api/automation/aut_0001/run",
            "",
        ),
        "fake_browser_settings.json" => (
            "wham_browser_settings",
            "PATCH",
            "/backend-api/wham/browser/settings",
            r#"{"preferences":{"webmcp_enabled":false}}"#,
        ),
        other => panic!("未知状态文件：{other}"),
    };
    dispatch_raw(name, runtime, cfg, method, path, body).await
}

fn backups_in(dir: &Path, file: &str) -> Vec<PathBuf> {
    let prefix = format!("{file}.bak-");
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

fn read_log_entries(cfg: &CodexsConfig) -> Vec<RequestLog> {
    let Ok(text) = fs::read_to_string(&cfg.log.file) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("日志行应为 JSON"))
        .collect()
}

fn assert_stamp_name(file: &str, backup: &Path) -> String {
    let name = backup.file_name().unwrap().to_string_lossy().into_owned();
    let stamp = name
        .strip_prefix(&format!("{file}.bak-"))
        .unwrap_or_else(|| panic!("{file} 备份名应以 {file}.bak- 开头：{name}"));
    assert_eq!(stamp.len(), 15, "{file} 时间戳应为 YYYYMMDD-HHMMSS：{name}");
    assert_eq!(&stamp[8..9], "-", "{file} 时间戳格式：{name}");
    assert!(
        stamp[..8].chars().all(|c| c.is_ascii_digit()),
        "{file} 时间戳格式：{name}"
    );
    assert!(
        stamp[9..].chars().all(|c| c.is_ascii_digit()),
        "{file} 时间戳格式：{name}"
    );
    name
}

fn assert_new_content(file: &str, doc: &Value) {
    assert!(doc.is_object(), "{file} 新文件应为 JSON 对象");
    match file {
        "fake_cloud_prefs.json" => assert_eq!(doc["custom_instructions"], "改后"),
        "fake_notifications.json" => {
            assert_eq!(doc["settings"].as_array().map(Vec::len), Some(6))
        }
        "fake_personalization.json" => assert_eq!(doc["name_user_message"], "改后"),
        "fake_plugins.json" => assert_eq!(doc["enabled"], true),
        "fake_user_rules.json" => assert_eq!(doc["rules"]["d1"]["instructions"], "改后"),
        "fake_automations.json" => {
            assert_eq!(doc["automations"].as_array().map(Vec::len), Some(1))
        }
        "fake_pins.json" => assert_eq!(doc["pins"].as_array().map(Vec::len), Some(1)),
        "fake_record.json" => assert_eq!(doc["preferences"]["featureEnabled"], true),
        "fake_skill_state.json" => assert_eq!(doc["disabled"], json!(["p1/s1"])),
        "fake_automation_runs.json" => {
            assert_eq!(doc["runs"].as_array().map(Vec::len), Some(1))
        }
        "fake_browser_settings.json" => assert_eq!(doc["preferences"]["webmcp_enabled"], false),
        other => panic!("未知状态文件：{other}"),
    }
}

#[tokio::test]
async fn corrupt_state_files_back_up_original_before_rebuild() {
    for file in ALL_FILES {
        for corrupt in ["{broken", "[1,2,3]"] {
            let (_dir, mut cfg, runtime) = setup("corrupt");
            cfg.log.level = "warn".to_string();
            fs::create_dir_all(&cfg.data.dir).unwrap();
            let path = cfg.data.dir.join(file);
            fs::write(&path, corrupt).unwrap();

            let response = trigger(file, &runtime, &cfg)
                .await
                .unwrap_or_else(|e| panic!("{file} 写回失败：{}", e.detail));
            assert_eq!(response.status, 200, "{file}");

            let backups = backups_in(&cfg.data.dir, file);
            assert_eq!(backups.len(), 1, "{file} 应生成 1 个备份：{backups:?}");
            let backup_name = assert_stamp_name(file, &backups[0]);
            assert_eq!(
                fs::read_to_string(&backups[0]).unwrap(),
                corrupt,
                "{file} 备份应保留原字节"
            );

            let rebuilt = fs::read_to_string(&path).expect("新文件应存在");
            let doc: Value = serde_json::from_str(&rebuilt)
                .unwrap_or_else(|e| panic!("{file} 新文件应为合法 JSON：{e}"));
            assert_new_content(file, &doc);

            let entries = read_log_entries(&cfg);
            let events: Vec<&RequestLog> = entries
                .iter()
                .filter(|entry| entry.event == EVENT_STATE_FILE_BACKUP)
                .collect();
            assert_eq!(events.len(), 1, "{file} 应记 1 条备份事件：{entries:?}");
            let detail = events[0].detail.as_deref().unwrap_or("");
            assert!(detail.contains(&format!("file={file}")), "{file} {detail}");
            assert!(detail.contains("reason="), "{file} {detail}");
            assert!(
                detail.contains(&format!("backup={backup_name}")),
                "{file} {detail}"
            );
            assert!(
                human_line(events[0]).contains(" WARN state_file_backup"),
                "{file} 备份事件应为 WARN"
            );

            let response2 = trigger(file, &runtime, &cfg)
                .await
                .unwrap_or_else(|e| panic!("{file} 第二次写回失败：{}", e.detail));
            assert_eq!(response2.status, 200, "{file}");
            assert_eq!(
                backups_in(&cfg.data.dir, file).len(),
                1,
                "{file} 写回干净后下一次写不应再备份"
            );
            assert_eq!(
                read_log_entries(&cfg)
                    .iter()
                    .filter(|entry| entry.event == EVENT_STATE_FILE_BACKUP)
                    .count(),
                1,
                "{file} 第二次写不应再记备份事件"
            );
        }
    }
}

#[tokio::test]
async fn lossy_state_files_back_up_before_dropping_content() {
    for (file, original) in LOSSY_CASES {
        let (_dir, mut cfg, runtime) = setup("lossy");
        cfg.log.level = "warn".to_string();
        fs::create_dir_all(&cfg.data.dir).unwrap();
        let path = cfg.data.dir.join(file);
        fs::write(&path, original).unwrap();

        let response = trigger(file, &runtime, &cfg)
            .await
            .unwrap_or_else(|e| panic!("{file} 写回失败：{}", e.detail));
        assert_eq!(response.status, 200, "{file}");

        let backups = backups_in(&cfg.data.dir, file);
        assert_eq!(backups.len(), 1, "{file} 应写前备份：{backups:?}");
        assert_stamp_name(file, &backups[0]);
        assert_eq!(
            fs::read_to_string(&backups[0]).unwrap(),
            original,
            "{file} 备份应为原文"
        );

        let entries = read_log_entries(&cfg);
        let event = entries
            .iter()
            .find(|entry| entry.event == EVENT_STATE_FILE_BACKUP)
            .unwrap_or_else(|| panic!("{file} 缺 state_file_backup 事件"));
        let detail = event.detail.as_deref().unwrap_or("");
        assert!(
            detail.contains("reason=含将被丢弃的内容"),
            "{file} {detail}"
        );

        let doc: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{file} 新文件应为合法 JSON：{e}"));
        assert!(doc.is_object(), "{file} 新文件应为对象");

        trigger(file, &runtime, &cfg)
            .await
            .unwrap_or_else(|e| panic!("{file} 第二次写回失败：{}", e.detail));
        assert_eq!(
            backups_in(&cfg.data.dir, file).len(),
            1,
            "{file} 写回干净后下一次写不应再备份"
        );
    }
}

#[tokio::test]
async fn notifications_unknown_category_is_preserved_without_backup() {
    let (_dir, mut cfg, runtime) = setup("notif-custom");
    cfg.log.level = "warn".to_string();
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let file = "fake_notifications.json";
    let path = cfg.data.dir.join(file);
    let original = r#"{"settings":[{"category":"custom","name":"自定义","options":[{"channel":"any","name":"任意","enabled":true}]}]}"#;
    fs::write(&path, original).unwrap();

    let response = trigger(file, &runtime, &cfg).await.expect("写回应成功");
    assert_eq!(response.status, 200);
    assert!(
        backups_in(&cfg.data.dir, file).is_empty(),
        "未知分类原样保留不算 Lossy"
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let settings = doc["settings"].as_array().unwrap();
    assert_eq!(settings.len(), 7, "6 默认分类 + 1 自定义分类");
    let custom = settings
        .iter()
        .find(|category| category["category"] == "custom")
        .expect("未知分类应原样保留");
    assert_eq!(custom["name"], "自定义");
    assert_eq!(custom["options"][0]["channel"], "any");
}

#[tokio::test]
async fn notifications_known_category_replaced_fields_back_up() {
    let (_dir, mut cfg, runtime) = setup("notif-replaced");
    cfg.log.level = "warn".to_string();
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let file = "fake_notifications.json";
    let path = cfg.data.dir.join(file);
    let original = r#"{"settings":[{"category":"responses","name":"我的回复","description":"自定义说明","options":[{"channel":"push","name":"我的推送","enabled":"yes"}]}]}"#;
    fs::write(&path, original).unwrap();

    let response = trigger(file, &runtime, &cfg).await.expect("写回应成功");
    assert_eq!(response.status, 200);

    let backups = backups_in(&cfg.data.dir, file);
    assert_eq!(
        backups.len(),
        1,
        "已知分类被默认值替换的字段应写前备份：{backups:?}"
    );
    assert_eq!(
        fs::read_to_string(&backups[0]).unwrap(),
        original,
        "备份应为原文"
    );
    let entries = read_log_entries(&cfg);
    let event = entries
        .iter()
        .find(|entry| entry.event == EVENT_STATE_FILE_BACKUP)
        .expect("应有 state_file_backup 事件");
    assert!(
        event
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("将被默认值替换"),
        "{:?}",
        event.detail
    );

    // 写回后的干净文件再写不应重复备份。
    trigger(file, &runtime, &cfg)
        .await
        .expect("第二次写回应成功");
    assert_eq!(
        backups_in(&cfg.data.dir, file).len(),
        1,
        "写回干净后下一次写不应再备份"
    );
}

#[tokio::test]
async fn notifications_duplicate_unknown_category_is_preserved_without_backup() {
    let (_dir, mut cfg, runtime) = setup("notif-dup-custom");
    cfg.log.level = "warn".to_string();
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let file = "fake_notifications.json";
    let path = cfg.data.dir.join(file);
    let original =
        r#"{"settings":[{"category":"custom","name":"甲"},{"category":"custom","name":"乙"}]}"#;
    fs::write(&path, original).unwrap();

    let response = trigger(file, &runtime, &cfg).await.expect("写回应成功");
    assert_eq!(response.status, 200);
    assert!(
        backups_in(&cfg.data.dir, file).is_empty(),
        "重复的未知分类原样保留不算 Lossy"
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let settings = doc["settings"].as_array().unwrap();
    assert_eq!(settings.len(), 8, "6 默认分类 + 2 条未知分类");
    let custom_names: Vec<&str> = settings
        .iter()
        .filter(|category| category["category"] == "custom")
        .filter_map(|category| category["name"].as_str())
        .collect();
    assert_eq!(custom_names, vec!["甲", "乙"], "两条未知分类都应保留");

    trigger(file, &runtime, &cfg)
        .await
        .expect("第二次写回应成功");
    assert!(
        backups_in(&cfg.data.dir, file).is_empty(),
        "重复未知分类写回后下一次写仍不应备份"
    );
}

#[tokio::test]
async fn clean_writes_do_not_create_backups() {
    for file in ALL_FILES {
        let (_dir, cfg, runtime) = setup("clean");
        fs::create_dir_all(&cfg.data.dir).unwrap();
        // 首次：文件缺失；第二次：已有干净文件。两次都不应产生备份或 state_file_backup 日志。
        let first = trigger(file, &runtime, &cfg)
            .await
            .unwrap_or_else(|e| panic!("{file} 首次写失败：{}", e.detail));
        assert_eq!(first.status, 200, "{file}");
        assert!(
            backups_in(&cfg.data.dir, file).is_empty(),
            "{file} 新建不应备份"
        );
        let second = trigger(file, &runtime, &cfg)
            .await
            .unwrap_or_else(|e| panic!("{file} 第二次写失败：{}", e.detail));
        assert_eq!(second.status, 200, "{file}");
        assert!(
            backups_in(&cfg.data.dir, file).is_empty(),
            "{file} 干净文件不应备份"
        );
        // TASK-242 起 PATCH user_system_messages 会记 enhance_personalization_synced（INFO）；
        // 本测试的意图是「干净写入不产生 state_file_backup 事件」。
        let log_text = fs::read_to_string(&cfg.log.file).unwrap_or_default();
        assert!(
            !log_text.contains(EVENT_STATE_FILE_BACKUP),
            "{file} 不应记备份事件：{log_text}"
        );
    }
}

#[tokio::test]
async fn backup_failure_returns_500_and_keeps_target() {
    for file in ["fake_cloud_prefs.json", "fake_browser_settings.json"] {
        let (_dir, cfg, runtime) = setup("fail");
        fs::create_dir_all(&cfg.data.dir).unwrap();
        let target = cfg.data.dir.join(file);
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("marker"), "keep").unwrap();

        let error = trigger(file, &runtime, &cfg)
            .await
            .expect_err("备份失败应返回错误");
        assert_eq!(error.status, 500, "{file}");
        assert!(
            error.detail.contains("备份失败，未覆盖原文件"),
            "{file} detail={}",
            error.detail
        );
        assert!(target.is_dir(), "{file} 原路径不应被覆盖");
        assert_eq!(fs::read_to_string(target.join("marker")).unwrap(), "keep");
        assert!(
            backups_in(&cfg.data.dir, file).is_empty(),
            "{file} 不应留下备份"
        );
    }
}
