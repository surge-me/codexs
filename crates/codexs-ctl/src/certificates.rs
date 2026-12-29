//! TLS 证书查看、初始化与重签。
//!
//! 本地开发 CA 只在首次初始化时生成；已有 CA 默认不覆盖。`--force` 与显式强制模式会先备份
//! 旧 CA 和叶子证书，再重新签发。CLI 与 UI 共用 [`ensure_or_init`]，避免两套流程分叉。

use std::path::{Path, PathBuf};

use chrono::Utc;
use codexs_core::certs::{
    LeafSpec, crl_url, ensure_local_ca, generate_leaf, generate_local_ca, leaf_needs_reissue,
};
use codexs_core::config::{CodexsConfig, TlsConfig};

use crate::files;
use crate::{CertCmd, CtlError, CtlResult};

const CHATGPT_LABEL: &str = "chatgpt 服务";
const AB_LABEL: &str = "ab 服务";

/// 一次证书初始化/重签的结果。
#[derive(Debug, Clone, Default)]
pub struct CertInitReport {
    pub ca_generated: bool,
    pub leaves_generated: Vec<String>,
    pub backups: Vec<PathBuf>,
}

pub fn cmd_cert(cfg: &CodexsConfig, cmd: CertCmd) -> CtlResult<u8> {
    match cmd {
        CertCmd::Show => cert_show(cfg),
        CertCmd::Ensure => cert_init(cfg, false),
        CertCmd::Init { force } => cert_init(cfg, force),
    }
}

/// 初始化缺失的本地 CA，并按需签发/重签两套叶子证书。
///
/// 所有将被替换的文件都在任何写盘前完成备份。`force = true` 会先备份已有 CA 与叶子证书，再
/// 无条件重新生成；`force = false` 时已有 CA 保持不变，CA 本次新建或叶子缺失/SAN 不全/过期/
/// 缺 CRL 分发点时才会写入叶子文件。无变化时不产生备份。
pub fn ensure_or_init(cfg: &CodexsConfig, force: bool) -> CtlResult<CertInitReport> {
    let tls = &cfg.server.tls;
    if tls.validity_days == 0 {
        return Err(CtlError::config("tls.validity_days 必须 ≥ 1"));
    }

    let ca_cert_exists = tls.ca_cert.is_file();
    let ca_key_exists = tls.ca_key.is_file();
    let ca_missing_both = !ca_cert_exists && !ca_key_exists;
    if !force && !ca_missing_both {
        // 至少存在一个 CA 文件：先做只读校验。两个都在且有效时不写盘；缺一个或损坏直接失败。
        let outcome = ensure_local_ca(&tls.ca_cert, &tls.ca_key, tls.validity_days)
            .map_err(|e| CtlError::failed(format!("初始化本地开发 CA 失败：{e}")))?;
        if outcome.generated {
            return Err(CtlError::failed(
                "内部状态异常：已有 CA 文件时不应生成新 CA".to_string(),
            ));
        }
    }

    let crl = crl_url(&cfg.server.admin_listen);
    let entries = [
        (
            "chatgpt",
            CHATGPT_LABEL,
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.chatgpt_san,
        ),
        ("ab", AB_LABEL, &tls.ab_cert, &tls.ab_key, &tls.ab_san),
    ];
    let mut reissue = [false; 2];
    for (index, (id, _, cert, key, sans)) in entries.iter().enumerate() {
        let spec = leaf_spec(tls, &crl, id, cert, key, sans);
        reissue[index] = force || ca_missing_both || leaf_needs_reissue(&spec)?;
    }

    // 备份阶段：以下路径都在首次写盘之前完成。force 时六件套全部备份；CA 双缺失时叶子必定重签，
    // 也必须先备份旧叶子再创建新 CA；其余情况只备份确实要重签的叶子。
    let mut report = CertInitReport::default();
    if force {
        for path in [
            &tls.ca_cert,
            &tls.ca_key,
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ] {
            backup_if_exists(path, &mut report)?;
        }
    } else if ca_missing_both {
        for path in [
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ] {
            backup_if_exists(path, &mut report)?;
        }
    } else {
        for (index, (_, _, cert, key, _)) in entries.iter().enumerate() {
            if reissue[index] {
                backup_if_exists(cert, &mut report)?;
                backup_if_exists(key, &mut report)?;
            }
        }
    }

    // 写盘阶段：CA 先写，随后写需要重签的叶子。
    if force {
        generate_local_ca(&tls.ca_cert, &tls.ca_key, tls.validity_days)
            .map_err(|e| CtlError::failed(format!("生成本地开发 CA 失败：{e}")))?;
        report.ca_generated = true;
    } else if ca_missing_both {
        let outcome = ensure_local_ca(&tls.ca_cert, &tls.ca_key, tls.validity_days)
            .map_err(|e| CtlError::failed(format!("初始化本地开发 CA 失败：{e}")))?;
        report.ca_generated = outcome.generated;
    }
    for (index, (id, label, cert, key, sans)) in entries.iter().enumerate() {
        if !reissue[index] {
            continue;
        }
        let spec = leaf_spec(tls, &crl, id, cert, key, sans);
        generate_leaf(&spec)
            .map_err(|e| CtlError::failed(format!("生成 {label} 叶子证书失败：{e}")))?;
        report.leaves_generated.push((*label).to_string());
    }
    Ok(report)
}

