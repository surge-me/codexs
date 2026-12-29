//! handlers_extra3 的单元测试（由 main.rs 以 `#[cfg(test)]` 引入）。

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
use serde_json::{Value, json};

use crate::handlers;
use crate::state::{HandlerCtx, RuntimeData};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-extra3-{tag}-{}-{nanos}",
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
    body: &str,
) -> Value {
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

fn manifest() -> RouteManifest {
    RouteManifest::load(&repo_root().join("config/routes.toml")).expect("routes.toml 应可加载")
}

fn matched_id(manifest: &RouteManifest, method: &str, path: &str) -> String {
    match_route(&manifest.routes, "", method, path)
        .unwrap_or_else(|| panic!("未匹配路由：{method} {path}"))
        .route
        .id
        .clone()
}

#[tokio::test]
async fn memories_item_delete_and_get_shapes() {
    let (_dir, cfg, runtime) = setup("memories-item");
    let deleted = call(
        "memories_item",
        &runtime,
        &cfg,
        "DELETE",
        "/backend-api/memories/mem_1",
        "",
    )
    .await;
    assert_eq!(deleted, json!({"success": true}));

    let fetched = call(
        "memories_item",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/memories/mem_1",
        "",
    )
    .await;
    assert_eq!(
        fetched,
        json!({
            "id": "mem_1",
            "content": "",
            "status": "saved",
            "created_at": "",
            "updated_at": "",
        })
    );

    let decoded = call(
        "memories_item",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/memories/mem%20one",
        "",
    )
    .await;
    assert_eq!(decoded["id"], "mem one");
}

#[tokio::test]
async fn trusted_contact_get_post_delete_shapes() {
    let (_dir, cfg, runtime) = setup("trusted-contact");
    let listed = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/trusted_contact",
        "",
    )
    .await;
    assert_eq!(listed, json!({"contacts": []}));
    let deleted = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "DELETE",
        "/backend-api/trusted_contact",
        "",
    )
    .await;
    assert_eq!(deleted, json!({"contacts": []}));

    let created = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/trusted_contact",
        r#"{"name":"张三","email":"a@example.com","phone_number":"+86","relationship":"朋友"}"#,
    )
    .await;
    assert_eq!(
        created,
        json!({
            "trusted_contact_id": "tc_local_1",
            "status": "pending",
            "name": "张三",
            "email": "a@example.com",
            "phone_number": "+86",
            "relationship": "朋友",
        })
    );

    let empty = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/trusted_contact",
        "",
    )
    .await;
    assert_eq!(
        empty,
        json!({
            "trusted_contact_id": "tc_local_1",
            "status": "pending",
            "name": "",
            "email": "",
            "phone_number": null,
            "relationship": null,
        })
    );

    // 非 JSON body 与非字符串 name 不崩，按旧后端回落空串。
    let invalid = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "PATCH",
        "/backend-api/trusted_contact",
        r#"{"name":123,"email":null}"#,
    )
    .await;
    assert_eq!(invalid["name"], "");
    assert_eq!(invalid["email"], "");
    let garbage = call(
        "trusted_contact",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/trusted_contact",
        "not-json",
    )
    .await;
    assert_eq!(garbage["trusted_contact_id"], "tc_local_1");
    assert_eq!(garbage["name"], "");
}

#[tokio::test]
async fn aip_connector_and_v2_handlers_shapes() {
    let (_dir, cfg, runtime) = setup("aip");
    let detail = call(
        "aip_connector_detail",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/aip/connectors/connector_test",
        "",
    )
    .await;
    assert_eq!(
        detail,
        json!({
            "id": "connector_test",
            "name": "connector_test",
            "description": "",
            "connector_type": "SERVICE",
            "service": "",
            "status": "ACTIVE",
            "base_url": null,
            "logo_url": null,
            "owners": [],
            "actions": [],
            "supported_auth": [],
            "mcp_events": [],
            "is_enabled": true,
            "visibility": "LISTED",
        })
    );
    let decoded = call(
        "aip_connector_detail",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/aip/connectors/conn%20id",
        "",
    )
    .await;
    assert_eq!(decoded["id"], "conn id");
    let links = call(
        "aip_connector_detail",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/aip/connectors/links",
        "",
    )
    .await;
    assert_eq!(links, json!({}));

    let link = call(
        "aip_connector_link",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/aip/connectors/c1/link",
        "",
    )
    .await;
    assert_eq!(link, json!({"link": null}));
    let tos = call(
        "aip_connector_tos",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/aip/connectors/c1/tos",
        "",
    )
    .await;
    assert_eq!(tos, json!({}));
    let auth = call(
        "ps_v2_connector_auth_methods",
        &runtime,
        &cfg,
        "GET",
        "/backend-api/ps/v2/connectors/c1/auth_methods",
        "",
    )
    .await;
    assert_eq!(auth, json!({"auth_methods": []}));
}

