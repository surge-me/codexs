//! TASK-217 集成测试：数据文件变更自动刷新 + 用户设置读改写走磁盘单一真源。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use http::HeaderMap;
use http_body_util::BodyExt;
use serde_json::Value;

use crate::router::handle_chatgpt;
use crate::state::{AppState, IncomingRequest, RuntimeData};

const SETTINGS_USER_PATH: &str = "/backend-api/settings/user";
const ACCOUNT_USER_SETTING_PATH: &str = "/backend-api/settings/account_user_setting";
const DAYBREAK_PATH: &str = "/backend-api/settings/daybreak_safety_training";
const CONSENT_PATH: &str = "/backend-api/user_granular_consent";
const USM_PATH: &str = "/backend-api/user_system_messages";
const VOICES_PATH: &str = "/backend-api/settings/voices";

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
id = "settings_daybreak_safety_training"
method = "*"
path = "/backend-api/settings/daybreak_safety_training"
handler = "daybreak_safety_training"

[[route]]
id = "user_granular_consent"
method = "*"
path = "/backend-api/user_granular_consent"
handler = "user_granular_consent"

[[route]]
id = "user_system_messages"
method = "*"
path = "/backend-api/user_system_messages"
handler = "user_system_messages"

[[route]]
id = "settings_voices"
method = "GET"
path = "/backend-api/settings/voices"
handler = "settings_voices"
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-refresh-{tag}-{}-{nanos}",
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

fn write_data(dir: &Path) {
    write(
        &dir.join("data/fake_account.json"),
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#,
    );
    write(
        &dir.join("data/fake_user_settings.json"),
        r#"{"voice_enabled":true}"#,
    );
    write(&dir.join("data/fake_services.json"), "{}");
    write(
        &dir.join("data/ab_initialize.json"),
        r#"{"feature_gates":{}}"#,
    );
    write(
        &dir.join("plans.toml"),
        r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 604800
reset_after_seconds = 604800
"#,
    );
}

