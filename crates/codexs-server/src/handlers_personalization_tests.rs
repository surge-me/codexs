//! handlers_personalization 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。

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

const USM_PATH: &str = "/backend-api/user_system_messages";
const SETTINGS_USER_PATH: &str = "/backend-api/settings/user";
const ACCOUNT_USER_SETTING_PATH: &str = "/backend-api/settings/account_user_setting";

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-personal-{tag}-{}-{nanos}",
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

async fn get_usm(runtime: &RuntimeData, cfg: &CodexsConfig) -> Value {
    call(
        "user_system_messages",
        runtime,
        cfg,
        "GET",
        USM_PATH,
        "",
        "",
    )
    .await
}

async fn patch_usm(runtime: &RuntimeData, cfg: &CodexsConfig, body: &str) -> Value {
    call(
        "user_system_messages",
        runtime,
        cfg,
        "PATCH",
        USM_PATH,
        "",
        body,
    )
    .await
}

fn response_file(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../config/responses")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("解析 {} 失败：{e}", path.display()))
}

#[test]
fn personality_types_static_response_is_complete() {
    let doc = response_file("personality_types.json");
    let items = doc.as_array().expect("personality_types 应为数组");
    assert_eq!(items.len(), 5);
    let keys: Vec<&str> = items.iter().map(|x| x["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["default", "cynic", "robot", "listener", "nerd"]);
    for item in items {
        assert!(item["label"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(item["description"].as_str().is_some_and(|s| !s.is_empty()));
    }
}

#[test]
fn personality_trait_types_static_response_is_complete() {
    let doc = response_file("personality_trait_types.json");
    let traits = doc["trait_types"].as_array().expect("trait_types 应为数组");
    let keys: Vec<&str> = traits.iter().map(|t| t["key"].as_str().unwrap()).collect();
    for expected in ["warm", "enthusiastic", "emoji", "scannable"] {
        assert!(keys.contains(&expected), "缺 trait：{expected}");
    }
    for trait_item in traits {
        assert!(trait_item["label"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(trait_item["deprecated"], false);
        let levels = trait_item["levels"].as_array().expect("levels 应为数组");
        let level_keys: Vec<&str> = levels.iter().map(|l| l["key"].as_str().unwrap()).collect();
        assert_eq!(level_keys, vec!["less", "default", "more"]);
        for level in levels {
            assert!(
                level["option_label"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
            assert!(level["description"].as_str().is_some_and(|s| !s.is_empty()));
        }
    }
}

#[test]
fn parse_setting_value_parses_json_object_for_response_presentation() {
    assert_eq!(
        crate::handlers::parse_setting_value(Some("{\"mode\":\"standard\"}")),
        json!({"mode": "standard"})
    );
    assert_eq!(
        crate::handlers::parse_setting_value(Some("not-json")),
        json!("not-json")
    );
}

#[test]
fn routes_manifest_wires_user_system_messages_handler() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
    let manifest = codexs_core::routes::RouteManifest::load(&path).expect("routes.toml 应可加载");
    let route = manifest
        .routes
        .iter()
        .find(|route| route.id == "user_system_messages")
        .expect("缺 user_system_messages 路由");
    assert_eq!(route.handler, "user_system_messages");
    assert_eq!(route.path, "/backend-api/user_system_messages");
    assert!(route.body.is_none());
}

#[tokio::test]
async fn user_system_messages_get_returns_default_document() {
    let (_dir, cfg, runtime) = setup("default", "{}");
    let doc = get_usm(&runtime, &cfg).await;
    assert_eq!(doc["enabled"], true);
    assert_eq!(doc["name_user_message"], "");
    assert_eq!(doc["role_user_message"], "");
    assert_eq!(doc["other_user_message"], "");
    assert_eq!(doc["traits_model_message"], "");
    assert_eq!(doc["personality_type_selection"], "default");
    assert_eq!(
        doc["personality_traits"],
        json!({
            "warm": "default",
            "enthusiastic": "default",
            "emoji": "default",
            "scannable": "default",
        })
    );
    assert_eq!(doc["disabled_tools"], json!([]));
    assert_eq!(doc["responsePresentation"], "rich");
    for key in [
        "instantAnswersEnabled",
        "taskSuggestionsEnabled",
        "hiveReferencedInInternalKnowledge",
        "m3mEnabled",
        "m3mOptedOut",
        "voiceEnabled",
        "fileLibraryAutoReferenceEnabled",
        "connectorSearchEnabled",
        "sunshineEnabled",
        "moonshineEnabled",
        "memoryInSearchEnabled",
        "imageGenEnabled",
        "businessProfileMarketingEmailOptIn",
    ] {
        assert_eq!(doc[key], false, "{key} 默认应为 false");
    }
    assert_eq!(doc.as_object().unwrap().len(), 22);
}

#[tokio::test]
async fn user_system_messages_patch_merges_returns_full_and_persists() {
    let (_dir, cfg, runtime) = setup("patch", r#"{"voice_enabled":true}"#);
    let doc = patch_usm(
        &runtime,
        &cfg,
        r#"{
            "name_user_message": "昵称测试",
            "other_user_message": "测试指令",
            "personality_type_selection": "cynic",
            "personality_traits": {"warm": "more", "emoji": "less", "unknown": "more"}
        }"#,
    )
    .await;
    assert_eq!(doc["name_user_message"], "昵称测试");
    assert_eq!(doc["other_user_message"], "测试指令");
    assert_eq!(doc["personality_type_selection"], "cynic");
    assert_eq!(doc["enabled"], true);
    assert_eq!(doc["role_user_message"], "");
    assert_eq!(doc["disabled_tools"], json!([]));
    assert_eq!(
        doc["personality_traits"],
        json!({
            "warm": "more",
            "enthusiastic": "default",
            "emoji": "less",
            "scannable": "default",
        })
    );
    assert_eq!(doc["voiceEnabled"], true);
    assert!(cfg.data.dir.join("fake_personalization.json").is_file());

    // 重新加载（模拟重启 / /reload）：新 RuntimeData 从磁盘读设置与个性化文档。
    let reloaded = build_runtime(&cfg);
    let again = get_usm(&reloaded, &cfg).await;
    assert_eq!(again["name_user_message"], "昵称测试");
    assert_eq!(again["other_user_message"], "测试指令");
    assert_eq!(again["personality_type_selection"], "cynic");
    assert_eq!(again["personality_traits"]["warm"], "more");
    assert_eq!(again["personality_traits"]["emoji"], "less");
    assert_eq!(again["personality_traits"]["enthusiastic"], "default");
    assert_eq!(again["voiceEnabled"], true);
}

#[tokio::test]
async fn user_system_messages_empty_or_invalid_body_returns_full_doc() {
    let (_dir, cfg, runtime) = setup("empty-body", "{}");
    let empty = patch_usm(&runtime, &cfg, "").await;
    assert_eq!(empty["enabled"], true);
    assert_eq!(empty["personality_traits"]["warm"], "default");
    let invalid = patch_usm(&runtime, &cfg, "not-json").await;
    assert_eq!(invalid["enabled"], true);
    assert_eq!(invalid["personality_traits"]["scannable"], "default");
    let array = patch_usm(&runtime, &cfg, "[1,2]").await;
    assert_eq!(array["personality_type_selection"], "default");
}

#[tokio::test]
async fn response_presentation_patch_flows_to_settings_and_user_system_messages() {
    let (_dir, cfg, runtime) = setup("rp", "{}");
    let patched = call(
        "settings_account_user_setting",
        &runtime,
        &cfg,
        "PATCH",
        ACCOUNT_USER_SETTING_PATH,
        "feature=response_presentation&value=%7B%22mode%22%3A%22standard%22%7D",
        "",
    )
    .await;
    assert_eq!(
        patched["settings"]["response_presentation"]["mode"],
        "standard"
    );
    assert_eq!(patched["response_presentation"]["mode"], "standard");

    let usm = get_usm(&runtime, &cfg).await;
    assert_eq!(usm["responsePresentation"], "standard");

    let user = call(
        "settings_user",
        &runtime,
        &cfg,
        "GET",
        SETTINGS_USER_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(
        user["settings"]["response_presentation"]["mode"],
        "standard"
    );

    let reloaded = build_runtime(&cfg);
    let usm_reloaded = get_usm(&reloaded, &cfg).await;
    assert_eq!(usm_reloaded["responsePresentation"], "standard");
}

#[tokio::test]
async fn settings_user_get_includes_default_response_presentation() {
    let (_dir, cfg, runtime) = setup("settings-default", "{}");
    let doc = call(
        "settings_user",
        &runtime,
        &cfg,
        "GET",
        SETTINGS_USER_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(doc["settings"]["response_presentation"]["mode"], "rich");

    // 旧后端对字符串形式的 response_presentation 会归一成 {"mode": 值}。
    let (_dir2, cfg2, runtime2) =
        setup("settings-string", r#"{"response_presentation":"standard"}"#);
    let doc2 = call(
        "settings_user",
        &runtime2,
        &cfg2,
        "GET",
        SETTINGS_USER_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(
        doc2["settings"]["response_presentation"]["mode"],
        "standard"
    );
}

#[tokio::test]
async fn user_system_messages_unknown_keys_do_not_pollute_known_fields() {
    let (_dir, cfg, runtime) = setup("negative", "{}");
    let doc = patch_usm(
        &runtime,
        &cfg,
        r#"{
            "bogus_key": "污染",
            "unknownField": 123,
            "enabled": "not-a-bool",
            "personality_traits": {"unknown_trait": "more", "warm": "less"},
            "name_user_message": "保留"
        }"#,
    )
    .await;
    assert!(doc.get("bogus_key").is_none());
    assert!(doc.get("unknownField").is_none());
    assert_eq!(doc["enabled"], true, "非法 bool 应被忽略而不是覆盖");
    assert_eq!(doc["name_user_message"], "保留");
    assert_eq!(
        doc["personality_traits"],
        json!({
            "warm": "less",
            "enthusiastic": "default",
            "emoji": "default",
            "scannable": "default",
        })
    );
    assert!(doc["personality_traits"].get("unknown_trait").is_none());
}

#[tokio::test]
async fn user_system_messages_patch_syncs_mapped_features_to_settings() {
    let (_dir, cfg, runtime) = setup("sync", r#"{"voice_enabled":true,"m3m":true}"#);
    let doc = patch_usm(
        &runtime,
        &cfg,
        r#"{"voiceEnabled": false, "m3mEnabled": false, "responsePresentation": {"mode": "standard"}, "enabled": false}"#,
    )
    .await;
    assert_eq!(doc["voiceEnabled"], false);
    assert_eq!(doc["m3mEnabled"], false);
    assert_eq!(doc["responsePresentation"], "standard");
    assert_eq!(doc["enabled"], false);

    let user = call(
        "settings_user",
        &runtime,
        &cfg,
        "GET",
        SETTINGS_USER_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(user["settings"]["voice_enabled"], false);
    assert_eq!(user["settings"]["m3m"], false);
    assert_eq!(
        user["settings"]["response_presentation"]["mode"],
        "standard"
    );
    assert!(user["settings"].get("enabled").is_none());

    let reloaded = build_runtime(&cfg);
    let usm = get_usm(&reloaded, &cfg).await;
    assert_eq!(usm["voiceEnabled"], false);
    assert_eq!(usm["m3mEnabled"], false);
    assert_eq!(usm["responsePresentation"], "standard");
}

#[tokio::test]
async fn user_system_messages_get_overlays_feature_settings() {
    let (_dir, cfg, runtime) = setup(
        "overlay",
        r#"{
            "business_profile_marketing_email_opt_in": true,
            "image_gen_enabled": true,
            "instant_answers_enabled": true,
            "task_suggestions_enabled": "true",
            "m3m": "false",
            "m3m_opted_out": true,
            "memory_in_search": true,
            "moonshine": true,
            "sunshine": false,
            "hive_referenced_in_internal_knowledge": true,
            "voice_enabled": "false",
            "file_library_auto_reference": true,
            "connector_search_enabled": true,
            "response_presentation": {"mode": "standard"}
        }"#,
    );
    let doc = get_usm(&runtime, &cfg).await;
    assert_eq!(doc["businessProfileMarketingEmailOptIn"], true);
    assert_eq!(doc["imageGenEnabled"], true);
    assert_eq!(doc["instantAnswersEnabled"], true);
    assert_eq!(doc["taskSuggestionsEnabled"], true);
    assert_eq!(doc["m3mEnabled"], false);
    assert_eq!(doc["m3mOptedOut"], true);
    assert_eq!(doc["memoryInSearchEnabled"], true);
    assert_eq!(doc["moonshineEnabled"], true);
    assert_eq!(doc["sunshineEnabled"], false);
    assert_eq!(doc["hiveReferencedInInternalKnowledge"], true);
    assert_eq!(doc["voiceEnabled"], false);
    assert_eq!(doc["fileLibraryAutoReferenceEnabled"], true);
    assert_eq!(doc["connectorSearchEnabled"], true);
    assert_eq!(doc["responsePresentation"], "standard");
}
