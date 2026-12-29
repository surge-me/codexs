//! 设置面 P1 批次 B 镜像（对应 TASK-207）：账户安全与生命周期、支付/订阅/钱包、连接器/服务账号/插件、
//! 资料与周边设置（startups / bazaar / profiles / flora / dictation / memories 摘要流）。
//!
//! 形状逐条对照 webview 消费点（chunk@偏移见 devlog 207）。旧 `local_backend.py` 仅
//! `/accounts/sessions`、`/client_applications`（1784）、`/accounts/security/recommendations`（1788）、
//! `/aip/connectors/*`（1648/1657/1661）、`/flora/browser/passkeys`（1860）、`/wham/settings/code_review`（1881）、
//! `/password-managers/1password`（1905）、`/ps/plugins/*`（1940/1972）、`/payments/payment_method`（2129）、
//! `/wham/github/connections`（2145）、`/user_segments`（2237）、`/memories/about_you/summary*`（1589）有显式分支，
//! 其余走 `/backend-api/` 兜底 200 `{}`（2266）。本模块全部为只读响应，不落盘。

use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use crate::handlers::{is_write_method, method_is, parse_json_body_checked, percent_decode};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

/// 内置插件目录（id → 短名 / 展示名 / canonical app id）。名称取自 webview 994052 内置目录与 182679 连接器映射。
const BUILTIN_PLUGINS: [(&str, &str, &str, &str); 7] = [
    (
        "plugin_asdk_app_695bfc98071c8191bac7bc479aa27de7",
        "box",
        "Box",
        "connector_box",
    ),
    (
        "plugin_asdk_app_697d413990c88191a2bf4799604f8f6c",
        "salesforce",
        "Salesforce",
        "connector_salesforce",
    ),
    (
        "plugin_asdk_app_69a1d78e929881919bba0dbda1f6436d",
        "slack",
        "Slack",
        "connector_slack",
    ),
    (
        "plugin_asdk_app_69c18c28f1188191bf5b8445c4ab0a2e",
        "notion",
        "Notion",
        "connector_notion",
    ),
    (
        "plugin_connector_1p_95d39881713c8191931482a62d6edff9",
        "gmail",
        "Gmail",
        "connector_gmail",
    ),
    (
        "plugin_connector_1p_ab21a553bfbc81919ea8fd1858e3ffa7",
        "google-drive",
        "Google Drive",
        "connector_google_drive",
    ),
    (
        "plugin_connector_1p_f8509de903288191b14a160c6c5d20b0",
        "google-calendar",
        "Google Calendar",
        "connector_google_calendar",
    ),
];

/// 1Password 授权入口（webview 981178@138974 白名单要求 origin+pathname 命中
/// `https://my.1password.com/oauth/authorize`，否则消费点直接抛 Invalid 1Password authorization destination）。
const ONEPASSWORD_AUTHORIZE_URL: &str =
    "https://my.1password.com/oauth/authorize?client_id=local_fake&state=local";
/// 访问请求 expires_at（毫秒时间戳，远未来；消费点只用于 `expires_at - Date.now()` 计算轮询截止）。
const ACCESS_REQUEST_EXPIRES_AT: i64 = 4_102_444_800_000;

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

fn last_segment(path: &str) -> String {
    segments(path).pop().unwrap_or_default()
}

/// 倒数第 `index` 段（`index=2` 即倒数第二段）。
fn segment_from_end(path: &str, index: usize) -> String {
    let parts = segments(path);
    parts
        .len()
        .checked_sub(index)
        .and_then(|i| parts.get(i))
        .cloned()
        .unwrap_or_default()
}

