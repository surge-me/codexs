//! 共享测试夹具（自签 CA、假 CONNECT 代理、TLS 后端、内存 hyper 服务、原始 HTTP 客户端）
//! 与 `proxy_connect` 的连接/代理/TLS/超时测试。

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use codexs_core::config::{
    ClientConfig, CodexsConfig, DataConfig, LogConfig, PlansConfig, RoutesConfig, ServerConfig,
    TlsConfig, UnmodeledConfig,
};
use codexs_core::upstream_config::UpstreamConfig;
use http::HeaderMap;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

use crate::router::{self, ListenerKind};
use crate::state::{AppState, IncomingRequest, RuntimeData};

// ---- 临时目录与状态构造 ----

pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

#[rustfmt::skip]
pub(crate) fn test_config(dir: &Path, upstream: UpstreamConfig) -> CodexsConfig {
    CodexsConfig {
        server: ServerConfig {
            chatgpt_listen: "127.0.0.2:18443".to_string(),
            ab_listen: "127.0.0.1:18443".to_string(),
            admin_listen: "127.0.0.1:18787".to_string(),
            tls: TlsConfig {
                ca_cert: dir.join("ca.crt"), ca_key: dir.join("ca.key"),
                chatgpt_cert: dir.join("backend.crt"), chatgpt_key: dir.join("backend.key"),
                ab_cert: dir.join("server.crt"), ab_key: dir.join("server.key"),
                chatgpt_san: vec!["chatgpt.com".to_string()],
                ab_san: vec!["ab.chatgpt.com".to_string()],
                validity_days: 1,
            },
        },
        data: DataConfig {
            dir: dir.join("data"), account: dir.join("data/account.json"),
            user_settings: dir.join("data/user_settings.json"),
            services: dir.join("data/services.json"),
            statsig_snapshot: dir.join("data/statsig.json"),
        },
        routes: RoutesConfig { manifest: dir.join("routes.toml"), responses_dir: dir.join("responses") },
        plans: PlansConfig { catalog: dir.join("plans.toml") },
        unmodeled: UnmodeledConfig { mode: codexs_core::config::UnmodeledMode::Error, status: 404 },
        log: LogConfig { file: dir.join("logs/server.jsonl"), level: "info".to_string() },
        client: ClientConfig {
            codex_home: dir.join("codex-home"),
            hosts_file: dir.join("hosts"),
            codex_exe: dir.join("codex"),
            official_codex_home: Default::default(),
        },
        upstream,
    }
}

pub(crate) fn write_data(dir: &Path) {
    write(
        &dir.join("data/account.json"),
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#,
    );
    write(
        &dir.join("data/user_settings.json"),
        r#"{"voice_enabled":true}"#,
    );
    write(&dir.join("data/services.json"), "{}");
    write(&dir.join("data/statsig.json"), r#"{"feature_gates":{}}"#);
    write(
        &dir.join("plans.toml"),
        r#"
[[plans]]
id = "pro"
display_name = "Pro 200"
family = "pro"

[plans.primary]
limit_window_seconds = 604800
reset_after_seconds = 604800
"#,
    );
}

pub(crate) fn build_state_with(
    tag: &str,
    routes_toml: &str,
    upstream: UpstreamConfig,
    mode_marker: Option<&str>,
    extra: &[(&str, &str)],
) -> (TempDir, Arc<AppState>) {
    let dir = TempDir::new(tag);
    write_data(dir.path());
    write(&dir.path().join("routes.toml"), routes_toml);
    write(
        &dir.path().join("responses/hello.json"),
        r#"{"hello":true}"#,
    );
    for (rel, content) in extra {
        write(&dir.path().join(rel), content);
    }
    if let Some(marker) = mode_marker {
        write(&dir.path().join("data/mode.json"), marker);
    }
    let cfg = test_config(dir.path(), upstream);
    let runtime = RuntimeData::load(&cfg).unwrap();
    let state = AppState::new(cfg, runtime).unwrap();
    (dir, state)
}

pub(crate) fn official_marker() -> &'static str {
    r#"{"schema":"codexs.mode.v1","mode":"official","epoch":1,"updated_at":"2026-12-29T00:00:00.000Z","updated_by":"ui","reason":"test"}"#
}

pub(crate) fn write_auth_json(state: &AppState, content: &str) {
    let path = state.config.official_codex_home().join("auth.json");
    write(&path, content);
}

pub(crate) fn req(
    method: &str,
    host: &str,
    path: &str,
    query: &str,
    body: &str,
) -> IncomingRequest {
    IncomingRequest {
        method: method.to_string(),
        host: host.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers: HeaderMap::new(),
        body: Bytes::from(body.to_string()),
    }
}

pub(crate) fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        let key: http::HeaderName = name.parse().unwrap();
        map.insert(key, value.parse().unwrap());
    }
    map
}

// ---- 自签 CA + TLS 后端 ----

