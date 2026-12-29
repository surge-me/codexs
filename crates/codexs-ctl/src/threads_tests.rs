//! threads 模块单测：全部使用 `std::env::temp_dir()` 下的唯一临时目录，不触碰真实 `~/.codex`。

use super::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "codexs-threads-{tag}-{}-{nanos}",
            std::process::id()
        ));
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

type ThreadRow<'a> = (&'a str, Option<&'a str>, Option<&'a str>);
type CatalogRow<'a> = (&'a str, &'a str, &'a str);

fn base_threads() -> Vec<ThreadRow<'static>> {
    vec![
        ("a", Some("magpie"), Some("paginated")),
        ("b", Some("magpie"), Some("paginated")),
        ("c", Some("magpie"), None),
        ("d", Some("magpie"), Some("legacy")),
        ("e", Some("openai"), Some("paginated")),
        ("f", None, Some("paginated")),
    ]
}

fn base_catalog() -> Vec<CatalogRow<'static>> {
    vec![
        ("local", "a", "magpie"),
        ("local", "e", "openai"),
        ("cloud", "b", "magpie"),
    ]
}

fn write_fixture(
    home: &Path,
    threads: &[ThreadRow<'_>],
    catalog: &[CatalogRow<'_>],
    rev: Option<i64>,
) {
    fs::create_dir_all(home.join("sqlite")).expect("应能创建 sqlite 目录");
    let con = Connection::open(home.join("state_5.sqlite")).expect("应能创建状态库");
    con.execute_batch(
        "CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT, history_mode TEXT)",
    )
    .expect("应能建 threads 表");
    for &(id, provider, mode) in threads {
        con.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3)",
            params![id, provider, mode],
        )
        .expect("应能插入 threads 行");
    }
    drop(con);
    let con = Connection::open(home.join("sqlite").join("codex.db")).expect("应能创建目录库");
    con.execute_batch(
        "CREATE TABLE local_thread_catalog (host_id TEXT, thread_id TEXT, model_provider TEXT, PRIMARY KEY (host_id, thread_id))",
    )
    .expect("应能建 local_thread_catalog 表");
    con.execute_batch(
        "CREATE TABLE local_thread_catalog_hosts (host_id TEXT PRIMARY KEY, host_kind TEXT)",
    )
    .expect("应能建 local_thread_catalog_hosts 表");
    con.execute_batch(
        "INSERT INTO local_thread_catalog_hosts VALUES ('local', 'local'), ('cloud', 'chatgpt')",
    )
    .expect("应能插入 hosts 行");
    for &(host, tid, provider) in catalog {
        con.execute(
            "INSERT INTO local_thread_catalog VALUES (?1, ?2, ?3)",
            params![host, tid, provider],
        )
        .expect("应能插入目录行");
    }
    if let Some(rev) = rev {
        con.execute_batch(
            "CREATE TABLE local_thread_catalog_metadata (id INTEGER PRIMARY KEY, catalog_revision INTEGER)",
        )
        .expect("应能建 metadata 表");
        con.execute(
            "INSERT INTO local_thread_catalog_metadata VALUES (1, ?1)",
            params![rev],
        )
        .expect("应能插入 metadata 行");
    }
    drop(con);
}

