//! TLS 证书工具：从本地 CA 签发叶子证书、读取证书有效期与 SAN、按需签发 CRL。
//!
//! 旧实现（`local_backend.ensure_cert` / `ab_server.ensure_cert`）用 Python cryptography 生成；
//! 这里用 `rcgen` 做同一件事：叶子证书由 `ca.crt`/`ca.key` 签发，SAN 取配置里的列表，
//! 有效期 `not_before = 今天 - 1 天`、`not_after = 今天 + validity_days`。
//!
//! 叶子证书带 CRL 分发点（`CRL_PATH`，挂在 admin 监听上）：schannel 客户端（如 Skydive.exe 的
//! URLSession / libcurl）默认按 `CERT_CHAIN_REVOCATION_CHECK_CHAIN` 做吊销检查，证书没有分发点时会以
//! `CRYPT_E_NO_REVOCATION_CHECK` 拒绝握手。CRL 由 `generate_crl` 现签，admin 路由 `GET /codexs/crl` 提供。

use std::path::Path;

use base64::Engine;
use chrono::{Datelike, Duration, Utc};
use rcgen::{
    BasicConstraints, CertificateParams, CertificateRevocationListParams, CrlDistributionPoint,
    DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyIdMethod, KeyPair,
    KeyUsagePurpose, SerialNumber,
};
use x509_parser::prelude::*;

use crate::error::{CodexsError, Result};

/// CRL 分发点路径（挂在 admin 监听上，明文 HTTP，仅回环）。
pub const CRL_PATH: &str = "/codexs/crl";

/// 现签 CRL 的 `nextUpdate` 提前量（天）。
pub const CRL_VALIDITY_DAYS: i64 = 7;

/// 新建本地开发 CA 时使用的固定 CN；便于证书列表与诊断中一眼识别。
pub const LOCAL_CA_COMMON_NAME: &str = "Codexs Local Development CA";

const MIN_LOCAL_CA_VALIDITY_DAYS: u32 = 3650;
const MAX_LOCAL_CA_VALIDITY_DAYS: u32 = 36500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    pub subject: String,
    pub not_before: String,
    pub not_after: String,
    pub san: Vec<String>,
    /// 证书里的 CRL 分发点 URI（`CRLDistributionPoints` 扩展，按出现顺序）。
    pub crl_distribution_points: Vec<String>,
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafOutcome {
    /// true = 本次新生成/重签；false = 已有证书满足要求，未改动。
    pub generated: bool,
    pub reason: String,
}

/// 叶子证书签发/续期参数（`ensure_leaf` 与 `generate_leaf` 共用）。
#[derive(Debug, Clone, Copy)]
pub struct LeafSpec<'a> {
    pub ca_cert: &'a Path,
    pub ca_key: &'a Path,
    pub leaf_cert: &'a Path,
    pub leaf_key: &'a Path,
    pub common_name: &'a str,
    pub san: &'a [String],
    pub validity_days: u32,
    /// 写入叶子证书 CRL 分发点的 URL；`None` 不写。
    pub crl_url: Option<&'a str>,
}

/// 由 admin 监听地址推导 CRL 分发点 URL（写进叶子证书的 CRL Distribution Points）。
///
/// 通配监听（`0.0.0.0`、`[::]`）与 `localhost` 归一成回环地址，其余原样使用；缺端口时不写端口。
/// 方括号形式（IPv6）先按 `]` 拆主机再取端口，裸 `[::]` 也归一为 `[::1]`。
pub fn crl_url(admin_listen: &str) -> String {
    let listen = admin_listen.trim();
    let (host, port) = if let Some(rest) = listen.strip_prefix('[') {
        match rest.split_once(']') {
            Some((h, after)) => (format!("[{h}]"), after.strip_prefix(':').unwrap_or("")),
            None => (listen.to_string(), ""),
        }
    } else {
        match listen.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => (listen.to_string(), ""),
        }
    };
    let host = match host.as_str() {
        "0.0.0.0" | "localhost" | "" => "127.0.0.1".to_string(),
        "[::]" => "[::1]".to_string(),
        other => other.to_string(),
    };
    if port.is_empty() {
        format!("http://{host}{CRL_PATH}")
    } else {
        format!("http://{host}:{port}{CRL_PATH}")
    }
}

