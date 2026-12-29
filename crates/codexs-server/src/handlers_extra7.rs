//! TASK-208：P2 批次 + TASK-205 自报欠账镜像：通知已读、录制会议/笔记删除/日历议程、定时任务运行、
//! 技能开关联动、浏览器设置落盘、远程控制 MFA/客户端、导入记忆、工作区管理最小面、实时语音 calls 转发。
//!
//! 形状逐条对照 webview 消费点（chunk@偏移见 devlog 208）。旧 `local_backend.py` 除
//! `/wham/browser/settings`（1150）、`/wham/remote/control*`（939）外，统一走 `/backend-api/` 兜底 200 `{}`（2266）。
//! 状态文件位于 `data.dir` 下（`fake_browser_settings.json` / `fake_automation_runs.json` / `fake_record.json` /
//! `fake_skill_state.json`），经 `state_store` 原子写（损坏/含将被丢弃内容先备份）；本模块写操作串行执行。

use std::path::Path;

use chrono::{SecondsFormat, Utc};
use codexs_core::config::CodexsConfig;
use serde_json::{Map, Value, json};

use crate::handlers::{is_write_method, method_is, parse_json_body_checked, percent_decode};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// 浏览器设置状态文件名（位于 `data.dir` 下）。
pub const BROWSER_SETTINGS_FILE: &str = "fake_browser_settings.json";
/// 定时任务运行记录文件名（位于 `data.dir` 下）。
pub const AUTOMATION_RUNS_FILE: &str = "fake_automation_runs.json";

/// 本模块状态文件读-改-写互斥（TASK-203 低-1 同口径：落盘写串行，避免丢更新）。
/// TASK-212 低-1：`fake_record.json` 的写点与 `handlers_extra5` 共用 `handlers_extra5::STATE_LOCK`。
static STATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn segments(path: &str) -> Vec<String> {
    path_only(path)
        .split('/')
        .filter(|part| !part.is_empty())
        .map(percent_decode)
        .collect()
}

fn parse_object_body(body: &[u8]) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

fn body_str(body: &Map<String, Value>, key: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn load_json_object(path: &Path) -> Map<String, Value> {
    state_store::load_json_object(path).0.unwrap_or_default()
}

fn save_json_object(
    cfg: &CodexsConfig,
    path: &Path,
    doc: &Map<String, Value>,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    state_store::write_json(cfg, path, doc, issue).map(|_| ())
}

/// 404 响应体带顶层 `detail`：webview 981178/234600 按 `diagnosticError.detail` 识别
/// `"Hosted invitation not found"`（契约 §6 的 `{error}` 错误体里没有该字段）。
fn detail_response(status: u16, detail: &str) -> HandlerResponse {
    HandlerResponse {
        status,
        body: json!({"detail": detail}).to_string().into(),
        content_type: Some("application/json".to_string()),
        cache_control: true,
        extra_headers: Vec::new(),
    }
}

/// `handlers.rs` 的唯一兜底：先查本模块（TASK-208），未命中再交回 `handlers_extra6`。
pub async fn dispatch_or_extra(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    if let Some(result) = dispatch_extra7(name, ctx).await {
        return Some(result);
    }
    if let Some(result) = crate::handlers_gap::dispatch(name, ctx).await {
        return Some(result);
    }
    crate::handlers_extra6::dispatch_or_extra(name, ctx).await
}

async fn dispatch_extra7(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    match name {
        "notifications_read" => Some(Ok(notifications_read(ctx))),
        "record_voice" => return record_voice_ext(ctx).await,
        "automation_runs" => Some(automation_runs(ctx).await),
        "wham_memories_import" => Some(Ok(HandlerResponse::json(&json!({"memories": []})))),
        "workspace_admin" => Some(Ok(workspace_admin(ctx))),
        "plugin_detail" => Some(Ok(patch_plugin_skills(
            ctx,
            crate::handlers_plugins::plugin_detail(ctx),
        ))),
        "plugin_canonical_app" => Some(Ok(patch_plugin_skills(
            ctx,
            crate::handlers_plugins::plugin_canonical_app(ctx),
        ))),
        "ps_plugin_detail" => Some(Ok(patch_plugin_skills(
            ctx,
            crate::handlers_extra6::ps_plugin_detail(ctx),
        ))),
        "wham_browser_settings" => Some(wham_browser_settings(ctx).await),
        "wham_remote_control" => Some(Ok(wham_remote_control(ctx))),
        "voice_proxy" => return voice_proxy_ext(ctx).await,
        _ => None,
    }
}

// ---- 通知已读（TASK-205 欠账）----

/// `POST /notifications/{notification_id}/read`（293921@29834，带 If-Match）、
/// `/notifications/groups/workspace_join_requests/read` 与 `/notifications/pages/{page_id}/read`（609437@30838/30948，
/// 体 `{read_token}`）、`/notifications/conversation/{conversation_id}/claim_seeded`（412137@94793）、
/// `DELETE /notifications/subscription/deregister`（107148@1457，404 亦被吞）、
/// `POST /pages/mentions/inbox/{notification_id}/read`（293921@31500）：消费点都不读响应体，回 `{}`；
/// `/notifications/counts` 恒为 0（未读计数保持 0）。
fn notifications_read(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({}))
}