fn bak_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".bak-"))
            {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

fn state_magpie_count(home: &Path) -> i64 {
    let con = Connection::open(home.join("state_5.sqlite")).expect("应能打开状态库");
    con.query_row(
        "SELECT COUNT(*) FROM threads WHERE model_provider = 'magpie'",
        [],
        |row| row.get(0),
    )
    .expect("应能统计 magpie 线程")
}

fn catalog_revision(home: &Path) -> i64 {
    let con = Connection::open(home.join("sqlite").join("codex.db")).expect("应能打开目录库");
    con.query_row(
        "SELECT catalog_revision FROM local_thread_catalog_metadata WHERE id = 1",
        [],
        |row| row.get(0),
    )
    .expect("应能读取 catalog_revision")
}

#[test]
fn dry_run_reports_without_writing_or_backup() {
    let tmp = TempDir::new("dry");
    write_fixture(tmp.path(), &base_threads(), &base_catalog(), Some(41));
    let rep =
        migrate_thread_provider(tmp.path(), "magpie", "openai", true).expect("dry-run 应成功");
    assert_eq!((rep.paginated, rep.other), (2, 2));
    assert_eq!(rep.catalog_rows, 1, "dry-run 的 catalog_rows 是待迁移行数");
    assert_eq!(rep.catalog_total, 3);
    assert_eq!(
        rep.catalog_before,
        vec![("magpie".to_string(), 1), ("openai".to_string(), 1)]
    );
    assert_eq!(rep.catalog_revision, Some(41));
    assert!(rep.bump_needed);
    assert!(!rep.noop);
    assert!(rep.state_backup.is_none());
    assert!(rep.catalog_backup.is_none());
    assert!(bak_files(tmp.path()).is_empty(), "dry-run 不应产生备份");
    assert_eq!(state_magpie_count(tmp.path()), 4);
    assert_eq!(catalog_revision(tmp.path()), 41);
}

#[test]
fn full_migration_updates_state_catalog_and_backups() {
    let tmp = TempDir::new("full");
    write_fixture(tmp.path(), &base_threads(), &base_catalog(), Some(41));
    let rep = migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("迁移应成功");
    assert_eq!((rep.updated_paginated, rep.updated_other), (2, 2));
    assert_eq!(
        rep.state_after,
        vec![("<NULL>".to_string(), 1), ("openai".to_string(), 5)]
    );
    assert_eq!(rep.catalog_rows, 1);
    assert_eq!(rep.catalog_revision, Some(42));
    assert!(rep.bump_needed);
    assert!(!rep.noop);

    let sbak = rep.state_backup.clone().expect("应有状态库备份");
    let cbak = rep.catalog_backup.clone().expect("应有目录库备份");
    assert!(sbak.is_file() && cbak.is_file());
    let sbak_name = sbak.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        sbak_name.starts_with("state_5.sqlite.bak-") && sbak_name.ends_with("-provider-openai"),
        "备份名不符：{sbak_name}"
    );
    let bak = Connection::open(&sbak).expect("备份应可读");
    let bak_magpie: i64 = bak
        .query_row(
            "SELECT COUNT(*) FROM threads WHERE model_provider = 'magpie'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bak_magpie, 4);
    let cbak_con = Connection::open(&cbak).expect("目录备份应可读");
    let cbak_magpie: i64 = cbak_con
        .query_row(
            "SELECT COUNT(*) FROM local_thread_catalog WHERE model_provider = 'magpie'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cbak_magpie, 2);

    assert_eq!(state_magpie_count(tmp.path()), 0);
    let cat = Connection::open(tmp.path().join("sqlite").join("codex.db")).unwrap();
    let local_a: String = cat
        .query_row(
            "SELECT model_provider FROM local_thread_catalog WHERE host_id = 'local' AND thread_id = 'a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_a, "openai");
    let cloud_b: String = cat
        .query_row(
            "SELECT model_provider FROM local_thread_catalog WHERE host_id = 'cloud' AND thread_id = 'b'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cloud_b, "magpie", "cloud 行不应改动");
    assert_eq!(catalog_revision(tmp.path()), 42);
}

#[test]
fn second_run_is_noop_without_new_backups() {
    let tmp = TempDir::new("noop");
    write_fixture(tmp.path(), &base_threads(), &base_catalog(), Some(41));
    migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("首次迁移应成功");
    let n_bak = bak_files(tmp.path()).len();
    assert!(n_bak >= 2, "首次迁移应生成备份：{n_bak}");
    let rep =
        migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("二次运行应成功");
    assert!(rep.noop);
    assert!(rep.state_backup.is_none());
    assert!(rep.catalog_backup.is_none());
    assert_eq!(rep.updated_paginated + rep.updated_other, 0);
    assert_eq!(rep.catalog_rows, 0);
    assert_eq!(rep.catalog_revision, Some(42));
    assert_eq!(bak_files(tmp.path()).len(), n_bak, "noop 不应产生新备份");
    assert_eq!(catalog_revision(tmp.path()), 42);
}

#[test]
fn catalog_only_migration_skips_state_backup_and_bumps() {
    let tmp = TempDir::new("catonly");
    write_fixture(
        tmp.path(),
        &[("e", Some("openai"), Some("paginated"))],
        &[("local", "a", "magpie")],
        Some(7),
    );
    let rep =
        migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("目录补齐应成功");
    assert!(!rep.noop);
    assert!(rep.state_backup.is_none(), "state 无待迁移不应备份");
    assert_eq!(rep.catalog_rows, 1);
    assert_eq!(rep.catalog_revision, Some(8));
    assert!(rep.bump_needed);
    let cbak = rep.catalog_backup.clone().expect("目录应有备份");
    assert!(cbak.is_file());
    assert_eq!(catalog_revision(tmp.path()), 8);
}

#[test]
fn missing_catalog_db_migrates_state_with_warning() {
    let tmp = TempDir::new("nocat");
    write_fixture(
        tmp.path(),
        &[("a", Some("magpie"), Some("paginated"))],
        &[],
        Some(1),
    );
    fs::remove_file(tmp.path().join("sqlite").join("codex.db")).unwrap();
    let rep = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect("缺目录库仍应迁移 state");
    assert_eq!(rep.state_after, vec![("openai".to_string(), 1)]);
    assert!(
        rep.warnings.iter().any(|w| w.contains("不在盘")),
        "{:?}",
        rep.warnings
    );
    assert!(rep.catalog_backup.is_none());
    assert_eq!(rep.catalog_rows, 0);
    assert_eq!(rep.catalog_revision, None);
    assert!(!rep.bump_needed);
    assert!(rep.state_backup.is_some());
    assert_eq!(state_magpie_count(tmp.path()), 0);
}

#[test]
fn locked_catalog_rolls_back_state_without_backups() {
    let tmp = TempDir::new("lock");
    write_fixture(
        tmp.path(),
        &[("a", Some("magpie"), Some("paginated"))],
        &[("local", "a", "magpie")],
        Some(5),
    );
    let catalog_path = tmp.path().join("sqlite").join("codex.db");
    let holder = open_conn(&catalog_path, 200).expect("应能打开目录库");
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let err = migrate_thread_provider_with_timeout(tmp.path(), "magpie", "openai", false, 200)
        .expect_err("目录被占用应报错");
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);
    assert!(err.contains("未做任何修改"), "err={err}");
    assert_eq!(state_magpie_count(tmp.path()), 1, "state 应回滚保持 magpie");
    assert!(bak_files(tmp.path()).is_empty(), "失败不应留下备份");
    assert_eq!(catalog_revision(tmp.path()), 5);
}

#[test]
fn missing_metadata_updates_catalog_without_bump() {
    let tmp = TempDir::new("nometa");
    write_fixture(
        tmp.path(),
        &[("a", Some("magpie"), Some("paginated"))],
        &[("local", "a", "magpie")],
        None,
    );
    let rep = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect("缺 metadata 应仍能迁移");
    assert_eq!(rep.catalog_rows, 1);
    assert_eq!(rep.catalog_revision, None);
    assert!(!rep.bump_needed);
    assert!(rep.catalog_backup.is_some());
    assert!(
        rep.warnings.iter().any(|w| w.contains("catalog_revision")),
        "{:?}",
        rep.warnings
    );
    assert_eq!(state_magpie_count(tmp.path()), 0);
}

#[test]
fn missing_model_provider_column_and_missing_state_file_error() {
    let tmp = TempDir::new("badcol");
    fs::create_dir_all(tmp.path()).unwrap();
    let con = Connection::open(tmp.path().join("state_5.sqlite")).unwrap();
    con.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY)")
        .unwrap();
    drop(con);
    let err = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect_err("缺 model_provider 列应报错");
    assert!(err.contains("model_provider"), "err={err}");
    assert!(err.contains("id"), "应列出已有列：err={err}");

    let missing = tmp.path().join("missing");
    let err =
        migrate_thread_provider(&missing, "magpie", "openai", false).expect_err("缺状态库应报错");
    assert!(err.contains("不存在"), "err={err}");
}

#[test]
fn missing_threads_table_errors() {
    let tmp = TempDir::new("notable");
    fs::create_dir_all(tmp.path()).unwrap();
    let con = Connection::open(tmp.path().join("state_5.sqlite")).unwrap();
    con.execute_batch("CREATE TABLE other (id TEXT PRIMARY KEY)")
        .unwrap();
    drop(con);
    let err = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect_err("缺 threads 表应报错");
    assert!(err.contains("threads"), "err={err}");
}

#[test]
fn missing_history_mode_uses_single_update() {
    let tmp = TempDir::new("nomode");
    fs::create_dir_all(tmp.path()).unwrap();
    let con = Connection::open(tmp.path().join("state_5.sqlite")).unwrap();
    con.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, model_provider TEXT)")
        .unwrap();
    con.execute_batch("INSERT INTO threads VALUES ('a','magpie'),('b','magpie'),('c','openai')")
        .unwrap();
    drop(con);
    let rep = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect("缺 history_mode 应走单条 UPDATE");
    assert_eq!(rep.updated_paginated, 0);
    assert_eq!(rep.updated_other, 2);
    assert_eq!(rep.state_after, vec![("openai".to_string(), 3)]);
    assert!(rep.warnings.iter().any(|w| w.contains("不在盘")));
}

#[test]
fn missing_catalog_tables_warns_and_skips_catalog() {
    let tmp = TempDir::new("nocattables");
    write_fixture(
        tmp.path(),
        &[("a", Some("magpie"), Some("paginated"))],
        &[],
        None,
    );
    let cat_path = tmp.path().join("sqlite").join("codex.db");
    fs::remove_file(&cat_path).unwrap();
    let con = Connection::open(&cat_path).unwrap();
    con.execute_batch("CREATE TABLE unrelated (id INTEGER)")
        .unwrap();
    drop(con);
    let rep = migrate_thread_provider(tmp.path(), "magpie", "openai", false)
        .expect("缺目录表应迁移 state 并告警");
    assert_eq!(state_magpie_count(tmp.path()), 0);
    assert!(
        rep.warnings
            .iter()
            .any(|w| w.contains("缺少 local_thread_catalog/local_thread_catalog_hosts 表")),
        "{:?}",
        rep.warnings
    );
    assert!(rep.catalog_backup.is_none());
    assert_eq!(rep.catalog_rows, 0);
    assert!(!rep.bump_needed);
}

#[test]
fn report_formatting_matches_cli_contract() {
    let tmp = TempDir::new("fmt");
    write_fixture(tmp.path(), &base_threads(), &base_catalog(), Some(41));
    let dry = migrate_thread_provider(tmp.path(), "magpie", "openai", true).unwrap();
    let text = format_report(&dry);
    assert!(text.contains("（dry-run，未写入）"), "{text}");
    assert!(text.contains("待迁移：paginated 2 条，其它 2 条"), "{text}");
    assert!(text.contains("codex.db 本地线程目录迁移前"), "{text}");
    assert!(text.contains("revision=41"), "{text}");
    assert!(text.contains("提示：若 Codex 桌面端正在运行"), "{text}");

    let full = migrate_thread_provider(tmp.path(), "magpie", "openai", false).unwrap();
    let text = format_report(&full);
    assert!(
        text.contains(
            "已迁移：paginated 2 条，其它 2 条；迁移后分布：[('<NULL>', 1), ('openai', 5)]"
        ),
        "{text}"
    );
    assert!(
        text.contains("目录更新 1 行，catalog_revision → 42"),
        "{text}"
    );
    assert!(text.contains("  备份："), "{text}");

    let noop = migrate_thread_provider(tmp.path(), "magpie", "openai", false).unwrap();
    let text = format_report(&noop);
    assert!(
        text.contains("无需迁移：threads 与本地线程目录均无待迁移记录"),
        "{text}"
    );
    assert!(!text.contains("提示："), "noop 不打印提示：{text}");
}

#[test]
fn catalog_only_report_keeps_state_distribution() {
    let tmp = TempDir::new("catfmt");
    write_fixture(
        tmp.path(),
        &[("e", Some("openai"), Some("paginated"))],
        &[("local", "a", "magpie")],
        Some(7),
    );
    let rep =
        migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("目录补齐应成功");
    assert_eq!(rep.state_after, vec![("openai".to_string(), 1)]);
    let text = format_report(&rep);
    assert!(text.contains("迁移后分布：[('openai', 1)]"), "{text}");
    assert!(!text.contains("迁移后分布：[]"), "{text}");
}

#[test]
fn wal_mode_backups_have_no_sidecar_files() {
    let tmp = TempDir::new("wal");
    write_fixture(tmp.path(), &base_threads(), &base_catalog(), Some(41));
    // 两库切到 WAL 模式（与线上一致）。
    for rel in ["state_5.sqlite", "sqlite/codex.db"] {
        let con = Connection::open(tmp.path().join(rel)).expect("应能打开库");
        let mode: String = con
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .expect("应能切换 WAL");
        assert_eq!(mode.to_lowercase(), "wal");
    }
    let rep =
        migrate_thread_provider(tmp.path(), "magpie", "openai", false).expect("WAL 库迁移应成功");
    assert_eq!(state_magpie_count(tmp.path()), 0);
    let baks = bak_files(tmp.path());
    assert_eq!(baks.len(), 2, "应只有两份备份：{baks:?}");
    for path in &baks {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.ends_with("-wal") && !name.ends_with("-shm") && !name.ends_with("-journal"),
            "备份不应带边车：{name}"
        );
        let con = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("备份应可只读打开");
        let integrity: String = con
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let mode: String = con
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "delete", "备份应为 DELETE 日志模式");
    }
    assert_eq!(
        bak_files(tmp.path()).len(),
        2,
        "只读校验后不应新增边车：{:?}",
        bak_files(tmp.path())
    );
    assert_eq!(rep.catalog_revision, Some(42));
}