/// 读 PEM 证书文件并解析出首个证书的 DER。
fn read_leaf_der(path: &Path) -> Result<Vec<u8>> {
    let pem = CodexsError::read_to_string(path)?;
    let mut reader = std::io::Cursor::new(pem.as_bytes());
    let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| CodexsError::Message(format!("读取证书 {} 失败：{e}", path.display())))?;
    let first = certs
        .into_iter()
        .next()
        .ok_or_else(|| CodexsError::Message(format!("{} 中没有 PEM 证书", path.display())))?;
    Ok(first.to_vec())
}

/// 解析证书的 subject / 有效期 / SAN / CRL 分发点。
pub fn read_cert_info(path: &Path) -> Result<CertInfo> {
    let der = read_leaf_der(path)?;
    let (_rem, cert) = X509Certificate::from_der(&der)
        .map_err(|e| CodexsError::Message(format!("解析证书 {} 失败：{e}", path.display())))?;
    let nb_ts = cert.validity().not_before.timestamp();
    let na_ts = cert.validity().not_after.timestamp();
    let fmt_ts = |ts: i64| {
        chrono::DateTime::from_timestamp(ts, 0)
            .map(|d| d.to_rfc3339())
            .unwrap_or_else(|| format!("unix:{ts}"))
    };
    let not_before = fmt_ts(nb_ts);
    let not_after = fmt_ts(na_ts);
    let mut san = Vec::new();
    if let Ok(Some(ext)) = cert.subject_alternative_name() {
        for name in &ext.value.general_names {
            if let GeneralName::DNSName(dns) = name {
                san.push((*dns).to_string());
            }
        }
    }
    let mut crl_distribution_points = Vec::new();
    for ext in cert.extensions() {
        if let ParsedExtension::CRLDistributionPoints(points) = ext.parsed_extension() {
            for point in &points.points {
                if let Some(DistributionPointName::FullName(names)) = &point.distribution_point {
                    for name in names {
                        if let GeneralName::URI(uri) = name {
                            crl_distribution_points.push((*uri).to_string());
                        }
                    }
                }
            }
        }
    }
    let expired = na_ts < Utc::now().timestamp();
    Ok(CertInfo {
        subject: cert.subject().to_string(),
        not_before,
        not_after,
        san,
        crl_distribution_points,
        expired,
    })
}

/// 判断叶子证书是否需要生成或重签：文件缺失、证书或私钥损坏/不匹配、非当前 CA 签发、
/// SAN 缺项、过期或（给了 `crl_url` 时）缺 CRL 分发点。
///
/// CA 自身缺失、损坏或与 `ca.key` 不匹配时返回错误；叶子证书或私钥损坏/不匹配视为需要重签。
pub fn leaf_needs_reissue(spec: &LeafSpec<'_>) -> Result<bool> {
    Ok(leaf_reissue_reason(spec)?.is_some())
}

