//! 旧线程提供方迁移：把 Codex 线程的 `model_provider` 从旧提供方（默认 magpie）迁到
//! `openai`，并同步桌面线程目录 `sqlite/codex.db`。
//!
//! 背景：Codex 桌面端本地线程的输入框预测只对 `modelProvider == "openai"` 的线程生效；
//! 提供方持久化在 `<codex_home>/state_5.sqlite` 的 `threads.model_provider`。本模块镜像
//! Magpie 自己的迁移 SQL 与桌面线程目录更新（`local_thread_catalog` 与
//! `local_thread_catalog_metadata.catalog_revision + 1`），语义见
//! `docs/evidence/diagnosis/2026-12-27-235-其他会话预测不生效根因.md`：
//! - 先取 state 写锁（`BEGIN IMMEDIATE`），需要时再取目录写锁；目录被占用则回滚 state 报错。
//! - 写锁内用独立连接做 SQLite backup（迁移前快照），校验 `integrity_check` 与行数，失败清理半成品。
//! - 零变更（threads 与目录都无待迁移记录）不备份、不 bump revision。
//! - 任何写阶段失败两库 ROLLBACK 并删除本次已建备份。

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Local;
use codexs_core::config::CodexsConfig;
use rusqlite::backup::Backup;
use rusqlite::{Connection, OptionalExtension, params};

use crate::files;
use crate::{CtlResult, ThreadsCmd};

const STATE_DB: &str = "state_5.sqlite";
const CATALOG_DIR: &str = "sqlite";
const CATALOG_DB: &str = "codex.db";
const DEFAULT_BUSY_MS: u32 = 15_000;

/// 迁移结果报告（字段与 CLI 输出、UI 横幅共用）。
#[derive(Debug, Clone)]
pub struct MigrateReport {
    pub state_path: PathBuf,
    pub catalog_path: PathBuf,
    pub from: String,
    pub to: String,
    pub dry_run: bool,
    pub noop: bool,
    pub state_before: Vec<(String, i64)>,
    pub paginated: i64,
    pub other: i64,
    pub updated_paginated: i64,
    pub updated_other: i64,
    pub state_after: Vec<(String, i64)>,
    pub state_backup: Option<PathBuf>,
    pub catalog_before: Vec<(String, i64)>,
    /// dry-run 时为待迁移行数；实际迁移时为已更新行数。
    pub catalog_rows: i64,
    pub catalog_total: i64,
    pub catalog_backup: Option<PathBuf>,
    pub catalog_revision: Option<i64>,
    pub bump_needed: bool,
    pub warnings: Vec<String>,
}

struct StateInfo {
    has_mode: bool,
    paginated: i64,
    other: i64,
    total: i64,
    before: Vec<(String, i64)>,
}

struct CatalogInfo {
    has_tables: bool,
    has_meta: bool,
    before: Vec<(String, i64)>,
    pending_rows: i64,
    total: i64,
    revision: Option<i64>,
}

/// 按默认 busy_timeout（15000ms）迁移 `<codex_home>` 下的线程提供方。
pub fn migrate_thread_provider(
    codex_home: &Path,
    from: &str,
    to: &str,
    dry_run: bool,
) -> Result<MigrateReport, String> {
    migrate_thread_provider_with_timeout(codex_home, from, to, dry_run, DEFAULT_BUSY_MS)
}

