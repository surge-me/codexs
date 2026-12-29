//! 设置页「个性化」相关 handler：`user_system_messages` 文档读写与响应展示模式归一化。
//!
//! 契约与旧 `local_backend.py` 的 `PERSONALITY_TYPES` / `PERSONALITY_TRAIT_TYPES` /
//! `user_system_messages_doc` / `patch_user_system_messages` 一致：文档持久化在
//! `data/fake_personalization.json`（原子写），GET 时用 `fake_user_settings.json` 里的
//! feature 值覆盖对应 camelCase 字段；PATCH 已知键后同步回 feature 设置，二者互不覆盖丢数据。

use std::path::Path;
use std::sync::Mutex;

use codexs_core::config::CodexsConfig;
use codexs_core::user_settings::UserSettings;
use serde_json::{Map, Value, json};

use crate::handlers::{is_write_method, parse_json_body_checked};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// 个性化状态文件名（位于 `data.dir` 下）。
pub const PERSONALIZATION_FILE: &str = "fake_personalization.json";

/// `settings/account_user_setting` 的 feature 名 → `user_system_messages` 文档字段（camelCase）。
const FEATURE_TO_DOC: &[(&str, &str)] = &[
    (
        "business_profile_marketing_email_opt_in",
        "businessProfileMarketingEmailOptIn",
    ),
    ("image_gen_enabled", "imageGenEnabled"),
    ("instant_answers_enabled", "instantAnswersEnabled"),
    ("task_suggestions_enabled", "taskSuggestionsEnabled"),
    ("m3m", "m3mEnabled"),
    ("m3m_opted_out", "m3mOptedOut"),
    ("memory_in_search", "memoryInSearchEnabled"),
    ("moonshine", "moonshineEnabled"),
    ("sunshine", "sunshineEnabled"),
    (
        "hive_referenced_in_internal_knowledge",
        "hiveReferencedInInternalKnowledge",
    ),
    ("voice_enabled", "voiceEnabled"),
    (
        "file_library_auto_reference",
        "fileLibraryAutoReferenceEnabled",
    ),
    ("connector_search_enabled", "connectorSearchEnabled"),
    ("response_presentation", "responsePresentation"),
];

const TRAIT_KEYS: &[&str] = &["warm", "enthusiastic", "emoji", "scannable"];

// ---- 用户设置磁盘单一真源（`fake_user_settings.json`）----

/// 用户设置读改写全局互斥（进程级，`/reload` 替换 `RuntimeData` 后仍有效）。
static SETTINGS_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// 每次从磁盘加载最新用户设置；失败返回 500，不回退内存旧副本。
pub fn load_fresh(ctx: &HandlerCtx<'_>) -> Result<UserSettings, HandlerError> {
    UserSettings::load(&ctx.config.data.user_settings)
        .map_err(|e| HandlerError::internal(format!("读取用户设置失败：{e}")))
}

/// 持锁读盘 → 修改 → 原子写 → 成功后同步 `RuntimeData.settings` 内存副本。
pub fn update<T>(
    ctx: &HandlerCtx<'_>,
    mutate: impl FnOnce(&mut UserSettings) -> T,
) -> Result<T, HandlerError> {
    let _guard = SETTINGS_WRITE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut updated = load_fresh(ctx)?;
    let outcome = mutate(&mut updated);
    updated
        .save(&ctx.config.data.user_settings)
        .map_err(|e| HandlerError::internal(format!("保存用户设置失败：{e}")))?;
    let mut guard = ctx
        .runtime
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = updated;
    Ok(outcome)
}

fn default_personalization() -> Map<String, Value> {
    let Value::Object(doc) = json!({
        "enabled": true,
        "name_user_message": "",
        "role_user_message": "",
        "other_user_message": "",
        "traits_model_message": "",
        "personality_type_selection": "default",
        "personality_traits": {
            "warm": "default",
            "enthusiastic": "default",
            "emoji": "default",
            "scannable": "default",
        },
        "disabled_tools": [],
        "responsePresentation": "rich",
        "instantAnswersEnabled": false,
        "taskSuggestionsEnabled": false,
        "hiveReferencedInInternalKnowledge": false,
        "m3mEnabled": false,
        "m3mOptedOut": false,
        "voiceEnabled": false,
        "fileLibraryAutoReferenceEnabled": false,
        "connectorSearchEnabled": false,
        "sunshineEnabled": false,
        "moonshineEnabled": false,
        "memoryInSearchEnabled": false,
        "imageGenEnabled": false,
        "businessProfileMarketingEmailOptIn": false,
    }) else {
        return Map::new();
    };
    doc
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

/// 取 `responsePresentation` / `response_presentation` 的模式串：对象取 `.mode`，否则取原串。
fn response_presentation_mode(value: &Value) -> Option<String> {
    let mode = match value {
        Value::Object(map) => map.get("mode"),
        _ => Some(value),
    };
    mode.and_then(Value::as_str)
        .filter(|mode| !mode.is_empty())
        .map(str::to_string)
}

fn feature_for_doc_key(doc_key: &str) -> Option<&'static str> {
    FEATURE_TO_DOC
        .iter()
        .find(|(_, key)| *key == doc_key)
        .map(|(feature, _)| *feature)
}