// ---- 录制会议 / 笔记删除 / 日历议程（TASK-205 欠账）----

/// 仅在 TASK-208 新子路径命中时返回 `Some`；其余路径返回 `None` 回落 `handlers_extra5::record_voice`。
async fn record_voice_ext(ctx: &HandlerCtx<'_>) -> Option<Result<HandlerResponse, HandlerError>> {
    let path = path_only(ctx.path);
    if path == "/backend-api/record/hosted-meetings/active" {
        // 234600@33671：`{items, next_cursor}`；本地假后端不真正入会，活动列表恒空。
        return Some(Ok(HandlerResponse::json(
            &json!({"items": [], "next_cursor": null}),
        )));
    }
    if path == "/backend-api/record/calendar/agenda" {
        // 234600@35221：读 generatedAt/events/incomplete/truncated/stale/nextCursor；事件为空。
        return Some(Ok(HandlerResponse::json(&json!({
            "generatedAt": now_iso(),
            "events": [],
            "incomplete": false,
            "truncated": false,
            "stale": false,
            "nextCursor": null,
        }))));
    }
    if let Some(rest) = path.strip_prefix("/backend-api/record/hosted-meetings/") {
        let parts: Vec<String> = rest
            .split('/')
            .filter(|part| !part.is_empty())
            .map(percent_decode)
            .collect();
        if parts.len() == 1 {
            return Some(record_hosted_meeting_detail(ctx, &parts[0]).await);
        }
        if parts.len() == 2 && parts[1] == "cancel" && is_write_method(ctx.method) {
            return Some(record_hosted_meeting_cancel(ctx, &parts[0]).await);
        }
        return None;
    }
    if let Some(rest) = path.strip_prefix("/backend-api/record/notes/")
        && !rest.is_empty()
        && !rest.contains('/')
        && method_is(ctx.method, "DELETE")
    {
        return Some(record_note_delete(ctx, &percent_decode(rest)).await);
    }
    None
}

/// 会议对象（152336@153090 本地状态写入字段 + 234600@41127 标题/资源读取字段）。
fn hosted_meeting_view(item: &Value) -> Value {
    let field = |key: &str, default: Value| item.get(key).cloned().unwrap_or(default);
    json!({
        "session_id": field("session_id", Value::Null),
        "state": field("state", json!("queued")),
        "meeting_resource": field("meeting_resource", Value::Null),
        "calendar_occurrence": field("calendar_occurrence", Value::Null),
        "calendar_title": field("calendar_title", Value::Null),
        "cancel_requested_at": field("cancel_requested_at", Value::Null),
        "joined_at": field("joined_at", Value::Null),
        "ended_at": field("ended_at", Value::Null),
        "error_code": field("error_code", Value::Null),
        "error_detail": field("error_detail", Value::Null),
        "created_at": field("created_at", Value::Null),
    })
}