/// 同 [`migrate_thread_provider`]，可指定 busy_timeout（测试锁冲突用短超时）。
pub fn migrate_thread_provider_with_timeout(
    codex_home: &Path,
    from: &str,
    to: &str,
    dry_run: bool,
    busy_ms: u32,
) -> Result<MigrateReport, String> {
    let state_path = codex_home.join(STATE_DB);
    let catalog_path = codex_home.join(CATALOG_DIR).join(CATALOG_DB);
    if !state_path.is_file() {
        return Err(format!("状态库不存在：{}", state_path.display()));
    }
    let stamp = files::backup_stamp(Local::now());
    let sc = open_conn(&state_path, busy_ms)?;
    let state = inspect_state(&sc, from, &state_path)?;
    let mut report = MigrateReport {
        state_path: state_path.clone(),
        catalog_path: catalog_path.clone(),
        from: from.to_string(),
        to: to.to_string(),
        dry_run,
        noop: false,
        state_before: state.before.clone(),
        paginated: state.paginated,
        other: state.other,
        updated_paginated: 0,
        updated_other: 0,
        // 未改 state 时（仅目录待迁移）保持迁移前分布，避免报告出现空分布 `[]`。
        state_after: state.before.clone(),
        state_backup: None,
        catalog_before: Vec::new(),
        catalog_rows: 0,
        catalog_total: 0,
        catalog_backup: None,
        catalog_revision: None,
        bump_needed: false,
        warnings: Vec::new(),
    };
    let mut cc: Option<Connection> = None;
    let cat: Option<CatalogInfo> = if catalog_path.is_file() {
        let con = open_conn(&catalog_path, busy_ms)?;
        let info = inspect_catalog(&con, from)?;
        if !info.has_tables {
            report.warnings.push(format!(
                "{}：缺少 local_thread_catalog/local_thread_catalog_hosts 表，未同步目录",
                catalog_path.display()
            ));
        }
        if !info.has_meta {
            report.warnings.push(format!(
                "{}：缺少 local_thread_catalog_metadata 表，未更新 catalog_revision",
                catalog_path.display()
            ));
        }
        report.catalog_before = info.before.clone();
        report.catalog_total = info.total;
        report.catalog_revision = info.revision;
        if dry_run {
            report.catalog_rows = info.pending_rows;
        }
        cc = Some(con);
        Some(info)
    } else {
        report.warnings.push(format!(
            "桌面线程目录不在盘（{}）：未同步目录；若 CODEX_HOME 指错请检查",
            catalog_path.display()
        ));
        None
    };
    let state_need = state.paginated + state.other > 0;
    let cat_need = cat
        .as_ref()
        .is_some_and(|c| c.has_tables && c.pending_rows > 0);
    let bump_needed = cat
        .as_ref()
        .is_some_and(|c| c.has_meta && c.revision.is_some())
        && (state_need || cat_need);
    report.bump_needed = bump_needed;
    if dry_run {
        return Ok(report);
    }
    if !state_need && !cat_need {
        report.noop = true;
        return Ok(report);
    }

    if let Err(e) = sc.execute_batch("BEGIN IMMEDIATE") {
        return Err(format!("{}：获取写锁失败：{e}", state_path.display()));
    }
    let mut cat_tx = false;
    if cat_need || bump_needed {
        let Some(cc_con) = cc.as_mut() else {
            let _ = sc.execute_batch("ROLLBACK");
            return Err(format!(
                "桌面线程目录被占用（{}）：连接不可用；未做任何修改，可稍后重跑",
                catalog_path.display()
            ));
        };
        if let Err(e) = cc_con.execute_batch("BEGIN IMMEDIATE") {
            let _ = sc.execute_batch("ROLLBACK");
            return Err(format!(
                "桌面线程目录被占用（{}）：{e}；未做任何修改，可稍后重跑",
                catalog_path.display()
            ));
        }
        cat_tx = true;
    }

    let write_result: Result<(), String> = (|| {
        if state_need {
            let bak = backup_db(&state_path, to, &stamp, "threads", state.total, busy_ms)?;
            report.state_backup = Some(bak);
            if state.has_mode {
                report.updated_paginated = sc
                    .execute(
                        "UPDATE threads SET model_provider = ?1 WHERE model_provider = ?2 AND history_mode = 'paginated'",
                        params![to, from],
                    )
                    .map_err(|e| format!("更新 threads（paginated）失败：{e}"))?
                    as i64;
                report.updated_other = sc
                    .execute(
                        "UPDATE threads SET model_provider = ?1 WHERE model_provider = ?2 AND (history_mode IS NULL OR history_mode <> 'paginated')",
                        params![to, from],
                    )
                    .map_err(|e| format!("更新 threads（其它）失败：{e}"))?
                    as i64;
            } else {
                report.updated_paginated = 0;
                report.updated_other =
                    sc.execute(
                        "UPDATE threads SET model_provider = ?1 WHERE model_provider = ?2",
                        params![to, from],
                    )
                    .map_err(|e| format!("更新 threads 失败：{e}"))? as i64;
            }
            report.state_after = provider_counts(&sc)?;
        }
        if cat_need {
            let cat_info = cat
                .as_ref()
                .ok_or_else(|| "桌面线程目录信息不存在".to_string())?;
            let cc_con = cc
                .as_ref()
                .ok_or_else(|| "桌面线程目录连接不存在".to_string())?;
            let bak = backup_db(
                &catalog_path,
                to,
                &stamp,
                "local_thread_catalog",
                cat_info.total,
                busy_ms,
            )?;
            report.catalog_backup = Some(bak);
            report.catalog_rows = cc_con
                .execute(
                    "UPDATE local_thread_catalog SET model_provider = ?1 WHERE model_provider = ?2 AND host_id IN (SELECT host_id FROM local_thread_catalog_hosts WHERE host_kind = 'local')",
                    params![to, from],
                )
                .map_err(|e| format!("更新 local_thread_catalog 失败：{e}"))?
                as i64;
        }
        if bump_needed {
            let cat_info = cat
                .as_ref()
                .ok_or_else(|| "桌面线程目录信息不存在".to_string())?;
            let cc_con = cc
                .as_ref()
                .ok_or_else(|| "桌面线程目录连接不存在".to_string())?;
            if report.catalog_backup.is_none() {
                let bak = backup_db(
                    &catalog_path,
                    to,
                    &stamp,
                    "local_thread_catalog",
                    cat_info.total,
                    busy_ms,
                )?;
                report.catalog_backup = Some(bak);
            }
            cc_con
                .execute(
                    "UPDATE local_thread_catalog_metadata SET catalog_revision = catalog_revision + 1 WHERE id = 1",
                    [],
                )
                .map_err(|e| format!("更新 catalog_revision 失败：{e}"))?;
            report.catalog_revision = read_revision(cc_con)?;
        }
        Ok(())
    })();
    if let Err(e) = write_result {
        rollback_quiet(&sc);
        if let Some(cc_con) = cc.as_ref() {
            rollback_quiet(cc_con);
        }
        cleanup_backups(&mut report);
        return Err(e);
    }

    if let Err(e) = sc.execute_batch("COMMIT") {
        rollback_quiet(&sc);
        if cat_tx && let Some(cc_con) = cc.as_ref() {
            rollback_quiet(cc_con);
        }
        cleanup_backups(&mut report);
        return Err(format!("state_5.sqlite 提交失败（{e}）"));
    }
    if cat_tx
        && let Some(cc_con) = cc.as_ref()
        && !cc_con.is_autocommit()
    {
        if let Err(e) = cc_con.execute_batch("COMMIT") {
            return Err(format!(
                "state_5.sqlite 已迁移并提交，但桌面线程目录提交失败（{e}）：请重跑本命令补齐目录"
            ));
        }
    }
    Ok(report)
}

