//! `enhance` 复核残余修复的回归测试（F1 未知取值转义、F2 配置文案对齐、F4 同步锁、I1 块后追加移除；TASK-249 锁 `PermissionDenied` 重试）。
//! 全部使用临时目录，不触碰真实 `~/.codex` 与 `data/`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use crate::enhance::{
    BLOCK_BEGIN, BLOCK_END, agents_md_path, apply_managed_block, build_block,
    render_personalization_instruction, set_personalization_enabled, status, sync_personalization,
};

const LOCK_FILE: &str = ".enhance_sync.lock";

const CYNIC_DOC: &str = r#"{"enabled": true, "personality_type_selection": "cynic"}"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-core-enhance-extra-{tag}-{}-{nanos}",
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

fn setup(tag: &str, personalization: Option<&str>) -> (TempDir, CodexsConfig) {
    let dir = TempDir::new(tag);
    let cfg = test_config(dir.path());
    fs::create_dir_all(&cfg.data.dir).unwrap();
    if let Some(text) = personalization {
        fs::write(cfg.data.dir.join("fake_personalization.json"), text).unwrap();
    }
    fs::write(&cfg.data.user_settings, "{}").unwrap();
    (dir, cfg)
}

fn doc(value: Value) -> Map<String, Value> {
    value.as_object().expect("应为 JSON 对象").clone()
}

fn repo_response_config(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../config/responses")
        .join(name);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    serde_json::from_str(&text).expect("配置应为合法 JSON")
}

// ---------------------------------------------------------------------------
// F1：未知 personality_type_selection 里的托管块标记必须转义，不能写坏块
// ---------------------------------------------------------------------------

#[test]
fn unknown_personality_selection_markers_are_escaped() {
    let selection = format!("{BLOCK_BEGIN} {BLOCK_END}");
    let doc = doc(json!({"enabled": true, "personality_type_selection": selection}));
    let text = render_personalization_instruction(&doc, None).expect("应生成正文");
    assert!(
        !text.contains(BLOCK_BEGIN),
        "未知取值里的 begin 标记应被转义：{text}"
    );
    assert!(
        !text.contains(BLOCK_END),
        "未知取值里的 end 标记应被转义：{text}"
    );
    assert!(
        text.contains("- 风格与语气：[codexs:enhance:personalization:begin] [codexs:enhance:personalization:end]"),
        "{text}"
    );
}

#[test]
fn sync_with_marker_selection_writes_valid_block_and_can_disable() {
    let selection = format!("{BLOCK_BEGIN} {BLOCK_END}");
    let doc_text = json!({"enabled": true, "personality_type_selection": selection}).to_string();
    let (_dir, cfg) = setup("f1-sync", Some(&doc_text));
    fs::create_dir_all(&cfg.client.codex_home).unwrap();
    let agents = agents_md_path(&cfg);
    fs::write(&agents, "原有说明\n").unwrap();

    let first = sync_personalization(&cfg).expect("首次同步应成功");
    assert!(first.changed && first.block_applied);
    let content = fs::read_to_string(&agents).unwrap();
    assert_eq!(
        content.matches(BLOCK_BEGIN).count(),
        1,
        "块内不应出现第二个 begin 标记：{content}"
    );
    assert_eq!(content.matches(BLOCK_END).count(), 1, "{content}");
    assert!(content.starts_with("原有说明\n\n"), "{content}");

    let second = sync_personalization(&cfg).expect("第二次同步不应自锁");
    assert!(!second.changed, "重复同步应幂等");
    assert!(status(&cfg).in_sync, "写入后状态应为已同步");

    let (off, notice) = set_personalization_enabled(&cfg, false).expect("关闭应能移除块");
    assert!(notice.is_none());
    assert!(off.changed && !off.block_applied);
    assert_eq!(fs::read_to_string(&agents).unwrap(), "原有说明\n");
}

// ---------------------------------------------------------------------------
// F2：性格与 traits 文案与 config/responses 下配置逐字一致
// ---------------------------------------------------------------------------

