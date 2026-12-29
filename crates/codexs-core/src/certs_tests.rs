//! certs 单元测试：CRL 分发点 URL 归一、叶子证书写入/重签 CRL 分发点、现签 CRL 的结构与 AKI。

use std::fs;
use std::path::{Path, PathBuf};

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose};
use x509_parser::prelude::*;
use x509_parser::revocation_list::CertificateRevocationList;

use crate::certs::{
    CRL_PATH, CRL_VALIDITY_DAYS, LOCAL_CA_COMMON_NAME, LeafSpec, crl_url, ensure_leaf,
    ensure_local_ca, generate_crl, generate_leaf, generate_local_ca, leaf_needs_reissue,
    read_cert_info,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-core-certs-{tag}-{}-{nanos}",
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

/// 生成测试用自签 CA（KeyCertSign + CrlSign，带默认 SKI），返回 (ca_cert, ca_key)。
fn write_test_ca(dir: &Path) -> (PathBuf, PathBuf) {
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params
        .distinguished_name
        .push(DnType::CommonName, "codexs-test-ca");
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    let cert_path = dir.join("ca.crt");
    let key_path = dir.join("ca.key");
    fs::write(&cert_path, cert.pem()).unwrap();
    fs::write(&key_path, key.serialize_pem()).unwrap();
    (cert_path, key_path)
}

#[test]
fn crl_url_normalizes_wildcard_and_localhost() {
    assert_eq!(
        crl_url("127.0.0.1:8787"),
        format!("http://127.0.0.1:8787{CRL_PATH}")
    );
    assert_eq!(crl_url("0.0.0.0:8787"), "http://127.0.0.1:8787/codexs/crl");
    assert_eq!(
        crl_url("localhost:8787"),
        "http://127.0.0.1:8787/codexs/crl"
    );
    assert_eq!(crl_url("[::]:8787"), "http://[::1]:8787/codexs/crl");
    assert_eq!(
        crl_url(" 127.0.0.1:9000 "),
        "http://127.0.0.1:9000/codexs/crl"
    );
    assert_eq!(crl_url("127.0.0.1"), "http://127.0.0.1/codexs/crl");
    // 方括号 IPv6：裸 `[::]` / `[::1]` 与带端口两种形态。
    assert_eq!(crl_url("[::]"), "http://[::1]/codexs/crl");
    assert_eq!(crl_url("[::]:8787"), "http://[::1]:8787/codexs/crl");
    assert_eq!(crl_url("[::1]"), "http://[::1]/codexs/crl");
    assert_eq!(crl_url("[::1]:8787"), "http://[::1]:8787/codexs/crl");
}

#[test]
fn generate_leaf_writes_crl_distribution_point() {
    let dir = TempDir::new("leaf-crl");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let url = crl_url("127.0.0.1:8787");

    generate_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: Some(&url),
    })
    .unwrap();
    let info = read_cert_info(&leaf_cert).unwrap();
    assert_eq!(info.crl_distribution_points, vec![url.clone()]);

    // 不给 CRL URL 时不写分发点（负控：确认断言有区分度）。
    let plain_cert = dir.path().join("plain.crt");
    let plain_key = dir.path().join("plain.key");
    generate_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &plain_cert,
        leaf_key: &plain_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    })
    .unwrap();
    assert!(
        read_cert_info(&plain_cert)
            .unwrap()
            .crl_distribution_points
            .is_empty()
    );
}