fn leaf_spec<'a>(
    tls: &'a TlsConfig,
    crl: &'a str,
    fallback_common_name: &'a str,
    cert: &'a Path,
    key: &'a Path,
    sans: &'a [String],
) -> LeafSpec<'a> {
    LeafSpec {
        ca_cert: &tls.ca_cert,
        ca_key: &tls.ca_key,
        leaf_cert: cert,
        leaf_key: key,
        common_name: sans
            .first()
            .map(String::as_str)
            .unwrap_or(fallback_common_name),
        san: sans,
        validity_days: tls.validity_days,
        crl_url: Some(crl),
    }
}

fn backup_if_exists(path: &Path, report: &mut CertInitReport) -> CtlResult<()> {
    if let Some(backup) = files::backup_file(path)? {
        report.backups.push(backup);
    }
    Ok(())
}

fn cert_init(cfg: &CodexsConfig, force: bool) -> CtlResult<u8> {
    let report = ensure_or_init(cfg, force)?;
    let tls = &cfg.server.tls;
    if report.ca_generated {
        println!("本地 CA: 已生成 {}", tls.ca_cert.display());
    } else {
        println!("本地 CA: 已存在，保持不变 {}", tls.ca_cert.display());
    }
    if report.leaves_generated.is_empty() {
        println!("叶子证书: 已符合要求，无需生成或重签");
    } else {
        println!(
            "叶子证书: 已生成/重签 {}",
            report.leaves_generated.join("、")
        );
    }
    for backup in &report.backups {
        println!("备份: {}", backup.display());
    }
    println!(
        "提示：本地 CA 私钥仅用于开发环境，请勿分发 {}",
        tls.ca_key.display()
    );
    Ok(0)
}

