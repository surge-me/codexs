//! handlers_plugins 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。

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
use crate::handlers_plugins::{PLUGIN_APP, PLUGIN_ID, PLUGIN_MARKETPLACE, PLUGIN_NAME};
use crate::state::{HandlerCtx, RuntimeData};

const CANON_PATH: &str = "/backend-api/ps/plugins/canonical-app/connector_openai_write_like_me";
const INSTALLED_PATH: &str = "/backend-api/ps/plugins/installed";
const DETAIL_PATH: &str = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me";
const ENABLE_PATH: &str = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/enable";
const INSTALL_PATH: &str = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/install";
const UNINSTALL_PATH: &str = "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/uninstall";

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-plugins-{tag}-{}-{nanos}",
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

#[rustfmt::skip] fn test_config(dir: &Path) -> CodexsConfig {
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
            codex_exe: dir.join("codex"), official_codex_home: Default::default(),
        }, upstream: Default::default(),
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

fn setup(tag: &str) -> (TempDir, CodexsConfig, RuntimeData) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    std::fs::create_dir_all(&cfg.data.dir).unwrap();
    std::fs::write(&cfg.data.user_settings, "{}").unwrap();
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

fn assert_release_interface(plugin: &Value) {
    let release = &plugin["release"];
    assert_eq!(release["display_name"], "Reference my writing style");
    assert_eq!(release["description"], "");
    assert_eq!(release["version"], "1.0.0");
    assert_eq!(release["keywords"], json!([]));
    assert_eq!(release["app_ids"], json!([]));
    assert_eq!(release["app_templates"], json!([]));
    assert_eq!(release["skills"], json!([]));
    assert_eq!(release["mcp_servers"], json!([]));
    assert_eq!(release["requires_local_executor"], false);
    let interface = &release["interface"];
    assert_eq!(interface["display_name"], "Reference my writing style");
    assert_eq!(interface["short_description"], "");
    assert_eq!(interface["long_description"], "");
    assert_eq!(interface["developer_name"], "OpenAI");
    assert!(interface["category"].is_null());
    assert_eq!(interface["capabilities"], json!([]));
    assert!(interface["logo_url"].is_null());
    assert!(interface["logo_url_dark"].is_null());
    assert!(interface["composer_icon_url"].is_null());
    assert!(interface["composer_icon_dark_url"].is_null());
    assert!(interface["privacy_policy_url"].is_null());
    assert!(interface["terms_of_service_url"].is_null());
    assert!(interface["website_url"].is_null());
    assert_eq!(interface["screenshot_urls"], json!([]));
    assert!(plugin.get("authentication_policy").is_none());
}

