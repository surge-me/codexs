//! 设置面 P0 第二批镜像（对应 TASK-202）：插件写路由空操作、MFA、邮箱、订阅续费、支付、
//! user-rules 与 `/settings/user` 默认键补齐。
//!
//! 无显式旧分支的端点在旧后端走 `/backend-api/` 兜底 200 `{}`；本模块按 webview 消费点返回最小成功体，
//! user-rules 落盘 `data/fake_user_rules.json`。

use std::path::Path;

use codexs_core::config::CodexsConfig;
use serde_json::{Map, Value, json};

use crate::handlers::{
    is_write_method, method_is, parse_json_body_checked, percent_decode, query_param,
};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// user-rules 状态文件名（位于 `data.dir` 下）。
pub const USER_RULES_FILE: &str = "fake_user_rules.json";

fn parse_object_body(body: &[u8]) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

/// 解码请求体：UTF-8 优先；失败时回退 GBK（Windows 下经系统代码页 936 转换）。
pub(crate) fn decode_request_text(body: &[u8]) -> Result<String, HandlerError> {
    match std::str::from_utf8(body) {
        Ok(text) => Ok(text.to_string()),
        Err(_) => decode_gbk(body).ok_or_else(|| HandlerError {
            status: 400,
            detail: "请求体不是 UTF-8 或 GBK 可解码文本".to_string(),
        }),
    }
}

#[cfg(windows)]
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(windows)]
fn valid_gbk_shape(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            i += 1;
            continue;
        }
        if !(0x81..=0xFE).contains(&b) || i + 1 >= bytes.len() {
            return false;
        }
        let trail = bytes[i + 1];
        if !(0x40..=0xFE).contains(&trail) || trail == 0x7F {
            return false;
        }
        i += 2;
    }
    true
}

