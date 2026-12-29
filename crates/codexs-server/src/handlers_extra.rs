//! 其余动态 handler：方法分支类、路径参数类、MCP JSON-RPC、定价配置，
//! 以及依赖上游的 Magpie 代理 / 模型目录 / 转写。

use bytes::Bytes;
use http::HeaderMap;
use serde_json::{Map, Value, json};

use crate::handlers::{
    is_write_method, method_is, parse_json_body, parse_json_body_checked, percent_decode,
    query_param,
};
use crate::openai_url::openai_url;
use crate::service_openai::{images_proxy, prediction_proxy};
use crate::service_proxy::{
    UPSTREAM_TIMEOUT, cua_proxy, dictation_proxy, skydive_proxy, voice_proxy,
};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::upstream::http_request;

pub async fn dispatch_extra(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    let result = match name {
        "conversations_root" => conversations_root(ctx),
        "daily_workspace_usage" => Ok(daily_workspace_usage(ctx)),
        "notifications_settings" => crate::handlers_extra2::notifications_settings(ctx),
        "wham_browser_settings" => Ok(wham_browser_settings(ctx)),
        "wham_remote_control" => Ok(wham_remote_control(ctx)),
        "saved_credentials_item" => Ok(saved_credentials_item(ctx)),
        "password_manager_1password" => Ok(password_manager_1password(ctx)),
        "mcp_jsonrpc" => Ok(mcp_jsonrpc(ctx)),
        "pricing_config" => Ok(pricing_config(ctx)),
        "credential_reconcile" => Ok(credential_reconcile(ctx)),
        "code_review_repo" => Ok(code_review_repo(ctx)),
        "plugin_canonical_app" => Ok(plugin_canonical_app(ctx)),
        "plugin_detail" => Ok(plugin_detail(ctx)),
        "conversation_detail" => Ok(conversation_detail(ctx)),
        "magpie_proxy" => magpie_proxy(ctx).await,
        "codex_models" => codex_models(ctx).await,
        "skydive_proxy" => skydive_proxy(ctx).await,
        "voice_proxy" => voice_proxy(ctx).await,
        "cua_proxy" => cua_proxy(ctx).await,
        "prediction_proxy" => prediction_proxy(ctx).await,
        "dictation_proxy" => dictation_proxy(ctx).await,
        "images_proxy" => images_proxy(ctx).await,
        "wham_models" => wham_models(ctx).await,
        "models_catalog" => models_catalog(ctx).await,
        "transcribe" => transcribe(ctx).await,
        _ => return None,
    };
    Some(result)
}

// ---- 方法分支类（与旧 local_backend.py 逐分支一致）----

fn conversations_root(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if method_is(ctx.method, "PATCH") {
        let body = match parse_json_body_checked(ctx.body)? {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        if body.get("delete_confirmation").and_then(Value::as_str) == Some("prepare") {
            return Ok(HandlerResponse::json(&json!({
                "delete_confirmation": "fake-local-confirm"
            })));
        }
        return Ok(HandlerResponse::json(&json!({"success": true})));
    }
    Ok(HandlerResponse::json(
        &json!({"items": [], "total": 0, "limit": 100, "offset": 0}),
    ))
}

fn daily_workspace_usage(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let unit = query_param(ctx.query, "balance_unit").unwrap_or_else(|| "credit".to_string());
    HandlerResponse::json(&json!({"data": [], "unit": unit}))
}

fn wham_browser_settings(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let revision = if is_write_method(ctx.method) { 2 } else { 1 };
    HandlerResponse::json(&json!({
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
        "revision": revision,
    }))
}

fn wham_remote_control(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if ctx.path.ends_with("/refresh") {
        HandlerResponse::json(&json!({}))
    } else {
        HandlerResponse::json(&json!({"clients": []}))
    }
}

fn saved_credentials_item(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if method_is(ctx.method, "DELETE") {
        HandlerResponse::json(&json!({"status": "deleted"}))
    } else {
        HandlerResponse::json(&json!({}))
    }
}

fn password_manager_1password(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if method_is(ctx.method, "GET") || method_is(ctx.method, "HEAD") {
        HandlerResponse::json(&json!({"available": false, "state": "disconnected"}))
    } else {
        HandlerResponse::json(&json!({}))
    }
}

// ---- MCP JSON-RPC ----

/// 通知（无 `id`、非对象或非法 JSON）返回 `None`（调用方回 204）；请求返回 JSON-RPC 响应。
pub fn jsonrpc_reply(body: &[u8]) -> Option<Value> {
    let parsed = parse_json_body(body)?;
    let obj = parsed.as_object()?;
    if !obj.contains_key("id") {
        return None;
    }
    let method = obj.get("method").and_then(Value::as_str).unwrap_or("");
    let params = obj.get("params").and_then(Value::as_object);
    let result = match method {
        "initialize" => {
            let protocol_version = params
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("2025-06-18");
            json!({
                "protocolVersion": protocol_version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "local-fake-mcp", "version": "0.1.0"},
            })
        }
        "tools/list" => json!({"tools": []}),
        "tools/call" => json!({"content": []}),
        "resources/list" => json!({"resources": []}),
        "resources/read" => json!({"contents": []}),
        "prompts/list" => json!({"prompts": []}),
        _ => json!({}),
    };
    Some(json!({
        "jsonrpc": "2.0",
        "id": obj.get("id").cloned().unwrap_or(Value::Null),
        "result": result,
    }))
}