fn leaf_reissue_reason(spec: &LeafSpec<'_>) -> Result<Option<&'static str>> {
    validate_existing_local_ca(spec.ca_cert, spec.ca_key)?;
    let ca_der = read_leaf_der(spec.ca_cert)?;
    let (_, ca_x509) = X509Certificate::from_der(&ca_der).map_err(|e| {
        CodexsError::Message(format!("解析 CA 证书 {} 失败：{e}", spec.ca_cert.display()))
    })?;

    if spec.leaf_cert.is_file() && spec.leaf_key.is_file() {
        let leaf_der = match read_leaf_der(spec.leaf_cert) {
            Ok(der) => der,
            Err(_) => return Ok(Some("叶子证书损坏或无法解析，已用 CA 重签")),
        };
        let (_, leaf_x509) = match X509Certificate::from_der(&leaf_der) {
            Ok(parsed) => parsed,
            Err(_) => return Ok(Some("叶子证书损坏或无法解析，已用 CA 重签")),
        };
        if leaf_x509.issuer().to_string() != ca_x509.subject().to_string()
            || leaf_x509
                .verify_signature(Some(ca_x509.public_key()))
                .is_err()
        {
            return Ok(Some("叶子证书不是由当前 CA 签发，已用 CA 重签"));
        }
        let leaf_key_pair = match load_ca_key_pair(spec.leaf_key) {
            Ok(key_pair) => key_pair,
            Err(_) => return Ok(Some("叶子私钥损坏或无法解析，已用 CA 重签")),
        };
        match public_key_matches_cert(&leaf_x509, &leaf_key_pair, spec.leaf_key) {
            Ok(true) => {}
            Ok(false) => return Ok(Some("叶子证书与私钥不匹配，已用 CA 重签")),
            Err(_) => return Ok(Some("叶子私钥损坏或无法解析，已用 CA 重签")),
        }
        let info = match read_cert_info(spec.leaf_cert) {
            Ok(info) => info,
            Err(_) => return Ok(Some("叶子证书损坏或无法解析，已用 CA 重签")),
        };
        let missing = spec.san.iter().any(|s| !info.san.contains(s));
        let missing_crl = spec
            .crl_url
            .is_some_and(|url| !info.crl_distribution_points.iter().any(|u| u == url));
        if !missing && !info.expired && !missing_crl {
            return Ok(None);
        }
        if !missing && !info.expired {
            return Ok(Some("已有证书缺少 CRL 分发点，已用 CA 重签"));
        }
        return Ok(Some("缺少证书或 SAN 未覆盖或已过期，已用 CA 重签"));
    }
    Ok(Some("缺少证书或 SAN 未覆盖或已过期，已用 CA 重签"))
}

/// 确保叶子证书存在、SAN 覆盖 `san` 且（给了 `crl_url` 时）带该 CRL 分发点；不满足则用 CA 重签。
///
/// 返回 `LeafOutcome`；CA 文件缺失或解析失败时返回错误（不静默跳过）。
pub fn ensure_leaf(spec: &LeafSpec<'_>) -> Result<LeafOutcome> {
    if let Some(reason) = leaf_reissue_reason(spec)? {
        generate_leaf(spec)?;
        return Ok(LeafOutcome {
            generated: true,
            reason: reason.to_string(),
        });
    }
    Ok(LeafOutcome {
        generated: false,
        reason: "已有证书且 SAN 与 CRL 分发点覆盖、未过期".to_string(),
    })
}

/// 确保本地开发 CA 可用：缺失时生成；已存在时只校验不覆盖；只存在一个或文件损坏时报错。
///
/// `leaf_validity_days` 用于推导 CA 有效期（至少 3650 天且不少于叶子有效期的 2 倍）。
pub fn ensure_local_ca(
    ca_cert: &Path,
    ca_key: &Path,
    leaf_validity_days: u32,
) -> Result<LeafOutcome> {
    validate_local_ca_validity_days(leaf_validity_days)?;
    match (ca_cert.is_file(), ca_key.is_file()) {
        (true, true) => {
            let info = read_cert_info(ca_cert)?;
            if info.expired {
                return Err(CodexsError::Message(format!(
                    "本地 CA 已过期：{}；请备份后重新生成本地 CA",
                    ca_cert.display()
                )));
            }
            validate_existing_local_ca(ca_cert, ca_key)?;
            Ok(LeafOutcome {
                generated: false,
                reason: "本地开发 CA 已存在且可解析".to_string(),
            })
        }
        (false, false) => {
            generate_local_ca(ca_cert, ca_key, leaf_validity_days)?;
            Ok(LeafOutcome {
                generated: true,
                reason: "本地开发 CA 不存在，已生成".to_string(),
            })
        }
        (true, false) => Err(CodexsError::Message(format!(
            "本地 CA 文件不完整：证书存在但私钥缺失（{}）；不会自动覆盖，请修复后重试",
            ca_key.display()
        ))),
        (false, true) => Err(CodexsError::Message(format!(
            "本地 CA 文件不完整：私钥存在但证书缺失（{}）；不会自动覆盖，请修复后重试",
            ca_cert.display()
        ))),
    }
}

/// 无条件生成并覆盖本地开发 CA；调用方负责在覆盖前备份旧文件（CLI `--force`）。
pub fn generate_local_ca(ca_cert: &Path, ca_key: &Path, leaf_validity_days: u32) -> Result<()> {
    let ca_validity_days = validate_local_ca_validity_days(leaf_validity_days)?;
    let today = Utc::now().date_naive();
    let not_before = today - Duration::days(1);
    let not_after = today + Duration::days(i64::from(ca_validity_days));
    if !(1..=9999).contains(&not_before.year()) || !(1..=9999).contains(&not_after.year()) {
        return Err(CodexsError::Config(format!(
            "本地 CA 有效期超出可表示范围：{ca_validity_days} 天"
        )));
    }

    let mut params = CertificateParams::new(Vec::<String>::new())
        .map_err(|e| CodexsError::Message(format!("构造本地 CA 证书参数失败：{e}")))?;
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, LOCAL_CA_COMMON_NAME);
    params.not_before = rcgen::date_time_ymd(
        not_before.year(),
        not_before.month() as u8,
        not_before.day() as u8,
    );
    params.not_after = rcgen::date_time_ymd(
        not_after.year(),
        not_after.month() as u8,
        not_after.day() as u8,
    );
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];

    let key_pair = KeyPair::generate()
        .map_err(|e| CodexsError::Message(format!("生成本地 CA 私钥失败：{e}")))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| CodexsError::Message(format!("签发自签本地 CA 证书失败：{e}")))?;

    write_pair_atomic(ca_key, &key_pair.serialize_pem(), ca_cert, &cert.pem())?;
    Ok(())
}

