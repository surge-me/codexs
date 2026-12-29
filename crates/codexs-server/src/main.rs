//! codexs-server 入口：`--check` 摘要与三监听（chatgpt HTTPS / ab HTTPS / admin HTTP）。

mod crl_admin;
mod dictation_translate;
mod enhance_admin;
mod enhance_hook;
mod handlers;
mod handlers_extra;
mod handlers_extra2;
mod handlers_extra3;
mod handlers_extra4;
mod handlers_extra5;
mod handlers_extra6;
mod handlers_extra7;
mod handlers_gap;
mod handlers_personalization;
mod handlers_plugins;
mod handlers_profiles;
mod official_mode;
mod openai_url;
mod passthrough;
mod prediction_adapter;
mod proxy_connect;
mod refresh;
mod router;
mod service_openai;
mod service_proxy;
mod skydive;
mod state;
mod state_store;
mod token_refresh;
mod voice_adapter;
mod ws_client;
mod ws_passthrough;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use codexs_core::certs;
use codexs_core::config::{CodexsConfig, UnmodeledMode};
use codexs_core::error::{CodexsError, Result};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

use crate::router::ListenerKind;
use crate::state::{AppState, EVENT_SERVER_START, EVENT_SERVER_STOP, RequestLog, RuntimeData};

const USAGE: &str = "用法：codexs-server [--config PATH] [--check]\n\
  --config PATH  指定配置文件（缺省按 CodexsConfig::discover 查找）\n\
  --check        只加载配置/数据/路由清单并打印摘要后退出";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    config: Option<PathBuf>,
    check: bool,
    help: bool,
}

fn parse_args<I>(args: I) -> std::result::Result<Args, String>
where
    I: IntoIterator<Item = String>,
{
    let mut config = None;
    let mut check = false;
    let mut help = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if let Some(value) = arg.strip_prefix("--config=") {
            if value.is_empty() {
                return Err("--config= 缺少路径".to_string());
            }
            config = Some(PathBuf::from(value));
            continue;
        }
        match arg.as_str() {
            "--config" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "--config 需要一个路径参数".to_string())?;
                config = Some(PathBuf::from(value));
            }
            "--check" => check = true,
            "-h" | "--help" => help = true,
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(Args {
        config,
        check,
        help,
    })
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("用法错误：{e}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.check {
        return match run_check(args.config.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("错误：{e}");
                ExitCode::from(1)
            }
        };
    }
    match run_server(args.config.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("错误：{e}");
            ExitCode::from(1)
        }
    }
}

fn run_check(explicit: Option<&Path>) -> Result<()> {
    let (config_path, cfg) = CodexsConfig::discover(explicit)?;
    let runtime = RuntimeData::load(&cfg)?;
    let static_count = runtime
        .routes
        .iter()
        .filter(|route| route.handler == "static")
        .count();
    let dynamic_count = runtime.routes.len() - static_count;
    let mode = match cfg.unmodeled.mode {
        UnmodeledMode::Error => "error",
        UnmodeledMode::Empty => "empty",
    };
    println!("config: {}", config_path.display());
    println!("chatgpt_listen: {}", cfg.server.chatgpt_listen);
    println!("ab_listen: {}", cfg.server.ab_listen);
    println!("admin_listen: {}", cfg.server.admin_listen);
    println!(
        "account: {} <{}> (account_id={})",
        runtime.account.plan_type, runtime.account.email, runtime.account.account_id
    );
    println!(
        "routes: {}（static {}，dynamic {}）",
        runtime.routes.len(),
        static_count,
        dynamic_count
    );
    println!(
        "plans: {}（{}）",
        runtime.plans.plans.len(),
        runtime.plans.ids().join(", ")
    );
    println!("statsig: {} bytes", runtime.statsig_raw.len());
    println!(
        "services: {}",
        if runtime.service_block("magpie").is_some() {
            "magpie configured"
        } else {
            "magpie missing"
        }
    );
    println!("log: {}", cfg.log.file.display());
    println!("unmodeled: {mode} status={}", cfg.unmodeled.status);
    Ok(())
}