fn build_state(tag: &str) -> (TempDir, Arc<AppState>) {
    let dir = TempDir::new(tag);
    write_data(dir.path());
    write(&dir.path().join("routes.toml"), ROUTES);
    let cfg = test_config(dir.path());
    let runtime = RuntimeData::load(&cfg).unwrap();
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

fn req(method: &str, path: &str, body: &str) -> IncomingRequest {
    req_query(method, path, "", body)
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

async fn health(state: &Arc<AppState>) -> Value {
    let json = crate::state::admin::admin_health(axum::extract::State(state.clone())).await;
    json.0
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

fn count_events(state: &AppState, event: &str) -> usize {
    events_named(state, event).len()
}

fn failed_attempt(state: &AppState) -> Option<crate::refresh::FailedStamp> {
    let stamps = state.stamps.lock().unwrap_or_else(|e| e.into_inner());
    stamps.failed
}

#[tokio::test]
async fn external_settings_and_account_changes_auto_refresh() {
    let (_dir, state) = build_state("external-change");
    let before = body_json(handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await).await;
    assert_eq!(before["settings"]["voice_enabled"], true);
    assert!(before["settings"].get("external_flag").is_none());
    let health_before = health(&state).await;
    assert_eq!(health_before["account"]["plan_type"], "pro");
    assert_eq!(count_events(&state, "auto_reload"), 0);

    // 外部直接改 fake_user_settings.json（不调 /reload）→ 下一次 GET 返回新值
    write(
        &state.config.data.user_settings,
        r#"{"voice_enabled":true,"external_flag":true}"#,
    );
    let after = body_json(handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await).await;
    assert_eq!(after["settings"]["external_flag"], true);
    assert_eq!(count_events(&state, "auto_reload"), 1);
    let events = events_named(&state, "auto_reload");
    assert!(
        events[0]["detail"]
            .as_str()
            .unwrap()
            .contains("fake_user_settings.json")
    );

    // 外部改 fake_account.json 的 plan_type → 下一次 /health 的 account.plan_type 随之变化
    write(
        &state.config.data.account,
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"promax","structure":"personal","name":"Dev"}"#,
    );
    let health_after = health(&state).await;
    assert_eq!(health_after["account"]["plan_type"], "promax");
    assert_eq!(count_events(&state, "auto_reload"), 2);
    let events = events_named(&state, "auto_reload");
    assert!(
        events[1]["detail"]
            .as_str()
            .unwrap()
            .contains("fake_account.json")
    );
}

#[tokio::test]
async fn patch_merges_with_external_disk_changes() {
    let (_dir, state) = build_state("patch-merge");
    write(&state.config.data.user_settings, r#"{"external_key": 1}"#);
    let resp = handle_chatgpt(
        &state,
        req("PATCH", SETTINGS_USER_PATH, r#"{"patched_key": true}"#),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["settings"]["external_key"], 1);
    assert_eq!(body["settings"]["patched_key"], true);

    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&state.config.data.user_settings).unwrap())
            .unwrap();
    assert_eq!(saved["external_key"], 1);
    assert_eq!(saved["patched_key"], true);
}

#[tokio::test]
async fn invalid_settings_json_keeps_snapshot_logs_once_and_recovers() {
    let (_dir, state) = build_state("negative-control");
    write(&state.config.data.user_settings, "{ not valid json");

    // 1) /health 走 runtime()：自动刷新失败但保留旧快照
    let health_resp = health(&state).await;
    assert_eq!(health_resp["ok"], true);
    assert_eq!(health_resp["account"]["plan_type"], "pro");
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
    let failed = events_named(&state, "auto_reload_failed");
    assert!(
        failed[0]["detail"]
            .as_str()
            .unwrap()
            .contains("fake_user_settings.json")
    );

    // 同一组失败 stamps 连续请求不重复尝试、不重复记日志
    let health_again = health(&state).await;
    assert_eq!(health_again["account"]["plan_type"], "pro");
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 2) 设置 handler 走 load_fresh：读盘失败返回 500，不回退旧内存副本
    let resp = handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await;
    assert_eq!(resp.status().as_u16(), 500);
    let body = body_json(resp).await;
    assert_eq!(body["error"]["code"], "codexs.handler_error");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("读取用户设置失败")
    );
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 3) 文件恢复合法后下一次请求自动刷新成功并记 auto_reload，GET 恢复 200
    write(
        &state.config.data.user_settings,
        r#"{"voice_enabled":true,"recovered":true}"#,
    );
    let resp = handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["settings"]["recovered"], true);
    assert_eq!(body["settings"]["voice_enabled"], true);
    assert_eq!(count_events(&state, "auto_reload"), 1);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
    let reloaded = events_named(&state, "auto_reload");
    assert!(
        reloaded[0]["detail"]
            .as_str()
            .unwrap()
            .contains("fake_user_settings.json")
    );
}

#[tokio::test]
async fn unchanged_files_do_not_trigger_auto_reload() {
    let (_dir, state) = build_state("no-change");
    let first = state.runtime();
    for _ in 0..3 {
        let resp = handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await;
        assert_eq!(resp.status().as_u16(), 200);
        let resp = handle_chatgpt(&state, req("GET", VOICES_PATH, "")).await;
        assert_eq!(resp.status().as_u16(), 200);
        let resp = handle_chatgpt(&state, req("GET", USM_PATH, "")).await;
        assert_eq!(resp.status().as_u16(), 200);
        let health_resp = health(&state).await;
        assert_eq!(health_resp["ok"], true);
    }
    let second = state.runtime();
    assert!(Arc::ptr_eq(&first, &second), "未变化时应复用同一快照");
    assert_eq!(count_events(&state, "auto_reload"), 0);
    assert_eq!(count_events(&state, "auto_reload_failed"), 0);
}