pub(crate) struct TestCa {
    pub ca_pem_path: PathBuf,
    pub cert_chain: Vec<CertificateDer<'static>>,
    pub key_der: PrivateKeyDer<'static>,
}

impl TestCa {
    pub(crate) fn generate(dir: &Path) -> Self {
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![
            rcgen::KeyUsagePurpose::KeyCertSign,
            rcgen::KeyUsagePurpose::CrlSign,
            rcgen::KeyUsagePurpose::DigitalSignature,
        ];
        let ca_cert = ca_params.self_signed(&ca_key).unwrap();
        let ca_pem_path = dir.join("test-ca.pem");
        write(&ca_pem_path, &ca_cert.pem());
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf_params = rcgen::CertificateParams::new(vec![
            "chatgpt.com".to_string(),
            "auth.openai.com".to_string(),
            "ab.chatgpt.com".to_string(),
            "localhost".to_string(),
        ])
        .unwrap();
        let issuer = rcgen::Issuer::from_params(&ca_params, &ca_key);
        let leaf_cert = leaf_params.signed_by(&leaf_key, &issuer).unwrap();
        let key_der: PrivateKeyDer<'static> =
            PrivatePkcs8KeyDer::from(leaf_key.serialize_der()).into();
        Self {
            ca_pem_path,
            cert_chain: vec![leaf_cert.der().clone(), ca_cert.der().clone()],
            key_der,
        }
    }
}

pub(crate) type TlsConn = tokio_rustls::server::TlsStream<TcpStream>;
pub(crate) type BoxFut = Pin<Box<dyn Future<Output = ()> + Send>>;
pub(crate) type Responder = Arc<dyn Fn(RecordedRequest, TlsConn) -> BoxFut + Send + Sync>;

#[derive(Debug, Clone)]
pub(crate) struct RecordedRequest {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RecordedRequest {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub(crate) fn responder<F, Fut>(f: F) -> Responder
where
    F: Fn(RecordedRequest, TlsConn) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    Arc::new(move |request, stream| Box::pin(f(request, stream)))
}

#[derive(Debug)]
struct RecordingResolver {
    certified: Arc<CertifiedKey>,
    sni: Arc<Mutex<Vec<Option<String>>>>,
    alpn: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
}

impl ResolvesServerCert for RecordingResolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.sni
            .lock()
            .unwrap()
            .push(hello.server_name().map(str::to_string));
        let protos = hello
            .alpn()
            .map(|iter| iter.map(|p| p.to_vec()).collect())
            .unwrap_or_default();
        self.alpn.lock().unwrap().push(protos);
        Some(self.certified.clone())
    }
}

pub(crate) struct TlsBackend {
    pub addr: SocketAddr,
    pub requests: Arc<Mutex<Vec<RecordedRequest>>>,
    pub sni: Arc<Mutex<Vec<Option<String>>>>,
    pub alpn: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
    task: JoinHandle<()>,
}

impl Drop for TlsBackend {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_recorded_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<RecordedRequest> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 256 * 1024 {
            return None;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if name == "content-length" {
                content_length = value.parse().unwrap_or(0);
            }
            headers.push((name, value));
        }
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Some(RecordedRequest {
        method,
        target,
        headers,
        body,
    })
}

pub(crate) async fn start_backend(ca: &TestCa, responder: Responder) -> TlsBackend {
    let signing_key = rustls::crypto::aws_lc_rs::sign::any_supported_type(&ca.key_der).unwrap();
    let certified = Arc::new(CertifiedKey::new(ca.cert_chain.clone(), signing_key));
    let sni = Arc::new(Mutex::new(Vec::new()));
    let alpn = Arc::new(Mutex::new(Vec::new()));
    let resolver = Arc::new(RecordingResolver {
        certified,
        sni: sni.clone(),
        alpn: alpn.clone(),
    });
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(resolver);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let reqs = requests.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                break;
            };
            let acceptor = acceptor.clone();
            let responder = responder.clone();
            let reqs = reqs.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let Some(request) = read_recorded_request(&mut tls).await else {
                    return;
                };
                reqs.lock().unwrap().push(request.clone());
                responder(request, tls).await;
            });
        }
    });
    TlsBackend {
        addr,
        requests,
        sni,
        alpn,
        task,
    }
}

pub(crate) fn respond_raw(
    status: u16,
    reason: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} {reason}\r\n").into_bytes();
    for (name, value) in headers {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

// ---- 假 CONNECT 代理 ----

#[derive(Debug, Clone)]
pub(crate) struct ProxyRecord {
    pub line: String,
    pub headers: Vec<(String, String)>,
}

impl ProxyRecord {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone)]
pub(crate) enum ProxyBehavior {
    Forward {
        targets: HashMap<String, SocketAddr>,
        fallback: Option<SocketAddr>,
        delay_ms: u64,
    },
    Reject {
        status: u16,
    },
    Hang,
}

