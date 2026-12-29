//! 上游 TLS 证书校验回归测试：默认拒绝自签上游，显式注入或配置 CA 后信任。

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use crate::upstream;

/// 本地自签 TLS 上游：SAN=localhost，握手成功后回显固定 `pong`。
struct SelfSignedServer {
    addr: SocketAddr,
    cert_pem: String,
    task: JoinHandle<()>,
}

impl SelfSignedServer {
    async fn start() -> Self {
        let key = rcgen::KeyPair::generate().expect("应能生成测试私钥");
        let params =
            rcgen::CertificateParams::new(vec!["localhost".to_string()]).expect("SAN 应合法");
        let cert = params.self_signed(&key).expect("应能自签测试证书");
        let cert_der = cert.der().clone();
        let cert_pem = cert.pem();
        let key_der: PrivateKeyDer<'static> = PrivatePkcs8KeyDer::from(key.serialize_der()).into();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], key_der)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(mut stream) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut buf = [0u8; 16];
                    if let Ok(n) = stream.read(&mut buf).await {
                        if n > 0 {
                            let _ = stream.write_all(b"pong").await;
                        }
                    }
                });
            }
        });
        Self {
            addr,
            cert_pem,
            task,
        }
    }

    fn https_url(&self) -> String {
        format!("https://localhost:{}/", self.addr.port())
    }
}

impl Drop for SelfSignedServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
async fn tls_connector_rejects_untrusted_self_signed_upstream() {
    let server = SelfSignedServer::start().await;
    let connector = upstream::tls_connector_with_extra_roots(None).unwrap();
    let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let server_name = ServerName::try_from("localhost").unwrap();
    let outcome = connector.connect(server_name, tcp).await;
    assert!(outcome.is_err(), "默认根证书不得信任自签上游");
}

#[tokio::test]
async fn tls_connector_trusts_extra_root_bundle() {
    let server = SelfSignedServer::start().await;
    let connector =
        upstream::tls_connector_with_extra_roots(Some(server.cert_pem.as_bytes())).unwrap();
    let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let server_name = ServerName::try_from("localhost").unwrap();
    let mut stream = connector
        .connect(server_name, tcp)
        .await
        .expect("追加信任根后应通过证书校验");
    stream.write_all(b"ping").await.unwrap();
    let mut buf = [0u8; 4];
    stream.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"pong");
}

#[tokio::test]
async fn upstream_http_and_ws_reject_untrusted_tls() {
    let server = SelfSignedServer::start().await;
    let err = upstream::http_request(&server.https_url(), "GET", &[], b"", Duration::from_secs(5))
        .await
        .err()
        .expect("自签上游应握手失败");
    assert!(!err.is_empty());

    let parsed = upstream::parse_url(&server.https_url()).unwrap();
    let err = crate::ws_client::connect_upstream(&parsed)
        .await
        .err()
        .expect("ws_client 自签上游应握手失败");
    assert!(!err.is_empty());
}

#[test]
fn extra_ca_bundle_from_env_handles_empty_and_missing_values() {
    assert_eq!(upstream::extra_ca_bundle_from_env(None).unwrap(), None);
    assert_eq!(
        upstream::extra_ca_bundle_from_env(Some("   ".to_string())).unwrap(),
        None
    );
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "codexs-upstream-ca-{}-{nanos}.pem",
        std::process::id()
    ));
    let pem = b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";
    std::fs::write(&path, pem).unwrap();
    let loaded = upstream::extra_ca_bundle_from_env(Some(path.display().to_string())).unwrap();
    assert_eq!(loaded.as_deref(), Some(pem.as_slice()));
    let _ = std::fs::remove_file(&path);

    let missing = upstream::extra_ca_bundle_from_env(Some(path.display().to_string()))
        .expect_err("文件不存在应显式报错");
    assert!(missing.contains("读取上游 CA 证书"), "err={missing}");
}

#[test]
fn tls_connector_rejects_bundle_without_pem_certs() {
    assert!(upstream::tls_connector_with_extra_roots(Some(b"not a pem")).is_err());
}
