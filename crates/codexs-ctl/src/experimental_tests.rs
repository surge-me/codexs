//! `experimental` 模块单测：全部使用临时目录，不触碰真实 `data/` 与 `~/.codex`。
//!
//! codex.exe 模板提取使用临时伪造 exe 字节（不依赖本机安装的 Codex），见 [`fake_exe`]。

use super::*;
use codexs_core::config::CodexsConfig;
use serde_json::{Number, Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("codexs-exp-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("应能创建临时目录");
        TempDir(dir)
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

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn write_config(dir: &Path, admin: &str, codex_exe: &str) -> CodexsConfig {
    let text = format!(
        "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"{admin}\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 1\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"s.json\"\nstatsig_snapshot = \"snap.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\ncodex_exe = \"{codex_exe}\"\n"
    );
    fs::create_dir_all(dir.join("data")).unwrap();
    fs::create_dir_all(dir.join("codex-home")).unwrap();
    let path = dir.join("codexs.toml");
    fs::write(&path, text).unwrap();
    CodexsConfig::load(&path).expect("应能加载临时配置")
}

fn write_codex_config(home: &Path, catalog: &str) {
    fs::create_dir_all(home).unwrap();
    fs::write(
        home.join("config.toml"),
        format!("model_catalog_json = \"{catalog}\"\n"),
    )
    .unwrap();
}

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let text = serde_json::to_string_pretty(value).unwrap();
    fs::write(path, format!("{text}\n")).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn state_file(cfg: &CodexsConfig) -> PathBuf {
    cfg.data.dir.join(STATE_FILE_NAME)
}

fn backups(path: &Path) -> Vec<PathBuf> {
    let dir = path.parent().unwrap();
    let prefix = format!("{}.bak-", path.file_name().unwrap().to_string_lossy());
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    out.sort();
    out
}

fn model(slug: &str, efforts: &[&str]) -> Value {
    let levels: Vec<Value> = efforts
        .iter()
        .map(|e| json!({"effort": e, "description": format!("orig-{e}")}))
        .collect();
    json!({"slug": slug, "base_instructions": "base", "supported_reasoning_levels": levels})
}

fn injected_messages() -> Value {
    json!({
        "instructions_template": "",
        "instructions_variables": null,
        "persistent_instructions": "keep going",
        "persistent_turn_budget": {"budget_seconds": 86400}
    })
}

fn fake_exe(dir: &Path, name: &str, persistent_desc: &str, pretty: bool) -> PathBuf {
    let astra = json!({
        "slug": ASTRA_SLUG,
        "supported_reasoning_levels": [
            {"effort": "low", "description": "d-low"},
            {"effort": "medium", "description": "d-medium"},
            {"effort": "high", "description": "d-high"},
            {"effort": "xhigh", "description": "d-xhigh"},
            {"effort": "max", "description": "d-max"},
            {"effort": "ultra", "description": "d-ultra"},
            {"effort": "persistent", "description": persistent_desc}
        ],
        "model_messages": {
            "instructions_template": "You are Codex...",
            "instructions_variables": {"model": "x"},
            "persistent_instructions": "persistent text",
            "persistent_turn_budget": {"budget_seconds": 86400}
        }
    });
    let catalog = json!({"models": [astra]});
    let text = if pretty {
        serde_json::to_string_pretty(&catalog).unwrap()
    } else {
        serde_json::to_string(&catalog).unwrap()
    };
    let mut bytes = b"MZfake-codex".to_vec();
    bytes.extend_from_slice(text.as_bytes());
    bytes.extend_from_slice(b"tail");
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn setup(dir: &Path, models: Vec<Value>) -> (CodexsConfig, PathBuf) {
    let exe = fake_exe(&dir.join("bin"), "codex.exe", "desc-persistent", false);
    let cfg = write_config(dir, "127.0.0.1:1", &slash_path(&exe));
    let catalog = dir.join("codex-home").join("magpie-models.json");
    write_codex_config(&dir.join("codex-home"), "magpie-models.json");
    write_json(&catalog, &json!({"models": models}));
    (cfg, catalog)
}

fn serve_once(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 1024];
        let n = stream.read(&mut buf).unwrap();
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (addr.to_string(), handle)
}

fn closed_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr.to_string()
}

#[test]
fn feature_metadata_matches_contract() {
    assert_eq!(LabFeature::ALL.len(), 5);
    let expected = [
        (
            LabFeature::AllModelPersistent,
            "all_model_persistent",
            "全模型持续模式",
        ),
        (
            LabFeature::AllReasoningLevels,
            "all_reasoning_levels",
            "全档位解锁",
        ),
        (
            LabFeature::DisableAutoCompact,
            "disable_auto_compact",
            "关闭自动压缩",
        ),
        (
            LabFeature::PersistentGuard,
            "persistent_guard",
            "持续模式守护",
        ),
        (
            LabFeature::ForceEffortVisibility,
            "force_effort_visibility",
            "强制显示全部思考档位",
        ),
    ];
    for (i, (feature, key, label)) in expected.into_iter().enumerate() {
        assert_eq!(LabFeature::ALL[i], feature);
        assert_eq!(feature.key(), key);
        assert_eq!(feature.label(), label);
    }
}

#[test]
fn status_reports_counts_and_errors() {
    let dir = TempDir::new("status");
    let mut m1 = model("m1", &["low", "high", "persistent"]);
    m1["model_messages"] = injected_messages();
    m1[AUTO_COMPACT_KEY] = json!(AUTO_COMPACT_LIMIT);
    let m2 = model("m2", &["low", "medium", "high", "xhigh", "max", "ultra"]);
    let (cfg, catalog) = setup(dir.path(), vec![m1, m2]);
    write_json(&state_file(&cfg), &json!({"persistent_guard": true}));
    write_json(
        &cfg.data.user_settings,
        &json!({VISIBILITY_KEY: forced_visibility()}),
    );
    let st = status_env(&cfg, None).unwrap();
    let expected_path = catalog.display().to_string();
    assert_eq!(st.catalog_path.as_deref(), Some(expected_path.as_str()));
    assert!(st.catalog_error.is_none());
    assert_eq!(st.model_count, 2);
    assert_eq!(st.persistent_count, 1);
    assert_eq!(st.all_levels_count, 1);
    assert_eq!(st.auto_compact_count, 1);
    assert!(st.codex_exe.is_some());
    assert!(st.codex_exe_error.is_none());
    assert!(st.persistent_guard);
    assert!(st.effort_visibility);

    fs::remove_file(&catalog).unwrap();
    write_json(&cfg.data.user_settings, &json!({}));
    let bad = write_config(dir.path(), "127.0.0.1:1", "missing/codex.exe");
    let st = status_env(&bad, None).unwrap();
    assert!(st.catalog_error.is_some());
    assert_eq!(st.model_count, 0);
    assert!(st.codex_exe.is_none());
    assert!(st.codex_exe_error.is_some());
    assert!(!st.effort_visibility);
}

#[test]
fn all_model_persistent_on_idempotent_and_off() {
    let dir = TempDir::new("persist");
    let (cfg, catalog) = setup(
        dir.path(),
        vec![
            model("m1", &["low", "high"]),
            model("m2", &["low", "persistent"]),
        ],
    );
    let msg = apply_env(&cfg, LabFeature::AllModelPersistent, true, None).unwrap();
    assert!(msg.contains("已开启全模型持续模式"), "msg={msg}");
    let cat = read_json(&catalog);
    for m in cat["models"].as_array().unwrap() {
        let slug = m["slug"].as_str().unwrap();
        let levels = m["supported_reasoning_levels"].as_array().unwrap();
        let p = levels
            .iter()
            .find(|l| l["effort"] == PERSISTENT_EFFORT)
            .expect("应有 persistent 档位");
        // 缺失时追加 astra 描述；已有 persistent 档位则保留原描述。
        let expect = if slug == "m1" {
            "desc-persistent"
        } else {
            "orig-persistent"
        };
        assert_eq!(p["description"], expect, "slug={slug}");
        assert_eq!(m["model_messages"]["instructions_template"], "");
        assert!(m["model_messages"]["instructions_variables"].is_null());
        assert_eq!(
            m["model_messages"]["persistent_instructions"],
            "persistent text"
        );
        assert!(m["model_messages"]["persistent_turn_budget"].is_object());
    }
    assert_eq!(backups(&catalog).len(), 1);
    let msg = apply_env(&cfg, LabFeature::AllModelPersistent, true, None).unwrap();
    assert!(msg.contains("无需修改"), "msg={msg}");
    assert_eq!(backups(&catalog).len(), 1);
    apply_env(&cfg, LabFeature::AllModelPersistent, false, None).unwrap();
    let cat = read_json(&catalog);
    for m in cat["models"].as_array().unwrap() {
        let levels = m["supported_reasoning_levels"].as_array().unwrap();
        assert!(levels.iter().all(|l| l["effort"] != PERSISTENT_EFFORT));
        assert!(m.get("model_messages").is_none());
    }
    assert_eq!(backups(&catalog).len(), 2);
}

#[test]
fn persistent_off_skips_non_injected_model() {
    let dir = TempDir::new("persist-skip");
    let mut m = model("custom", &["low", "persistent"]);
    m["model_messages"] =
        json!({"instructions_template": "You are custom", "persistent_instructions": "x"});
    let (cfg, catalog) = setup(dir.path(), vec![m]);
    apply_env(&cfg, LabFeature::AllModelPersistent, false, None).unwrap();
    let cat = read_json(&catalog);
    let m = &cat["models"][0];
    assert!(
        m["supported_reasoning_levels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["effort"] == "persistent")
    );
    assert_eq!(
        m["model_messages"]["instructions_template"],
        "You are custom"
    );
    assert!(backups(&catalog).is_empty());
}

fn set_mtime(path: &Path, secs: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

#[test]
fn wildcard_picks_newest_and_codex_bin_overrides() {
    let dir = TempDir::new("wildcard");
    let apps = dir.path().join("apps");
    let old = fake_exe(
        &apps.join("OpenAI.Codex_1_x64__pkg/app/resources"),
        "codex.exe",
        "desc-old",
        false,
    );
    let new = fake_exe(
        &apps.join("OpenAI.Codex_2_x64__pkg/app/resources"),
        "codex.exe",
        "desc-new",
        false,
    );
    set_mtime(&old, 1_000);
    set_mtime(&new, 2_000);
    let pattern = format!(
        "{}/apps/OpenAI.Codex_*__pkg/app/resources/codex.exe",
        slash_path(dir.path())
    );
    let cfg = write_config(dir.path(), "127.0.0.1:1", &pattern);
    let catalog = dir.path().join("codex-home").join("magpie-models.json");
    write_codex_config(&dir.path().join("codex-home"), "magpie-models.json");
    write_json(&catalog, &json!({"models": [model("m1", &["low"])]}));
    assert_eq!(locate_exe(&cfg, None).unwrap(), new);
    assert_eq!(locate_exe(&cfg, Some(&old)).unwrap(), old);
    let missing = dir.path().join("nope.exe");
    assert_eq!(locate_exe(&cfg, Some(&missing)).unwrap(), new);
    apply_env(&cfg, LabFeature::AllModelPersistent, true, None).unwrap();
    let cat = read_json(&catalog);
    let p = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["effort"] == "persistent")
        .unwrap();
    assert_eq!(p["description"], "desc-new");
}

#[test]
fn wildcard_match_handles_stars() {
    assert!(wildcard_match(
        "OpenAI.Codex_*__pkg",
        "OpenAI.Codex_2.0_x64__pkg"
    ));
    assert!(!wildcard_match("OpenAI.Codex_*__pkg", "Other_2.0__pkg"));
    assert!(wildcard_match("a*b*c", "aXXbYYc"));
    assert!(!wildcard_match("a*b*c", "aXXYYc"));
    assert!(wildcard_match("exact", "exact"));
    assert!(!wildcard_match("exact", "exact2"));
}

#[test]
fn disable_auto_compact_on_off_restores_values() {
    let dir = TempDir::new("compact");
    let mut m1 = model("m1", &["low"]);
    m1[AUTO_COMPACT_KEY] = json!(1234);
    let (cfg, catalog) = setup(dir.path(), vec![m1, model("m2", &["low"])]);
    apply_env(&cfg, LabFeature::DisableAutoCompact, true, None).unwrap();
    let cat = read_json(&catalog);
    for m in cat["models"].as_array().unwrap() {
        assert_eq!(m[AUTO_COMPACT_KEY], json!(AUTO_COMPACT_LIMIT));
    }
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.auto_compact_originals["m1"], Some(Number::from(1234)));
    assert_eq!(state.auto_compact_originals["m2"], None);
    apply_env(&cfg, LabFeature::DisableAutoCompact, false, None).unwrap();
    let cat = read_json(&catalog);
    assert_eq!(cat["models"][0][AUTO_COMPACT_KEY], json!(1234));
    assert!(cat["models"][1].get(AUTO_COMPACT_KEY).is_none());
    assert!(load_state(&cfg).unwrap().auto_compact_originals.is_empty());
}

#[test]
fn persistent_guard_patches_and_tick_reapplies() {
    let dir = TempDir::new("guard");
    let (cfg, catalog) = setup(
        dir.path(),
        vec![model("m1", &["low"]), model("m2", &["low"])],
    );
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
    apply_env(&cfg, LabFeature::PersistentGuard, true, None).unwrap();
    assert!(load_state(&cfg).unwrap().persistent_guard);
    assert!(
        read_json(&catalog)["models"]
            .as_array()
            .unwrap()
            .iter()
            .all(has_persistent)
    );
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
    let mut cat = read_json(&catalog);
    cat["models"][0]["supported_reasoning_levels"] = json!([{"effort": "low", "description": ""}]);
    cat["models"][0]
        .as_object_mut()
        .unwrap()
        .remove("model_messages");
    write_json(&catalog, &cat);
    assert!(tick_env(&cfg, None).unwrap().is_some());
    assert!(
        read_json(&catalog)["models"]
            .as_array()
            .unwrap()
            .iter()
            .all(has_persistent)
    );
    apply_env(&cfg, LabFeature::PersistentGuard, false, None).unwrap();
    assert!(!load_state(&cfg).unwrap().persistent_guard);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
    write_json(&state_file(&cfg), &json!({"persistent_guard": true}));
    fs::remove_file(&catalog).unwrap();
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn persistent_guard_reports_apply_failure_and_keeps_flag() {
    let dir = TempDir::new("guard-err");
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    let _ = cfg;
    let bad = dir.path().join("bad.exe");
    fs::write(&bad, b"nothing").unwrap();
    let bad_cfg = write_config(dir.path(), "127.0.0.1:1", &slash_path(&bad));
    let err = apply_env(&bad_cfg, LabFeature::PersistentGuard, true, None).unwrap_err();
    assert!(err.contains("守护应用失败"), "err={err}");
    assert!(load_state(&bad_cfg).unwrap().persistent_guard);
    assert_eq!(
        read_json(&catalog)["models"][0]["supported_reasoning_levels"][0]["effort"],
        "low"
    );
}

#[test]
fn force_effort_visibility_on_off_with_reload() {
    let dir = TempDir::new("visibility");
    let (admin, handle) = serve_once("200 OK", r#"{"ok":true}"#);
    let exe = fake_exe(&dir.path().join("bin"), "codex.exe", "desc", false);
    let cfg = write_config(dir.path(), &admin, &slash_path(&exe));
    let original = json!({"enabled": ["low"], "source": "user", "uses_defaults": true});
    write_json(
        &cfg.data.user_settings,
        &json!({VISIBILITY_KEY: original.clone(), "voice_enabled": true}),
    );
    let msg = apply_env(&cfg, LabFeature::ForceEffortVisibility, true, None).unwrap();
    let request = handle.join().unwrap();
    assert!(request.starts_with("POST /reload "), "request={request}");
    assert!(msg.contains("已通知本地服务重载"), "msg={msg}");
    let settings = read_json(&cfg.data.user_settings);
    assert_eq!(settings[VISIBILITY_KEY], forced_visibility());
    assert_eq!(settings["voice_enabled"], true);
    assert_eq!(
        load_state(&cfg).unwrap().effort_visibility_original,
        Some(original)
    );
    assert!(status_env(&cfg, None).unwrap().effort_visibility);
    apply_env(&cfg, LabFeature::ForceEffortVisibility, false, None).unwrap();
    let settings = read_json(&cfg.data.user_settings);
    assert_eq!(
        settings[VISIBILITY_KEY],
        json!({"enabled": ["low"], "source": "user", "uses_defaults": true})
    );
    assert!(
        load_state(&cfg)
            .unwrap()
            .effort_visibility_original
            .is_none()
    );
    assert!(!status_env(&cfg, None).unwrap().effort_visibility);
}

#[test]
fn force_effort_visibility_reload_failure_and_no_record_off() {
    let dir = TempDir::new("visibility-fail");
    let admin = closed_addr();
    let exe = fake_exe(&dir.path().join("bin"), "codex.exe", "desc", false);
    let cfg = write_config(dir.path(), &admin, &slash_path(&exe));
    write_json(&cfg.data.user_settings, &json!({"voice_enabled": true}));
    let msg = apply_env(&cfg, LabFeature::ForceEffortVisibility, true, None).unwrap();
    assert!(
        msg.contains("本地服务未运行") || msg.contains("重载失败"),
        "msg={msg}"
    );
    assert_eq!(
        read_json(&cfg.data.user_settings)[VISIBILITY_KEY],
        forced_visibility()
    );
    apply_env(&cfg, LabFeature::ForceEffortVisibility, false, None).unwrap();
    assert!(
        read_json(&cfg.data.user_settings)
            .get(VISIBILITY_KEY)
            .is_none()
    );
    assert!(
        load_state(&cfg)
            .unwrap()
            .effort_visibility_original
            .is_none()
    );
}

#[test]
fn extraction_failures_do_not_write_catalog() {
    let dir = TempDir::new("extract-err");
    let (_cfg, catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    let before = fs::read(&catalog).unwrap();
    let bad = dir.path().join("bad.exe");
    fs::write(&bad, b"no astra here").unwrap();
    let bad_cfg = write_config(dir.path(), "127.0.0.1:1", &slash_path(&bad));
    let err = apply_env(&bad_cfg, LabFeature::AllModelPersistent, true, None).unwrap_err();
    assert!(err.contains("gpt-6.3-astra"), "err={err}");
    assert_eq!(fs::read(&catalog).unwrap(), before);
    assert!(backups(&catalog).is_empty());

    let good = fake_exe(&dir.path().join("bin2"), "codex.exe", "desc", false);
    let text =
        String::from_utf8_lossy(&fs::read(&good).unwrap()).replace(PERSISTENT_KEY, "other_key");
    fs::write(&bad, text.as_bytes()).unwrap();
    let err = apply_env(&bad_cfg, LabFeature::AllModelPersistent, true, None).unwrap_err();
    assert!(err.contains(PERSISTENT_KEY), "err={err}");
    assert_eq!(fs::read(&catalog).unwrap(), before);
    assert!(backups(&catalog).is_empty());

    let missing = write_config(dir.path(), "127.0.0.1:1", "no-such/codex.exe");
    let err = apply_env(&missing, LabFeature::AllModelPersistent, true, None).unwrap_err();
    assert!(err.contains("codex.exe"), "err={err}");
    assert_eq!(fs::read(&catalog).unwrap(), before);
    assert!(backups(&catalog).is_empty());
}

#[test]
fn extract_template_accepts_pretty_and_whitespace() {
    let dir = TempDir::new("extract-ws");
    let pretty = fake_exe(dir.path(), "pretty.exe", "desc-pretty", true);
    let t = extract_template(&pretty).unwrap();
    assert_eq!(
        t.descriptions.get("persistent").map(String::as_str),
        Some("desc-pretty")
    );
    let compact = fake_exe(dir.path(), "compact.exe", "desc-compact", false);
    let text = String::from_utf8_lossy(&fs::read(&compact).unwrap()).replace(
        "\"slug\":\"gpt-6.3-astra\"",
        "\"slug\"  :  \"gpt-6.3-astra\"",
    );
    let ws = dir.path().join("ws.exe");
    fs::write(&ws, text.as_bytes()).unwrap();
    let t = extract_template(&ws).unwrap();
    assert_eq!(
        t.descriptions.get("persistent").map(String::as_str),
        Some("desc-compact")
    );
    assert!(t.messages[PERSISTENT_KEY].is_string());
}

#[test]
fn state_missing_defaults_and_malformed_errors() {
    let dir = TempDir::new("state");
    let (cfg, _catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    assert!(!state_file(&cfg).exists());
    assert!(!load_state(&cfg).unwrap().persistent_guard);
    write_json(
        &state_file(&cfg),
        &json!({"persistent_guard": true, "all_levels_originals": {"m1": ["low"]}}),
    );
    let st = load_state(&cfg).unwrap();
    assert!(st.persistent_guard);
    assert_eq!(st.all_levels_originals["m1"], vec!["low".to_string()]);
    assert!(st.auto_compact_originals.is_empty());
    assert!(st.effort_visibility_original.is_none());
    fs::write(state_file(&cfg), "{bad json").unwrap();
    assert!(load_state(&cfg).is_err());
    assert!(status_env(&cfg, None).is_err());
}

#[test]
fn config_codex_exe_defaults_and_placeholder() {
    let dir = TempDir::new("cfg-exe");
    fs::create_dir_all(dir.path().join("data")).unwrap();
    fs::create_dir_all(dir.path().join("codex-home")).unwrap();
    let base = "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"127.0.0.1:1\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 1\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"s.json\"\nstatsig_snapshot = \"snap.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n";
    let path = dir.path().join("codexs.toml");
    fs::write(&path, base).unwrap();
    assert!(
        CodexsConfig::load(&path)
            .unwrap()
            .client
            .codex_exe
            .as_os_str()
            .is_empty()
    );
    fs::write(&path, format!("{base}codex_exe = \"bin/codex.exe\"\n")).unwrap();
    let cfg = CodexsConfig::load(&path).unwrap();
    assert_eq!(
        cfg.client.codex_exe,
        dir.path().join("bin").join("codex.exe")
    );
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let line = format!(
            "{base}codex_exe = \"{{program_files}}/WindowsApps/OpenAI.Codex_*__pkg/app/resources/codex.exe\"\n"
        );
        fs::write(&path, line).unwrap();
        let cfg = CodexsConfig::load(&path).unwrap();
        let expected =
            PathBuf::from(pf).join("WindowsApps/OpenAI.Codex_*__pkg/app/resources/codex.exe");
        assert_eq!(cfg.client.codex_exe, expected);
    }
}

#[test]
fn public_api_smoke() {
    let dir = TempDir::new("public");
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    let st = status(&cfg).unwrap();
    assert_eq!(st.model_count, 1);
    assert_eq!(st.persistent_count, 0);
    let msg = apply(&cfg, LabFeature::AllModelPersistent, true).unwrap();
    assert!(msg.contains("已开启"), "msg={msg}");
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert!(levels.iter().any(|l| l["effort"] == "persistent"));
    assert_eq!(guard_tick(&cfg).unwrap(), None);
    assert_eq!(status(&cfg).unwrap().persistent_count, 1);
}

#[test]
fn persistent_on_preserves_custom_model_messages_and_reports_skipped() {
    let dir = TempDir::new("persist-custom");
    let mut custom = model("custom", &["low"]);
    custom["model_messages"] = json!({
        "instructions_template": "You are custom",
        "persistent_instructions": "x"
    });
    let (cfg, catalog) = setup(dir.path(), vec![custom, model("m2", &["low"])]);
    let msg = apply_env(&cfg, LabFeature::AllModelPersistent, true, None).unwrap();
    assert!(msg.contains("跳过 1"), "msg={msg}");
    let cat = read_json(&catalog);
    let custom = &cat["models"][0];
    assert_eq!(
        custom["model_messages"]["instructions_template"],
        "You are custom"
    );
    assert!(
        custom["supported_reasoning_levels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["effort"] == PERSISTENT_EFFORT)
    );
    let injected = &cat["models"][1];
    assert_eq!(injected["model_messages"]["instructions_template"], "");
    assert_eq!(
        injected["model_messages"]["persistent_instructions"],
        "persistent text"
    );
    // 守护视为自定义模型已处理，不会每 10 秒重复套用。
    write_json(&state_file(&cfg), &json!({"persistent_guard": true}));
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn persistent_off_rejected_while_guard_enabled() {
    let dir = TempDir::new("persist-guard-off");
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    write_json(&state_file(&cfg), &json!({"persistent_guard": true}));
    let before = fs::read(&catalog).unwrap();
    let err = apply_env(&cfg, LabFeature::AllModelPersistent, false, None).unwrap_err();
    assert_eq!(
        err,
        "持续模式守护开启中：请先关闭「持续模式守护」，再关闭「全模型持续模式」"
    );
    assert_eq!(fs::read(&catalog).unwrap(), before);
}

#[path = "experimental_guard_tests.rs"]
mod guard_tests;
#[path = "experimental_levels_tests.rs"]
mod level_tests;