fn load_personalization(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let mut doc = default_personalization();
    let (stored, issue) = state_store::load_json_object(path);
    let Some(stored) = stored else {
        return (doc, issue);
    };
    let mut issue = issue;
    let defaults = default_personalization();
    let known: Vec<&str> = defaults.keys().map(String::as_str).collect();
    state_store::flag_unknown_keys(&mut issue, &stored, &known, "顶层");
    if let Some(traits) = stored.get("personality_traits") {
        match traits {
            Value::Object(map) => {
                state_store::flag_unknown_keys(&mut issue, map, TRAIT_KEYS, "personality_traits ")
            }
            _ => state_store::flag_lossy(&mut issue, "personality_traits 不是对象"),
        }
    }
    let stored_traits = stored
        .get("personality_traits")
        .and_then(Value::as_object)
        .cloned();
    for (key, value) in stored {
        if key != "personality_traits" && defaults.contains_key(&key) {
            doc.insert(key, value);
        }
    }
    if let Some(stored_traits) = stored_traits {
        let mut traits = match doc.get("personality_traits") {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        for (key, value) in stored_traits {
            if TRAIT_KEYS.contains(&key.as_str()) {
                traits.insert(key, value);
            }
        }
        doc.insert("personality_traits".to_string(), Value::Object(traits));
    }
    (doc, issue)
}

fn save_personalization(
    cfg: &CodexsConfig,
    path: &Path,
    doc: &Map<String, Value>,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    state_store::write_json(cfg, path, doc, issue).map(|_| ())
}

fn apply_settings_overrides(doc: &mut Map<String, Value>, settings: &Map<String, Value>) {
    for &(feature, doc_key) in FEATURE_TO_DOC {
        let Some(value) = settings.get(feature) else {
            continue;
        };
        if doc_key == "responsePresentation" {
            if let Some(mode) = response_presentation_mode(value) {
                doc.insert(doc_key.to_string(), Value::String(mode));
            }
        } else if let Some(flag) = as_bool(value) {
            doc.insert(doc_key.to_string(), Value::Bool(flag));
        }
    }
}

fn current_doc(ctx: &HandlerCtx<'_>) -> Result<Map<String, Value>, HandlerError> {
    let path = ctx.config.data.dir.join(PERSONALIZATION_FILE);
    let (mut doc, _issue) = load_personalization(&path);
    let settings = load_fresh(ctx)?;
    apply_settings_overrides(&mut doc, settings.as_map());
    Ok(doc)
}

/// 合并 PATCH 已知键；返回需要同步回 `fake_user_settings.json` 的 feature 键值。
fn apply_patch(doc: &mut Map<String, Value>, patch: Map<String, Value>) -> Map<String, Value> {
    let defaults = default_personalization();
    let mut sync = Map::new();
    for (key, value) in patch {
        if key == "personality_traits" {
            if let Value::Object(traits_patch) = value {
                let mut traits = match doc.get("personality_traits") {
                    Some(Value::Object(map)) => map.clone(),
                    _ => defaults
                        .get("personality_traits")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default(),
                };
                for (trait_key, trait_value) in traits_patch {
                    if traits.contains_key(&trait_key) {
                        traits.insert(trait_key, trait_value);
                    }
                }
                doc.insert("personality_traits".to_string(), Value::Object(traits));
            } else if defaults.contains_key(&key) {
                doc.insert(key, value);
            }
            continue;
        }
        if !defaults.contains_key(&key) {
            continue;
        }
        if key == "responsePresentation" {
            let Some(mode) = response_presentation_mode(&value) else {
                continue;
            };
            doc.insert(key, Value::String(mode.clone()));
            sync.insert("response_presentation".to_string(), json!({"mode": mode}));
            continue;
        }
        if matches!(defaults.get(&key), Some(Value::Bool(_))) {
            let Some(flag) = as_bool(&value) else {
                continue;
            };
            doc.insert(key.clone(), Value::Bool(flag));
            if let Some(feature) = feature_for_doc_key(&key) {
                sync.insert(feature.to_string(), Value::Bool(flag));
            }
            continue;
        }
        doc.insert(key, value);
    }
    sync
}

/// `GET/PATCH /backend-api/user_system_messages`：读取/合并个性化文档并返回全量文档。
pub fn user_system_messages(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = ctx.config.data.dir.join(PERSONALIZATION_FILE);
    if is_write_method(ctx.method) {
        let (mut doc, issue) = load_personalization(&path);
        let patch = match parse_json_body_checked(ctx.body)? {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let sync = apply_patch(&mut doc, patch);
        save_personalization(ctx.config, &path, &doc, issue.as_ref())?;
        if !sync.is_empty() {
            update(ctx, |updated| {
                for (key, value) in sync {
                    updated.set(key, value);
                }
            })?;
        }
        crate::enhance_hook::sync_after_change(ctx.config);
    }
    let doc = current_doc(ctx)?;
    Ok(HandlerResponse::json(&Value::Object(doc)))
}

/// 把 `settings.response_presentation` 归一为 `{"mode": "..."}`（对齐旧 `user_settings_doc`）。
pub fn normalize_response_presentation(settings: &mut Map<String, Value>) {
    let normalized = match settings.get("response_presentation") {
        Some(Value::String(mode)) => json!({"mode": mode}),
        Some(Value::Object(map)) => {
            let mut map = map.clone();
            map.entry("mode".to_string())
                .or_insert_with(|| json!("rich"));
            Value::Object(map)
        }
        _ => json!({"mode": "rich"}),
    };
    settings.insert("response_presentation".to_string(), normalized);
}
