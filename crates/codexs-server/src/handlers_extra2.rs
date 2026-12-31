//! 设置页 P0/P1 补修镜像：cloud 偏好、通知设置、语音列表与 `aura/site_status`。
//!
//! 契约与旧 `local_backend.py` 的 `cloud_prefs_*` / `notifications_*` / `voices_doc` /
//! `/backend-api/aura/site_status` 分支一致；状态文件位于 `data.dir` 下，经
//! `state_store` 写前备份后原子写。

use std::path::Path;

use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use serde_json::{Map, Value, json};

use crate::handlers::{is_write_method, parse_json_body_checked, query_param};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// cloud 偏好状态文件名（位于 `data.dir` 下）。
pub const CLOUD_PREFS_FILE: &str = "fake_cloud_prefs.json";
/// 通知设置状态文件名（位于 `data.dir` 下）。
pub const NOTIFICATIONS_FILE: &str = "fake_notifications.json";

fn save_json(
    cfg: &CodexsConfig,
    path: &Path,
    doc: &Map<String, Value>,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    state_store::write_json(cfg, path, doc, issue).map(|_| ())
}

/// 旧 `_as_bool`：只认 bool 与字符串 `"true"` / `"false"`，其余忽略。
fn as_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) if text == "true" => Some(true),
        Value::String(text) if text == "false" => Some(false),
        _ => None,
    }
}

fn parse_object_body(body: &[u8]) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

// ---- cloud 偏好（/backend-api/wham/settings/user）----

fn cloud_prefs_defaults() -> Map<String, Value> {
    let Value::Object(doc) = json!({
        "custom_instructions": "",
        "communication_guide": "",
        "communication_guide_enabled": false,
        "commit_attribution_enabled": true,
    }) else {
        return Map::new();
    };
    doc
}

fn load_cloud_prefs(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let mut doc = cloud_prefs_defaults();
    let (stored, issue) = state_store::load_json_object(path);
    let Some(stored) = stored else {
        return (doc, issue);
    };
    let mut issue = issue;
    let defaults = cloud_prefs_defaults();
    let known: Vec<&str> = defaults.keys().map(String::as_str).collect();
    state_store::flag_unknown_keys(&mut issue, &stored, &known, "顶层");
    for (key, value) in stored {
        if defaults.contains_key(&key) {
            doc.insert(key, value);
        }
    }
    (doc, issue)
}

fn cloud_prefs_doc(path: &Path, acct: &Account) -> Map<String, Value> {
    let (mut doc, _issue) = load_cloud_prefs(path);
    doc.insert(
        "user".to_string(),
        json!({"id": acct.user_id, "email": acct.email, "name": acct.name}),
    );
    doc
}

fn patch_cloud_prefs(
    cfg: &CodexsConfig,
    path: &Path,
    body: &[u8],
    acct: &Account,
) -> Result<Map<String, Value>, HandlerError> {
    let (mut doc, issue) = load_cloud_prefs(path);
    let defaults = cloud_prefs_defaults();
    for (key, value) in parse_object_body(body)? {
        if !defaults.contains_key(&key) {
            continue;
        }
        if matches!(defaults.get(&key), Some(Value::Bool(_))) {
            let Some(flag) = as_bool(&value) else {
                continue;
            };
            doc.insert(key, Value::Bool(flag));
        } else {
            doc.insert(key, value);
        }
    }
    save_json(cfg, path, &doc, issue.as_ref())?;
    doc.insert(
        "user".to_string(),
        json!({"id": acct.user_id, "email": acct.email, "name": acct.name}),
    );
    Ok(doc)
}

/// `GET/PATCH/PUT/POST /backend-api/wham/settings/user`：扁平 cloud 偏好文档。
pub fn cloud_prefs(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = ctx.config.data.dir.join(CLOUD_PREFS_FILE);
    let acct = &ctx.runtime.account;
    let doc = if is_write_method(ctx.method) {
        patch_cloud_prefs(ctx.config, &path, ctx.body, acct)?
    } else {
        cloud_prefs_doc(&path, acct)
    };
    Ok(HandlerResponse::json(&Value::Object(doc)))
}

// ---- 通知设置（/backend-api/notifications/settings）----