#[test]
fn ensure_leaf_reissues_existing_leaf_missing_crl_point() {
    let dir = TempDir::new("ensure-crl");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let url = crl_url("127.0.0.1:8787");

    // 旧证书：SAN 覆盖、未过期，但没有 CRL 分发点。
    generate_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    })
    .unwrap();
    let old_key_pem = fs::read_to_string(&leaf_key).unwrap();

    // 负控：不带 crl_url 时旧证书被接受、不重签。
    let unchanged = ensure_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    })
    .unwrap();
    assert!(!unchanged.generated);
    assert_eq!(fs::read_to_string(&leaf_key).unwrap(), old_key_pem);

    // 带 crl_url：缺分发点 → 重签，并换上分发点与新私钥。
    let reissued = ensure_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: Some(&url),
    })
    .unwrap();
    assert!(reissued.generated);
    assert!(
        reissued.reason.contains("CRL 分发点"),
        "{}",
        reissued.reason
    );
    let info = read_cert_info(&leaf_cert).unwrap();
    assert_eq!(info.crl_distribution_points, vec![url.clone()]);
    assert_eq!(info.san, san);
    assert_ne!(fs::read_to_string(&leaf_key).unwrap(), old_key_pem);

    // 再次调用：已满足，不重签。
    let again = ensure_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: Some(&url),
    })
    .unwrap();
    assert!(!again.generated);

    // 分发点 URL 变了 → 再次重签。
    let moved = ensure_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: Some("http://127.0.0.1:9999/codexs/crl"),
    })
    .unwrap();
    assert!(moved.generated);
    assert_eq!(
        read_cert_info(&leaf_cert).unwrap().crl_distribution_points,
        vec!["http://127.0.0.1:9999/codexs/crl".to_string()]
    );
}

#[test]
fn generate_crl_is_parseable_and_matches_ca() {
    let dir = TempDir::new("crl");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let der = generate_crl(&ca_cert, &ca_key).unwrap();

    let (_rem, crl) = CertificateRevocationList::from_der(&der).unwrap();
    let ca_pem = fs::read_to_string(&ca_cert).unwrap();
    let mut reader = std::io::Cursor::new(ca_pem.as_bytes());
    let ca_der = rustls_pemfile::certs(&mut reader).next().unwrap().unwrap();
    let (_rem, ca) = X509Certificate::from_der(&ca_der).unwrap();

    assert_eq!(crl.issuer().to_string(), ca.subject().to_string());
    let next = crl.next_update().expect("CRL 必须有 nextUpdate");
    assert!(next.timestamp() > crl.last_update().timestamp());
    assert_eq!(crl.version(), Some(X509Version::V2));
    let today = chrono::Utc::now().date_naive();
    assert_eq!(
        crl.last_update().timestamp(),
        today.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp()
    );
    let expected_next = today + chrono::Duration::days(CRL_VALIDITY_DAYS);
    assert_eq!(
        next.timestamp(),
        expected_next
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    );
    assert_eq!(crl.iter_revoked_certificates().count(), 0);

    // AKI 必须等于 CA 的 SKI，schannel / CryptoAPI 才能把 CRL 对上签发者。
    let ca_ski = ca
        .extensions()
        .iter()
        .find_map(|ext| match ext.parsed_extension() {
            ParsedExtension::SubjectKeyIdentifier(ski) => Some(ski.0.to_vec()),
            _ => None,
        })
        .expect("测试 CA 应带 SKI");
    let crl_aki = crl
        .extensions()
        .iter()
        .find_map(|ext| match ext.parsed_extension() {
            ParsedExtension::AuthorityKeyIdentifier(aki) => {
                aki.key_identifier.as_ref().map(|k| k.0.to_vec())
            }
            _ => None,
        })
        .expect("CRL 应带 AKI");
    assert_eq!(crl_aki, ca_ski);
}

#[test]
fn generate_crl_reports_missing_ca() {
    let dir = TempDir::new("crl-missing");
    let err = generate_crl(&dir.path().join("nope.crt"), &dir.path().join("nope.key")).unwrap_err();
    assert!(err.to_string().contains("nope.crt"), "{err}");
}

