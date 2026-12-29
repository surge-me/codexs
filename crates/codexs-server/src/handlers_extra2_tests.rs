//! handlers_extra2 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。

use std::path::{Path, PathBuf};

use bytes::Bytes;
use codexs_core::account::Account;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use codexs_core::plan::PlanCatalog;
use codexs_core::user_settings::UserSettings;
use http::HeaderMap;
use serde_json::{Value, json};

use crate::handlers;
use crate::state::{HandlerCtx, RuntimeData};

const CLOUD_PATH: &str = "/backend-api/wham/settings/user";
const NOTIFICATIONS_PATH: &str = "/backend-api/notifications/settings";
const VOICES_PATH: &str = "/backend-api/settings/voices";
const SITE_STATUS_PATH: &str = "/backend-api/aura/site_status";

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-extra2-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_config(dir: &Path) -> CodexsConfig {
    let data_dir = dir.join("data");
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
            dir: data_dir.clone(),
            account: data_dir.join("fake_account.json"),
            user_settings: data_dir.join("fake_user_settings.json"),
            services: data_dir.join("fake_services.json"),
            statsig_snapshot: data_dir.join("ab_initialize.json"),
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

fn build_runtime(cfg: &CodexsConfig) -> RuntimeData {
    RuntimeData {
        account: Account {
            account_id: "acc-0001".to_string(),
            user_id: "user-0001".to_string(),
            account_user_id: "acc-user-0001".to_string(),
            email: "dev@example.test".to_string(),
            plan_type: "pro".to_string(),
            structure: "personal".to_string(),
            name: "Dev".to_string(),
        },
        routes: Vec::new(),
        plans: PlanCatalog { plans: Vec::new() },
        services: json!({}),
        statsig_raw: Bytes::from_static(b"{}"),
        settings: std::sync::Mutex::new(UserSettings::load(&cfg.data.user_settings).unwrap()),
    }
}

fn setup(tag: &str, user_settings: &str) -> (TempDir, CodexsConfig, RuntimeData) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    std::fs::create_dir_all(&cfg.data.dir).unwrap();
    std::fs::write(&cfg.data.user_settings, user_settings).unwrap();
    let runtime = build_runtime(&cfg);
    (dir, cfg, runtime)
}

async fn call(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    query: &str,
    body: &str,
) -> Value {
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
    let response = handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
        .expect("handler 返回错误");
    assert_eq!(response.status, 200);
    serde_json::from_slice(&response.body).expect("响应不是 JSON")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("解析 {} 失败：{e}", path.display()))
}

fn category<'a>(doc: &'a Value, name: &str) -> &'a Value {
    doc["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["category"] == name)
        .unwrap_or_else(|| panic!("缺通知分类：{name}"))
}

