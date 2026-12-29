//! handlers_extra6 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。
//!
//! 覆盖 TASK-207 设置面 P1 批次 B：路由命中顺序、各端点响应形状、静态响应示例条目与 SSE 摘要流。

use std::path::Path;

use codexs_core::config::CodexsConfig;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::handlers_extra4_tests::{manifest, matched_id, setup};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse, RuntimeData};

async fn call_raw(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> (HandlerResponse, String) {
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
    let response = handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
        .expect("handler 返回错误");
    assert_eq!(response.status, 200);
    let text = String::from_utf8_lossy(&response.body).to_string();
    (response, text)
}

async fn send(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> Value {
    let (_, text) = call_raw(name, runtime, cfg, method, path, body).await;
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{method} {path} 响应不是 JSON：{e}：{text}"))
}

async fn get(name: &str, runtime: &RuntimeData, cfg: &CodexsConfig, path: &str) -> Value {
    send(name, runtime, cfg, "GET", path, "").await
}

/// 逐行表驱动比对：`(handler, method, path, body, 期望 JSON 字符串)`。
async fn check_table(
    table: &[(&str, &str, &str, &str, &str)],
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
) {
    for (handler, method, path, body, expected) in table {
        let actual = send(handler, runtime, cfg, method, path, body).await;
        let want: Value = serde_json::from_str(expected)
            .unwrap_or_else(|e| panic!("期望 JSON 非法（{path}）：{e}"));
        assert_eq!(actual, want, "{method} {path}");
    }
}

#[rustfmt::skip]
const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "/backend-api/accounts/security_settings/info", "accounts_security_settings_info"),
    ("POST", "/backend-api/accounts/security_settings/advanced_protection_mode/disable", "accounts_security_advanced_protection_disable"),
    ("GET", "/backend-api/cyber_verification/status", "cyber_verification_status"),
    ("POST", "/backend-api/accounts/security/session_review/acknowledge", "accounts_security_session_review_ack"),
    ("POST", "/backend-api/accounts/deactivate", "accounts_deactivate"),
    ("POST", "/backend-api/accounts/transfer/copy", "accounts_transfer_copy"),
    ("POST", "/backend-api/accounts/transfer/recover", "accounts_transfer_recover"),
    ("GET", "/backend-api/accounts/transfer/status", "accounts_transfer_status"),
    ("GET", "/backend-api/accounts/user_events", "accounts_user_events"),
    ("GET", "/backend-api/accounts/acc-1/customer-balance", "accounts_customer_balance"),
    ("GET", "/backend-api/payments/complete_payment/invoice_details", "payments_complete_payment_invoice_details"),
    ("POST", "/backend-api/subscriptions/complete_payment/invoice_details", "subscriptions_complete_payment_invoice_details"),
    ("GET", "/backend-api/payments/invoice-expensing", "payments_invoice_expensing"),
    ("POST", "/backend-api/payments/invoice-expensing/inv_1/send", "payments_invoice_expensing_send"),
    ("POST", "/backend-api/payments/billing/mandate-authorization", "payments_billing_mandate_authorization"),
    ("GET", "/backend-api/payments/checkout/stripe/cs_1", "payments_checkout_session"),
    ("POST", "/backend-api/payments/payment_method", "payments_payment_method"),
    ("POST", "/backend-api/ps/v2/links/credentials", "ps_v2_links_credentials"),
    ("POST", "/backend-api/ps/v2/links/siwc/start", "ps_v2_links_siwc_start"),
    ("PATCH", "/backend-api/ps/v2/links/link_1", "ps_v2_links_item"),
    ("GET", "/backend-api/ps/v2/service_accounts/sa_1/workspace_connections", "ps_v2_service_accounts_workspace_connections"),
    ("PATCH", "/backend-api/ps/v2/service_accounts/sa_1/workspace_connections/link_1", "ps_v2_service_accounts_workspace_connection_item"),
    ("GET", "/backend-api/ps/v2/service_accounts/sa_1/link_shares", "ps_v2_service_accounts_link_shares"),
    ("GET", "/backend-api/ps/v2/workspace_connections/deployment_choices", "ps_v2_workspace_connections_deployment_choices"),
    ("POST", "/backend-api/aip/connectors/links/noauth", "aip_connectors_links_noauth"),
    ("POST", "/backend-api/aip/connectors/links/oauth", "aip_connectors_links_oauth"),
    ("POST", "/backend-api/aip/connectors/links/api_key", "aip_connectors_links_api_key"),
    ("POST", "/backend-api/aip/connectors/mcp", "aip_connectors_mcp_create"),
    ("POST", "/backend-api/aip/connectors/mcp/refresh_actions", "aip_connectors_mcp_refresh_actions"),
    ("POST", "/backend-api/aip/connectors/mcp/oauth_config", "aip_connectors_mcp_oauth_config"),
    ("POST", "/backend-api/aip/connectors/service_accounts/links/list", "aip_connectors_service_accounts_links_list"),
    ("POST", "/backend-api/aip/connectors/service_accounts/links/api_key", "aip_connectors_service_accounts_links_api_key"),
    ("DELETE", "/backend-api/aip/connectors/service_accounts/links/link_1", "aip_connectors_service_accounts_links_item"),
    ("POST", "/backend-api/aip/connectors/batch", "aip_connectors_batch"),
    ("POST", "/backend-api/aip/connectors/email/send_email", "aip_connectors_email_send"),
    ("POST", "/backend-api/aip/connectors/email/unsend_email", "aip_connectors_email_unsend"),
    ("POST", "/backend-api/aip/connectors/email/send_email_status", "aip_connectors_email_status"),
    ("POST", "/backend-api/aip/connectors/github/has_installations", "aip_connectors_github_has_installations"),
    ("GET", "/backend-api/aip/connectors/conn_1", "aip_connectors_detail"),
    ("GET", "/backend-api/aip/connectors/links/link_1", "aip_connectors_links_item"),
    ("GET", "/backend-api/aip/connectors/conn_1/link", "aip_connector_link"),
    ("GET", "/backend-api/ps/plugins/plugin_asdk_app_695bfc98071c8191bac7bc479aa27de7", "ps_plugin_detail_box"),
    ("GET", "/backend-api/ps/plugins/plugin_connector_1p_f8509de903288191b14a160c6c5d20b0", "ps_plugin_detail_google_calendar"),
    ("GET", "/backend-api/ps/plugins/plugin_connector_1p_write_like_me", "ps_plugins_detail"),
    ("GET", "/backend-api/ps/plugins/plugin_unknown", "ps_plugins_detail"),
    ("GET", "/backend-api/ps/plugins/p1/templates/t1", "ps_plugins_templates_item"),
    ("POST", "/backend-api/ps/plugins/p1/templates/t1/instantiate", "ps_plugins_templates_instantiate"),
    ("GET", "/backend-api/ps/plugins/admin/p1", "ps_plugins_admin_detail"),
    ("GET", "/backend-api/ps/plugin-shares/share-1@openai-bundled", "ps_plugin_shares_item"),
    ("GET", "/backend-api/ps/connectors/by-template", "ps_connectors_by_template_live"),
    ("GET", "/backend-api/wham/github/installations/v2", "wham_github_installations_v2"),
    ("GET", "/backend-api/wham/github/list-repositories", "wham_github_list_repositories"),
    ("POST", "/backend-api/wham/gitlab/operations/read-discussions", "wham_gitlab_read_discussions"),
    ("POST", "/backend-api/wham/gitlab/operations/read-media", "wham_gitlab_read_media"),
    ("POST", "/backend-api/wham/gitlab/operations/post-comment", "wham_gitlab_operations_wildcard"),
    ("GET", "/backend-api/startups/benefits/eligibility", "startups_benefits_eligibility"),
    ("GET", "/backend-api/startups/benefits/partners", "startups_benefits_partners"),
    ("GET", "/backend-api/startups/benefits/accounts/acc-1/api-organizations", "startups_benefits_api_organizations"),
    ("GET", "/backend-api/startups/benefits/other", "startups_benefits_wildcard"),
    ("GET", "/backend-api/product-account-links/accounts/acc-1/ads-benefits/p1", "product_account_links_ads_benefits"),
    ("POST", "/backend-api/product-account-links/accounts/acc-1/benefits/shipyard_api_credits/claim", "product_account_links_shipyard_api_claim"),
    ("POST", "/backend-api/product-account-links/accounts/acc-1/benefits/shipyard_workspace_credits/claim", "product_account_links_shipyard_workspace_claim"),
    ("GET", "/backend-api/product-account-links/other", "product_account_links_wildcard"),
    ("GET", "/backend-api/user_segments/business_upsell", "user_segments_business_upsell"),
    ("GET", "/backend-api/user_segments/codex_surface_usage", "user_segments_codex_surface_usage"),
    ("GET", "/backend-api/bazaar/history", "bazaar_history"),
    ("GET", "/backend-api/bazaar/preferences", "bazaar_preferences"),
    ("DELETE", "/backend-api/bazaar/profile", "bazaar_profile"),
    ("POST", "/backend-api/settings/user/bazaar/consent/seen", "settings_user_bazaar_consent_seen"),
    ("GET", "/backend-api/profiles/me/page/pins", "profiles_me_page_pins"),
    ("POST", "/backend-api/profiles/me/page/pins", "profiles_me_page_pins"),
    ("DELETE", "/backend-api/profiles/me/page/pins/pin_1", "profiles_me_page_pin_item"),
    ("GET", "/backend-api/profiles/me/page/pin_options", "profiles_me_page_pin_options"),
    ("GET", "/backend-api/profiles/v2/me/page/pins", "profiles_v2_me_page_pins"),
    ("PUT", "/backend-api/profiles/v2/me/page/pins", "profiles_v2_me_page_pins"),
    ("GET", "/backend-api/profiles/v2/me/page/pin_options", "profiles_v2_me_page_pin_options"),
    ("GET", "/backend-api/profiles/me/sticker-layout", "profiles_me_sticker_layout"),
    ("PUT", "/backend-api/profiles/me/sticker-layout", "profiles_me_sticker_layout"),
    ("GET", "/backend-api/profiles/me/stats/streak", "profiles_me_stats_streak"),
    ("DELETE", "/backend-api/flora/browser/passkeys/cred_1", "flora_browser_passkey_item"),
    ("POST", "/backend-api/flora/browser/form-fill", "flora_browser_form_fill"),
    ("GET", "/backend-api/flora/browser/handoff", "flora_browser_handoff"),
    ("GET", "/backend-api/flora/browser/qr-code", "flora_browser_qr_code"),
    ("GET", "/backend-api/flora/browser/preview/availability", "flora_browser_preview_availability"),
    ("GET", "/backend-api/flora/browser/preview/startup", "flora_browser_preview_startup"),
    ("GET", "/backend-api/flora/subagent/thread/turns", "flora_subagent_thread_turns"),
    ("POST", "/backend-api/flora/browser/password-managers/1password/access-requests", "flora_browser_password_manager_access_requests"),
    ("POST", "/backend-api/flora/browser/password-managers/1password/access-requests/status", "flora_browser_password_manager_access_request_status"),
    ("POST", "/backend-api/password-managers/1password/enrollment", "password_manager_enrollment"),
    ("GET", "/backend-api/password-managers/other/x", "password_managers_wildcard"),
    ("GET", "/backend-api/password-managers/1password", "password_manager_1password"),
    ("POST", "/backend-api/flora/workspace/reset", "flora_workspace_reset"),
    ("GET", "/backend-api/dictation/custom_dictionary", "dictation_custom_dictionary"),
    ("POST", "/backend-api/dictation/custom_dictionary/words", "dictation_custom_dictionary_words"),
    ("DELETE", "/backend-api/dictation/custom_dictionary/words/w1", "dictation_custom_dictionary_word_item"),
    ("GET", "/backend-api/dictation/words", "dictation_words"),
    ("POST", "/backend-api/dictation/upload-asset", "dictation_upload_asset"),
    ("POST", "/backend-api/memories/about_you/summary/regenerate", "memories_about_you_summary_regenerate"),
    ("POST", "/backend-api/memories/about_you/summary/stream", "memories_about_you_summary_stream"),
];

