//! pages_settings 的单元测试：已知偏好键中文名、固定顺序与设置行转换。

use serde_json::Value;

use super::*;
use crate::actions::{
    new_setting_row, render_settings, setting_row_from_value, setting_row_to_value,
};

#[test]
fn setting_key_labels_cover_known_keys_and_prefix() {
    for (key, expected) in [
        ("default_password_manager", "默认密码管理器"),
        ("enable_flora_network_access", "Flora 网络访问"),
        ("hive_referenced_in_internal_knowledge", "内部知识引用"),
        ("hive_referenced_in_internal_knowledge_x", "内部知识引用"),
        ("model_picker_reasoning_effort_visibility", "思考档位显示"),
        ("response_presentation", "回答展示风格"),
        ("training_allowed", "允许改进模型"),
        ("voice_enabled", "语音功能"),
    ] {
        let hit = setting_label(key).map(|(name, _)| name);
        assert_eq!(hit, Some(expected), "key={key}");
    }
    assert_eq!(setting_label("custom_key"), None);
    assert!(setting_label("voice_enabled").is_some_and(|(_, desc)| !desc.is_empty()));
}

#[test]
fn known_setting_descriptions_explain_impact() {
    for (key, expected) in [
        (
            "default_password_manager",
            "浏览器自动填密码时用哪个密码管理器",
        ),
        (
            "enable_flora_network_access",
            "允许 Codex 访问 Flora 网络（内部功能，一般保持关闭）",
        ),
        (
            "hive_referenced_in_internal_knowledge",
            "允许 Codex 引用内部知识库（hive）的内容",
        ),
        (
            "model_picker_reasoning_effort_visibility",
            "模型选择器里显示哪些思考档位（JSON：enabled 列表；实验性功能「全档位」开关会写入全开）",
        ),
        (
            "response_presentation",
            "回答的呈现方式（JSON：{\"mode\":\"rich\"} 富回答 / \"standard\" 普通）",
        ),
        (
            "training_allowed",
            "允许用你的对话改进模型（隐私相关，介意就关掉）",
        ),
        ("voice_enabled", "开启 Codex 的语音输入与语音对话"),
    ] {
        let hit = setting_label(key).map(|(_, desc)| desc);
        assert_eq!(hit, Some(expected), "key={key}");
    }
}

#[test]
fn known_indices_use_fixed_order_and_skip_custom_keys() {
    let rows = vec![
        setting_row_from_value("custom", &Value::Bool(true)),
        setting_row_from_value("voice_enabled", &Value::Bool(true)),
        setting_row_from_value(
            "hive_referenced_in_internal_knowledge_x",
            &Value::Bool(false),
        ),
        setting_row_from_value(
            "default_password_manager",
            &Value::String("chrome".to_string()),
        ),
    ];
    assert_eq!(
        known_indices(&rows),
        vec![2, 3, 1],
        "按分类顺序：隐私与权限（内部知识引用）→ 密码与语音（默认密码管理器、语音功能）"
    );
}

#[test]
fn setting_categories_cover_all_known_keys_once() {
    let mut keys: Vec<&str> = SETTING_CATEGORIES
        .iter()
        .flat_map(|(_, keys)| keys.iter().copied())
        .collect();
    let total = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), total, "分类里不应有重复键");
    assert_eq!(keys.len(), 7, "应覆盖全部 7 个已知偏好键");
    for key in keys {
        assert!(setting_label(key).is_some(), "{key} 应有中文名与说明");
    }
}

#[test]
fn reasoning_effort_visibility_and_response_presentation_are_known() {
    let rows = vec![
        setting_row_from_value(
            "response_presentation",
            &serde_json::json!({"mode": "rich"}),
        ),
        setting_row_from_value("custom_key", &Value::Bool(true)),
        setting_row_from_value(
            "model_picker_reasoning_effort_visibility",
            &serde_json::json!({"enabled": ["low", "medium"]}),
        ),
    ];
    assert_eq!(known_indices(&rows), vec![2, 0]);
    assert_eq!(
        setting_label("model_picker_reasoning_effort_visibility").map(|(n, _)| n),
        Some("思考档位显示")
    );
    assert_eq!(
        setting_label("response_presentation").map(|(n, _)| n),
        Some("回答展示风格")
    );
}

#[test]
fn password_manager_options_append_unknown_current_value() {
    let known = password_manager_options("chrome");
    assert_eq!(known.len(), 5);
    assert!(known.iter().any(|(val, _)| val == "chrome"));
    let unknown = password_manager_options("keepassxc");
    assert_eq!(unknown.len(), 6);
    assert_eq!(unknown[5].0, "keepassxc");
    assert_eq!(unknown[5].1, "keepassxc（当前值）");
    let empty = password_manager_options("");
    assert_eq!(
        empty.last().map(|(_, label)| label.as_str()),
        Some("（未设置）")
    );
}

