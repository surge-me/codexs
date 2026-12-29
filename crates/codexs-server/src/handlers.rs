//! 动态 handler 注册表与账户、身份、设置、用量类 handler。
//!
//! 响应形状逐条对照 `docs/specs/legacy-backend-inventory-details.md`（旧 `local_backend.py`）；
//! 依赖上游或插件的 handler 在 [`crate::handlers_extra`]。

use chrono::Utc;
use codexs_core::account::Account;
use codexs_core::jwt;
use codexs_core::plan::{PlanSpec, WindowSpec};
use codexs_core::user_settings::UserSettings;
use serde_json::{Map, Value, json};

use crate::handlers_extra3 as h3;
use crate::handlers_extra4 as h4;
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

/// 状态文件读-改-写全局互斥（TASK-203 低-1）：落盘写 handler 串行执行，避免丢更新。
static STATE_WRITE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
fn needs_state_lock(name: &str) -> bool {
    matches!(
        name,
        "settings_user"
            | "settings_account_user_setting"
            | "daybreak_safety_training"
            | "user_granular_consent"
            | "user_system_messages"
            | "wham_settings_user"
            | "notifications_settings"
            | "ps_plugins_enable"
            | "ps_plugins_install"
            | "ps_plugins_uninstall"
            | "wham_user_rules"
    )
}

/// 按 handler 名分发；未知名字返回 `None`（调用方映射为 500 `codexs.handler_error`）。
pub async fn dispatch(
    name: &str,
    ctx: &HandlerCtx<'_>,
) -> Option<Result<HandlerResponse, HandlerError>> {
    let _state_guard = if needs_state_lock(name) && is_write_method(ctx.method) {
        Some(STATE_WRITE_LOCK.lock().await)
    } else {
        None
    };
    let result = match name {
        "oauth_token" => oauth_token(ctx),
        "auth_accounts" => auth_accounts(ctx),
        "auth_session" => auth_session(ctx),
        "accounts_check_v4" => accounts_check_v4(ctx),
        "accounts_check_wham" => accounts_check_wham(ctx),
        "accounts_optimized_check" => accounts_optimized_check(ctx),
        "accounts_workspace_settings" => accounts_workspace_settings(ctx),
        "me" => me(ctx),
        "wham_profiles_me" => crate::handlers_profiles::wham_profiles_me(ctx),
        "profiles_me" => crate::handlers_profiles::profiles_me(ctx),
        "wham_profiles_username_check" => {
            crate::handlers_profiles::wham_profiles_username_check(ctx)
        }
        "wham_profiles_me_photo" => crate::handlers_profiles::wham_profiles_me_photo(ctx),
        "billing_info" => billing_info(ctx),
        "aura_identity" => aura_identity(ctx),
        "aura_site_status" => Ok(crate::handlers_extra2::aura_site_status()),
        "wham_usage" => wham_usage(ctx),
        "wham_settings_user" => crate::handlers_extra2::cloud_prefs(ctx),
        "settings_voices" => crate::handlers_extra2::settings_voices(ctx),
        "ps_plugins_installed" => Ok(crate::handlers_extra7::plugins_installed(ctx)),
        "ps_plugins_enable" => crate::handlers_plugins::plugin_enable(ctx),
        "ps_plugins_install" => crate::handlers_plugins::plugin_install(ctx),
        "ps_plugins_uninstall" => crate::handlers_plugins::plugin_uninstall(ctx),
        "memories_item" => Ok(h3::memories_item(ctx)),
        "trusted_contact" => h3::trusted_contact(ctx),
        "ps_v2_connector_auth_methods" => Ok(h3::ps_v2_connector_auth_methods()),
        "aip_connector_detail" => Ok(h3::aip_connector_detail(ctx)),
        "aip_connector_link" => Ok(h3::aip_connector_link(ctx)),
        "aip_connector_tos" => Ok(h3::aip_connector_tos()),
        "ps_plugins_write_noop" => Ok(h4::ps_plugins_write_noop()),
        "accounts_mfa_enroll" => Ok(h4::accounts_mfa_enroll()),
        "accounts_email_action" => Ok(h4::accounts_email_action()),
        "subscriptions_renew_action" => Ok(h4::subscriptions_renew_action(ctx)),
        "payments_stripe_client_bootstrap" => Ok(h4::payments_stripe_client_bootstrap()),
        "payments_payment_method_action" => Ok(h4::payments_payment_method_action(ctx)),
        "wham_user_rules" => h4::wham_user_rules(ctx),
        "settings_user" => settings_user(ctx),
        "settings_account_user_setting" => settings_account_user_setting(ctx),
        "user_system_messages" => crate::handlers_personalization::user_system_messages(ctx),
        "daybreak_safety_training" => daybreak_safety_training(ctx),
        "user_granular_consent" => user_granular_consent(ctx),
        "statsig_bootstrap" => statsig_bootstrap(ctx),
        "no_content" => Ok(HandlerResponse::no_content()),
        _ => return crate::handlers_extra7::dispatch_or_extra(name, ctx).await,
    };
    Some(result)
}