pub(crate) struct FakeProxy {
    pub addr: SocketAddr,
    pub records: Arc<Mutex<Vec<ProxyRecord>>>,
    pub connections: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for FakeProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeProxy {
    pub(crate) fn url(&self) -> String {
        format!("http://{}:{}", self.addr.ip(), self.addr.port())
    }
}

async fn handle_proxy(
    mut tcp: TcpStream,
    behavior: Arc<ProxyBehavior>,
    records: Arc<Mutex<Vec<ProxyRecord>>>,
) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return;
        }
        match tcp.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let line = lines.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    let target_host = line
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_string();
    records.lock().unwrap().push(ProxyRecord { line, headers });
    match behavior.as_ref() {
        ProxyBehavior::Reject { status } => {
            let _ = tcp
                .write_all(format!("HTTP/1.1 {status} Rejected\r\n\r\n").as_bytes())
                .await;
        }
        ProxyBehavior::Hang => {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
        ProxyBehavior::Forward {
            targets,
            fallback,
            delay_ms,
        } => {
            if *delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(*delay_ms)).await;
            }
            let Some(backend) = targets.get(&target_host).copied().or(*fallback) else {
                let _ = tcp.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                return;
            };
            let Ok(mut upstream) = TcpStream::connect(backend).await else {
                let _ = tcp.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
                return;
            };
            if tcp
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .is_err()
            {
                return;
            }
            let _ = tokio::io::copy_bidirectional(&mut tcp, &mut upstream).await;
        }
    }
}

pub(crate) async fn start_proxy(behavior: ProxyBehavior) -> FakeProxy {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let records = Arc::new(Mutex::new(Vec::new()));
    let connections = Arc::new(AtomicUsize::new(0));
    let behavior = Arc::new(behavior);
    let recs = records.clone();
    let conns = connections.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                break;
            };
            conns.fetch_add(1, Ordering::SeqCst);
            let behavior = behavior.clone();
            let recs = recs.clone();
            tokio::spawn(handle_proxy(tcp, behavior, recs));
        }
    });
    FakeProxy {
        addr,
        records,
        connections,
        task,
    }
}

pub(crate) async fn start_proxy_to(backend: SocketAddr) -> FakeProxy {
    start_proxy(ProxyBehavior::Forward {
        targets: HashMap::new(),
        fallback: Some(backend),
        delay_ms: 0,
    })
    .await
}

// ---- 内存 hyper 服务与原始 HTTP 客户端 ----

pub(crate) struct TestServer {
    pub addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) async fn start_https_server(state: Arc<AppState>, kind: ListenerKind) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                break;
            };
            let state = state.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(tcp);
                let service = service_fn(move |request| {
                    let state = state.clone();
                    async move {
                        Ok::<_, std::convert::Infallible>(
                            router::serve_https(state, request, kind).await,
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .with_upgrades()
                    .await;
            });
        }
    });
    TestServer { addr, task }
}

pub(crate) async fn connect(addr: SocketAddr) -> TcpStream {
    TcpStream::connect(addr).await.unwrap()
}

pub(crate) async fn read_head(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
) -> (u16, Vec<(String, String)>) {
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = stream.read(&mut chunk).await.unwrap();
        assert!(n > 0, "连接在响应头完整前关闭");
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    buf.drain(..head_end + 4);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|text| text.parse::<u16>().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    (status, headers)
}

pub(crate) async fn read_to_eof(stream: &mut TcpStream, mut buf: Vec<u8>) -> Vec<u8> {
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    buf
}

pub(crate) fn decode_chunked(raw: &[u8]) -> Vec<u8> {
    let mut data = raw;
    let mut out = Vec::new();
    while let Some(pos) = data.windows(2).position(|w| w == b"\r\n") {
        let line = String::from_utf8_lossy(&data[..pos]);
        let size =
            usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        data = &data[pos + 2..];
        if size == 0 {
            break;
        }
        out.extend_from_slice(&data[..size.min(data.len())]);
        if data.len() >= size + 2 {
            data = &data[size + 2..];
        } else {
            break;
        }
    }
    out
}

pub(crate) fn header_get<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

pub(crate) fn parse_http_response(raw: &[u8]) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("响应缺少头结束标记");
    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|text| text.parse::<u16>().ok())
        .unwrap_or(0);
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    let body_raw = &raw[pos + 4..];
    let body = if header_get(&headers, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(body_raw)
    } else if let Some(length) =
        header_get(&headers, "content-length").and_then(|value| value.parse::<usize>().ok())
    {
        body_raw[..body_raw.len().min(length)].to_vec()
    } else {
        body_raw.to_vec()
    };
    (status, headers, body)
}

pub(crate) async fn http_roundtrip(
    addr: SocketAddr,
    raw_request: &[u8],
) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut stream = connect(addr).await;
    stream.write_all(raw_request).await.unwrap();
    let buf = read_to_eof(&mut stream, Vec::new()).await;
    parse_http_response(&buf)
}
