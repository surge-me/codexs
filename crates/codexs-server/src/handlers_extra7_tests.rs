//! handlers_extra7 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。
//!
//! 覆盖 TASK-208：P2 批次与 TASK-205 自报欠账（通知已读、录制会议/笔记删除/议程、定时任务运行、
//! 技能开关联动、浏览器设置落盘、远程控制、导入记忆、工作区管理最小面、实时语音 calls 兜底）。

use codexs_core::config::CodexsConfig;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::handlers_extra4_tests::{manifest, matched_id, setup};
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
) -> Value {
    let response = dispatch_raw(name, runtime, cfg, method, path, body)
        .await
        .unwrap_or_else(|e| panic!("{method} {path} 返回错误：{}", e.detail));
    assert_eq!(response.status, 200, "{method} {path}");
    serde_json::from_slice(&response.body)
        .unwrap_or_else(|e| panic!("{method} {path} 响应不是 JSON：{e}"))
}

async fn get(name: &str, runtime: &RuntimeData, cfg: &CodexsConfig, path: &str) -> Value {
    send(name, runtime, cfg, "GET", path, "").await
}

fn read_state(cfg: &CodexsConfig, name: &str) -> Value {
    let path = cfg.data.dir.join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

#[rustfmt::skip]
const ROUTES: &[(&str, &str, &str)] = &[
    ("POST", "/backend-api/notifications/groups/workspace_join_requests/read", "notifications_group_read"),
    ("POST", "/backend-api/notifications/pages/page_1/read", "notifications_page_read"),
    ("POST", "/backend-api/notifications/conversation/c_1/claim_seeded", "notifications_conversation_claim_seeded"),
    ("DELETE", "/backend-api/notifications/subscription/deregister", "notifications_subscription_deregister"),
    ("POST", "/backend-api/notifications/n_1/read", "notifications_item_read"),
    ("POST", "/backend-api/pages/mentions/inbox/n_1/read", "pages_mentions_inbox_read"),
    ("GET", "/backend-api/record/hosted-meetings/active", "record_hosted_meetings_active"),
    ("GET", "/backend-api/record/hosted-meetings/rec_0001", "record_hosted_meeting_item"),
    ("POST", "/backend-api/record/hosted-meetings/rec_0001/cancel", "record_hosted_meeting_cancel"),
    ("DELETE", "/backend-api/record/notes/note_1", "record_note_item"),
    ("GET", "/backend-api/record/calendar/agenda", "record_calendar_agenda"),
    ("POST", "/backend-api/automation/aut_0001/run", "automation_run"),
    ("GET", "/backend-api/automation/aut_0001/run/key_1", "automation_run_status"),
    ("GET", "/backend-api/automation/aut_0001/runs", "automation_runs"),
    ("GET", "/backend-api/automation/aut_0001/runs/latest", "automation_runs_latest"),
    ("GET", "/backend-api/automation/aut_0001/runs/run_0001", "automation_run_item"),
    ("POST", "/backend-api/automation/aut_0001/runs/run_0001/read", "automation_run_read"),
    ("GET", "/backend-api/automation/aut_0001/execution_threads", "automation_execution_threads"),
    ("GET", "/backend-api/automation/aut_0001/latest_backing_run", "automation_latest_backing_run"),
    ("POST", "/backend-api/automations/generate_creation_prompt", "automations_generate_creation_prompt"),
    ("GET", "/backend-api/wham/memories/import", "wham_memories_import"),
    ("GET", "/backend-api/accounts/acc_1/users", "workspace_users"),
    ("GET", "/backend-api/accounts/acc_1/users/owner_count", "workspace_users_owner_count"),
    ("GET", "/backend-api/accounts/acc_1/users/seat_type_counts", "workspace_users_seat_type_counts"),
    ("PATCH", "/backend-api/accounts/acc_1/users/u_1", "workspace_user_item"),
    ("GET", "/backend-api/accounts/acc_1/users/u_1", "workspace_user_item"),
    ("PATCH", "/backend-api/accounts/acc_1/users/u_1/onboarding_answers", "workspace_user_onboarding_answers"),
    ("GET", "/backend-api/accounts/acc_1/users/u_1/onboarding_information", "workspace_user_onboarding_information"),
    ("POST", "/backend-api/accounts/acc_1/users/u_1/seat/update", "workspace_user_seat_update"),
    ("GET", "/backend-api/accounts/acc_1/invites", "workspace_invites"),
    ("POST", "/backend-api/accounts/acc_1/invites", "workspace_invites"),
    ("GET", "/backend-api/accounts/acc_1/invites/request", "workspace_invites_request"),
    ("POST", "/backend-api/accounts/acc_1/invites/request", "workspace_invites_request"),
    ("POST", "/backend-api/accounts/acc_1/invites/accept_all_requests", "workspace_invites_accept_all_requests"),
    ("PATCH", "/backend-api/accounts/acc_1/invites/inv_1", "workspace_invite_item"),
    ("POST", "/backend-api/accounts/acc_1/invites/inv_1/resend", "workspace_invite_resend"),
    ("GET", "/backend-api/accounts/acc_1/teams", "workspace_teams"),
    ("POST", "/backend-api/accounts/acc_1/teams", "workspace_teams"),
    ("GET", "/backend-api/accounts/acc_1/teams/avatars", "workspace_teams_avatars"),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1", "workspace_team_item"),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/activities", "workspace_team_activities"),
    ("POST", "/backend-api/accounts/acc_1/teams/t_1/dots", "workspace_team_dots"),
    ("POST", "/backend-api/accounts/acc_1/teams/t_1/join", "workspace_team_join"),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/members", "workspace_team_members"),
    ("POST", "/backend-api/accounts/acc_1/teams/t_1/members/batch", "workspace_team_members_batch"),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/sites", "workspace_team_sites"),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/spaces", "workspace_team_spaces"),
    ("GET", "/backend-api/accounts/acc_1/workspace_policy", "workspace_policy"),
    ("POST", "/backend-api/accounts/acc_1/workspace_policy/acknowledge", "workspace_policy_acknowledge"),
];

