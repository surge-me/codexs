//! 本人资料相关 handler：用户名派生、`/profiles/me`、`/profiles/me/page`、
//! `/wham/profiles/me`、`/wham/profiles/username/check` 与 `/wham/profiles/me/photo`。
//!
//! 形状对照 webview 消费点（950289 profile 页、509236 M8ZY/grPh/DksK、771215 账号设置）。

use codexs_core::account::Account;
use serde_json::{Value, json};

use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

/// 把任意文本规整为客户端用户名允许的形状：小写字母数字，最长 20 位。
fn sanitize_username(raw: &str) -> String {
    raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .take(20)
        .collect()
}

/// 从账号派生用户名（`/me`、`/profiles/me`、`/wham/profiles/me` 共用）：
/// 优先邮箱本地部分（如 `local.pro@…` → `localpro`），不足 3 位时回退姓名、user_id。
pub fn account_username(acct: &Account) -> String {
    let email_local = acct.email.split('@').next().unwrap_or("");
    for source in [email_local, acct.name.as_str(), acct.user_id.as_str()] {
        let candidate = sanitize_username(source);
        if candidate.len() >= 3 {
            return candidate;
        }
    }
    let mut fallback = sanitize_username(&acct.user_id);
    if fallback.is_empty() {
        return "user".to_string();
    }
    while fallback.len() < 3 {
        fallback.push('0');
    }
    fallback
}

fn profile_details(acct: &Account, username: &str) -> Value {
    json!({
        "username": username,
        "display_name": acct.name,
        "profile_picture_url": null,
        "profile_url": format!("/u/{username}"),
        "description": "",
        "photo_frame_style": null,
    })
}

fn profile_visibility() -> Value {
    json!({
        "value": "private",
        "can_edit": true,
        "selectable_options": ["private", "public", "public_searchable"],
    })
}

fn profile_display_settings() -> Value {
    json!({
        "show_usage_stats_section": true,
        "show_activity_graph_section": true,
        "show_insights_section": true,
        "show_top_plugins_section": true,
        "show_site_artifacts_section": true,
    })
}

fn profile_stats() -> Value {
    json!({
        "current_streak_days": 0,
        "longest_streak_days": 0,
        "agentic": {
            "lifetime_tokens": 0,
            "peak_daily_tokens": 0,
            "longest_running_turn_sec": 0,
        },
    })
}

fn profile_activity_graph() -> Value {
    json!({
        "daily_usage_buckets": [],
        "weekly_usage_buckets": [],
        "cumulative_daily_usage_buckets": [],
    })
}

fn profile_insights() -> Value {
    json!({
        "agentic": {
            "fast_mode_usage_percentage": 0,
            "most_used_reasoning_effort": "high",
            "most_used_reasoning_effort_percentage": 0,
            "total_threads": 0,
        },
        "total_skills_used": 0,
        "unique_skills_used": 0,
    })
}

/// `/profiles/me` 与 `/profiles/me/page` 共用的本人资料文档（GET/PATCH 同体）。
fn profiles_me_doc(acct: &Account) -> Value {
    let username = account_username(acct);
    let details = profile_details(acct, &username);
    let visibility = profile_visibility();
    let display_settings = profile_display_settings();
    let stats = profile_stats();
    let activity_graph = profile_activity_graph();
    let insights = profile_insights();
    let page = json!({
        "workspace_id": null,
        "workspace_name": null,
        "visibility": visibility.clone(),
        "display_settings": display_settings.clone(),
        "workspace_display_settings": {"activity_enabled": true},
        "pins": {"items": [], "page_version": 1},
        "stats": stats.clone(),
        "activity_graph": activity_graph.clone(),
        "insights": insights.clone(),
        "top_plugins_by_remote_id": [],
        "top_plugins": [],
        "page_version": 1,
    });
    json!({
        "is_self": true,
        "can_edit": true,
        "can_edit_username": true,
        "has_public_personal_profile": false,
        "profile_details": details,
        "viewer_access": {"can_edit": true, "can_edit_username": true, "is_self": true},
        "page": page,
        "display_name": acct.name,
        "profile_picture_url": null,
        "profile_url": format!("/u/{username}"),
        "description": "",
        "photo_frame_style": null,
        "stats": stats,
        "activity_graph": activity_graph,
        "insights": insights,
        "top_plugins_by_remote_id": [],
        "top_plugins": [],
        "page_version": 1,
        "display_settings": display_settings,
    })
}

fn wham_profile_stats() -> Value {
    json!({
        "daily_usage_buckets": [],
        "weekly_usage_buckets": [],
        "cumulative_daily_usage_buckets": [],
        "current_streak_days": 0,
        "longest_streak_days": 0,
        "longest_running_turn_sec": 0,
        "peak_daily_tokens": 0,
        "lifetime_tokens": 0,
        "fast_mode_usage_percentage": 0,
        "most_used_reasoning_effort": "high",
        "most_used_reasoning_effort_percentage": 0,
        "total_threads": 0,
        "total_skills_used": 0,
        "unique_skills_used": 0,
        "top_invocations": [],
    })
}

/// `/wham/profiles/me` 的嵌套结构（grPh 消费点读 `stats` / `profile` / `metadata`）。
fn wham_profiles_me_doc(acct: &Account) -> Value {
    let username = account_username(acct);
    json!({
        "stats": wham_profile_stats(),
        "profile": {
            "id": acct.user_id,
            "email": acct.email,
            "name": acct.name,
            "display_name": acct.name,
            "profile_picture_url": null,
            "username": username,
            "description": "",
            "profile_url": format!("/u/{username}"),
            "photo_frame_style": null,
        },
        "metadata": {"stats_error": ""},
    })
}

/// `GET/PATCH/PUT/POST /backend-api/profiles/me` 与 `/profiles/me/page`。
pub fn profiles_me(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    Ok(HandlerResponse::json(&profiles_me_doc(
        &ctx.runtime.account,
    )))
}

/// `GET/PATCH/PUT/POST /backend-api/wham/profiles/me`。
pub fn wham_profiles_me(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    Ok(HandlerResponse::json(&wham_profiles_me_doc(
        &ctx.runtime.account,
    )))
}

/// `GET/POST /backend-api/wham/profiles/username/check`：消费点只读 `available`。
pub fn wham_profiles_username_check(
    _ctx: &HandlerCtx<'_>,
) -> Result<HandlerResponse, HandlerError> {
    Ok(HandlerResponse::json(&json!({"available": true})))
}

/// `POST /backend-api/wham/profiles/me/photo`：消费点读 `asset_pointer`，同时回合法本人资料。
pub fn wham_profiles_me_photo(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let mut doc = profiles_me_doc(&ctx.runtime.account);
    if let Some(map) = doc.as_object_mut() {
        map.insert("asset_pointer".to_string(), json!("local_profile_asset"));
    }
    Ok(HandlerResponse::json(&doc))
}

#[cfg(test)]
#[path = "handlers_profiles_tests.rs"]
mod tests;