fn ensure_certificates(cfg: &CodexsConfig) -> Result<()> {
    let tls = &cfg.server.tls;
    let crl_url = certs::crl_url(&cfg.server.admin_listen);
    ensure_certificate(
        "chatgpt",
        &certs::LeafSpec {
            ca_cert: &tls.ca_cert,
            ca_key: &tls.ca_key,
            leaf_cert: &tls.chatgpt_cert,
            leaf_key: &tls.chatgpt_key,
            common_name: "chatgpt.com",
            san: &tls.chatgpt_san,
            validity_days: tls.validity_days,
            crl_url: Some(&crl_url),
        },
    )?;
    ensure_certificate(
        "ab",
        &certs::LeafSpec {
            ca_cert: &tls.ca_cert,
            ca_key: &tls.ca_key,
            leaf_cert: &tls.ab_cert,
            leaf_key: &tls.ab_key,
            common_name: "ab.chatgpt.com",
            san: &tls.ab_san,
            validity_days: tls.validity_days,
            crl_url: Some(&crl_url),
        },
    )?;
    Ok(())
}

fn ensure_certificate(label: &str, spec: &certs::LeafSpec<'_>) -> Result<()> {
    if certs::leaf_needs_reissue(spec)? {
        for path in [spec.leaf_cert, spec.leaf_key] {
            if let Some(bak) = codexs_core::backup::backup_file(path)? {
                println!("[cert] {label} 旧文件已备份：{}", bak.display());
            }
        }
    }
    let outcome = certs::ensure_leaf(spec)?;
    if outcome.generated {
        println!("[cert] {label} 叶子证书已生成：{}", outcome.reason);
    }
    Ok(())
}

fn run_server(explicit: Option<&Path>) -> Result<()> {
    let (_config_path, cfg) = CodexsConfig::discover(explicit)?;
    let runtime = RuntimeData::load(&cfg)?;
    ensure_certificates(&cfg)?;
    let state = AppState::new(cfg, runtime)?;
    let shutdown_rx = state.shutdown.subscribe();
    let tokio_runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| CodexsError::Message(format!("创建 tokio runtime 失败：{e}")))?;
    tokio_runtime.block_on(serve_all(state, shutdown_rx))
}

fn load_tls_server_config(cert_path: &Path, key_path: &Path) -> Result<rustls::ServerConfig> {
    let cert_bytes = std::fs::read(cert_path).map_err(|source| CodexsError::Io {
        path: cert_path.to_path_buf(),
        source,
    })?;
    let mut cert_reader = std::io::Cursor::new(cert_bytes);
    let certs = rustls_pemfile::certs(&mut cert_reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| CodexsError::Message(format!("读取证书 {} 失败：{e}", cert_path.display())))?;
    if certs.is_empty() {
        return Err(CodexsError::Message(format!(
            "{} 中没有 PEM 证书",
            cert_path.display()
        )));
    }
    let key_bytes = std::fs::read(key_path).map_err(|source| CodexsError::Io {
        path: key_path.to_path_buf(),
        source,
    })?;
    let mut key_reader = std::io::Cursor::new(key_bytes);
    let key = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|e| CodexsError::Message(format!("读取私钥 {} 失败：{e}", key_path.display())))?
        .ok_or_else(|| CodexsError::Message(format!("{} 中没有 PEM 私钥", key_path.display())))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CodexsError::Message(format!("TLS 版本配置失败：{e}")))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| {
            CodexsError::Message(format!(
                "构造 TLS 配置失败（{} / {}）：{e}",
                cert_path.display(),
                key_path.display()
            ))
        })?;
    Ok(config)
}