fn mcp_jsonrpc(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    match jsonrpc_reply(ctx.body) {
        Some(payload) => HandlerResponse::json(&payload),
        None => HandlerResponse::no_content(),
    }
}

// ---- 定价配置 ----

const PRICING_CURRENCY_CODES: &[&str] = &[
    "USD", "AUD", "CLP", "GBP", "EUR", "JPY", "INR", "IDR", "PKR", "THB", "MYR", "TWD", "VND",
    "PHP", "NGN", "ZAR", "KZT", "TZS", "EGP", "BRL", "SEK", "CZK", "PLN", "DKK", "NOK", "KRW",
    "COP", "MXN", "PEN", "HUF", "QAR", "RON", "CAD", "ILS", "AED", "SGD", "NZD", "CHF", "SAR",
    "DZD", "LBP", "MAD", "YER",
];

const PRICING_EU_COUNTRIES: &[&str] = &[
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GF", "GP", "GR", "HU", "IS",
    "IE", "IT", "LV", "LI", "LT", "LU", "MF", "MQ", "MT", "NL", "NO", "PL", "PT", "RE", "RO", "SK",
    "SI", "ES", "SE", "YT",
];

/// 旧 `pricing_country_config`：国家码或货币码 → 货币配置。
pub fn pricing_country_config(cc_raw: &str) -> Value {
    let trimmed = cc_raw.trim().to_ascii_uppercase();
    let cc = if trimmed.is_empty() {
        "US".to_string()
    } else {
        trimmed
    };
    let currency = if PRICING_CURRENCY_CODES.contains(&cc.as_str()) {
        cc.as_str()
    } else if PRICING_EU_COUNTRIES.contains(&cc.as_str()) || cc == "EU" {
        "EUR"
    } else if cc == "GB" {
        "GBP"
    } else if cc == "CH" {
        "CHF"
    } else {
        "USD"
    };
    let minor_unit_exponent = if ["CLP", "JPY", "VND", "KRW"].contains(&currency) {
        0
    } else {
        2
    };
    json!({
        "country_code": cc,
        "currency_config": {
            "symbol_code": currency,
            "minor_unit_exponent": minor_unit_exponent,
            "amount_per_credit": 0.01,
            "pricing_rollout_gate": null,
        },
    })
}

fn pricing_config(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let cc = ctx.path.rsplit('/').next().unwrap_or("");
    HandlerResponse::json(&pricing_country_config(cc))
}

// ---- 路径参数类 ----

fn credential_reconcile(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    // 旧实现未做 URL unquote：opid 直接取倒数第二段。
    // 132466@8351 schema：save_status ∈ {not_requested,saved,failed,unknown}，fill_status 同域并允许 unknown。
    let opid = ctx.path.rsplit('/').nth(1).unwrap_or("");
    HandlerResponse::json(&json!({
        "operation_id": opid,
        "fill_status": "unknown",
        "save_status": "not_requested",
    }))
}

fn last_segment_decoded(path: &str) -> String {
    percent_decode(path.rsplit('/').next().unwrap_or(""))
}

const CODE_REVIEW_REPO_PREFIX: &str = "/backend-api/wham/settings/code_review/";

/// 取 `/backend-api/wham/settings/code_review/` 之后的完整余段：percent-decode、去尾斜杠。
fn code_review_repo_id(path: &str) -> String {
    let path = path.split('?').next().unwrap_or(path);
    let rest = path.strip_prefix(CODE_REVIEW_REPO_PREFIX).unwrap_or("");
    percent_decode(rest).trim_end_matches('/').to_string()
}