#[tokio::test]
async fn reload_syncs_stamps_without_auto_reload() {
    let (_dir, state) = build_state("reload-stamps");
    write(
        &state.config.data.user_settings,
        r#"{"voice_enabled":false,"via_reload":true}"#,
    );
    let reloaded = state.reload().unwrap();
    assert_eq!(
        reloaded,
        vec![
            "account",
            "user_settings",
            "routes",
            "plans",
            "services",
            "statsig"
        ]
    );
    let resp = handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["settings"]["via_reload"], true);
    assert_eq!(body["settings"]["voice_enabled"], false);
    assert_eq!(count_events(&state, "auto_reload"), 0);
}

#[tokio::test]
async fn voices_and_user_system_messages_read_fresh_settings() {
    let (_dir, state) = build_state("fresh-reads");
    // 非法 JSON：两读点必须走 load_fresh 返回 500，而不是回退内存旧快照。
    write(&state.config.data.user_settings, "{ not valid json");
    for path in [VOICES_PATH, USM_PATH] {
        let resp = handle_chatgpt(&state, req("GET", path, "")).await;
        assert_eq!(resp.status().as_u16(), 500, "{path}");
        let body = body_json(resp).await;
        assert_eq!(body["error"]["code"], "codexs.handler_error", "{path}");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("读取用户设置失败"),
            "{path}"
        );
    }
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 恢复合法文件（初始内存为 voice_enabled=true）→ 两读点恢复 200 并读到磁盘新值。
    write(&state.config.data.user_settings, r#"{"voice_name":"sol"}"#);
    let voices = handle_chatgpt(&state, req("GET", VOICES_PATH, "")).await;
    assert_eq!(voices.status().as_u16(), 200);
    assert_eq!(body_json(voices).await["selected"], "sol");
    let usm = handle_chatgpt(&state, req("GET", USM_PATH, "")).await;
    assert_eq!(usm.status().as_u16(), 200);
    assert_eq!(body_json(usm).await["voiceEnabled"], false);
    assert_eq!(count_events(&state, "auto_reload"), 1);
}

#[tokio::test]
async fn settings_user_patch_skips_underscore_keys_on_disk_and_response() {
    let (_dir, state) = build_state("underscore-write");
    let resp = handle_chatgpt(
        &state,
        req(
            "PATCH",
            SETTINGS_USER_PATH,
            r#"{"_secret":1,"visible":true}"#,
        ),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = body_json(resp).await;
    assert_eq!(body["settings"]["visible"], true);
    assert!(body["settings"].get("_secret").is_none());
    assert!(body.get("_secret").is_none());

    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&state.config.data.user_settings).unwrap())
            .unwrap();
    assert_eq!(saved["visible"], true);
    assert!(saved.get("_secret").is_none());
}

#[tokio::test]
async fn broken_routes_manifest_fails_once_then_recovers_when_fixed() {
    let (_dir, state) = build_state("routes-recovery");
    write(&state.config.routes.manifest, "[[route]\nid = ");

    // routes.toml 写坏：自动重载失败但保留旧快照，只记一次 auto_reload_failed
    let health_resp = health(&state).await;
    assert_eq!(health_resp["ok"], true);
    assert_eq!(health_resp["account"]["plan_type"], "pro");
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
    let failed = events_named(&state, "auto_reload_failed");
    assert!(
        failed[0]["detail"]
            .as_str()
            .unwrap()
            .contains("routes.toml")
    );
    let health_again = health(&state).await;
    assert_eq!(health_again["ok"], true);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 修复 routes.toml（内容变化，追加 /backend-api/ping 路由）→ 下一次请求自动重载成功
    let fixed_routes = format!(
        "{ROUTES}\n[[route]]\nid = \"ping\"\nmethod = \"GET\"\npath = \"/backend-api/ping\"\nhandler = \"no_content\"\n"
    );
    write(&state.config.routes.manifest, &fixed_routes);
    let resp = handle_chatgpt(&state, req("GET", "/backend-api/ping", "")).await;
    assert_eq!(resp.status().as_u16(), 204);
    assert_eq!(count_events(&state, "auto_reload"), 1);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
    let reloaded = events_named(&state, "auto_reload");
    assert!(
        reloaded[0]["detail"]
            .as_str()
            .unwrap()
            .contains("routes.toml")
    );
}

