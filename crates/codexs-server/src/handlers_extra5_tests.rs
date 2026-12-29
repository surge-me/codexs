//! handlers_extra5 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。
//!
//! 覆盖 TASK-205 设置面 P1 批次 A：路由命中顺序、各端点响应形状、状态文件落盘与 404 分支。

use codexs_core::config::CodexsConfig;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::handlers_extra4_tests::{manifest, matched_id, setup};
use crate::state::{HandlerCtx, HandlerError, RuntimeData};

async fn call_raw(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    query: &str,
    body: &str,
) -> Result<Value, HandlerError> {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method,
        path,
        query,
        headers: &headers,
        body: body.as_bytes(),
    };
    match handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
    {
        Ok(response) => {
            assert_eq!(response.status, 200);
            Ok(serde_json::from_slice(&response.body).expect("响应不是 JSON"))
        }
        Err(err) => Err(err),
    }
}

async fn call_query(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    query: &str,
    body: &str,
) -> Value {
    call_raw(name, runtime, cfg, method, path, query, body)
        .await
        .expect("handler 返回错误")
}

async fn get(name: &str, runtime: &RuntimeData, cfg: &CodexsConfig, path: &str) -> Value {
    call_query(name, runtime, cfg, "GET", path, "", "").await
}

async fn get_q(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    path: &str,
    query: &str,
) -> Value {
    call_query(name, runtime, cfg, "GET", path, query, "").await
}