fn code_review_repo(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let decoded = code_review_repo_id(ctx.path);
    let repo_id = if decoded.is_empty() {
        "github-local/repo".to_string()
    } else {
        decoded
    };
    HandlerResponse::json(&json!({
        "repository": {"id": repo_id, "repository_full_name": "local/repo", "archived": false},
        "global_review_preference": "review_if_enabled",
        "review_preference": "team",
        "funding_generation": 0,
        "edit_blocked_reason": null,
        "funding_authorization_required": false,
        "exhaustive_code_review": null,
        "code_review_trigger_policy": null,
        "security_review": {
            "preference": "repo_default",
            "trigger_policy": "repo_default",
            "severity_threshold": "high",
        },
    }))
}

fn plugin_canonical_app(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    crate::handlers_plugins::plugin_canonical_app(ctx)
}

fn plugin_detail(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    crate::handlers_plugins::plugin_detail(ctx)
}

fn conversation_detail(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let cid = last_segment_decoded(ctx.path);
    HandlerResponse::json(&json!({
        "mapping": {},
        "current_node": null,
        "title": "",
        "conversation_id": cid,
        "create_time": 0,
        "update_time": 0,
        "is_archived": true,
    }))
}

// ---- Magpie 上游 ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamConfig {
    pub base_url: String,
    pub token: String,
}

/// 从 `fake_services.json` 的 `magpie` 块取上游地址与 token；缺块或空地址是显式错误。
pub fn magpie_config(services: &Value) -> Result<UpstreamConfig, HandlerError> {
    let block = services
        .get("magpie")
        .and_then(Value::as_object)
        .ok_or_else(|| HandlerError::internal("services.magpie 未配置"))?;
    let base_url = block
        .get("base_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    if base_url.is_empty() {
        return Err(HandlerError::internal("services.magpie.base_url 为空"));
    }
    let token = block
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(UpstreamConfig { base_url, token })
}

fn auth_headers(token: &str, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = extra
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    if !token.is_empty() {
        headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    headers
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

async fn magpie_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let resp = magpie_upstream(ctx).await?;
    let content_type = header_value(&resp.headers, "content-type")
        .unwrap_or("application/json")
        .to_string();
    Ok(proxy_response(resp.status, resp.body, content_type))
}

/// `/backend-api/codex/models`：Magpie 网关把「ChatGPT 后端模型列表」与它自己的插件模型合并后返回；若原样反代，
/// Magpie 每小时又把插件模型合进这份列表（自合并循环，模型每小时多一份）。这里反代后按 `slug` 去重（保留第一条），
/// 并把返回条目标成 `visibility: "hide"`：Magpie 写目录时追加的插件条目才是选择器里显示的那份（TASK-253）。
async fn codex_models(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let resp = magpie_upstream(ctx).await?;
    let content_type = header_value(&resp.headers, "content-type")
        .unwrap_or("application/json")
        .to_string();
    let body = if resp.status == 200 {
        dedupe_backend_models(&resp.body).unwrap_or(resp.body)
    } else {
        resp.body
    };
    Ok(proxy_response(resp.status, body, content_type))
}

/// 反代到 Magpie 上游：路径与 query 原样拼接，带 `Authorization: Bearer <token>`，只透传 Content-Type 与 Accept。
async fn magpie_upstream(
    ctx: &HandlerCtx<'_>,
) -> Result<crate::upstream::UpstreamResponse, HandlerError> {
    let up = magpie_config(&ctx.runtime.services)?;
    let url = if ctx.query.is_empty() {
        format!("{}{}", up.base_url, ctx.path)
    } else {
        format!("{}{}?{}", up.base_url, ctx.path, ctx.query)
    };
    let mut extra = Vec::new();
    if let Some(ct) = header_str(ctx.headers, "content-type") {
        extra.push(("Content-Type", ct));
    }
    if let Some(accept) = header_str(ctx.headers, "accept") {
        extra.push(("Accept", accept));
    }
    let headers = auth_headers(&up.token, &extra);
    http_request(&url, ctx.method, &headers, ctx.body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("magpie proxy error: {e}")))
}

fn proxy_response(status: u16, body: Vec<u8>, content_type: String) -> HandlerResponse {
    HandlerResponse {
        status,
        body: Bytes::from(body),
        content_type: Some(content_type),
        cache_control: false,
        extra_headers: Vec::new(),
    }
}