#[test]
fn render_matches_response_config_verbatim() {
    let types = repo_response_config("personality_types.json");
    for entry in types.as_array().expect("personality_types 应为数组") {
        let key = entry["key"].as_str().expect("应有 key");
        if key == "default" {
            continue;
        }
        let doc = doc(json!({"personality_type_selection": key}));
        let text = render_personalization_instruction(&doc, None).expect("应生成正文");
        let expected = format!(
            "- 风格与语气：{}——{}",
            entry["label"].as_str().expect("应有 label"),
            entry["description"].as_str().expect("应有 description")
        );
        assert!(
            text.lines().any(|line| line == expected),
            "{key} 渲染与配置不一致：{text}"
        );
    }

    let traits = repo_response_config("personality_trait_types.json");
    for trait_entry in traits["trait_types"]
        .as_array()
        .expect("trait_types 应为数组")
    {
        let key = trait_entry["key"].as_str().expect("应有 key");
        let label = trait_entry["label"].as_str().expect("应有 label");
        for level in trait_entry["levels"].as_array().expect("levels 应为数组") {
            let level_key = level["key"].as_str().expect("应有 key");
            if level_key != "less" && level_key != "more" {
                continue;
            }
            let mut values = Map::new();
            values.insert(key.to_string(), Value::String(level_key.to_string()));
            let doc = doc(json!({"personality_traits": values}));
            let text = render_personalization_instruction(&doc, None).expect("应生成正文");
            let expected = format!(
                "- {label}：{}——{}",
                level["option_label"].as_str().expect("应有 option_label"),
                level["description"].as_str().expect("应有 description")
            );
            assert!(
                text.lines().any(|line| line == expected),
                "{key}.{level_key} 渲染与配置不一致：{text}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// I1：块后追加内容时，移除块保留分隔换行、不吞换行
// ---------------------------------------------------------------------------

#[test]
fn removing_block_keeps_separator_when_text_appended_after_block() {
    let body = "## 个性化增强（Codexs）\n- 风格与语气：书呆子";
    let synced = apply_managed_block("原文", Some(body)).unwrap();
    assert_eq!(synced, format!("原文\n\n{}\n", build_block(body, "\n")));
    assert_eq!(
        apply_managed_block(&synced, None).unwrap(),
        "原文",
        "无追加时仍精确还原"
    );
    let removed = apply_managed_block(&format!("{synced}追加"), None).unwrap();
    assert_eq!(
        removed, "原文\n追加",
        "移除块不应吞掉块与追加内容之间的分隔换行"
    );

    // 空原文 + 追加：不应留下开头空行。
    let synced = apply_managed_block("", Some(body)).unwrap();
    assert_eq!(
        apply_managed_block(&format!("{synced}追加"), None).unwrap(),
        "追加"
    );

    // CRLF：保留原有换行风格与分隔。
    let synced = apply_managed_block("原文\r\n", Some(body)).unwrap();
    assert!(synced.contains("\r\n"), "CRLF 应保持");
    assert_eq!(
        apply_managed_block(&format!("{synced}追加"), None).unwrap(),
        "原文\r\n\r\n追加"
    );
    assert_eq!(
        apply_managed_block(&synced, None).unwrap(),
        "原文\r\n",
        "无追加时 CRLF 精确还原"
    );
}

// ---------------------------------------------------------------------------
// F4：跨进程同步锁
// ---------------------------------------------------------------------------

#[test]
fn sync_releases_lock_and_cleans_stale_lock() {
    let (_dir, cfg) = setup("lock-stale", Some(CYNIC_DOC));
    let lock = cfg.data.dir.join(LOCK_FILE);
    fs::write(&lock, "").unwrap();
    let old = SystemTime::now() - Duration::from_secs(120);
    fs::OpenOptions::new()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(old)
        .unwrap();

    let report = sync_personalization(&cfg).expect("陈旧锁应被清理并完成同步");
    assert!(report.changed);
    assert!(!lock.exists(), "同步结束后应释放锁文件");
}

#[test]
fn fresh_lock_makes_sync_wait_then_proceed_when_released() {
    let (_dir, cfg) = setup("lock-wait", Some(CYNIC_DOC));
    let lock = cfg.data.dir.join(LOCK_FILE);
    fs::write(&lock, "").unwrap();
    let worker = cfg.clone();
    let handle = std::thread::spawn(move || sync_personalization(&worker));
    std::thread::sleep(Duration::from_millis(150));
    assert!(!handle.is_finished(), "锁被占用时同步应等待而不是直接写入");
    assert!(!agents_md_path(&cfg).exists(), "等锁期间不应写入 AGENTS.md");
    fs::remove_file(&lock).unwrap();
    let report = handle
        .join()
        .expect("线程不应 panic")
        .expect("锁释放后应成功");
    assert!(report.changed);
    assert!(!lock.exists(), "同步结束后应释放锁文件");
}

#[cfg(windows)]
#[test]
fn stale_lock_that_cannot_be_removed_times_out_instead_of_spinning() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_dir, cfg) = setup("lock-stale-busy", Some(CYNIC_DOC));
    let lock = cfg.data.dir.join(LOCK_FILE);
    fs::write(&lock, "").unwrap();
    let old = SystemTime::now() - Duration::from_secs(120);
    fs::OpenOptions::new()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(old)
        .unwrap();
    // 独占句柄（share_mode 0）：remove_file 会失败，模拟陈旧锁删不掉。
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&lock)
        .unwrap();
    let worker = cfg.clone();
    let handle = std::thread::spawn(move || sync_personalization(&worker));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !handle.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        handle.is_finished(),
        "陈旧锁删不掉时应在等锁超时后返回，而不是无限重试"
    );
    drop(held);
    let error = handle
        .join()
        .expect("线程不应 panic")
        .expect_err("应返回超时错误");
    assert!(error.contains("超时"), "error={error}");
    assert!(!agents_md_path(&cfg).exists(), "超时不应写入 AGENTS.md");
    assert!(lock.exists(), "删不掉的锁不应被误报为已释放");
    // 释放句柄后，下一次同步清理陈旧锁并成功。
    let report = sync_personalization(&cfg).expect("释放后陈旧锁应被清理并同步成功");
    assert!(report.changed);
    assert!(!lock.exists());
}