/// `GET /record/hosted-meetings/{session_id}`（234600@36692）：存过的会话回会议对象；
/// 未知会话回 404 `{"detail":"Hosted invitation not found"}`（消费点据此判 null）。
async fn record_hosted_meeting_detail(
    ctx: &HandlerCtx<'_>,
    session_id: &str,
) -> Result<HandlerResponse, HandlerError> {
    let file = ctx
        .config
        .data
        .dir
        .join(crate::handlers_extra5::RECORD_FILE);
    let meetings = load_json_object(&file)
        .get("hosted_meetings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    match meetings
        .iter()
        .find(|item| item.get("session_id").and_then(Value::as_str) == Some(session_id))
    {
        Some(item) => Ok(HandlerResponse::json(&hosted_meeting_view(item))),
        None => Ok(detail_response(404, "Hosted invitation not found")),
    }
}

/// `POST /record/hosted-meetings/{session_id}/cancel`（234600@36455）：回显 `session_id`（否则消费点抛
/// "Meeting invitation changed"），状态置 `complete`（`y.x` 视为非活动），并落盘 `fake_record.json`。
async fn record_hosted_meeting_cancel(
    ctx: &HandlerCtx<'_>,
    session_id: &str,
) -> Result<HandlerResponse, HandlerError> {
    let file = ctx
        .config
        .data
        .dir
        .join(crate::handlers_extra5::RECORD_FILE);
    let now = now_iso();
    let _guard = crate::handlers_extra5::STATE_LOCK.lock().await;
    let (stored, issue) = state_store::load_json_object(&file);
    let mut doc = stored.unwrap_or_default();
    let mut meetings = doc
        .get("hosted_meetings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut found = None;
    for item in meetings.iter_mut() {
        if item.get("session_id").and_then(Value::as_str) != Some(session_id) {
            continue;
        }
        if let Some(obj) = item.as_object_mut() {
            obj.insert("state".to_string(), json!("complete"));
            obj.insert("cancel_requested_at".to_string(), json!(now));
            obj.insert("ended_at".to_string(), json!(now));
        }
        found = Some(item.clone());
    }
    let item = match found {
        Some(item) => {
            doc.insert("hosted_meetings".to_string(), Value::Array(meetings));
            save_json_object(ctx.config, &file, &doc, issue.as_ref())?;
            item
        }
        None => json!({"session_id": session_id, "state": "complete"}),
    };
    Ok(HandlerResponse::json(&hosted_meeting_view(&item)))
}

/// `DELETE /record/notes/{note_id}`（688581@2881）：不读响应体，回 `{}`；note_id 落盘 `fake_record.json`
/// 的 `deleted_note_ids`。
async fn record_note_delete(
    ctx: &HandlerCtx<'_>,
    note_id: &str,
) -> Result<HandlerResponse, HandlerError> {
    let file = ctx
        .config
        .data
        .dir
        .join(crate::handlers_extra5::RECORD_FILE);
    let _guard = crate::handlers_extra5::STATE_LOCK.lock().await;
    let (stored, issue) = state_store::load_json_object(&file);
    let mut doc = stored.unwrap_or_default();
    let mut deleted = doc
        .get("deleted_note_ids")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !deleted.iter().any(|item| item.as_str() == Some(note_id)) {
        deleted.push(json!(note_id));
    }
    doc.insert("deleted_note_ids".to_string(), Value::Array(deleted));
    save_json_object(ctx.config, &file, &doc, issue.as_ref())?;
    Ok(HandlerResponse::json(&json!({})))
}

// ---- 定时任务运行（TASK-205 欠账）----

fn load_runs(path: &Path) -> Vec<Value> {
    match load_json_object(path).get("runs") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn run_suffix(item: &Value) -> Option<u64> {
    item.get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix("run_"))
        .and_then(|suffix| suffix.parse::<u64>().ok())
}

fn save_runs(cfg: &CodexsConfig, path: &Path, runs: &[Value]) -> Result<(), HandlerError> {
    let (stored_doc, issue) = state_store::load_json_object(path);
    let mut doc = stored_doc.unwrap_or_default();
    let mut issue = issue;
    state_store::flag_not_array(&mut issue, &doc, "runs");
    state_store::flag_not_u64(&mut issue, &doc, "next_id");
    let stored = doc.get("next_id").and_then(Value::as_u64).unwrap_or(0);
    let max = runs.iter().filter_map(run_suffix).max().unwrap_or(0);
    doc.insert("runs".to_string(), Value::Array(runs.to_vec()));
    doc.insert("next_id".to_string(), json!(stored.max(max + 1)));
    save_json_object(cfg, path, &doc, issue.as_ref())
}

fn next_run_id(path: &Path, runs: &[Value]) -> String {
    let stored = load_json_object(path)
        .get("next_id")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let max = runs.iter().filter_map(run_suffix).max().unwrap_or(0);
    format!("run_{:04}", stored.max(max + 1))
}

/// 一次模拟运行：直接完成（`status:"completed"`），字段取 448700@6966/12500 与 509236@4862000 的读取点。
fn build_run(id: &str, automation_id: &str, now: &str) -> Value {
    json!({
        "id": id,
        "automation_id": automation_id,
        "status": "completed",
        "started_at": now,
        "created_at": now,
        "updated_at": now,
        "chat_ref": null,
        "is_unread": false,
        "summary": null,
    })
}

fn runs_for<'a>(runs: &'a [Value], automation_id: &str) -> Vec<&'a Value> {
    runs.iter()
        .filter(|run| run.get("automation_id").and_then(Value::as_str) == Some(automation_id))
        .collect()
}

