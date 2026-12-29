//! 设置保存的「按基线 diff 合并」：只把用户相对加载基线改动过的字段写回磁盘，
//! 不覆盖外部（Codex 客户端 / 服务端 / CLI / 守护）在界面打开期间对同一文件的其它改动。

use codexs_ctl::files;
use serde_json::{Map, Value};
use toml_edit::DocumentMut;

use crate::actions::{CodexForm, ModelsTop, ServicesForm, SettingRow, setting_row_to_value};

/// 各表单加载时的基线（`App::new` 与每次保存成功后刷新）。
#[derive(Debug, Clone, Default)]
pub(crate) struct Baselines {
    pub codex_form: CodexForm,
    pub models_top: ModelsTop,
    pub services_form: ServicesForm,
}

fn lookup(pairs: &[(String, bool)], name: &str) -> Option<bool> {
    pairs.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// `config.toml`：标量/`[features]`/`[desktop]`/`[plugins]` 只写相对基线有变化的项；
/// `[features]` 只删除「基线里有、表单里已移除」的键，磁盘上外部新增的布尔键不碰。
pub(crate) fn apply_codex_form_diff(
    text: &str,
    base: &CodexForm,
    form: &CodexForm,
) -> Result<String, String> {
    let mut doc: DocumentMut = files::parse_toml_document(text)?;
    let scalars = [
        ("model_provider", &form.model_provider, &base.model_provider),
        ("model", &form.model, &base.model),
        (
            "openai_base_url",
            &form.openai_base_url,
            &base.openai_base_url,
        ),
        (
            "model_catalog_json",
            &form.model_catalog_json,
            &base.model_catalog_json,
        ),
    ];
    for (key, value, base_value) in scalars {
        if value == base_value {
            continue;
        }
        let segs = vec![key.to_string()];
        if value.trim().is_empty() {
            if form.non_string_scalars.iter().any(|item| item == key) {
                continue;
            }
            files::remove_toml_path(doc.as_table_mut(), &segs);
        } else {
            files::set_toml_path(
                doc.as_table_mut(),
                &segs,
                toml_edit::Value::from(value.as_str()),
            )?;
        }
    }
    for (name, enabled) in &form.features {
        if lookup(&base.features, name) == Some(*enabled) {
            continue;
        }
        let segs = vec!["features".to_string(), name.clone()];
        files::set_toml_path(doc.as_table_mut(), &segs, toml_edit::Value::from(*enabled))?;
    }
    for (name, _) in &base.features {
        if lookup(&form.features, name).is_none() {
            let segs = vec!["features".to_string(), name.clone()];
            files::remove_toml_path(doc.as_table_mut(), &segs);
        }
    }
    for (name, enabled) in &form.desktop {
        if lookup(&base.desktop, name) == Some(*enabled) {
            continue;
        }
        let segs = vec!["desktop".to_string(), name.clone()];
        files::set_toml_path(doc.as_table_mut(), &segs, toml_edit::Value::from(*enabled))?;
    }
    for (name, enabled) in &form.plugins {
        if lookup(&base.plugins, name) == Some(*enabled) {
            continue;
        }
        let segs = vec!["plugins".to_string(), name.clone(), "enabled".to_string()];
        files::set_toml_path(doc.as_table_mut(), &segs, toml_edit::Value::from(*enabled))?;
    }
    Ok(doc.to_string())
}

/// 顶层模型字段（`model`/`review_model`/`model_provider`/`openai_base_url`/`model_catalog_json`）：
/// 只写相对基线有变化的键；空值删除该键。
pub(crate) fn apply_models_top_diff(
    text: &str,
    base: &ModelsTop,
    top: &ModelsTop,
) -> Result<String, String> {
    let mut doc = files::parse_toml_document(text)?;
    let values = [
        ("model", &top.model, &base.model),
        ("review_model", &top.review_model, &base.review_model),
        ("model_provider", &top.model_provider, &base.model_provider),
        (
            "openai_base_url",
            &top.openai_base_url,
            &base.openai_base_url,
        ),
        (
            "model_catalog_json",
            &top.model_catalog_json,
            &base.model_catalog_json,
        ),
    ];
    for (key, value, base_value) in values {
        if value == base_value {
            continue;
        }
        let segs = vec![key.to_string()];
        let trimmed = value.trim();
        if trimmed.is_empty() {
            files::remove_toml_path(doc.as_table_mut(), &segs);
        } else {
            files::set_toml_path(doc.as_table_mut(), &segs, toml_edit::Value::from(trimmed))?;
        }
    }
    Ok(doc.to_string())
}

fn json_block<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let entry = map
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("已确保是对象")
}