fn validate_local_ca_validity_days(leaf_validity_days: u32) -> Result<u32> {
    if leaf_validity_days == 0 {
        return Err(CodexsError::Config(
            "tls.validity_days 必须 ≥ 1".to_string(),
        ));
    }
    let ca_days = leaf_validity_days
        .saturating_mul(2)
        .max(MIN_LOCAL_CA_VALIDITY_DAYS);
    if ca_days > MAX_LOCAL_CA_VALIDITY_DAYS {
        return Err(CodexsError::Config(format!(
            "tls.validity_days={leaf_validity_days} 过大：本地 CA 有效期不得超过 {MAX_LOCAL_CA_VALIDITY_DAYS} 天"
        )));
    }
    Ok(ca_days)
}

/// 用 CA 签发叶子证书并写盘（原子写）；`crl_url` 非空时写入 CRL 分发点扩展。
pub fn generate_leaf(spec: &LeafSpec<'_>) -> Result<()> {
    if spec.san.is_empty() {
        return Err(CodexsError::Config(format!(
            "签发 {} 的叶子证书时 SAN 列表为空",
            spec.common_name
        )));
    }
    let ca_pem = CodexsError::read_to_string(spec.ca_cert)?;
    let ca_key_pair = load_ca_key_pair(spec.ca_key)?;
    let issuer = Issuer::from_ca_cert_pem(&ca_pem, ca_key_pair).map_err(|e| {
        CodexsError::Message(format!("解析 CA 证书 {} 失败：{e}", spec.ca_cert.display()))
    })?;

    let mut params = CertificateParams::new(spec.san.to_vec())
        .map_err(|e| CodexsError::Message(format!("构造证书参数失败：{e}")))?;
    params
        .distinguished_name
        .push(DnType::CommonName, spec.common_name);
    let today = Utc::now().date_naive();
    let nb = today - Duration::days(1);
    let na = today + Duration::days(i64::from(spec.validity_days));
    params.not_before = rcgen::date_time_ymd(
        nb.format("%Y").to_string().parse().unwrap_or(2026),
        nb.format("%m").to_string().parse().unwrap_or(1),
        nb.format("%d").to_string().parse().unwrap_or(1),
    );
    params.not_after = rcgen::date_time_ymd(
        na.format("%Y").to_string().parse().unwrap_or(2027),
        na.format("%m").to_string().parse().unwrap_or(1),
        na.format("%d").to_string().parse().unwrap_or(1),
    );
    params
        .extended_key_usages
        .push(ExtendedKeyUsagePurpose::ServerAuth);
    params.use_authority_key_identifier_extension = true;
    if let Some(url) = spec.crl_url {
        params.crl_distribution_points.push(CrlDistributionPoint {
            uris: vec![url.to_string()],
        });
    }

    let key_pair =
        KeyPair::generate().map_err(|e| CodexsError::Message(format!("生成叶子私钥失败：{e}")))?;
    let cert = params
        .signed_by(&key_pair, &issuer)
        .map_err(|e| CodexsError::Message(format!("签发叶子证书失败：{e}")))?;

    write_pair_atomic(
        spec.leaf_key,
        &key_pair.serialize_pem(),
        spec.leaf_cert,
        &cert.pem(),
    )?;
    Ok(())
}

