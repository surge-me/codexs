//! handlers_gap 的单元测试（由 handlers_gap.rs 以 `#[cfg(test)]` 引入）。

use codexs_core::config::CodexsConfig;
use codexs_core::routes::match_route;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::handlers_extra4_tests::{manifest, setup};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse, RuntimeData};

async fn dispatch_raw(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> Result<HandlerResponse, HandlerError> {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method,
        path,
        query: "",
        headers: &headers,
        body: body.as_bytes(),
    };
    handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
}
async fn send(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, Value) {
    let response = dispatch_raw(name, runtime, cfg, method, path, body)
        .await
        .unwrap_or_else(|e| panic!("{method} {path} 返回错误：{}", e.detail));
    let value = serde_json::from_slice(&response.body)
        .unwrap_or_else(|e| panic!("{method} {path} 响应不是 JSON：{e}"));
    (response.status, value)
}
fn matched(host: &str, method: &str, path: &str) -> String {
    let m = manifest();
    match_route(&m.routes, host, method, path)
        .unwrap_or_else(|| panic!("未匹配路由：{host} {method} {path}"))
        .route
        .id
        .clone()
}
#[test]
fn gap_routes_match_expected_ids_and_order() {
    let m = manifest();
    for (host, method, path, expected) in [
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/models",
            "wham_models",
        ),
        ("chatgpt.com", "GET", "/api/auth/csrf", "api_auth_csrf"),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/v1/entitlements",
            "account_entitlements",
        ),
        (
            "auth.openai.com",
            "GET",
            "/oauth/authorize",
            "oauth_authorize",
        ),
        (
            "auth.openai.com",
            "POST",
            "/oauth/siwc/browser-grants",
            "oauth_siwc_browser_grants",
        ),
        ("auth.openai.com", "GET", "/codex/device", "codex_device"),
        ("auth.openai.com", "POST", "/codex/device", "codex_device"),
        (
            "auth.openai.com",
            "POST",
            "/deviceauth/usercode",
            "deviceauth_usercode",
        ),
        (
            "auth.openai.com",
            "POST",
            "/deviceauth/token",
            "deviceauth_token",
        ),
        (
            "auth.openai.com",
            "GET",
            "/deviceauth/callback",
            "deviceauth_callback",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/wham/profiles/username/check",
            "wham_profiles_username_check",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/wham/profiles/me/photo",
            "wham_profiles_me_photo",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/settings/code_review/",
            "wham_code_review_repo_root",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/settings/code_review/r1",
            "wham_code_review_repo",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/settings/code_review/github-local/repo",
            "wham_code_review_repo_wild",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/codex/remote/control/environments",
            "codex_remote_control",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/codex/sites/session_bootstrap",
            "codex_sites_session_bootstrap",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/codex/sites/access",
            "codex_sites_access",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/codex/dictation-stream-connect-info",
            "dictation_stream_connect_info",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/flora/cca/executor",
            "flora_cca_executor",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/meetings/stream/v2/sessions",
            "meetings_stream_sessions",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/tbo/primary",
            "tbo_primary",
        ),
        (
            "chatgpt.com",
            "PUT",
            "/backend-api/tbo/primary",
            "tbo_primary",
        ),
        (
            "chatgpt.com",
            "DELETE",
            "/backend-api/tbo/primary",
            "tbo_primary",
        ),
        ("chatgpt.com", "GET", "/backend-api/tbo/tbo_1", "tbo_item"),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/conversation/voice/skydive/feedback/complete",
            "skydive_feedback_complete",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/workspace-messages",
            "wham_workspace_messages",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/security-setup",
            "wham_security_setup",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/wham/usage/thread-estimates/query",
            "wham_thread_estimates_query",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/agent-identities/jwks",
            "wham_agent_identities_jwks",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/agent-identities/jwks",
            "agent_identities_jwks",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/conversation/c_1/stream_status",
            "conversation_stream_status",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/conversations/c_1",
            "conversation_by_id",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/conversations/batch",
            "conversations_batch",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/conversations/c_1/messages",
            "conversation_messages",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/accounts/pending_join_requests",
            "accounts_pending_join_requests",
        ),
        (
            "chatgpt.com",
            "PATCH",
            "/backend-api/accounts/users/name",
            "accounts_users_name",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/onboarding/recommendations",
            "onboarding_recommendations",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/onboarding/recommendations",
            "onboarding_recommendations",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/stop_conversation",
            "stop_conversation",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/f/steer_turn",
            "f_steer_turn",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/wham/shared_threads/s_1",
            "wham_shared_threads_item",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/wham/life-sciences/enroll",
            "wham_life_sciences_enroll",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/codex/notification/subscriptions",
            "codex_notification_subscriptions",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/estuary/content/abc",
            "estuary_content",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/sentinel/sdk.js",
            "sentinel_sdk",
        ),
        (
            "chatgpt.com",
            "GET",
            "/backend-api/sentinel/frame.html",
            "sentinel_frame",
        ),
        (
            "chatgpt.com",
            "POST",
            "/backend-api/wham/accounts/send_add_credits_nudge_email",
            "wham_accounts_send_add_credits_nudge_email",
        ),
    ] {
        assert_eq!(
            matched(host, method, path),
            expected,
            "{host} {method} {path}"
        );
    }

    let wham_models = m.routes.iter().find(|r| r.id == "wham_models").unwrap();
    assert_eq!(wham_models.handler, "wham_models");
    let index = |id: &str| {
        m.routes
            .iter()
            .position(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"))
    };
    assert!(index("api_auth_csrf") < index("api_auth_other"));
    assert!(index("tbo_primary") < index("tbo_item"));
    assert!(index("conversations_batch") < index("conversation_by_id"));
    assert!(index("conversation_voice_status") < index("conversation_stream_status"));
}
#[tokio::test]
async fn entitlements_auth_and_asset_handlers() {
    let (_dir, cfg, runtime) = setup("gap-auth");
    let (status, body) = send(
        "entitlements",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/v1/entitlements",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["account_id"], runtime.account.account_id);
    assert!(body["refresh_after_seconds"].as_f64().unwrap() >= 0.0);
    assert_eq!(body["can_edit_empty_showcase"], json!(false));
    for path in [
        "/oauth/authorize",
        "/oauth/siwc/browser-grants",
        "/codex/device",
    ] {
        let (status, body) = send("auth_oauth", &runtime, &cfg, "GET", path, "").await;
        assert_eq!(status, 501, "{path}");
        assert_eq!(body["error"], "unsupported");
        assert!(body["error_description"].as_str().is_some());
    }

    let (_, usercode) = send(
        "auth_device",
        &runtime,
        &cfg,
        "POST",
        "/deviceauth/usercode",
        "{}",
    )
    .await;
    assert_eq!(usercode["device_auth_id"], "local-device-auth");
    assert_eq!(usercode["user_code"], "LOCAL-CODE");
    assert_eq!(usercode["interval"], 5);
    let (_, token) = send(
        "auth_device",
        &runtime,
        &cfg,
        "POST",
        "/deviceauth/token",
        "{}",
    )
    .await;
    assert_eq!(token["authorization_code"], "local-device-code");
    let (_, callback) = send(
        "auth_device",
        &runtime,
        &cfg,
        "GET",
        "/deviceauth/callback",
        "",
    )
    .await;
    assert_eq!(callback["success"], json!(true));
    let (_, bootstrap) = send(
        "codex_sites",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/codex/sites/session_bootstrap",
        "{}",
    )
    .await;
    assert_eq!(bootstrap["status"], "issued");
    assert!(
        bootstrap["id_token"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    );
    assert!(bootstrap["expires_in"].as_i64().unwrap() > 0);
    let (_, access) = send(
        "codex_sites",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/codex/sites/access",
        "",
    )
    .await;
    assert_eq!(access["enabled"], json!(false));
    let (_, connect) = send(
        "dictation_stream_connect_info",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/codex/dictation-stream-connect-info",
        "",
    )
    .await;
    assert!(
        connect["websocketUrl"]
            .as_str()
            .unwrap()
            .starts_with("wss://")
    );
    assert!(
        connect["protocols"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    );
    let response = dispatch_raw(
        "sentinel_assets",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/sentinel/sdk.js",
        "",
    )
    .await
    .unwrap();
    assert_eq!(response.status, 200);
    assert!(
        response
            .content_type
            .as_deref()
            .is_some_and(|v| v.starts_with("application/javascript"))
    );
    assert!(String::from_utf8_lossy(&response.body).contains("SentinelSDK"));
    let frame = dispatch_raw(
        "sentinel_assets",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/sentinel/frame.html",
        "",
    )
    .await
    .unwrap();
    assert!(
        frame
            .content_type
            .as_deref()
            .is_some_and(|v| v.starts_with("text/html"))
    );
}
#[tokio::test]
async fn codex_tbo_and_wham_handlers() {
    let (_dir, cfg, runtime) = setup("gap-codex");
    let (_, envs) = send(
        "codex_remote_control",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/codex/remote/control/environments",
        "",
    )
    .await;
    assert_eq!(envs, json!({"items": [], "cursor": null}));
    let (_, env) = send(
        "codex_remote_control",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/codex/remote/control/environments/env_1",
        r#"{"name":"My PC"}"#,
    )
    .await;
    assert_eq!(env["env_id"], "env_1");
    assert_eq!(env["display_name"], "My PC");
    let (status, missing) = send(
        "codex_remote_control",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/codex/remote/control/client/enroll/start",
        "{}",
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(missing["detail"], "Remote-control client not found");
    let (_, created) = send(
        "flora_cca_executor",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/flora/cca/executor",
        r#"{"displayName":"Workstation"}"#,
    )
    .await;
    assert_eq!(created["executor_id"], "local-executor-1");
    assert_eq!(created["custom_display_name"], "Workstation");
    let (_, cleared) = send(
        "flora_cca_executor",
        &runtime,
        &cfg,
        "DELETE",
        "/backend-api/flora/cca/executor",
        "",
    )
    .await;
    assert_eq!(cleared, json!(0));
    let (_, sessions) = send(
        "meetings_stream",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/meetings/stream/v2/sessions",
        "",
    )
    .await;
    assert_eq!(sessions, json!({"items": [], "next_cursor": null}));
    let (_, session) = send(
        "meetings_stream",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/meetings/stream/v2/sessions",
        "{}",
    )
    .await;
    assert_eq!(session["session_id"], "meeting_local_1");
    let (_, primary) = send(
        "tbo_primary",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/tbo/primary",
        "",
    )
    .await;
    assert_eq!(primary, json!({"selection": null, "profile": null}));
    let (_, put) = send(
        "tbo_primary",
        &runtime,
        &cfg,
        "PUT",
        "/backend-api/tbo/primary",
        r#"{"tbo_id":"tbo_1"}"#,
    )
    .await;
    assert_eq!(put, json!({"selection": null, "profile": null}));
    let (status, item) = send(
        "tbo_item",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/tbo/tbo_1",
        "",
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(item["detail"], "Cloud Aeon not found or unavailable");
    let (_, messages) = send(
        "wham_workspace_messages",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/wham/workspace-messages",
        "",
    )
    .await;
    assert_eq!(messages["messages"], json!([]));
    assert_eq!(messages["gateway"], Value::Null);
    assert_eq!(messages["featureEnabled"], json!(false));
    let (_, estimates) = send(
        "wham_thread_estimates_query",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/wham/usage/thread-estimates/query",
        r#"{"thread_ids":["t1","t2"]}"#,
    )
    .await;
    assert_eq!(estimates["threads"]["t1"]["estimated_usage_usd_micros"], 0);
    assert_eq!(estimates["threads"]["t2"]["native_usage_usd_micros"], 0);
    assert_eq!(estimates["threads"]["t1"]["groups"], json!([]));
    let (_, subscriptions) = send(
        "codex_notification_subscriptions",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/codex/notification/subscriptions",
        "{}",
    )
    .await;
    assert_eq!(subscriptions["account_id"], runtime.account.account_id);
    assert_eq!(
        subscriptions["account_user_id"],
        runtime.account.account_user_id
    );
    assert!(subscriptions["renewal_seconds"].as_i64().unwrap() > 0);
    let (status, shared) = send(
        "wham_shared_threads_item",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/wham/shared_threads/s_1",
        "",
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(shared["detail"], "Shared thread not found");
    let (status, asset) = send(
        "estuary_content",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/estuary/content/abc",
        "",
    )
    .await;
    assert_eq!(status, 404);
    assert_eq!(asset["detail"], "Asset not found");
}
#[tokio::test]
async fn conversation_onboarding_and_name_handlers() {
    let (_dir, cfg, runtime) = setup("gap-conversations");
    let (_, conversation) = send(
        "conversation_by_id",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/conversations/c_1",
        "",
    )
    .await;
    assert_eq!(conversation["conversation_id"], "c_1");
    assert!(conversation["mapping"].is_object());
    assert_eq!(conversation["messages"], json!([]));
    assert_eq!(conversation["page_info"]["has_previous_page"], json!(false));
    let (_, page) = send(
        "conversation_messages",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/conversations/c_1/messages",
        "",
    )
    .await;
    assert_eq!(page["messages"], json!([]));
    assert_eq!(page["page_info"]["start_cursor"], Value::Null);
    assert_eq!(page["safe_urls"], json!([]));
    let (_, name) = send(
        "accounts_users_name",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/accounts/users/name",
        r#"{"name":"New Name"}"#,
    )
    .await;
    assert_eq!(name["success"], json!(true));
    let (_, rec) = send(
        "onboarding_recommendations",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/onboarding/recommendations",
        "",
    )
    .await;
    assert_eq!(rec["status"], "unavailable");
    assert_eq!(rec["provider_id"], "codex-sidebar-onboarding-checklist");
    assert_eq!(rec["task_ids"], json!([]));
    let (_, posted) = send(
        "onboarding_recommendations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/onboarding/recommendations",
        "{}",
    )
    .await;
    assert_eq!(posted, json!({}));
}
#[tokio::test]
async fn invalid_encoding_body_returns_400_handler_error() {
    let (_dir, cfg, runtime) = setup("gap-invalid");
    let invalid = b"{\"name\":\"\x81\"}";
    let codex = "/backend-api/codex/remote/control/environments/env_1";
    let flora = "/backend-api/flora/cca/executor";
    let wham = "/backend-api/wham/usage/thread-estimates/query";
    for (name, method, path) in [
        ("codex_remote_control", "PATCH", codex),
        ("flora_cca_executor", "POST", flora),
        ("wham_thread_estimates_query", "POST", wham),
    ] {
        let headers = HeaderMap::new();
        let ctx = HandlerCtx {
            runtime: &runtime,
            config: &cfg,
            method,
            path,
            query: "",
            headers: &headers,
            body: invalid,
        };
        let err = handlers::dispatch(name, &ctx)
            .await
            .expect("handler 未注册")
            .expect_err("非法编码应返回 400");
        assert_eq!(err.status, 400, "{name}");
        assert!(
            err.detail.contains("UTF-8 或 GBK"),
            "{name}: {}",
            err.detail
        );
    }
}

#[tokio::test]
async fn invalid_encoding_maps_to_codexs_handler_error() {
    use http_body_util::BodyExt;
    let (_dir, cfg, mut runtime) = setup("gap-invalid-router");
    runtime.routes = manifest().routes;
    let state = crate::state::AppState::new(cfg, runtime).unwrap();
    let req = crate::state::IncomingRequest {
        method: "POST".to_string(),
        host: "chatgpt.com".to_string(),
        path: "/backend-api/flora/cca/executor".to_string(),
        query: String::new(),
        headers: HeaderMap::new(),
        body: bytes::Bytes::from_static(b"{\"name\":\"\x81\"}"),
    };
    let resp = crate::router::handle_chatgpt(&state, req).await;
    assert_eq!(resp.status().as_u16(), 400);
    let body = BodyExt::collect(resp.into_body()).await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "codexs.handler_error");
    let message = value["error"]["message"].as_str().unwrap();
    assert!(message.contains("UTF-8 或 GBK"));
}

#[tokio::test]
async fn code_review_repo_id_uses_full_decoded_remainder() {
    let (_dir, cfg, runtime) = setup("gap-code-review");
    let base = "/backend-api/wham/settings/code_review/";
    for (suffix, expected) in [
        ("github-local/repo", "github-local/repo"),
        ("owner%2Frepo", "owner/repo"),
        ("team/repo/", "team/repo"),
        ("", "github-local/repo"),
    ] {
        let path = format!("{base}{suffix}");
        let (status, body) = send("code_review_repo", &runtime, &cfg, "GET", &path, "").await;
        assert_eq!(status, 200, "{path}");
        assert_eq!(body["repository"]["id"], expected, "{path}");
    }
}
