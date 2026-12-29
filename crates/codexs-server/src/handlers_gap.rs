//! 缺口补齐 handler（2026-12-26 路由覆盖与 schema 审计新增的端点）。
//!
//! 由 `handlers_extra7::dispatch_or_extra` 在 extra7 之后、extra6 之前调用；未命中返回 `None`。
//!
//! 响应形状逐条对照客户端消费点（webview chunk@偏移 / app.asar 601 / codex.exe 字符串）：
//! - 高优先：`/backend-api/v1/entitlements`（509236@4765322）、auth.openai.com 设备授权
//!   （codex.exe `UserCodeResp` / `CodeSuccessResp` 字段池）、`/oauth/authorize` 与
//!   `/oauth/siwc/browser-grants`（app.asar 601@3812750/@1526255）。
//! - 中优先：tbo、conversations、codex sites/remote control/notification subscriptions、
//!   flora cca executor、meetings stream、sentinel 资源等。
//!
//! 明确不做（保持未建模或既有路由，不在本批升级）：`/backend-api/codex/responses`（HTTP/WS 代理）、
//! `/backend-api/f/conversation`（WS 升级）、`codex-cloud-backend.chatgpt.com`、`api.openai.com`、
//! `api.chatgpt.com`（hosts 未映射）、`/api/codex/*` 别名。`/backend-api/celsius/ws/user` 保持静态 `{}`
//! （客户端读 `.websocket_url`；缺失时仅退避重连并回落轮询，WS 升级不在本批）。
//!
//! 形状不确定的端点返回最小合法 JSON 或显式错误，并在注释标注 `unverified`。

use chrono::Utc;
use codexs_core::jwt;
use serde_json::{Map, Value, json};

use crate::handlers::{method_is, parse_json_body_checked, percent_decode};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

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

fn json_status(status: u16, value: &Value) -> HandlerResponse {
    HandlerResponse {
        status,
        body: serde_json::to_vec(value)
            .expect("serde_json::Value 序列化不会失败")
            .into(),
        content_type: Some("application/json".to_string()),
        cache_control: true,
        extra_headers: Vec::new(),
    }
}

fn text_response(status: u16, content_type: &str, body: &str) -> HandlerResponse {
    HandlerResponse {
        status,
        body: body.as_bytes().to_vec().into(),
        content_type: Some(content_type.to_string()),
        cache_control: true,
        extra_headers: Vec::new(),
    }
}

fn detail(status: u16, detail: &str) -> HandlerResponse {
    json_status(status, &json!({"detail": detail}))
}