#[test]
fn routes_match_specific_paths_before_wildcards() {
    let manifest = manifest();
    let cases = [
        (
            "GET",
            "/backend-api/memories/about_you/summary",
            "memories_about_you_summary",
        ),
        (
            "POST",
            "/backend-api/memories/about_you/summary",
            "memories_about_you_summary",
        ),
        (
            "GET",
            "/backend-api/memories/about_you/summary/checksum",
            "memories_about_you_summary_checksum",
        ),
        (
            "POST",
            "/backend-api/memories/about_you/summary/cache/delete",
            "memories_about_you_summary_cache_delete",
        ),
        (
            "GET",
            "/backend-api/memories/about_you/selection_correction_actions",
            "memories_about_you_selection_correction_actions",
        ),
        (
            "POST",
            "/backend-api/memories/about_you/correction",
            "memories_about_you_correction",
        ),
        ("DELETE", "/backend-api/memories/mem_1", "memories_item"),
        ("GET", "/backend-api/memories/mem_1", "memories_item"),
        ("GET", "/backend-api/memories", "memories"),
        (
            "GET",
            "/backend-api/aip/connectors/links/list_accessible",
            "aip_connectors_links_list_accessible",
        ),
        (
            "GET",
            "/backend-api/aip/connectors/c1/link",
            "aip_connector_link",
        ),
        (
            "GET",
            "/backend-api/aip/connectors/c1/tos",
            "aip_connector_tos",
        ),
        (
            "GET",
            "/backend-api/aip/connectors/connector_test",
            "aip_connectors_detail",
        ),
        ("GET", "/backend-api/ps/plugins/search", "ps_plugins_search"),
        (
            "POST",
            "/backend-api/ps/plugins/search",
            "ps_plugins_search",
        ),
        (
            "GET",
            "/backend-api/ps/plugins/workspace/shared",
            "ps_plugins_workspace_shared",
        ),
        (
            "GET",
            "/backend-api/ps/plugins/workspace/template-instances",
            "ps_plugins_workspace_template_instances",
        ),
        ("POST", "/backend-api/ps/apps/batch", "ps_apps_batch"),
        (
            "GET",
            "/backend-api/ps/v2/connectors/c1/auth_methods",
            "ps_v2_connector_auth_methods",
        ),
        ("GET", "/backend-api/trusted_contact", "trusted_contact"),
        ("POST", "/backend-api/trusted_contact", "trusted_contact"),
        ("DELETE", "/backend-api/trusted_contact", "trusted_contact"),
        (
            "GET",
            "/backend-api/trusted_contact/enabled",
            "trusted_contact_enabled",
        ),
        (
            "GET",
            "/backend-api/settings/age_verification_enabled",
            "settings_age_verification_enabled",
        ),
        (
            "POST",
            "/backend-api/settings/clear_is_adult_caches",
            "settings_clear_is_adult_caches",
        ),
        (
            "POST",
            "/backend-api/settings/announcement_viewed",
            "settings_announcement_viewed",
        ),
        (
            "PATCH",
            "/backend-api/settings/user_tpp_last_used_model_config",
            "settings_user_tpp_last_used_model_config",
        ),
        (
            "POST",
            "/backend-api/settings/clear_account_user_memory",
            "settings_clear_account_user_memory",
        ),
    ];
    for (method, path, expected) in cases {
        assert_eq!(
            matched_id(&manifest, method, path),
            expected,
            "{method} {path}"
        );
    }

    let index = |id: &str| {
        manifest
            .routes
            .iter()
            .position(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"))
    };
    for specific in [
        "memories_about_you_summary",
        "memories_about_you_summary_checksum",
        "memories_about_you_selection_correction_actions",
        "memories_about_you_correction",
    ] {
        assert!(
            index(specific) < index("memories_item"),
            "{specific} 应在 memories_item 之前"
        );
    }
    for specific in [
        "aip_connectors_links_list_accessible",
        "aip_connector_link",
        "aip_connector_tos",
    ] {
        assert!(
            index(specific) < index("aip_connectors_detail"),
            "{specific} 应在 aip_connectors_detail 之前"
        );
    }
    for specific in [
        "ps_plugins_search",
        "ps_plugins_workspace_shared",
        "ps_plugins_workspace_template_instances",
    ] {
        assert!(
            index(specific) < index("ps_plugins_detail"),
            "{specific} 应在 ps_plugins_detail 之前"
        );
    }
    let detail_route = &manifest.routes[index("aip_connectors_detail")];
    assert_eq!(detail_route.handler, "aip_connector_detail");
    assert!(detail_route.body.is_none());
}

#[test]
fn static_responses_match_contract() {
    let manifest = manifest();
    let expected = [
        (
            "memories",
            "/backend-api/memories",
            "memories.json",
            json!({"memories": [], "memory_entries": [], "memory_max_tokens": 0, "memory_num_tokens": 0}),
        ),
        (
            "memories_about_you_summary",
            "/backend-api/memories/about_you/summary",
            "memories_about_you_summary.json",
            json!({
                "sections": [],
                "sectionChanges": [],
                "section_changes": [],
                "debugConversationId": null,
                "debug_conversation_id": null,
                "emptyStateMessage": "",
                "empty_state_message": "",
                "generatedAtIso": "",
                "generated_at_iso": "",
                "sourceChecksum": null,
                "source_checksum": null,
            }),
        ),
        (
            "memories_about_you_summary_checksum",
            "/backend-api/memories/about_you/summary/checksum",
            "memories_about_you_summary_checksum.json",
            json!({
                "cachedGeneratedAtIso": null,
                "cachedSourceChecksum": null,
                "isStale": false,
                "sourceChecksum": null,
            }),
        ),
        (
            "memories_about_you_summary_cache_delete",
            "/backend-api/memories/about_you/summary/cache/delete",
            "memories_about_you_summary_cache_delete.json",
            json!({}),
        ),
        (
            "memories_about_you_selection_correction_actions",
            "/backend-api/memories/about_you/selection_correction_actions",
            "memories_about_you_selection_correction_actions.json",
            json!({"schemaVersion": 1, "actions": []}),
        ),
        (
            "memories_about_you_correction",
            "/backend-api/memories/about_you/correction",
            "memories_about_you_correction.json",
            json!({"ok": true, "assistant_response": "", "section_changes": [], "updated_sections": []}),
        ),
        (
            "ps_plugins_search",
            "/backend-api/ps/plugins/search",
            "ps_plugins_search.json",
            json!({"plugins": [], "pagination": {"next_page_token": null}, "auth_capability_connector_ids": []}),
        ),
        (
            "ps_plugins_workspace_shared",
            "/backend-api/ps/plugins/workspace/shared",
            "ps_plugins_workspace_shared.json",
            json!({"plugins": [], "pagination": {"next_page_token": null}}),
        ),
        (
            "ps_plugins_workspace_template_instances",
            "/backend-api/ps/plugins/workspace/template-instances",
            "ps_plugins_workspace_template_instances.json",
            json!({"instances": [], "pagination": {"next_page_token": null}}),
        ),
        (
            "ps_apps_batch",
            "/backend-api/ps/apps/batch",
            "ps_apps_batch.json",
            json!({"apps": []}),
        ),
        (
            "aip_connectors_links_list_accessible",
            "/backend-api/aip/connectors/links/list_accessible",
            "aip_connectors_links_list_accessible.json",
            json!({"links": []}),
        ),
        (
            "settings_age_verification_enabled",
            "/backend-api/settings/age_verification_enabled",
            "settings_age_verification_enabled.json",
            json!({"enabled": false}),
        ),
        (
            "settings_clear_is_adult_caches",
            "/backend-api/settings/clear_is_adult_caches",
            "settings_clear_is_adult_caches.json",
            json!({}),
        ),
        (
            "settings_announcement_viewed",
            "/backend-api/settings/announcement_viewed",
            "settings_announcement_viewed.json",
            json!({}),
        ),
        (
            "settings_user_tpp_last_used_model_config",
            "/backend-api/settings/user_tpp_last_used_model_config",
            "settings_user_tpp_last_used_model_config.json",
            json!({"success": true}),
        ),
        (
            "settings_clear_account_user_memory",
            "/backend-api/settings/clear_account_user_memory",
            "settings_clear_account_user_memory.json",
            json!({"success": true}),
        ),
    ];
    for (id, path, body, expected_doc) in expected {
        let route = manifest
            .routes
            .iter()
            .find(|route| route.id == id)
            .unwrap_or_else(|| panic!("缺路由：{id}"));
        assert_eq!(route.path, path);
        assert_eq!(route.handler, "static");
        assert_eq!(route.body.as_deref(), Some(body));
        assert_eq!(response_json(body), expected_doc, "{id} 响应不符");
    }
    assert_eq!(
        response_json("trusted_contact_enabled.json"),
        json!({"enabled": false})
    );
}