/// 具体路径必须先于参数路由命中（左先于右）。
#[rustfmt::skip]
const ORDER: &[(&str, &str)] = &[
    ("record_hosted_meetings_active", "record_hosted_meeting_item"),
    ("automation_runs_latest", "automation_run_item"),
    ("workspace_users_owner_count", "workspace_user_item"),
    ("workspace_users_seat_type_counts", "workspace_user_item"),
    ("workspace_invites_request", "workspace_invite_item"),
    ("workspace_invites_accept_all_requests", "workspace_invite_item"),
    ("workspace_teams_avatars", "workspace_team_item"),
    ("workspace_policy_acknowledge", "workspace_policy"),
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
    // 既有路由不被新子路径遮蔽。
    for (method, path, expected) in [
        ("GET", "/backend-api/record/notes", "record_notes"),
        (
            "POST",
            "/backend-api/record/hosted-meetings",
            "record_hosted_meetings",
        ),
        (
            "GET",
            "/backend-api/record/settings/preferences",
            "record_settings_preferences",
        ),
        ("GET", "/backend-api/automation/aut_0001", "automation_item"),
        ("POST", "/backend-api/automations/save", "automations_save"),
        (
            "GET",
            "/backend-api/notifications/counts",
            "notifications_counts",
        ),
        (
            "GET",
            "/backend-api/notifications/settings",
            "notifications_settings",
        ),
        (
            "GET",
            "/backend-api/wham/remote/control/clients",
            "wham_remote_control",
        ),
        (
            "PATCH",
            "/backend-api/wham/browser/settings",
            "wham_browser_settings",
        ),
        (
            "GET",
            "/backend-api/wham/remote/control/mfa_requirement",
            "wham_remote_control",
        ),
    ] {
        assert_eq!(matched_id(&m, method, path), expected, "{method} {path}");
    }
}

