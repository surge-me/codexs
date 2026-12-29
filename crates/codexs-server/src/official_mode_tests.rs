use super::*;
use codexs_core::official_routes::{INTERCEPT_IDS, OfficialRoutes};
use codexs_core::routes::RouteManifest;
use codexs_core::upstream_config::UpstreamConfig;
use std::fs;
use std::path::Path;

use crate::proxy_connect_tests::{TempDir, build_state_with, official_marker, write};

const ROUTES: &str = r#"
[[route]]
id = "hello"
path = "/hello"
handler = "static"
body = "hello.json"

[[route]]
id = "skydive_realtime"
host = "chatgpt.com"
method = "*"
path = "/realtime/sd"
handler = "skydive_proxy"

[[route]]
id = "transcribe"
method = "POST"
path = "/backend-api/transcribe"
handler = "transcribe"

[[route]]
id = "dictation_stream_connect_info"
method = "*"
path = "/backend-api/codex/dictation-stream-connect-info"
handler = "dictation_stream_connect_info"

[[route]]
id = "skydive_feedback_complete"
method = "POST"
path = "/backend-api/conversation/voice/skydive/feedback/complete"
handler = "static"
body = "hello.json"
"#;

fn mode_json(mode: &str, epoch: u64, actor: &str) -> String {
    format!(
        r#"{{"schema":"codexs.mode.v1","mode":"{mode}","epoch":{epoch},"updated_at":"2026-12-29T00:00:00.000Z","updated_by":"{actor}","reason":"test"}}"#
    )
}

fn log_text(state: &AppState) -> String {
    fs::read_to_string(&state.config.log.file).unwrap_or_default()
}