async fn send(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> Value {
    call_query(name, runtime, cfg, method, path, "", body).await
}

#[tokio::test]
async fn routes_match_expected_handlers() {
    let m = manifest();
    let table = [
        (
            "GET",
            "/backend-api/notifications/counts",
            "notifications_counts",
        ),
        (
            "GET",
            "/backend-api/notifications/grouped",
            "notifications_grouped",
        ),
        (
            "POST",
            "/backend-api/notifications/mark-read",
            "notifications_mark_read",
        ),
        ("GET", "/backend-api/automations", "automations"),
        ("POST", "/backend-api/automations", "automations"),
        ("POST", "/backend-api/automations/save", "automations_save"),
        (
            "POST",
            "/backend-api/automations/remove",
            "automations_remove",
        ),
        (
            "POST",
            "/backend-api/automations/set_status",
            "automations_set_status",
        ),
        (
            "POST",
            "/backend-api/automations/run-on",
            "automations_run_on",
        ),
        (
            "POST",
            "/backend-api/automations/query",
            "automations_query",
        ),
        (
            "GET",
            "/backend-api/automations/schedule_policy",
            "automations_schedule_policy",
        ),
        ("GET", "/backend-api/automation/aut_0001", "automation_item"),
        ("GET", "/backend-api/pins", "pins"),
        ("POST", "/backend-api/pins/feature/alpha", "pins_item"),
        ("DELETE", "/backend-api/pins/feature/alpha", "pins_item"),
        (
            "GET",
            "/backend-api/record/settings/preferences",
            "record_settings_preferences",
        ),
        (
            "PATCH",
            "/backend-api/record/settings/preferences",
            "record_settings_preferences",
        ),
        ("GET", "/backend-api/record/notes", "record_notes"),
        (
            "POST",
            "/backend-api/record/hosted-meetings",
            "record_hosted_meetings",
        ),
        (
            "POST",
            "/backend-api/conversation/voice/status",
            "conversation_voice_status",
        ),
        ("GET", "/backend-api/tbo/tbo_1/computers", "tbo_computers"),
        (
            "GET",
            "/backend-api/tbo/onboarding/connections",
            "tbo_onboarding_connections",
        ),
        (
            "GET",
            "/backend-api/accounts/restrictions/notice",
            "accounts_restrictions_notice",
        ),
        (
            "GET",
            "/backend-api/accounts/warnings/notice",
            "accounts_warnings_notice",
        ),
        (
            "POST",
            "/backend-api/accounts/sessions/revoke",
            "accounts_sessions_revoke",
        ),
        (
            "POST",
            "/backend-api/accounts/logout_all",
            "accounts_logout_all",
        ),
        (
            "POST",
            "/backend-api/trusted_devices/revoke",
            "trusted_devices_revoke",
        ),
        (
            "GET",
            "/backend-api/wham/settings/configs/user-preferences",
            "wham_user_preferences",
        ),
    ];
    for (method, path, id) in table {
        assert_eq!(matched_id(&m, method, path), id, "{method} {path}");
    }
    for (method, path, id) in [
        (
            "GET",
            "/backend-api/accounts/data_usage_for_training",
            "accounts_data_usage_for_training",
        ),
        (
            "POST",
            "/backend-api/accounts/trusted_devices/revoke",
            "accounts_trusted_devices_revoke",
        ),
        (
            "POST",
            "/backend-api/client_applications/app_1/permissions/revoke",
            "client_application_permissions_revoke",
        ),
    ] {
        assert_eq!(matched_id(&m, method, path), id, "{method} {path}");
    }
    let plugin = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me";
    for (method, suffix, id) in [
        ("GET", "/skills/alpha", "ps_plugins_skills"),
        ("POST", "/skills/alpha/enable", "ps_plugins_skill_enable"),
        ("POST", "/skills/alpha/disable", "ps_plugins_skill_disable"),
    ] {
        let path = format!("{plugin}{suffix}");
        assert_eq!(matched_id(&m, method, &path), id, "{method} {path}");
    }
    // 既有路由顺序不受影响：技能子路径仍先于 /ps/plugins/{plugin_id} 命中。
    assert_eq!(matched_id(&m, "GET", plugin), "ps_plugins_detail");
    assert_eq!(
        matched_id(&m, "GET", "/backend-api/notifications/settings"),
        "notifications_settings"
    );
    assert_eq!(
        matched_id(&m, "GET", "/backend-api/accounts/sessions"),
        "accounts_sessions"
    );
    // 方法受限的写路由：GET 不应命中 POST 路由。
    for path in [
        "/backend-api/notifications/mark-read",
        "/backend-api/automations/save",
        "/backend-api/accounts/logout_all",
        "/backend-api/ps/plugins/p/skills/s/enable",
    ] {
        assert!(
            codexs_core::routes::match_route(&m.routes, "", "GET", path).is_none(),
            "GET {path} 不应命中"
        );
    }
}

#[tokio::test]
async fn notifications_center_shapes() {
    let (_dir, cfg, runtime) = setup("extra5-notifications");
    let counts = get(
        "notifications_center",
        &runtime,
        &cfg,
        "/backend-api/notifications/counts",
    )
    .await;
    assert_eq!(
        counts,
        json!({"unread_count": 0, "read_count": 0, "total_count": 0})
    );
    let grouped = get_q(
        "notifications_center",
        &runtime,
        &cfg,
        "/backend-api/notifications/grouped",
        "limit=20&group_join_requests=true",
    )
    .await;
    assert_eq!(grouped["items"], json!([]));
    assert_eq!(
        grouped["counts"],
        json!({"unread_count": 0, "read_count": 0, "total_count": 0})
    );
    assert!(grouped["next_cursor"].is_null());
    let body = r#"{"notification_ids":["n1","n2"]}"#;
    let marked = send(
        "notifications_center",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/notifications/mark-read",
        body,
    )
    .await;
    assert_eq!(marked, json!({}));
}

#[tokio::test]
async fn automations_crud_persists_to_state_file() {
    let (_dir, cfg, runtime) = setup("extra5-automations");
    let empty = get("automations", &runtime, &cfg, "/backend-api/automations").await;
    assert_eq!(empty, json!({"items": [], "cursor": null}));
    let body = concat!(
        r#"{"jawbone_id":null,"title":"每日简报","prompt":"总结昨天的提交","#,
        r#""schedule":"RRULE:FREQ=DAILY;BYHOUR=9","default_timezone":"Asia/Shanghai","#,
        r#""is_enabled":true,"email_enabled":false,"notifications_enabled":true,"emoji":"📌","#,
        r#""thread_mode":"new_chat","timing_mode":"flexible_schedule","model":null,"reasoning_effort":null}"#,
    );
    let created = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/save",
        body,
    )
    .await;
    assert_eq!(created["id"], "aut_0001");
    assert_eq!(created["title"], "每日简报");
    assert_eq!(created["schedule_components"]["frequency"], "daily");
    assert_eq!(created["executor"], "local");
    assert_eq!(created["is_enabled"], true);
    assert_eq!(created["next_run_times"], json!([]));
    assert_eq!(created["team_id"], Value::Null);
    let updated_at = created["updated_at"]
        .as_str()
        .expect("updated_at 应为字符串")
        .to_string();
    assert!(
        updated_at.ends_with('Z'),
        "updated_at 应为 UTC ISO：{updated_at}"
    );

    let listed = get("automations", &runtime, &cfg, "/backend-api/automations").await;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["items"][0]["id"], "aut_0001");
    assert!(listed["cursor"].is_null());
    let item = get(
        "automations",
        &runtime,
        &cfg,
        "/backend-api/automation/aut_0001",
    )
    .await;
    assert_eq!(item["id"], "aut_0001");
    assert_eq!(item["prompt"], "总结昨天的提交");

    let body = r#"{"jawbone_id":"aut_0001","is_enabled":false}"#;
    let paused = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/set_status",
        body,
    )
    .await;
    assert_eq!(paused["id"], "aut_0001");
    assert_eq!(paused["is_enabled"], false);
    let paused_at = paused["updated_at"]
        .as_str()
        .expect("updated_at")
        .to_string();
    assert!(paused_at > updated_at, "状态切换应推进 updated_at");

    // 更新既有任务：id 不变、updated_at 继续推进、未提交字段沿用旧值。
    let body = concat!(
        r#"{"jawbone_id":"aut_0001","title":"每日简报 v2","prompt":"总结昨天的提交与评审","#,
        r#""schedule":"RRULE:FREQ=WEEKLY;BYDAY=MO","default_timezone":"Asia/Shanghai","is_enabled":true}"#,
    );
    let edited = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/save",
        body,
    )
    .await;
    assert_eq!(edited["id"], "aut_0001");
    assert_eq!(edited["title"], "每日简报 v2");
    assert_eq!(edited["schedule_components"]["frequency"], "weekly");
    assert_eq!(edited["emoji"], "📌", "body 未给的字段应沿用旧值");
    assert!(edited["updated_at"].as_str().unwrap() > paused_at.as_str());

    let body = r#"{"cursor":null,"scope":"all"}"#;
    let queried = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/query",
        body,
    )
    .await;
    assert_eq!(queried["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(queried["items"][0]["title"], "每日简报 v2");
    assert!(queried["cursor"].is_null());

    let state =
        std::fs::read_to_string(cfg.data.dir.join("fake_automations.json")).expect("应落盘");
    let state: Value = serde_json::from_str(&state).expect("落盘应为合法 JSON");
    assert_eq!(state["automations"].as_array().map(Vec::len), Some(1));

    let body = r#"{"automation_id":"aut_0001"}"#;
    let removed = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/remove",
        body,
    )
    .await;
    assert_eq!(removed, json!({}));
    let after = get("automations", &runtime, &cfg, "/backend-api/automations").await;
    assert_eq!(after["items"], json!([]));

    // 新建第二条：id 递增不复用（next_id 落盘）。
    let body = r#"{"jawbone_id":null,"title":"周报","prompt":"写周报","schedule":"","default_timezone":"UTC","is_enabled":true}"#;
    let second = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/save",
        body,
    )
    .await;
    assert_eq!(second["id"], "aut_0002");
    assert_eq!(second["schedule_components"]["frequency"], "custom");
}

