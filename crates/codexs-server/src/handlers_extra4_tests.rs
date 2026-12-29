//! handlers_extra4 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。

use std::path::{Path, PathBuf};

use bytes::Bytes;
use codexs_core::account::Account;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use codexs_core::plan::PlanCatalog;
use codexs_core::routes::{RouteManifest, match_route};
use codexs_core::user_settings::UserSettings;
use http::HeaderMap;
use serde_json::Value;

use crate::handlers;
use crate::state::{HandlerCtx, RuntimeData};

const PLUGIN_ID: &str = "plugin_connector_1p_write_like_me";
const PLUGIN_APP: &str = "connector_openai_write_like_me";

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-extra4-{tag}-{}-{nanos}",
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
        services: serde_json::json!({}),
        statsig_raw: Bytes::from_static(b"{}"),
        settings: std::sync::Mutex::new(UserSettings::load(&cfg.data.user_settings).unwrap()),
    }
}

pub(crate) fn setup_with_settings(
    tag: &str,
    settings: &str,
) -> (TempDir, CodexsConfig, RuntimeData) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    std::fs::create_dir_all(&cfg.data.dir).unwrap();
    std::fs::write(&cfg.data.user_settings, settings).unwrap();
    let runtime = build_runtime(&cfg);
    (dir, cfg, runtime)
}

pub(crate) fn setup(tag: &str) -> (TempDir, CodexsConfig, RuntimeData) {
    setup_with_settings(tag, "{}")
}

async fn call_with_query(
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

pub(crate) async fn call(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &str,
) -> Value {
    call_with_query(name, runtime, cfg, method, path, "", body).await
}

pub(crate) async fn call_bytes(
    name: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    body: &[u8],
) -> Value {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method,
        path,
        query: "",
        headers: &headers,
        body,
    };
    let response = handlers::dispatch(name, &ctx)
        .await
        .expect("handler 未注册")
        .expect("handler 返回错误");
    assert_eq!(response.status, 200);
    serde_json::from_slice(&response.body).expect("响应不是 JSON")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("解析 {} 失败：{e}", path.display()))
}

fn response_json(name: &str) -> Value {
    read_json(&repo_root().join("config/responses").join(name))
}

pub(crate) fn manifest() -> RouteManifest {
    RouteManifest::load(&repo_root().join("config/routes.toml")).expect("routes.toml 应可加载")
}

pub(crate) fn matched_id(manifest: &RouteManifest, method: &str, path: &str) -> String {
    match_route(&manifest.routes, "", method, path)
        .unwrap_or_else(|| panic!("未匹配路由：{method} {path}"))
        .route
        .id
        .clone()
}

#[tokio::test]
async fn plugin_write_routes_are_noop_and_non_target_ids_keep_empty() {
    let m = manifest();
    let (_dir, cfg, runtime) = setup("plugin-write");
    for (method, path) in [
        (
            "POST",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/disable",
        ),
        ("POST", "/backend-api/ps/plugins/other/disable"),
        ("POST", "/backend-api/ps/plugins/other/ensure"),
        (
            "POST",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/archive",
        ),
        ("GET", "/backend-api/ps/plugins/other/archive"),
    ] {
        let matched = match_route(&m.routes, "", method, path)
            .unwrap_or_else(|| panic!("未匹配路由：{method} {path}"));
        assert_eq!(
            matched.route.handler, "ps_plugins_write_noop",
            "{method} {path}"
        );
        let doc = call("ps_plugins_write_noop", &runtime, &cfg, method, path, "").await;
        assert_eq!(doc, serde_json::json!({}), "{method} {path}");
    }
    for action in ["enable", "install", "uninstall"] {
        let path = format!("/backend-api/ps/plugins/other/{action}");
        let matched = match_route(&m.routes, "", "POST", &path).expect("写路由应匹配");
        assert_eq!(matched.route.handler, format!("ps_plugins_{action}"));
        let doc = call(&matched.route.handler, &runtime, &cfg, "POST", &path, "{}").await;
        assert_eq!(
            doc,
            serde_json::json!({}),
            "非写作风格 id 的 {action} 应回 {{}}"
        );
    }
    assert_eq!(
        matched_id(
            &m,
            "GET",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me"
        ),
        "ps_plugins_detail"
    );
}

