//! handlers_profiles 的单元测试（由 handlers_profiles.rs 以 `#[path]` 引入）。

use codexs_core::account::Account;
use serde_json::json;

use super::{
    account_username, wham_profiles_me_doc, wham_profiles_me_photo, wham_profiles_username_check,
};
use crate::handlers_extra4_tests::{call, setup};
use crate::state::HandlerCtx;
use http::HeaderMap;

fn account(email: &str, name: &str, user_id: &str) -> Account {
    Account {
        account_id: "acc-0001".to_string(),
        user_id: user_id.to_string(),
        account_user_id: user_id.to_string(),
        email: email.to_string(),
        plan_type: "pro".to_string(),
        structure: "personal".to_string(),
        name: name.to_string(),
    }
}

#[test]
fn account_username_is_derived_from_email_not_hardcoded() {
    assert_eq!(
        account_username(&account("local.pro@codex.local", "Local Pro", "user-1")),
        "localpro"
    );
    assert_eq!(
        account_username(&account("dev@example.test", "Dev", "user-0001")),
        "dev"
    );
    // 邮箱本地部分过短时回退姓名，仍过短再回退 user_id 并补齐到 3 位。
    assert_eq!(
        account_username(&account("a@example.test", "Al", "u1")),
        "u10"
    );
}

#[tokio::test]
async fn profiles_me_is_editable_and_consistent_with_me() {
    let (_dir, cfg, runtime) = setup("profiles-me");
    let me = call("me", &runtime, &cfg, "GET", "/backend-api/me", "").await;
    let username = me["username"].as_str().expect("username 应为字符串");
    assert_eq!(username, "dev");

    let get = call(
        "profiles_me",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/profiles/me",
        "",
    )
    .await;
    assert_eq!(get["is_self"], true);
    assert_eq!(get["can_edit"], true);
    assert_eq!(get["can_edit_username"], true);
    assert_eq!(get["profile_details"]["username"], username);
    assert_eq!(
        get["viewer_access"],
        json!({"can_edit": true, "can_edit_username": true, "is_self": true})
    );
    assert_eq!(get["page"]["visibility"]["value"], "private");
    assert_eq!(get["page"]["visibility"]["can_edit"], true);
    let options = get["page"]["visibility"]["selectable_options"]
        .as_array()
        .expect("selectable_options 应为数组");
    assert!(options.iter().any(|value| value == "private"));
    assert!(options.iter().any(|value| value == "public"));

    // PATCH 返回同一合法 GET 体。
    let patched = call(
        "profiles_me",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/profiles/me",
        r#"{"display_name":"新名字"}"#,
    )
    .await;
    assert_eq!(patched, get);
}

#[tokio::test]
async fn profiles_me_page_has_stats_activity_insights_plugins_and_version() {
    let (_dir, cfg, runtime) = setup("profiles-page");
    let page = call(
        "profiles_me",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/profiles/me/page",
        "",
    )
    .await;
    for key in [
        "stats",
        "activity_graph",
        "insights",
        "top_plugins_by_remote_id",
        "top_plugins",
        "page_version",
    ] {
        assert!(page.get(key).is_some(), "顶层缺 {key}");
    }
    assert_eq!(page["page_version"], 1);
    assert_eq!(page["page"]["page_version"], 1);
    let settings = &page["page"]["display_settings"];
    for key in [
        "show_usage_stats_section",
        "show_activity_graph_section",
        "show_insights_section",
        "show_top_plugins_section",
        "show_site_artifacts_section",
    ] {
        assert_eq!(settings[key], true, "display_settings.{key}");
    }
    assert_eq!(page["page"]["stats"], page["stats"]);
    assert_eq!(page["page"]["activity_graph"], page["activity_graph"]);
    assert_eq!(page["page"]["insights"], page["insights"]);
    assert!(page["page"]["activity_graph"]["daily_usage_buckets"].is_array());
    assert!(page["top_plugins_by_remote_id"].is_array());

    let patched = call(
        "profiles_me",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/profiles/me/page",
        r#"{"display_settings":{"show_insights_section":true}}"#,
    )
    .await;
    assert_eq!(patched, page);
}

#[tokio::test]
async fn wham_profiles_me_returns_nested_stats_profile_metadata() {
    let (_dir, cfg, runtime) = setup("wham-profiles");
    let me = call("me", &runtime, &cfg, "GET", "/backend-api/me", "").await;
    let doc = call(
        "wham_profiles_me",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/wham/profiles/me",
        "",
    )
    .await;
    assert_eq!(doc["profile"]["username"], me["username"]);
    assert!(doc["profile"]["display_name"].is_string());
    assert!(doc["profile"].get("profile_picture_url").is_some());
    assert!(doc["stats"]["daily_usage_buckets"].is_array());
    assert!(doc["stats"]["current_streak_days"].is_number());
    assert!(doc["stats"]["total_threads"].is_number());
    assert!(doc["metadata"]["stats_error"].is_string());
    assert!(doc.get("id").is_none(), "顶层不应再是扁平 profile");

    let patched = call(
        "wham_profiles_me",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/wham/profiles/me",
        r#"{"username":"dev"}"#,
    )
    .await;
    assert_eq!(patched, doc);
}

#[tokio::test]
async fn username_check_and_photo_handlers_return_consumer_shapes() {
    let (_dir, cfg, runtime) = setup("profile-actions");
    let check = call(
        "wham_profiles_username_check",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/wham/profiles/username/check",
        r#"{"username":"dev"}"#,
    )
    .await;
    assert_eq!(check, json!({"available": true}));

    let photo = call(
        "wham_profiles_me_photo",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/wham/profiles/me/photo",
        "",
    )
    .await;
    assert!(
        photo["asset_pointer"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    assert_eq!(photo["profile_details"]["username"], "dev");
}

#[test]
fn wham_profiles_me_doc_and_helpers_do_not_depend_on_ctx() {
    let acct = account("local.pro@codex.local", "Local Pro", "user-1");
    let doc = wham_profiles_me_doc(&acct);
    assert_eq!(doc["profile"]["username"], "localpro");
    let headers = HeaderMap::new();
    let (_dir, cfg, runtime) = setup("profile-doc");
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "GET",
        path: "/backend-api/wham/profiles/me",
        query: "",
        headers: &headers,
        body: b"",
    };
    assert_eq!(
        wham_profiles_username_check(&ctx)
            .expect("username check 应成功")
            .status,
        200
    );
    assert_eq!(
        wham_profiles_me_photo(&ctx).expect("photo 应成功").status,
        200
    );
}