fn option_enabled(category: &Value, channel: &str) -> bool {
    category["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["channel"] == channel)
        .unwrap_or_else(|| panic!("缺通知渠道：{channel}"))["enabled"]
        .as_bool()
        .unwrap()
}

#[tokio::test]
async fn cloud_prefs_get_returns_flat_defaults_with_user() {
    let (_dir, cfg, runtime) = setup("cloud-default", "{}");
    let doc = call(
        "wham_settings_user",
        &runtime,
        &cfg,
        "GET",
        CLOUD_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(doc["custom_instructions"], "");
    assert_eq!(doc["communication_guide"], "");
    assert_eq!(doc["communication_guide_enabled"], false);
    assert_eq!(doc["commit_attribution_enabled"], true);
    assert_eq!(
        doc["user"],
        json!({"id": "user-0001", "email": "dev@example.test", "name": "Dev"})
    );
    assert!(doc.get("settings").is_none(), "响应应为扁平文档");
}

#[tokio::test]
async fn cloud_prefs_patch_merges_persists_and_returns_full_doc() {
    let (_dir, cfg, runtime) = setup("cloud-patch", "{}");
    let doc = call(
        "wham_settings_user",
        &runtime,
        &cfg,
        "PATCH",
        CLOUD_PATH,
        "",
        r#"{
            "custom_instructions": "测试云指令",
            "communication_guide": "沟通指南",
            "communication_guide_enabled": true,
            "commit_attribution_enabled": false,
            "unknown_key": "忽略"
        }"#,
    )
    .await;
    assert_eq!(doc["custom_instructions"], "测试云指令");
    assert_eq!(doc["communication_guide"], "沟通指南");
    assert_eq!(doc["communication_guide_enabled"], true);
    assert_eq!(doc["commit_attribution_enabled"], false);
    assert_eq!(doc["user"]["id"], "user-0001");
    assert!(doc.get("unknown_key").is_none());
    assert!(doc.get("settings").is_none());

    let state_path = cfg.data.dir.join("fake_cloud_prefs.json");
    let saved = read_json(&state_path);
    assert_eq!(saved["custom_instructions"], "测试云指令");
    assert_eq!(saved["commit_attribution_enabled"], false);
    assert!(saved.get("user").is_none(), "持久化文件不含 user 块");

    let reloaded = build_runtime(&cfg);
    let again = call(
        "wham_settings_user",
        &reloaded,
        &cfg,
        "GET",
        CLOUD_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(again["custom_instructions"], "测试云指令");
    assert_eq!(again["communication_guide_enabled"], true);
    assert_eq!(again["commit_attribution_enabled"], false);

    // 非法 bool 被忽略；空 body 不崩。
    let ignored = call(
        "wham_settings_user",
        &runtime,
        &cfg,
        "PATCH",
        CLOUD_PATH,
        "",
        r#"{"commit_attribution_enabled":"not-bool"}"#,
    )
    .await;
    assert_eq!(ignored["commit_attribution_enabled"], false);
    let empty = call(
        "wham_settings_user",
        &runtime,
        &cfg,
        "PATCH",
        CLOUD_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(empty["custom_instructions"], "测试云指令");
}

#[tokio::test]
async fn notifications_get_returns_default_categories() {
    let (_dir, cfg, runtime) = setup("notif-default", "{}");
    let doc = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "GET",
        NOTIFICATIONS_PATH,
        "",
        "",
    )
    .await;
    let settings = doc["settings"].as_array().expect("settings 应为数组");
    assert_eq!(settings.len(), 6);
    let categories: Vec<&str> = settings
        .iter()
        .map(|item| item["category"].as_str().unwrap())
        .collect();
    assert_eq!(
        categories,
        vec![
            "responses",
            "library",
            "tasks",
            "marketing",
            "recommendations",
            "projects"
        ]
    );
    for item in settings {
        assert!(item["name"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(item["description"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(!item["options"].as_array().unwrap().is_empty());
        for option in item["options"].as_array().unwrap() {
            assert!(option["channel"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(option["name"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(option["enabled"].is_boolean());
        }
    }
    assert_eq!(doc["account_user_id"], "user-0001");
    assert_eq!(doc["workspace_disabled_channels"], json!([]));
}

#[tokio::test]
async fn notifications_patch_updates_persists_and_returns_same_shape() {
    let (_dir, cfg, runtime) = setup("notif-patch", "{}");
    let doc = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "PATCH",
        NOTIFICATIONS_PATH,
        "",
        r#"{
            "updates": {
                "responses": {"push": false, "email": true},
                "tasks": {"email": "true"},
                "unknown_category": {"push": false}
            }
        }"#,
    )
    .await;
    let responses = category(&doc, "responses");
    assert!(!option_enabled(responses, "push"));
    assert!(option_enabled(responses, "email"));
    assert!(option_enabled(category(&doc, "tasks"), "email"));
    assert!(option_enabled(category(&doc, "library"), "push"));
    assert_eq!(doc["account_user_id"], "user-0001");
    assert_eq!(doc["workspace_disabled_channels"], json!([]));
    assert!(doc["settings"].as_array().unwrap().len() == 6);

    let state_path = cfg.data.dir.join("fake_notifications.json");
    let saved = read_json(&state_path);
    assert!(saved.get("account_user_id").is_none());
    assert_eq!(saved["settings"].as_array().unwrap().len(), 6);

    let reloaded = build_runtime(&cfg);
    let again = call(
        "notifications_settings",
        &reloaded,
        &cfg,
        "GET",
        NOTIFICATIONS_PATH,
        "",
        "",
    )
    .await;
    assert!(!option_enabled(category(&again, "responses"), "push"));
    assert!(option_enabled(category(&again, "responses"), "email"));
    assert!(option_enabled(category(&again, "tasks"), "email"));

    let slack = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "PATCH",
        NOTIFICATIONS_PATH,
        "",
        r#"{"page_slack": {"enabled": true, "link_id": "link-1"}}"#,
    )
    .await;
    assert_eq!(
        slack["page_slack"],
        json!({
            "enabled": true,
            "selected_link_id": "link-1",
            "connections": [],
            "error": null
        })
    );

    // 空 body 不崩，返回同形状。
    let empty = call(
        "notifications_settings",
        &runtime,
        &cfg,
        "PATCH",
        NOTIFICATIONS_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(empty["settings"].as_array().unwrap().len(), 6);
    assert_eq!(empty["account_user_id"], "user-0001");
}

#[tokio::test]
async fn voices_returns_catalog_by_language_and_mode() {
    let (_dir, cfg, runtime) = setup("voices", "{}");
    let default = call(
        "settings_voices",
        &runtime,
        &cfg,
        "GET",
        VOICES_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(default["spoken_language"], "en");
    assert_eq!(default["voice_mode"], "advanced");
    assert_eq!(default["selected"], "arbor");
    let en_voices = default["voices"].as_array().unwrap();
    assert_eq!(en_voices.len(), 6);
    assert_eq!(en_voices[0]["voice"], "arbor");
    assert_eq!(en_voices[0]["name"], "Arbor");
    assert!(en_voices[0].get("preview_url").is_some_and(Value::is_null));
    let en_keys: Vec<&str> = en_voices
        .iter()
        .map(|voice| voice["voice"].as_str().unwrap())
        .collect();
    assert_eq!(
        en_keys,
        vec!["arbor", "sol", "spruce", "cove", "ember", "juniper"]
    );

    let zh_wingman = call(
        "settings_voices",
        &runtime,
        &cfg,
        "GET",
        VOICES_PATH,
        "spoken_language=zh-CN&voice_mode=wingman",
        "",
    )
    .await;
    assert_eq!(zh_wingman["spoken_language"], "zh-CN");
    assert_eq!(zh_wingman["voice_mode"], "wingman");
    assert_eq!(zh_wingman["selected"], "arbor");
    let zh_voices = zh_wingman["voices"].as_array().unwrap();
    let zh_keys: Vec<&str> = zh_voices
        .iter()
        .map(|voice| voice["voice"].as_str().unwrap())
        .collect();
    assert_eq!(zh_keys, vec!["arbor", "sol", "spruce", "cove"]);
    assert_eq!(zh_voices[0]["name"], "乔木");
    assert_eq!(zh_voices[0]["description"], "沉稳自然");

    let zh_advanced = call(
        "settings_voices",
        &runtime,
        &cfg,
        "GET",
        VOICES_PATH,
        "spoken_language=zh-CN",
        "",
    )
    .await;
    assert_eq!(zh_advanced["voice_mode"], "advanced");
    let zh_advanced_keys: Vec<&str> = zh_advanced["voices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|voice| voice["voice"].as_str().unwrap())
        .collect();
    assert_eq!(
        zh_advanced_keys,
        vec!["arbor", "sol", "spruce", "cove", "maple", "breeze"]
    );
}

#[tokio::test]
async fn voices_selected_uses_voice_name_setting() {
    let (_dir, cfg, runtime) = setup("voices-selected", r#"{"voice_name":"sol"}"#);
    let doc = call(
        "settings_voices",
        &runtime,
        &cfg,
        "GET",
        VOICES_PATH,
        "spoken_language=en-US&voice_mode=advanced",
        "",
    )
    .await;
    assert_eq!(doc["selected"], "sol");

    let (_dir2, cfg2, runtime2) = setup("voices-filtered", r#"{"voice_name":"ember"}"#);
    let filtered = call(
        "settings_voices",
        &runtime2,
        &cfg2,
        "GET",
        VOICES_PATH,
        "voice_mode=wingman",
        "",
    )
    .await;
    assert_eq!(filtered["selected"], "arbor");

    let (_dir3, cfg3, runtime3) = setup("voices-unknown", r#"{"voice_name":"unknown"}"#);
    let unknown = call(
        "settings_voices",
        &runtime3,
        &cfg3,
        "GET",
        VOICES_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(unknown["selected"], "arbor");
}

#[tokio::test]
async fn aura_site_status_returns_feature_status() {
    let (_dir, cfg, runtime) = setup("site-status", "{}");
    let doc = call(
        "aura_site_status",
        &runtime,
        &cfg,
        "GET",
        SITE_STATUS_PATH,
        "site_url=https://example.com",
        "",
    )
    .await;
    assert_eq!(
        doc,
        json!({"feature_status": {"agent": true, "page_content": true}})
    );
}

#[test]
fn routes_manifest_wires_196_handlers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
    let manifest = codexs_core::routes::RouteManifest::load(&path).expect("routes.toml 应可加载");
    let find = |id: &str| {
        manifest
            .routes
            .iter()
            .find(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"))
    };
    assert_eq!(find("wham_settings_user").handler, "wham_settings_user");
    assert_eq!(
        find("notifications_settings").handler,
        "notifications_settings"
    );
    let voices = find("settings_voices");
    assert_eq!(voices.handler, "settings_voices");
    assert!(voices.body.is_none());
    let site = find("aura_site_status");
    assert_eq!(site.handler, "aura_site_status");
    assert_eq!(site.path, SITE_STATUS_PATH);
    assert_eq!(site.method, "GET");
    assert!(site.body.is_none());
}