/// 一次性测试夹具：自签 RSA-2048 CA 证书与其 PKCS#1（`RSA PRIVATE KEY`）私钥，仅用于本测试，不是任何系统的凭证。
const RSA_CA_CERT_PEM: &str = r"-----BEGIN CERTIFICATE-----
MIIDNjCCAh6gAwIBAgIUGVSXJB1lU1MGhTDm7+zyCI9nI6IwDQYJKoZIhvcNAQEL
BQAwMzEUMBIGA1UECgwLY29kZXhzLXRlc3QxGzAZBgNVBAMMEmNvZGV4cy10ZXN0
LXJzYS1jYTAeFw0yNjEyMjYwMDEwMjNaFw0zNjEyMjQwMDEwMjNaMDMxFDASBgNV
BAoMC2NvZGV4cy10ZXN0MRswGQYDVQQDDBJjb2RleHMtdGVzdC1yc2EtY2EwggEi
MA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCQnw7XL58AhUBXsgx+6ER+uLcW
BACBsOyiFZ28zpmQk7iQNpNnvd9YmP+7As2lhho28vmGF1wBfzwe11ZwmInckiQQ
8vM8BoLbl+Twv5qeiMyBXWT+CHPgrE1qNNzBnj/VKLoHSonfvVTPacVU2pZjjoQw
rexcPlv+KvDIWfRgpNJX81Ojh37uqyzxMCIu2HET8g3zI7vxiJOqP32FNYzM1Tiq
QttgDM+ZdDo8WT3RYnYTB7ZnYDFHFiHK+OXwgiR4u+11a675Zq3GinpQ8+kQ5tpO
pnUeW+h3wWXkXyjHgxc9SGelKvH8cRTE7wNJNxYjtBYygHYIyoU3iZ/F4vtzAgMB
AAGjQjBAMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMB0GA1UdDgQW
BBQ1xiBYz+hwY94qcKxc7EGFdXnmgjANBgkqhkiG9w0BAQsFAAOCAQEACYXoyj8d
p/dwl8zbYXN1FmhAt4WKp5s8//Lp/6ePgqCRjWNm1hrgGfJDx4EP2+U/oWmq/3K0
u27FQubHHNU0lws2VictXazu8WaI1dhEiHoTW1ULQOh01DXBjhWYagSoDylBrt+k
Cb+/VKYcD/kcyMYJgAhPGuVvNVoRq60hQQq7Rm8Tjem/6wrJLGOy3dTM83KDZaDV
dVIgFDUD/NB7MgjMdro/4Vi7n4JAsuTJ4NgbX1WI6W9sXt5B9c2Yav72AGew0LwR
Kbb1VeXX5YchpQlzzzVm8sF2B4WLHoVRZF8tVBpaDd3iuMrtpE0waOWIHtgBido7
KVoW86enuB+8lA==
-----END CERTIFICATE-----
";

const RSA_CA_KEY_PKCS1_PEM: &str = r"-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEAkJ8O1y+fAIVAV7IMfuhEfri3FgQAgbDsohWdvM6ZkJO4kDaT
Z73fWJj/uwLNpYYaNvL5hhdcAX88HtdWcJiJ3JIkEPLzPAaC25fk8L+anojMgV1k
/ghz4KxNajTcwZ4/1Si6B0qJ371Uz2nFVNqWY46EMK3sXD5b/irwyFn0YKTSV/NT
o4d+7qss8TAiLthxE/IN8yO78YiTqj99hTWMzNU4qkLbYAzPmXQ6PFk90WJ2Ewe2
Z2AxRxYhyvjl8IIkeLvtdWuu+Watxop6UPPpEObaTqZ1Hlvod8Fl5F8ox4MXPUhn
pSrx/HEUxO8DSTcWI7QWMoB2CMqFN4mfxeL7cwIDAQABAoIBAD7osa/xSx0S2bZM
ARuDNahZ+WpeO0ovCABJnt/ujuZRG8u/scdC1NDZXQSgZ4xFFUopz1kA+Ei+bAyO
Z097SxzjhUTKKfxGaM3U+QWwkzW7FBqB4diPHLjyuookjJK8n8+9c46QYgEtfqLq
w6fxndGYwO/b+CD4D1Q0oaDFYIRZBq+V1S/AGw/aXKOg2cCGKlOwOR2N3hYMLG0L
S+sUH0EdhcrQ14D8csHt/yeEzqD/ayxbqZAT50tAsigpTVCffcAJ1UYmmixYohXz
CtUlXZ1vkF5p4i+kIlLIYsLgyqOKMcISzXEDENd27mbBZ25+sQQp/DA8Wb47+GDE
vd+xBOECgYEAwbUMSvY6g9ImqWax7eY5k9X5D1UIUSABdO1dRb30x8etohhLsTKg
kD483WixVHTkw95P2AovZU/Rd0jo5Aa/VgFGP4bOyj0pC7NPBizHugvfAEhIHjMr
KHFqVh1Wr1dFWbqLfHmF5iYA2n1DzXJj9/MdRli0U9RgIGuCzcKphk8CgYEAvyED
FI1bQG/WsZuvZuHa3EqhILCB0+Js+/TikYU7brrUaGkHfMbDwBJBqW4TQaLEfg1u
uAELFi8ECKVgYfH6tlUyLKg2Fpnyt/aFsVjLEVxXSjhrn9um+vFf4k9H2+1p+1N/
m6VWE/f9Tbu6K1DJ/6sVmv4t465iN2x4VsSgU50CgYEAkgUjtiJ1K8ewQ0TZ3gcN
4kaLUCZ+dYEV+AmypQ8zxaHdXvLHpFUQuotgIFt6SbswdAJS1/2ditanhS8d+D6p
33BofxzlJ4kBNwO9D1+UU8f9G95hFvrljsAoM7A8F0NHUQORgIyvBjYhsJJ7GRUh
DNlkeRIHJaZTrDy/RtJ2LnsCgYAG7GU2K2Cw1txKFr+l1GyfKjzn+DzbtgoInnhO
mSrr+eyT06onxPN2U7L5NjmQWRsRDd+C3tbN+OoGficdpSxVyoRExdsfunfmXhG9
uN+yQ0wOLjkH02cbE/9LLWAHAXSjXAT1WGnj00njtPcrdoO6tTHVKXv0EW8RXuaF
Dh5YqQKBgDAsV2zH7RCMHsaaP3YjbAkBp0kNQ4c1onYGmA5+QzGsgB22YO/3TEAk
ab2zYgR9V2VvpJHp3OD6KaVGUnxETOZBou4oStbY2oEt/aQwo2CWOAZNjQWS2NuH
9XkQNHCDo8Ku+U1L4r4JwSK5ictWW3kTyI1Pa7oEKwzD4FQDNmIB
-----END RSA PRIVATE KEY-----
";