/// 具体路径必须先于通配/参数路由命中（左先于右）。
#[rustfmt::skip]
const ORDER: &[(&str, &str)] = &[
    ("ps_plugin_detail_box", "ps_plugins_detail"),
    ("aip_connectors_links_noauth", "aip_connector_link"),
    ("aip_connector_link", "aip_connectors_links_item"),
    ("aip_connectors_links_item", "aip_connectors_detail"),
    ("ps_v2_links_credentials", "ps_v2_links_item"),
    ("startups_benefits_eligibility", "startups_benefits_wildcard"),
    ("product_account_links_ads_benefits", "product_account_links_wildcard"),
];

#[tokio::test]
async fn routes_match_expected_handlers() {
    let m = manifest();
    for (method, path, expected) in ROUTES {
        assert_eq!(matched_id(&m, method, path), *expected, "{method} {path}");
    }
    let index = |id: &str| {
        m.routes
            .iter()
            .position(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"))
    };
    for (first, second) in ORDER {
        assert!(index(first) < index(second), "{first} 应排在 {second} 之前");
    }
    let route = |id: &str| &m.routes[index(id)];
    assert_eq!(route("payments_payment_method").handler, "payments_wallet");
    assert!(route("payments_payment_method").body.is_none());
    // 既有测试（handlers_plugins_tests）断言的 detail 路由保持原样；TASK-212 低-5 移除死路由
    // ps_connectors_by_template，by-template 仅由动态路由 ps_connectors_by_template_live 命中。
    assert_eq!(route("ps_plugins_detail").handler, "plugin_detail");
    let by_template = route("ps_connectors_by_template_live");
    assert_eq!(by_template.handler, "ps_plugin_admin");
    assert!(by_template.body.is_none());
    assert!(
        m.routes
            .iter()
            .all(|route| route.id != "ps_connectors_by_template"),
        "死路由 ps_connectors_by_template 应已移除"
    );
}

#[rustfmt::skip]
const SHAPES: &[(&str, &str, &str, &str, &str)] = &[
    // A 账户安全与生命周期
    ("accounts_security", "GET", "/backend-api/accounts/security_settings/info", "", r#"{"advanced_protection_mode_enabled":false,"aas_eligible":false}"#),
    ("accounts_security", "POST", "/backend-api/accounts/security_settings/advanced_protection_mode/disable", "", r#"{}"#),
    ("accounts_security", "GET", "/backend-api/cyber_verification/status", "", r#"{"tac1_enabled":false}"#),
    ("accounts_security", "POST", "/backend-api/accounts/security/session_review/acknowledge", "{}", r#"{}"#),
    ("accounts_security", "POST", "/backend-api/accounts/deactivate", "{}", r#"{}"#),
    ("accounts_security", "POST", "/backend-api/accounts/transfer/copy", "{}", r#"{"success":true}"#),
    ("accounts_security", "POST", "/backend-api/accounts/transfer/recover", "{}", r#"{"success":true}"#),
    ("accounts_security", "GET", "/backend-api/accounts/transfer/status", "", r#"{"status":"succeeded"}"#),
    ("accounts_security", "GET", "/backend-api/accounts/user_events", "", r#"{"events":[],"next_cursor":null}"#),
    // B 支付 / 订阅 / 钱包
    ("payments_wallet", "GET", "/backend-api/accounts/acc-1/customer-balance", "", r#"{"balance":0,"currency":"USD","balances":{"usd":0},"has_redeemed_gift_card":false}"#),
    ("payments_wallet", "GET", "/backend-api/payments/complete_payment/invoice_details", "", r#"{"available":false,"delinquent_upgrade_recovery_supported":false,"payment_retry_safe":false}"#),
    ("payments_wallet", "POST", "/backend-api/subscriptions/complete_payment/invoice_details", "{}", r#"{"available":false,"delinquent_upgrade_recovery_supported":false,"payment_retry_safe":false}"#),
    ("payments_wallet", "GET", "/backend-api/payments/invoice-expensing", "", r#"{"enabled":false,"eligible":false,"destination":null,"email":null}"#),
    ("payments_wallet", "POST", "/backend-api/payments/invoice-expensing/inv_1/send", "{}", r#"{}"#),
    ("payments_wallet", "POST", "/backend-api/payments/billing/mandate-authorization", "{}", r#"{"status":"not_required"}"#),
    ("payments_wallet", "GET", "/backend-api/payments/checkout/stripe/cs_1", "", r#"{"tag":"custom_checkout_session","checkout_session_id":"cs_1","processor_entity":"stripe","status":"complete","payment_status":"paid","show_ads_credit_banner":false,"experiments":{},"reactivation_member_management":null}"#),
    ("payments_wallet", "POST", "/backend-api/payments/payment_method", r#"{"account_id":"acc-1"}"#, r#"{"status":"not_required","client_secret":null}"#),
    // C 连接器 / 服务账号
    ("ps_v2_links", "POST", "/backend-api/ps/v2/links/credentials", r#"{"connector_id":"connector_a","link_id":""}"#, r#"{"id":"link_local_1","connector_id":"connector_a"}"#),
    ("ps_v2_links", "POST", "/backend-api/ps/v2/links/credentials", r#"{"connector_id":"connector_a","link_id":"link_9"}"#, r#"{"id":"link_9","connector_id":"connector_a"}"#),
    ("ps_v2_links", "PATCH", "/backend-api/ps/v2/links/link_9", r#"{"name":"Renamed"}"#, r#"{"id":"link_9","name":"Renamed","is_read_only":false}"#),
    ("ps_v2_links", "POST", "/backend-api/ps/v2/links/siwc/start", r#"{"connector_id":"connector_a"}"#, r#"{"status":"fallback"}"#),
    ("ps_v2_links", "GET", "/backend-api/ps/v2/service_accounts/sa_1/workspace_connections", "", r#"{"available":true,"links":[]}"#),
    ("ps_v2_links", "PATCH", "/backend-api/ps/v2/service_accounts/sa_1/workspace_connections/link_1", r#"{"enabled":true}"#, r#"{"link_id":"link_1","enabled":true,"is_read_only":false}"#),
    ("ps_v2_links", "GET", "/backend-api/ps/v2/service_accounts/sa_1/link_shares", "", r#"{"links":[]}"#),
    ("ps_v2_links", "GET", "/backend-api/ps/v2/workspace_connections/deployment_choices", "", r#"{"allowed":false,"catalog_lookup_failed":false,"choices":[]}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/links/noauth", r#"{"connector_id":"connector_a","name":"My Link","action_names":["read"]}"#, r#"{"id":"link_local_1","auth_type":"NONE","connector_id":"connector_a","name":"My Link","action_names":["read"]}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/links/oauth", r#"{"connector_id":"connector_a"}"#, r#"{"redirect_url":"https://chatgpt.com/connector_platform_oauth_redirect","id":"link_local_1","connector_id":"connector_a"}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/links/api_key", r#"{"connector_id":"connector_a"}"#, r#"{"id":"link_local_1","connector_id":"connector_a","auth_type":"API_KEY"}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/mcp", r#"{"name":"Local MCP","description":"demo"}"#, r#"{"connector":{"id":"connector_local_1","name":"Local MCP","description":"demo","connector_type":"MCP","service":"","status":"ACTIVE","base_url":null,"logo_url":null,"owners":[],"actions":[],"supported_auth":[],"mcp_events":[],"is_enabled":true,"visibility":"LISTED"}}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/mcp/refresh_actions", r#"{"link_id":"l"}"#, r#"{}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/mcp/oauth_config", "{}", r#"{"oauth_config":null}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/service_accounts/links/list", "{}", r#"{"links":[]}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/service_accounts/links/api_key", "{}", r#"{}"#),
    ("aip_connectors_v2", "DELETE", "/backend-api/aip/connectors/service_accounts/links/link_1", "", r#"{}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/batch", r#"{"connector_ids":["c1"]}"#, r#"{"connectors":[]}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/email/send_email", "{}", r#"{"send_id":"send_local_1","unsend_expires_at":null}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/email/unsend_email", "{}", r#"{}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/email/send_email_status", "{}", r#"{"status":"sent","error_message":null}"#),
    ("aip_connectors_v2", "POST", "/backend-api/aip/connectors/github/has_installations", "{}", r#"{"has_installations":false}"#),
    // C 插件管理 / 分享 / 模板
    ("ps_plugin_admin", "GET", "/backend-api/ps/plugins/plugin_a/templates/tmpl_1", "", r#"{"template_id":"tmpl_1","plugin_id":"plugin_a","connector_type":"SERVICE","can_create":true,"description":"","logo_url":null,"logo_url_dark":null,"oauth_client_info":{"default_scopes":[]},"link_params_schema":{"properties":{},"required":[]}}"#),
    ("ps_plugin_admin", "POST", "/backend-api/ps/plugins/plugin_a/templates/tmpl_1/instantiate", r#"{"name":"GHE","description":"enterprise"}"#, r#"{"connector":{"id":"connector_local_1","name":"GHE","description":"enterprise","connector_type":"SERVICE","service":"","status":"ACTIVE","base_url":null,"logo_url":null,"logo_url_dark":null,"owners":[],"actions":[],"supported_auth":[],"mcp_events":[],"is_enabled":true,"visibility":"LISTED"}}"#),
    ("ps_plugin_admin", "GET", "/backend-api/ps/plugins/admin/plugin_a", "", r#"{"id":"plugin_a","plugin_id":"plugin_a","scope":"GLOBAL","workspace_id":null,"account_id":""}"#),
    ("ps_plugin_admin", "GET", "/backend-api/ps/plugin-shares/share-1@openai-bundled", "", r#"{"plugin_id":"","share_key":"share-1@openai-bundled"}"#),
    ("ps_plugin_admin", "GET", "/backend-api/ps/connectors/by-template", "", r#"{"connectors":[]}"#),
    // D 代码托管 / 福利 / 资料 / 周边
    ("wham_code_hosting", "GET", "/backend-api/wham/github/installations/v2", "", r#"{"app_installation_url":null}"#),
    ("wham_code_hosting", "GET", "/backend-api/wham/github/list-repositories", "", r#"{"repositories":[],"total_count":0}"#),
    ("wham_code_hosting", "POST", "/backend-api/wham/gitlab/operations/read-discussions", "{}", r#"{"activityItems":[],"currentUser":null}"#),
    ("wham_code_hosting", "POST", "/backend-api/wham/gitlab/operations/read-media", "{}", r#"{"contentsBase64":"","mimeType":"application/octet-stream"}"#),
    ("wham_code_hosting", "POST", "/backend-api/wham/gitlab/operations/post-comment", "{}", r#"{}"#),
    ("startups_benefits", "GET", "/backend-api/startups/benefits/eligibility", "", r#"{"eligible":false,"api_org_id":null,"workspace_id":null}"#),
    ("startups_benefits", "GET", "/backend-api/startups/benefits/partners", "", r#"{"partners":[]}"#),
    ("startups_benefits", "GET", "/backend-api/startups/benefits/accounts/acc-1/api-organizations", "", r#"{"organizations":[]}"#),
    ("startups_benefits", "GET", "/backend-api/startups/benefits/other", "", r#"{}"#),
    ("startups_benefits", "GET", "/backend-api/product-account-links/accounts/acc-1/ads-benefits/p1", "", r#"{}"#),
    ("startups_benefits", "POST", "/backend-api/product-account-links/accounts/acc-1/benefits/shipyard_api_credits/claim", "{}", r#"{"outcome":"no_credit","amount_usd":0}"#),
    ("startups_benefits", "POST", "/backend-api/product-account-links/accounts/acc-1/benefits/shipyard_workspace_credits/claim", "{}", r#"{"outcome":"no_credit","amount_credits":0}"#),
    ("startups_benefits", "GET", "/backend-api/product-account-links/other", "", r#"{}"#),
    ("profiles_bazaar", "GET", "/backend-api/user_segments/business_upsell", "", r#"{}"#),
    ("profiles_bazaar", "GET", "/backend-api/user_segments/codex_surface_usage", "", r#"{"segments":{}}"#),
    ("profiles_bazaar", "GET", "/backend-api/bazaar/history", "", r#"{"history":[],"cursor":null}"#),
    ("profiles_bazaar", "GET", "/backend-api/bazaar/preferences", "", r#"{"preferences":[],"cursor":null}"#),
    ("profiles_bazaar", "DELETE", "/backend-api/bazaar/profile", "", r#"{}"#),
    ("profiles_bazaar", "POST", "/backend-api/settings/user/bazaar/consent/seen", "{}", r#"{}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/me/page/pins", "", r#"{"pins":{"items":[]},"page_version":1}"#),
    ("profiles_bazaar", "POST", "/backend-api/profiles/me/page/pins", r#"{"kind":"site"}"#, r#"{"pins":{"items":[]},"page_version":1}"#),
    ("profiles_bazaar", "DELETE", "/backend-api/profiles/me/page/pins/pin_1", "", r#"{"pins":{"items":[]},"page_version":1}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/me/page/pin_options", "", r#"{"items":[],"next_cursor":null}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/v2/me/page/pin_options", "", r#"{"items":[],"next_cursor":null}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/v2/me/page/pins", "", r#"{"items":[],"page_version":1,"max_pins":8}"#),
    ("profiles_bazaar", "PUT", "/backend-api/profiles/v2/me/page/pins", r#"{"pins":[]}"#, r#"{"pins":{"items":[]},"pinned_ids":[],"page_version":1,"max_pins":8}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/me/sticker-layout", "", r#"{"placements":[],"layout_version":1}"#),
    ("profiles_bazaar", "PUT", "/backend-api/profiles/me/sticker-layout", r#"{"placements":[]}"#, r#"{"placements":[],"layout_version":1}"#),
    ("profiles_bazaar", "GET", "/backend-api/profiles/me/stats/streak", "", r#"{"current_streak_days":0}"#),
    ("flora_settings", "DELETE", "/backend-api/flora/browser/passkeys/cred_1", "", r#"{}"#),
    ("flora_settings", "POST", "/backend-api/flora/browser/form-fill", r#"{"challenge_id":"c"}"#, r#"{"status":"declined"}"#),
    ("flora_settings", "GET", "/backend-api/flora/browser/handoff", "", r#"{"novnc_url":null}"#),
    ("flora_settings", "GET", "/backend-api/flora/browser/qr-code", "", r#"{"payload":"local-fake-qr","timestamp_ms":1,"disappeared":true}"#),
    ("flora_settings", "GET", "/backend-api/flora/browser/preview/availability", "", r#"{"availability":"closed"}"#),
    ("flora_settings", "GET", "/backend-api/flora/browser/preview/startup", "", r#"{"tool_summary":null}"#),
    ("flora_settings", "GET", "/backend-api/flora/subagent/thread/turns", "", r#"{"data":[]}"#),
    ("flora_settings", "POST", "/backend-api/flora/browser/password-managers/1password/access-requests", "{}", r#"{"provider":"1password","operation_id":"op_local_1","access_handle":"handle_local_1","state":"denied","expires_at":4102444800000}"#),
    ("flora_settings", "POST", "/backend-api/flora/browser/password-managers/1password/access-requests/status", "{}", r#"{"provider":"1password","operation_id":"op_local_1","access_handle":"handle_local_1","state":"denied","expires_at":4102444800000}"#),
    ("flora_settings", "POST", "/backend-api/password-managers/1password/enrollment", "{}", r#"{"authorization_url":"https://my.1password.com/oauth/authorize?client_id=local_fake&state=local"}"#),
    ("flora_settings", "GET", "/backend-api/password-managers/other/x", "", r#"{}"#),
    ("flora_settings", "POST", "/backend-api/flora/workspace/reset", "{}", r#"{}"#),
    ("flora_settings", "GET", "/backend-api/dictation/custom_dictionary", "", r#"{"words":[],"entries":[],"max_entry_utf16_units":50}"#),
    ("flora_settings", "GET", "/backend-api/dictation/custom_dictionary/words", "", r#"{"words":[],"entries":[],"max_entry_utf16_units":50}"#),
    ("flora_settings", "GET", "/backend-api/dictation/words", "", r#"{"words":[],"entries":[],"max_entry_utf16_units":50}"#),
    ("flora_settings", "POST", "/backend-api/dictation/custom_dictionary/words", r#"{"text":"Codex"}"#, r#"{}"#),
    ("flora_settings", "DELETE", "/backend-api/dictation/custom_dictionary/words/w1", "", r#"{}"#),
    ("flora_settings", "POST", "/backend-api/dictation/upload-asset", "", r#"{}"#),
];

#[rustfmt::skip]
const BUILTIN_PLUGINS: &[(&str, &str, &str, &str)] = &[
    ("plugin_asdk_app_695bfc98071c8191bac7bc479aa27de7", "box", "Box", "connector_box"),
    ("plugin_asdk_app_697d413990c88191a2bf4799604f8f6c", "salesforce", "Salesforce", "connector_salesforce"),
    ("plugin_asdk_app_69a1d78e929881919bba0dbda1f6436d", "slack", "Slack", "connector_slack"),
    ("plugin_asdk_app_69c18c28f1188191bf5b8445c4ab0a2e", "notion", "Notion", "connector_notion"),
    ("plugin_connector_1p_95d39881713c8191931482a62d6edff9", "gmail", "Gmail", "connector_gmail"),
    ("plugin_connector_1p_ab21a553bfbc81919ea8fd1858e3ffa7", "google-drive", "Google Drive", "connector_google_drive"),
    ("plugin_connector_1p_f8509de903288191b14a160c6c5d20b0", "google-calendar", "Google Calendar", "connector_google_calendar"),
];

#[tokio::test]
async fn handler_shapes_match_consumer_contracts() {
    let (_dir, cfg, runtime) = setup("extra6-shapes");
    check_table(SHAPES, &runtime, &cfg).await;
}

#[tokio::test]
async fn builtin_plugin_detail_returns_raw_metadata() {
    let (_dir, cfg, runtime) = setup("extra6-builtin");
    for (id, slug, display, app_id) in BUILTIN_PLUGINS {
        let path = format!("/backend-api/ps/plugins/{id}");
        let doc = get("ps_plugin_detail", &runtime, &cfg, &path).await;
        assert_eq!(doc["id"], *id, "{id}");
        assert_eq!(doc["name"], *slug, "{id}");
        assert_eq!(doc["canonical_app_id"], *app_id, "{id}");
        assert_eq!(doc["status"], "ENABLED", "{id}");
        assert_eq!(doc["installation_policy"], "INSTALLED_BY_DEFAULT", "{id}");
        assert_eq!(doc["release"]["display_name"], *display, "{id}");
        assert!(
            doc.get("plugin").is_none(),
            "{id} 应为顶层 raw 而非 {{plugin}} 包裹"
        );
    }
    let write_like_me = get(
        "ps_plugin_detail",
        &runtime,
        &cfg,
        "/backend-api/ps/plugins/plugin_connector_1p_write_like_me",
    )
    .await;
    assert_eq!(write_like_me["id"], "plugin_connector_1p_write_like_me");
    assert_eq!(
        write_like_me["canonical_app_id"],
        "connector_openai_write_like_me"
    );
}

#[tokio::test]
async fn about_you_summary_returns_sse_events() {
    let (_dir, cfg, runtime) = setup("extra6-summary");
    for path in [
        "/backend-api/memories/about_you/summary/regenerate",
        "/backend-api/memories/about_you/summary/stream",
    ] {
        let (response, text) = call_raw("flora_settings", &runtime, &cfg, "POST", path, "{}").await;
        assert_eq!(
            response.content_type.as_deref(),
            Some("text/event-stream"),
            "{path}"
        );
        assert!(
            text.contains("event: started\ndata: {\"sections\":[]}"),
            "{path}"
        );
        assert!(
            text.contains("event: section_types\ndata: {\"sections\":[]}"),
            "{path}"
        );
        assert!(
            text.contains("event: done\ndata: {\"generatedAtIso\":\""),
            "{path}"
        );
        assert!(
            text.contains("\"sections\":[],\"sectionChanges\":[]"),
            "{path}"
        );
    }
}

#[test]
fn static_responses_carry_sample_entries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/responses");
    let read = |name: &str| -> Value {
        let text = std::fs::read_to_string(root.join(name)).expect("读取静态响应失败");
        serde_json::from_str(&text).expect("静态响应不是 JSON")
    };
    let sessions = read("accounts_sessions.json");
    let devices = sessions["devices"]
        .as_array()
        .expect("sessions.devices 应为数组");
    assert!(!devices.is_empty());
    for device in devices {
        assert!(device["render_id"].as_str().is_some_and(|v| !v.is_empty()));
        assert!(device["is_current_device"].is_boolean());
        assert!(device["is_trusted_device"].is_boolean());
        assert!(device["platform"].as_str().is_some_and(|v| !v.is_empty()));
    }
    let apps = read("client_applications.json");
    assert!(
        apps["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    );
    let third_party = apps["third_party_items"]
        .as_array()
        .expect("third_party_items 应为数组");
    assert!(!third_party.is_empty());
    for app in third_party {
        assert!(app["id"].as_str().is_some_and(|v| !v.is_empty()));
        assert!(app["name"].as_str().is_some_and(|v| !v.is_empty()));
        assert!(app["scopes"].is_array());
    }
    let recommendations = read("accounts_security_recommendations.json");
    let items = recommendations["recommendations"]
        .as_array()
        .expect("recommendations 应为数组");
    assert!(!items.is_empty() && items.len() <= 3);
    assert!(items[0]["id"].as_str().is_some_and(|v| !v.is_empty()));
}

#[tokio::test]
async fn dispatch_chain_falls_back_to_extra5() {
    let (_dir, cfg, runtime) = setup("extra6-fallback");
    assert_eq!(
        get(
            "accounts_notices",
            &runtime,
            &cfg,
            "/backend-api/accounts/restrictions/notice"
        )
        .await,
        json!({"restriction": null})
    );
    assert_eq!(
        get(
            "notifications_center",
            &runtime,
            &cfg,
            "/backend-api/notifications/counts"
        )
        .await,
        json!({"unread_count": 0, "read_count": 0, "total_count": 0})
    );
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "GET",
        path: "/backend-api/unknown",
        query: "",
        headers: &headers,
        body: b"",
    };
    let result: Option<Result<HandlerResponse, HandlerError>> =
        handlers::dispatch("definitely_not_registered", &ctx).await;
    assert!(result.is_none());
}