#[tokio::test]
async fn mfa_enroll_and_email_routes_return_consumer_shapes() {
    let m = manifest();
    let enroll = match_route(&m.routes, "", "POST", "/backend-api/accounts/mfa/enroll")
        .expect("mfa enroll 路由应匹配");
    assert_eq!(enroll.route.handler, "accounts_mfa_enroll");
    let (_dir, cfg, runtime) = setup("mfa-email");
    let doc = call(
        "accounts_mfa_enroll",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/accounts/mfa/enroll",
        r#"{"factor_type":"sms","phone_number":"+15550000000"}"#,
    )
    .await;
    assert!(
        doc["session_id"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    assert!(
        doc["factor"]["id"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    for path in [
        "/backend-api/accounts/change_email/begin",
        "/backend-api/accounts/change_email/verify",
        "/backend-api/accounts/add_email/begin",
        "/backend-api/accounts/add_email/verify",
    ] {
        let matched = match_route(&m.routes, "", "POST", path).expect("邮箱路由应匹配");
        assert_eq!(matched.route.handler, "accounts_email_action");
        let doc = call(
            "accounts_email_action",
            &runtime,
            &cfg,
            "POST",
            path,
            r#"{"email":"new@example.test"}"#,
        )
        .await;
        assert_eq!(doc["success"], true, "{path}");
    }
}

#[tokio::test]
async fn subscriptions_renew_routes_return_preview_shape() {
    let m = manifest();
    let (_dir, cfg, runtime) = setup("renew");
    let preview = match_route(
        &m.routes,
        "",
        "GET",
        "/backend-api/subscriptions/renew/preview",
    )
    .expect("renew preview 路由应匹配");
    assert_eq!(preview.route.handler, "subscriptions_renew_action");
    let doc = call_with_query(
        "subscriptions_renew_action",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/subscriptions/renew/preview",
        "account_id=acc-0001",
        "",
    )
    .await;
    assert_eq!(doc["currency"], "USD");
    assert!(doc["renewal_date"].is_null());
    assert!(doc["schedule_replacement_type"].is_null());
    assert!(doc["default_payment_method"].is_null());
    let renew = match_route(&m.routes, "", "POST", "/backend-api/subscriptions/renew")
        .expect("renew 路由应匹配");
    assert_eq!(renew.route.handler, "subscriptions_renew_action");
    let doc = call(
        "subscriptions_renew_action",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/subscriptions/renew",
        r#"{"account_id":"acc-0001"}"#,
    )
    .await;
    assert_eq!(doc["currency"], "USD");
    assert!(doc["renewal_date"].is_null());
}

#[tokio::test]
async fn payments_routes_return_bootstrap_and_success_shapes() {
    let m = manifest();
    let (_dir, cfg, runtime) = setup("payments");
    let bootstrap = match_route(
        &m.routes,
        "",
        "GET",
        "/backend-api/payments/stripe_client_bootstrap",
    )
    .expect("stripe bootstrap 路由应匹配");
    assert_eq!(bootstrap.route.handler, "payments_stripe_client_bootstrap");
    let doc = call(
        "payments_stripe_client_bootstrap",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/payments/stripe_client_bootstrap",
        "",
    )
    .await;
    assert!(
        doc["publishable_key"]
            .as_str()
            .is_some_and(|value| value.starts_with("pk_test"))
    );
    assert_eq!(doc["currency"], "USD");
    assert!(doc["additional_setup_payment_method_types"].is_array());
    for path in [
        "/backend-api/payments/payment_method/default",
        "/backend-api/payments/payment_method/backup",
    ] {
        let matched = match_route(&m.routes, "", "POST", path).expect("支付方式路由应匹配");
        assert_eq!(matched.route.handler, "payments_payment_method_action");
        let doc = call(
            "payments_payment_method_action",
            &runtime,
            &cfg,
            "POST",
            path,
            r#"{"account_id":"acc-0001","payment_method_id":"pm_1"}"#,
        )
        .await;
        assert_eq!(doc["success"], true, "{path}");
    }
    let finalize_path = "/backend-api/payments/payment_method/pm_123/finalize";
    let matched = match_route(&m.routes, "", "POST", finalize_path).expect("finalize 路由应匹配");
    assert_eq!(matched.route.handler, "payments_payment_method_action");
    let doc = call(
        "payments_payment_method_action",
        &runtime,
        &cfg,
        "POST",
        finalize_path,
        r#"{"account_id":"acc-0001","setup_intent_id":"seti_1"}"#,
    )
    .await;
    assert_eq!(doc["success"], true);
    assert_eq!(doc["canonical_payment_method_id"], "pm_123");
    assert_eq!(doc["mandate_status"], "active");
    assert!(
        doc["status"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
}

#[test]
fn plugin_list_responses_are_non_empty_and_include_write_like_me() {
    for name in [
        "ps_plugins_suggested.json",
        "ps_plugins_list.json",
        "ps_plugin_categories_plugins.json",
    ] {
        let doc = response_json(name);
        let plugins = doc["plugins"].as_array().expect("plugins 应为数组");
        assert!(!plugins.is_empty(), "{name} 不应为空");
        let item = plugins
            .iter()
            .find(|plugin| plugin["id"] == PLUGIN_ID)
            .unwrap_or_else(|| panic!("{name} 缺写作风格插件"));
        assert_eq!(item["canonical_app_id"], PLUGIN_APP);
        assert_eq!(item["status"], "ENABLED");
        assert!(item["release"]["interface"].is_object());
        assert!(doc["pagination"]["next_page_token"].is_null());
    }
    let home = response_json("ps_plugins_home.json");
    let sections = home["sections"].as_array().expect("sections 应为数组");
    assert!(!sections.is_empty(), "home 不应为空");
    let section = &sections[0];
    assert!(
        section["id"]
            .as_str()
            .is_some_and(|value| !value.trim().is_empty())
    );
    let plugins = section["plugins"]
        .as_array()
        .expect("section.plugins 应为数组");
    let item = plugins
        .iter()
        .find(|plugin| plugin["id"] == PLUGIN_ID)
        .expect("home 缺写作风格插件");
    assert_eq!(item["display_name"], "Reference my writing style");
    assert_eq!(item["short_description"], "");
    assert_eq!(item["status"], "ENABLED");
    assert_eq!(item["installation_policy"], "AVAILABLE");
    assert_eq!(item["requires_local_executor"], false);
    let featured = response_json("plugins_featured.json");
    let featured = featured.as_array().expect("featured 应为数组");
    assert!(featured.iter().any(|value| value == PLUGIN_ID));
    let batch = response_json("ps_plugins_batch.json");
    let results = batch["results"].as_array().expect("results 应为数组");
    let hit = results
        .iter()
        .find(|entry| entry["requested_plugin_id"] == PLUGIN_ID)
        .expect("batch 缺写作风格结果");
    assert_eq!(hit["plugin"]["id"], PLUGIN_ID);
    assert_eq!(hit["plugin"]["canonical_app_id"], PLUGIN_APP);
    assert!(hit["plugin"]["release"]["interface"]["short_description"].is_string());
}

#[tokio::test]
async fn settings_user_defaults_include_p1_48_keys_and_stored_override() {
    let (_dir, cfg, runtime) = setup("settings-defaults");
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
    assert_eq!(settings["task_suggestions_enabled"], true);
    assert_eq!(settings["connector_search_enabled"], true);
    for key in [
        "file_library_auto_reference",
        "m3m",
        "m3m_opted_out",
        "memory_in_search",
        "moonshine",
        "sunshine",
        "hive_referenced_in_internal_knowledge",
        "image_gen_enabled",
        "business_profile_marketing_email_opt_in",
    ] {
        assert_eq!(settings[key], false, "{key}");
    }
    assert!(
        settings.get("voice_name").is_none(),
        "voice_name 未设置时不应出现（zod 不接受 null）"
    );
    assert_eq!(settings["response_presentation"]["mode"], "rich");
    assert_eq!(settings["instant_answers_enabled"], false);
    assert_eq!(settings["voice_enabled"], false);
    let (_dir2, cfg2, runtime2) = setup_with_settings(
        "settings-override",
        r#"{"task_suggestions_enabled":false,"connector_search_enabled":false}"#,
    );
    let doc2 = call(
        "settings_user",
        &runtime2,
        &cfg2,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    assert_eq!(doc2["settings"]["task_suggestions_enabled"], false);
    assert_eq!(doc2["settings"]["connector_search_enabled"], false);

    // 存储字符串时保留 voice_name。
    let (_dir3, cfg3, runtime3) =
        setup_with_settings("settings-voice-string", r#"{"voice_name":"sol"}"#);
    let doc3 = call(
        "settings_user",
        &runtime3,
        &cfg3,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    assert_eq!(doc3["settings"]["voice_name"], "sol");

    // 存储 null / 非字符串时不回显该键。
    let (_dir4, cfg4, runtime4) =
        setup_with_settings("settings-voice-null", r#"{"voice_name":null}"#);
    let doc4 = call(
        "settings_user",
        &runtime4,
        &cfg4,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    assert!(doc4["settings"].get("voice_name").is_none());

    let (_dir5, cfg5, runtime5) =
        setup_with_settings("settings-voice-number", r#"{"voice_name":123}"#);
    let doc5 = call(
        "settings_user",
        &runtime5,
        &cfg5,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    assert!(doc5["settings"].get("voice_name").is_none());

    // PATCH 写入 null 后，GET 也不回显 null。
    let (_dir6, cfg6, runtime6) = setup("settings-voice-patch-null");
    let patched = call(
        "settings_user",
        &runtime6,
        &cfg6,
        "PATCH",
        "/backend-api/settings/user",
        r#"{"voice_name":null}"#,
    )
    .await;
    assert!(patched["settings"].get("voice_name").is_none());
    let refetched = call(
        "settings_user",
        &runtime6,
        &cfg6,
        "GET",
        "/backend-api/settings/user",
        "",
    )
    .await;
    assert!(refetched["settings"].get("voice_name").is_none());
}

#[tokio::test]
async fn wham_user_rules_get_put_persists_and_increments_revision() {
    let (_dir, cfg, runtime) = setup("user-rules");
    let path = "/backend-api/wham/user-rules";
    let first = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "GET",
        path,
        "kind=custom_instructions&dotId=dot-1",
        "",
    )
    .await;
    assert_eq!(first["dotId"], "dot-1");
    assert_eq!(first["instructions"], "");
    assert_eq!(first["revision"].as_i64(), Some(0));
    let ws = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "GET",
        path,
        "kind=custom_instructions&workspacePresenceOnly=true",
        "",
    )
    .await;
    assert_eq!(ws["hasWorkspaceInstructions"], false);
    let put = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "PUT",
        path,
        "",
        r#"{"kind":"custom_instructions","dotId":"dot-1","instructions":"hello","expectedRevision":0}"#,
    )
    .await;
    assert_eq!(put["dotId"], "dot-1");
    assert_eq!(put["instructions"], "hello");
    let rev1 = put["revision"].as_i64().expect("revision 应为数字");
    assert!(rev1 > 0);
    let file = cfg.data.dir.join("fake_user_rules.json");
    assert!(file.is_file(), "user-rules 应落盘");
    let stored: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).expect("落盘 JSON 应合法");
    assert_eq!(stored["dotId"], "dot-1");
    assert_eq!(stored["instructions"], "hello");
    assert_eq!(stored["rules"]["dot-1"]["revision"].as_i64(), Some(rev1));
    let second = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "GET",
        path,
        "kind=custom_instructions&dotId=dot-1",
        "",
    )
    .await;
    assert_eq!(second["instructions"], "hello");
    assert_eq!(second["revision"].as_i64(), Some(rev1));
    let put2 = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "PUT",
        path,
        "",
        r#"{"kind":"custom_instructions","dotId":"dot-1","instructions":"world","expectedRevision":10}"#,
    )
    .await;
    assert!(put2["revision"].as_i64().unwrap() > 10);
    assert_eq!(put2["instructions"], "world");
    let other = call_with_query(
        "wham_user_rules",
        &runtime,
        &cfg,
        "GET",
        path,
        "kind=custom_instructions&dotId=dot-2",
        "",
    )
    .await;
    assert_eq!(other["dotId"], "dot-2");
    assert_eq!(other["instructions"], "");
    assert_eq!(other["revision"].as_i64(), Some(0));
}

#[test]
fn route_manifest_wires_task_202_routes() {
    let m = manifest();
    let cases = [
        (
            "POST",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/disable",
            "ps_plugins_disable",
            "ps_plugins_write_noop",
        ),
        (
            "POST",
            "/backend-api/ps/plugins/other/ensure",
            "ps_plugins_ensure",
            "ps_plugins_write_noop",
        ),
        (
            "POST",
            "/backend-api/ps/plugins/plugin_connector_1p_write_like_me/archive",
            "ps_plugins_archive",
            "ps_plugins_write_noop",
        ),
        (
            "GET",
            "/backend-api/ps/plugins/other/archive",
            "ps_plugins_archive_get",
            "ps_plugins_write_noop",
        ),
        (
            "GET",
            "/backend-api/payments/stripe_client_bootstrap",
            "payments_stripe_client_bootstrap",
            "payments_stripe_client_bootstrap",
        ),
        (
            "POST",
            "/backend-api/payments/payment_method/pm_123/finalize",
            "payments_payment_method_finalize",
            "payments_payment_method_action",
        ),
        (
            "GET",
            "/backend-api/wham/user-rules",
            "wham_user_rules",
            "wham_user_rules",
        ),
        (
            "PUT",
            "/backend-api/wham/user-rules",
            "wham_user_rules",
            "wham_user_rules",
        ),
    ];
    for (method, path, id, handler) in cases {
        let matched = match_route(&m.routes, "", method, path)
            .unwrap_or_else(|| panic!("未匹配路由：{method} {path}"));
        assert_eq!(matched.route.id, id, "{method} {path}");
        assert_eq!(matched.route.handler, handler, "{method} {path}");
    }
    for (method, path, id) in [
        (
            "GET",
            "/backend-api/ps/plugins/suggested/codex",
            "ps_plugins_suggested",
        ),
        ("GET", "/backend-api/ps/plugins/list", "ps_plugins_list"),
        ("GET", "/backend-api/ps/plugins/home", "ps_plugins_home"),
        ("GET", "/backend-api/plugins/featured", "plugins_featured"),
        (
            "GET",
            "/backend-api/ps/plugin-categories/featured/plugins",
            "ps_plugin_categories_plugins",
        ),
    ] {
        assert_eq!(matched_id(&m, method, path), id, "{method} {path}");
    }
}

#[cfg(test)]
#[path = "handlers_schema_tests.rs"]
mod schema_tests;