/// mitmproxy 生成的 ca.key 是 PKCS#1（`RSA PRIVATE KEY`），而 rcgen 的 ring 后端只认 PKCS#8；
/// 确认 load_ca_key_pair 能把 PKCS#1 包成 PKCS#8，generate_crl / generate_leaf 都能用它签发。
#[test]
fn load_ca_key_pair_accepts_pkcs1_rsa_key() {
    let dir = TempDir::new("pkcs1");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");
    fs::write(&ca_cert, RSA_CA_CERT_PEM).unwrap();
    fs::write(&ca_key, RSA_CA_KEY_PKCS1_PEM).unwrap();

    // 负控：PKCS#1 原样交给 rcgen 会失败（证明该样本确实是 ring 后端不认的格式）。
    assert!(KeyPair::from_pem(RSA_CA_KEY_PKCS1_PEM).is_err());
    let pair = crate::certs::load_ca_key_pair(&ca_key).unwrap();
    let loaded = pair.serialize_pem();
    assert!(loaded.starts_with("-----BEGIN PRIVATE KEY-----"));
    assert!(!loaded.contains("RSA PRIVATE KEY"));

    let der = generate_crl(&ca_cert, &ca_key).unwrap();
    let (_rem, crl) = CertificateRevocationList::from_der(&der).unwrap();
    assert_eq!(crl.iter_revoked_certificates().count(), 0);

    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    generate_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: Some("http://127.0.0.1:8787/codexs/crl"),
    })
    .unwrap();
    assert_eq!(
        read_cert_info(&leaf_cert).unwrap().crl_distribution_points,
        vec!["http://127.0.0.1:8787/codexs/crl".to_string()]
    );
}