/// 定时任务运行端点（509236@4833728/4862000、157364@105298/127780、448700@6966、222424@35268）：
/// - `POST /automation/{id}/run` → `{run_id, history_run_id}`（509236@4864657 读 `i.history_run_id`/`i.run_id`），落盘运行记录；
/// - `GET /automation/{id}/run/{idempotency_key}` → JSON 字符串 `"completed"`（消费点只比较 `=== "running"`）；
/// - `GET /automation/{id}/runs` → `{runs:[...], cursor:null}`（倒序）；
/// - `GET /automation/{id}/runs/latest` → `{latest_update:null, last_run:<run|null>}`；
/// - `GET /automation/{id}/runs/{run_id}` → `{run, latest_update:null, metadata:{automation_requires_user_action:false}}`（未知 404）；
/// - `POST /automation/{id}/runs/{run_id}/read` → `{}`（体 `{read_at}`，置 `is_unread:false`）；
/// - `GET /automation/{id}/execution_threads` → `{threads:[], cursor:null, has_more:false}`；
/// - `GET /automation/{id}/latest_backing_run` → `{latest_update:null, last_backing_run:null}`；
/// - `POST /automations/generate_creation_prompt` → 回显 `prompt`（空则取 `title`）。
async fn automation_runs(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    if path == "/backend-api/automations/generate_creation_prompt" {
        let body = parse_object_body(ctx.body)?;
        let mut prompt = body_str(&body, "prompt");
        if prompt.is_empty() {
            prompt = body_str(&body, "title");
        }
        return Ok(HandlerResponse::json(&json!({"prompt": prompt})));
    }
    let file = ctx.config.data.dir.join(AUTOMATION_RUNS_FILE);
    let rest = path.strip_prefix("/backend-api/automation/").unwrap_or("");
    let parts = segments(rest);
    if parts.len() < 2 {
        return Ok(HandlerResponse::json(&json!({})));
    }
    let automation_id = parts[0].as_str();
    let tail: Vec<&str> = parts[1..].iter().map(String::as_str).collect();
    match tail.as_slice() {
        ["run"] if is_write_method(ctx.method) => {
            let _guard = STATE_LOCK.lock().await;
            let mut runs = load_runs(&file);
            let id = next_run_id(&file, &runs);
            runs.push(build_run(&id, automation_id, &now_iso()));
            save_runs(ctx.config, &file, &runs)?;
            Ok(HandlerResponse::json(
                &json!({"run_id": id, "history_run_id": id}),
            ))
        }
        ["run", _key] => Ok(HandlerResponse::json(&json!("completed"))),
        ["runs"] => {
            let runs = load_runs(&file);
            let items: Vec<Value> = runs_for(&runs, automation_id)
                .into_iter()
                .rev()
                .cloned()
                .collect();
            Ok(HandlerResponse::json(
                &json!({"runs": items, "cursor": null}),
            ))
        }
        ["runs", "latest"] => {
            let runs = load_runs(&file);
            let latest = runs_for(&runs, automation_id).last().cloned().cloned();
            Ok(HandlerResponse::json(&json!({
                "latest_update": null,
                "last_run": latest,
            })))
        }
        ["runs", run_id] => {
            let runs = load_runs(&file);
            let found = runs.iter().find(|run| {
                run.get("id").and_then(Value::as_str) == Some(*run_id)
                    && run.get("automation_id").and_then(Value::as_str) == Some(automation_id)
            });
            match found {
                Some(run) => Ok(HandlerResponse::json(&json!({
                    "run": run,
                    "latest_update": null,
                    "metadata": {"automation_requires_user_action": false},
                }))),
                None => Err(HandlerError {
                    status: 404,
                    detail: format!("automation run not found: {run_id}"),
                }),
            }
        }
        ["runs", run_id, "read"] if is_write_method(ctx.method) => {
            let _guard = STATE_LOCK.lock().await;
            let mut runs = load_runs(&file);
            let mut changed = false;
            for run in runs.iter_mut() {
                if run.get("id").and_then(Value::as_str) == Some(*run_id) {
                    if let Some(obj) = run.as_object_mut() {
                        obj.insert("is_unread".to_string(), json!(false));
                        changed = true;
                    }
                }
            }
            if changed {
                save_runs(ctx.config, &file, &runs)?;
            }
            Ok(HandlerResponse::json(&json!({})))
        }
        ["execution_threads"] => Ok(HandlerResponse::json(&json!({
            "threads": [],
            "cursor": null,
            "has_more": false,
        }))),
        ["latest_backing_run"] => Ok(HandlerResponse::json(&json!({
            "latest_update": null,
            "last_backing_run": null,
        }))),
        _ => Ok(HandlerResponse::json(&json!({}))),
    }
}