/// 把 Magpie 网关返回的模型列表整理成「后端自有列表」：按 `slug` 去重（保留第一条），带 `slug` 的条目一律标成
/// `visibility: "hide"`（无 `slug` 的条目原样保留）。不是含 `models` 数组的 JSON 对象时返回 `None`（调用方原样透传）。
fn dedupe_backend_models(raw: &[u8]) -> Option<Vec<u8>> {
    let mut doc: Value = serde_json::from_slice(raw).ok()?;
    let models = doc.get_mut("models")?.as_array_mut()?;
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::with_capacity(models.len());
    for mut model in std::mem::take(models) {
        if let Some(slug) = model
            .get("slug")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if !seen.insert(slug.to_string()) {
                continue;
            }
            if let Some(obj) = model.as_object_mut() {
                obj.insert("visibility".to_string(), Value::String("hide".to_string()));
            }
        }
        kept.push(model);
    }
    *models = kept;
    serde_json::to_vec(&doc).ok()
}

// ---- Magpie 模型目录 ----

async fn fetch_magpie_models(ctx: &HandlerCtx<'_>) -> Result<Value, HandlerError> {
    let up = magpie_config(&ctx.runtime.services)?;
    let url = format!(
        "{}/backend-api/codex/models?client_version=0.180.0",
        up.base_url
    );
    let headers = auth_headers(&up.token, &[]);
    let resp = http_request(&url, "GET", &headers, &[], UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("magpie models error: {e}")))?;
    if resp.status != 200 {
        return Err(HandlerError::upstream(format!(
            "magpie models upstream status {}",
            resp.status
        )));
    }
    serde_json::from_slice(&resp.body)
        .map_err(|e| HandlerError::upstream(format!("magpie models JSON 解析失败：{e}")))
}

async fn wham_models(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let raw = fetch_magpie_models(ctx).await?;
    Ok(HandlerResponse::json(&wham_models_from_raw(&raw)))
}

async fn models_catalog(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let raw = fetch_magpie_models(ctx).await?;
    Ok(HandlerResponse::json(&models_catalog_from_raw(&raw)))
}

fn str_or<'a>(obj: &'a Map<String, Value>, keys: &[&str], fallback: &'a str) -> &'a str {
    for key in keys {
        if let Some(value) = obj.get(*key).and_then(Value::as_str)
            && !value.is_empty()
        {
            return value;
        }
    }
    fallback
}

fn reasoning_levels(obj: &Map<String, Value>) -> &[Value] {
    obj.get("supported_reasoning_levels")
        .and_then(Value::as_array)
        .or_else(|| {
            obj.get("supported_reasoning_efforts")
                .and_then(Value::as_array)
        })
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn level_effort(level: &Map<String, Value>) -> Option<&str> {
    ["effort", "reasoningEffort", "reasoning_effort"]
        .iter()
        .find_map(|key| level.get(*key).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

/// 旧 `wham_models_doc` 的映射部分（输入为 Magpie 原始 JSON）。
/// 同 `slug` 重复时：已保留的是隐藏条目（`hide`，后端副本）而新条目可见（Magpie 插件副本）时换成可见条目，
/// 否则保留第一条（TASK-253）。
pub fn wham_models_from_raw(raw: &Value) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let models = raw
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, model) in models.iter().enumerate() {
        let Some(obj) = model.as_object() else {
            continue;
        };
        let Some(slug) = obj
            .get("slug")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let mut levels = Vec::new();
        for level in reasoning_levels(obj) {
            let Some(level_obj) = level.as_object() else {
                continue;
            };
            if let Some(effort) = level_effort(level_obj) {
                let description = level_obj
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                levels.push(json!({"effort": effort, "description": description}));
            }
        }
        let display_name = str_or(obj, &["display_name", "displayName", "title"], slug);
        let description = obj.get("description").and_then(Value::as_str).unwrap_or("");
        let visibility = str_or(obj, &["visibility"], "list");
        let priority = obj
            .get("priority")
            .and_then(Value::as_i64)
            .map_or_else(|| json!(index + 1), |p| json!(p));
        let default_level = str_or(
            obj,
            &["default_reasoning_level", "defaultReasoningLevel"],
            "high",
        );
        let entry = json!({
            "slug": slug,
            "display_name": display_name,
            "description": description,
            "visibility": visibility,
            "priority": priority,
            "default_reasoning_level": default_level,
            "supported_reasoning_levels": levels,
        });
        if let Some(&at) = seen.get(slug) {
            let kept_hidden = out[at].get("visibility").and_then(Value::as_str) == Some("hide");
            if kept_hidden && visibility != "hide" {
                out[at] = entry;
            }
            continue;
        }
        seen.insert(slug.to_string(), out.len());
        out.push(entry);
    }
    json!({"models": out})
}

fn cloud_effort(effort: &str) -> Option<&'static str> {
    match effort {
        "low" => Some("min"),
        "medium" => Some("standard"),
        "high" => Some("extended"),
        "xhigh" => Some("xhigh"),
        "max" => Some("max"),
        "ultra" => Some("ultra"),
        "none" => Some("zero"),
        _ => None,
    }
}