fn cert_show(cfg: &CodexsConfig) -> CtlResult<u8> {
    let tls = &cfg.server.tls;
    let now = Utc::now().timestamp();
    let mut ok = true;
    let entries: [(&str, &Path, Option<&Path>); 3] = [
        ("CA", &tls.ca_cert, None),
        ("chatgpt", &tls.chatgpt_cert, Some(&tls.chatgpt_key)),
        ("ab", &tls.ab_cert, Some(&tls.ab_key)),
    ];
    for (label, cert_path, key_path) in entries {
        println!("{label} 证书: {}", cert_path.display());
        match files::inspect_cert(cert_path) {
            Ok(info) => {
                println!("  subject: {}", info.subject);
                println!("  issuer: {}", info.issuer);
                println!("  not_before: {}", files::format_unix_ts(info.not_before));
                let remaining_days = (info.not_after - now).max(0) / 86_400;
                let state = if info.not_after <= now {
                    "已过期"
                } else {
                    "有效"
                };
                println!(
                    "  not_after: {}（{state}，剩余 {remaining_days} 天）",
                    files::format_unix_ts(info.not_after)
                );
                if info.sans.is_empty() {
                    println!("  SAN: -");
                } else {
                    println!("  SAN: {}", info.sans.join(", "));
                }
                if info.not_after <= now {
                    ok = false;
                }
            }
            Err(e) => {
                println!("  [FAIL] {e}");
                ok = false;
            }
        }
        if let Some(key_path) = key_path {
            if key_path.is_file() {
                println!("  key: {}（存在）", key_path.display());
            } else {
                println!("  key: {}（缺失）", key_path.display());
                ok = false;
            }
        }
    }
    if tls.ca_key.is_file() {
        println!("CA key: {}（存在）", tls.ca_key.display());
    } else {
        println!("CA key: {}（缺失）", tls.ca_key.display());
        ok = false;
    }
    Ok(if ok { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use clap::Parser;
    use codexs_core::certs::read_cert_info;
    use codexs_core::config::{
        ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
        TlsConfig, UnmodeledConfig, UnmodeledMode,
    };

    use crate::{Cli, Command};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "codexs-ctl-certs-{tag}-{}-{nanos}",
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

    fn test_config(dir: &Path, validity_days: u32) -> CodexsConfig {
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let certs = dir.join("certs");
        CodexsConfig {
            server: ServerConfig {
                chatgpt_listen: "127.0.0.2:18443".to_string(),
                ab_listen: "127.0.0.1:18443".to_string(),
                admin_listen: "127.0.0.1:18787".to_string(),
                tls: TlsConfig {
                    ca_cert: certs.join("ca.crt"),
                    ca_key: certs.join("ca.key"),
                    chatgpt_cert: certs.join("backend.crt"),
                    chatgpt_key: certs.join("backend.key"),
                    ab_cert: certs.join("server.crt"),
                    ab_key: certs.join("server.key"),
                    chatgpt_san: vec!["chatgpt.com".to_string(), "auth.openai.com".to_string()],
                    ab_san: vec!["ab.chatgpt.com".to_string()],
                    validity_days,
                },
            },
            data: DataConfig {
                dir: data.clone(),
                account: data.join("fake_account.json"),
                user_settings: data.join("fake_user_settings.json"),
                services: data.join("fake_services.json"),
                statsig_snapshot: data.join("ab_initialize.json"),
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

    fn backup_files(dir: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.contains(".bak-"))
            })
            .collect();
        out.sort();
        out
    }

    fn backup_for<'a>(path: &Path, backups: &'a [PathBuf]) -> &'a PathBuf {
        let prefix = format!(
            "{}.bak-",
            path.file_name()
                .expect("测试文件应有文件名")
                .to_string_lossy()
        );
        backups
            .iter()
            .find(|backup| {
                backup
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
            .unwrap_or_else(|| panic!("缺少 {} 的备份", path.display()))
    }

    #[test]
    fn first_init_creates_ca_and_both_leaves() {
        let dir = TempDir::new("first");
        let cfg = test_config(dir.path(), 3650);
        let tls = &cfg.server.tls;
        let report = ensure_or_init(&cfg, false).expect("首次初始化应成功");
        assert!(report.ca_generated);
        assert_eq!(report.leaves_generated, vec!["chatgpt 服务", "ab 服务"]);
        assert!(report.backups.is_empty());
        for path in [
            &tls.ca_cert,
            &tls.ca_key,
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ] {
            assert!(path.is_file(), "应生成 {}", path.display());
        }
        let ca = read_cert_info(&tls.ca_cert).expect("CA 应可解析");
        assert!(ca.subject.contains("Codexs Local Development CA"));
        let chatgpt = read_cert_info(&tls.chatgpt_cert).expect("chatgpt 叶子应可解析");
        assert!(chatgpt.san.iter().any(|name| name == "chatgpt.com"));
        assert!(chatgpt.san.iter().any(|name| name == "auth.openai.com"));
        assert!(
            chatgpt
                .crl_distribution_points
                .iter()
                .any(|url| url == "http://127.0.0.1:18787/codexs/crl")
        );
        let ab = read_cert_info(&tls.ab_cert).expect("ab 叶子应可解析");
        assert_eq!(ab.san, vec!["ab.chatgpt.com".to_string()]);
        assert!(
            !codexs_core::certs::generate_crl(&tls.ca_cert, &tls.ca_key)
                .expect("新 CA 应能签发 CRL")
                .is_empty()
        );
    }

    #[test]
    fn second_init_is_idempotent_without_backups() {
        let dir = TempDir::new("idempotent");
        let cfg = test_config(dir.path(), 3650);
        ensure_or_init(&cfg, false).expect("首次初始化应成功");
        let certs_dir = cfg.server.tls.ca_cert.parent().expect("应有证书目录");
        let before = backup_files(certs_dir);
        let report = ensure_or_init(&cfg, false).expect("重复初始化应成功");
        assert!(!report.ca_generated);
        assert!(report.leaves_generated.is_empty());
        assert!(report.backups.is_empty());
        assert_eq!(backup_files(certs_dir), before);
    }

    #[test]
    fn missing_ca_with_existing_leaves_backs_up_before_reissue() {
        let dir = TempDir::new("missing-ca");
        let cfg = test_config(dir.path(), 3650);
        let tls = &cfg.server.tls;
        ensure_or_init(&cfg, false).expect("首次初始化应成功");
        let leaf_paths = [
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ];
        let old_leaves: Vec<Vec<u8>> = leaf_paths
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        std::fs::remove_file(&tls.ca_cert).unwrap();
        std::fs::remove_file(&tls.ca_key).unwrap();

        let report = ensure_or_init(&cfg, false).expect("CA 缺失时应重建并重签叶子");
        assert!(report.ca_generated);
        assert_eq!(report.leaves_generated, vec!["chatgpt 服务", "ab 服务"]);
        assert_eq!(report.backups.len(), 4);
        assert!(report.backups.iter().all(|path| path.is_file()));
        for (path, old) in leaf_paths.iter().zip(&old_leaves) {
            let backup = backup_for(path, &report.backups);
            assert_eq!(
                std::fs::read(backup).unwrap(),
                *old,
                "旧叶子备份应发生在创建新 CA 与重签之前：{}",
                path.display()
            );
            assert_ne!(std::fs::read(path).unwrap(), *old);
        }
    }

    #[test]
    fn partial_ca_files_error_without_overwriting() {
        let dir = TempDir::new("partial");
        let cfg = test_config(dir.path(), 3650);
        let tls = &cfg.server.tls;
        std::fs::create_dir_all(tls.ca_key.parent().unwrap()).unwrap();
        std::fs::write(&tls.ca_key, "partial").unwrap();

        let err = ensure_or_init(&cfg, false).expect_err("只有 CA key 时必须报错");
        assert_eq!(err.exit_code(), 1);
        assert!(!tls.ca_cert.exists(), "失败时不应补写另一个 CA 文件");
        assert!(!tls.chatgpt_cert.exists(), "CA 未就绪时不应签发叶子");
        assert_eq!(std::fs::read_to_string(&tls.ca_key).unwrap(), "partial");
    }

    #[test]
    fn partial_ca_error_does_not_backup_or_touch_existing_leaves() {
        let dir = TempDir::new("partial-with-leaves");
        let cfg = test_config(dir.path(), 3650);
        let tls = &cfg.server.tls;
        ensure_or_init(&cfg, false).expect("首次初始化应成功");
        let certs_dir = tls.ca_cert.parent().expect("应有证书目录");
        let backups_before = backup_files(certs_dir);
        let leaves_before: Vec<Vec<u8>> = [
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ]
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();
        std::fs::remove_file(&tls.ca_cert).unwrap();

        let err = ensure_or_init(&cfg, false).expect_err("只有 CA key 时必须报错");
        assert_eq!(err.exit_code(), 1);
        assert_eq!(backup_files(certs_dir), backups_before);
        let leaves_after: Vec<Vec<u8>> = [
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ]
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();
        assert_eq!(leaves_after, leaves_before);
        assert!(!tls.ca_cert.exists());
        assert!(
            std::fs::read_to_string(&tls.ca_key)
                .unwrap()
                .contains("PRIVATE KEY")
        );
    }

    #[test]
    fn force_backs_up_and_replaces_ca_and_leaves() {
        let dir = TempDir::new("force");
        let cfg = test_config(dir.path(), 3650);
        let tls = &cfg.server.tls;
        ensure_or_init(&cfg, false).expect("首次初始化应成功");
        let paths = [
            &tls.ca_cert,
            &tls.ca_key,
            &tls.chatgpt_cert,
            &tls.chatgpt_key,
            &tls.ab_cert,
            &tls.ab_key,
        ];
        let old_contents: Vec<Vec<u8>> = paths
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();

        let report = ensure_or_init(&cfg, true).expect("强制重建应成功");
        assert!(report.ca_generated);
        assert_eq!(report.leaves_generated, vec!["chatgpt 服务", "ab 服务"]);
        assert_eq!(report.backups.len(), 6);
        assert!(report.backups.iter().all(|path| path.is_file()));
        for (path, old) in paths.iter().zip(&old_contents) {
            let backup = backup_for(path, &report.backups);
            assert_eq!(
                std::fs::read(backup).unwrap(),
                *old,
                "force 备份必须在替换前完成：{}",
                path.display()
            );
            assert_ne!(std::fs::read(path).unwrap(), *old);
        }
    }

    #[test]
    fn zero_validity_is_config_error_and_writes_nothing() {
        let dir = TempDir::new("zero-days");
        let cfg = test_config(dir.path(), 0);
        let err = ensure_or_init(&cfg, false).expect_err("0 天有效期应报配置错误");
        assert_eq!(err.exit_code(), 2);
        assert!(!cfg.server.tls.ca_cert.exists());
        assert!(!cfg.server.tls.ca_key.exists());
    }

    #[test]
    fn cli_parses_cert_init_and_force_flag() {
        let cli = Cli::try_parse_from(["codexs", "cert", "init", "--force"])
            .expect("cert init --force 应可解析");
        assert!(matches!(
            cli.command,
            Command::Cert {
                cmd: CertCmd::Init { force: true }
            }
        ));
    }
}