// ---- 技能开关联动（TASK-205 欠账）----

fn disabled_skill_names(ctx: &HandlerCtx<'_>, plugin_id: &str) -> Vec<String> {
    if plugin_id.is_empty() {
        return Vec::new();
    }
    let file = ctx
        .config
        .data
        .dir
        .join(crate::handlers_extra5::SKILL_STATE_FILE);
    let prefix = format!("{plugin_id}/");
    match load_json_object(&file).get("disabled") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|key| key.strip_prefix(&prefix))
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn patch_disabled_names(ctx: &HandlerCtx<'_>, obj: &mut Map<String, Value>) {
    let plugin_id = obj
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let names = disabled_skill_names(ctx, &plugin_id);
    obj.insert("disabled_skill_names".to_string(), json!(names));
}

/// 把 `fake_skill_state.json` 里 `"{plugin_id}/{skill_name}"` 的禁用项写回插件 raw 的
/// `disabled_skill_names`（消费点 37375@70233 与 165912@4883 按该键判技能是否启用）：
/// `plugin_detail` / `ps_plugin_detail` 为顶层 raw，`plugin_canonical_app` 与未知插件为 `{plugin:{...}}`。
fn patch_plugin_skills(ctx: &HandlerCtx<'_>, response: HandlerResponse) -> HandlerResponse {
    let Ok(mut doc) = serde_json::from_slice::<Value>(&response.body) else {
        return response;
    };
    if let Some(root) = doc.as_object_mut() {
        if let Some(plugin) = root.get_mut("plugin").and_then(Value::as_object_mut) {
            patch_disabled_names(ctx, plugin);
        } else {
            patch_disabled_names(ctx, root);
        }
    }
    HandlerResponse::json(&doc)
}

/// `GET /backend-api/ps/plugins/installed`（TASK-210）：在 `handlers_plugins::plugins_installed`
/// 的 `plugins[]` raw 上回填 `disabled_skill_names`，与 `plugin_detail` / `plugin_canonical_app` 同源。
pub fn plugins_installed(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let response = crate::handlers_plugins::plugins_installed(ctx);
    let Ok(mut doc) = serde_json::from_slice::<Value>(&response.body) else {
        return response;
    };
    if let Some(plugins) = doc.get_mut("plugins").and_then(Value::as_array_mut) {
        for plugin in plugins {
            if let Some(obj) = plugin.as_object_mut() {
                patch_disabled_names(ctx, obj);
            }
        }
    }
    HandlerResponse::json(&doc)
}

// ---- 浏览器设置落盘（P2-6）----