fn validate_existing_local_ca(ca_cert: &Path, ca_key: &Path) -> Result<()> {
    let der = read_leaf_der(ca_cert)?;
    let (_, cert) = X509Certificate::from_der(&der).map_err(|e| {
        CodexsError::Message(format!("解析 CA 证书 {} 失败：{e}", ca_cert.display()))
    })?;
    validate_ca_certificate(&cert, ca_cert)?;

    let key_pair = load_ca_key_pair(ca_key)?;
    if !public_key_matches_cert(&cert, &key_pair, ca_key)? {
        return Err(CodexsError::Message(format!(
            "本地 CA 私钥与证书不匹配：{} 的公钥与 {} 的 SPKI 不一致",
            ca_key.display(),
            ca_cert.display()
        )));
    }
    let pem = CodexsError::read_to_string(ca_cert)?;
    Issuer::from_ca_cert_pem(&pem, key_pair).map_err(|e| {
        CodexsError::Message(format!("解析 CA 证书 {} 失败：{e}", ca_cert.display()))
    })?;
    Ok(())
}

fn validate_ca_certificate(cert: &X509Certificate<'_>, ca_cert: &Path) -> Result<()> {
    let basic = cert
        .basic_constraints()
        .map_err(|e| CodexsError::Message(format!("读取 CA BasicConstraints 失败：{e}")))?;
    if !basic.as_ref().is_some_and(|ext| ext.value.ca) {
        return Err(CodexsError::Message(format!(
            "本地 CA 证书不是 CA（缺少 BasicConstraints ca=true）：{}",
            ca_cert.display()
        )));
    }
    if let Some(key_usage) = cert
        .key_usage()
        .map_err(|e| CodexsError::Message(format!("读取 CA KeyUsage 失败：{e}")))?
        && !key_usage.value.key_cert_sign()
    {
        return Err(CodexsError::Message(format!(
            "本地 CA 证书不是 CA（KeyUsage 缺少 keyCertSign）：{}",
            ca_cert.display()
        )));
    }
    cert.verify_signature(None).map_err(|e| {
        CodexsError::Message(format!("本地 CA 自签名校验失败 {}：{e}", ca_cert.display()))
    })?;
    Ok(())
}