fn count_occurrences(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn state_with_no_marker(tag: &str) -> (TempDir, std::sync::Arc<AppState>) {
    build_state_with(tag, ROUTES, UpstreamConfig::default(), None, &[])
}

fn routes_file(dir: &Path) -> std::path::PathBuf {
    dir.join("data/official_routes.json")
}

fn all_enabled(master: bool) -> OfficialRoutes {
    let mut routes = OfficialRoutes {
        master,
        ..OfficialRoutes::default()
    };
    for id in INTERCEPT_IDS {
        routes.intercepts.insert(id.to_string(), true);
    }
    routes
}

#[test]
fn audit_events_and_intercept_table_match_spec() {
    assert_eq!(AUDIT_EVENTS.len(), 13);
    let expected_events = [
        "mode_switch",
        "mode_switch_failed",
        "mode_invalid",
        "official_passthrough",
        "official_intercept",
        "official_unmodeled_passthrough",
        "official_unmodeled_blocked",
        "official_intercept_rejected",
        "official_routes_invalid",
        "official_upstream_error",
        "official_body_rejected",
        "official_stream_aborted",
        "official_token_refresh",
    ];
    assert_eq!(AUDIT_EVENTS, expected_events);
    assert_eq!(INTERCEPT_RULES.len(), 12);
    for (rule, id) in INTERCEPT_RULES.iter().zip(INTERCEPT_IDS.iter()) {
        assert_eq!(rule.id, *id);
    }
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
    let manifest = RouteManifest::load(&manifest_path).expect("config/routes.toml 应可加载");
    for rule in INTERCEPT_RULES.iter() {
        let route = manifest
            .routes
            .iter()
            .find(|route| route.id == rule.id)
            .unwrap_or_else(|| panic!("routes.toml 缺少拦截 id {}", rule.id));
        assert_eq!(route.handler, rule.handler, "id={}", rule.id);
        assert_eq!(route.path, rule.path, "id={}", rule.id);
        if let Some(host) = rule.host {
            assert_eq!(route.host.as_deref(), Some(host), "id={}", rule.id);
        }
        if let Some(method) = rule.method {
            assert_eq!(route.method, method, "id={}", rule.id);
        }
    }
}

#[test]
fn missing_marker_is_local_without_invalid_log() {
    let (_dir, state) = state_with_no_marker("mode-missing");
    let snapshot = mode_snapshot(&state);
    assert_eq!(snapshot.mode, Mode::Local);
    assert_eq!(snapshot.epoch, 0);
    assert_eq!(snapshot, ModeSnapshot::local());
    assert!(!log_text(&state).contains(EVENT_MODE_INVALID));
}

#[test]
fn valid_marker_and_switch_log_mode_switch() {
    let (dir, state) = state_with_no_marker("mode-switch");
    write(
        &dir.path().join("data/mode.json"),
        &mode_json("official", 1, "ui"),
    );
    let snapshot = mode_snapshot(&state);
    assert_eq!(snapshot.mode, Mode::Official);
    assert_eq!(snapshot.epoch, 1);
    assert!(!log_text(&state).contains(EVENT_MODE_SWITCH));

    write(
        &dir.path().join("data/mode.json"),
        &mode_json("local", 2, "cli"),
    );
    let snapshot = mode_snapshot(&state);
    assert_eq!(snapshot.mode, Mode::Local);
    assert_eq!(snapshot.epoch, 2);
    let log = log_text(&state);
    assert_eq!(count_occurrences(&log, "\"event\":\"mode_switch\""), 1);
    assert!(
        log.contains("official->local epoch=2 actor=cli"),
        "log={log}"
    );
}

#[test]
fn invalid_marker_keeps_last_valid_and_logs_once_per_version() {
    let (dir, state) = state_with_no_marker("mode-invalid");
    let marker = dir.path().join("data/mode.json");
    write(&marker, &mode_json("official", 1, "ui"));
    assert_eq!(mode_snapshot(&state).mode, Mode::Official);

    write(&marker, "{broken");
    assert_eq!(mode_snapshot(&state).mode, Mode::Official);
    let log = log_text(&state);
    assert_eq!(count_occurrences(&log, "\"event\":\"mode_invalid\""), 1);
    assert!(log.contains("reason=parse"), "log={log}");
    assert_eq!(mode_snapshot(&state).mode, Mode::Official);
    assert_eq!(
        count_occurrences(&log_text(&state), "\"event\":\"mode_invalid\""),
        1
    );

    write(
        &marker,
        r#"{"schema":"codexs.mode.v2","mode":"local","epoch":2,"updated_at":"x","updated_by":"ui","reason":""}"#,
    );
    assert_eq!(mode_snapshot(&state).mode, Mode::Official);
    let log = log_text(&state);
    assert_eq!(count_occurrences(&log, "\"event\":\"mode_invalid\""), 2);
    assert!(log.contains("reason=schema"), "log={log}");
}

#[test]
fn invalid_marker_at_startup_falls_back_local_and_logs() {
    let (dir, state) = state_with_no_marker("mode-invalid-startup");
    write(&dir.path().join("data/mode.json"), "{not json");
    let snapshot = mode_snapshot(&state);
    assert_eq!(snapshot.mode, Mode::Local);
    let log = log_text(&state);
    assert_eq!(count_occurrences(&log, "\"event\":\"mode_invalid\""), 1);
    assert!(log.contains("reason=parse"), "log={log}");
}

#[test]
fn official_routes_missing_defaults_and_invalid_keeps_last_valid() {
    let (dir, state) = state_with_no_marker("routes-cache");
    let manifest = RouteManifest::load(&dir.path().join("routes.toml")).unwrap();
    let snapshot = routes_snapshot(&state, &manifest.routes);
    assert!(!snapshot.routes.master);
    assert!(snapshot.routes.unmodeled_passthrough);
    assert!(snapshot.rejected.is_empty());

    write(
        &routes_file(dir.path()),
        r#"{"schema":"codexs.official_routes.v1","master":true,"unmodeled_passthrough":false,"intercepts":{"transcribe":true}}"#,
    );
    let snapshot = routes_snapshot(&state, &manifest.routes);
    assert!(snapshot.routes.master);
    assert!(!snapshot.routes.unmodeled_passthrough);
    assert!(snapshot.routes.is_enabled("transcribe"));

    write(&routes_file(dir.path()), "{broken");
    let snapshot = routes_snapshot(&state, &manifest.routes);
    assert!(snapshot.routes.master, "非法文件应保留最近有效");
    assert!(!snapshot.routes.unmodeled_passthrough);
    let log = log_text(&state);
    assert_eq!(
        count_occurrences(&log, "\"event\":\"official_routes_invalid\""),
        1
    );
    let _ = routes_snapshot(&state, &manifest.routes);
    assert_eq!(
        count_occurrences(&log_text(&state), "\"event\":\"official_routes_invalid\""),
        1
    );
}

#[test]
fn official_routes_type_error_logs_and_applies_field_defaults() {
    let (dir, state) = state_with_no_marker("routes-type");
    let manifest = RouteManifest::load(&dir.path().join("routes.toml")).unwrap();
    write(
        &routes_file(dir.path()),
        r#"{"schema":"codexs.official_routes.v1","master":"yes","unmodeled_passthrough":1,"intercepts":{"cua_realtime":true}}"#,
    );
    let snapshot = routes_snapshot(&state, &manifest.routes);
    assert!(!snapshot.routes.master);
    assert!(snapshot.routes.unmodeled_passthrough);
    assert!(snapshot.routes.intercepts["cua_realtime"]);
    let log = log_text(&state);
    assert!(log.contains("official_routes_invalid"), "log={log}");
    assert!(log.contains("master"), "log={log}");
}

#[test]
fn official_routes_unknown_intercept_id_logs_routes_invalid() {
    let (dir, state) = state_with_no_marker("routes-unknown-id");
    let manifest = RouteManifest::load(&dir.path().join("routes.toml")).unwrap();
    write(
        &routes_file(dir.path()),
        r#"{"schema":"codexs.official_routes.v1","master":true,"intercepts":{"bogus_id":true,"transcribe":true}}"#,
    );
    let snapshot = routes_snapshot(&state, &manifest.routes);
    assert!(snapshot.routes.master);
    assert!(snapshot.routes.is_enabled("transcribe"));
    assert!(!snapshot.routes.is_enabled("bogus_id"));
    let log = log_text(&state);
    assert!(
        log.contains("\"event\":\"official_routes_invalid\""),
        "log={log}"
    );
    assert!(log.contains("intercepts.bogus_id: unknown_id"), "log={log}");
    let _ = routes_snapshot(&state, &manifest.routes);
    assert_eq!(
        count_occurrences(&log_text(&state), "\"event\":\"official_routes_invalid\""),
        1,
        "同一文件版本只记一次"
    );
}

#[test]
fn classify_identity_cluster_paths() {
    let manifest: Vec<RouteDef> = Vec::new();
    let snapshot = RoutesSnapshot {
        routes: all_enabled(true),
        rejected: BTreeSet::new(),
    };
    for (method, path) in [
        ("GET", "/oauth/token"),
        ("POST", "/backend-api/me"),
        ("GET", "/backend-api/codex/profiles/me"),
        ("GET", "/backend-api/codex/accounts/check"),
        ("GET", "/backend-api/models"),
        ("GET", "/backend-api/models/"),
        ("GET", "/backend-api/tpp/models"),
        ("GET", "/backend-api/tpp/models/"),
        ("GET", "/backend-api/codex/models"),
        ("GET", "/backend-api/wham/models"),
        ("GET", "/backend-api/codex/wham/models"),
    ] {
        let host = if path.starts_with("/oauth") {
            "auth.openai.com"
        } else {
            "chatgpt.com"
        };
        assert_eq!(
            classify(&snapshot, &manifest, host, method, path, false),
            Decision::IdentityPassthrough,
            "host={host} method={method} path={path}"
        );
    }
    assert_eq!(
        classify(
            &snapshot,
            &manifest,
            "chatgpt.com",
            "GET",
            "/backend-api/codex/responses",
            true
        ),
        Decision::IdentityPassthrough
    );
    assert_eq!(
        classify(
            &snapshot,
            &manifest,
            "AUTH.OPENAI.COM:443",
            "POST",
            "/anything",
            false
        ),
        Decision::IdentityPassthrough
    );
    assert_ne!(
        classify(
            &snapshot,
            &manifest,
            "chatgpt.com",
            "GET",
            "/backend-api/codex/responses/",
            false
        ),
        Decision::IdentityPassthrough
    );
}

#[test]
fn classify_intercept_rules_and_master_gate() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
    let manifest = RouteManifest::load(&manifest_path).unwrap();
    let enabled = RoutesSnapshot {
        routes: all_enabled(true),
        rejected: BTreeSet::new(),
    };
    for rule in INTERCEPT_RULES.iter() {
        let host = rule.host.unwrap_or("chatgpt.com");
        let method = rule.method.unwrap_or("POST");
        let decision = classify(&enabled, &manifest.routes, host, method, rule.path, false);
        assert_eq!(
            decision,
            Decision::Intercept {
                route_id: rule.id.to_string(),
                handler: rule.handler.to_string()
            },
            "id={}",
            rule.id
        );
    }
    assert_ne!(
        classify(
            &enabled,
            &manifest.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/transcribe",
            false
        ),
        Decision::Intercept {
            route_id: "transcribe".to_string(),
            handler: "transcribe".to_string()
        }
    );

    let master_off = RoutesSnapshot {
        routes: all_enabled(false),
        rejected: BTreeSet::new(),
    };
    assert_eq!(
        classify(
            &master_off,
            &manifest.routes,
            "chatgpt.com",
            "POST",
            "/realtime/sd",
            false
        ),
        Decision::ModeledPassthrough {
            route_id: "skydive_realtime".to_string()
        }
    );
    let disabled = OfficialRoutes {
        master: true,
        ..OfficialRoutes::default()
    };
    let disabled = RoutesSnapshot {
        routes: disabled,
        rejected: BTreeSet::new(),
    };
    assert_eq!(
        classify(
            &disabled,
            &manifest.routes,
            "chatgpt.com",
            "POST",
            "/realtime/sd",
            false
        ),
        Decision::ModeledPassthrough {
            route_id: "skydive_realtime".to_string()
        }
    );
}