fn cloud_effort_label(effort: &str) -> &'static str {
    match effort {
        "min" => "低",
        "standard" => "中",
        "extended" => "高",
        "xhigh" => "超高",
        "max" => "Max",
        "ultra" => "Ultra",
        "zero" => "无",
        _ => "",
    }
}

/// 旧 `models_catalog` 的映射部分（输入为 Magpie 原始 JSON）。
pub fn models_catalog_from_raw(raw: &Value) -> Value {
    let mut out_models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut slugs: Vec<String> = Vec::new();
    let models = raw
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, model) in models.iter().enumerate() {
        let Some(obj) = model.as_object() else {
            continue;
        };
        let Some(slug) = obj
            .get("slug")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(slug.to_string()) {
            continue;
        }
        slugs.push(slug.to_string());
        let mut levels = Vec::new();
        let mut have = std::collections::HashSet::new();
        for level in reasoning_levels(obj) {
            let Some(level_obj) = level.as_object() else {
                continue;
            };
            let effort = level_effort(level_obj).unwrap_or("");
            if let Some(cloud) = cloud_effort(effort)
                && have.insert(cloud)
            {
                let label = cloud_effort_label(cloud);
                levels.push(json!({
                    "thinking_effort": cloud,
                    "full_label": label,
                    "short_label": label,
                }));
            }
        }
        let default_src = str_or(
            obj,
            &["default_reasoning_level", "defaultReasoningLevel"],
            "high",
        );
        let default_effort = cloud_effort(default_src).unwrap_or("extended");
        let title = str_or(obj, &["display_name", "displayName", "title"], slug);
        let description = obj.get("description").and_then(Value::as_str).unwrap_or("");
        let max_tokens = obj
            .get("max_tokens")
            .and_then(Value::as_i64)
            .unwrap_or(128_000);
        out_models.push(json!({
            "slug": slug,
            "title": title,
            "description": description,
            "is_work_mode_model": true,
            "configurable_thinking_effort": true,
            "model_lane": "thinking",
            "default_thinking_effort": default_effort,
            "thinking_efforts": levels,
            "max_tokens": max_tokens,
            "priority": index + 1,
            "reasoning_type": "reasoning",
            "tags": [],
        }));
    }
    let default_model_slug = slugs.first().cloned().map_or(Value::Null, Value::String);
    json!({
        "models": out_models,
        "internal_groups": [{"group": "work", "model_ids": slugs}],
        "default_model_slug": default_model_slug,
        "categories": [],
        "picker_groups": [],
        "versions": [],
        "slider_settings": [],
    })
}

// ---- 转写 ----

async fn transcribe(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let block = ctx.runtime.service_block("transcribe");
    let base = block
        .and_then(|b| b.get("base_url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let key = block
        .and_then(|b| b.get("api_key"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if base.is_empty() || key.is_empty() || ctx.body.is_empty() {
        return Ok(HandlerResponse::json(&json!({"text": ""})));
    }
    let url = openai_url(&base, "/audio/transcriptions");
    let content_type =
        header_str(ctx.headers, "content-type").unwrap_or("application/octet-stream");
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {key}")),
        ("Content-Type".to_string(), content_type.to_string()),
    ];
    let resp = http_request(&url, "POST", &headers, ctx.body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("transcribe forward error: {e}")))?;
    if resp.status != 200 {
        return Err(HandlerError::upstream(format!(
            "transcribe upstream status {}",
            resp.status
        )));
    }
    let parsed: Value = serde_json::from_slice(&resp.body)
        .map_err(|e| HandlerError::upstream(format!("transcribe upstream JSON 解析失败：{e}")))?;
    let text = parsed
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| HandlerError::upstream("transcribe upstream 响应缺少 text 字段"))?;
    Ok(HandlerResponse::json(&json!({"text": text})))
}

#[cfg(test)]
use crate::service_proxy::{ServiceUpstream, service_config, service_headers};

#[cfg(test)]
#[path = "handlers_extra_tests.rs"]
mod tests;