fn object_body(ctx: &HandlerCtx<'_>) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(ctx.body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

/// 按 handler 名分发；未命中返回 `None`（回落调用方默认分支）。
pub async fn dispatch(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    let result = match name {
        "entitlements" => Ok(entitlements(ctx)),
        "auth_oauth" => Ok(auth_oauth(ctx)),
        "auth_device" => Ok(auth_device(ctx)),
        "codex_remote_control" => codex_remote_control(ctx),
        "codex_sites" => Ok(codex_sites(ctx)),
        "dictation_stream_connect_info" => Ok(dictation_stream_connect_info(ctx)),
        "flora_cca_executor" => flora_cca_executor(ctx),
        "meetings_stream" => Ok(meetings_stream(ctx)),
        "tbo_primary" => Ok(tbo_primary(ctx)),
        "tbo_item" => Ok(tbo_item(ctx)),
        "wham_workspace_messages" => Ok(wham_workspace_messages(ctx)),
        "wham_thread_estimates_query" => wham_thread_estimates_query(ctx),
        "conversation_by_id" => Ok(conversation_by_id(ctx)),
        "conversation_messages" => Ok(conversation_messages(ctx)),
        "accounts_users_name" => Ok(accounts_users_name(ctx)),
        "onboarding_recommendations" => Ok(onboarding_recommendations(ctx)),
        "wham_shared_threads_item" => Ok(wham_shared_threads_item(ctx)),
        "codex_notification_subscriptions" => Ok(codex_notification_subscriptions(ctx)),
        "estuary_content" => Ok(estuary_content(ctx)),
        "sentinel_assets" => Ok(sentinel_assets(ctx)),
        _ => return None,
    };
    Some(result)
}

/// `GET /backend-api/v1/entitlements`（webview 509236@4765322）：
/// zod 结构为 `{account_id: string, refresh_after_seconds: number>=0}` 且 catchall 只允许
/// `boolean | null`；startup 查询读 `can_edit_empty_showcase`（950289@81751）。
fn entitlements(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let acct = &ctx.runtime.account;
    HandlerResponse::json(&json!({
        "account_id": acct.account_id,
        "refresh_after_seconds": 3600,
        "can_edit_empty_showcase": false,
    }))
}

/// auth.openai.com 的交互式浏览器端点（app.asar 601@3812750 `/oauth/authorize`、
/// 601@1526255 `/oauth/siwc/browser-grants`、codex.exe `/codex/device`）：
/// 本地假后端不实现真实登录/授权码回调；显式 501 + OAuth 错误体（unverified：未找到成功响应消费点）。
fn auth_oauth(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let (error, description) = match path_only(ctx.path) {
        "/oauth/authorize" => (
            "unsupported",
            "local fake backend does not implement browser OAuth authorize",
        ),
        "/oauth/siwc/browser-grants" => (
            "unsupported",
            "local fake backend does not implement Sign in with ChatGPT browser grants",
        ),
        "/codex/device" => (
            "unsupported",
            "local fake backend does not implement interactive device login page",
        ),
        _ => (
            "unsupported",
            "local fake backend does not implement this auth endpoint",
        ),
    };
    json_status(
        501,
        &json!({"error": error, "error_description": description}),
    )
}

/// auth.openai.com 设备授权（codex.exe `login/src/device_code_auth.rs` / `device_login.rs`）：
/// - `/deviceauth/usercode` → `UserCodeResp` 3 字段（字段池 `device_auth_id user_code interval`）；
/// - `/deviceauth/token` → `CodeSuccessResp` 3 字段（`authorization_code code_challenge code_verifier`，
///   形状 unverified）；随后 CLI 用授权码走既有 `/oauth/token` 换 token；
/// - `/deviceauth/callback` → 浏览器回调占位（unverified）。
fn auth_device(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path.ends_with("/deviceauth/usercode") {
        return HandlerResponse::json(&json!({
            "device_auth_id": "local-device-auth",
            "user_code": "LOCAL-CODE",
            "interval": 5,
        }));
    }
    if path.ends_with("/deviceauth/token") {
        return HandlerResponse::json(&json!({
            "authorization_code": "local-device-code",
            "code_challenge": "local-challenge",
            "code_verifier": "local-verifier",
        }));
    }
    HandlerResponse::json(&json!({"success": true}))
}

/// `GET/POST/PATCH /backend-api/codex/remote/control/*`（app.asar 601@3774773/@3830760）：
/// - `.../environments` 与 `.../clients/{client_id}/environments` → `{items:[],cursor:null}`；
/// - `.../environments/{env_id}` → 最小环境对象（PATCH 回显 body.name）；
/// - 其余客户端登记/刷新（device key proof）未实现 → 404 `detail`，客户端按 feature unavailable /
///   not found 处理（refresh/start 依赖 `Remote-control client not found` 触发重新登记）。
fn codex_remote_control(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = path_only(ctx.path);
    if method_is(ctx.method, "GET") && path.ends_with("/environments") {
        return Ok(HandlerResponse::json(&json!({"items": [], "cursor": null})));
    }
    let segs = segments(path);
    if let Some(index) = segs.iter().position(|part| part == "environments")
        && segs.len() == index + 2
    {
        let env_id = &segs[index + 1];
        let body = object_body(ctx)?;
        let name = body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Ok(HandlerResponse::json(&json!({
            "env_id": env_id,
            "display_name": name,
            "host_name": name,
            "kind": "remote_control",
            "client_type": "CODEX_UNKNOWN",
            "online": false,
            "busy": false,
            "os": "",
            "arch": "",
            "app_server_version": "",
            "installation_id": null,
            "last_seen_at": null,
        })));
    }
    Ok(detail(404, "Remote-control client not found"))
}

/// `/backend-api/codex/sites/session_bootstrap`（POST，app.asar 601@3028410）：
/// 客户端 zod `eb_` 要求 `{status:"issued", id_token:非空, expires_in:正数}`。
/// `/backend-api/codex/sites/access`（GET，webview 509236@4398224）读 `enabled`。
fn codex_sites(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if path_only(ctx.path).ends_with("/session_bootstrap") {
        let acct = &ctx.runtime.account;
        let token = jwt::make_jwt_now(acct, Utc::now());
        return HandlerResponse::json(&json!({
            "status": "issued",
            "id_token": token,
            "expires_in": 120,
        }));
    }
    HandlerResponse::json(&json!({"enabled": false}))
}

/// `GET /backend-api/codex/dictation-stream-connect-info`（app.asar 601@509754 拦截同路径，
/// 返回 `{websocketUrl, protocols}`；webview 446058 只保留路径常量）。
fn dictation_stream_connect_info(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({
        "websocketUrl": "wss://chatgpt.com/backend-api/dictation/stream?client_type=desktop",
        "protocols": ["chatgpt-dictation", "openai-bearer.local", "codex-desktop"],
    }))
}