// ---- 通用小工具（handlers_extra 复用）----

pub fn method_is(method: &str, expected: &str) -> bool {
    method.eq_ignore_ascii_case(expected)
}

pub fn is_write_method(method: &str) -> bool {
    ["PATCH", "PUT", "POST"]
        .iter()
        .any(|m| method_is(method, m))
}

pub fn is_put_post_patch(method: &str) -> bool {
    ["POST", "PATCH", "PUT"]
        .iter()
        .any(|m| method_is(method, m))
}

/// 百分号解码（不处理 `+`；`+` 按 query 规则单独处理）。
pub fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push(hi * 16 + lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 取 query 里某键的第一个非空值（对齐旧 `parse_qs` 默认丢弃空值）。
pub fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let decoded_key = percent_decode(&k.replace('+', " "));
        if decoded_key != key {
            continue;
        }
        let decoded_value = percent_decode(&v.replace('+', " "));
        if decoded_value.is_empty() {
            continue;
        }
        return Some(decoded_value);
    }
    None
}

/// 旧 `parse_setting_value`：`None` → null，`true`/`false` → bool，`{`/`[` 开头按 JSON 解析，其余原串。
pub fn parse_setting_value(raw: Option<&str>) -> Value {
    match raw {
        None => Value::Null,
        Some("true") => Value::Bool(true),
        Some("false") => Value::Bool(false),
        Some(other) if other.starts_with('{') || other.starts_with('[') => {
            serde_json::from_str(other).unwrap_or_else(|_| Value::String(other.to_string()))
        }
        Some(other) => Value::String(other.to_string()),
    }
}

/// Python `bool(x)` 语义（非空字符串 `"false"` 也为 true）。
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// 解析 JSON 请求体：空体视为 `{}`，UTF-8 失败回退 GBK；非法 JSON 或解码失败返回 `None`。
pub fn parse_json_body(body: &[u8]) -> Option<Value> {
    crate::handlers_extra4::parse_json_body_impl(body)
}

/// 严格版解析：编码失败返回 400 `HandlerError`（router 记 `handler_error` 日志）；非法 JSON 仍按旧语义回空对象。
pub fn parse_json_body_checked(body: &[u8]) -> Result<Value, HandlerError> {
    crate::handlers_extra4::parse_json_body_checked_impl(body)
}

// ---- 身份与认证 ----

fn oauth_token(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let token = jwt::make_jwt_now(&ctx.runtime.account, Utc::now());
    Ok(HandlerResponse::json(&json!({
        "id_token": token,
        "access_token": token,
        "refresh_token": "fake-local-refresh-token-not-usable",
        "expires_in": 2592000,
        "token_type": "Bearer",
        "scope": "openid profile email offline_access",
    })))
}

fn auth_accounts(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "accounts": [{
            "id": acct.account_id,
            "structure": acct.structure,
            "plan_type": acct.plan_type,
        }],
    })))
}