#[test]
fn ensure_local_ca_generates_in_nested_dir_and_is_idempotent() {
    let dir = TempDir::new("local-ca");
    let cert_dir = dir.path().join("nested").join("certs");
    let ca_cert = cert_dir.join("ca.crt");
    let ca_key = cert_dir.join("ca.key");

    let first = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    assert!(first.generated, "{}", first.reason);
    assert!(first.reason.contains("已生成"), "{}", first.reason);
    assert!(ca_cert.is_file());
    assert!(ca_key.is_file());

    let info = read_cert_info(&ca_cert).unwrap();
    assert!(
        info.subject.contains(LOCAL_CA_COMMON_NAME),
        "subject={}",
        info.subject
    );
    assert!(!info.expired);
    let key_pem = fs::read_to_string(&ca_key).unwrap();
    assert!(key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));
    crate::certs::load_ca_key_pair(&ca_key).expect("生成的 CA 私钥应可加载");

    let cert_before = fs::read_to_string(&ca_cert).unwrap();
    let key_before = fs::read_to_string(&ca_key).unwrap();
    let second = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    assert!(!second.generated, "{}", second.reason);
    assert!(second.reason.contains("已存在"), "{}", second.reason);
    assert_eq!(fs::read_to_string(&ca_cert).unwrap(), cert_before);
    assert_eq!(fs::read_to_string(&ca_key).unwrap(), key_before);

    // 用生成的 CA 实际签发叶子，并确认 CA 到期日晚于叶子。
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let url = crl_url("127.0.0.1:8787");
    generate_leaf(&LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 3650,
        crl_url: Some(&url),
    })
    .unwrap();
    let leaf_info = read_cert_info(&leaf_cert).unwrap();
    assert_eq!(leaf_info.san, san);
    assert_eq!(leaf_info.crl_distribution_points, vec![url]);
    let ca_until = chrono::DateTime::parse_from_rfc3339(&info.not_after).unwrap();
    let leaf_until = chrono::DateTime::parse_from_rfc3339(&leaf_info.not_after).unwrap();
    assert!(ca_until > leaf_until, "CA 有效期应长于叶子证书");
}

#[test]
fn ensure_local_ca_rejects_partial_corrupt_or_zero_validity_without_overwrite() {
    let dir = TempDir::new("local-ca-partial");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");

    // 只有证书。
    fs::write(&ca_cert, "cert-only-sentinel").unwrap();
    let err = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("不完整"), "{err}");
    assert_eq!(fs::read_to_string(&ca_cert).unwrap(), "cert-only-sentinel");
    assert!(!ca_key.exists(), "失败时不得补写缺失私钥");

    // 只有私钥。
    fs::remove_file(&ca_cert).unwrap();
    fs::write(&ca_key, "key-only-sentinel").unwrap();
    let err = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("不完整"), "{err}");
    assert_eq!(fs::read_to_string(&ca_key).unwrap(), "key-only-sentinel");
    assert!(!ca_cert.exists(), "失败时不得补写缺失证书");

    // 两个文件都损坏：报错且不覆盖。
    fs::write(&ca_cert, "not-a-cert").unwrap();
    fs::write(&ca_key, "not-a-key").unwrap();
    let err = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("ca.crt"), "{err}");
    assert_eq!(fs::read_to_string(&ca_cert).unwrap(), "not-a-cert");
    assert_eq!(fs::read_to_string(&ca_key).unwrap(), "not-a-key");

    // validity_days=0 不得创建文件。
    let zero_cert = dir.path().join("zero-ca.crt");
    let zero_key = dir.path().join("zero-ca.key");
    let err = ensure_local_ca(&zero_cert, &zero_key, 0).unwrap_err();
    assert!(err.to_string().contains("≥ 1"), "{err}");
    assert!(!zero_cert.exists());
    assert!(!zero_key.exists());
}

#[test]
fn generate_local_ca_overwrites_existing_pair() {
    let dir = TempDir::new("local-ca-force");
    let ca_cert = dir.path().join("force").join("ca.crt");
    let ca_key = dir.path().join("force").join("ca.key");

    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    let first_cert = fs::read_to_string(&ca_cert).unwrap();
    let first_key = fs::read_to_string(&ca_key).unwrap();

    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    assert_ne!(fs::read_to_string(&ca_cert).unwrap(), first_cert);
    assert_ne!(fs::read_to_string(&ca_key).unwrap(), first_key);
    crate::certs::load_ca_key_pair(&ca_key).expect("覆盖后的 CA 私钥应可加载");
    assert!(
        read_cert_info(&ca_cert)
            .unwrap()
            .subject
            .contains(LOCAL_CA_COMMON_NAME)
    );
}