fn public_key_matches_cert(
    cert: &X509Certificate<'_>,
    key_pair: &KeyPair,
    key_path: &Path,
) -> Result<bool> {
    let pem = key_pair.public_key_pem();
    let mut reader = std::io::Cursor::new(pem.as_bytes());
    let spki_der = rustls_pemfile::public_keys(&mut reader)
        .next()
        .transpose()
        .map_err(|e| {
            CodexsError::Message(format!("读取私钥 {} 的 SPKI 失败：{e}", key_path.display()))
        })?
        .ok_or_else(|| {
            CodexsError::Message(format!("私钥 {} 未导出 SPKI 公钥", key_path.display()))
        })?;
    let (_, spki) = SubjectPublicKeyInfo::from_der(spki_der.as_ref()).map_err(|e| {
        CodexsError::Message(format!("解析私钥 {} 的 SPKI 失败：{e}", key_path.display()))
    })?;
    Ok(spki.raw == cert.public_key().raw)
}

/// 原子写入成对文件：先写第一个文件，第二个失败时恢复第一个文件的旧内容或删除新建文件。
fn write_pair_atomic(
    first_path: &Path,
    first_contents: &str,
    second_path: &Path,
    second_contents: &str,
) -> Result<()> {
    let old_first = if first_path.exists() {
        Some(std::fs::read(first_path).map_err(|source| CodexsError::Io {
            path: first_path.to_path_buf(),
            source,
        })?)
    } else {
        None
    };
    CodexsError::write_atomic(first_path, first_contents)?;
    if let Err(err) = CodexsError::write_atomic(second_path, second_contents) {
        let rollback = match old_first.as_deref() {
            Some(old) => std::fs::write(first_path, old).map_err(|source| CodexsError::Io {
                path: first_path.to_path_buf(),
                source,
            }),
            None => match std::fs::remove_file(first_path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(source) => Err(CodexsError::Io {
                    path: first_path.to_path_buf(),
                    source,
                }),
            },
        };
        if let Err(rollback_err) = rollback {
            return Err(CodexsError::Message(format!(
                "写入 {} 失败：{err}；回滚 {} 也失败：{rollback_err}",
                second_path.display(),
                first_path.display()
            )));
        }
        return Err(err);
    }
    Ok(())
}

/// 用 CA 现签一张空 CRL（DER）：`thisUpdate` 取今天（UTC），`nextUpdate` 为 `CRL_VALIDITY_DAYS` 天后。
///
/// CRL 的 AKI 取 CA 证书的 Subject Key Identifier（无 SKI 时退回 SHA-256 派生）。
pub fn generate_crl(ca_cert: &Path, ca_key: &Path) -> Result<Vec<u8>> {
    let ca_pem = CodexsError::read_to_string(ca_cert)?;
    let ca_key_pair = load_ca_key_pair(ca_key)?;
    let issuer = Issuer::from_ca_cert_pem(&ca_pem, ca_key_pair).map_err(|e| {
        CodexsError::Message(format!("解析 CA 证书 {} 失败：{e}", ca_cert.display()))
    })?;
    let key_identifier_method = match ca_subject_key_identifier(&ca_pem)? {
        Some(ski) => KeyIdMethod::PreSpecified(ski),
        // 无 SKI 的 CA 退回 rcgen 的 Sha256 派生（只保证 rcgen 内部一致；Windows 传统派生是 SHA-1(SPKI)，换无 SKI 的 CA 需实测 schannel）。
        None => KeyIdMethod::Sha256,
    };
    let today = Utc::now().date_naive();
    let next = today + Duration::days(CRL_VALIDITY_DAYS);
    let params = CertificateRevocationListParams {
        this_update: rcgen::date_time_ymd(today.year(), today.month() as u8, today.day() as u8),
        next_update: rcgen::date_time_ymd(next.year(), next.month() as u8, next.day() as u8),
        crl_number: SerialNumber::from(Utc::now().timestamp().max(0) as u64),
        issuing_distribution_point: None,
        revoked_certs: Vec::new(),
        key_identifier_method,
    };
    let crl = params
        .signed_by(&issuer)
        .map_err(|e| CodexsError::Message(format!("签发 CRL 失败：{e}")))?;
    Ok(crl.der().to_vec())
}

