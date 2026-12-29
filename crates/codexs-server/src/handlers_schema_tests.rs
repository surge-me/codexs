//! schema 违约修复的回归测试（挂载在 handlers_extra4_tests 下，复用其临时目录与调用辅助）。

use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::plan::{PlanSpec, WindowSpec};
use http::HeaderMap;
use serde_json::json;

use super::{call, setup};
use crate::handlers;
use crate::handlers_extra::jsonrpc_reply;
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

#[tokio::test]
async fn settings_defaults_include_reduce_sensitive_and_record_feature_keys() {
    let (_dir, cfg, runtime) = setup("schema-settings");
    let doc = call(
        "settings_user",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    let settings = &doc["settings"];
    assert_eq!(settings["3VyEPC5dTP_model_instructions_enabled"], false);
    assert_eq!(settings["record_feature_enabled"], false);
    assert_eq!(settings["voice_main_language"], "auto");
    assert_eq!(
        settings["amphora_locks"]["3VyEPC5dTP_model_instructions_enabled"],
        false
    );
}

#[tokio::test]
async fn code_review_repo_has_edit_block_and_funding_fields() {
    let (_dir, cfg, runtime) = setup("schema-code-review");
    let doc = call(
        "code_review_repo",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/wham/settings/code_review/github-local/repo",
        "",
    )
    .await;
    assert!(doc["edit_blocked_reason"].is_null());
    assert_eq!(doc["funding_authorization_required"], false);
    assert!(doc["exhaustive_code_review"].is_null());
    assert!(doc["code_review_trigger_policy"].is_null());
}

#[tokio::test]
async fn credential_reconcile_uses_schema_valid_statuses() {
    let (_dir, cfg, runtime) = setup("schema-reconcile");
    let doc = call(
        "credential_reconcile",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/flora/browser/credential-operations/op_1/reconcile",
        "",
    )
    .await;
    assert_eq!(doc["operation_id"], "op_1");
    assert_eq!(doc["fill_status"], "unknown");
    assert_eq!(doc["save_status"], "not_requested");
}

#[test]
fn mcp_jsonrpc_results_include_required_arrays() {
    let read = jsonrpc_reply(
        br#"{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"file://x"}}"#,
    )
    .expect("resources/read 应返回响应");
    assert_eq!(read["result"], json!({"contents": []}));
    let call = jsonrpc_reply(
        br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"x","arguments":{}}}"#,
    )
    .expect("tools/call 应返回响应");
    assert_eq!(call["result"], json!({"content": []}));
}

#[tokio::test]
async fn notifications_settings_include_page_slack_and_patch_roundtrips() {
    let (_dir, cfg, runtime) = setup("schema-notifications");
    let doc = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/notifications/settings",
        "",
    )
    .await;
    let slack = &doc["page_slack"];
    assert_eq!(slack["enabled"], false);
    assert_eq!(slack["connections"], json!([]));
    assert!(slack.get("selected_link_id").is_some());
    assert!(slack.get("error").is_some());

    let patched = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/notifications/settings",
        r#"{"page_slack":{"enabled":true,"link_id":"link_1"}}"#,
    )
    .await;
    assert_eq!(patched["page_slack"]["enabled"], true);
    assert_eq!(patched["page_slack"]["selected_link_id"], "link_1");
    assert!(patched["page_slack"]["connections"].is_array());
    assert!(patched["page_slack"].get("error").is_some());
}

#[test]
fn wham_usage_doc_includes_nullable_ambient_usage() {
    let acct = Account {
        account_id: "acc-0001".to_string(),
        user_id: "user-0001".to_string(),
        account_user_id: "acc-user-0001".to_string(),
        email: "dev@example.test".to_string(),
        plan_type: "pro".to_string(),
        structure: "personal".to_string(),
        name: "Dev".to_string(),
    };
    let spec = PlanSpec {
        id: "pro".to_string(),
        display_name: "Pro".to_string(),
        family: "pro".to_string(),
        primary: WindowSpec {
            limit_window_seconds: 604_800,
            reset_after_seconds: 604_800,
            used_percent: 0.0,
        },
        secondary: None,
    };
    let doc = handlers::wham_usage_doc(&acct, &spec, 1_700_000_000);
    assert!(doc.get("ambient_usage").is_some());
    assert!(doc["ambient_usage"].is_null());
}

#[tokio::test]
async fn voice_endpoints_return_503_when_voice_unconfigured() {
    let (_dir, cfg, runtime) = setup("schema-voice");
    for (method, path, body) in [
        ("POST", "/backend-api/wham/realtime/calls", "{}"),
        ("GET", "/realtime/v1/voice/connections", ""),
    ] {
        let err = dispatch_raw("voice_proxy", &runtime, &cfg, method, path, body)
            .await
            .expect_err("未配置 voice 应返回显式错误");
        assert_eq!(err.status, 503, "{method} {path}");
        assert!(err.detail.contains("模型与接口"), "{method} {path}");
        assert!(err.detail.contains("voice.base_url"), "{method} {path}");
    }
}