fn browser_settings_defaults() -> Map<String, Value> {
    match json!({
        "preferences": {
            "full_cdp_access_enabled": false,
            "webmcp_enabled": true,
            "approval_mode": "always_ask",
            "history_approval_mode": "always_ask",
            "iab_history_approval_mode": "always_ask",
            "download_approval_mode": "always_ask",
            "upload_approval_mode": "always_ask",
        },
        "rules": {},
        "revision": 1,
    }) {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn load_browser_settings(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let mut doc = browser_settings_defaults();
    for (key, value) in stored.unwrap_or_default() {
        doc.insert(key, value);
    }
    (doc, issue)
}

fn is_bool_pref(key: &str) -> bool {
    matches!(key, "full_cdp_access_enabled" | "webmcp_enabled")
}

fn is_mode_pref(key: &str) -> bool {
    matches!(
        key,
        "approval_mode"
            | "history_approval_mode"
            | "iab_history_approval_mode"
            | "download_approval_mode"
            | "upload_approval_mode"
    )
}

/// `GET/PATCH /wham/browser/settings`（844655@22286/27502）：GET 回 `{preferences,rules,revision}`；
/// 写方法把 `preferences` 与 `rule_updates[{resource,pattern,decision}]` 合并落盘 `fake_browser_settings.json`，
/// `revision` 递增，响应为完整文档（消费点把 PATCH 响应直接 `setQueryData`，缺 preferences/rules 会丢缓存）。
async fn wham_browser_settings(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let file = ctx.config.data.dir.join(BROWSER_SETTINGS_FILE);
    if !is_write_method(ctx.method) {
        return Ok(HandlerResponse::json(&Value::Object(
            load_browser_settings(&file).0,
        )));
    }
    let body = parse_object_body(ctx.body)?;
    let _guard = STATE_LOCK.lock().await;
    let (mut doc, issue) = load_browser_settings(&file);
    let mut issue = issue;
    state_store::flag_not_object(&mut issue, &doc, "preferences");
    state_store::flag_not_object(&mut issue, &doc, "rules");
    state_store::flag_not_u64(&mut issue, &doc, "revision");
    let mut prefs = doc
        .get("preferences")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(patch) = body.get("preferences").and_then(Value::as_object) {
        for (key, value) in patch {
            let ok = (is_bool_pref(key) && value.is_boolean())
                || (is_mode_pref(key) && value.is_string());
            if ok {
                prefs.insert(key.clone(), value.clone());
            }
        }
    }
    let mut rules = doc
        .get("rules")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(updates) = body.get("rule_updates").and_then(Value::as_array) {
        for update in updates {
            let resource = update.get("resource").and_then(Value::as_str).unwrap_or("");
            let pattern = update.get("pattern").and_then(Value::as_str).unwrap_or("");
            if resource.is_empty() || pattern.is_empty() {
                continue;
            }
            let mut entry = rules
                .get(resource)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            match update.get("decision") {
                Some(Value::String(decision)) if decision == "allow" || decision == "deny" => {
                    entry.insert(pattern.to_string(), Value::String(decision.clone()));
                }
                Some(Value::Null) | None => {
                    entry.remove(pattern);
                }
                _ => {}
            }
            if entry.is_empty() {
                rules.remove(resource);
            } else {
                rules.insert(resource.to_string(), Value::Object(entry));
            }
        }
    }
    let revision = doc.get("revision").and_then(Value::as_u64).unwrap_or(1) + 1;
    doc.insert("preferences".to_string(), Value::Object(prefs));
    doc.insert("rules".to_string(), Value::Object(rules));
    doc.insert("revision".to_string(), json!(revision));
    save_json_object(ctx.config, &file, &doc, issue.as_ref())?;
    Ok(HandlerResponse::json(&Value::Object(doc)))
}

// ---- 远程控制（P2-7）----

/// `/backend-api/wham/remote/control*`（509236@2628400）：
/// - `/mfa_requirement` → `{requirement:"not_required"}`（消费点只判 `=== "required"`）；
/// - `/clients` → `{items:[], cursor:null}`（消费点读 `n.items`，旧 `{clients:[]}` 会 undefined）；
/// - `DELETE /clients/{client_id}` → `{}`；
/// - `POST /client/pair` → `{environment_id}`（261525@159432 读 `e.environment_id`）；
/// - `/refresh` 结尾 → `{}`（保持旧行为）。
fn wham_remote_control(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path.ends_with("/wham/remote/control/mfa_requirement") {
        return HandlerResponse::json(&json!({"requirement": "not_required"}));
    }
    if path.ends_with("/wham/remote/control/client/pair") {
        return HandlerResponse::json(&json!({"environment_id": "env_local_1"}));
    }
    if path.contains("/wham/remote/control/clients") {
        if method_is(ctx.method, "DELETE") {
            return HandlerResponse::json(&json!({}));
        }
        return HandlerResponse::json(&json!({"items": [], "cursor": null}));
    }
    if path.ends_with("/refresh") {
        return HandlerResponse::json(&json!({}));
    }
    HandlerResponse::json(&json!({"items": [], "cursor": null}))
}

// ---- 实时语音 calls 转发（P2-9）----

/// `POST /backend-api/wham/realtime/calls` 与 `/realtime/v1/voice/connections` 统一交给
/// `service_proxy::voice_proxy`：未配置 `voice.base_url` 时由 `service_config` 返回 503 可读提示，
/// 不再返回 schema 非法的 200 `{}`。
async fn voice_proxy_ext(ctx: &HandlerCtx<'_>) -> Option<Result<HandlerResponse, HandlerError>> {
    Some(crate::service_proxy::voice_proxy(ctx).await)
}

// ---- 工作区管理最小面（P2-14）----

fn team_view(team_id: &str, body: &Map<String, Value>) -> Value {
    json!({
        "id": team_id,
        "name": body_str(body, "name"),
        "description": body_str(body, "description"),
        "role": "account-owner",
        "status": "active",
    })
}

fn user_view(user_id: &str) -> Value {
    json!({
        "id": user_id,
        "email": "",
        "name": "",
        "role": "account-owner",
        "seat_type": "default",
        "status": "active",
        "deactivated_time": null,
    })
}

/// `/backend-api/accounts/{account_id}/{users,invites,teams,workspace_policy}*` 最小空结构
/// （当前 personal 账号无流量；形状按 webview 消费点 139037@1511、238886@5522、196333@26625/25800、
/// 101602@68949、293973@1810、509236@14826749/15251780、141864@51247/65613、122949@17673、123291@38032）。
fn workspace_admin(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let body = parse_object_body(ctx.body).unwrap_or_default();
    let parts = segments(path);
    if parts.len() < 4 || parts[0] != "backend-api" || parts[1] != "accounts" {
        return HandlerResponse::json(&json!({}));
    }
    let rest: Vec<&str> = parts[3..].iter().map(String::as_str).collect();
    let ok = |value: Value| HandlerResponse::json(&value);
    match rest.as_slice() {
        ["users"] => ok(json!({"items": [], "total": 0, "has_more": false})),
        ["users", "owner_count"] => ok(json!({"total_count": 0})),
        ["users", "seat_type_counts"] => ok(json!({
            "seat_type_counts": {"default": 0, "prolite": 0, "usage_based": 0},
        })),
        ["users", user_id] => {
            if is_write_method(ctx.method) || method_is(ctx.method, "DELETE") {
                ok(json!({"success": true}))
            } else {
                ok(user_view(user_id))
            }
        }
        ["users", _, "onboarding_answers"] => ok(json!({})),
        ["users", _, "onboarding_information"] => ok(json!({"role": "", "departments": []})),
        ["users", _, "seat", "update"] => ok(json!({"success": true})),
        ["invites"] => match ctx.method.to_ascii_uppercase().as_str() {
            "DELETE" => ok(json!({})),
            "POST" => ok(json!({"invites": []})),
            _ => ok(json!({"items": [], "total": 0})),
        },
        ["invites", "request"] => {
            if is_write_method(ctx.method) {
                ok(json!({"outcome": "requested"}))
            } else {
                ok(json!({"items": [], "total": 0}))
            }
        }
        ["invites", "accept_all_requests"] => ok(json!({})),
        ["invites", _] => ok(json!({"success": true})),
        ["invites", _, "resend"] => ok(json!({"success": true})),
        ["teams"] => {
            if is_write_method(ctx.method) {
                ok(team_view("team_local_1", &body))
            } else {
                ok(json!([]))
            }
        }
        ["teams", "avatars"] => ok(json!({"avatars": {}})),
        ["teams", team_id] => ok(team_view(team_id, &body)),
        ["teams", _, "activities"] => ok(json!({"items": [], "cursor": null})),
        ["teams", _, "dots"] => ok(json!({})),
        ["teams", team_id, "join"] => ok(team_view(team_id, &body)),
        ["teams", _, "members"] => {
            if is_write_method(ctx.method) || method_is(ctx.method, "DELETE") {
                ok(json!({}))
            } else {
                ok(json!([]))
            }
        }
        ["teams", _, "members", "batch"] => ok(json!({})),
        ["teams", _, "sites"] | ["teams", _, "spaces"] => {
            ok(json!({"items": [], "next_cursor": null}))
        }
        ["workspace_policy"] => ok(json!({"workspace_policy": ""})),
        ["workspace_policy", "acknowledge"] => {
            if is_write_method(ctx.method) {
                ok(json!({
                    "policy_hash": body_str(&body, "policy_hash"),
                    "last_acknowledged_at": now_iso(),
                }))
            } else {
                ok(json!({"policy_hash": "", "last_acknowledged_at": null}))
            }
        }
        _ => ok(json!({})),
    }
}