/// 按配置的 `client.codex_home` 迁移（UI 用；自动展开 `~` / `{system_root}`）。
pub fn migrate_for_config(cfg: &CodexsConfig, dry_run: bool) -> Result<MigrateReport, String> {
    let home = files::expand_client_path(&cfg.client.codex_home);
    migrate_thread_provider(&home, "magpie", "openai", dry_run)
}

/// CLI 子命令入口：打印报告；`from == to` 返回 2，迁移失败返回 1，成功返回 0。
pub fn cmd_threads(cfg: &CodexsConfig, cmd: ThreadsCmd) -> CtlResult<u8> {
    match cmd {
        ThreadsCmd::MigrateProvider {
            from,
            to,
            dry_run,
            codex_home,
        } => {
            if from == to {
                eprintln!("--from 与 --to 相同，无需迁移");
                return Ok(2);
            }
            let home =
                codex_home.unwrap_or_else(|| files::expand_client_path(&cfg.client.codex_home));
            match migrate_thread_provider(&home, &from, &to, dry_run) {
                Ok(report) => {
                    print!("{}", format_report(&report));
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("迁移失败：{e}");
                    Ok(1)
                }
            }
        }
    }
}

/// 把报告渲染成中文输出（含结尾换行）。
pub(crate) fn format_report(rep: &MigrateReport) -> String {
    let mut out = String::new();
    let tag = if rep.dry_run {
        "（dry-run，未写入）"
    } else {
        ""
    };
    out.push_str(&format!(
        "state_5.sqlite 迁移前提供方分布：{}{tag}\n",
        format_counts(&rep.state_before)
    ));
    out.push_str(&format!(
        "  待迁移：paginated {} 条，其它 {} 条\n",
        rep.paginated, rep.other
    ));
    if rep.dry_run {
        if rep
            .warnings
            .iter()
            .any(|w| w.contains("桌面线程目录不在盘"))
        {
            out.push_str("桌面线程目录不在盘\n");
        } else if !rep
            .warnings
            .iter()
            .any(|w| w.contains("缺少 local_thread_catalog/local_thread_catalog_hosts 表"))
        {
            out.push_str(&format!(
                "codex.db 本地线程目录迁移前：{}{tag}；待迁移 {} 行；revision={}\n",
                format_counts(&rep.catalog_before),
                rep.catalog_rows,
                format_opt_i64(rep.catalog_revision),
            ));
        }
    } else if rep.noop {
        out.push_str("无需迁移：threads 与本地线程目录均无待迁移记录（不备份、不改 revision）\n");
    } else {
        out.push_str(&format!(
            "  已迁移：paginated {} 条，其它 {} 条；迁移后分布：{}\n",
            rep.updated_paginated,
            rep.updated_other,
            format_counts(&rep.state_after),
        ));
        if let Some(bak) = &rep.state_backup {
            out.push_str(&format!("  备份：{}\n", bak.display()));
        }
        if rep.catalog_rows > 0 || rep.bump_needed || rep.catalog_backup.is_some() {
            let bak = rep
                .catalog_backup
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "None".to_string());
            out.push_str(&format!(
                "  目录更新 {} 行，catalog_revision → {}；备份：{bak}\n",
                rep.catalog_rows,
                format_opt_i64(rep.catalog_revision),
            ));
        }
    }
    for warning in &rep.warnings {
        out.push_str(&format!("警告：{warning}\n"));
    }
    if !rep.noop {
        out.push_str(
            "提示：若 Codex 桌面端正在运行，已加载进 app-server 内存的旧线程会把旧提供方写回；请在退出 Codex 桌面端后运行，或迁移后重启 Codex 桌面端并重跑本命令核对（待迁移 0 条即一致）。\n",
        );
    }
    out
}