#[test]
fn concurrent_syncs_are_serialized_without_error() {
    let (_dir, cfg) = setup("lock-concurrent", Some(CYNIC_DOC));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let worker = cfg.clone();
            std::thread::spawn(move || sync_personalization(&worker))
        })
        .collect();
    let mut changed = 0;
    for handle in handles {
        let report = handle
            .join()
            .expect("线程不应 panic")
            .expect("并发同步应成功");
        if report.changed {
            changed += 1;
        }
    }
    assert_eq!(changed, 1, "并发同步只有首个写入应 changed=true");
    assert!(!cfg.data.dir.join(LOCK_FILE).exists(), "锁文件应已释放");
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert_eq!(content.matches(BLOCK_BEGIN).count(), 1, "{content}");
    assert_eq!(content.matches(BLOCK_END).count(), 1, "{content}");
    assert!(status(&cfg).in_sync);
}

// ---------------------------------------------------------------------------
// TASK-249：Windows 下 create_new 偶发「拒绝访问」按锁被占用重试
// ---------------------------------------------------------------------------

#[test]
fn lock_busy_treats_exists_and_permission_denied_as_busy() {
    use std::io::{Error, ErrorKind};
    assert!(crate::enhance_lock::lock_busy(&Error::from(
        ErrorKind::AlreadyExists
    )));
    assert!(crate::enhance_lock::lock_busy(&Error::from(
        ErrorKind::PermissionDenied
    )));
    assert!(!crate::enhance_lock::lock_busy(&Error::from(
        ErrorKind::NotFound
    )));
    assert!(!crate::enhance_lock::lock_busy(&Error::from(
        ErrorKind::InvalidInput
    )));
}

#[cfg(windows)]
#[test]
fn directory_at_lock_path_is_treated_as_busy_and_times_out() {
    let (_dir, cfg) = setup("lock-dir", Some(CYNIC_DOC));
    let lock = cfg.data.dir.join(LOCK_FILE);
    fs::create_dir(&lock).unwrap();
    let started = std::time::Instant::now();
    let error = sync_personalization(&cfg).expect_err("目录占位锁应等锁超时报错");
    assert!(error.contains("超时"), "error={error}");
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "应等待到等锁超时而不是立即失败"
    );
    assert!(lock.is_dir(), "不应删除目录占位");
    assert!(!agents_md_path(&cfg).exists(), "超时不应写入 AGENTS.md");
}