/// `fake_services.json`：按字段（`base_url`/`api_key`/`model`/`token`）对比基线，只写有变化的字段；
/// 保留 `_readme`、未知顶层键与块内未知字段。
pub(crate) fn apply_services_form_diff(
    doc_text: &str,
    base: &ServicesForm,
    form: &ServicesForm,
) -> Result<String, String> {
    let mut root: Value = if doc_text.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(doc_text).map_err(|e| format!("服务配置 JSON 解析失败：{e}"))?
    };
    let Some(map) = root.as_object_mut() else {
        return Err("服务配置根节点必须是 JSON 对象".into());
    };
    let eps = [
        ("llm", &form.llm, &base.llm),
        ("transcribe", &form.transcribe, &base.transcribe),
        ("images", &form.images, &base.images),
        ("search", &form.search, &base.search),
        ("voice", &form.voice, &base.voice),
        ("cua", &form.cua, &base.cua),
        ("prediction", &form.prediction, &base.prediction),
        ("dictation", &form.dictation, &base.dictation),
    ];
    for (key, ep, base_ep) in eps {
        let pairs = [
            ("base_url", &ep.base_url, &base_ep.base_url),
            ("api_key", &ep.api_key, &base_ep.api_key),
            ("model", &ep.model, &base_ep.model),
        ];
        if pairs.iter().all(|(_, v, b)| v == b) {
            continue;
        }
        let block = json_block(map, key);
        for (field, value, base_value) in pairs {
            if value != base_value {
                block.insert(field.to_string(), Value::String(value.trim().into()));
            }
        }
    }
    let mp = [
        ("base_url", &form.magpie.base_url, &base.magpie.base_url),
        ("token", &form.magpie.token, &base.magpie.token),
    ];
    if mp.iter().any(|(_, v, b)| v != b) {
        let block = json_block(map, "magpie");
        for (field, value, base_value) in mp {
            if value != base_value {
                block.insert(field.to_string(), Value::String(value.trim().into()));
            }
        }
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| format!("序列化失败：{e}"))?;
    text.push('\n');
    Ok(text)
}

/// `fake_user_settings.json`：把 `rows` 相对基线 `base` 的增/删/改合并进最新磁盘 JSON `disk_text`；
/// 磁盘上外部写入、而用户没碰过的键保留。返回合并后的完整 JSON 文本。
pub(crate) fn merge_settings_text(
    base: &[SettingRow],
    rows: &[SettingRow],
    disk_text: &str,
) -> Result<String, String> {
    let value: Value =
        serde_json::from_str(disk_text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let mut map = match value {
        Value::Object(map) => map,
        _ => return Err("配置错误：用户设置顶层不是 JSON 对象".to_string()),
    };
    let mut seen: Vec<&str> = Vec::new();
    for row in rows {
        let key = row.key.trim();
        if key.is_empty() {
            return Err("存在空键，无法保存".to_string());
        }
        if seen.contains(&key) {
            return Err(format!("键重复：{key}"));
        }
        seen.push(key);
    }
    for old in base {
        let key = old.key.trim();
        if !seen.contains(&key) {
            map.remove(key);
        }
    }
    for row in rows {
        let key = row.key.trim();
        if base.iter().any(|b| b.key.trim() == key && b == row) {
            continue;
        }
        map.insert(key.to_string(), setting_row_to_value(row)?);
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(map))
        .map_err(|e| format!("序列化用户设置失败：{e}"))?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