#[test]
fn classify_modeled_unmodeled_and_blocked() {
    let manifest = RouteManifest::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml"),
    )
    .unwrap()
    .routes;
    let mut routes = OfficialRoutes {
        unmodeled_passthrough: true,
        ..OfficialRoutes::default()
    };
    let pass = RoutesSnapshot {
        routes: routes.clone(),
        rejected: BTreeSet::new(),
    };
    assert_eq!(
        classify(
            &pass,
            &manifest,
            "chatgpt.com",
            "GET",
            "/backend-api/models",
            false
        ),
        Decision::IdentityPassthrough
    );
    assert_eq!(
        classify(
            &pass,
            &manifest,
            "chatgpt.com",
            "GET",
            "/backend-api/settings/user",
            false
        ),
        Decision::ModeledPassthrough {
            route_id: "settings_user".to_string()
        }
    );
    assert_eq!(
        classify(
            &pass,
            &manifest,
            "chatgpt.com",
            "GET",
            "/definitely-not-modeled",
            false
        ),
        Decision::UnmodeledPassthrough
    );
    routes.unmodeled_passthrough = false;
    let blocked = RoutesSnapshot {
        routes,
        rejected: BTreeSet::new(),
    };
    assert_eq!(
        classify(
            &blocked,
            &manifest,
            "chatgpt.com",
            "GET",
            "/definitely-not-modeled",
            false
        ),
        Decision::UnmodeledBlocked
    );
}