async fn serve_all(state: Arc<AppState>, mut shutdown_rx: watch::Receiver<bool>) -> Result<()> {
    let cfg = state.config.clone();
    let chatgpt_tls =
        load_tls_server_config(&cfg.server.tls.chatgpt_cert, &cfg.server.tls.chatgpt_key)?;
    let ab_tls = load_tls_server_config(&cfg.server.tls.ab_cert, &cfg.server.tls.ab_key)?;
    let chatgpt_listener = TcpListener::bind(cfg.chatgpt_addr()?).await.map_err(|e| {
        CodexsError::Message(format!(
            "绑定 chatgpt 监听 {} 失败：{e}",
            cfg.server.chatgpt_listen
        ))
    })?;
    let ab_listener = TcpListener::bind(cfg.ab_addr()?).await.map_err(|e| {
        CodexsError::Message(format!("绑定 ab 监听 {} 失败：{e}", cfg.server.ab_listen))
    })?;
    let admin_listener = TcpListener::bind(cfg.admin_addr()?).await.map_err(|e| {
        CodexsError::Message(format!(
            "绑定 admin 监听 {} 失败：{e}",
            cfg.server.admin_listen
        ))
    })?;

    let listeners_desc = format!(
        "chatgpt=https://{} ab=https://{} admin=http://{}",
        cfg.server.chatgpt_listen, cfg.server.ab_listen, cfg.server.admin_listen
    );
    state.log_event(RequestLog::event(EVENT_SERVER_START, Some(listeners_desc)));

    let chatgpt_acceptor = TlsAcceptor::from(Arc::new(chatgpt_tls));
    let ab_acceptor = TlsAcceptor::from(Arc::new(ab_tls));
    let chatgpt_task = tokio::spawn(accept_tls_loop(
        chatgpt_listener,
        chatgpt_acceptor,
        state.clone(),
        ListenerKind::Chatgpt,
        shutdown_rx.clone(),
    ));
    let ab_task = tokio::spawn(accept_tls_loop(
        ab_listener,
        ab_acceptor,
        state.clone(),
        ListenerKind::Ab,
        shutdown_rx.clone(),
    ));

    let admin_app = state::admin::admin_router(state.clone());
    let mut admin_shutdown_rx = shutdown_rx.clone();
    let admin_task = tokio::spawn(async move {
        let result = axum::serve(admin_listener, admin_app)
            .with_graceful_shutdown(async move {
                let _ = admin_shutdown_rx.changed().await;
            })
            .await;
        if let Err(e) = result {
            eprintln!("[server] admin 监听退出：{e}");
        }
    });

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("[server] 收到 Ctrl-C，准备退出");
        }
        _ = wait_shutdown(&mut shutdown_rx) => {}
    }
    state.request_shutdown();
    let _ = tokio::time::timeout(Duration::from_secs(2), admin_task).await;
    chatgpt_task.abort();
    ab_task.abort();
    state.log_event(RequestLog::event(
        EVENT_SERVER_STOP,
        Some("shutdown".to_string()),
    ));
    Ok(())
}

async fn wait_shutdown(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn accept_tls_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    state: Arc<AppState>,
    kind: ListenerKind,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = wait_shutdown(&mut shutdown_rx) => break,
            accepted = listener.accept() => {
                let (tcp, _peer) = match accepted {
                    Ok(pair) => pair,
                    Err(e) => {
                        eprintln!("[server] accept 失败：{e}");
                        continue;
                    }
                };
                let acceptor = acceptor.clone();
                let state = state.clone();
                tokio::spawn(async move {
                    let tls = match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp)).await {
                        Ok(Ok(stream)) => stream,
                        Ok(Err(e)) => {
                            eprintln!("[server] TLS 握手失败：{e}");
                            return;
                        }
                        Err(_) => {
                            eprintln!("[server] TLS 握手超时");
                            return;
                        }
                    };
                    let io = TokioIo::new(tls);
                    let service = service_fn(move |req| {
                        let state = state.clone();
                        async move {
                            Ok::<_, std::convert::Infallible>(
                                router::serve_https(state, req, kind).await,
                            )
                        }
                    });
                    if let Err(e) = http1::Builder::new()
                        .serve_connection(io, service)
                        .with_upgrades()
                        .await
                    {
                        // 客户端关闭连接时 TLS shutdown / EOF 属正常收尾，不刷屏。
                        if !(e.is_shutdown() || e.is_closed() || e.is_canceled() || e.is_incomplete_message()) {
                            eprintln!("[server] 连接处理失败：{e}");
                        }
                    }
                });
            }
        }
    }
}

/// 最小 HTTP/1.1 上游客户端（http 与 https），供 Magpie 代理与转写使用。
pub mod upstream {
    use std::sync::Arc;
    use std::time::Duration;

    use rustls::pki_types::ServerName;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsConnector;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ParsedUrl {
        pub scheme: String,
        pub host: String,
        pub port: u16,
        pub path_and_query: String,
    }

    fn default_port(scheme: &str) -> u16 {
        if scheme == "https" { 443 } else { 80 }
    }