#[test]
fn leaf_needs_reissue_matches_ensure_leaf_rules() {
    let dir = TempDir::new("leaf-needs-reissue");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let url = crl_url("127.0.0.1:8787");
    let mut spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    };

    assert!(leaf_needs_reissue(&spec).unwrap(), "文件缺失时应重签");
    generate_leaf(&spec).unwrap();
    assert!(
        !leaf_needs_reissue(&spec).unwrap(),
        "SAN 与有效期满足且不要求 CRL 时不应重签"
    );
    spec.crl_url = Some(&url);
    assert!(
        leaf_needs_reissue(&spec).unwrap(),
        "缺少 CRL 分发点时应重签"
    );
    let outcome = ensure_leaf(&spec).unwrap();
    assert!(outcome.generated);
    assert!(!leaf_needs_reissue(&spec).unwrap());

    fs::remove_file(&leaf_key).unwrap();
    assert!(leaf_needs_reissue(&spec).unwrap(), "叶子私钥缺失时应重签");

    fs::write(&leaf_cert, "broken-leaf").unwrap();
    fs::write(&leaf_key, "broken-key").unwrap();
    assert!(
        leaf_needs_reissue(&spec).unwrap(),
        "叶子证书损坏应视为需要重签"
    );
    let repaired = ensure_leaf(&spec).unwrap();
    assert!(repaired.generated, "{}", repaired.reason);
    assert!(!leaf_needs_reissue(&spec).unwrap());

    fs::write(&ca_cert, "broken-ca").unwrap();
    assert!(
        leaf_needs_reissue(&spec).is_err(),
        "CA 自身损坏仍应显式报错"
    );
}

#[test]
fn ensure_local_ca_rejects_non_ca_and_mismatched_key() {
    let dir = TempDir::new("local-ca-identity");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");

    // 非 CA 自签证书：BasicConstraints 不是 CA，必须拒绝且不覆盖。
    let params = CertificateParams::new(vec!["not-a-ca.example".to_string()]).unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    fs::write(&ca_cert, cert.pem()).unwrap();
    fs::write(&ca_key, key.serialize_pem()).unwrap();
    let cert_before = fs::read_to_string(&ca_cert).unwrap();
    let key_before = fs::read_to_string(&ca_key).unwrap();
    let err = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("不是 CA"), "{err}");
    assert_eq!(fs::read_to_string(&ca_cert).unwrap(), cert_before);
    assert_eq!(fs::read_to_string(&ca_key).unwrap(), key_before);

    // CA 证书与另一把 CA 私钥不匹配，必须拒绝且不覆盖。
    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    let other_cert = dir.path().join("other.crt");
    let other_key = dir.path().join("other.key");
    generate_local_ca(&other_cert, &other_key, 3650).unwrap();
    fs::copy(&other_key, &ca_key).unwrap();
    let cert_before = fs::read_to_string(&ca_cert).unwrap();
    let key_before = fs::read_to_string(&ca_key).unwrap();
    let err = ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("不匹配"), "{err}");
    assert_eq!(fs::read_to_string(&ca_cert).unwrap(), cert_before);
    assert_eq!(fs::read_to_string(&ca_key).unwrap(), key_before);
}

#[test]
fn replacing_ca_marks_old_leaf_for_reissue() {
    let dir = TempDir::new("ca-replaced");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let url = crl_url("127.0.0.1:8787");

    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    let spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 3650,
        crl_url: Some(&url),
    };
    generate_leaf(&spec).unwrap();
    assert!(!leaf_needs_reissue(&spec).unwrap());
    let old_leaf_key = fs::read_to_string(&leaf_key).unwrap();

    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    assert!(
        leaf_needs_reissue(&spec).unwrap(),
        "CA 更换后旧叶子必须判定为需重签"
    );
    let outcome = ensure_leaf(&spec).unwrap();
    assert!(outcome.generated, "{}", outcome.reason);
    assert_ne!(fs::read_to_string(&leaf_key).unwrap(), old_leaf_key);
    assert!(!leaf_needs_reissue(&spec).unwrap());
}