#[test]
fn setting_rows_convert_and_render() {
    let rows = vec![
        setting_row_from_value("flag", &Value::Bool(true)),
        setting_row_from_value("count", &serde_json::json!(42)),
        setting_row_from_value("name", &Value::String("ok".to_string())),
        setting_row_from_value("meta", &serde_json::json!({"a": 1})),
    ];
    assert_eq!(rows[0].kind, SettingKind::Bool(true));
    assert_eq!(rows[1].kind, SettingKind::Number("42".to_string()));
    assert_eq!(rows[2].kind, SettingKind::Text("ok".to_string()));
    assert!(matches!(rows[3].kind, SettingKind::Json(_)));
    let parsed: Value = serde_json::from_str(&render_settings(&rows).expect("应能渲染设置"))
        .expect("应是合法 JSON");
    assert_eq!(parsed["flag"], serde_json::json!(true));
    assert_eq!(parsed["count"], serde_json::json!(42));
    assert_eq!(parsed["name"], serde_json::json!("ok"));
    assert_eq!(parsed["meta"], serde_json::json!({"a": 1}));
    let kind = |key, raw| new_setting_row(key, raw).expect("应能新增").kind;
    assert_eq!(kind(" flag ", "false"), SettingKind::Bool(false));
    assert_eq!(kind("n", "3.5"), SettingKind::Number("3.5".to_string()));
    assert_eq!(kind("s", "hello"), SettingKind::Text("hello".to_string()));
    assert!(new_setting_row("  ", "1").is_err());
    let bad = SettingRow {
        key: "bad".into(),
        kind: SettingKind::Number("abc".into()),
    };
    assert!(setting_row_to_value(&bad).is_err());
    assert!(render_settings(&[rows[0].clone(), rows[0].clone()]).is_err());
    let empty_key = SettingRow {
        key: " ".into(),
        kind: SettingKind::Bool(true),
    };
    assert!(render_settings(&[empty_key]).is_err());
}

#[test]
fn setting_rows_preserve_large_unsigned_numbers() {
    let row = new_setting_row("big", "18446744073709551615").expect("应能新增");
    assert_eq!(
        row.kind,
        SettingKind::Number("18446744073709551615".to_string())
    );
    let value = setting_row_to_value(&row).expect("应能转回 JSON");
    assert_eq!(value.as_u64(), Some(u64::MAX));
}

#[test]
fn settings_refresh_applies_disk_rows_only_when_not_dirty() {
    assert!(
        should_apply_loaded_rows(false),
        "无未保存修改时应采用磁盘新行"
    );
    assert!(!should_apply_loaded_rows(true), "有未保存修改时保留内存行");
}

fn temp_settings_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("codexs-ui-settings-{tag}-{nanos}"));
    std::fs::create_dir_all(&dir).expect("应能建临时目录");
    dir
}

#[test]
fn settings_load_once_parses_text_and_applies_only_when_unchanged() {
    let dir = temp_settings_dir("once");
    let path = dir.join("u.json");
    std::fs::write(
        &path,
        r#"{"voice_enabled":true,"count":3,"name":"ok","meta":{"a":1}}"#,
    )
    .expect("应能写设置文件");
    let (rows, text) = load_setting_rows_once(&path).expect("应能单次读盘解析");
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter()
            .find(|row| row.key == "voice_enabled")
            .map(|row| row.kind.clone()),
        Some(SettingKind::Bool(true))
    );
    let (applied, error, baseline) = apply_settings_load(
        &Ok(Vec::new()),
        None,
        false,
        Ok((rows.clone(), text.clone())),
    );
    assert_eq!(applied, Ok(rows.clone()));
    assert_eq!(error, None);
    assert_eq!(baseline, Some(rows.clone()), "未修改时应刷新基线");
    // 有未保存修改（dirty）时保留内存行、已有错误与基线（第三项 None）。
    let edited = vec![setting_row_from_value("voice_enabled", &Value::Bool(false))];
    let (kept, kept_error, kept_baseline) =
        apply_settings_load(&Ok(edited.clone()), Some("旧错误"), true, Ok((rows, text)));
    assert_eq!(kept, Ok(edited));
    assert_eq!(kept_error.as_deref(), Some("旧错误"));
    assert_eq!(kept_baseline, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_load_invalid_json_falls_back_to_empty_rows_with_error() {
    let dir = temp_settings_dir("bad-json");
    let path = dir.join("u.json");
    std::fs::write(&path, "{not json").expect("应能写坏 JSON");
    let loaded = load_setting_rows_once(&path);
    assert!(loaded.is_err(), "非法 JSON 应解析失败");
    let old = Ok(vec![setting_row_from_value(
        "voice_enabled",
        &Value::Bool(true),
    )]);
    let (rows, error, baseline) = apply_settings_load(&old, None, false, loaded);
    assert_eq!(rows, Ok(Vec::new()), "读盘失败应按空列表处理");
    assert_eq!(baseline, Some(Vec::new()));
    let message = error.expect("应带读取失败原因");
    assert!(message.contains("JSON 解析失败"), "message={message}");
    // 顶层不是对象同样按解析失败处理。
    std::fs::write(&path, "[1,2]").expect("应能写非对象 JSON");
    let loaded = load_setting_rows_once(&path);
    assert!(loaded.is_err(), "顶层非对象应解析失败");
    let (rows, error, _) = apply_settings_load(&old, None, false, loaded);
    assert_eq!(rows, Ok(Vec::new()), "顶层非对象应按空列表处理");
    let message = error.expect("应带读取失败原因");
    assert!(message.contains("顶层不是 JSON 对象"), "message={message}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_load_unreadable_file_falls_back_to_empty_rows_with_error() {
    let dir = temp_settings_dir("unreadable");
    let path = dir.join("missing.json");
    let loaded = load_setting_rows_once(&path);
    assert!(loaded.is_err(), "文件不可读应报错");
    let old = Ok(vec![setting_row_from_value(
        "voice_enabled",
        &Value::Bool(true),
    )]);
    let (rows, error, _) = apply_settings_load(&old, Some("旧错误"), false, loaded);
    assert_eq!(rows, Ok(Vec::new()), "不可读时应按空列表处理");
    let message = error.expect("应带读取失败原因");
    assert!(message.contains("missing.json"), "message={message}");
    assert!(message.contains("I/O 错误"), "message={message}");
    let _ = std::fs::remove_dir_all(dir);
}