fn auth_session(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "sessionToken": "local-session",
        "user": {"id": acct.user_id, "email": acct.email, "name": acct.name},
    })))
}

fn accounts_check_v4(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    let subscription = json!({
        "id": "sub-local-pro",
        "plan_type": acct.plan_type,
        "status": "active",
        "active_until": null,
        "will_renew": true,
        "is_team_subscription": false,
        "is_free_plan": false,
        "subscription_id": "sub-local-pro",
        "subscription_plan": format!("chatgpt{}", acct.plan_type),
        "has_active_subscription": true,
        "billing_currency": "USD",
        "expires_at": "2027-12-31T00:00:00Z",
        "cancels_at": null,
        "discount": null,
        "scheduled_plan_change": null,
        "trial": null,
        "is_processor_stripe": false,
    });
    let entry = json!({
        "account": {
            "account_id": acct.account_id,
            "account_user_id": acct.account_user_id,
            "account_user_role": "account-owner",
            "structure": acct.structure,
            "plan_type": acct.plan_type,
            "is_zdr": false,
            "is_openai_internal": false,
            "is_fedramp_compliant_workspace": false,
            "is_hipaa_compliant_workspace": false,
            "account_residency_region": null,
            "workspace_backend_origin": "NO_CONSTRAINT",
            "account_routing_override": "NO_CONSTRAINT",
            "enable_account_switching": false,
            "can_access_with_session": true,
            "is_deactivated": false,
            "sso_connection_name": null,
            "name": acct.name,
            "profile_picture_url": null,
        },
        "can_access_with_session": true,
        "sso_connection_name": null,
        "features": [],
        "subscription": subscription,
        "entitlement": subscription,
        "last_active_subscription": {
            "subscription_id": "sub-local-pro",
            "purchase_origin_platform": "chatgpt_web",
            "will_renew": true,
            "trial": null,
        },
    });
    let mut accounts = Map::new();
    accounts.insert(acct.account_id.clone(), entry);
    Ok(HandlerResponse::json(&json!({
        "accounts": accounts,
        "default_account_id": acct.account_id,
        "account_ordering": [acct.account_id],
        "user_created_at": "2026-01-01T00:00:00Z",
        "entitlements": null,
    })))
}

fn accounts_check_wham(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    // 不输出 account_residency_region：宿主 zod schema 不可空（旧 local_backend.py:240–241）。
    Ok(HandlerResponse::json(&json!({
        "accounts": [{
            "id": acct.account_id,
            "account_user_id": acct.account_user_id,
            "account_user_role": "account-owner",
            "structure": acct.structure,
            "plan_type": acct.plan_type,
            "is_zdr": false,
            "is_openai_internal": false,
            "can_access_with_session": true,
            "enable_account_switching": false,
            "is_deactivated": false,
            "is_fedramp_compliant_workspace": false,
            "workspace_backend_origin": "NO_CONSTRAINT",
            "account_routing_override": "NO_CONSTRAINT",
            "sso_connection_name": null,
            "name": acct.name,
            "profile_picture_url": null,
        }],
        "default_account_id": acct.account_id,
        "account_ordering": [acct.account_id],
    })))
}

fn accounts_optimized_check(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "account_user": {
            "is_trial": false,
            "seat_type": "default",
            "trial_state": null,
            "trial_expires_at": null,
            "pending_seat_upgrade_request": false,
        },
        "features": [],
        "account": {
            "id": acct.account_id,
            "plan_type": acct.plan_type,
            "structure": acct.structure,
        },
    })))
}

fn accounts_workspace_settings(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "workspace_id": acct.account_id,
        "permissions": [
            "chatgpt.workspace.feature.merged-composer.access",
            "chatgpt.workspace.feature.desktop-app-chat.access",
        ],
        "beta_settings": {
            "wham_access": true,
            "wham_local_access": true,
            "codex_cloud_ssh": true,
            "codex_cloud_http_previews": true,
        },
        "admin_work_mode_enabled": true,
        "admin_work_local_enabled": true,
        "desktop_app_beta_policy": "optional_default_on",
        "allow_third_party_gpts": "allow_all",
        "member_profiles_enabled": false,
        "member_profiles_sharing": null,
        "usage_limit_increase_request": null,
    })))
}

