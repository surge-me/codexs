//! TASK-242 服务端增强设置测试：PATCH 挂钩同步、失败事件、admin 接口。
//!
//! 全部使用临时目录（`client.codex_home` 指向临时目录），不碰真实 `~/.codex` 与 `data/`。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use codexs_core::enhance::{BLOCK_BEGIN, CONTINUITY_BLOCK_BEGIN, agents_md_path, state_path};
use http::HeaderMap;
use http_body_util::BodyExt;
use serde_json::{Value, json};

use crate::enhance_admin;
use crate::enhance_hook;
use crate::router::handle_chatgpt;
use crate::state::{AppState, IncomingRequest, RuntimeData};
use crate::state_store::{
    EVENT_ENHANCE_FAILED, EVENT_ENHANCE_SYNCED, is_console_warn_event, is_file_warn_event,
    log_event,
};

const SETTINGS_USER_PATH: &str = "/backend-api/settings/user";
const ACCOUNT_USER_SETTING_PATH: &str = "/backend-api/settings/account_user_setting";
const USM_PATH: &str = "/backend-api/user_system_messages";

const ROUTES: &str = r#"
[[route]]
id = "settings_user"
method = "*"
path = "/backend-api/settings/user"
handler = "settings_user"

[[route]]
id = "settings_account_user_setting"
method = "*"
path = "/backend-api/settings/account_user_setting"
handler = "settings_account_user_setting"

[[route]]
id = "user_system_messages"
method = "*"
path = "/backend-api/user_system_messages"
handler = "user_system_messages"
"#;

const PLANS_TOML: &str = r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 604800
reset_after_seconds = 604800
"#;

const ACCOUNT_JSON: &str = r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-enhance-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn test_config(dir: &Path) -> CodexsConfig {
    CodexsConfig {
        server: ServerConfig {
            chatgpt_listen: "127.0.0.2:18443".to_string(),
            ab_listen: "127.0.0.1:18443".to_string(),
            admin_listen: "127.0.0.1:18787".to_string(),
            tls: TlsConfig {
                ca_cert: dir.join("ca.crt"),
                ca_key: dir.join("ca.key"),
                chatgpt_cert: dir.join("backend.crt"),
                chatgpt_key: dir.join("backend.key"),
                ab_cert: dir.join("server.crt"),
                ab_key: dir.join("server.key"),
                chatgpt_san: vec!["chatgpt.com".to_string()],
                ab_san: vec!["ab.chatgpt.com".to_string()],
                validity_days: 1,
            },
        },
        data: DataConfig {
            dir: dir.join("data"),
            account: dir.join("data/fake_account.json"),
            user_settings: dir.join("data/fake_user_settings.json"),
            services: dir.join("data/fake_services.json"),
            statsig_snapshot: dir.join("data/ab_initialize.json"),
        },
        routes: RoutesConfig {
            manifest: dir.join("routes.toml"),
            responses_dir: dir.join("responses"),
        },
        plans: PlansConfig {
            catalog: dir.join("plans.toml"),
        },
        unmodeled: UnmodeledConfig {
            mode: UnmodeledMode::Error,
            status: 404,
        },
        log: LogConfig {
            file: dir.join("logs/server.jsonl"),
            level: "info".to_string(),
        },
        client: ClientConfig {
            codex_home: dir.join("codex-home"),
            hosts_file: dir.join("hosts"),
            codex_exe: dir.join("codex"),
            official_codex_home: Default::default(),
        },
        upstream: Default::default(),
    }
}