/// Windows 下用 PowerShell/.NET 的代码页 936 严格解码，避免 `unsafe` FFI（结构门禁 R4）。
#[cfg(windows)]
fn decode_gbk(bytes: &[u8]) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    if !valid_gbk_shape(bytes) {
        return None;
    }
    const SCRIPT: &str = "$ErrorActionPreference='Stop';$enc=[System.Text.Encoding]::GetEncoding(936,[System.Text.EncoderFallback]::ExceptionFallback,[System.Text.DecoderFallback]::ExceptionFallback);[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$b=[Console]::In.ReadToEnd().Trim();[Console]::Out.Write($enc.GetString([Convert]::FromBase64String($b)))";
    let encoded = base64_encode(bytes);
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    {
        let mut stdin = child.stdin.take()?;
        stdin.write_all(encoded.as_bytes()).ok()?;
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

#[cfg(not(windows))]
fn decode_gbk(_bytes: &[u8]) -> Option<String> {
    None
}

pub(crate) fn parse_json_body_impl(body: &[u8]) -> Option<Value> {
    if body.is_empty() {
        return Some(Value::Object(Map::new()));
    }
    let text = decode_request_text(body).ok()?;
    if text.trim().is_empty() {
        return Some(Value::Object(Map::new()));
    }
    serde_json::from_str(&text).ok()
}

pub(crate) fn parse_json_body_checked_impl(body: &[u8]) -> Result<Value, HandlerError> {
    if body.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let text = decode_request_text(body)?;
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    Ok(serde_json::from_str(&text).unwrap_or_else(|_| Value::Object(Map::new())))
}

fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn second_last_segment(path: &str) -> String {
    percent_decode(path_only(path).rsplit('/').nth(1).unwrap_or(""))
}

/// P0-9 插件写路由空操作：`disable`/`ensure`/`archive` 一律回 `{}`，不改变 PID 状态机。
pub fn ps_plugins_write_noop() -> HandlerResponse {
    HandlerResponse::json(&json!({}))
}

/// P0-10 `POST /backend-api/accounts/mfa/enroll`：满足消费点 zod 校验的最小形状。
pub fn accounts_mfa_enroll() -> HandlerResponse {
    HandlerResponse::json(&json!({
        "session_id": "mfa_session_local",
        "factor": {"id": "mfa_factor_local"},
    }))
}

/// P0-11 邮箱 `begin`/`verify`：消费点不读响应体，返回最小成功体。
pub fn accounts_email_action() -> HandlerResponse {
    HandlerResponse::json(&json!({"success": true}))
}

/// P0-12 订阅续费：`GET .../renew/preview` 返回消费点读取的键；`POST .../renew` 同形成功体。
pub fn subscriptions_renew_action(_ctx: &HandlerCtx<'_>) -> HandlerResponse {
    HandlerResponse::json(&json!({
        "currency": "USD",
        "renewal_date": null,
        "schedule_replacement_type": null,
        "default_payment_method": null,
    }))
}

/// P0-13 `GET /backend-api/payments/stripe_client_bootstrap`。
pub fn payments_stripe_client_bootstrap() -> HandlerResponse {
    HandlerResponse::json(&json!({
        "publishable_key": "pk_test_local",
        "currency": "USD",
        "additional_setup_payment_method_types": [],
    }))
}

/// P0-13 支付方式写操作：`default`/`backup` 回 `{"success":true}`；`finalize` 回路径 id 与 mandate 状态。
pub fn payments_payment_method_action(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    if path_only(ctx.path).ends_with("/finalize") {
        let payment_method_id = second_last_segment(ctx.path);
        return HandlerResponse::json(&json!({
            "success": true,
            "status": "complete",
            "canonical_payment_method_id": payment_method_id,
            "mandate_status": "active",
        }));
    }
    HandlerResponse::json(&json!({"success": true}))
}

fn load_rules(path: &Path) -> (Map<String, Value>, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let Some(doc) = stored else {
        return (Map::new(), issue);
    };
    let mut issue = issue;
    let dot_id = doc
        .get("dotId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    if doc.contains_key("rules") {
        state_store::flag_unknown_keys(
            &mut issue,
            &doc,
            &["rules", "dotId", "instructions", "revision"],
            "顶层",
        );
        state_store::flag_wrong_type(
            &mut issue,
            &doc,
            "rules",
            |value: &Value| value.is_object(),
            "对象",
        );
    } else if dot_id.is_none() && !doc.is_empty() {
        state_store::flag_lossy(&mut issue, "缺少 rules/dotId，内容将被丢弃");
    }
    if let Some(Value::Object(rules)) = doc.get("rules") {
        return (rules.clone(), issue);
    }
    if let Some(dot_id) = dot_id {
        let mut rules = Map::new();
        rules.insert(dot_id.to_string(), Value::Object(doc));
        return (rules, issue);
    }
    (Map::new(), issue)
}

fn save_rules(
    cfg: &CodexsConfig,
    path: &Path,
    rules: &Map<String, Value>,
    latest: &Value,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    let doc = json!({
        "rules": Value::Object(rules.clone()),
        "dotId": latest.get("dotId").cloned().unwrap_or(Value::Null),
        "instructions": latest.get("instructions").cloned().unwrap_or(Value::Null),
        "revision": latest.get("revision").cloned().unwrap_or(Value::Null),
    });
    state_store::write_json(cfg, path, &doc, issue).map(|_| ())
}

fn workspace_presence_only(query: &str) -> bool {
    query_param(query, "workspacePresenceOnly").is_some() || query.contains("workspacePresenceOnly")
}

/// P1-31 `GET/PUT /backend-api/wham/user-rules`：按 `dotId` 读写自定义指令，落盘 `fake_user_rules.json`。
pub fn wham_user_rules(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let path = ctx.config.data.dir.join(USER_RULES_FILE);
    if method_is(ctx.method, "GET") || method_is(ctx.method, "HEAD") {
        if workspace_presence_only(ctx.query) {
            return Ok(HandlerResponse::json(&json!({
                "hasWorkspaceInstructions": false,
            })));
        }
        let dot_id = query_param(ctx.query, "dotId").unwrap_or_default();
        let (rules, _issue) = load_rules(&path);
        let entry = rules.get(&dot_id).and_then(Value::as_object);
        let instructions = entry
            .and_then(|map| map.get("instructions"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let revision = entry
            .and_then(|map| map.get("revision"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        return Ok(HandlerResponse::json(&json!({
            "dotId": dot_id,
            "instructions": instructions,
            "revision": revision,
        })));
    }
    if !is_write_method(ctx.method) {
        return Ok(HandlerResponse::json(&json!({})));
    }
    let body = parse_object_body(ctx.body)?;
    let dot_id = body
        .get("dotId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| query_param(ctx.query, "dotId"))
        .unwrap_or_default();
    let instructions = body
        .get("instructions")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let expected = body
        .get("expectedRevision")
        .and_then(Value::as_i64)
        .or_else(|| body.get("revision").and_then(Value::as_i64));
    let (mut rules, issue) = load_rules(&path);
    let stored = rules
        .get(&dot_id)
        .and_then(Value::as_object)
        .and_then(|map| map.get("revision"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let base = match expected {
        Some(value) => stored.max(value),
        None => stored,
    };
    let revision = base.saturating_add(1);
    let entry = json!({
        "dotId": dot_id.clone(),
        "instructions": instructions,
        "revision": revision,
    });
    rules.insert(dot_id, entry.clone());
    save_rules(ctx.config, &path, &rules, &entry, issue.as_ref())?;
    Ok(HandlerResponse::json(&entry))
}

/// P1-48 `/settings/user` 缺省键：按 Y3eI 映射补齐；taskSuggestions/connectorSearch 缺省 true，其余 false。
/// `voice_name` 在 webview zod schema 中是 `z.string().optional()`（不接受 null），未设置时不写该键。
pub fn apply_settings_defaults(settings: &mut Map<String, Value>) {
    let defaults = [
        ("task_suggestions_enabled", Value::Bool(true)),
        ("connector_search_enabled", Value::Bool(true)),
        ("file_library_auto_reference", Value::Bool(false)),
        ("m3m", Value::Bool(false)),
        ("m3m_opted_out", Value::Bool(false)),
        ("memory_in_search", Value::Bool(false)),
        ("moonshine", Value::Bool(false)),
        ("sunshine", Value::Bool(false)),
        ("hive_referenced_in_internal_knowledge", Value::Bool(false)),
        ("image_gen_enabled", Value::Bool(false)),
        (
            "business_profile_marketing_email_opt_in",
            Value::Bool(false),
        ),
        ("response_presentation", json!({"mode": "rich"})),
        // TASK-238：webview 设置 schema 中的布尔/字符串键，缺省值避免 undefined 被 zod 拒绝。
        ("3VyEPC5dTP_model_instructions_enabled", Value::Bool(false)),
        ("record_feature_enabled", Value::Bool(false)),
        ("voice_main_language", Value::String("auto".to_string())),
    ];
    for (key, value) in defaults {
        settings.entry(key.to_string()).or_insert(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers;
    use crate::handlers_extra4_tests::{call, call_bytes, manifest, matched_id, setup};
    use http::HeaderMap;

    #[tokio::test]
    async fn multi_segment_routes_return_legacy_shapes_and_keep_order() {
        let m = manifest();
        for (method, path, id) in [
            (
                "GET",
                "/backend-api/trusted_contact/tc_1",
                "trusted_contact_item",
            ),
            (
                "PUT",
                "/backend-api/trusted_contact/tc_1",
                "trusted_contact_item",
            ),
            (
                "DELETE",
                "/backend-api/trusted_contact/tc_1",
                "trusted_contact_item",
            ),
            (
                "GET",
                "/backend-api/trusted_contact/enabled",
                "trusted_contact_enabled",
            ),
            (
                "PATCH",
                "/backend-api/memories/mem_test/status",
                "memories_item_status",
            ),
            (
                "GET",
                "/backend-api/memories/mem_test/status",
                "memories_item_status",
            ),
            (
                "GET",
                "/backend-api/memories/about_you/summary",
                "memories_about_you_summary",
            ),
            ("GET", "/backend-api/memories/mem_1", "memories_item"),
            (
                "GET",
                "/backend-api/aip/connectors/links/list_accessible",
                "aip_connectors_links_list_accessible",
            ),
            (
                "GET",
                "/backend-api/aip/connectors/links/abc",
                "aip_connectors_links_item",
            ),
            (
                "PATCH",
                "/backend-api/aip/connectors/links/abc",
                "aip_connectors_links_item",
            ),
            (
                "GET",
                "/backend-api/aip/connectors/c1/link",
                "aip_connector_link",
            ),
            (
                "GET",
                "/backend-api/aip/connectors/c1",
                "aip_connectors_detail",
            ),
        ] {
            assert_eq!(matched_id(&m, method, path), id, "{method} {path}");
        }
        let (_dir, cfg, runtime) = setup("multi-seg");
        let deleted = call(
            "trusted_contact",
            &runtime,
            &cfg,
            "DELETE",
            "/backend-api/trusted_contact/tc_1",
            "",
        )
        .await;
        assert_eq!(deleted, serde_json::json!({"success": true}));
        let put = call(
            "trusted_contact",
            &runtime,
            &cfg,
            "PUT",
            "/backend-api/trusted_contact/tc_1",
            r#"{"name":"N","email":"e@example.test"}"#,
        )
        .await;
        assert_eq!(put["trusted_contact_id"], "tc_1");
        assert_eq!(put["name"], "N");
        let got = call(
            "trusted_contact",
            &runtime,
            &cfg,
            "GET",
            "/backend-api/trusted_contact/tc_1",
            "",
        )
        .await;
        assert_eq!(got, serde_json::json!({"contacts": []}));
        let status = call(
            "memories_item",
            &runtime,
            &cfg,
            "PATCH",
            "/backend-api/memories/mem_test/status",
            "",
        )
        .await;
        assert_eq!(status, serde_json::json!({"success": true}));
        let status_get = call(
            "memories_item",
            &runtime,
            &cfg,
            "GET",
            "/backend-api/memories/mem_test/status",
            "",
        )
        .await;
        // 旧 local_backend.py L1618-1619 对 `/status` 不判方法，任意方法回 `{"success":true}`（TASK-212 低-4）。
        assert_eq!(status_get, serde_json::json!({"success": true}));
        let link = call(
            "aip_connector_link",
            &runtime,
            &cfg,
            "GET",
            "/backend-api/aip/connectors/links/abc",
            "",
        )
        .await;
        assert_eq!(link, serde_json::json!({"link": null}));
        let patched = call(
            "aip_connector_link",
            &runtime,
            &cfg,
            "PATCH",
            "/backend-api/aip/connectors/links/abc",
            "",
        )
        .await;
        assert_eq!(patched, serde_json::json!({"success": true}));
        let deleted_link = call(
            "aip_connector_link",
            &runtime,
            &cfg,
            "DELETE",
            "/backend-api/aip/connectors/links/abc",
            "",
        )
        .await;
        assert_eq!(deleted_link, serde_json::json!({"success": true}));
    }

    #[tokio::test]
    async fn gbk_request_body_fallback_and_invalid_encoding_returns_400() {
        let gbk = b"{\"name_user_message\":\"\xb8\xb4\xba\xcb\xb2\xe2\xca\xd4\"}";
        let parsed = handlers::parse_json_body(gbk).expect("GBK 应可解析");
        assert_eq!(parsed["name_user_message"], "复核测试");
        let (_dir, cfg, runtime) = setup("gbk");
        let doc = call_bytes(
            "user_system_messages",
            &runtime,
            &cfg,
            "PATCH",
            "/backend-api/user_system_messages",
            gbk,
        )
        .await;
        assert_eq!(doc["name_user_message"], "复核测试");
        let invalid = b"{\"name_user_message\":\"\x81\"}";
        let headers = HeaderMap::new();
        let ctx = HandlerCtx {
            runtime: &runtime,
            config: &cfg,
            method: "PATCH",
            path: "/backend-api/user_system_messages",
            query: "",
            headers: &headers,
            body: invalid,
        };
        let outcome = handlers::dispatch("user_system_messages", &ctx)
            .await
            .expect("handler 未注册");
        let err = outcome.expect_err("非法编码应返回错误");
        assert_eq!(err.status, 400);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_patches_do_not_lose_updates_or_return_500() {
        use std::sync::Arc;

        let (_dir, cfg, runtime) = setup("concurrent");
        let cfg = Arc::new(cfg);
        let runtime = Arc::new(runtime);
        let fields = [
            "name_user_message",
            "role_user_message",
            "other_user_message",
            "traits_model_message",
        ];
        for round in 0..6 {
            let barrier = Arc::new(tokio::sync::Barrier::new(fields.len()));
            let mut handles = Vec::new();
            for (index, field) in fields.iter().enumerate() {
                let barrier = barrier.clone();
                let runtime = runtime.clone();
                let cfg = cfg.clone();
                let field = field.to_string();
                let value = format!("r{round}-{index}");
                handles.push(tokio::spawn(async move {
                    barrier.wait().await;
                    let body = format!("{{\"{field}\":\"{value}\"}}");
                    let headers = HeaderMap::new();
                    let ctx = HandlerCtx {
                        runtime: runtime.as_ref(),
                        config: cfg.as_ref(),
                        method: "PATCH",
                        path: "/backend-api/user_system_messages",
                        query: "",
                        headers: &headers,
                        body: body.as_bytes(),
                    };
                    let outcome = handlers::dispatch("user_system_messages", &ctx)
                        .await
                        .expect("handler 未注册");
                    let response = outcome.expect("并发 PATCH 不应返回错误");
                    assert_eq!(response.status, 200);
                    (field, value)
                }));
            }
            let mut expected = Vec::new();
            for handle in handles {
                expected.push(handle.await.expect("任务不应 panic"));
            }
            let doc = call(
                "user_system_messages",
                &runtime,
                &cfg,
                "GET",
                "/backend-api/user_system_messages",
                "",
            )
            .await;
            for (field, value) in expected {
                assert_eq!(doc[field.as_str()], value, "轮 {round} 字段 {field} 丢更新");
            }
        }
    }
}
