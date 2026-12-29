//! 设置面 P1 批次 A 镜像（对应 TASK-205）：通知中心、定时任务 CRUD、固定项、录制/语音、TBO 引导、
//! 插件技能详情/开关、云偏好配置默认值、账户通知与会话撤销。
//!
//! 形状逐条对照 webview 消费点（chunk@偏移见 devlog 205）；旧 `local_backend.py` 仅
//! `/pins`（1548）、`/automations`（1552）、`/ps/plugins/*/skills/*`（1936）、
//! `/wham/settings/configs/user-preferences`（1445）有显式分支，其余走 `/backend-api/` 兜底 200 `{}`（2266）。
//! 状态文件位于 `data.dir` 下，经 `state_store` 写前备份后原子写；本模块写操作串行执行。

use std::path::Path;

use chrono::{SecondsFormat, Utc};
use codexs_core::config::CodexsConfig;
use serde_json::{Map, Value, json};

use crate::handlers::{
    is_write_method, method_is, parse_json_body_checked, percent_decode, py_truthy, query_param,
};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// 定时任务状态文件名（位于 `data.dir` 下）。
pub const AUTOMATIONS_FILE: &str = "fake_automations.json";
/// 固定项状态文件名（位于 `data.dir` 下）。
pub const PINS_FILE: &str = "fake_pins.json";
/// 录制/语音状态文件名（位于 `data.dir` 下）。
pub const RECORD_FILE: &str = "fake_record.json";
/// 插件技能开关状态文件名（位于 `data.dir` 下）。
pub const SKILL_STATE_FILE: &str = "fake_skill_state.json";

/// 本模块状态文件读-改-写互斥（TASK-203 低-1 同口径：落盘写串行，避免丢更新）。
/// TASK-212 低-1：`fake_record.json` 的写点分布在 extra5 与 extra7，extra7 的 record 写也锁这一把。
pub(crate) static STATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_object_body(body: &[u8]) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

fn save_json_object(
    cfg: &CodexsConfig,
    path: &Path,
    doc: &Map<String, Value>,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    state_store::write_json(cfg, path, doc, issue).map(|_| ())
}

fn not_found(detail: String) -> HandlerError {
    HandlerError {
        status: 404,
        detail,
    }
}

/// `handlers.rs` 的唯一兜底：先查本模块（TASK-205），未命中再交回 `handlers_extra`。
pub async fn dispatch_or_extra(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    if let Some(result) = dispatch_extra5(name, ctx).await {
        return Some(result);
    }
    crate::handlers_extra::dispatch_extra(name, ctx).await
}

async fn dispatch_extra5(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    let result = match name {
        "notifications_center" => Ok(notifications_center(ctx)),
        "automations" => automations(ctx).await,
        "pins" => pins(ctx).await,
        "record_voice" => record_voice(ctx).await,
        "tbo_onboarding" => Ok(tbo_onboarding(ctx)),
        "ps_skill" => ps_skill(ctx).await,
        "wham_user_preferences_configs" => Ok(wham_user_preferences_configs()),
        "accounts_notices" => Ok(accounts_notices(ctx)),
        "accounts_sessions_revoke" => Ok(accounts_sessions_revoke()),
        _ => return None,
    };
    Some(result)
}

// ---- 通知中心（P1-16）----

/// `GET /notifications/counts`（消费点取 `.unread_count`）、`GET /notifications/grouped`（过 zod：
/// `items`/`counts{unread_count,read_count,total_count}`/`next_cursor`）、`POST /notifications/mark-read`（不读响应体）。
pub fn notifications_center(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path.ends_with("/notifications/grouped") {
        return HandlerResponse::json(&json!({
            "items": [],
            "counts": {"unread_count": 0, "read_count": 0, "total_count": 0},
            "next_cursor": null,
        }));
    }
    if path.ends_with("/notifications/mark-read") {
        return HandlerResponse::json(&json!({}));
    }
    HandlerResponse::json(&json!({
        "unread_count": 0,
        "read_count": 0,
        "total_count": 0,
    }))
}

// ---- 定时任务（P1-17）----