fn parse_object_body(body: &[u8]) -> Map<String, Value> {
    match parse_json_body_checked(body) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn body_str(body: &Map<String, Value>, key: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn header_str(ctx: &HandlerCtx<'_>, name: &str) -> String {
    ctx.headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string()
}

fn sse_response(body: String) -> HandlerResponse {
    HandlerResponse {
        status: 200,
        body: body.into(),
        content_type: Some("text/event-stream".to_string()),
        cache_control: false,
        extra_headers: Vec::new(),
    }
}

/// `handlers.rs` 的唯一兜底：先查本模块（TASK-207），未命中再交回 `handlers_extra5`。
pub async fn dispatch_or_extra(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    if let Some(result) = dispatch_extra6(name, ctx).await {
        return Some(result);
    }
    crate::handlers_extra5::dispatch_or_extra(name, ctx).await
}

async fn dispatch_extra6(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    let result = match name {
        "accounts_security" => Ok(accounts_security(ctx)),
        "payments_wallet" => Ok(payments_wallet(ctx)),
        "ps_v2_links" => Ok(ps_v2_links(ctx)),
        "aip_connectors_v2" => Ok(aip_connectors_v2(ctx)),
        "ps_plugin_detail" => Ok(ps_plugin_detail(ctx)),
        "ps_plugin_admin" => Ok(ps_plugin_admin(ctx)),
        "wham_code_hosting" => Ok(wham_code_hosting(ctx)),
        "startups_benefits" => Ok(startups_benefits(ctx)),
        "profiles_bazaar" => Ok(profiles_bazaar(ctx)),
        "flora_settings" => Ok(flora_settings(ctx)),
        _ => return None,
    };
    Some(result)
}

// ---- A 账户安全与生命周期（P1-1/2/3/43、P2-18）----

/// - `GET /accounts/security_settings/info` → `{advanced_protection_mode_enabled:false, aas_eligible:false}`
///   （998884@57985/65607/72044 读两个布尔）
/// - `POST /accounts/security_settings/advanced_protection_mode/disable` → `{}`（998884@67600 不读响应体）
/// - `GET /cyber_verification/status` → `{tac1_enabled:false}`（998884@62400/62790）
/// - `POST /accounts/security/session_review/acknowledge` → `{}`（998884@167462 不读响应体）
/// - `POST /accounts/deactivate` → `{}`（771215@15724 不读响应体）
/// - `POST /accounts/transfer/copy|recover` → `{success:true}`（112797@24246/47209 读 `.success`）
/// - `GET /accounts/transfer/status` → `{status:"succeeded"}`（112797@43267/44700 读 `progress.status`）
/// - `GET /accounts/user_events` → `{events:[], next_cursor:null}`（998884@224739 读 `events.length`/`next_cursor`）
pub fn accounts_security(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    match path_only(ctx.path) {
        "/backend-api/accounts/security_settings/info" => HandlerResponse::json(&json!({
            "advanced_protection_mode_enabled": false,
            "aas_eligible": false,
        })),
        "/backend-api/cyber_verification/status" => {
            HandlerResponse::json(&json!({"tac1_enabled": false}))
        }
        "/backend-api/accounts/transfer/copy" | "/backend-api/accounts/transfer/recover" => {
            HandlerResponse::json(&json!({"success": true}))
        }
        "/backend-api/accounts/transfer/status" => {
            HandlerResponse::json(&json!({"status": "succeeded"}))
        }
        "/backend-api/accounts/user_events" => HandlerResponse::json(&json!({
            "events": [],
            "next_cursor": null,
        })),
        _ => HandlerResponse::json(&json!({})),
    }
}

// ---- B 支付 / 订阅 / 钱包（P1-34/35、P2-16）----

/// - `GET /accounts/{account_id}/customer-balance` → `{balance:0, currency:"USD", balances:{usd:0},
///   has_redeemed_gift_card:false}`（149780@790、776833@11923 读 `balances.usd`/`currency`/`balance`）
/// - `GET/POST .../complete_payment/invoice_details` → 三个 false（198302@48995 读 `available`/
///   `delinquent_upgrade_recovery_supported`/`payment_retry_safe`，任一 false 即安全退出）
/// - `GET/PATCH /payments/invoice-expensing` → `{enabled:false, eligible:false, destination:null, email:null}`
///   （776833@38129 读 `enabled`/`destination`/`eligible`）
/// - `POST /payments/invoice-expensing/{invoice_id}/send` → `{}`（776833@46054 不读响应体）
/// - `POST /payments/billing/mandate-authorization` → `{status:"not_required"}`（776833@58800/59400）
/// - `GET /payments/checkout/{processor_entity}/{checkout_session_id}` → 回显并 `show_ads_credit_banner:false`
///   （123291@55300 要求 tag/两个回显/status/payment_status，banner 非 true 即返回 false）
/// - `POST /payments/payment_method` → `{status:"not_required", client_secret:null}`（509236@8643300、674132@49300）
pub fn payments_wallet(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path.ends_with("/customer-balance") {
        return HandlerResponse::json(&json!({
            "balance": 0,
            "currency": "USD",
            "balances": {"usd": 0},
            "has_redeemed_gift_card": false,
        }));
    }
    if path.ends_with("/complete_payment/invoice_details") {
        return HandlerResponse::json(&json!({
            "available": false,
            "delinquent_upgrade_recovery_supported": false,
            "payment_retry_safe": false,
        }));
    }
    if path == "/backend-api/payments/invoice-expensing" {
        return HandlerResponse::json(&json!({
            "enabled": false,
            "eligible": false,
            "destination": null,
            "email": null,
        }));
    }
    if path.starts_with("/backend-api/payments/checkout/") {
        return HandlerResponse::json(&json!({
            "tag": "custom_checkout_session",
            "checkout_session_id": last_segment(path),
            "processor_entity": segment_from_end(path, 2),
            "status": "complete",
            "payment_status": "paid",
            "show_ads_credit_banner": false,
            "experiments": {},
            "reactivation_member_management": null,
        }));
    }
    if path == "/backend-api/payments/payment_method" {
        // P2-16 消费点为 POST（509236@8643300、674132@49300）；旧 local_backend.py:2129 任意方法回 `{}`，
        // 故仅 POST 回 POST 形状，其余方法回 `{}`（TASK-212 低-3）。
        if method_is(ctx.method, "POST") {
            return HandlerResponse::json(&json!({
                "status": "not_required",
                "client_secret": null,
            }));
        }
        return HandlerResponse::json(&json!({}));
    }
    if path == "/backend-api/payments/billing/mandate-authorization" {
        return HandlerResponse::json(&json!({"status": "not_required"}));
    }
    HandlerResponse::json(&json!({}))
}

// ---- C 连接器 / 服务账号 / 插件（P1-24/25/26/27/28/29/30/46）----

/// - `POST /ps/v2/links/credentials` → 回显 `{id: body.link_id 或 "link_local_1", connector_id: body.connector_id}`
///   （160823@16500 zod 要求 `id` 非空且 `connector_id` 回显；选中 link 时 `id` 须相等）
/// - `PATCH /ps/v2/links/{link_id}` → `{id, name, is_read_only:false}`（583343@21700 不读响应体）
/// - `POST /ps/v2/links/siwc/start` → `{status:"fallback"}`（886632@56200：仅 `"linked"` 视为成功，其余回落）
/// - `GET/POST /ps/v2/service_accounts/{account_user_id}/workspace_connections` → `{available:true, links:[]}`
///   （101752@14688 经 upPK.d 读 `available`/`links`）
/// - `PATCH .../workspace_connections/{link_id}` → `{link_id, enabled, is_read_only:false}`（101752@29458 不读响应体）
/// - `GET /ps/v2/service_accounts/{service_account_user_id}/link_shares` → `{links:[]}`（101752@7898 解构 `{links}`）
/// - `GET/POST /ps/v2/workspace_connections/deployment_choices` → `{allowed:false, catalog_lookup_failed:false, choices:[]}`
///   （990391@21790 读 `catalog_lookup_failed` 与 `choices`）
pub fn ps_v2_links(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let body = parse_object_body(ctx.body);
    if path == "/backend-api/ps/v2/links/credentials" {
        let requested = body_str(&body, "link_id");
        let link_id = if requested.is_empty() {
            "link_local_1".to_string()
        } else {
            requested
        };
        return HandlerResponse::json(&json!({
            "id": link_id,
            "connector_id": body_str(&body, "connector_id"),
        }));
    }
    if path == "/backend-api/ps/v2/links/siwc/start" {
        return HandlerResponse::json(&json!({"status": "fallback"}));
    }
    if path.starts_with("/backend-api/ps/v2/links/") {
        return HandlerResponse::json(&json!({
            "id": last_segment(path),
            "name": body_str(&body, "name"),
            "is_read_only": false,
        }));
    }
    if path.ends_with("/link_shares") {
        return HandlerResponse::json(&json!({"links": []}));
    }
    if path.ends_with("/workspace_connections") {
        return HandlerResponse::json(&json!({"available": true, "links": []}));
    }
    if path.starts_with("/backend-api/ps/v2/service_accounts/")
        && path.contains("/workspace_connections/")
    {
        let enabled = body.get("enabled").map(|v| v.as_bool().unwrap_or(false));
        return HandlerResponse::json(&json!({
            "link_id": last_segment(path),
            "enabled": enabled.unwrap_or(false),
            "is_read_only": false,
        }));
    }
    HandlerResponse::json(&json!({
        "allowed": false,
        "catalog_lookup_failed": false,
        "choices": [],
    }))
}

/// - `POST /aip/connectors/links/noauth` → `{id, auth_type:"NONE", connector_id, name, action_names}`
///   （116016@3000 要求 `auth_type === "NONE"`）
/// - `POST /aip/connectors/links/oauth` → `{redirect_url, id, connector_id}`（182679@778600/779350 要求
///   `redirect_url` 非空；离线环境无法完成真实第三方授权，回 chatgpt.com 回调占位 URL）
/// - `POST /aip/connectors/links/api_key` → `{id, connector_id, auth_type:"API_KEY"}`（182679@777095 读 `.id`）
/// - `POST /aip/connectors/mcp` → `{connector:{...}}`（275459@60685 解构 `{connector}`）
/// - `POST /aip/connectors/mcp/refresh_actions` → `{}`（182679@810354 不读响应体）
/// - `POST /aip/connectors/mcp/oauth_config` → `{oauth_config:null}`（275459@55689 读 `?.oauth_config`）
/// - `POST /aip/connectors/service_accounts/links/list` → `{links:[]}`（101752@14062 解构 `{links}`）
/// - `DELETE /aip/connectors/service_accounts/links/{link_id}` → `{}`（101752@31843 不读响应体）
/// - `POST /aip/connectors/service_accounts/links/api_key` → `{}`（160823@19182 不读响应体）
/// - `POST /aip/connectors/batch` → `{connectors:[]}`（311835@222315、509236@4581198 解构 `{connectors}`）
/// - `POST /aip/connectors/email/send_email` → `{send_id, unsend_expires_at:null}`（702212@11823）
/// - `POST /aip/connectors/email/unsend_email` → `{}`（702212@11950 不读响应体）
/// - `POST /aip/connectors/email/send_email_status` → `{status:"sent", error_message:null}`（702212@12323）
/// - `POST /aip/connectors/github/has_installations` → `{has_installations:false}`（420460@132548、509236@4535800）
pub fn aip_connectors_v2(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let body = parse_object_body(ctx.body);
    match path {
        "/backend-api/aip/connectors/links/noauth" => HandlerResponse::json(&json!({
            "id": "link_local_1",
            "auth_type": "NONE",
            "connector_id": body_str(&body, "connector_id"),
            "name": body_str(&body, "name"),
            "action_names": body.get("action_names").cloned().unwrap_or(json!([])),
        })),
        "/backend-api/aip/connectors/links/oauth" => HandlerResponse::json(&json!({
            "redirect_url": "https://chatgpt.com/connector_platform_oauth_redirect",
            "id": "link_local_1",
            "connector_id": body_str(&body, "connector_id"),
        })),
        "/backend-api/aip/connectors/links/api_key" => HandlerResponse::json(&json!({
            "id": "link_local_1",
            "connector_id": body_str(&body, "connector_id"),
            "auth_type": "API_KEY",
        })),
        "/backend-api/aip/connectors/mcp" => HandlerResponse::json(&json!({
            "connector": mcp_connector(&body),
        })),
        "/backend-api/aip/connectors/mcp/oauth_config" => {
            HandlerResponse::json(&json!({"oauth_config": null}))
        }
        "/backend-api/aip/connectors/service_accounts/links/list" => {
            HandlerResponse::json(&json!({"links": []}))
        }
        "/backend-api/aip/connectors/batch" => HandlerResponse::json(&json!({"connectors": []})),
        "/backend-api/aip/connectors/email/send_email" => HandlerResponse::json(&json!({
            "send_id": "send_local_1",
            "unsend_expires_at": null,
        })),
        "/backend-api/aip/connectors/email/send_email_status" => HandlerResponse::json(&json!({
            "status": "sent",
            "error_message": null,
        })),
        "/backend-api/aip/connectors/github/has_installations" => {
            HandlerResponse::json(&json!({"has_installations": false}))
        }
        _ => HandlerResponse::json(&json!({})),
    }
}

fn mcp_connector(body: &Map<String, Value>) -> Value {
    json!({
        "id": "connector_local_1",
        "name": body_str(body, "name"),
        "description": body_str(body, "description"),
        "connector_type": "MCP",
        "service": "",
        "status": "ACTIVE",
        "base_url": null,
        "logo_url": body.get("logo_url").cloned().unwrap_or(Value::Null),
        "owners": [],
        "actions": [],
        "supported_auth": [],
        "mcp_events": [],
        "is_enabled": true,
        "visibility": "LISTED",
    })
}

/// 7 个内置插件（P1-46）：顶层 raw 对象（`id`/`name`/`canonical_app_id`/`status`/`installation_policy`/`release`），
/// 不再回 `canonical_app_id:null` 的占位；`write_like_me` 仍委托 `handlers_plugins::plugin_detail`。
pub fn ps_plugin_detail(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let plugin_id = last_segment(ctx.path);
    if plugin_id == crate::handlers_plugins::PLUGIN_ID {
        return crate::handlers_plugins::plugin_detail(ctx);
    }
    let (slug, display_name, app_id) = BUILTIN_PLUGINS
        .iter()
        .find(|(id, ..)| *id == plugin_id)
        .map(|(_, slug, name, app)| (*slug, *name, *app))
        .unwrap_or(("local_plugin", "Local Plugin", "connector_local_plugin"));
    HandlerResponse::json(&builtin_plugin_raw(&plugin_id, slug, display_name, app_id))
}

fn builtin_plugin_raw(plugin_id: &str, slug: &str, display_name: &str, app_id: &str) -> Value {
    json!({
        "id": plugin_id,
        "name": slug,
        "canonical_app_id": app_id,
        "status": "ENABLED",
        "disabled_reason": null,
        "installation_policy": "INSTALLED_BY_DEFAULT",
        "disabled_skill_names": [],
        "release": {
            "display_name": display_name,
            "description": "",
            "version": "1.0.0",
            "keywords": [],
            "app_ids": [app_id],
            "app_templates": [],
            "skills": [],
            "mcp_servers": [],
            "requires_local_executor": false,
            "interface": {
                "display_name": display_name,
                "short_description": "",
                "long_description": "",
                "developer_name": "OpenAI",
                "category": null,
                "capabilities": [],
                "logo_url": null,
                "logo_url_dark": null,
                "composer_icon_url": null,
                "composer_icon_dark_url": null,
                "privacy_policy_url": null,
                "terms_of_service_url": null,
                "website_url": null,
                "screenshot_urls": [],
            },
        },
    })
}

/// - `GET /ps/plugins/{plugin_id}/templates/{template_id}` → 模板对象（54499@9794/11698：`can_create`/
///   `connector_type:"SERVICE"`/`link_params_schema.properties`/`oauth_client_info.default_scopes`）
/// - `POST /ps/plugins/{plugin_id}/templates/{template_id}/instantiate` → `{connector:{...}}`（54499@14800 读 `.connector`）
/// - `GET /ps/plugins/admin/{plugin_id}` → `{id, scope:"GLOBAL", workspace_id:null}`（472652@7486 要求
///   `scope==="WORKSPACE"` 且 `workspace_id===account_id` 才算管理员；本地账户 structure=personal，回非管理员）
/// - `GET /ps/plugin-shares/{share_key}` → `{plugin_id:"", share_key}`（618229@723：`plugin_id` 无效则回 missing 态）
/// - `GET/POST /ps/connectors/by-template` → `{connectors:[]}`（509236@4560801 解构 `{connectors}` 后展开）
pub fn ps_plugin_admin(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let body = parse_object_body(ctx.body);
    if path == "/backend-api/ps/connectors/by-template" {
        return HandlerResponse::json(&json!({"connectors": []}));
    }
    if path.starts_with("/backend-api/ps/plugin-shares/") {
        return HandlerResponse::json(&json!({
            "plugin_id": "",
            "share_key": last_segment(path),
        }));
    }
    if path.starts_with("/backend-api/ps/plugins/admin/") {
        let plugin_id = last_segment(path);
        return HandlerResponse::json(&json!({
            "id": plugin_id,
            "plugin_id": plugin_id,
            "scope": "GLOBAL",
            "workspace_id": null,
            "account_id": header_str(ctx, "chatgpt-account-id"),
        }));
    }
    if path.ends_with("/instantiate") {
        return HandlerResponse::json(&json!({
            "connector": instantiated_connector(&body, &segment_from_end(path, 4)),
        }));
    }
    // /ps/plugins/{plugin_id}/templates/{template_id}
    HandlerResponse::json(&json!({
        "template_id": last_segment(path),
        "plugin_id": segment_from_end(path, 3),
        "connector_type": "SERVICE",
        "can_create": true,
        "description": "",
        "logo_url": null,
        "logo_url_dark": null,
        "oauth_client_info": {"default_scopes": []},
        "link_params_schema": {"properties": {}, "required": []},
    }))
}

fn instantiated_connector(body: &Map<String, Value>, plugin_id: &str) -> Value {
    let name = {
        let requested = body_str(body, "name");
        if requested.is_empty() {
            plugin_id.to_string()
        } else {
            requested
        }
    };
    json!({
        "id": "connector_local_1",
        "name": name,
        "description": body_str(body, "description"),
        "connector_type": "SERVICE",
        "service": "",
        "status": "ACTIVE",
        "base_url": null,
        "logo_url": body.get("logo_url").cloned().unwrap_or(Value::Null),
        "logo_url_dark": body.get("logo_url_dark").cloned().unwrap_or(Value::Null),
        "owners": [],
        "actions": [],
        "supported_auth": [],
        "mcp_events": [],
        "is_enabled": true,
        "visibility": "LISTED",
    })
}

// ---- D 资料与周边设置（P1-19/36/37/38/39/40/41/44/10、P2-17）----

/// - `GET /wham/github/installations/v2` → `{app_installation_url:null}`（509236@4536148）
/// - `GET /wham/github/list-repositories` → `{repositories:[], total_count:0}`（509236@13239980/14077444）
/// - `POST /wham/gitlab/operations/read-discussions` → `{activityItems:[], currentUser:null}`（217110@49843）
/// - `POST /wham/gitlab/operations/read-media` → `{contentsBase64:"", mimeType:"application/octet-stream"}`（314117@98592）
/// - `POST /wham/gitlab/operations/*`（post-comment/reply-comment 等）→ `{}`（756371@22914 不读响应体）
pub fn wham_code_hosting(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    match path_only(ctx.path) {
        "/backend-api/wham/github/installations/v2" => {
            HandlerResponse::json(&json!({"app_installation_url": null}))
        }
        "/backend-api/wham/github/list-repositories" => HandlerResponse::json(&json!({
            "repositories": [],
            "total_count": 0,
        })),
        "/backend-api/wham/gitlab/operations/read-discussions" => HandlerResponse::json(&json!({
            "activityItems": [],
            "currentUser": null,
        })),
        "/backend-api/wham/gitlab/operations/read-media" => HandlerResponse::json(&json!({
            "contentsBase64": "",
            "mimeType": "application/octet-stream",
        })),
        _ => HandlerResponse::json(&json!({})),
    }
}

/// - `GET /startups/benefits/eligibility` → `{eligible:false, api_org_id:null, workspace_id:null}`
///   （302358@20694 读 `.eligible`，非 true 即不显示福利页）
/// - `GET /startups/benefits/partners` → `{partners:[]}`（302358@21540，仅 eligible 时调用）
/// - `GET /startups/benefits/accounts/{account_id}/api-organizations` → `{organizations:[]}`（253131@49870 读 `.organizations`）
/// - `GET /startups/benefits/*` 其余子路径 → `{}`
/// - `GET /product-account-links/accounts/{account_id}/ads-benefits/{program_id}` → `{}`（123291@56222 读 `.eligible`，缺省即 false）
/// - `POST /product-account-links/.../shipyard_api_credits/claim` → `{outcome:"no_credit", amount_usd:0}`（215099@35391）
/// - `POST /product-account-links/.../shipyard_workspace_credits/claim` → `{outcome:"no_credit", amount_credits:0}`（215099@65452）
/// - `/product-account-links/*` 其余子路径 → `{}`
pub fn startups_benefits(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path == "/backend-api/startups/benefits/eligibility" {
        return HandlerResponse::json(&json!({
            "eligible": false,
            "api_org_id": null,
            "workspace_id": null,
        }));
    }
    if path == "/backend-api/startups/benefits/partners" {
        return HandlerResponse::json(&json!({"partners": []}));
    }
    if path.ends_with("/api-organizations") {
        return HandlerResponse::json(&json!({"organizations": []}));
    }
    if path.ends_with("/shipyard_api_credits/claim") {
        return HandlerResponse::json(&json!({"outcome": "no_credit", "amount_usd": 0}));
    }
    if path.ends_with("/shipyard_workspace_credits/claim") {
        return HandlerResponse::json(&json!({"outcome": "no_credit", "amount_credits": 0}));
    }
    HandlerResponse::json(&json!({}))
}

/// - `GET /user_segments/business_upsell` → `{}`（184144@77624：`o?.status!=="not_enrolled"` 即走 policy 分支）
/// - `GET /user_segments/codex_surface_usage` → `{segments:{}}`（828877@34028 catch 也回 `{}`）
/// - `GET /bazaar/history` → `{history:[], cursor:null}`（485885@18392 读 `cursor`）
/// - `GET /bazaar/preferences` → `{preferences:[], cursor:null}`（485885@18856）
/// - `DELETE /bazaar/profile` → `{}`（485885@19179 不读响应体）
/// - `POST /settings/user/bazaar/consent/seen` → `{}`（53832@7539 不读响应体）
/// - `GET/POST /profiles/me/page/pins`、`DELETE /profiles/me/page/pins/{pin_id}` →
///   `{pins:{items:[]}, page_version:1}`（884288@1642/20500/21300、908472@10200 读 `pins.items`/`page_version`）
/// - `GET /profiles/me/page/pin_options`、`GET /profiles/v2/me/page/pin_options` →
///   `{items:[], next_cursor:null}`（950289@73793、908472@8863）
/// - `GET /profiles/v2/me/page/pins` → `{items:[], page_version:1, max_pins:8}`（908472@8257/9877 读 `items`）
/// - `PUT /profiles/v2/me/page/pins` → `{pins:{items:[]}, pinned_ids:[], page_version:1, max_pins:8}`
///   （908472@15403 读 `pins`，@9877 读 `pinned_ids`/`max_pins`）
/// - `GET/PUT /profiles/me/sticker-layout` → `{placements:[], layout_version:1}`（950289@143521、509236@14053944）
/// - `GET /profiles/me/stats/streak` → `{current_streak_days:0}`（116919@1525795）
pub fn profiles_bazaar(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path == "/backend-api/user_segments/codex_surface_usage" {
        return HandlerResponse::json(&json!({"segments": {}}));
    }
    if path == "/backend-api/bazaar/history" {
        return HandlerResponse::json(&json!({"history": [], "cursor": null}));
    }
    if path == "/backend-api/bazaar/preferences" {
        return HandlerResponse::json(&json!({"preferences": [], "cursor": null}));
    }
    if path == "/backend-api/profiles/me/sticker-layout" {
        return HandlerResponse::json(&json!({"placements": [], "layout_version": 1}));
    }
    if path == "/backend-api/profiles/me/stats/streak" {
        return HandlerResponse::json(&json!({"current_streak_days": 0}));
    }
    if path == "/backend-api/profiles/v2/me/page/pins" {
        if method_is(ctx.method, "PUT") {
            return HandlerResponse::json(&json!({
                "pins": {"items": []},
                "pinned_ids": [],
                "page_version": 1,
                "max_pins": 8,
            }));
        }
        return HandlerResponse::json(&json!({
            "items": [],
            "page_version": 1,
            "max_pins": 8,
        }));
    }
    if path.ends_with("/pin_options") {
        return HandlerResponse::json(&json!({"items": [], "next_cursor": null}));
    }
    if path.starts_with("/backend-api/profiles/me/page/pins") {
        return HandlerResponse::json(&json!({
            "pins": {"items": []},
            "page_version": 1,
        }));
    }
    HandlerResponse::json(&json!({}))
}

/// - `DELETE/GET /flora/browser/passkeys/{credential_id}` → `{}`（152968@51417 不读响应体）
/// - `POST /flora/browser/form-fill` → `{status:"declined"}`（848185@14248 zod 读 `status`，非 submitted 即 decline）
/// - `GET /flora/browser/handoff` → `{novnc_url:null}`（386387@3100 读 `?.novnc_url`）
/// - `GET /flora/browser/qr-code` → `{payload, timestamp_ms:1, disappeared:true}`（981178@165700 zod 要求
///   `payload` 非空、`timestamp_ms` 正整数；disappeared=true 走"二维码已消失"态，不伪造可扫二维码）
/// - `GET /flora/browser/preview/availability` → `{availability:"closed"}`（724786@405397 读 `availability`）
/// - `GET /flora/browser/preview/startup` → `{tool_summary:null}`（509236@5185800 补 `anchor_message_id` 后过 zod）
/// - `GET /flora/subagent/thread/turns` → `{data:[]}`（562420@640 读 `data[0].items`；空则走显式 "not available yet"）
/// - `POST /flora/browser/password-managers/{provider}/access-requests[/status]` →
///   `{provider, operation_id, access_handle, state:"denied", expires_at}`（981178@96981/168911 zod 要求
///   `access_handle` 为字符串、`expires_at` 为数字；denied 为终态）
/// - `POST /password-managers/1password/enrollment` → `{authorization_url}`（981178@139778，URL 须命中白名单）
/// - `POST /flora/workspace/reset` → `{}`（952060@42061 不读响应体）
/// - `GET/POST /dictation/custom_dictionary[/words]`、`/dictation/words` →
///   `{words:[], entries:[], max_entry_utf16_units:50}`（509236@14043300/14043676 读 `max_entry_utf16_units`）
/// - `DELETE /dictation/custom_dictionary/words/{word_id}`、`POST /dictation/upload-asset` → `{}`
/// - `POST /memories/about_you/summary/regenerate|stream` → SSE 三事件 `started`/`section_types`/`done`
///   （487130@15451/34400 `streamPost` 读 `t.event`/`t.data`；done 需 `generatedAtIso` 非空）
pub fn flora_settings(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    if path == "/backend-api/flora/browser/form-fill" {
        return HandlerResponse::json(&json!({"status": "declined"}));
    }
    if path == "/backend-api/flora/browser/handoff" {
        return HandlerResponse::json(&json!({"novnc_url": null}));
    }
    if path == "/backend-api/flora/browser/qr-code" {
        return HandlerResponse::json(&json!({
            "payload": "local-fake-qr",
            "timestamp_ms": 1,
            "disappeared": true,
        }));
    }
    if path == "/backend-api/flora/browser/preview/availability" {
        return HandlerResponse::json(&json!({"availability": "closed"}));
    }
    if path == "/backend-api/flora/browser/preview/startup" {
        return HandlerResponse::json(&json!({"tool_summary": null}));
    }
    if path == "/backend-api/flora/subagent/thread/turns" {
        return HandlerResponse::json(&json!({"data": []}));
    }
    if path.contains("/flora/browser/password-managers/") && path.ends_with("/access-requests") {
        return HandlerResponse::json(&access_request(&segment_from_end(path, 2)));
    }
    if path.ends_with("/access-requests/status") {
        return HandlerResponse::json(&access_request(&segment_from_end(path, 3)));
    }
    if path == "/backend-api/password-managers/1password/enrollment" {
        return HandlerResponse::json(&json!({"authorization_url": ONEPASSWORD_AUTHORIZE_URL}));
    }
    if path == "/backend-api/dictation/custom_dictionary"
        || path == "/backend-api/dictation/custom_dictionary/words"
        || path == "/backend-api/dictation/words"
    {
        if is_write_method(ctx.method) {
            return HandlerResponse::json(&json!({}));
        }
        return HandlerResponse::json(&json!({
            "words": [],
            "entries": [],
            "max_entry_utf16_units": 50,
        }));
    }
    if path.ends_with("/memories/about_you/summary/regenerate")
        || path.ends_with("/memories/about_you/summary/stream")
    {
        return sse_response(about_you_summary_stream());
    }
    HandlerResponse::json(&json!({}))
}

fn access_request(provider: &str) -> Value {
    json!({
        "provider": provider,
        "operation_id": "op_local_1",
        "access_handle": "handle_local_1",
        "state": "denied",
        "expires_at": ACCESS_REQUEST_EXPIRES_AT,
    })
}

fn about_you_summary_stream() -> String {
    let generated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    format!(
        "event: started\ndata: {{\"sections\":[]}}\n\n\
         event: section_types\ndata: {{\"sections\":[]}}\n\n\
         event: done\ndata: {{\"generatedAtIso\":\"{generated_at}\",\"sections\":[],\"sectionChanges\":[],\
         \"sourceChecksum\":null,\"emptyStateMessage\":\"\"}}\n\n"
    )
}
