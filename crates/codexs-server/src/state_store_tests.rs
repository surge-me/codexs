//! state_store 单元测试：读取问题分类、备份命名、写前备份事件与备份失败语义。

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Duration, Local};
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig, UnmodeledMode,
};
use serde_json::{Map, Value, json};

use crate::state::{EVENT_UNMODELED, RequestLog, human_line};
use crate::state_store::{
    EVENT_STATE_FILE_BACKUP, LoadIssue, backup_file, flag_lossy, flag_unknown_keys,
    flag_wrong_type, is_console_warn_event, is_file_warn_event, load_json, load_json_object,
    write_json, write_state,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-state-store-{tag}-{}-{nanos}",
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

fn test_config(dir: &Path, level: &str) -> CodexsConfig {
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
            level: level.to_string(),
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

#[test]
fn load_json_distinguishes_missing_corrupt_non_object_and_unreadable() {
    let dir = TempDir::new("load");
    let missing = dir.path().join("missing.json");
    assert_eq!(load_json(&missing), (None, None));

    let ok = dir.path().join("ok.json");
    fs::write(&ok, r#"{"a":1}"#).unwrap();
    let (value, issue) = load_json(&ok);
    assert_eq!(issue, None);
    assert_eq!(value.unwrap()["a"], json!(1));
    let (object, issue) = load_json_object(&ok);
    assert_eq!(issue, None);
    assert_eq!(object.unwrap()["a"], json!(1));

    let bad = dir.path().join("bad.json");
    fs::write(&bad, "{not json").unwrap();
    let (value, issue) = load_json(&bad);
    assert!(value.is_none());
    assert!(matches!(issue, Some(LoadIssue::Corrupt(_))));
    assert!(issue.unwrap().reason().contains("JSON 损坏"));

    let array = dir.path().join("array.json");
    fs::write(&array, "[1,2,3]").unwrap();
    let (object, issue) = load_json_object(&array);
    assert!(object.is_none());
    assert!(matches!(issue, Some(LoadIssue::Corrupt(_))));
    assert!(issue.unwrap().reason().contains("JSON 损坏"));

    let scalar = dir.path().join("scalar.json");
    fs::write(&scalar, "42").unwrap();
    let (object, issue) = load_json_object(&scalar);
    assert!(object.is_none());
    assert!(matches!(issue, Some(LoadIssue::Corrupt(_))));

    let subdir = dir.path().join("dir.json");
    fs::create_dir_all(&subdir).unwrap();
    let (value, issue) = load_json(&subdir);
    assert!(value.is_none());
    assert!(matches!(issue, Some(LoadIssue::Unreadable(_))));
    assert!(issue.unwrap().reason().contains("读取失败"));
}

#[test]
fn load_issue_reasons_are_chinese() {
    assert!(
        LoadIssue::Unreadable("denied".into())
            .reason()
            .starts_with("读取失败")
    );
    assert!(
        LoadIssue::Corrupt("eof".into())
            .reason()
            .starts_with("JSON 损坏")
    );
    assert!(
        LoadIssue::Lossy("unknown".into())
            .reason()
            .starts_with("含将被丢弃的内容")
    );
}

#[test]
fn flag_helpers_keep_first_issue_and_describe_reason() {
    let mut issue = None;
    flag_lossy(&mut issue, "first");
    flag_lossy(&mut issue, "second");
    assert_eq!(issue, Some(LoadIssue::Lossy("first".to_string())));

    let doc: Map<String, Value> = json!({"known": 1, "extra": 2}).as_object().unwrap().clone();
    let mut issue = None;
    flag_unknown_keys(&mut issue, &doc, &["known"], "顶层");
    let Some(LoadIssue::Lossy(reason)) = &issue else {
        panic!("应标 Lossy");
    };
    assert!(reason.contains("未知键：extra"), "reason={reason}");
    flag_wrong_type(&mut issue, &doc, "known", |v: &Value| v.is_array(), "数组");
    assert_eq!(
        issue,
        Some(LoadIssue::Lossy("顶层未知键：extra".to_string()))
    );

    let mut issue = None;
    flag_wrong_type(&mut issue, &doc, "known", |v: &Value| v.is_array(), "数组");
    let Some(LoadIssue::Lossy(reason)) = &issue else {
        panic!("应标 Lossy");
    };
    assert!(reason.contains("known 应为数组"), "reason={reason}");

    let mut issue = None;
    flag_wrong_type(
        &mut issue,
        &doc,
        "known",
        |v: &Value| v.as_u64().is_some(),
        "无符号整数",
    );
    assert_eq!(issue, None);
    flag_unknown_keys(&mut issue, &doc, &["known", "extra"], "顶层");
    assert_eq!(issue, None);
}

#[test]
fn backup_file_uses_local_stamp_and_avoids_same_second_collision() {
    let dir = TempDir::new("backup");
    let file = dir.path().join("state.json");
    fs::write(&file, "old").unwrap();
    assert_eq!(backup_file(&dir.path().join("missing.json")).unwrap(), None);

    let stamp = Local::now();
    let next = stamp + Duration::seconds(1);
    let first = format!("state.json.bak-{}", stamp.format("%Y%m%d-%H%M%S"));
    let second = format!("state.json.bak-{}", next.format("%Y%m%d-%H%M%S"));
    fs::write(dir.path().join(&first), "taken").unwrap();
    fs::write(dir.path().join(&second), "taken").unwrap();
    let bak = backup_file(&file).unwrap().expect("应生成备份");
    let name = bak.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("state.json.bak-"), "name={name}");
    assert!(name.ends_with("-1"), "同秒冲突应加 -1：{name}");
    assert_eq!(fs::read_to_string(&bak).unwrap(), "old");

    let plain_dir = TempDir::new("backup-plain");
    let plain = plain_dir.path().join("plain.json");
    fs::write(&plain, "x").unwrap();
    let bak = backup_file(&plain).unwrap().unwrap();
    let name = bak.file_name().unwrap().to_string_lossy().into_owned();
    let suffix = name.strip_prefix("plain.json.bak-").expect("备份名前缀");
    assert_eq!(suffix.len(), 15, "suffix={suffix}");
    assert_eq!(&suffix[8..9], "-");
    assert!(suffix[..8].chars().all(|c| c.is_ascii_digit()));
    assert!(suffix[9..].chars().all(|c| c.is_ascii_digit()));
}

#[test]
fn clean_write_state_does_not_back_up_or_log() {
    let dir = TempDir::new("clean");
    let cfg = test_config(dir.path(), "warn");
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let path = cfg.data.dir.join("state.json");
    fs::write(&path, "old\n").unwrap();
    let bak = write_state(&cfg, &path, "{\"ok\":true}\n", None).unwrap();
    assert_eq!(bak, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"ok\":true}\n");
    assert!(backups_in(&cfg.data.dir, "state.json").is_empty());
    assert!(!cfg.log.file.exists(), "干净写入不记事件");
}

#[test]
fn issue_write_state_backs_up_logs_warn_and_stays_clean_afterwards() {
    let dir = TempDir::new("issue");
    let cfg = test_config(dir.path(), "warn");
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let path = cfg.data.dir.join("state.json");
    fs::write(&path, "{\"legacy\":1}").unwrap();
    let issue = LoadIssue::Lossy("顶层未知键：legacy".to_string());
    let bak = write_state(&cfg, &path, "{\"clean\":true}\n", Some(&issue))
        .unwrap()
        .expect("应生成备份");
    assert_eq!(bak.parent(), Some(cfg.data.dir.as_path()));
    assert_eq!(fs::read_to_string(&bak).unwrap(), "{\"legacy\":1}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"clean\":true}\n");

    let backup_name = bak.file_name().unwrap().to_string_lossy().into_owned();
    let log_text = fs::read_to_string(&cfg.log.file).unwrap();
    let entries: Vec<RequestLog> = log_text
        .lines()
        .map(|line| serde_json::from_str(line).expect("日志行应为 JSON"))
        .collect();
    assert_eq!(entries.len(), 1, "warn 级只应写入备份事件：{log_text}");
    let entry = &entries[0];
    assert_eq!(entry.event, EVENT_STATE_FILE_BACKUP);
    let detail = entry.detail.as_deref().unwrap_or("");
    assert!(detail.contains("file=state.json"), "detail={detail}");
    assert!(
        detail.contains("reason=含将被丢弃的内容：顶层未知键：legacy"),
        "detail={detail}"
    );
    assert!(
        detail.contains(&format!("backup={backup_name}")),
        "detail={detail}"
    );
    assert!(
        human_line(entry).contains(" WARN state_file_backup"),
        "line={}",
        human_line(entry)
    );

    let second = write_state(&cfg, &path, "{\"clean\":2}\n", None).unwrap();
    assert_eq!(second, None, "写回干净后下一次不再备份");
    assert_eq!(backups_in(&cfg.data.dir, "state.json").len(), 1);
}

#[test]
fn backup_failure_returns_500_and_never_overwrites_target() {
    let dir = TempDir::new("fail");
    let cfg = test_config(dir.path(), "info");
    fs::create_dir_all(&cfg.data.dir).unwrap();
    let target = cfg.data.dir.join("state.json");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("marker"), "keep").unwrap();
    let issue = LoadIssue::Corrupt("根节点不是 JSON 对象".to_string());
    let error = write_state(&cfg, &target, "new\n", Some(&issue)).expect_err("备份失败应报错");
    assert_eq!(error.status, 500);
    assert!(
        error.detail.contains("备份失败，未覆盖原文件"),
        "detail={}",
        error.detail
    );
    assert!(target.is_dir(), "原路径不应被覆盖");
    assert_eq!(fs::read_to_string(target.join("marker")).unwrap(), "keep");
    assert!(backups_in(&cfg.data.dir, "state.json").is_empty());
    assert!(!cfg.log.file.exists(), "备份失败不应记事件");
}

#[test]
fn write_json_pretty_prints_with_trailing_newline() {
    let dir = TempDir::new("json");
    let cfg = test_config(dir.path(), "info");
    let path = cfg.data.dir.join("out.json");
    let value = json!({"b": 2, "a": 1});
    let bak = write_json(&cfg, &path, &value, None).unwrap();
    assert_eq!(bak, None);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.ends_with("}\n"), "text={text}");
    assert!(text.contains("\n  \"a\": 1"), "text={text}");
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed, value);
}

#[test]
fn state_file_backup_is_warn_in_file_and_console() {
    assert!(is_file_warn_event(EVENT_STATE_FILE_BACKUP));
    assert!(is_file_warn_event("auto_reload_failed"));
    assert!(!is_file_warn_event(EVENT_UNMODELED));
    assert!(!is_file_warn_event("handler_error"));
    assert!(is_console_warn_event(EVENT_STATE_FILE_BACKUP));
    assert!(is_console_warn_event("auto_reload_failed"));
    assert!(is_console_warn_event(EVENT_UNMODELED));
    assert!(!is_console_warn_event("request"));
    let entry = RequestLog::event(EVENT_STATE_FILE_BACKUP, Some("file=state.json".into()));
    assert!(
        human_line(&entry).contains(" WARN state_file_backup"),
        "line={}",
        human_line(&entry)
    );
}