#[tokio::test]
async fn notifications_read_returns_empty_success_body() {
    let (_dir, cfg, runtime) = setup("extra7-notify-read");
    for (method, path) in [
        ("POST", "/backend-api/notifications/n_1/read"),
        (
            "POST",
            "/backend-api/notifications/groups/workspace_join_requests/read",
        ),
        ("POST", "/backend-api/notifications/pages/page_1/read"),
        (
            "POST",
            "/backend-api/notifications/conversation/c_1/claim_seeded",
        ),
        (
            "DELETE",
            "/backend-api/notifications/subscription/deregister",
        ),
        ("POST", "/backend-api/pages/mentions/inbox/n_1/read"),
    ] {
        let body = send("notifications_read", &runtime, &cfg, method, path, "{}").await;
        assert_eq!(body, json!({}), "{method} {path}");
    }
}

#[tokio::test]
async fn record_extensions_cover_hosted_meetings_agenda_and_note_delete() {
    let (_dir, cfg, runtime) = setup("extra7-record");
    let (r, c) = (&runtime, &cfg);
    let call = |method: &'static str, path: &'static str, body: &'static str| {
        let (c, r) = (c, r);
        async move { send("record_voice", r, c, method, path, body).await }
    };
    let active = call("GET", "/backend-api/record/hosted-meetings/active", "").await;
    assert_eq!(active, json!({"items": [], "next_cursor": null}));

    let agenda = call("GET", "/backend-api/record/calendar/agenda", "").await;
    assert!(
        agenda["generatedAt"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    );
    let mut rest = agenda.clone();
    rest.as_object_mut().unwrap().remove("generatedAt");
    let want = json!({"events": [], "incomplete": false, "truncated": false, "stale": false, "nextCursor": null});
    assert_eq!(rest, want);

    // 未知会话：404 + 顶层 detail（webview 按 diagnosticError.detail 识别）。
    let path = "/backend-api/record/hosted-meetings/rec_9999";
    let missing = dispatch_raw("record_voice", r, c, "GET", path, "").await;
    let missing = missing.expect("应返回 404 响应体");
    assert_eq!(missing.status, 404);
    let body: Value = serde_json::from_slice(&missing.body).unwrap();
    assert_eq!(body, json!({"detail": "Hosted invitation not found"}));

    // 先用 extra5 的 POST 建会话，再查详情与取消。
    let created_body = r#"{"meeting_url":"https://meet.google.com/abc-defg-hij","dot_id":"dot_1"}"#;
    let created = call("POST", "/backend-api/record/hosted-meetings", created_body).await;
    assert_eq!(
        created,
        json!({"session_id": "rec_0001", "state": "queued"})
    );
    let detail = call("GET", "/backend-api/record/hosted-meetings/rec_0001", "").await;
    assert_eq!(detail["session_id"], "rec_0001");
    assert_eq!(detail["state"], "queued");
    assert_eq!(detail["meeting_resource"], Value::Null);
    assert_eq!(detail["cancel_requested_at"], Value::Null);

    let cancel = "/backend-api/record/hosted-meetings/rec_0001/cancel";
    let cancelled = call("POST", cancel, "{}").await;
    assert_eq!(cancelled["session_id"], "rec_0001");
    assert_eq!(cancelled["state"], "complete");
    assert!(cancelled["cancel_requested_at"].as_str().is_some());
    let after = call("GET", "/backend-api/record/hosted-meetings/rec_0001", "").await;
    assert_eq!(after["state"], "complete");
    assert_eq!(
        after["cancel_requested_at"],
        cancelled["cancel_requested_at"]
    );
    // 未知会话取消：仍回显 session_id（消费点校验 `a.session_id !== n`）。
    let unknown = call(
        "POST",
        "/backend-api/record/hosted-meetings/rec_404/cancel",
        "{}",
    )
    .await;
    assert_eq!(unknown["session_id"], "rec_404");
    assert_eq!(unknown["state"], "complete");

    // 删除笔记：回 {} 且 note_id 落盘 fake_record.json（重复删除不重复记）。
    let deleted = call("DELETE", "/backend-api/record/notes/note_1", "").await;
    assert_eq!(deleted, json!({}));
    let again = call("DELETE", "/backend-api/record/notes/note_1", "").await;
    assert_eq!(again, json!({}));
    let state = read_state(c, "fake_record.json");
    assert_eq!(state["deleted_note_ids"], json!(["note_1"]));
    assert_eq!(state["hosted_meetings"][0]["state"], "complete");

    // 非新子路径回落 extra5。
    let notes = call("GET", "/backend-api/record/notes", "").await;
    assert_eq!(notes, json!({"notes": [], "nextCursor": null}));
    let prefs = call("GET", "/backend-api/record/settings/preferences", "").await;
    assert_eq!(prefs["featureEnabled"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn record_writes_share_one_lock_across_extra5_and_extra7() {
    use std::sync::Arc;

    let (_dir, cfg, runtime) = setup("extra7-record-lock");
    let cfg = Arc::new(cfg);
    let runtime = Arc::new(runtime);

    // extra5 先建一条会议记录（rec_0001），供 extra7 的 cancel 命中。
    let created = send(
        "record_voice",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/record/hosted-meetings",
        r#"{"meeting_url":"https://meet.example/rec"}"#,
    )
    .await;
    assert_eq!(created["session_id"], "rec_0001");

    let rounds = 8;
    for round in 0..rounds {
        let barrier = Arc::new(tokio::sync::Barrier::new(4));
        let jobs = [
            (
                "POST",
                "/backend-api/record/hosted-meetings".to_string(),
                format!(r#"{{"meeting_url":"https://meet.example/{round}"}}"#),
            ),
            (
                "POST",
                "/backend-api/record/hosted-meetings/rec_0001/cancel".to_string(),
                "{}".to_string(),
            ),
            (
                "DELETE",
                format!("/backend-api/record/notes/note_{round}"),
                String::new(),
            ),
            (
                "PATCH",
                "/backend-api/record/settings/preferences".to_string(),
                format!(
                    r#"{{"featureEnabled":true,"dotJoinEligible":{}}}"#,
                    round % 2 == 0
                ),
            ),
        ];
        let mut handles = Vec::new();
        for (method, path, body) in jobs {
            let barrier = barrier.clone();
            let runtime = runtime.clone();
            let cfg = cfg.clone();
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                let headers = HeaderMap::new();
                let ctx = HandlerCtx {
                    runtime: runtime.as_ref(),
                    config: cfg.as_ref(),
                    method,
                    path: &path,
                    query: "",
                    headers: &headers,
                    body: body.as_bytes(),
                };
                let outcome = handlers::dispatch("record_voice", &ctx)
                    .await
                    .expect("handler 未注册");
                let response = outcome.expect("并发 record 写不应返回错误");
                assert_eq!(response.status, 200, "{method} {path}");
            }));
        }
        for handle in handles {
            handle.await.expect("任务不应 panic");
        }
    }

    let doc = read_state(&cfg, "fake_record.json");
    let meetings = doc["hosted_meetings"]
        .as_array()
        .expect("hosted_meetings 应为数组");
    assert_eq!(
        meetings.len(),
        1 + rounds,
        "extra5 新增会议不应被 extra7 覆盖"
    );
    assert!(
        meetings
            .iter()
            .any(|item| item["session_id"] == "rec_0001" && item["state"] == "complete"),
        "extra7 的 cancel 结果不应被 extra5 覆盖"
    );
    let deleted = doc["deleted_note_ids"]
        .as_array()
        .expect("deleted_note_ids 应为数组");
    assert_eq!(deleted.len(), rounds, "extra7 删除笔记不应丢");
    assert_eq!(
        doc["preferences"]["featureEnabled"], true,
        "extra5 偏好写不应丢"
    );
}

#[tokio::test]
async fn automation_runs_flow_persists_and_shapes() {
    let (_dir, cfg, runtime) = setup("extra7-runs");
    let (r, c) = (&runtime, &cfg);
    let base = "/backend-api/automation/aut_0001";
    let runs_path = format!("{base}/runs");
    let latest_path = format!("{base}/runs/latest");
    let run_path = format!("{base}/runs/run_0001");
    let run = |method: &'static str, path: &str, body: &'static str| {
        let (c, r, path) = (c, r, path.to_string());
        async move { send("automation_runs", r, c, method, &path, body).await }
    };
    let listed = get("automation_runs", r, c, &runs_path).await;
    assert_eq!(listed, json!({"runs": [], "cursor": null}));
    let latest = get("automation_runs", r, c, &latest_path).await;
    assert_eq!(latest, json!({"latest_update": null, "last_run": null}));

    let started = run(
        "POST",
        &format!("{base}/run"),
        r#"{"idempotency_key":"key_1"}"#,
    )
    .await;
    assert_eq!(
        started,
        json!({"run_id": "run_0001", "history_run_id": "run_0001"})
    );
    let status = run("GET", &format!("{base}/run/key_1"), "").await;
    assert_eq!(status, json!("completed"));

    let listed = get("automation_runs", r, c, &runs_path).await;
    let items = listed["runs"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "run_0001");
    assert_eq!(items[0]["automation_id"], "aut_0001");
    assert_eq!(items[0]["status"], "completed");
    assert_eq!(items[0]["chat_ref"], Value::Null);
    assert_eq!(items[0]["is_unread"], false);
    assert!(items[0]["started_at"].as_str().is_some());
    assert_eq!(listed["cursor"], Value::Null);

    let latest = get("automation_runs", r, c, &latest_path).await;
    assert_eq!(latest["latest_update"], Value::Null);
    assert_eq!(latest["last_run"]["id"], "run_0001");
    let item = get("automation_runs", r, c, &run_path).await;
    assert_eq!(item["run"]["id"], "run_0001");
    assert_eq!(item["run"]["status"], "completed");
    assert_eq!(item["latest_update"], Value::Null);
    assert_eq!(item["metadata"]["automation_requires_user_action"], false);
    let missing_path = format!("{base}/runs/run_9999");
    let missing = dispatch_raw("automation_runs", r, c, "GET", &missing_path, "");
    assert_eq!(missing.await.unwrap_err().status, 404);

    let read = run(
        "POST",
        &format!("{base}/runs/run_0001/read"),
        r#"{"read_at":"x"}"#,
    )
    .await;
    assert_eq!(read, json!({}));
    let threads = get(
        "automation_runs",
        r,
        c,
        &format!("{base}/execution_threads"),
    )
    .await;
    assert_eq!(
        threads,
        json!({"threads": [], "cursor": null, "has_more": false})
    );
    let backing = get(
        "automation_runs",
        r,
        c,
        &format!("{base}/latest_backing_run"),
    )
    .await;
    assert_eq!(
        backing,
        json!({"latest_update": null, "last_backing_run": null})
    );

    // 其它任务的运行列表不受影响；第二次运行编号递增并落盘。
    let other = get(
        "automation_runs",
        r,
        c,
        "/backend-api/automation/aut_0002/runs",
    )
    .await;
    assert_eq!(other, json!({"runs": [], "cursor": null}));
    let second = run(
        "POST",
        &format!("{base}/run"),
        r#"{"idempotency_key":"key_2"}"#,
    )
    .await;
    assert_eq!(second["run_id"], "run_0002");
    let state = read_state(c, "fake_automation_runs.json");
    assert_eq!(state["runs"].as_array().map(Vec::len), Some(2));
    assert_eq!(state["next_id"], 3);
    let listed = get("automation_runs", r, c, &runs_path).await;
    assert_eq!(listed["runs"][0]["id"], "run_0002");

    let prompt_path = "/backend-api/automations/generate_creation_prompt";
    for (body, expected) in [
        (
            r#"{"title":"Weekly","prompt":"Summarize the week"}"#,
            "Summarize the week",
        ),
        (r#"{"title":"Weekly"}"#, "Weekly"),
    ] {
        let prompt = run("POST", prompt_path, body).await;
        assert_eq!(prompt, json!({"prompt": expected}));
    }
}

#[tokio::test]
async fn browser_settings_persist_preferences_rules_and_revision() {
    let (_dir, cfg, runtime) = setup("extra7-browser");
    let path = "/backend-api/wham/browser/settings";
    let initial = get("wham_browser_settings", &runtime, &cfg, path).await;
    assert_eq!(initial["revision"], 1);
    assert_eq!(initial["preferences"]["webmcp_enabled"], true);
    assert_eq!(
        initial["preferences"]["history_approval_mode"],
        "always_ask"
    );
    assert_eq!(initial["rules"], json!({}));

    let prefs_body = concat!(
        r#"{"expected_revision":1,"preferences":{"history_approval_mode":"never_ask","#,
        r#""webmcp_enabled":false,"unknown_key":true}}"#
    );
    let patched = send(
        "wham_browser_settings",
        &runtime,
        &cfg,
        "PATCH",
        path,
        prefs_body,
    )
    .await;
    assert_eq!(patched["revision"], 2);
    assert_eq!(patched["preferences"]["history_approval_mode"], "never_ask");
    assert_eq!(patched["preferences"]["webmcp_enabled"], false);
    assert_eq!(patched["preferences"]["approval_mode"], "always_ask");
    assert!(patched["preferences"].get("unknown_key").is_none());
    assert_eq!(patched["rules"], json!({}));

    let rules_body = concat!(
        r#"{"expected_revision":2,"rule_updates":[{"resource":"origin","pattern":"https://example.com","#,
        r#""decision":"allow"},{"resource":"download","pattern":"https://files.example.com","decision":"deny"}]}"#
    );
    let with_rule = send(
        "wham_browser_settings",
        &runtime,
        &cfg,
        "PATCH",
        path,
        rules_body,
    )
    .await;
    assert_eq!(with_rule["revision"], 3);
    assert_eq!(with_rule["rules"]["origin"]["https://example.com"], "allow");
    assert_eq!(
        with_rule["rules"]["download"]["https://files.example.com"],
        "deny"
    );

    let clear_body = concat!(
        r#"{"expected_revision":3,"rule_updates":[{"resource":"origin","#,
        r#""pattern":"https://example.com","decision":null}]}"#
    );
    let cleared = send(
        "wham_browser_settings",
        &runtime,
        &cfg,
        "PATCH",
        path,
        clear_body,
    )
    .await;
    assert_eq!(cleared["revision"], 4);
    assert!(cleared["rules"].get("origin").is_none());
    assert_eq!(
        cleared["rules"]["download"]["https://files.example.com"],
        "deny"
    );

    let reloaded = get("wham_browser_settings", &runtime, &cfg, path).await;
    assert_eq!(reloaded["revision"], 4);
    assert_eq!(
        reloaded["preferences"]["history_approval_mode"],
        "never_ask"
    );
    assert_eq!(
        read_state(&cfg, "fake_browser_settings.json")["revision"],
        4
    );
}

#[tokio::test]
async fn remote_control_returns_mfa_requirement_items_and_pair() {
    let (_dir, cfg, runtime) = setup("extra7-remote");
    let base = "/backend-api/wham/remote/control";
    let mfa = get(
        "wham_remote_control",
        &runtime,
        &cfg,
        &format!("{base}/mfa_requirement"),
    )
    .await;
    assert_eq!(mfa, json!({"requirement": "not_required"}));
    let clients = get(
        "wham_remote_control",
        &runtime,
        &cfg,
        &format!("{base}/clients"),
    )
    .await;
    assert_eq!(clients, json!({"items": [], "cursor": null}));
    let path = format!("{base}/clients/client_1");
    let removed = send("wham_remote_control", &runtime, &cfg, "DELETE", &path, "").await;
    assert_eq!(removed, json!({}));
    let pair = format!("{base}/client/pair");
    let body = r#"{"client_id":"client_1","pairing_code":"12345678"}"#;
    let paired = send("wham_remote_control", &runtime, &cfg, "POST", &pair, body).await;
    assert_eq!(paired, json!({"environment_id": "env_local_1"}));
    let refresh = format!("{base}/refresh");
    let refreshed = send("wham_remote_control", &runtime, &cfg, "POST", &refresh, "").await;
    assert_eq!(refreshed, json!({}));
}

#[tokio::test]
async fn voice_calls_returns_503_when_voice_unconfigured() {
    let (_dir, cfg, runtime) = setup("extra7-voice");
    let calls_path = "/backend-api/wham/realtime/calls";
    let calls = dispatch_raw("voice_proxy", &runtime, &cfg, "POST", calls_path, "{}").await;
    let err = calls.expect_err("未配置 voice 时 calls 应 503");
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("voice.base_url"));
    // `/realtime/v1/voice/connections` 同样 503 提示。
    let conn = "/realtime/v1/voice/connections";
    let connections = dispatch_raw("voice_proxy", &runtime, &cfg, "GET", conn, "").await;
    let err = connections.expect_err("未配置 voice 时应 503");
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("voice.base_url"));
}