fn load_automations(path: &Path) -> Vec<Value> {
    let (doc, _issue) = state_store::load_json_object(path);
    match doc.as_ref().and_then(|doc| doc.get("automations")) {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn automation_suffix(item: &Value) -> Option<u32> {
    item.get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix("aut_"))
        .and_then(|suffix| suffix.parse::<u32>().ok())
}

fn save_automations(cfg: &CodexsConfig, path: &Path, items: &[Value]) -> Result<(), HandlerError> {
    let (stored_doc, issue) = state_store::load_json_object(path);
    let mut doc = stored_doc.unwrap_or_default();
    let mut issue = issue;
    state_store::flag_not_array(&mut issue, &doc, "automations");
    state_store::flag_not_u64(&mut issue, &doc, "next_id");
    let stored = doc.get("next_id").and_then(Value::as_u64).unwrap_or(0);
    let max = items
        .iter()
        .filter_map(automation_suffix)
        .max()
        .map(u64::from)
        .unwrap_or(0);
    doc.insert("automations".to_string(), Value::Array(items.to_vec()));
    doc.insert("next_id".to_string(), json!(stored.max(max + 1)));
    save_json_object(cfg, path, &doc, issue.as_ref())
}

fn next_automation_id(path: &Path, items: &[Value]) -> String {
    let stored = state_store::load_json_object(path)
        .0
        .and_then(|doc| doc.get("next_id").and_then(Value::as_u64))
        .unwrap_or(0);
    let max = items
        .iter()
        .filter_map(automation_suffix)
        .max()
        .map(u64::from)
        .unwrap_or(0);
    format!("aut_{:04}", stored.max(max + 1))
}

/// 单调递增的 ISO 时间戳（消费点按字符串比较 `updated_at`）。
fn next_updated_at(prev: Option<&Value>) -> String {
    let now = Utc::now();
    let Some(parsed) = prev
        .and_then(|item| item.get("updated_at"))
        .and_then(Value::as_str)
        .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
    else {
        return now.to_rfc3339_opts(SecondsFormat::Millis, true);
    };
    let parsed = parsed.with_timezone(&Utc);
    if parsed >= now {
        (parsed + chrono::Duration::milliseconds(1)).to_rfc3339_opts(SecondsFormat::Millis, true)
    } else {
        now.to_rfc3339_opts(SecondsFormat::Millis, true)
    }
}

fn rrule_frequency(schedule: &str) -> Option<String> {
    let upper = schedule.to_ascii_uppercase();
    let start = upper.find("FREQ=")? + "FREQ=".len();
    let freq: String = upper[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if freq.is_empty() {
        None
    } else {
        Some(freq.to_ascii_lowercase())
    }
}

fn schedule_components(schedule: &str) -> Value {
    json!({
        "frequency": rrule_frequency(schedule).unwrap_or_else(|| "custom".to_string()),
        "start_time": null,
        "by_day": [],
        "by_hour": null,
        "by_minute": null,
        "by_second": null,
        "by_month": null,
        "by_month_day": null,
        "by_year_day": null,
    })
}

fn text_field(
    body: &Map<String, Value>,
    prev: Option<&Map<String, Value>>,
    key: &str,
    default: &str,
) -> Value {
    if let Some(value) = body.get(key) {
        return value.clone();
    }
    prev.and_then(|map| map.get(key))
        .cloned()
        .unwrap_or_else(|| json!(default))
}

fn bool_field(
    body: &Map<String, Value>,
    prev: Option<&Map<String, Value>>,
    key: &str,
    default: bool,
) -> Value {
    if let Some(value) = body.get(key) {
        return Value::Bool(value.as_bool().unwrap_or_else(|| py_truthy(value)));
    }
    Value::Bool(
        prev.and_then(|map| map.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(default),
    )
}

fn build_automation(id: String, body: &Map<String, Value>, prev: Option<&Value>) -> Value {
    let prev_map = prev.and_then(Value::as_object);
    let schedule = text_field(body, prev_map, "schedule", "");
    let schedule_text = schedule.as_str().unwrap_or("").to_string();
    let components = body
        .get("schedule_components")
        .cloned()
        .unwrap_or_else(|| schedule_components(&schedule_text));
    let passthrough = |key: &str, default: Value| -> Value {
        body.get(key)
            .cloned()
            .or_else(|| prev_map.and_then(|map| map.get(key)).cloned())
            .unwrap_or(default)
    };
    let created_at = prev_map
        .and_then(|map| map.get("created_at"))
        .cloned()
        .unwrap_or_else(|| json!(next_updated_at(None)));
    json!({
        "id": id,
        "title": text_field(body, prev_map, "title", ""),
        "prompt": text_field(body, prev_map, "prompt", ""),
        "schedule": schedule,
        "display_schedule": passthrough("display_schedule", Value::Null),
        "display_title": Value::Null,
        "display_emoji": Value::Null,
        "default_timezone": text_field(body, prev_map, "default_timezone", "UTC"),
        "is_enabled": bool_field(body, prev_map, "is_enabled", true),
        "email_enabled": bool_field(body, prev_map, "email_enabled", false),
        "notifications_enabled": bool_field(body, prev_map, "notifications_enabled", true),
        "emoji": text_field(body, prev_map, "emoji", ""),
        "thread_mode": text_field(body, prev_map, "thread_mode", "new_chat"),
        "timing_mode": text_field(body, prev_map, "timing_mode", "flexible_schedule"),
        "model": passthrough("model", Value::Null),
        "reasoning_effort": passthrough("reasoning_effort", Value::Null),
        "environments": passthrough("environments", json!([])),
        "schedule_components": components,
        "schedule_time_of_day": Value::Null,
        "target_time_utc": Value::Null,
        "last_run_time": Value::Null,
        "next_run_times": [],
        "webhook_triggers": [],
        "conversation_id": Value::Null,
        "source_conversation_is_work_mode": false,
        "source_thread_id": Value::Null,
        "kind": "cron",
        "executor": "local",
        "can_run_manually": true,
        "team_id": passthrough("team_id", Value::Null),
        "aeon_id": Value::Null,
        "plan_file_id": Value::Null,
        "has_task_schedule_policy": false,
        "complexity": Value::Null,
        "content_type": Value::Null,
        "created_at": created_at,
        "updated_at": next_updated_at(prev),
    })
}

async fn automations(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    let file = ctx.config.data.dir.join(AUTOMATIONS_FILE);
    match path {
        "/backend-api/automations" | "/backend-api/automations/query" => {
            Ok(HandlerResponse::json(&json!({
                "items": load_automations(&file),
                "cursor": null,
            })))
        }
        "/backend-api/automations/save" => automations_save(ctx, &file).await,
        "/backend-api/automations/remove" => automations_remove(ctx, &file).await,
        "/backend-api/automations/set_status" => automations_set_status(ctx, &file).await,
        "/backend-api/automations/run-on" => Ok(HandlerResponse::json(&json!({}))),
        "/backend-api/automations/schedule_policy" => Ok(HandlerResponse::json(&json!({
            "minute_schedule_available": true,
            "max_iterations_per_hour": -1,
        }))),
        _ if path.starts_with("/backend-api/automation/") => automations_item(ctx, &file),
        _ => Ok(HandlerResponse::json(&json!({}))),
    }
}

fn automations_item(ctx: &HandlerCtx<'_>, file: &Path) -> Result<HandlerResponse, HandlerError> {
    let id = percent_decode(path_only(ctx.path).rsplit('/').next().unwrap_or(""));
    let items = load_automations(file);
    match items
        .into_iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
    {
        Some(item) => Ok(HandlerResponse::json(&item)),
        None => Err(not_found(format!("automation not found: {id}"))),
    }
}

async fn automations_save(
    ctx: &HandlerCtx<'_>,
    file: &Path,
) -> Result<HandlerResponse, HandlerError> {
    let body = parse_object_body(ctx.body)?;
    let _guard = STATE_LOCK.lock().await;
    let mut items = load_automations(file);
    let jawbone = body
        .get("jawbone_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    let existing = jawbone.as_ref().and_then(|id| {
        items
            .iter()
            .position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
    });
    let id = jawbone.unwrap_or_else(|| next_automation_id(file, &items));
    let prev = existing.map(|index| items[index].clone());
    let automation = build_automation(id, &body, prev.as_ref());
    match existing {
        Some(index) => items[index] = automation.clone(),
        None => items.push(automation.clone()),
    }
    save_automations(ctx.config, file, &items)?;
    Ok(HandlerResponse::json(&automation))
}

async fn automations_set_status(
    ctx: &HandlerCtx<'_>,
    file: &Path,
) -> Result<HandlerResponse, HandlerError> {
    let body = parse_object_body(ctx.body)?;
    let id = body
        .get("jawbone_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let enabled = body
        .get("is_enabled")
        .map(|value| value.as_bool().unwrap_or_else(|| py_truthy(value)))
        .unwrap_or(false);
    let _guard = STATE_LOCK.lock().await;
    let mut items = load_automations(file);
    let Some(index) = items
        .iter()
        .position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
    else {
        return Err(not_found(format!("automation not found: {id}")));
    };
    let updated_at = next_updated_at(Some(&items[index]));
    if let Some(object) = items[index].as_object_mut() {
        object.insert("is_enabled".to_string(), Value::Bool(enabled));
        object.insert("updated_at".to_string(), Value::String(updated_at));
    }
    let automation = items[index].clone();
    save_automations(ctx.config, file, &items)?;
    Ok(HandlerResponse::json(&automation))
}

async fn automations_remove(
    ctx: &HandlerCtx<'_>,
    file: &Path,
) -> Result<HandlerResponse, HandlerError> {
    let body = parse_object_body(ctx.body)?;
    let id = body
        .get("automation_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let _guard = STATE_LOCK.lock().await;
    let mut items = load_automations(file);
    items.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
    save_automations(ctx.config, file, &items)?;
    Ok(HandlerResponse::json(&json!({})))
}

// ---- 固定项（P1-18）----

fn load_pins(path: &Path) -> (Vec<Value>, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let Some(doc) = stored else {
        return (Vec::new(), issue);
    };
    let mut issue = issue;
    state_store::flag_unknown_keys(&mut issue, &doc, &["pins"], "顶层");
    state_store::flag_not_array(&mut issue, &doc, "pins");
    let items = match doc.get("pins") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    (items, issue)
}

/// `GET/HEAD` 只读返回列表（可按 query `item_type` 过滤；消费点 `.filter(e=>"feature"===e.item_type)`
/// 再取 `item.id`），不触碰 `fake_pins.json`；`POST /pins/{item_type}/{item_id}` 新增、`DELETE` 删除
/// 才落盘并回 `{"success":true}`。旧后端 `local_backend.py:1548` 的 `/backend-api/pins` 分支不写状态。
async fn pins(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    let file = ctx.config.data.dir.join(PINS_FILE);
    let list = || {
        let item_type = query_param(ctx.query, "item_type");
        let items: Vec<Value> = load_pins(&file)
            .0
            .into_iter()
            .filter(|pin| match &item_type {
                Some(kind) => pin.get("item_type").and_then(Value::as_str) == Some(kind.as_str()),
                None => true,
            })
            .collect();
        HandlerResponse::json(&Value::Array(items))
    };
    if method_is(ctx.method, "GET") || method_is(ctx.method, "HEAD") {
        return Ok(list());
    }
    let Some(rest) = path.strip_prefix("/backend-api/pins/") else {
        return Ok(list());
    };
    if !method_is(ctx.method, "POST") && !method_is(ctx.method, "DELETE") {
        return Ok(HandlerResponse::json(&json!({})));
    }
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return Ok(HandlerResponse::json(&json!({})));
    }
    let item_type = percent_decode(parts[0]);
    let item_id = percent_decode(parts[1]);
    let _guard = STATE_LOCK.lock().await;
    let (mut pins, issue) = load_pins(&file);
    let same = |pin: &Value| {
        pin.get("item_type").and_then(Value::as_str) == Some(item_type.as_str())
            && pin
                .get("item")
                .and_then(|item| item.get("id"))
                .and_then(Value::as_str)
                == Some(item_id.as_str())
    };
    if method_is(ctx.method, "DELETE") {
        pins.retain(|pin| !same(pin));
    } else if !pins.iter().any(same) {
        pins.push(json!({
            "item_type": item_type,
            "item": {"id": item_id},
            "pinned_at": now_iso(),
        }));
    }
    let mut doc = Map::new();
    doc.insert("pins".to_string(), Value::Array(pins));
    save_json_object(ctx.config, &file, &doc, issue.as_ref())?;
    Ok(HandlerResponse::json(&json!({"success": true})))
}

// ---- 录制/语音（P1-15）----

fn record_defaults() -> Map<String, Value> {
    match json!({
        "preferences": {
            "configuredFeatureEnabled": true,
            "featureEnabled": true,
            "localRecordingDisabled": false,
            "dotJoinEligible": true,
            "dotListenEligible": true,
        },
        "hosted_meetings": [],
    }) {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn load_record(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let mut doc = record_defaults();
    for (key, value) in stored.unwrap_or_default() {
        doc.insert(key, value);
    }
    (doc, issue)
}

fn record_preferences(doc: &Map<String, Value>) -> Map<String, Value> {
    match doc.get("preferences") {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

async fn record_voice(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    let file = ctx.config.data.dir.join(RECORD_FILE);
    if path == "/backend-api/record/settings/preferences" {
        return record_settings_preferences(ctx, &file).await;
    }
    if path == "/backend-api/record/notes" {
        return Ok(HandlerResponse::json(&json!({
            "notes": [],
            "nextCursor": null,
        })));
    }
    if path == "/backend-api/record/hosted-meetings" {
        return record_hosted_meeting(ctx, &file).await;
    }
    if path == "/backend-api/conversation/voice/status" {
        let body = parse_object_body(ctx.body)?;
        let request_id = body
            .get("voice_status_request_id")
            .cloned()
            .or_else(|| body.get("voice_session_id").cloned())
            .unwrap_or(Value::Null);
        return Ok(HandlerResponse::json(&json!({
            "voice_status_request_id": request_id,
        })));
    }
    Ok(HandlerResponse::json(&json!({})))
}

async fn record_settings_preferences(
    ctx: &HandlerCtx<'_>,
    file: &Path,
) -> Result<HandlerResponse, HandlerError> {
    if !is_write_method(ctx.method) {
        let (doc, _issue) = load_record(file);
        return Ok(HandlerResponse::json(&Value::Object(record_preferences(
            &doc,
        ))));
    }
    let patch = parse_object_body(ctx.body)?;
    let _guard = STATE_LOCK.lock().await;
    let (mut doc, issue) = load_record(file);
    let mut prefs = record_preferences(&doc);
    for key in [
        "configuredFeatureEnabled",
        "featureEnabled",
        "localRecordingDisabled",
        "dotJoinEligible",
        "dotListenEligible",
    ] {
        if let Some(value) = patch.get(key) {
            prefs.insert(key.to_string(), Value::Bool(py_truthy(value)));
        }
    }
    // 消费点 399159@58715 校验 `configuredFeatureEnabled === 请求的 featureEnabled`，写时二者同步。
    if let Some(enabled) = patch.get("featureEnabled") {
        prefs.insert(
            "configuredFeatureEnabled".to_string(),
            Value::Bool(py_truthy(enabled)),
        );
    }
    doc.insert("preferences".to_string(), Value::Object(prefs.clone()));
    save_json_object(ctx.config, file, &doc, issue.as_ref())?;
    Ok(HandlerResponse::json(&Value::Object(prefs)))
}

async fn record_hosted_meeting(
    ctx: &HandlerCtx<'_>,
    file: &Path,
) -> Result<HandlerResponse, HandlerError> {
    let (doc, _issue) = load_record(file);
    let stored = match doc.get("hosted_meetings") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    if !is_write_method(ctx.method) {
        return Ok(HandlerResponse::json(&json!({
            "items": stored,
            "next_cursor": null,
        })));
    }
    let body = parse_object_body(ctx.body)?;
    let _guard = STATE_LOCK.lock().await;
    let (mut doc, issue) = load_record(file);
    let mut meetings = match doc.get("hosted_meetings") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let next = meetings
        .iter()
        .filter_map(|item| item.get("session_id").and_then(Value::as_str))
        .filter_map(|id| id.strip_prefix("rec_"))
        .filter_map(|suffix| suffix.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let session_id = format!("rec_{next:04}");
    meetings.push(json!({
        "session_id": session_id,
        "state": "queued",
        "meeting_url": body.get("meeting_url").cloned().unwrap_or(Value::Null),
        "dot_id": body.get("dot_id").cloned().unwrap_or(Value::Null),
        "created_at": now_iso(),
    }));
    doc.insert("hosted_meetings".to_string(), Value::Array(meetings));
    save_json_object(ctx.config, file, &doc, issue.as_ref())?;
    Ok(HandlerResponse::json(&json!({
        "session_id": session_id,
        "state": "queued",
    })))
}

// ---- TBO（P1-20）----

/// `GET /tbo/onboarding/connections` → `{provider, can_skip, disclosure_markdown, google_disclosure_markdown, connectors}`；
/// `GET /tbo/{tbo_id}/computers` → `{thread_id, computers, local_computer_access_disabled_by_admin}`（thread_id 回显 query）。
pub fn tbo_onboarding(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if path_only(ctx.path) == "/backend-api/tbo/onboarding/connections" {
        return HandlerResponse::json(&json!({
            "provider": null,
            "can_skip": true,
            "disclosure_markdown": null,
            "google_disclosure_markdown": null,
            "connectors": [],
        }));
    }
    HandlerResponse::json(&json!({
        "thread_id": query_param(ctx.query, "expected_thread_id"),
        "computers": [],
        "local_computer_access_disabled_by_admin": false,
    }))
}

// ---- 插件技能（P1-21/P1-22）----

fn load_disabled_skills(path: &Path) -> (Vec<String>, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let Some(doc) = stored else {
        return (Vec::new(), issue);
    };
    let mut issue = issue;
    state_store::flag_unknown_keys(&mut issue, &doc, &["disabled"], "顶层");
    let mut disabled = Vec::new();
    match doc.get("disabled") {
        Some(Value::Array(items)) => {
            for item in items {
                match item.as_str() {
                    Some(name) => disabled.push(name.to_string()),
                    None => state_store::flag_lossy(&mut issue, "disabled 含非字符串项"),
                }
            }
        }
        Some(_) => state_store::flag_lossy(&mut issue, "disabled 不是数组"),
        None => {}
    }
    (disabled, issue)
}

fn save_disabled_skills(
    cfg: &CodexsConfig,
    path: &Path,
    disabled: &[String],
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    let mut doc = Map::new();
    doc.insert("disabled".to_string(), json!(disabled));
    save_json_object(cfg, path, &doc, issue)
}

/// `GET /ps/plugins/{plugin_id}/skills/{skill_name}`（技能对象）与 `POST .../enable|disable`（落盘开关，回 `{}`）。
async fn ps_skill(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    let rest = path.strip_prefix("/backend-api/ps/plugins/").unwrap_or("");
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() < 3 || parts[1] != "skills" {
        return Ok(HandlerResponse::json(&json!({})));
    }
    let plugin_id = percent_decode(parts[0]);
    let skill_name = percent_decode(parts[2]);
    let key = format!("{plugin_id}/{skill_name}");
    let file = ctx.config.data.dir.join(SKILL_STATE_FILE);
    if let Some(action) = parts.get(3) {
        if is_write_method(ctx.method) {
            let _guard = STATE_LOCK.lock().await;
            let (mut disabled, issue) = load_disabled_skills(&file);
            disabled.retain(|item| item != &key);
            if *action == "disable" {
                disabled.push(key);
            }
            save_disabled_skills(ctx.config, &file, &disabled, issue.as_ref())?;
        }
        return Ok(HandlerResponse::json(&json!({})));
    }
    let enabled = !load_disabled_skills(&file)
        .0
        .iter()
        .any(|item| item == &key);
    let status = if enabled { "ENABLED" } else { "DISABLED" };
    Ok(HandlerResponse::json(&json!({
        "plugin_id": plugin_id,
        "plugin_release_id": plugin_id,
        "plugin_release_skill_id": key,
        "name": skill_name,
        "description": "",
        "status": status,
        "enabled": enabled,
        "skill_md_contents": "",
        "included_files": [],
        "permissions": {"can_read": true},
        "interface": {
            "display_name": skill_name,
            "short_description": "",
            "icon_small_url": null,
            "icon_large_url": null,
        },
        "skill_bundle_download_url": null,
    })))
}

// ---- 云偏好配置默认值（P1-32）----

/// `GET /wham/settings/configs/user-preferences`：消费点 14287@33111 读顶层 `security_review_credits_available`。
pub fn wham_user_preferences_configs() -> HandlerResponse {
    HandlerResponse::json(&json!({
        "configs": {},
        "security_review_credits_available": false,
    }))
}

// ---- 账户通知与会话撤销（P1-6/P1-7/P1-5）----

/// `GET /accounts/restrictions/notice` → `{"restriction":null}`（过 zod：restriction 可空）；
/// `GET /accounts/warnings/notice` → `{"warning":null}`（过 zod：warning 可空）；
/// `GET /accounts/data_usage_for_training` → `{"data_usage_for_training":"permitted"}`。
pub fn accounts_notices(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path.ends_with("/accounts/restrictions/notice") {
        return HandlerResponse::json(&json!({"restriction": null}));
    }
    if path.ends_with("/accounts/warnings/notice") {
        return HandlerResponse::json(&json!({"warning": null}));
    }
    HandlerResponse::json(&json!({"data_usage_for_training": "permitted"}))
}

/// `POST /accounts/sessions/revoke`、`/accounts/logout_all`、`/accounts/trusted_devices/revoke`、
/// `/trusted_devices/revoke`、`/client_applications/{client_id}/permissions/revoke` → `{}`（消费点不读响应体）。
pub fn accounts_sessions_revoke() -> HandlerResponse {
    HandlerResponse::json(&json!({}))
}