fn notifications_defaults() -> Map<String, Value> {
    let Value::Object(doc) = json!({
        "settings": [
            {"category": "responses", "name": "回复", "description": "当你的回复生成完毕时通知你", "options": [
                {"channel": "push", "name": "推送通知", "enabled": true},
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
            {"category": "library", "name": "资料库", "description": "资料库和已保存内容的更新", "options": [
                {"channel": "push", "name": "推送通知", "enabled": true},
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
            {"category": "tasks", "name": "任务", "description": "定时任务和后台任务的进展", "options": [
                {"channel": "push", "name": "推送通知", "enabled": true},
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
            {"category": "marketing", "name": "营销邮件", "description": "产品动态、优惠和更新", "options": [
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
            {"category": "recommendations", "name": "推荐", "description": "基于你的活动提供建议和提示", "options": [
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
            {"category": "projects", "name": "项目", "description": "项目中的动态更新", "options": [
                {"channel": "email", "name": "电子邮件", "enabled": false},
            ]},
        ],
        "page_slack": {
            "enabled": false,
            "connections": [],
            "selected_link_id": null,
            "error": null,
        },
    }) else {
        return Map::new();
    };
    doc
}

fn default_category<'a>(defaults: &'a Map<String, Value>, category_key: &str) -> Option<&'a Value> {
    defaults
        .get("settings")
        .and_then(Value::as_array)?
        .iter()
        .find(|c| c.get("category").and_then(Value::as_str) == Some(category_key))
}

fn load_notifications(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let mut doc = notifications_defaults();
    let (stored, issue) = state_store::load_json_object(path);
    let Some(stored) = stored else {
        return (doc, issue);
    };
    let mut issue = issue;
    state_store::flag_unknown_keys(&mut issue, &stored, &["settings", "page_slack"], "顶层");
    let defaults = notifications_defaults();
    match stored.get("settings") {
        Some(Value::Array(items)) => {
            let mut seen: Vec<&str> = Vec::new();
            for item in items {
                let Some(obj) = item.as_object() else {
                    state_store::flag_lossy(&mut issue, "settings 含非对象项");
                    continue;
                };
                let Some(category_key) = obj.get("category").and_then(Value::as_str) else {
                    state_store::flag_lossy(&mut issue, "settings 项缺少 category");
                    continue;
                };
                let Some(default_category) = default_category(&defaults, category_key) else {
                    continue;
                };
                if seen.contains(&category_key) {
                    state_store::flag_lossy(
                        &mut issue,
                        format!("settings 含重复分类：{category_key}"),
                    );
                }
                seen.push(category_key);
                let default_options: Vec<Value> = default_category
                    .get("options")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let channels: Vec<String> = default_options
                    .iter()
                    .filter_map(|o| o.get("channel").and_then(Value::as_str).map(str::to_string))
                    .collect();
                state_store::flag_unknown_keys(
                    &mut issue,
                    obj,
                    &["category", "name", "description", "options"],
                    "已知分类",
                );
                for field in ["name", "description"] {
                    if let Some(value) = obj.get(field)
                        && default_category.get(field) != Some(value)
                    {
                        state_store::flag_lossy(
                            &mut issue,
                            format!("已知分类 {category_key} 的 {field} 将被默认值替换"),
                        );
                    }
                }
                match obj.get("options") {
                    Some(Value::Array(options)) => {
                        for option in options {
                            let Some(option_obj) = option.as_object() else {
                                state_store::flag_lossy(&mut issue, "选项不是对象");
                                continue;
                            };
                            match option_obj.get("channel").and_then(Value::as_str) {
                                Some(channel) if channels.iter().any(|c| c == channel) => {
                                    state_store::flag_unknown_keys(
                                        &mut issue,
                                        option_obj,
                                        &["channel", "name", "enabled"],
                                        "选项",
                                    );
                                    let default_option = default_options.iter().find(|o| {
                                        o.get("channel").and_then(Value::as_str) == Some(channel)
                                    });
                                    if let Some(value) = option_obj.get("name")
                                        && default_option.and_then(|o| o.get("name")) != Some(value)
                                    {
                                        state_store::flag_lossy(
                                            &mut issue,
                                            format!("选项 {channel} 的 name 将被默认值替换"),
                                        );
                                    }
                                    if let Some(value) = option_obj.get("enabled")
                                        && as_bool(value).is_none()
                                    {
                                        state_store::flag_lossy(
                                            &mut issue,
                                            format!(
                                                "选项 {channel} 的 enabled 非布尔，将被默认值替换"
                                            ),
                                        );
                                    }
                                }
                                Some(channel) => state_store::flag_lossy(
                                    &mut issue,
                                    format!("已知分类含默认渠道外的选项：{channel}"),
                                ),
                                None => state_store::flag_lossy(&mut issue, "选项缺少 channel"),
                            }
                        }
                    }
                    Some(_) => state_store::flag_lossy(&mut issue, "options 不是数组"),
                    None => {}
                }
            }
        }
        Some(_) => state_store::flag_lossy(&mut issue, "settings 不是数组"),
        None => {}
    }
    if let Some(page_slack) = stored.get("page_slack")
        && !page_slack.is_object()
    {
        state_store::flag_lossy(&mut issue, "page_slack 不是对象");
    }
    if let Some(page_slack) = stored.get("page_slack").filter(|value| value.is_object()) {
        let mut current = match doc.get("page_slack") {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        if let Value::Object(stored_slack) = page_slack {
            for (key, value) in stored_slack {
                current.insert(key.clone(), value.clone());
            }
        }
        doc.insert("page_slack".to_string(), Value::Object(current));
    }
    let Some(stored_settings) = stored.get("settings").and_then(Value::as_array) else {
        return (doc, issue);
    };
    let mut by_cat: Map<String, Value> = Map::new();
    for item in stored_settings {
        if let Some(category) = item.get("category").and_then(Value::as_str) {
            by_cat.insert(category.to_string(), item.clone());
        }
    }
    if let Some(Value::Array(categories)) = doc.get_mut("settings") {
        for category in categories.iter_mut() {
            let Some(category_key) = category.get("category").and_then(Value::as_str) else {
                continue;
            };
            let Some(stored_category) = by_cat.get(category_key) else {
                continue;
            };
            let Some(stored_options) = stored_category.get("options").and_then(Value::as_array)
            else {
                continue;
            };
            let mut enabled: Map<String, Value> = Map::new();
            for option in stored_options {
                if let Some(channel) = option.get("channel").and_then(Value::as_str) {
                    enabled.insert(
                        channel.to_string(),
                        option.get("enabled").cloned().unwrap_or(Value::Null),
                    );
                }
            }
            let Some(options) = category.get_mut("options").and_then(Value::as_array_mut) else {
                continue;
            };
            for option in options.iter_mut() {
                let Some(channel) = option
                    .get("channel")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                else {
                    continue;
                };
                if let Some(value) = enabled.get(&channel)
                    && let Some(flag) = as_bool(value)
                    && let Some(obj) = option.as_object_mut()
                {
                    obj.insert("enabled".to_string(), Value::Bool(flag));
                }
            }
        }
    }
    let known: Vec<String> = doc
        .get("settings")
        .and_then(Value::as_array)
        .map(|categories| {
            categories
                .iter()
                .filter_map(|c| {
                    c.get("category")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    let extra: Vec<Value> = stored_settings
        .iter()
        .filter(|item| {
            item.get("category")
                .and_then(Value::as_str)
                .is_some_and(|category| !known.iter().any(|known| known == category))
        })
        .cloned()
        .collect();
    if let Some(Value::Array(categories)) = doc.get_mut("settings") {
        categories.extend(extra);
    }
    (doc, issue)
}

fn notifications_doc(path: &Path, acct: &Account) -> Map<String, Value> {
    let (mut doc, _issue) = load_notifications(path);
    doc.insert(
        "account_user_id".to_string(),
        Value::String(acct.user_id.clone()),
    );
    doc.entry("workspace_disabled_channels".to_string())
        .or_insert_with(|| json!([]));
    doc
}

fn patch_notifications(
    cfg: &CodexsConfig,
    path: &Path,
    body: &[u8],
    acct: &Account,
) -> Result<Map<String, Value>, HandlerError> {
    let (mut doc, issue) = load_notifications(path);
    let parsed = parse_object_body(body)?;
    if let Some(Value::Object(updates)) = parsed.get("updates")
        && let Some(Value::Array(categories)) = doc.get_mut("settings")
    {
        for category in categories.iter_mut() {
            let Some(category_key) = category.get("category").and_then(Value::as_str) else {
                continue;
            };
            let Some(Value::Object(up)) = updates.get(category_key) else {
                continue;
            };
            let Some(options) = category.get_mut("options").and_then(Value::as_array_mut) else {
                continue;
            };
            for option in options.iter_mut() {
                let Some(channel) = option
                    .get("channel")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                else {
                    continue;
                };
                if let Some(value) = up.get(&channel)
                    && let Some(flag) = as_bool(value)
                    && let Some(obj) = option.as_object_mut()
                {
                    obj.insert("enabled".to_string(), Value::Bool(flag));
                }
            }
        }
    }
    if let Some(Value::Object(page_slack)) = parsed.get("page_slack") {
        let mut current = match doc.get("page_slack") {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        if let Some(enabled) = page_slack.get("enabled")
            && let Some(flag) = as_bool(enabled)
        {
            current.insert("enabled".to_string(), Value::Bool(flag));
        }
        if let Some(link_id) = page_slack.get("link_id") {
            current.insert("selected_link_id".to_string(), link_id.clone());
        }
        current
            .entry("connections".to_string())
            .or_insert_with(|| json!([]));
        doc.insert("page_slack".to_string(), Value::Object(current));
    }
    save_json(cfg, path, &doc, issue.as_ref())?;
    Ok(notifications_doc(path, acct))
}

/// `GET/PATCH/PUT/POST /backend-api/notifications/settings`：通知分类与开关。
pub fn notifications_settings(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = ctx.config.data.dir.join(NOTIFICATIONS_FILE);
    let acct = &ctx.runtime.account;
    let doc = if is_write_method(ctx.method) {
        patch_notifications(ctx.config, &path, ctx.body, acct)?
    } else {
        notifications_doc(&path, acct)
    };
    Ok(HandlerResponse::json(&Value::Object(doc)))
}

// ---- 语音列表（/backend-api/settings/voices）----

fn voice_catalog(lang_key: &str) -> Vec<Value> {
    let entries: &[(&str, &str, &str, &str)] = if lang_key == "zh-CN" {
        &[
            ("arbor", "乔木", "沉稳自然", "#8B5CF6"),
            ("sol", "暖阳", "明亮温暖", "#F59E0B"),
            ("spruce", "云杉", "清晰利落", "#10B981"),
            ("cove", "海湾", "柔和舒缓", "#3B82F6"),
            ("maple", "枫叶", "温柔亲切", "#DC2626"),
            ("breeze", "微风", "轻盈明快", "#06B6D4"),
        ]
    } else {
        &[
            ("arbor", "Arbor", "沉稳自然", "#8B5CF6"),
            ("sol", "Sol", "明亮温暖", "#F59E0B"),
            ("spruce", "Spruce", "清晰利落", "#10B981"),
            ("cove", "Cove", "柔和舒缓", "#3B82F6"),
            ("ember", "Ember", "富有表现力", "#EF4444"),
            ("juniper", "Juniper", "轻松活泼", "#14B8A6"),
        ]
    };
    entries
        .iter()
        .map(|(voice, name, description, accent)| {
            json!({
                "voice": voice,
                "name": name,
                "description": description,
                "accent": accent,
                "preview_url": null,
            })
        })
        .collect()
}

fn voices_doc(
    spoken_language: Option<&str>,
    voice_mode: Option<&str>,
    settings: &Map<String, Value>,
) -> Value {
    let lang = spoken_language.unwrap_or("").trim();
    let lang_key = if lang.to_ascii_lowercase().starts_with("zh") {
        "zh-CN"
    } else {
        "en"
    };
    let mode_raw = voice_mode.unwrap_or("advanced").trim();
    let mode = if mode_raw.is_empty() {
        "advanced"
    } else {
        mode_raw
    };
    let mut voices = voice_catalog(lang_key);
    if mode == "wingman" {
        voices.retain(|voice| {
            matches!(
                voice["voice"].as_str(),
                Some("arbor" | "sol" | "spruce" | "cove")
            )
        });
    }
    let selected = settings
        .get("voice_name")
        .and_then(Value::as_str)
        .filter(|name| {
            voices
                .iter()
                .any(|voice| voice["voice"].as_str() == Some(*name))
        })
        .unwrap_or("arbor");
    json!({
        "voices": voices,
        "selected": selected,
        "spoken_language": lang_key,
        "voice_mode": mode,
    })
}

/// `GET /backend-api/settings/voices`：按 `spoken_language` / `voice_mode` 返回声音目录。
pub fn settings_voices(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let spoken_language = query_param(ctx.query, "spoken_language");
    let voice_mode = query_param(ctx.query, "voice_mode");
    let settings = crate::handlers_personalization::load_fresh(ctx)?;
    let doc = voices_doc(
        spoken_language.as_deref(),
        voice_mode.as_deref(),
        settings.as_map(),
    );
    Ok(HandlerResponse::json(&doc))
}

// ---- 站点状态（/backend-api/aura/site_status）----

/// `GET /backend-api/aura/site_status`：`feature_status.{agent,page_content}` 是阻止位。
///
/// 浏览器服务把 `true` 解释为“阻止”，因此两个字段都必须返回 `false` 才允许访问。
pub fn aura_site_status() -> HandlerResponse {
    HandlerResponse::json(&json!({
        "feature_status": {"agent": false, "page_content": false}
    }))
}