#[tokio::test]
async fn skill_toggle_links_plugin_raw_disabled_skill_names() {
    let (_dir, cfg, runtime) = setup("extra7-skills");
    let skill_state = cfg.data.dir.join("fake_skill_state.json");
    let state = concat!(
        r#"{"disabled":["plugin_connector_1p_write_like_me/write_like_me","#,
        r#""plugin_asdk_app_695bfc98071c8191bac7bc479aa27de7/box_skill"]}"#
    );
    std::fs::write(&skill_state, state).unwrap();
    let write_like_me = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me";
    let detail = get("plugin_detail", &runtime, &cfg, write_like_me).await;
    assert_eq!(detail["disabled_skill_names"], json!(["write_like_me"]));
    let canon_path = "/backend-api/ps/plugins/canonical-app/connector_openai_write_like_me";
    let canon = get("plugin_canonical_app", &runtime, &cfg, canon_path).await;
    assert_eq!(
        canon["plugin"]["disabled_skill_names"],
        json!(["write_like_me"])
    );
    let box_path = "/backend-api/ps/plugins/plugin_asdk_app_695bfc98071c8191bac7bc479aa27de7";
    let builtin = get("ps_plugin_detail", &runtime, &cfg, box_path).await;
    assert_eq!(builtin["disabled_skill_names"], json!(["box_skill"]));
    let other = get(
        "plugin_detail",
        &runtime,
        &cfg,
        "/backend-api/ps/plugins/plugin_other",
    )
    .await;
    assert_eq!(other["plugin"]["disabled_skill_names"], json!([]));

    // 经 ps_skill 开/关技能后，插件 raw 立即联动。
    let enable = format!("{write_like_me}/skills/write_like_me/enable");
    let disable = format!("{write_like_me}/skills/write_like_me/disable");
    let _ = send("ps_skill", &runtime, &cfg, "POST", &enable, "{}").await;
    let enabled = get("plugin_detail", &runtime, &cfg, write_like_me).await;
    assert_eq!(enabled["disabled_skill_names"], json!([]));
    let _ = send("ps_skill", &runtime, &cfg, "POST", &disable, "{}").await;
    let disabled = get("plugin_detail", &runtime, &cfg, write_like_me).await;
    assert_eq!(disabled["disabled_skill_names"], json!(["write_like_me"]));
}