fn me(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "id": acct.user_id,
        "name": acct.name,
        "email": acct.email,
        "username": crate::handlers_profiles::account_username(acct),
    })))
}

fn billing_info(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "email": acct.email,
        "name": acct.name,
        "address": null,
        "tax_ids": [],
    })))
}

fn aura_identity(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    Ok(HandlerResponse::json(&json!({
        "object": "user",
        "id": acct.user_id,
        "email": acct.email,
        "name": acct.name,
        "siwc_partner_origins": [],
    })))
}

// ---- 用量 ----

fn window_json(window: &WindowSpec, now: i64) -> Value {
    let used = if window.used_percent.fract() == 0.0 {
        json!(window.used_percent as i64)
    } else {
        json!(window.used_percent)
    };
    json!({
        "used_percent": used,
        "limit_window_seconds": window.limit_window_seconds,
        "reset_after_seconds": window.reset_after_seconds,
        "reset_at": now + window.reset_after_seconds as i64,
    })
}

/// 按档位目录构造 `/backend-api/wham/usage` 文档（Pro 三档仅周窗口，其余 5h + 周）。
pub fn wham_usage_doc(acct: &codexs_core::account::Account, plan: &PlanSpec, now: i64) -> Value {
    let primary = window_json(&plan.primary, now);
    let secondary = plan.secondary.as_ref().map(|w| window_json(w, now));
    json!({
        "user_id": acct.user_id,
        "account_id": acct.account_id,
        "plan_type": acct.plan_type,
        "show_unified_usage_in_settings": false,
        "rate_limit": {
            "allowed": true,
            "limit_reached": false,
            "primary_window": primary,
            "secondary_window": secondary,
        },
        "credits": {"has_credits": true, "unlimited": false, "balance": 0},
        "rate_limit_reset_credits": {"available_count": 0, "applicable_available_count": 0},
        "additional_rate_limits": [],
        // 客户端 j4R8 消费点会 parse 该字段；null 是 schema 接受的空值。
        "ambient_usage": null,
    })
}

fn wham_usage(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let acct = &ctx.runtime.account;
    let plan = ctx
        .runtime
        .plans
        .lookup(&acct.plan_key())
        .map_err(|e| HandlerError::internal(format!("wham_usage 档位查询失败：{e}")))?;
    let mut doc = wham_usage_doc(acct, plan, Utc::now().timestamp());
    // Skydive 客户端请求 `?source=skydive` 时优先读 `skydive_rate_limit`，缺失时回退 `rate_limit`。
    if query_param(ctx.query, "source").as_deref() == Some("skydive") {
        let rate_limit = doc.get("rate_limit").cloned();
        if let (Some(rate_limit), Some(map)) = (rate_limit, doc.as_object_mut()) {
            map.insert("skydive_rate_limit".to_string(), rate_limit);
        }
    }
    Ok(HandlerResponse::json(&doc))
}

// ---- 用户设置 ----

fn default_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert("lockdown_mode_enabled".into(), Value::Bool(false));
    settings.insert("instant_answers_enabled".into(), Value::Bool(false));
    settings.insert("voice_enabled".into(), Value::Bool(false));
    settings.insert("response_presentation".into(), json!({"mode": "rich"}));
    settings.insert("enable_flora_network_access".into(), Value::Bool(false));
    settings.insert("training_allowed".into(), Value::Bool(false));
    // 客户端按 `amphora_locks?.[Z] !== false` 判定锁定；默认给 false 才能解锁开关。
    settings.insert(
        "amphora_locks".into(),
        json!({"3VyEPC5dTP_model_instructions_enabled": false}),
    );
    settings.insert(
        "model_picker_reasoning_effort_visibility".into(),
        json!({
            "enabled": ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"],
            "source": "user",
            "uses_defaults": true,
        }),
    );
    settings.insert(
        "model_picker_persists_ultra_effort".into(),
        Value::Bool(true),
    );
    crate::handlers_extra4::apply_settings_defaults(&mut settings);
    settings
}

