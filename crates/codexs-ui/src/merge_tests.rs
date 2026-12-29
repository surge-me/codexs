//! merge 模块单测：按基线 diff 合并只写用户改过的字段，外部改动保留。

use serde_json::json;

use super::*;
use crate::actions::{
    CodexForm, ModelsTop, ServiceEndpoint, ServicesForm, SettingKind, SettingRow, parse_codex_form,
};

fn row(key: &str, n: i64) -> SettingRow {
    SettingRow {
        key: key.to_string(),
        kind: SettingKind::Number(n.to_string()),
    }
}

#[test]
fn codex_form_diff_only_writes_changed_fields_and_keeps_external_keys() {
    let loaded = "# c\nmodel = \"a\"\nmodel_provider = \"magpie\"\n[features]\nmemories = true\n[desktop]\ncomposer-predictions-enabled = false\n";
    let base = parse_codex_form(loaded).expect("应能解析基线");
    // 界面打开期间外部写入：model_provider 改 openai、新增 feature 与 desktop 键、改 model。
    let disk = "# c\nmodel = \"ext\"\nmodel_provider = \"openai\"\n[features]\nmemories = true\nexternal_new = true\n[desktop]\ncomposer-predictions-enabled = false\nfoo = true\n";
    let mut form = base.clone();
    form.model = "b".into();
    form.features[0].1 = false;
    let out = apply_codex_form_diff(disk, &base, &form).expect("应能合并");
    let parsed = parse_codex_form(&out).expect("输出应可解析");
    assert_eq!(parsed.model, "b", "用户改过的字段应写入");
    assert_eq!(
        parsed.model_provider, "openai",
        "用户没碰的字段保留外部改动"
    );
    assert_eq!(
        parsed.features,
        vec![
            ("memories".to_string(), false),
            ("external_new".to_string(), true)
        ]
    );
    assert_eq!(
        parsed.desktop,
        vec![
            ("composer-predictions-enabled".to_string(), false),
            ("foo".to_string(), true)
        ]
    );
    assert!(out.contains("# c"));
}

#[test]
fn codex_form_diff_removes_only_features_removed_from_base() {
    let loaded = "[features]\nmemories = true\nother = true\n";
    let base = parse_codex_form(loaded).expect("应能解析基线");
    let disk = "[features]\nmemories = true\nother = true\nexternal_new = true\n";
    let mut form = base.clone();
    form.features.retain(|(name, _)| name != "other");
    let out = apply_codex_form_diff(disk, &base, &form).expect("应能合并");
    let parsed = parse_codex_form(&out).expect("输出应可解析");
    assert_eq!(
        parsed.features,
        vec![
            ("memories".to_string(), true),
            ("external_new".to_string(), true)
        ],
        "用户移除的 other 应删除，外部新增的 external_new 保留"
    );
}

#[test]
fn codex_form_diff_no_change_keeps_external_edits() {
    let loaded = "model = \"a\"\n[features]\nmemories = true\n";
    let base = parse_codex_form(loaded).expect("应能解析基线");
    let disk = "model = \"external\"\n[features]\nmemories = false\nnew_key = true\n";
    let out = apply_codex_form_diff(disk, &base, &base).expect("应能合并");
    let parsed = parse_codex_form(&out).expect("输出应可解析");
    assert_eq!(parsed.model, "external");
    assert_eq!(
        parsed.features,
        vec![
            ("memories".to_string(), false),
            ("new_key".to_string(), true)
        ]
    );
}

#[test]
fn models_top_diff_only_writes_changed_fields() {
    let loaded = "model = \"a\"\nmodel_provider = \"magpie\"\nopenai_base_url = \"x\"\n";
    let base = crate::actions::parse_models_top(loaded).expect("应能解析基线");
    let disk = "model = \"a\"\nreview_model = \"ext\"\nmodel_provider = \"openai\"\nopenai_base_url = \"x\"\n";
    let mut form = base.clone();
    form.model = "b".into();
    form.openai_base_url.clear();
    let out = apply_models_top_diff(disk, &base, &form).expect("应能合并");
    let parsed = crate::actions::parse_models_top(&out).expect("输出应可解析");
    assert_eq!(parsed.model, "b");
    assert_eq!(parsed.review_model, "ext", "外部新增字段保留");
    assert_eq!(parsed.model_provider, "openai", "未改字段保留外部改动");
    assert_eq!(parsed.openai_base_url, "", "用户清空的字段应删除");
}

#[test]
fn services_diff_only_writes_changed_fields() {
    let loaded = r#"{"_readme":"keep","transcribe":{"base_url":"","api_key":"","model":""}}"#;
    let base = crate::actions::load_services_form_from_text(loaded).expect("应能解析基线");
    let disk =
        r#"{"_readme":"keep","transcribe":{"base_url":"","api_key":"k-ext","model":"m-ext"}}"#;
    let mut form = base.clone();
    form.transcribe.base_url = "http://127.0.0.1:1/v1".into();
    form.transcribe.model = "new".into();
    let out = apply_services_form_diff(disk, &base, &form).expect("应能合并");
    let doc: serde_json::Value = serde_json::from_str(&out).expect("输出应可解析");
    assert_eq!(doc["_readme"], "keep");
    assert_eq!(doc["transcribe"]["base_url"], "http://127.0.0.1:1/v1");
    assert_eq!(doc["transcribe"]["model"], "new");
    assert_eq!(doc["transcribe"]["api_key"], "k-ext", "未改字段保留外部值");
}

#[test]
fn services_diff_unchanged_form_does_not_touch_disk() {
    let disk =
        r#"{"_readme":"keep","prediction":{"base_url":"http://p","api_key":"k","model":"m"}}"#;
    let base = crate::actions::load_services_form_from_text(disk).expect("应能解析基线");
    let out = apply_services_form_diff(disk, &base, &base).expect("应能合并");
    let doc: serde_json::Value = serde_json::from_str(&out).expect("输出应可解析");
    assert_eq!(doc["prediction"]["base_url"], "http://p");
    assert_eq!(doc["_readme"], "keep");
}

#[test]
fn merge_settings_keeps_external_keys_and_applies_user_changes() {
    let base = vec![row("a", 1), row("b", 2), row("c", 3)];
    let disk = r#"{"a":1,"b":20,"c":3,"d":4}"#;
    let rows = vec![row("a", 10), row("b", 2), row("e", 5)];
    let out = merge_settings_text(&base, &rows, disk).expect("应能合并");
    let doc: serde_json::Value = serde_json::from_str(&out).expect("输出应可解析");
    assert_eq!(doc, json!({"a":10,"b":20,"d":4,"e":5}));
}

#[test]
fn merge_settings_rejects_duplicate_and_empty_keys() {
    let disk = "{}";
    let dup = vec![row("a", 1), row("a", 2)];
    assert!(merge_settings_text(&[], &dup, disk).is_err());
    let empty = vec![SettingRow {
        key: " ".into(),
        kind: SettingKind::Bool(true),
    }];
    assert!(merge_settings_text(&[], &empty, disk).is_err());
    assert!(merge_settings_text(&[], &[], "not json").is_err());
    assert!(merge_settings_text(&[], &[], "[1]").is_err());
}

#[test]
fn baselines_default_and_forms_are_reusable() {
    let b = Baselines::default();
    assert_eq!(b.codex_form, CodexForm::default());
    assert_eq!(b.models_top, ModelsTop::default());
    assert_eq!(b.services_form, ServicesForm::default());
    let ep = ServiceEndpoint::default();
    assert!(ep.base_url.is_empty());
}