#[rustfmt::skip]
const WORKSPACE_SHAPES: &[(&str, &str, &str, &str)] = &[
    ("GET", "/backend-api/accounts/acc_1/users", "", r#"{"items":[],"total":0,"has_more":false}"#),
    ("GET", "/backend-api/accounts/acc_1/users/owner_count", "", r#"{"total_count":0}"#),
    ("GET", "/backend-api/accounts/acc_1/users/seat_type_counts", "", r#"{"seat_type_counts":{"default":0,"prolite":0,"usage_based":0}}"#),
    ("PATCH", "/backend-api/accounts/acc_1/users/u_1", "{}", r#"{"success":true}"#),
    ("DELETE", "/backend-api/accounts/acc_1/users/u_1", "", r#"{"success":true}"#),
    ("GET", "/backend-api/accounts/acc_1/users/u_1/onboarding_information", "", r#"{"role":"","departments":[]}"#),
    ("PATCH", "/backend-api/accounts/acc_1/users/u_1/onboarding_answers", "{}", r#"{}"#),
    ("POST", "/backend-api/accounts/acc_1/users/u_1/seat/update", "{}", r#"{"success":true}"#),
    ("GET", "/backend-api/accounts/acc_1/invites", "", r#"{"items":[],"total":0}"#),
    ("POST", "/backend-api/accounts/acc_1/invites", "{}", r#"{"invites":[]}"#),
    ("DELETE", "/backend-api/accounts/acc_1/invites", "{}", r#"{}"#),
    ("GET", "/backend-api/accounts/acc_1/invites/request", "", r#"{"items":[],"total":0}"#),
    ("POST", "/backend-api/accounts/acc_1/invites/request", "{}", r#"{"outcome":"requested"}"#),
    ("POST", "/backend-api/accounts/acc_1/invites/accept_all_requests", "", r#"{}"#),
    ("PATCH", "/backend-api/accounts/acc_1/invites/inv_1", "{}", r#"{"success":true}"#),
    ("POST", "/backend-api/accounts/acc_1/invites/inv_1/resend", "", r#"{"success":true}"#),
    ("GET", "/backend-api/accounts/acc_1/teams", "", r#"[]"#),
    ("GET", "/backend-api/accounts/acc_1/teams/avatars", "", r#"{"avatars":{}}"#),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/activities", "", r#"{"items":[],"cursor":null}"#),
    ("POST", "/backend-api/accounts/acc_1/teams/t_1/dots", r#"{"dot_id":"d1"}"#, r#"{}"#),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/members", "", r#"[]"#),
    ("PATCH", "/backend-api/accounts/acc_1/teams/t_1/members", "{}", r#"{}"#),
    ("POST", "/backend-api/accounts/acc_1/teams/t_1/members/batch", r#"{"members":[]}"#, r#"{}"#),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/sites", "", r#"{"items":[],"next_cursor":null}"#),
    ("GET", "/backend-api/accounts/acc_1/teams/t_1/spaces", "", r#"{"items":[],"next_cursor":null}"#),
    ("GET", "/backend-api/accounts/acc_1/workspace_policy", "", r#"{"workspace_policy":""}"#),
    ("GET", "/backend-api/accounts/acc_1/workspace_policy/acknowledge", "", r#"{"policy_hash":"","last_acknowledged_at":null}"#),
];

#[tokio::test]
async fn workspace_admin_returns_minimal_empty_structures() {
    let (_dir, cfg, runtime) = setup("extra7-workspace");
    for (method, path, body, expected) in WORKSPACE_SHAPES {
        let actual = send("workspace_admin", &runtime, &cfg, method, path, body).await;
        let want: Value = serde_json::from_str(expected).unwrap();
        assert_eq!(actual, want, "{method} {path}");
    }
    let acc = "/backend-api/accounts/acc_1";
    let user = get(
        "workspace_admin",
        &runtime,
        &cfg,
        &format!("{acc}/users/u_1"),
    )
    .await;
    assert_eq!(user["id"], "u_1");
    assert_eq!(user["role"], "account-owner");
    let team_body = r#"{"name":"Local Team"}"#;
    let teams_path = format!("{acc}/teams");
    let team = send(
        "workspace_admin",
        &runtime,
        &cfg,
        "POST",
        &teams_path,
        team_body,
    )
    .await;
    assert_eq!(team["id"], "team_local_1");
    assert_eq!(team["name"], "Local Team");
    let join_path = format!("{acc}/teams/t_9/join");
    let joined = send("workspace_admin", &runtime, &cfg, "POST", &join_path, "{}").await;
    assert_eq!(joined["id"], "t_9");
    let ack_path = format!("{acc}/workspace_policy/acknowledge");
    let ack_body = r#"{"policy_hash":"abc123"}"#;
    let ack = send(
        "workspace_admin",
        &runtime,
        &cfg,
        "POST",
        &ack_path,
        ack_body,
    )
    .await;
    assert_eq!(ack["policy_hash"], "abc123");
    assert!(ack["last_acknowledged_at"].as_str().is_some());
}

#[tokio::test]
async fn memories_import_returns_empty_list() {
    let (_dir, cfg, runtime) = setup("extra7-memories");
    let path = "/backend-api/wham/memories/import";
    let body = get("wham_memories_import", &runtime, &cfg, path).await;
    assert_eq!(body, json!({"memories": []}));
}

#[tokio::test]
async fn dispatch_chain_falls_back_to_extra6() {
    let (_dir, cfg, runtime) = setup("extra7-fallback");
    let path = "/backend-api/cyber_verification/status";
    let body = get("accounts_security", &runtime, &cfg, path).await;
    assert_eq!(body, json!({"tac1_enabled": false}));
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
    assert!(result.is_none(), "未知 handler 应返回 None");
}