#[tokio::test]
async fn failed_reload_suppresses_within_cooldown_then_retries_once() {
    use std::time::Duration;

    let (_dir, state) = build_state("cooldown");
    write(&state.config.data.user_settings, "{ broken json");

    let first = state.runtime();
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
    let first_failed = failed_attempt(&state).expect("失败指纹应已记录");
    assert_eq!(
        first_failed.stamps.user_settings,
        crate::refresh::FileStamp::capture(&state.config.data.user_settings)
    );

    // 冷却期内连续请求不重试：同一 Arc、失败时刻不变、事件不增
    let second = state.runtime();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(failed_attempt(&state).unwrap().at, first_failed.at);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 冷却期过后仍坏：静默重试一次，只更新失败时刻，不重复记 auto_reload_failed
    std::thread::sleep(crate::refresh::FAILED_RETRY_COOLDOWN + Duration::from_millis(100));
    let third = state.runtime();
    assert!(Arc::ptr_eq(&first, &third));
    let second_failed = failed_attempt(&state).unwrap();
    assert!(
        second_failed.at > first_failed.at,
        "冷却期后应重试一次并更新失败时刻"
    );
    assert_eq!(second_failed.stamps, first_failed.stamps);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);

    // 重试后重新进入冷却期：紧接着再请求不重试
    let fourth = state.runtime();
    assert!(Arc::ptr_eq(&first, &fourth));
    assert_eq!(failed_attempt(&state).unwrap().at, second_failed.at);
    assert_eq!(count_events(&state, "auto_reload_failed"), 1);
}

#[tokio::test]
async fn write_points_merge_with_external_settings_and_hide_underscore_keys() {
    let (_dir, state) = build_state("write-points");
    write(&state.config.data.user_settings, r#"{"external_key": 1}"#);

    let resp = handle_chatgpt(&state, req("PATCH", DAYBREAK_PATH, r#"{"enabled":true}"#)).await;
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(body_json(resp).await["enabled"], true);

    let resp = handle_chatgpt(
        &state,
        req(
            "PATCH",
            CONSENT_PATH,
            r#"{"granular_consent":{"analytics":true}}"#,
        ),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let consent = body_json(resp).await;
    assert_eq!(consent["granular_consent"]["analytics"], true);
    assert_eq!(consent["granular_consent"]["marketing"], false);
    assert_eq!(consent["is_consent_required"], false);

    let resp = handle_chatgpt(
        &state,
        req_query(
            "PATCH",
            ACCOUNT_USER_SETTING_PATH,
            "feature=instant_answers_enabled&value=true",
            "",
        ),
    )
    .await;
    assert_eq!(resp.status().as_u16(), 200);
    let account_setting = body_json(resp).await;
    assert_eq!(account_setting["settings"]["instant_answers_enabled"], true);
    assert_eq!(account_setting["instant_answers_enabled"], true);

    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&state.config.data.user_settings).unwrap())
            .unwrap();
    assert_eq!(saved["external_key"], 1);
    assert_eq!(saved["daybreak_safety_training"], true);
    assert_eq!(saved["instant_answers_enabled"], true);
    assert_eq!(saved["_granular_consent"]["analytics"], true);

    let user = body_json(handle_chatgpt(&state, req("GET", SETTINGS_USER_PATH, "")).await).await;
    assert_eq!(user["settings"]["external_key"], 1);
    assert_eq!(user["settings"]["daybreak_safety_training"], true);
    assert!(user["settings"].get("_granular_consent").is_none());
    assert_eq!(
        user["settings"]["lockdown_mode_enabled"], false,
        "默认值仍应合并"
    );
}