fn build_state(
    tag: &str,
    user_settings: &str,
    personalization: Option<&str>,
) -> (TempDir, Arc<AppState>) {
    let dir = TempDir::new(tag);
    write(&dir.path().join("data/fake_account.json"), ACCOUNT_JSON);
    write(
        &dir.path().join("data/fake_user_settings.json"),
        user_settings,
    );
    write(&dir.path().join("data/fake_services.json"), "{}");
    write(
        &dir.path().join("data/ab_initialize.json"),
        r#"{"feature_gates":{}}"#,
    );
    write(&dir.path().join("plans.toml"), PLANS_TOML);
    write(&dir.path().join("routes.toml"), ROUTES);
    if let Some(text) = personalization {
        write(&dir.path().join("data/fake_personalization.json"), text);
    }
    let cfg = test_config(dir.path());
    let runtime = RuntimeData::load(&cfg).unwrap();
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

fn req_query(method: &str, path: &str, query: &str, body: &str) -> IncomingRequest {
    IncomingRequest {
        method: method.to_string(),
        host: "chatgpt.com".to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers: HeaderMap::new(),
        body: Bytes::from(body.to_string()),
    }
}

async fn body_json(resp: http::Response<http_body_util::Full<Bytes>>) -> Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn response_json(resp: axum::response::Response) -> (u16, Value) {
    let status = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

fn event_lines(state: &AppState) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(&state.config.log.file) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn events_named(state: &AppState, event: &str) -> Vec<Value> {
    event_lines(state)
        .into_iter()
        .filter(|entry| entry["event"] == event)
        .collect()
}

fn backups_in(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.bak-");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().starts_with(&prefix))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[tokio::test]
async fn patch_user_system_messages_syncs_agents_md_and_logs_events() {
    let (_dir, state) = build_state("usm", "{}", None);
    let agents = agents_md_path(&state.config);
    assert!(!agents.exists());

    let resp = handle_chatgpt(
        &state,
        req_query(
            "PATCH",
            USM_PATH,
            "",
            r#"{"personality_type_selection":"cynic","name_user_message":"小明"}"#,
        ),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let doc = body_json(resp).await;
    assert_eq!(doc["personality_type_selection"], "cynic");

    let first = fs::read_to_string(&agents).expect("应写入 AGENTS.md");
    assert!(first.starts_with(BLOCK_BEGIN), "{first}");
    assert!(first.contains("- 风格与语气：愤世嫉俗"), "{first}");
    assert!(first.contains("- 称呼：用户希望被称为「小明」"), "{first}");
    let synced = events_named(&state, EVENT_ENHANCE_SYNCED);
    assert_eq!(synced.len(), 1, "{synced:?}");
    assert_eq!(synced[0]["detail"], "target=AGENTS.md backup=无");

    // 改设置：替换并备份，事件带备份名。
    let resp = handle_chatgpt(
        &state,
        req_query(
            "PATCH",
            USM_PATH,
            "",
            r#"{"personality_type_selection":"robot"}"#,
        ),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let second = fs::read_to_string(&agents).unwrap();
    assert!(second.contains("- 风格与语气：机器人"), "{second}");
    assert!(!second.contains("愤世嫉俗"), "{second}");
    let backups = backups_in(&state.config.client.codex_home, "AGENTS.md");
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), first);
    let synced = events_named(&state, EVENT_ENHANCE_SYNCED);
    assert_eq!(synced.len(), 2, "{synced:?}");
    let detail = synced[1]["detail"].as_str().unwrap_or("");
    assert!(
        detail.starts_with("target=AGENTS.md backup=AGENTS.md.bak-"),
        "{detail}"
    );

    // 无变化：不再记同步事件。
    let resp = handle_chatgpt(
        &state,
        req_query(
            "PATCH",
            USM_PATH,
            "",
            r#"{"personality_type_selection":"robot"}"#,
        ),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert_eq!(events_named(&state, EVENT_ENHANCE_SYNCED).len(), 2);
    assert_eq!(
        backups_in(&state.config.client.codex_home, "AGENTS.md").len(),
        1
    );
}

#[tokio::test]
async fn account_user_setting_and_settings_user_response_presentation_sync() {
    let personalization = r#"{"enabled":true,"name_user_message":"小明"}"#;

    // settings/account_user_setting?feature=response_presentation&value={"mode":"standard"}
    let (_dir, state) = build_state("account-setting", "{}", Some(personalization));
    let query = "feature=response_presentation&value=%7B%22mode%22%3A%22standard%22%7D";
    let resp = handle_chatgpt(
        &state,
        req_query("PATCH", ACCOUNT_USER_SETTING_PATH, query, ""),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let content = fs::read_to_string(agents_md_path(&state.config)).expect("应写入 AGENTS.md");
    assert!(content.contains("可视化回答：标准"), "{content}");
    assert!(
        content.contains("- 称呼：用户希望被称为「小明」"),
        "{content}"
    );
    assert_eq!(events_named(&state, EVENT_ENHANCE_SYNCED).len(), 1);

    // settings/user PATCH response_presentation 字符串值同样触发同步。
    let (_dir2, state2) = build_state("settings-user", "{}", Some(personalization));
    let resp = handle_chatgpt(
        &state2,
        req_query(
            "PATCH",
            SETTINGS_USER_PATH,
            "",
            r#"{"response_presentation":"standard"}"#,
        ),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let content = fs::read_to_string(agents_md_path(&state2.config)).expect("应写入 AGENTS.md");
    assert!(content.contains("可视化回答：标准"), "{content}");
    assert_eq!(events_named(&state2, EVENT_ENHANCE_SYNCED).len(), 1);
}

#[tokio::test]
async fn sync_failure_logs_warn_event_and_keeps_http_200() {
    let (_dir, state) = build_state("fail", "{}", None);
    let agents = agents_md_path(&state.config);
    write(&agents, &format!("原文\n{BLOCK_BEGIN}\n"));

    let resp = handle_chatgpt(
        &state,
        req_query("PATCH", USM_PATH, "", r#"{"name_user_message":"小明"}"#),
    )
    .await;
    assert_eq!(resp.status(), 200, "同步失败不应影响 HTTP 200");
    let doc = body_json(resp).await;
    assert_eq!(doc["name_user_message"], "小明", "用户设置仍应保存并返回");
    assert_eq!(
        fs::read_to_string(&agents).unwrap(),
        format!("原文\n{BLOCK_BEGIN}\n")
    );

    let failed = events_named(&state, EVENT_ENHANCE_FAILED);
    assert_eq!(failed.len(), 1, "{failed:?}");
    let detail = failed[0]["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("AGENTS.md 中 Codexs 托管块标记异常"),
        "detail={detail}"
    );
    assert!(events_named(&state, EVENT_ENHANCE_SYNCED).is_empty());
    assert!(is_file_warn_event(EVENT_ENHANCE_FAILED));
    assert!(is_console_warn_event(EVENT_ENHANCE_FAILED));
    assert!(!is_file_warn_event(EVENT_ENHANCE_SYNCED));
}

#[tokio::test]
async fn admin_get_status_sync_and_set_enabled() {
    let (_dir, state) = build_state(
        "admin",
        "{}",
        Some(r#"{"enabled":true,"personality_type_selection":"cynic"}"#),
    );
    // admin router 能挂载增强路由（merge 编译/构造检查）。
    let _router = crate::state::admin::admin_router(state.clone());

    let Json(status) =
        enhance_admin::get_personalization(axum::extract::State(state.clone())).await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["in_sync"], false);
    assert_eq!(status["block_present"], false);
    assert!(
        status["instruction"]
            .as_str()
            .unwrap_or("")
            .contains("- 风格与语气：愤世嫉俗")
    );
    assert_eq!(
        status["target_path"],
        agents_md_path(&state.config).display().to_string()
    );
    assert_eq!(status["resolved_path"], status["target_path"]);
    assert!(status["error"].is_null());
    assert!(status["state_error"].is_null());
    assert!(status["doc_error"].is_null());

    let (code, body) = response_json(
        enhance_admin::sync_personalization(axum::extract::State(state.clone())).await,
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["changed"], true);
    assert!(body["backup"].is_null());
    assert_eq!(body["in_sync"], true);
    assert_eq!(body["block_present"], true);
    assert!(agents_md_path(&state.config).exists());

    let (code, body) = response_json(
        enhance_admin::sync_personalization(axum::extract::State(state.clone())).await,
    )
    .await;
    assert_eq!(code, 200);
    assert_eq!(body["changed"], false);
    assert_eq!(body["in_sync"], true);

    // 关闭：移除块并返回备份路径。
    let (code, body) = response_json(
        enhance_admin::set_personalization(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":false}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["changed"], true);
    assert!(
        body["backup"]
            .as_str()
            .is_some_and(|s| s.contains("AGENTS.md.bak-"))
    );
    assert!(body["notice"].is_null());
    assert!(body["instruction"].is_null());
    assert_eq!(body["in_sync"], true);
    let after_off = fs::read_to_string(agents_md_path(&state.config)).unwrap();
    assert!(!after_off.contains(BLOCK_BEGIN), "{after_off}");
    assert!(
        after_off.contains(CONTINUITY_BLOCK_BEGIN),
        "关闭个性化不应移除续接块：{after_off}"
    );

    // 重新开启：写回块。
    let (code, body) = response_json(
        enhance_admin::set_personalization(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":true}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["changed"], true);
    assert_eq!(body["block_present"], true);
    assert!(body["instruction"].is_string());

    // 非法请求体：400 + {"error": …}。
    let (code, body) = response_json(
        enhance_admin::set_personalization(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":"yes"}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 400);
    assert!(body["error"].is_string(), "{body}");
    let (code, body) = response_json(
        enhance_admin::set_personalization(
            axum::extract::State(state.clone()),
            Bytes::from_static(b"not-json"),
        )
        .await,
    )
    .await;
    assert_eq!(code, 400);
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test]
async fn admin_endpoints_return_500_on_sync_failure() {
    let (_dir, state) = build_state(
        "admin-fail",
        "{}",
        Some(r#"{"enabled":true,"personality_type_selection":"robot"}"#),
    );
    let agents = agents_md_path(&state.config);
    write(&agents, &format!("原文\n{BLOCK_BEGIN}\n"));

    let (code, body) = response_json(
        enhance_admin::sync_personalization(axum::extract::State(state.clone())).await,
    )
    .await;
    assert_eq!(code, 500, "{body}");
    let error = body["error"].as_str().unwrap_or("");
    assert!(
        error.contains("AGENTS.md 中 Codexs 托管块标记异常"),
        "{body}"
    );
    assert_eq!(
        fs::read_to_string(&agents).unwrap(),
        format!("原文\n{BLOCK_BEGIN}\n")
    );

    let (code, body) = response_json(
        enhance_admin::set_personalization(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":true}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 500, "{body}");
    assert!(body["error"].is_string(), "{body}");

    let Json(status) =
        enhance_admin::get_personalization(axum::extract::State(state.clone())).await;
    assert!(
        status["error"]
            .as_str()
            .unwrap_or("")
            .contains("AGENTS.md 中 Codexs 托管块标记异常")
    );
    assert_eq!(status["in_sync"], false);
}

#[test]
fn hook_no_change_does_not_log_and_log_event_writes_detail() {
    let (_dir, state) = build_state("hook-noop", "{}", None);
    write(
        &state_path(&state.config),
        r#"{"continuity_enabled": false}"#,
    );
    enhance_hook::sync_after_change(&state.config);
    assert!(
        event_lines(&state).is_empty(),
        "无变化且无错误时不应写日志事件"
    );

    log_event(
        &state.config,
        EVENT_ENHANCE_SYNCED,
        "target=AGENTS.md backup=无".to_string(),
    );
    let lines = event_lines(&state);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["event"], EVENT_ENHANCE_SYNCED);
    assert_eq!(lines[0]["detail"], "target=AGENTS.md backup=无");
    assert_eq!(lines[0]["status"], json!(0));
}

#[test]
fn hook_writes_continuity_block_and_logs_synced_event() {
    let (_dir, state) = build_state("hook-continuity", "{}", None);
    enhance_hook::sync_after_change(&state.config);
    let content = fs::read_to_string(agents_md_path(&state.config)).expect("应写入 AGENTS.md");
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains("## 接续状态"), "{content}");
    let synced = events_named(&state, EVENT_ENHANCE_SYNCED);
    assert_eq!(synced.len(), 1, "{synced:?}");
    assert_eq!(synced[0]["detail"], "target=AGENTS.md backup=无");

    // 无变化再次调用不记事件。
    enhance_hook::sync_after_change(&state.config);
    assert_eq!(events_named(&state, EVENT_ENHANCE_SYNCED).len(), 1);
}

#[tokio::test]
async fn admin_continuity_get_set_validation_and_failure() {
    let (_dir, state) = build_state("admin-continuity", "{}", None);
    let _router = crate::state::admin::admin_router(state.clone());

    let Json(status) = enhance_admin::get_continuity(axum::extract::State(state.clone())).await;
    assert_eq!(status["enabled"], true, "缺失按启用：{status}");
    assert_eq!(status["block_present"], false);
    assert_eq!(status["in_sync"], false);
    assert!(status["state_error"].is_null());
    assert!(status["error"].is_null());

    let (code, body) = response_json(
        enhance_admin::set_continuity(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":false}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["block_present"], false);
    assert_eq!(body["in_sync"], true);
    assert_eq!(body["changed"], false);
    assert!(body["backup"].is_null());
    assert!(body["notice"].is_null());

    let (code, body) = response_json(
        enhance_admin::set_continuity(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":true}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["block_present"], true);
    assert_eq!(body["in_sync"], true);
    assert_eq!(body["changed"], true);
    let content = fs::read_to_string(agents_md_path(&state.config)).unwrap();
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains("## 接续状态"), "{content}");
    let Json(status) = enhance_admin::get_continuity(axum::extract::State(state.clone())).await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["block_present"], true);
    assert_eq!(status["in_sync"], true);

    // 请求体非法：400 + {"error": …}。
    let (code, body) = response_json(
        enhance_admin::set_continuity(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":"yes"}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 400);
    assert!(body["error"].is_string(), "{body}");
    let (code, body) = response_json(
        enhance_admin::set_continuity(
            axum::extract::State(state.clone()),
            Bytes::from_static(b"not-json"),
        )
        .await,
    )
    .await;
    assert_eq!(code, 400);
    assert!(body["error"].is_string(), "{body}");

    // 标记异常：500 + {"error": …}，文件不被修改。
    let agents = agents_md_path(&state.config);
    let broken = format!("{content}{CONTINUITY_BLOCK_BEGIN}\n");
    write(&agents, &broken);
    let (code, body) = response_json(
        enhance_admin::set_continuity(
            axum::extract::State(state.clone()),
            Bytes::from_static(br#"{"enabled":true}"#),
        )
        .await,
    )
    .await;
    assert_eq!(code, 500, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("AGENTS.md 中 Codexs 托管块标记异常"),
        "{body}"
    );
    assert_eq!(fs::read_to_string(&agents).unwrap(), broken);
}