#[tokio::test]
async fn initial_plugin_endpoints_follow_contract() {
    let (_dir, cfg, runtime) = setup("initial");
    let canon = call(
        "plugin_canonical_app",
        &runtime,
        &cfg,
        "GET",
        CANON_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(canon["plugin_id"], PLUGIN_ID);
    let plugin = &canon["plugin"];
    assert_eq!(plugin["id"], PLUGIN_ID);
    assert_eq!(plugin["name"], PLUGIN_NAME);
    assert_eq!(plugin["canonical_app_id"], PLUGIN_APP);
    assert_eq!(plugin["status"], "ENABLED");
    assert!(plugin["disabled_reason"].is_null());
    assert_eq!(plugin["installation_policy"], "AVAILABLE");
    assert_eq!(plugin["disabled_skill_names"], json!([]));
    assert_release_interface(plugin);
    assert!(plugin.get("enabled").is_none(), "未安装时不应含 enabled 键");
    assert!(plugin.get("installed_at").is_none());

    let installed = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(
        installed,
        json!({"plugins": [], "pagination": {"next_page_token": null}})
    );

    let detail = call(
        "plugin_detail",
        &runtime,
        &cfg,
        "GET",
        DETAIL_PATH,
        "includeSharePrincipals=false",
        "",
    )
    .await;
    assert_eq!(detail["id"], PLUGIN_ID);
    assert_eq!(detail["name"], PLUGIN_NAME);
    assert_eq!(detail["canonical_app_id"], PLUGIN_APP);
    assert_eq!(detail["status"], "ENABLED");
    assert_eq!(detail["installation_policy"], "AVAILABLE");
    assert!(
        detail.get("plugin").is_none(),
        "detail 应为顶层 raw，不包裹 plugin"
    );
    assert!(detail.get("enabled").is_none());
    assert!(detail.get("installed_at").is_none());
    assert_release_interface(&detail);
    assert_eq!(PLUGIN_MARKETPLACE, "openai-curated-remote");
}

#[tokio::test]
async fn install_enable_uninstall_flow_persists_state() {
    let (_dir, cfg, runtime) = setup("flow");
    let state_path = cfg.data.dir.join("fake_plugins.json");

    let install = call(
        "ps_plugins_install",
        &runtime,
        &cfg,
        "POST",
        INSTALL_PATH,
        "includeAppsNeedingAuth=true",
        r#"{"install_attempt_id":"00000000-0000-0000-0000-000000000000"}"#,
    )
    .await;
    assert_eq!(install, json!({"app_ids_needing_auth": []}));

    let saved = read_json(&state_path);
    assert_eq!(saved["installed"], true);
    assert_eq!(saved["enabled"], true);
    let installed_at = saved["installed_at"]
        .as_str()
        .expect("installed_at 应为字符串")
        .to_string();
    assert!(installed_at.ends_with('Z'));

    let installed = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    let plugins = installed["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 1);
    let item = &plugins[0];
    assert_eq!(item["id"], PLUGIN_ID);
    assert_eq!(item["canonical_app_id"], PLUGIN_APP);
    assert_eq!(item["enabled"], true);
    assert_eq!(item["installed_at"], installed_at);
    assert_eq!(installed["pagination"]["next_page_token"], Value::Null);
    assert_release_interface(item);

    let canon = call(
        "plugin_canonical_app",
        &runtime,
        &cfg,
        "GET",
        CANON_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(canon["plugin_id"], PLUGIN_ID);
    assert_eq!(canon["plugin"]["enabled"], true);
    assert_eq!(canon["plugin"]["installed_at"], installed_at);

    let detail = call(
        "plugin_detail",
        &runtime,
        &cfg,
        "GET",
        DETAIL_PATH,
        "includeSharePrincipals=false",
        "",
    )
    .await;
    assert_eq!(&detail, item);

    let enable = call(
        "ps_plugins_enable",
        &runtime,
        &cfg,
        "POST",
        ENABLE_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(enable, json!({}));
    let after_enable = read_json(&state_path);
    assert_eq!(after_enable["enabled"], true);
    assert_eq!(after_enable["installed_at"], installed_at);
    let detail_after_enable =
        call("plugin_detail", &runtime, &cfg, "GET", DETAIL_PATH, "", "").await;
    assert_eq!(detail_after_enable["enabled"], true);
    assert_eq!(detail_after_enable["installed_at"], installed_at);

    // 重新加载后仍保持已安装状态。
    let reloaded = build_runtime(&cfg);
    let reloaded_installed = call(
        "ps_plugins_installed",
        &reloaded,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(reloaded_installed["plugins"].as_array().unwrap().len(), 1);
    assert_eq!(reloaded_installed["plugins"][0]["enabled"], true);
    assert_eq!(
        reloaded_installed["plugins"][0]["installed_at"],
        installed_at
    );

    let uninstall = call(
        "ps_plugins_uninstall",
        &runtime,
        &cfg,
        "POST",
        UNINSTALL_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(uninstall, json!({}));
    let after_uninstall = read_json(&state_path);
    assert_eq!(after_uninstall["installed"], false);
    assert_eq!(after_uninstall["enabled"], false);
    assert!(after_uninstall["installed_at"].is_null());

    let installed_after = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(installed_after["plugins"], json!([]));
    let canon_after = call(
        "plugin_canonical_app",
        &runtime,
        &cfg,
        "GET",
        CANON_PATH,
        "",
        "",
    )
    .await;
    assert!(canon_after["plugin"].get("enabled").is_none());
    assert!(canon_after["plugin"].get("installed_at").is_none());
    let detail_after = call("plugin_detail", &runtime, &cfg, "GET", DETAIL_PATH, "", "").await;
    assert!(detail_after.get("enabled").is_none());

    let reloaded_after = build_runtime(&cfg);
    let empty = call(
        "ps_plugins_installed",
        &reloaded_after,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(empty["plugins"], json!([]));
}

#[tokio::test]
async fn enable_sets_enabled_true_for_installed_plugin() {
    let (_dir, cfg, runtime) = setup("enable");
    let state_path = cfg.data.dir.join("fake_plugins.json");
    std::fs::write(
        &state_path,
        r#"{"installed":true,"enabled":false,"installed_at":"2026-12-25T00:00:00.000Z"}"#,
    )
    .unwrap();

    let before = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(before["plugins"][0]["enabled"], false);
    assert_eq!(
        before["plugins"][0]["installed_at"],
        "2026-12-25T00:00:00.000Z"
    );

    let response = call(
        "ps_plugins_enable",
        &runtime,
        &cfg,
        "POST",
        ENABLE_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(response, json!({}));
    let saved = read_json(&state_path);
    assert_eq!(saved["installed"], true);
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["installed_at"], "2026-12-25T00:00:00.000Z");
    let after = call("plugin_detail", &runtime, &cfg, "GET", DETAIL_PATH, "", "").await;
    assert_eq!(after["enabled"], true);
}

#[tokio::test]
async fn disable_skill_links_installed_plugin_disabled_skill_names() {
    let (_dir, cfg, runtime) = setup("installed-skills");
    std::fs::write(
        cfg.data.dir.join("fake_plugins.json"),
        r#"{"installed":true,"enabled":true,"installed_at":"2026-12-26T00:00:00.000Z"}"#,
    )
    .unwrap();

    let installed_before = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(
        installed_before["plugins"][0]["disabled_skill_names"],
        json!([])
    );

    let disable = format!("{DETAIL_PATH}/skills/write_like_me/disable");
    let response = call("ps_skill", &runtime, &cfg, "POST", &disable, "", "{}").await;
    assert_eq!(response, json!({}));

    let installed = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    let item = &installed["plugins"][0];
    assert_eq!(item["id"], PLUGIN_ID);
    assert_eq!(item["disabled_skill_names"], json!(["write_like_me"]));

    // 与 plugin_detail / canonical-app 同源。
    let detail = call("plugin_detail", &runtime, &cfg, "GET", DETAIL_PATH, "", "").await;
    assert_eq!(detail["disabled_skill_names"], json!(["write_like_me"]));
    let canon = call(
        "plugin_canonical_app",
        &runtime,
        &cfg,
        "GET",
        CANON_PATH,
        "",
        "",
    )
    .await;
    assert_eq!(
        canon["plugin"]["disabled_skill_names"],
        json!(["write_like_me"])
    );

    let enable = format!("{DETAIL_PATH}/skills/write_like_me/enable");
    let response = call("ps_skill", &runtime, &cfg, "POST", &enable, "", "{}").await;
    assert_eq!(response, json!({}));
    let installed_after = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(
        installed_after["plugins"][0]["disabled_skill_names"],
        json!([])
    );
}

#[tokio::test]
async fn bazaar_profile_route_accepts_any_method_with_empty_body() {
    let (_dir, cfg, runtime) = setup("bazaar-profile");
    let path = "/backend-api/bazaar/profile";
    for method in ["GET", "DELETE", "POST", "PATCH", "PUT"] {
        let body = call("profiles_bazaar", &runtime, &cfg, method, path, "", "").await;
        assert_eq!(body, json!({}), "{method} {path}");
    }
}

#[tokio::test]
async fn payment_method_get_keeps_legacy_empty_object() {
    let (_dir, cfg, runtime) = setup("payment-method");
    let path = "/backend-api/payments/payment_method";
    for method in ["GET", "PATCH", "PUT", "DELETE"] {
        let body = call("payments_wallet", &runtime, &cfg, method, path, "", "").await;
        assert_eq!(body, json!({}), "{method} {path}");
    }
    let post = call(
        "payments_wallet",
        &runtime,
        &cfg,
        "POST",
        path,
        "",
        r#"{"account_id":"acc-1"}"#,
    )
    .await;
    assert_eq!(
        post,
        json!({"status": "not_required", "client_secret": null})
    );
}

#[tokio::test]
async fn memories_status_returns_success_for_any_method() {
    let (_dir, cfg, runtime) = setup("memories-status");
    let path = "/backend-api/memories/mem_1/status";
    for method in ["GET", "PATCH", "PUT", "POST", "DELETE"] {
        let body = call("memories_item", &runtime, &cfg, method, path, "", "").await;
        assert_eq!(body, json!({"success": true}), "{method} {path}");
    }
}

#[tokio::test]
async fn other_plugin_ids_keep_legacy_behavior() {
    let (_dir, cfg, runtime) = setup("others");
    let canon = call(
        "plugin_canonical_app",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/ps/plugins/canonical-app/other_app",
        "",
        "",
    )
    .await;
    assert_eq!(canon["plugin"]["id"], "plugin_local");
    assert!(canon.get("plugin_id").is_none());

    let detail = call(
        "plugin_detail",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/ps/plugins/plugin_other",
        "",
        "",
    )
    .await;
    assert_eq!(detail["plugin"]["id"], "plugin_other");
    assert!(detail["plugin"]["canonical_app_id"].is_null());

    for (name, path) in [
        (
            "ps_plugins_enable",
            "/backend-api/ps/plugins/plugin_other/enable",
        ),
        (
            "ps_plugins_install",
            "/backend-api/ps/plugins/plugin_other/install",
        ),
        (
            "ps_plugins_uninstall",
            "/backend-api/ps/plugins/plugin_other/uninstall",
        ),
    ] {
        let response = call(name, &runtime, &cfg, "POST", path, "", "").await;
        assert_eq!(response, json!({}), "{name} 其它 plugin_id 应回落 {{}}");
    }
    assert!(!cfg.data.dir.join("fake_plugins.json").exists());
    let installed = call(
        "ps_plugins_installed",
        &runtime,
        &cfg,
        "GET",
        INSTALLED_PATH,
        "limit=1000",
        "",
    )
    .await;
    assert_eq!(installed["plugins"], json!([]));
}

#[test]
fn routes_manifest_wires_plugin_and_p0_routes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = codexs_core::routes::RouteManifest::load(&root.join("config/routes.toml"))
        .expect("routes.toml 应可加载");
    let index = |id: &str| {
        manifest
            .routes
            .iter()
            .position(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"))
    };
    let route = |id: &str| &manifest.routes[index(id)];

    let installed = route("ps_plugins_installed");
    assert_eq!(installed.handler, "ps_plugins_installed");
    assert!(installed.body.is_none());
    assert_eq!(
        route("ps_plugins_canonical_app").handler,
        "plugin_canonical_app"
    );
    assert_eq!(route("ps_plugins_detail").handler, "plugin_detail");
    for (id, handler, suffix) in [
        ("ps_plugins_enable", "ps_plugins_enable", "enable"),
        ("ps_plugins_install", "ps_plugins_install", "install"),
        ("ps_plugins_uninstall", "ps_plugins_uninstall", "uninstall"),
    ] {
        let item = route(id);
        assert_eq!(item.handler, handler);
        assert_eq!(item.method, "POST");
        assert_eq!(
            item.path,
            format!("/backend-api/ps/plugins/{{plugin_id}}/{suffix}")
        );
        assert!(item.body.is_none());
        assert!(
            index(id) < index("ps_plugins_detail"),
            "{id} 必须排在通用 detail 路由之前"
        );
    }

    for (id, path) in [
        ("celsius_ws_user", "/backend-api/celsius/ws/user"),
        (
            "wham_analytics_events_events",
            "/backend-api/wham/analytics-events/events",
        ),
    ] {
        let item = route(id);
        assert_eq!(item.path, path);
        assert_eq!(item.method, "*");
        assert_eq!(item.handler, "static");
        let expected_body = format!("{id}.json");
        assert_eq!(item.body.as_deref(), Some(expected_body.as_str()));
        assert_eq!(
            read_json(&root.join("config/responses").join(&expected_body)),
            json!({})
        );
    }

    // TASK-212 低-5：移除被永久遮蔽的静态路由 `ps_connectors_by_template`，只保留动态路由。
    let by_template = route("ps_connectors_by_template_live");
    assert_eq!(by_template.path, "/backend-api/ps/connectors/by-template");
    assert_eq!(by_template.method, "*");
    assert_eq!(by_template.handler, "ps_plugin_admin");
    assert!(by_template.body.is_none());
    assert!(
        manifest
            .routes
            .iter()
            .all(|route| route.id != "ps_connectors_by_template"),
        "死路由 ps_connectors_by_template 应已移除"
    );
    assert!(
        !root
            .join("config/responses/ps_connectors_by_template.json")
            .exists()
    );

    // TASK-200 将 aip_connectors_detail 由 static 改为动态 handler。
    let aip_detail = route("aip_connectors_detail");
    assert_eq!(
        aip_detail.path,
        "/backend-api/aip/connectors/{connector_id}"
    );
    assert_eq!(aip_detail.method, "*");
    assert_eq!(aip_detail.handler, "aip_connector_detail");
    assert!(aip_detail.body.is_none());

    // `wham_predictions_config.json` 是用户可在 codexs-ui 里切换的开关（线上状态会被改写），
    // 这里断言客户端 cumberbatch 配置 schema 的必需字段（缺任一字段主进程 zod 解析失败，
    // 预测直接报 `Prediction configuration unavailable`），以及本轮交付的可选字段
    // （`prompt_with_schema` 要求 suggestion JSON、`unsupported_models` 字符串数组、两个采样率 0..1），不绑定当前开关值。
    let predictions = read_json(&root.join("config/responses/wham_predictions_config.json"));
    assert!(
        predictions["is_enabled"].is_boolean(),
        "predictions={predictions}"
    );
    for key in ["prompt", "prompt_version"] {
        assert!(
            predictions[key]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty()),
            "缺 {key}：predictions={predictions}"
        );
    }
    assert!(
        predictions["prediction_reasoning_effort"].is_string(),
        "缺 prediction_reasoning_effort：predictions={predictions}"
    );
    assert!(
        predictions["prompt_with_schema"]
            .as_str()
            .is_some_and(|text| text.contains("\"suggestion\"")),
        "prompt_with_schema 应要求 suggestion JSON：predictions={predictions}"
    );
    assert!(
        predictions["unsupported_models"]
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string)),
        "unsupported_models 应为字符串数组：predictions={predictions}"
    );
    for key in ["live_sample_rate", "catch_up_sample_rate"] {
        let rate = predictions[key]
            .as_f64()
            .unwrap_or_else(|| panic!("缺 {key}：predictions={predictions}"));
        assert!(
            (0.0..=1.0).contains(&rate),
            "{key} 越界：predictions={predictions}"
        );
    }

    // TASK-210：`/bazaar/profile` 方法对齐旧兜底（`*`；非 DELETE 也回 200 `{}`）。
    let bazaar_profile = route("bazaar_profile");
    assert_eq!(bazaar_profile.path, "/backend-api/bazaar/profile");
    assert_eq!(bazaar_profile.method, "*");
    assert_eq!(bazaar_profile.handler, "profiles_bazaar");
    assert!(bazaar_profile.body.is_none());
    let mt = route("models_catalog_trailing");
    assert_eq!(mt.path, "/backend-api/models/");
    assert_eq!(mt.method, "*");
    assert_eq!(mt.handler, "models_catalog");
    assert!(index("models_catalog") < index("models_catalog_trailing"));
    let sg = route("wham_statsig_bootstrap_get");
    assert_eq!(sg.path, "/backend-api/wham/statsig/bootstrap");
    assert_eq!(sg.method, "GET");
    assert_eq!(sg.handler, "statsig_bootstrap");
}