/// `/backend-api/flora/cca/executor`（app.asar 601@4932649/@4933451）：
/// DELETE 响应是裸非负整数；POST/PATCH 响应过 zod `ep`：`{executor_id, custom_display_name}`。
fn flora_cca_executor(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if method_is(ctx.method, "DELETE") {
        return Ok(HandlerResponse::json(&json!(0)));
    }
    let body = object_body(ctx)?;
    let name = body
        .get("custom_display_name")
        .and_then(Value::as_str)
        .or_else(|| body.get("displayName").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .unwrap_or("Local Computer");
    Ok(HandlerResponse::json(&json!({
        "executor_id": "local-executor-1",
        "custom_display_name": name,
    })))
}

/// `/backend-api/meetings/stream/v2/sessions*`（app.asar 601@3396021/@4872922）：
/// 客户端只对 409/422 错误体做 `errorCode` 判断；成功响应形状未在客户端确认（unverified），
/// GET 回空列表、其余回最小会话对象。
fn meetings_stream(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if method_is(ctx.method, "GET") {
        return HandlerResponse::json(&json!({"items": [], "next_cursor": null}));
    }
    HandlerResponse::json(&json!({
        "session_id": "meeting_local_1",
        "state": "complete",
    }))
}

/// `/backend-api/tbo/primary`（GET/PUT/DELETE，webview 19850@1251/@6208、913149@486、509236@11613949）：
/// `{selection:null, profile:null}` 被客户端识别为 empty；PUT 响应经 `g.$` 读取
/// `profile` / `selection` 字段（空值不写入任何档案）。
fn tbo_primary(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({"selection": null, "profile": null}))
}

/// `GET /backend-api/tbo/{tbo_id}`（webview 509236@11437037 宠物头像 / cloud aeon 查询）：
/// 本地无 TBO 档案，返回客户端识别的 404 `detail`（查询侧按 not-found 返回 null）。
fn tbo_item(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    detail(404, "Cloud Aeon not found or unavailable")
}

/// `GET /backend-api/wham/workspace-messages`（webview 151612@4516 读 `messages[]`；
/// codex.exe `GetWorkspaceMessagesResponse` 3 字段 `messages/gateway/featureEnabled`）。
fn wham_workspace_messages(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({
        "messages": [],
        "gateway": null,
        "featureEnabled": false,
    }))
}

/// `POST /backend-api/wham/usage/thread-estimates/query`（codex.exe `chatgpt_turn_cost.rs`）：
/// 请求含 `thread_ids`；响应 `ThreadUsageQueryResponse` 只有 1 字段 `threads`
/// （按 thread_id 映射 `ThreadUsageEstimate`，形状 unverified：map 形态）。
fn wham_thread_estimates_query(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let body = object_body(ctx)?;
    let mut threads = Map::new();
    if let Some(ids) = body.get("thread_ids").and_then(Value::as_array) {
        for id in ids.iter().filter_map(Value::as_str) {
            threads.insert(
                id.to_string(),
                json!({
                    "estimated_usage_usd_micros": 0,
                    "estimated_usage_credits_micros": 0,
                    "native_usage_usd_micros": 0,
                    "groups": [],
                }),
            );
        }
    }
    Ok(HandlerResponse::json(&json!({"threads": threads})))
}