#[test]
fn leaf_reissue_rejects_mismatched_ca_key() {
    let dir = TempDir::new("leaf-ca-key-mismatch");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");
    let other_cert = dir.path().join("other.crt");
    let other_key = dir.path().join("other.key");
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];

    generate_local_ca(&ca_cert, &ca_key, 3650).unwrap();
    let spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 3650,
        crl_url: None,
    };
    generate_leaf(&spec).unwrap();
    assert!(!leaf_needs_reissue(&spec).unwrap());

    generate_local_ca(&other_cert, &other_key, 3650).unwrap();
    fs::copy(&other_key, &ca_key).unwrap();
    let err = leaf_needs_reissue(&spec).unwrap_err();
    assert!(err.to_string().contains("不匹配"), "{err}");
    let err = ensure_leaf(&spec).unwrap_err();
    assert!(err.to_string().contains("不匹配"), "{err}");
}

#[test]
fn leaf_key_mismatch_or_corruption_marks_for_reissue() {
    let dir = TempDir::new("leaf-key-mismatch");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    let san = vec!["chatgpt.com".to_string()];
    let spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    };
    generate_leaf(&spec).unwrap();
    assert!(!leaf_needs_reissue(&spec).unwrap());

    // 换成另一把合法私钥：证书本身有效，但与私钥不配对。
    let wrong_key = KeyPair::generate().unwrap();
    fs::write(&leaf_key, wrong_key.serialize_pem()).unwrap();
    assert!(
        leaf_needs_reissue(&spec).unwrap(),
        "叶子私钥与证书不匹配时应重签"
    );
    let outcome = ensure_leaf(&spec).unwrap();
    assert!(outcome.generated, "{}", outcome.reason);
    assert!(!leaf_needs_reissue(&spec).unwrap());

    // 私钥损坏（含非 UTF-8 字节）同样视为需要重签。
    fs::write(&leaf_key, [0xff, 0x00, 0x80]).unwrap();
    assert!(
        leaf_needs_reissue(&spec).unwrap(),
        "叶子私钥无法解析时应重签"
    );
    let outcome = ensure_leaf(&spec).unwrap();
    assert!(outcome.generated, "{}", outcome.reason);
    assert!(!leaf_needs_reissue(&spec).unwrap());
}

#[test]
fn generate_local_ca_rolls_back_key_when_cert_write_fails() {
    let dir = TempDir::new("ca-rollback");
    let ca_key = dir.path().join("ca.key");
    let ca_cert = dir.path().join("ca.crt");
    fs::write(&ca_key, "old-ca-key-sentinel").unwrap();
    fs::create_dir(&ca_cert).unwrap();

    let err = generate_local_ca(&ca_cert, &ca_key, 3650).unwrap_err();
    assert!(err.to_string().contains("ca.crt"), "{err}");
    assert_eq!(
        fs::read_to_string(&ca_key).unwrap(),
        "old-ca-key-sentinel",
        "第二个文件失败时必须恢复旧私钥"
    );
    assert!(ca_cert.is_dir());

    // 原本不存在的第一个文件在回滚时应被清理，不留下半套密钥。
    let fresh_key = dir.path().join("fresh.key");
    let fresh_cert = dir.path().join("fresh.crt");
    fs::create_dir(&fresh_cert).unwrap();
    let err = generate_local_ca(&fresh_cert, &fresh_key, 3650).unwrap_err();
    assert!(err.to_string().contains("fresh.crt"), "{err}");
    assert!(!fresh_key.exists(), "失败时不得留下新建私钥");
    assert!(fresh_cert.is_dir());
}

#[test]
fn generate_leaf_rolls_back_key_when_cert_write_fails() {
    let dir = TempDir::new("leaf-rollback");
    let (ca_cert, ca_key) = write_test_ca(dir.path());
    let leaf_key = dir.path().join("leaf.key");
    let leaf_cert = dir.path().join("leaf.crt");
    fs::write(&leaf_key, "old-leaf-key-sentinel").unwrap();
    fs::create_dir(&leaf_cert).unwrap();
    let san = vec!["chatgpt.com".to_string()];
    let spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 30,
        crl_url: None,
    };

    let err = generate_leaf(&spec).unwrap_err();
    assert!(err.to_string().contains("leaf.crt"), "{err}");
    assert_eq!(
        fs::read_to_string(&leaf_key).unwrap(),
        "old-leaf-key-sentinel",
        "第二个文件失败时必须恢复旧叶子私钥"
    );
    assert!(leaf_cert.is_dir());
}