fn format_counts(counts: &[(String, i64)]) -> String {
    let parts: Vec<String> = counts
        .iter()
        .map(|(name, count)| format!("('{name}', {count})"))
        .collect();
    format!("[{}]", parts.join(", "))
}

fn format_opt_i64(value: Option<i64>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "None".to_string())
}

fn open_conn(path: &Path, busy_ms: u32) -> Result<Connection, String> {
    let con = Connection::open(path).map_err(|e| format!("打开 {} 失败：{e}", path.display()))?;
    con.busy_timeout(Duration::from_millis(u64::from(busy_ms)))
        .map_err(|e| format!("设置 {} busy_timeout 失败：{e}", path.display()))?;
    Ok(con)
}

fn table_names(con: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = con
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .map_err(|e| format!("读取表清单失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("读取表清单失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取表清单失败：{e}"))
}

fn table_columns(con: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut stmt = con
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .map_err(|e| format!("读取表 {table} 列信息失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("读取表 {table} 列信息失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取表 {table} 列信息失败：{e}"))
}

fn provider_counts(con: &Connection) -> Result<Vec<(String, i64)>, String> {
    let mut stmt = con
        .prepare("SELECT COALESCE(model_provider, '<NULL>'), COUNT(*) FROM threads GROUP BY 1 ORDER BY 1")
        .map_err(|e| format!("读取 threads 提供方分布失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| format!("读取 threads 提供方分布失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取 threads 提供方分布失败：{e}"))
}

fn inspect_state(con: &Connection, from: &str, path: &Path) -> Result<StateInfo, String> {
    let tables = table_names(con).map_err(|e| format!("{}：{e}", path.display()))?;
    if !tables.iter().any(|t| t == "threads") {
        return Err(format!("{}：缺少 threads 表", path.display()));
    }
    let mut cols = table_columns(con, "threads").map_err(|e| format!("{}：{e}", path.display()))?;
    if !cols.iter().any(|c| c == "model_provider") {
        cols.sort();
        return Err(format!(
            "{}：threads 表缺少 model_provider 列（现有列：{}）",
            path.display(),
            cols.join(", ")
        ));
    }
    let has_mode = cols.iter().any(|c| c == "history_mode");
    let (paginated, other) = if has_mode {
        let p = con
            .query_row(
                "SELECT COUNT(*) FROM threads WHERE model_provider = ?1 AND history_mode = 'paginated'",
                params![from],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| format!("{}：统计待迁移线程失败：{e}", path.display()))?;
        let o = con
            .query_row(
                "SELECT COUNT(*) FROM threads WHERE model_provider = ?1 AND (history_mode IS NULL OR history_mode <> 'paginated')",
                params![from],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| format!("{}：统计待迁移线程失败：{e}", path.display()))?;
        (p, o)
    } else {
        let o = con
            .query_row(
                "SELECT COUNT(*) FROM threads WHERE model_provider = ?1",
                params![from],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| format!("{}：统计待迁移线程失败：{e}", path.display()))?;
        (0, o)
    };
    let total = con
        .query_row("SELECT COUNT(*) FROM threads", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(|e| format!("{}：统计 threads 行数失败：{e}", path.display()))?;
    let before = provider_counts(con).map_err(|e| format!("{}：{e}", path.display()))?;
    Ok(StateInfo {
        has_mode,
        paginated,
        other,
        total,
        before,
    })
}

fn inspect_catalog(con: &Connection, from: &str) -> Result<CatalogInfo, String> {
    let tables = table_names(con).map_err(|e| format!("桌面线程目录：{e}"))?;
    let has_tables = tables.iter().any(|t| t == "local_thread_catalog")
        && tables.iter().any(|t| t == "local_thread_catalog_hosts");
    let has_meta = tables.iter().any(|t| t == "local_thread_catalog_metadata");
    let mut before = Vec::new();
    let mut pending_rows = 0;
    let mut total = 0;
    if has_tables {
        let mut stmt = con
            .prepare(
                "SELECT COALESCE(c.model_provider, '<NULL>'), COUNT(*) FROM local_thread_catalog c WHERE c.host_id IN (SELECT host_id FROM local_thread_catalog_hosts WHERE host_kind = 'local') GROUP BY 1 ORDER BY 1",
            )
            .map_err(|e| format!("桌面线程目录：读取本地线程分布失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("桌面线程目录：读取本地线程分布失败：{e}"))?;
        before = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("桌面线程目录：读取本地线程分布失败：{e}"))?;
        pending_rows = con
            .query_row(
                "SELECT COUNT(*) FROM local_thread_catalog WHERE model_provider = ?1 AND host_id IN (SELECT host_id FROM local_thread_catalog_hosts WHERE host_kind = 'local')",
                params![from],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| format!("桌面线程目录：统计待迁移行失败：{e}"))?;
        total = con
            .query_row("SELECT COUNT(*) FROM local_thread_catalog", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|e| format!("桌面线程目录：统计行数失败：{e}"))?;
    }
    let revision = if has_meta { read_revision(con)? } else { None };
    Ok(CatalogInfo {
        has_tables,
        has_meta,
        before,
        pending_rows,
        total,
        revision,
    })
}

fn read_revision(con: &Connection) -> Result<Option<i64>, String> {
    let row: Option<Option<i64>> = con
        .query_row(
            "SELECT catalog_revision FROM local_thread_catalog_metadata WHERE id = 1",
            [],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|e| format!("读取 catalog_revision 失败：{e}"))?;
    Ok(row.flatten())
}

fn unique_backup_path(path: &Path, to: &str, stamp: &str) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let base = format!("{file_name}.bak-{stamp}-provider-{to}");
    let mut dst = parent.join(&base);
    let mut n = 1u32;
    while dst.exists() {
        n += 1;
        dst = parent.join(format!("{base}-{n}"));
    }
    dst
}

fn remove_quiet(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// 删除备份文件及其 SQLite 边车（`-wal`/`-shm`/`-journal`），用于失败清理。
fn remove_backup_files(path: &Path) {
    remove_quiet(path);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.is_empty() {
        return;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    for suffix in ["-wal", "-shm", "-journal"] {
        remove_quiet(&parent.join(format!("{name}{suffix}")));
    }
}

/// 写锁内用独立连接备份（读迁移前快照），校验 integrity 与行数，失败清理半成品。
///
/// 备份库沿用源库的日志模式（WAL）；校验前先在备份连接上改回 DELETE 日志模式并就地校验，
/// 避免只读打开备份库时生成 `-shm`/`-wal` 边车文件。
fn backup_db(
    path: &Path,
    to: &str,
    stamp: &str,
    table: &str,
    expect_count: i64,
    busy_ms: u32,
) -> Result<PathBuf, String> {
    let dst = unique_backup_path(path, to, stamp);
    let result = (|| -> Result<(), String> {
        let src = open_conn(path, busy_ms)?;
        let mut out = Connection::open(&dst)
            .map_err(|e| format!("打开备份文件 {} 失败：{e}", dst.display()))?;
        {
            let backup = Backup::new(&src, &mut out)
                .map_err(|e| format!("备份 {} 失败：{e}", path.display()))?;
            backup
                .run_to_completion(256, Duration::from_millis(0), None)
                .map_err(|e| format!("备份 {} 失败：{e}", path.display()))?;
        }
        drop(src);
        let mode: String = out
            .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
            .map_err(|e| format!("校验备份 {} 失败：{e}", dst.display()))?;
        let integrity: String = out
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|e| format!("校验备份 {} 失败：{e}", dst.display()))?;
        let count: i64 = out
            .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })
            .map_err(|e| format!("校验备份 {} 失败：{e}", dst.display()))?;
        drop(out);
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(format!(
                "备份校验失败：{}（journal_mode={mode}，期望 delete）",
                dst.display()
            ));
        }
        if integrity != "ok" || count != expect_count {
            return Err(format!(
                "备份校验失败：{}（integrity={integrity}，{table} 行数 {count}，期望 {expect_count}）",
                dst.display()
            ));
        }
        Ok(())
    })();
    if let Err(e) = result {
        remove_backup_files(&dst);
        return Err(e);
    }
    Ok(dst)
}

fn rollback_quiet(con: &Connection) {
    if !con.is_autocommit() {
        let _ = con.execute_batch("ROLLBACK");
    }
}

fn cleanup_backups(report: &mut MigrateReport) {
    if let Some(bak) = report.state_backup.take() {
        remove_backup_files(&bak);
    }
    if let Some(bak) = report.catalog_backup.take() {
        remove_backup_files(&bak);
    }
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