    pub fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
        let (scheme_raw, rest) = raw
            .split_once("://")
            .ok_or_else(|| format!("URL 缺少 scheme：{raw}"))?;
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(format!("不支持的 scheme：{scheme}"));
        }
        let (authority, path_part) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
            let end = stripped
                .find(']')
                .ok_or_else(|| format!("IPv6 地址非法：{authority}"))?;
            let host = &stripped[..end];
            let after = &stripped[end + 1..];
            let port = if let Some(port_text) = after.strip_prefix(':') {
                port_text
                    .parse::<u16>()
                    .map_err(|_| format!("端口非法：{port_text}"))?
            } else if after.is_empty() {
                default_port(&scheme)
            } else {
                return Err(format!("authority 非法：{authority}"));
            };
            (host.to_string(), port)
        } else if let Some((host, port_text)) = authority.rsplit_once(':') {
            let port = if port_text.is_empty() {
                default_port(&scheme)
            } else {
                port_text
                    .parse::<u16>()
                    .map_err(|_| format!("端口非法：{port_text}"))?
            };
            (host.to_string(), port)
        } else {
            (authority.to_string(), default_port(&scheme))
        };
        if host.is_empty() {
            return Err(format!("URL 缺少 host：{raw}"));
        }
        Ok(ParsedUrl {
            scheme,
            host,
            port,
            path_and_query: path_part.to_string(),
        })
    }

    pub struct UpstreamResponse {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    /// 读完整 HTTP 响应：有 Content-Length 或 chunked 时读完即返回，不依赖对端关闭连接；
    /// 两者都没有才读到底（EOF）。
    async fn read_response<S: tokio::io::AsyncRead + Unpin>(
        stream: &mut S,
    ) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("读取响应失败：{e}"))?;
            if n == 0 {
                return Ok(buf);
            }
            buf.extend_from_slice(&chunk[..n]);
            if response_complete(&buf) {
                return Ok(buf);
            }
        }
    }

    /// 响应是否已完整：头部未齐 → false；Content-Length 齐 → true；chunked 以 `0\r\n\r\n` 结尾 → true；
    /// 两者都没有 → false（等 EOF）。
    pub fn response_complete(buf: &[u8]) -> bool {
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return false;
        };
        let head = String::from_utf8_lossy(&buf[..pos]);
        let mut content_length: Option<usize> = None;
        let mut chunked = false;
        for line in head.lines().skip(1) {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "content-length" {
                content_length = value.parse::<usize>().ok();
            } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
        let body = &buf[pos + 4..];
        if chunked {
            body.ends_with(b"0\r\n\r\n")
        } else if let Some(cl) = content_length {
            body.len() >= cl
        } else {
            false
        }
    }

    pub async fn http_request(
        url: &str,
        method: &str,
        headers: &[(String, String)],
        body: &[u8],
        timeout: Duration,
    ) -> Result<UpstreamResponse, String> {
        let parsed = parse_url(url)?;
        let host_header = if parsed.port == default_port(&parsed.scheme) {
            parsed.host.clone()
        } else {
            format!("{}:{}", parsed.host, parsed.port)
        };
        let mut request = format!(
            "{method} {} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n",
            parsed.path_and_query
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let mut raw_request = request.into_bytes();
        raw_request.extend_from_slice(body);

        let work = async {
            let tcp = tokio::net::TcpStream::connect((parsed.host.as_str(), parsed.port))
                .await
                .map_err(|e| format!("连接 {}:{} 失败：{e}", parsed.host, parsed.port))?;
            let raw_response = if parsed.scheme == "https" {
                let connector = tls_connector()?;
                let server_name = ServerName::try_from(parsed.host.clone())
                    .map_err(|e| format!("TLS server name 非法：{e}"))?;
                let mut stream = connector
                    .connect(server_name, tcp)
                    .await
                    .map_err(|e| format!("TLS 握手失败：{e}"))?;
                stream
                    .write_all(&raw_request)
                    .await
                    .map_err(|e| format!("写入请求失败：{e}"))?;
                stream
                    .flush()
                    .await
                    .map_err(|e| format!("flush 失败：{e}"))?;
                read_response(&mut stream).await?
            } else {
                let mut stream = tcp;
                stream
                    .write_all(&raw_request)
                    .await
                    .map_err(|e| format!("写入请求失败：{e}"))?;
                stream
                    .flush()
                    .await
                    .map_err(|e| format!("flush 失败：{e}"))?;
                read_response(&mut stream).await?
            };
            parse_http_response(&raw_response)
        };
        tokio::time::timeout(timeout, work)
            .await
            .map_err(|_| "上游请求超时".to_string())?
    }

    fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    pub fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let line_end = find_subsequence(data, b"\r\n")
                .ok_or_else(|| "chunked 响应缺少长度行".to_string())?;
            let size_line = std::str::from_utf8(&data[..line_end])
                .map_err(|e| format!("chunk 长度行不是 UTF-8：{e}"))?;
            let size_text = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16)
                .map_err(|e| format!("chunk 长度非法：{size_text:?}（{e}）"))?;
            data = &data[line_end + 2..];
            if size == 0 {
                break;
            }
            if data.len() < size + 2 {
                return Err("chunk 数据不足".to_string());
            }
            out.extend_from_slice(&data[..size]);
            if &data[size..size + 2] != b"\r\n" {
                return Err("chunk 结尾缺少 CRLF".to_string());
            }
            data = &data[size + 2..];
        }
        Ok(out)
    }

    pub fn parse_http_response(raw: &[u8]) -> Result<UpstreamResponse, String> {
        let head_end = find_subsequence(raw, b"\r\n\r\n")
            .ok_or_else(|| "上游响应缺少头部结束标记".to_string())?;
        let head = std::str::from_utf8(&raw[..head_end])
            .map_err(|e| format!("上游响应头不是 UTF-8：{e}"))?;
        let mut lines = head.split("\r\n");
        let status_line = lines
            .next()
            .ok_or_else(|| "上游响应缺少状态行".to_string())?;
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| format!("上游状态行非法：{status_line}"))?;
        let mut headers = Vec::new();
        let mut chunked = false;
        let mut content_length: Option<usize> = None;
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
            if name == "content-length" {
                content_length = value.parse::<usize>().ok();
            }
            headers.push((name, value));
        }
        let body_raw = &raw[head_end + 4..];
        let body = if chunked {
            decode_chunked(body_raw)?
        } else if let Some(length) = content_length {
            body_raw[..body_raw.len().min(length)].to_vec()
        } else {
            body_raw.to_vec()
        };
        Ok(UpstreamResponse {
            status,
            headers,
            body,
        })
    }

    /// 上游 TLS 连接器：信任 `webpki-roots` 内置公共根证书；若环境变量
    /// `CODEXS_UPSTREAM_CA_BUNDLE` 指向 PEM 文件，则把其中证书追加为信任根
    /// （供自签或企业上游使用）。
    pub fn tls_connector() -> Result<TlsConnector, String> {
        let extra = extra_ca_bundle_from_env(std::env::var("CODEXS_UPSTREAM_CA_BUNDLE").ok())?;
        tls_connector_with_extra_roots(extra.as_deref())
    }

    /// 解析 `CODEXS_UPSTREAM_CA_BUNDLE` 的值：空值视为未设置；读取失败显式报错。
    pub(crate) fn extra_ca_bundle_from_env(
        value: Option<String>,
    ) -> Result<Option<Vec<u8>>, String> {
        let Some(path) = value
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
        else {
            return Ok(None);
        };
        std::fs::read(&path)
            .map(Some)
            .map_err(|e| format!("读取上游 CA 证书 {path} 失败：{e}"))
    }

    /// 可注入根证书的构造（测试用）：`extra_pem` 追加到公共根证书之后。
    pub(crate) fn tls_connector_with_extra_roots(
        extra_pem: Option<&[u8]>,
    ) -> Result<TlsConnector, String> {
        let mut roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        if let Some(pem) = extra_pem {
            let mut reader = std::io::Cursor::new(pem);
            let certs = rustls_pemfile::certs(&mut reader)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析上游 CA 证书失败：{e}"))?;
            if certs.is_empty() {
                return Err("上游 CA 证书文件中没有 PEM 证书".to_string());
            }
            let (added, ignored) = roots.add_parsable_certificates(certs);
            if added == 0 {
                return Err(format!(
                    "上游 CA 证书文件中没有可用证书（忽略 {ignored} 张）"
                ));
            }
        }
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS 版本配置失败：{e}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(TlsConnector::from(Arc::new(config)))
    }
}

#[cfg(test)]
mod handlers_extra2_tests;

#[cfg(test)]
mod handlers_personalization_tests;

#[cfg(test)]
mod handlers_plugins_tests;

#[cfg(test)]
mod handlers_extra3_tests;

#[cfg(test)]
mod handlers_extra4_tests;

#[cfg(test)]
mod handlers_extra5_tests;

#[cfg(test)]
mod upstream_tls_tests;

#[cfg(test)]
mod handlers_extra6_tests;

#[cfg(test)]
mod handlers_extra7_tests;

#[cfg(test)]
mod refresh_tests;

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;

#[cfg(test)]
mod proxy_connect_tests;

#[cfg(test)]
mod upstream_tests;

#[cfg(test)]
mod state_store_tests;

#[cfg(test)]
mod state_backup_tests;

#[cfg(test)]
mod enhance_tests;

#[cfg(test)]
mod crl_admin_tests;