/// `GET /backend-api/conversations/{conversation_id}`（webview 509236@6201349 / 165223@14452）：
/// 客户端 zod 要求 `mapping` 为对象；空会话附 `messages` / `page_info` / `safe_urls` / `blocked_urls`。
fn conversation_by_id(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let conversation_id = segments(ctx.path).last().cloned().unwrap_or_default();
    HandlerResponse::json(&json!({
        "conversation_id": conversation_id,
        "title": "",
        "create_time": 0,
        "update_time": 0,
        "mapping": {},
        "current_node": null,
        "messages": [],
        "page_info": {"has_previous_page": false, "start_cursor": null, "end_cursor": null},
        "safe_urls": [],
        "blocked_urls": [],
        "is_archived": false,
        "async_status": null,
        "conversation_origin": null,
        "default_model_slug": null,
    }))
}

/// `GET /backend-api/conversations/{conversation_id}/messages`（webview 165223@14452/@15978）：
/// 读 `messages` / `page_info.has_previous_page` / `page_info.start_cursor` / `safe_urls` / `blocked_urls`。
fn conversation_messages(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({
        "messages": [],
        "page_info": {"has_previous_page": false, "start_cursor": null, "end_cursor": null},
        "cursor": null,
        "safe_urls": [],
        "blocked_urls": [],
    }))
}

/// `PATCH /backend-api/accounts/users/name`（webview 509236@5470095）：客户端不读响应体，仅刷新 `/me`。
fn accounts_users_name(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({"success": true}))
}

/// `/backend-api/onboarding/recommendations`（webview 509236@11074370）：
/// GET 在 `status !== "ready"` 时客户端直接返回 null；POST 为 fire-and-forget。
fn onboarding_recommendations(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if !method_is(ctx.method, "GET") {
        return HandlerResponse::json(&json!({}));
    }
    HandlerResponse::json(&json!({
        "status": "unavailable",
        "provider_id": "codex-sidebar-onboarding-checklist",
        "assignment_source": null,
        "task_ids": [],
        "tasks": [],
        "personalized_task_fallbacks": {},
    }))
}

/// `GET /backend-api/wham/shared_threads/{share_id}`（webview 141500@916 / 142398@22120）：
/// 本地无共享快照；客户端对 404 返回 null / unavailable（快照 schema 复杂，不伪造）。
fn wham_shared_threads_item(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    detail(404, "Shared thread not found")
}

/// `POST /backend-api/codex/notification/subscriptions`（webview 509236@13721713）：
/// 客户端校验 `account_id` / `account_user_id` 且 `renewal_seconds` 为正整数。
fn codex_notification_subscriptions(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let acct = &ctx.runtime.account;
    HandlerResponse::json(&json!({
        "account_id": acct.account_id,
        "account_user_id": acct.account_user_id,
        "renewal_seconds": 60,
    }))
}

/// `/backend-api/estuary/content*`（app.asar 601@508752 列入允许带 auth 的路径；webview 509236@4892718
/// 作为图片资源 URL 前缀）：本地无内容存储，返回 404（unverified：客户端按资源加载失败处理）。
fn estuary_content(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    detail(404, "Asset not found")
}

/// `/backend-api/sentinel/sdk.js` 与 `/backend-api/sentinel/frame.html`（webview 509236@5652522）：
/// sdk.js 加载后只要求 `window.SentinelSDK` 非空，后续调用均走可选链；frame.html 未找到消费点（unverified）。
fn sentinel_assets(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if path_only(ctx.path).ends_with("/sentinel/sdk.js") {
        text_response(
            200,
            "application/javascript; charset=utf-8",
            "window.SentinelSDK = window.SentinelSDK || {};\n",
        )
    } else {
        text_response(
            200,
            "text/html; charset=utf-8",
            "<!doctype html><html><head><meta charset=\"utf-8\"></head><body></body></html>\n",
        )
    }
}

#[cfg(test)]
#[path = "handlers_gap_tests.rs"]
mod tests;