#[test]
fn hard_list_intercept_rejected_logs_once_and_disables_intercept() {
    let routes_toml = r#"
[[route]]
id = "skydive_realtime"
host = "chatgpt.com"
method = "*"
path = "/backend-api/models"
handler = "skydive_proxy"
"#;
    let extra = [(
        "data/official_routes.json",
        r#"{"schema":"codexs.official_routes.v1","master":true,"unmodeled_passthrough":true,"intercepts":{"skydive_realtime":true}}"#,
    )];
    let (_dir, state) = build_state_with(
        "reject-hard-list",
        routes_toml,
        UpstreamConfig::default(),
        Some(official_marker()),
        &extra,
    );
    let runtime = state.runtime();
    let snapshot = routes_snapshot(&state, &runtime.routes);
    assert!(snapshot.rejected.contains("skydive_realtime"));
    let log = log_text(&state);
    assert_eq!(
        count_occurrences(&log, "\"event\":\"official_intercept_rejected\""),
        1
    );
    assert!(log.contains("identity_cluster"), "log={log}");
    assert!(log.contains("skydive_realtime"), "log={log}");
    let _ = routes_snapshot(&state, &runtime.routes);
    assert_eq!(
        count_occurrences(
            &log_text(&state),
            "\"event\":\"official_intercept_rejected\""
        ),
        1
    );
    assert_eq!(
        classify(
            &snapshot,
            &runtime.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/models",
            false
        ),
        Decision::IdentityPassthrough
    );
    assert_ne!(
        classify(
            &snapshot,
            &runtime.routes,
            "chatgpt.com",
            "POST",
            "/realtime/sd",
            false
        ),
        Decision::Intercept {
            route_id: "skydive_realtime".to_string(),
            handler: "skydive_proxy".to_string()
        }
    );
}