/// 合并默认值与已存设置；`_` 前缀键不返回（如 `_granular_consent`）。
pub fn user_settings_doc(stored: &UserSettings) -> Value {
    let mut settings = default_settings();
    for (key, value) in stored.as_map() {
        if !key.starts_with('_') {
            // `voice_name` 是 zod `z.string().optional()`：存储里的 null/非字符串不回显。
            if key == "voice_name" && !value.is_string() {
                continue;
            }
            settings.insert(key.clone(), value.clone());
        }
    }
    crate::handlers_personalization::normalize_response_presentation(&mut settings);
    json!({"settings": Value::Object(settings), "flags": {}, "beta_settings": {}})
}

fn settings_user(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if is_write_method(ctx.method) {
        let patch = match parse_json_body_checked(ctx.body)? {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        crate::handlers_personalization::update(ctx, |updated| {
            for (key, value) in patch {
                // `_` 前缀键是内部约定（如 `_granular_consent`），不通过 settings_user 持久化/回显。
                if key.starts_with('_') {
                    continue;
                }
                updated.set(key, value);
            }
        })?;
        crate::enhance_hook::sync_after_change(ctx.config);
    }
    let settings = crate::handlers_personalization::load_fresh(ctx)?;
    Ok(HandlerResponse::json(&user_settings_doc(&settings)))
}

fn settings_account_user_setting(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let feature = query_param(ctx.query, "feature");
    let raw_value = query_param(ctx.query, "value");
    let value = parse_setting_value(raw_value.as_deref());
    if is_write_method(ctx.method)
        && let Some(feature_name) = &feature
    {
        let feature_name = feature_name.clone();
        let stored_value = value.clone();
        crate::handlers_personalization::update(ctx, |updated| {
            updated.set(feature_name, stored_value);
        })?;
        crate::enhance_hook::sync_after_change(ctx.config);
    }
    let settings = crate::handlers_personalization::load_fresh(ctx)?;
    let mut doc = user_settings_doc(&settings);
    if let Some(feature_name) = &feature
        && let Some(map) = doc.as_object_mut()
    {
        map.insert(feature_name.clone(), value);
    }
    Ok(HandlerResponse::json(&doc))
}

fn daybreak_safety_training(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if is_write_method(ctx.method) {
        let enabled = match parse_json_body_checked(ctx.body)? {
            Value::Object(body) => body.get("enabled").map(py_truthy).unwrap_or(false),
            _ => false,
        };
        crate::handlers_personalization::update(ctx, |updated| {
            updated.set("daybreak_safety_training", Value::Bool(enabled));
        })?;
    }
    let settings = crate::handlers_personalization::load_fresh(ctx)?;
    let enabled = settings
        .get("daybreak_safety_training")
        .map(py_truthy)
        .unwrap_or(false);
    Ok(HandlerResponse::json(&json!({"enabled": enabled})))
}

fn granular_consent_value(settings: &UserSettings) -> Value {
    match settings.get("_granular_consent") {
        Some(Value::Object(map)) if !map.is_empty() => Value::Object(map.clone()),
        _ => json!({"analytics": false, "marketing": false, "personalization": false}),
    }
}

fn user_granular_consent(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if is_put_post_patch(ctx.method) {
        let body = match parse_json_body_checked(ctx.body)? {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        if let Some(Value::Object(granular)) = body.get("granular_consent") {
            let granular = granular.clone();
            crate::handlers_personalization::update(ctx, |updated| {
                let mut consent = granular_consent_value(updated);
                if let Value::Object(merged) = &mut consent {
                    for (key, value) in &granular {
                        merged.insert(key.clone(), value.clone());
                    }
                }
                updated.set("_granular_consent", consent);
            })?;
        }
    }
    let settings = crate::handlers_personalization::load_fresh(ctx)?;
    let consent = granular_consent_value(&settings);
    Ok(HandlerResponse::json(&json!({
        "granular_consent": consent,
        "is_consent_required": false,
    })))
}

/// 读 Statsig 快照，注入当前账号 `user` 对象并返回紧凑 JSON 字符串。
pub fn statsig_bootstrap_payload(raw: &[u8], acct: &Account) -> Result<String, String> {
    let mut doc: Value =
        serde_json::from_slice(raw).map_err(|e| format!("statsig snapshot 解析失败：{e}"))?;
    let map = doc
        .as_object_mut()
        .ok_or_else(|| "statsig snapshot 顶层不是对象".to_string())?;
    map.insert(
        "user".to_string(),
        json!({
            "userID": acct.user_id,
            "customIDs": {"account_id": acct.account_id},
            "custom": {"account_id": acct.account_id},
            "email": acct.email,
        }),
    );
    serde_json::to_string(&doc).map_err(|e| format!("statsigPayload 序列化失败：{e}"))
}

fn statsig_bootstrap(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let payload = statsig_bootstrap_payload(&ctx.runtime.statsig_raw, &ctx.runtime.account)
        .map_err(HandlerError::internal)?;
    Ok(HandlerResponse::json(&json!({"statsigPayload": payload})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(plan: &str) -> Account {
        Account {
            account_id: "acc-0001".to_string(),
            user_id: "user-0001".to_string(),
            account_user_id: "acc-user-0001".to_string(),
            email: "dev@example.test".to_string(),
            plan_type: plan.to_string(),
            structure: "personal".to_string(),
            name: "Dev".to_string(),
        }
    }

    fn window(limit: u64) -> WindowSpec {
        WindowSpec {
            limit_window_seconds: limit,
            reset_after_seconds: limit,
            used_percent: 0.0,
        }
    }

    fn plan(id: &str, primary: u64, secondary: Option<u64>) -> PlanSpec {
        PlanSpec {
            id: id.to_string(),
            display_name: id.to_string(),
            family: id.to_string(),
            primary: window(primary),
            secondary: secondary.map(window),
        }
    }

    #[test]
    fn wham_usage_pro_has_weekly_only_window() {
        let acct = account("pro");
        let spec = plan("pro", 604_800, None);
        let doc = wham_usage_doc(&acct, &spec, 1_700_000_000);
        assert_eq!(doc["user_id"], "user-0001");
        assert_eq!(doc["account_id"], "acc-0001");
        assert_eq!(doc["plan_type"], "pro");
        assert_eq!(doc["show_unified_usage_in_settings"], false);
        assert_eq!(doc["rate_limit"]["allowed"], true);
        assert_eq!(doc["rate_limit"]["limit_reached"], false);
        let primary = &doc["rate_limit"]["primary_window"];
        assert_eq!(primary["limit_window_seconds"], 604_800);
        assert_eq!(primary["reset_after_seconds"], 604_800);
        assert_eq!(primary["reset_at"], 1_700_000_000i64 + 604_800);
        assert_eq!(primary["used_percent"], 0);
        assert!(doc["rate_limit"]["secondary_window"].is_null());
        assert_eq!(doc["credits"]["has_credits"], true);
        assert_eq!(doc["credits"]["balance"], 0);
        assert_eq!(doc["additional_rate_limits"], json!([]));
    }

    #[test]
    fn wham_usage_plus_has_five_hour_and_weekly_windows() {
        let acct = account("plus");
        let spec = plan("plus", 18_000, Some(604_800));
        let doc = wham_usage_doc(&acct, &spec, 1_700_000_000);
        let primary = &doc["rate_limit"]["primary_window"];
        assert_eq!(primary["limit_window_seconds"], 18_000);
        assert_eq!(primary["reset_after_seconds"], 18_000);
        assert_eq!(primary["reset_at"], 1_700_000_000i64 + 18_000);
        let secondary = &doc["rate_limit"]["secondary_window"];
        assert_eq!(secondary["limit_window_seconds"], 604_800);
        assert_eq!(secondary["reset_after_seconds"], 604_800);
        assert_eq!(secondary["reset_at"], 1_700_000_000i64 + 604_800);
        assert_eq!(secondary["used_percent"], 0);
    }

    #[test]
    fn settings_doc_merges_defaults_and_hides_underscore_keys() {
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake_user_settings.json");
        std::fs::write(
            &path,
            r#"{"voice_enabled":true,"_granular_consent":{"marketing":true}}"#,
        )
        .unwrap();
        let stored = UserSettings::load(&path).unwrap();
        let doc = user_settings_doc(&stored);
        assert_eq!(doc["settings"]["voice_enabled"], true);
        assert_eq!(doc["settings"]["lockdown_mode_enabled"], false);
        assert_eq!(doc["settings"]["model_picker_persists_ultra_effort"], true);
        assert_eq!(
            doc["settings"]["model_picker_reasoning_effort_visibility"]["uses_defaults"],
            true
        );
        assert!(doc["settings"].get("_granular_consent").is_none());
        assert_eq!(doc["flags"], json!({}));
        assert_eq!(doc["beta_settings"], json!({}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn statsig_bootstrap_injects_user_and_encodes_payload() {
        let acct = account("pro");
        let raw = br#"{"feature_gates":{"1":{"value":true}},"other":1}"#;
        let payload = statsig_bootstrap_payload(raw, &acct).unwrap();
        let doc: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(doc["user"]["userID"], "user-0001");
        assert_eq!(doc["user"]["customIDs"]["account_id"], "acc-0001");
        assert_eq!(doc["user"]["custom"]["account_id"], "acc-0001");
        assert_eq!(doc["user"]["email"], "dev@example.test");
        assert_eq!(doc["feature_gates"]["1"]["value"], true);
        assert!(statsig_bootstrap_payload(b"not-json", &acct).is_err());
        assert!(statsig_bootstrap_payload(b"[]", &acct).is_err());
    }

    #[test]
    fn setting_value_and_query_helpers() {
        assert_eq!(parse_setting_value(None), Value::Null);
        assert_eq!(parse_setting_value(Some("true")), Value::Bool(true));
        assert_eq!(parse_setting_value(Some("false")), Value::Bool(false));
        assert_eq!(
            parse_setting_value(Some("TRUE")),
            Value::String("TRUE".to_string())
        );
        assert!(py_truthy(&json!("false")));
        assert!(!py_truthy(&json!("")));
        assert!(!py_truthy(&json!(0)));
        assert_eq!(
            query_param("feature=a%20b&value=true&value=second", "feature").as_deref(),
            Some("a b")
        );
        assert_eq!(query_param("feature=&balance_unit=", "balance_unit"), None);
        assert_eq!(query_param("x=1&x=2", "x").as_deref(), Some("1"));
        assert_eq!(percent_decode("a%2Fb%20c"), "a/b c");
    }

    fn call_wham(
        runtime: &crate::state::RuntimeData,
        cfg: &codexs_core::config::CodexsConfig,
        query: &str,
    ) -> Value {
        let headers = http::HeaderMap::new();
        let ctx = HandlerCtx {
            runtime,
            config: cfg,
            method: "GET",
            path: "/backend-api/wham/usage",
            query,
            headers: &headers,
            body: b"",
        };
        let response = wham_usage(&ctx).expect("wham_usage 不应报错");
        serde_json::from_slice(&response.body).unwrap()
    }

    #[test]
    fn wham_usage_source_skydive_adds_skydive_rate_limit() {
        let (_dir, cfg, mut runtime) = crate::handlers_extra4_tests::setup("wham-usage-skydive");
        runtime.plans = codexs_core::plan::PlanCatalog {
            plans: vec![plan("pro", 604_800, None)],
        };
        let doc = call_wham(&runtime, &cfg, "source=skydive");
        assert_eq!(doc["skydive_rate_limit"], doc["rate_limit"]);
        assert_eq!(doc["skydive_rate_limit"]["allowed"], true);
        assert!(
            call_wham(&runtime, &cfg, "")
                .get("skydive_rate_limit")
                .is_none()
        );
    }
}