/// 读取 CA 私钥并转成 rcgen 的 `KeyPair`。
///
/// rcgen 的 `ring` 后端只接受 PKCS#8（PEM 头 `PRIVATE KEY`），而 mitmproxy 生成的 `ca.key` 是 PKCS#1
/// （`RSA PRIVATE KEY`）；这里先按原样解析，失败时把 PKCS#1 RSA 私钥包成 PKCS#8 再解析。
pub fn load_ca_key_pair(ca_key: &Path) -> Result<KeyPair> {
    let pem = CodexsError::read_to_string(ca_key)?;
    if let Ok(key_pair) = KeyPair::from_pem(&pem) {
        return Ok(key_pair);
    }
    let mut reader = std::io::Cursor::new(pem.as_bytes());
    let pkcs1 = rustls_pemfile::rsa_private_keys(&mut reader)
        .next()
        .and_then(|r| r.ok())
        .ok_or_else(|| {
            CodexsError::Message(format!(
                "解析 CA 私钥 {} 失败：既不是 PKCS#8 也不是 PKCS#1 RSA 私钥",
                ca_key.display()
            ))
        })?;
    let pkcs8_der = wrap_pkcs1_in_pkcs8(pkcs1.secret_pkcs1_der());
    let pkcs8_pem = format!(
        "-----BEGIN PRIVATE KEY-----
{}
-----END PRIVATE KEY-----
",
        base64_wrapped(&pkcs8_der)
    );
    KeyPair::from_pem(&pkcs8_pem)
        .map_err(|e| CodexsError::Message(format!("解析 CA 私钥 {} 失败：{e}", ca_key.display())))
}

/// 把 PKCS#1 RSA 私钥 DER 包成 PKCS#8 `PrivateKeyInfo` DER（rsaEncryption + NULL 参数）。
fn wrap_pkcs1_in_pkcs8(pkcs1: &[u8]) -> Vec<u8> {
    // AlgorithmIdentifier: SEQUENCE { OID 1.2.840.113549.1.1.1 (rsaEncryption), NULL }
    const RSA_ALG_ID: [u8; 15] = [
        0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00,
    ];
    let mut body = vec![0x02, 0x01, 0x00];
    body.extend_from_slice(&RSA_ALG_ID);
    body.extend(der_tlv(0x04, pkcs1));
    der_tlv(0x30, &body)
}

/// DER 长度字段（短式 / 1–3 字节长式）。
fn der_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else if len < 0x100 {
        vec![0x81, len as u8]
    } else if len < 0x10000 {
        vec![0x82, (len >> 8) as u8, len as u8]
    } else {
        vec![0x83, (len >> 16) as u8, (len >> 8) as u8, len as u8]
    }
}

/// 单个 DER TLV（tag + 长度 + 内容）。
fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(der_len(body.len()));
    out.extend_from_slice(body);
    out
}

/// 标准 base64，每 64 字符换行。
fn base64_wrapped(der: &[u8]) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    encoded
        .as_bytes()
        .chunks(64)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

/// 取 CA 证书的 Subject Key Identifier；证书没有该扩展时返回 `None`。
fn ca_subject_key_identifier(ca_pem: &str) -> Result<Option<Vec<u8>>> {
    let mut reader = std::io::Cursor::new(ca_pem.as_bytes());
    let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| CodexsError::Message(format!("读取 CA 证书 PEM 失败：{e}")))?;
    let first = certs
        .into_iter()
        .next()
        .ok_or_else(|| CodexsError::Message("CA 证书文件中没有 PEM 证书".to_string()))?;
    let (_rem, cert) = X509Certificate::from_der(&first)
        .map_err(|e| CodexsError::Message(format!("解析 CA 证书失败：{e}")))?;
    for ext in cert.extensions() {
        if let ParsedExtension::SubjectKeyIdentifier(ski) = ext.parsed_extension() {
            return Ok(Some(ski.0.to_vec()));
        }
    }
    Ok(None)
}