#[tokio::test]
async fn automations_unknown_item_returns_404_and_policy_shape() {
    let (_dir, cfg, runtime) = setup("extra5-automations-404");
    let missing = call_raw(
        "automations",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/automation/aut_9999",
        "",
        "",
    )
    .await;
    let missing = missing.expect_err("未知任务应 404");
    assert_eq!(missing.status, 404);
    let body = r#"{"jawbone_id":"aut_9999","is_enabled":false}"#;
    let missing_status = call_raw(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/set_status",
        "",
        body,
    )
    .await;
    assert_eq!(
        missing_status.expect_err("未知任务切换状态应 404").status,
        404
    );

    let policy = get_q(
        "automations",
        &runtime,
        &cfg,
        "/backend-api/automations/schedule_policy",
        "service_account_id=&automation_id=aut_0001",
    )
    .await;
    assert_eq!(
        policy,
        json!({"minute_schedule_available": true, "max_iterations_per_hour": -1})
    );
    let run_on = send(
        "automations",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/automations/run-on",
        "{}",
    )
    .await;
    assert_eq!(run_on, json!({}));
}

#[tokio::test]
async fn pins_persist_and_filter_by_item_type() {
    let (_dir, cfg, runtime) = setup("extra5-pins");
    let pins = "/backend-api/pins";
    assert_eq!(
        get_q("pins", &runtime, &cfg, pins, "item_type=feature").await,
        json!([])
    );
    for (method, path) in [
        ("POST", "/backend-api/pins/feature/alpha"),
        ("POST", "/backend-api/pins/feature/alpha"),
        ("POST", "/backend-api/pins/feature/beta"),
        ("POST", "/backend-api/pins/other/gamma"),
    ] {
        let doc = send("pins", &runtime, &cfg, method, path, "").await;
        assert_eq!(doc, json!({"success": true}), "{method} {path}");
    }
    let features = get_q("pins", &runtime, &cfg, pins, "item_type=feature").await;
    let ids: Vec<&str> = features
        .as_array()
        .expect("GET /pins 应返回数组")
        .iter()
        .map(|pin| pin["item"]["id"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ids, vec!["alpha", "beta"]);
    assert_eq!(features[0]["item_type"], "feature");
    assert!(features[0]["pinned_at"].as_str().is_some());
    assert_eq!(
        get("pins", &runtime, &cfg, pins)
            .await
            .as_array()
            .map(Vec::len),
        Some(3)
    );

    let deleted = send(
        "pins",
        &runtime,
        &cfg,
        "DELETE",
        "/backend-api/pins/feature/alpha",
        "",
    )
    .await;
    assert_eq!(deleted, json!({"success": true}));
    let after = get_q("pins", &runtime, &cfg, pins, "item_type=feature").await;
    let ids: Vec<&str> = after
        .as_array()
        .unwrap()
        .iter()
        .map(|pin| pin["item"]["id"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ids, vec!["beta"]);
    let state = std::fs::read_to_string(cfg.data.dir.join("fake_pins.json")).expect("应落盘");
    let state: Value = serde_json::from_str(&state).expect("落盘应为合法 JSON");
    assert_eq!(state["pins"].as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn record_preferences_notes_hosted_meetings_and_voice_status() {
    let (_dir, cfg, runtime) = setup("extra5-record");
    let prefs_path = "/backend-api/record/settings/preferences";
    let prefs = get("record_voice", &runtime, &cfg, prefs_path).await;
    assert_eq!(
        prefs,
        json!({
            "configuredFeatureEnabled": true,
            "featureEnabled": true,
            "localRecordingDisabled": false,
            "dotJoinEligible": true,
            "dotListenEligible": true,
        })
    );
    let body = r#"{"featureEnabled":false}"#;
    let patched = send("record_voice", &runtime, &cfg, "PATCH", prefs_path, body).await;
    assert_eq!(patched["featureEnabled"], false);
    assert_eq!(
        patched["configuredFeatureEnabled"], false,
        "消费点校验 configuredFeatureEnabled === featureEnabled"
    );
    assert_eq!(
        get("record_voice", &runtime, &cfg, prefs_path).await["featureEnabled"],
        false
    );
    let body = r#"{"featureEnabled":true}"#;
    let reenabled = send("record_voice", &runtime, &cfg, "POST", prefs_path, body).await;
    assert_eq!(reenabled["configuredFeatureEnabled"], true);

    let notes = get_q(
        "record_voice",
        &runtime,
        &cfg,
        "/backend-api/record/notes",
        "limit=20&include_unsuccessful=true",
    )
    .await;
    assert_eq!(notes, json!({"notes": [], "nextCursor": null}));

    let body = r#"{"dot_id":"dot_1","root_thread_id":"thr_1","meeting_url":"https://meet.google.com/abc","consent":true}"#;
    let hosted = send(
        "record_voice",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/record/hosted-meetings",
        body,
    )
    .await;
    assert_eq!(hosted, json!({"session_id": "rec_0001", "state": "queued"}));
    let second = send(
        "record_voice",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/record/hosted-meetings",
        body,
    )
    .await;
    assert_eq!(second["session_id"], "rec_0002");
    let listed = get(
        "record_voice",
        &runtime,
        &cfg,
        "/backend-api/record/hosted-meetings",
    )
    .await;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(2));
    assert!(listed["next_cursor"].is_null());
    let state = std::fs::read_to_string(cfg.data.dir.join("fake_record.json")).expect("应落盘");
    let state: Value = serde_json::from_str(&state).expect("落盘应为合法 JSON");
    assert_eq!(state["hosted_meetings"].as_array().map(Vec::len), Some(2));

    let voice = "/backend-api/conversation/voice/status";
    let body = r#"{"voice_session_id":"vs_1","voice_status_request_id":"vsr_1"}"#;
    let doc = send("record_voice", &runtime, &cfg, "POST", voice, body).await;
    assert_eq!(doc["voice_status_request_id"], "vsr_1");
    let body = r#"{"voice_session_id":"vs_2"}"#;
    let fallback = send("record_voice", &runtime, &cfg, "POST", voice, body).await;
    assert_eq!(fallback["voice_status_request_id"], "vs_2");
}

#[tokio::test]
async fn tbo_computers_and_onboarding_connections() {
    let (_dir, cfg, runtime) = setup("extra5-tbo");
    let path = "/backend-api/tbo/tbo_1/computers";
    let computers = get_q(
        "tbo_onboarding",
        &runtime,
        &cfg,
        path,
        "expected_thread_id=thr_abc",
    )
    .await;
    assert_eq!(
        computers,
        json!({
            "thread_id": "thr_abc",
            "computers": [],
            "local_computer_access_disabled_by_admin": false,
        })
    );
    assert!(get("tbo_onboarding", &runtime, &cfg, path).await["thread_id"].is_null());
    let connections = get(
        "tbo_onboarding",
        &runtime,
        &cfg,
        "/backend-api/tbo/onboarding/connections",
    )
    .await;
    assert_eq!(
        connections,
        json!({
            "provider": null,
            "can_skip": true,
            "disclosure_markdown": null,
            "google_disclosure_markdown": null,
            "connectors": [],
        })
    );
}

#[tokio::test]
async fn ps_skill_detail_and_toggle_persist_state() {
    let (_dir, cfg, runtime) = setup("extra5-skill");
    let path = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/skills/alpha";
    let detail = get("ps_skill", &runtime, &cfg, path).await;
    assert_eq!(detail["plugin_id"], "plugin_connector_1p_write_like_me");
    assert_eq!(detail["name"], "alpha");
    assert_eq!(detail["status"], "ENABLED");
    assert_eq!(detail["enabled"], true);
    assert_eq!(detail["skill_md_contents"], "");
    assert_eq!(detail["included_files"], json!([]));
    assert_eq!(detail["permissions"]["can_read"], true);
    assert_eq!(detail["interface"]["display_name"], "alpha");

    let disable = format!("{path}/disable");
    let doc = send("ps_skill", &runtime, &cfg, "POST", &disable, "").await;
    assert_eq!(doc, json!({}));
    let after_disable = get("ps_skill", &runtime, &cfg, path).await;
    assert_eq!(after_disable["status"], "DISABLED");
    assert_eq!(after_disable["enabled"], false);
    let state =
        std::fs::read_to_string(cfg.data.dir.join("fake_skill_state.json")).expect("应落盘");
    let state: Value = serde_json::from_str(&state).expect("落盘应为合法 JSON");
    assert_eq!(
        state["disabled"],
        json!(["plugin_connector_1p_write_like_me/alpha"])
    );

    let enable = format!("{path}/enable");
    let doc = send("ps_skill", &runtime, &cfg, "POST", &enable, "").await;
    assert_eq!(doc, json!({}));
    let after_enable = get("ps_skill", &runtime, &cfg, path).await;
    assert_eq!(after_enable["status"], "ENABLED");
    assert_eq!(after_enable["enabled"], true);
}

#[tokio::test]
async fn configs_notices_and_session_revokes() {
    let (_dir, cfg, runtime) = setup("extra5-accounts");
    let configs = get(
        "wham_user_preferences_configs",
        &runtime,
        &cfg,
        "/backend-api/wham/settings/configs/user-preferences",
    )
    .await;
    assert_eq!(
        configs,
        json!({"configs": {}, "security_review_credits_available": false})
    );

    let path = "/backend-api/accounts/restrictions/notice";
    assert_eq!(
        get("accounts_notices", &runtime, &cfg, path).await,
        json!({"restriction": null})
    );
    let path = "/backend-api/accounts/warnings/notice";
    assert_eq!(
        get("accounts_notices", &runtime, &cfg, path).await,
        json!({"warning": null})
    );
    let path = "/backend-api/accounts/data_usage_for_training";
    assert_eq!(
        get("accounts_notices", &runtime, &cfg, path).await,
        json!({"data_usage_for_training": "permitted"})
    );

    for (path, body) in [
        (
            "/backend-api/accounts/sessions/revoke",
            r#"{"session_id":"s1"}"#,
        ),
        ("/backend-api/accounts/logout_all", "{}"),
        (
            "/backend-api/accounts/trusted_devices/revoke",
            r#"{"device_id_hash":"h1"}"#,
        ),
        (
            "/backend-api/trusted_devices/revoke",
            r#"{"device_id_hash":"h1"}"#,
        ),
        (
            "/backend-api/client_applications/app_1/permissions/revoke",
            r#"{"target":"files"}"#,
        ),
    ] {
        let doc = send(
            "accounts_sessions_revoke",
            &runtime,
            &cfg,
            "POST",
            path,
            body,
        )
        .await;
        assert_eq!(doc, json!({}), "{path}");
    }
}

#[tokio::test]
async fn dispatch_falls_back_to_handlers_extra() {
    let (_dir, cfg, runtime) = setup("extra5-fallback");
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "GET",
        path: "/backend-api/checkout_pricing_config/configs/US",
        query: "",
        headers: &headers,
        body: b"",
    };
    let outcome = handlers::dispatch("pricing_config", &ctx)
        .await
        .expect("handlers_extra 的 handler 仍应可达");
    assert!(outcome.is_ok(), "pricing_config 应返回 200");
    assert!(handlers::dispatch("no_such_handler", &ctx).await.is_none());
}

#[path = "handlers_extra5_pins_tests.rs"]
mod pins_tests;
