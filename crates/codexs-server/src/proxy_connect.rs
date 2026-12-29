//! 官方上游连接（规格 §5.1/§5.2/§5.4）：HTTP CONNECT 代理 + 隧道内 TLS + 最小 HTTP/1.1 响应头解析。
//!
//! - `proxy_url` 仅支持 `http://[user:pass@]host:port`；空 → 503 `codexs.upstream_not_configured`；
//!   socks5 等 → 503 `codexs.upstream_proxy_unsupported`；`Proxy-Authorization` 值永不入日志。
//! - 隧道内 TLS：SNI 与校验名 = 目标 host、ALPN 仅 `http/1.1`、`use_system_ca` 读系统根、
//!   `ca_bundle` 非空追加；不提供跳过校验的开关。
//! - 超时与失败映射按规格 §5.4（502/504/503）。

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use codexs_core::upstream_config::UpstreamConfig;
use http::{HeaderName, HeaderValue};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::official_mode::{
    CODE_UPSTREAM_ERROR, CODE_UPSTREAM_NOT_CONFIGURED, CODE_UPSTREAM_PROXY_ERROR,
    CODE_UPSTREAM_PROXY_UNSUPPORTED, CODE_UPSTREAM_TIMEOUT, CODE_UPSTREAM_TLS_ERROR,
    CODE_WS_PASSTHROUGH_UNSUPPORTED,
};
use crate::ws_client::IoStream;

pub(crate) const MAX_HEAD_BYTES: usize = 128 * 1024;
const HOP_BY_HOP: [&str; 7] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
];

/// 上游失败种类（映射到规格 §5.4 的状态码与错误 code）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamErrorKind {
    NotConfigured,
    ProxyUnsupported,
    ProxyError,
    TlsError,
    Timeout,
    UpstreamError,
    WsUnsupported,
}

/// 官方上游错误：状态码/code/审计 detail 全部由本结构派生。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamError {
    pub kind: UpstreamErrorKind,
    pub stage: &'static str,
    pub timeout_ms: Option<u64>,
    pub target: String,
    pub message: String,
}

impl UpstreamError {
    pub fn new(
        kind: UpstreamErrorKind,
        stage: &'static str,
        target: &str,
        message: String,
    ) -> Self {
        Self {
            kind,
            stage,
            timeout_ms: None,
            target: target.to_string(),
            message,
        }
    }

    pub fn timeout(stage: &'static str, timeout_ms: u64, target: &str) -> Self {
        Self {
            kind: UpstreamErrorKind::Timeout,
            stage,
            timeout_ms: Some(timeout_ms),
            target: target.to_string(),
            message: format!("上游 {stage} 超时（target={target}:443, timeout_ms={timeout_ms}）"),
        }
    }

    pub fn not_configured(target: &str) -> Self {
        Self::new(
            UpstreamErrorKind::NotConfigured,
            "not_configured",
            target,
            format!("official 上游代理未配置（[upstream].proxy_url 为空），无法连接 {target}:443"),
        )
    }

    pub fn ws_unsupported(target: &str) -> Self {
        Self::new(
            UpstreamErrorKind::WsUnsupported,
            "ws_unsupported",
            target,
            format!("official WebSocket 透传不可用（target={target}:443）"),
        )
    }

    pub fn status(&self) -> u16 {
        match self.kind {
            UpstreamErrorKind::NotConfigured | UpstreamErrorKind::ProxyUnsupported => 503,
            UpstreamErrorKind::ProxyError
            | UpstreamErrorKind::TlsError
            | UpstreamErrorKind::UpstreamError => 502,
            UpstreamErrorKind::Timeout => 504,
            UpstreamErrorKind::WsUnsupported => 501,
        }
    }

    pub fn code(&self) -> &'static str {
        match self.kind {
            UpstreamErrorKind::NotConfigured => CODE_UPSTREAM_NOT_CONFIGURED,
            UpstreamErrorKind::ProxyUnsupported => CODE_UPSTREAM_PROXY_UNSUPPORTED,
            UpstreamErrorKind::ProxyError => CODE_UPSTREAM_PROXY_ERROR,
            UpstreamErrorKind::TlsError => CODE_UPSTREAM_TLS_ERROR,
            UpstreamErrorKind::Timeout => CODE_UPSTREAM_TIMEOUT,
            UpstreamErrorKind::UpstreamError => CODE_UPSTREAM_ERROR,
            UpstreamErrorKind::WsUnsupported => CODE_WS_PASSTHROUGH_UNSUPPORTED,
        }
    }

    /// 审计 `detail`（阶段/超时；不含头值、凭据与 body）。
    pub fn audit_detail(&self) -> String {
        match self.timeout_ms {
            Some(ms) => format!(
                "stage={} target={}:443 timeout_ms={ms}",
                self.stage, self.target
            ),
            None => format!("stage={} target={}:443", self.stage, self.target),
        }
    }
}

fn proxy_err(stage: &'static str, target: &str, msg: String) -> UpstreamError {
    UpstreamError::new(UpstreamErrorKind::ProxyError, stage, target, msg)
}

fn tls_err(stage: &'static str, target: &str, msg: String) -> UpstreamError {
    UpstreamError::new(UpstreamErrorKind::TlsError, stage, target, msg)
}

fn upstream_err(stage: &'static str, target: &str, msg: String) -> UpstreamError {
    UpstreamError::new(UpstreamErrorKind::UpstreamError, stage, target, msg)
}

/// 解析后的代理端点；`auth` 为 `Proxy-Authorization` 头值（敏感，永不落日志）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyEndpoint {
    pub host: String,
    pub port: u16,
    pub auth: Option<String>,
}

fn unsupported_proxy(target: &str, reason: &str) -> UpstreamError {
    UpstreamError::new(
        UpstreamErrorKind::ProxyUnsupported,
        "proxy_unsupported",
        target,
        format!(
            "official 上游代理配置不支持（{reason}；仅支持 http://[user:pass@]host:port，target={target}:443）"
        ),
    )
}

fn parse_host_port(hostport: &str) -> Option<(String, u16)> {
    let (host, port_text) = if let Some(rest) = hostport.strip_prefix('[') {
        let end = rest.find(']')?;
        let after = &rest[end + 1..];
        (&rest[..end], after.strip_prefix(':')?)
    } else {
        let (host, port) = hostport.rsplit_once(':')?;
        (host, port)
    };
    if host.is_empty() || port_text.is_empty() {
        return None;
    }
    let port = port_text.parse::<u16>().ok().filter(|port| *port != 0)?;
    Some((host.to_string(), port))
}

/// 解析 `proxy_url`：空返回 `Ok(None)`；非 `http://` 或格式不符返回 503 不支持。
pub fn parse_proxy_url(
    proxy_url: &str,
    target: &str,
) -> Result<Option<ProxyEndpoint>, UpstreamError> {
    let raw = proxy_url.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(unsupported_proxy(target, "缺少 scheme"));
    };
    if !scheme.eq_ignore_ascii_case("http") {
        return Err(unsupported_proxy(
            target,
            &format!("不支持的代理 scheme：{scheme}"),
        ));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(unsupported_proxy(target, "缺少代理主机"));
    }
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => (Some(userinfo), hostport),
        None => (None, authority),
    };
    let Some((host, port)) = parse_host_port(hostport) else {
        return Err(unsupported_proxy(target, "代理地址需为 host:port"));
    };
    let auth = userinfo
        .filter(|value| !value.is_empty())
        .map(|value| format!("Basic {}", STANDARD.encode(value.as_bytes())));
    Ok(Some(ProxyEndpoint { host, port, auth }))
}

/// CONNECT 响应头之后可能多读到的字节：先吐出再读底层 TCP。
struct PrefixedStream {
    prefix: Vec<u8>,
    offset: usize,
    inner: TcpStream,
}

impl PrefixedStream {
    fn new(inner: TcpStream, prefix: Vec<u8>) -> Self {
        Self {
            prefix,
            offset: 0,
            inner,
        }
    }
}

impl AsyncRead for PrefixedStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.offset < this.prefix.len() {
            let remaining = &this.prefix[this.offset..];
            let n = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..n]);
            this.offset += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for PrefixedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

async fn connect_via_proxy(
    endpoint: &ProxyEndpoint,
    target_host: &str,
) -> Result<(TcpStream, Vec<u8>), UpstreamError> {
    let proxy_label = format!("{}:{}", endpoint.host, endpoint.port);
    let mut tcp = TcpStream::connect((endpoint.host.as_str(), endpoint.port))
        .await
        .map_err(|e| {
            proxy_err(
                "proxy_connect",
                target_host,
                format!("连接上游代理 {proxy_label} 失败（target={target_host}:443）：{e}"),
            )
        })?;
    let _ = tcp.set_nodelay(true);
    let mut request = format!("CONNECT {target_host}:443 HTTP/1.1\r\nHost: {target_host}:443\r\n");
    if let Some(auth) = &endpoint.auth {
        request.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
    }
    request.push_str("\r\n");
    tcp.write_all(request.as_bytes()).await.map_err(|e| {
        proxy_err(
            "proxy_connect_write",
            target_host,
            format!("向上游代理 {proxy_label} 写 CONNECT 失败（target={target_host}:443）：{e}"),
        )
    })?;
    tcp.flush().await.map_err(|e| {
        proxy_err(
            "proxy_connect_write",
            target_host,
            format!("向上游代理 {proxy_label} flush CONNECT 失败（target={target_host}:443）：{e}"),
        )
    })?;

    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= 64 * 1024 {
            return Err(proxy_err(
                "proxy_connect_response",
                target_host,
                format!("上游代理 CONNECT 响应头过大（target={target_host}:443）"),
            ));
        }
        let n = tcp.read(&mut chunk).await.map_err(|e| {
            proxy_err(
                "proxy_connect_response",
                target_host,
                format!("读取上游代理 CONNECT 响应失败（target={target_host}:443）：{e}"),
            )
        })?;
        if n == 0 {
            return Err(proxy_err(
                "proxy_connect_response",
                target_host,
                format!("上游代理在 CONNECT 响应头完整前关闭连接（target={target_host}:443）"),
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]);
    let status_line = head.lines().next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|text| text.parse::<u16>().ok())
        .ok_or_else(|| {
            proxy_err(
                "proxy_connect_status",
                target_host,
                format!("上游代理 CONNECT 状态行非法（target={target_host}:443）"),
            )
        })?;
    if !(200..=299).contains(&status) {
        return Err(proxy_err(
            "proxy_connect_status",
            target_host,
            format!("上游代理 CONNECT 被拒绝（target={target_host}:443, status={status}）"),
        ));
    }
    Ok((tcp, buf[head_end + 4..].to_vec()))
}

/// 构造上游根证书集合：`use_system_ca` 读系统根，`ca_bundle` 非空追加。
pub(crate) fn build_root_store(
    cfg: &UpstreamConfig,
    target_host: &str,
) -> Result<rustls::RootCertStore, UpstreamError> {
    let mut roots = rustls::RootCertStore::empty();
    if cfg.use_system_ca {
        let loaded = rustls_native_certs::load_native_certs();
        let total = loaded.certs.len();
        let (added, _ignored) = roots.add_parsable_certificates(loaded.certs);
        if added == 0 && total == 0 && !loaded.errors.is_empty() {
            let detail = loaded
                .errors
                .iter()
                .map(|error| error.to_string())
                .collect::<Vec<_>>()
                .join("; ");
            return Err(tls_err(
                "tls_ca",
                target_host,
                format!("读取系统 CA 存储失败（target={target_host}）：{detail}"),
            ));
        }
    }
    if !cfg.ca_bundle.as_os_str().is_empty() {
        let bytes = std::fs::read(&cfg.ca_bundle).map_err(|e| {
            tls_err(
                "tls_ca",
                target_host,
                format!("读取 ca_bundle 失败（target={target_host}）：{e}"),
            )
        })?;
        let mut reader = std::io::Cursor::new(bytes);
        let certs = rustls_pemfile::certs(&mut reader)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                tls_err(
                    "tls_ca",
                    target_host,
                    format!("解析 ca_bundle 失败（target={target_host}）：{e}"),
                )
            })?;
        if certs.is_empty() {
            return Err(tls_err(
                "tls_ca",
                target_host,
                format!("ca_bundle 中没有 PEM 证书（target={target_host}）"),
            ));
        }
        let (added, ignored) = roots.add_parsable_certificates(certs);
        if added == 0 {
            return Err(tls_err(
                "tls_ca",
                target_host,
                format!("ca_bundle 中没有可用证书（忽略 {ignored} 张，target={target_host}）"),
            ));
        }
    }
    Ok(roots)
}

fn tls_connector(cfg: &UpstreamConfig, target_host: &str) -> Result<TlsConnector, UpstreamError> {
    let roots = build_root_store(cfg, target_host)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| {
            tls_err(
                "tls_config",
                target_host,
                format!("TLS 版本配置失败（target={target_host}）：{e}"),
            )
        })?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsConnector::from(Arc::new(config)))
}

/// 连接代理 → CONNECT → 隧道内 TLS；返回可读写的上游流。
pub async fn open_tunnel(
    cfg: &UpstreamConfig,
    target_host: &str,
) -> Result<Box<dyn IoStream>, UpstreamError> {
    let Some(endpoint) = parse_proxy_url(&cfg.proxy_url, target_host)? else {
        return Err(UpstreamError::not_configured(target_host));
    };
    let connect_timeout = Duration::from_millis(cfg.connect_timeout_ms.max(1));
    let (tcp, leftover) =
        tokio::time::timeout(connect_timeout, connect_via_proxy(&endpoint, target_host))
            .await
            .map_err(|_| {
                UpstreamError::timeout("connect", cfg.connect_timeout_ms, target_host)
            })??;
    let stream = PrefixedStream::new(tcp, leftover);
    let connector = tls_connector(cfg, target_host)?;
    let server_name = ServerName::try_from(target_host.to_string()).map_err(|e| {
        tls_err(
            "tls",
            target_host,
            format!("TLS server name 非法（target={target_host}）：{e}"),
        )
    })?;
    let tls_timeout = Duration::from_millis(cfg.tls_timeout_ms.max(1));
    let tls = tokio::time::timeout(tls_timeout, connector.connect(server_name, stream))
        .await
        .map_err(|_| UpstreamError::timeout("tls", cfg.tls_timeout_ms, target_host))?
        .map_err(|e| {
            tls_err(
                "tls",
                target_host,
                format!("上游 TLS 握手或证书校验失败（target={target_host}）：{e}"),
            )
        })?;
    Ok(Box::new(tls))
}

// ---- 最小 HTTP/1.1 上游响应头解析与分帧（供 passthrough / ws / token_refresh 共用）----

/// 上游响应头解析结果。
pub(crate) struct ResponseHead {
    pub status: u16,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub leftover: Vec<u8>,
}

/// 响应体分帧方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyFraming {
    None,
    Length(u64),
    Chunked,
    Eof,
}

pub(crate) fn is_hop_by_hop(name: &str) -> bool {
    HOP_BY_HOP.contains(&name)
}

pub(crate) fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t'))
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !matches!(b, b' ' | b'\t'))
        .map(|i| i + 1)
        .unwrap_or(start);
    &bytes[start..end]
}

fn connection_tokens(headers: &[(HeaderName, HeaderValue)]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, value) in headers {
        if name.as_str() == "connection"
            && let Ok(text) = value.to_str()
        {
            for token in text.split(',') {
                let token = token.trim();
                if !token.is_empty() {
                    out.push(token.to_ascii_lowercase());
                }
            }
        }
    }
    out
}

fn parse_head_bytes(raw: &[u8]) -> Result<(u16, Vec<(HeaderName, HeaderValue)>), String> {
    let Some(line_end) = raw.windows(2).position(|w| w == b"\r\n") else {
        return Err("上游响应缺少状态行".to_string());
    };
    let status_line = String::from_utf8_lossy(&raw[..line_end]).to_string();
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") {
        return Err(format!("上游响应版本非法：{version:?}"));
    }
    let status = parts
        .next()
        .and_then(|text| text.parse::<u16>().ok())
        .filter(|code| (100..=599).contains(code))
        .ok_or_else(|| format!("上游状态行非法：{status_line}"))?;
    let mut headers = Vec::new();
    for line in raw[line_end + 2..].split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            return Err("上游响应头缺少冒号".to_string());
        };
        let name = HeaderName::from_bytes(trim_ascii(&line[..colon]))
            .map_err(|e| format!("上游响应头名非法：{e}"))?;
        let value = HeaderValue::from_bytes(trim_ascii(&line[colon + 1..]))
            .map_err(|e| format!("上游响应头值非法：{e}"))?;
        headers.push((name, value));
    }
    Ok((status, headers))
}

enum HeadErr {
    Write(String),
    Read(String),
    Parse(String),
}

async fn read_head_inner(stream: &mut dyn IoStream) -> Result<ResponseHead, HeadErr> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let (status, headers) = parse_head_bytes(&buf[..pos]).map_err(HeadErr::Parse)?;
            let leftover = buf[pos + 4..].to_vec();
            if (100..200).contains(&status) && status != 101 {
                buf = leftover;
                continue;
            }
            return Ok(ResponseHead {
                status,
                headers,
                leftover,
            });
        }
        if buf.len() >= MAX_HEAD_BYTES {
            return Err(HeadErr::Parse(format!(
                "上游响应头超过 {MAX_HEAD_BYTES} 字节上限"
            )));
        }
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| HeadErr::Read(format!("读取上游响应失败：{e}")))?;
        if n == 0 {
            return Err(HeadErr::Read("上游在响应头完整前断开连接".to_string()));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn map_head_err(err: HeadErr, target_host: &str) -> UpstreamError {
    let (stage, msg) = match err {
        HeadErr::Write(msg) => ("upstream_write", msg),
        HeadErr::Read(msg) => ("upstream_read", msg),
        HeadErr::Parse(msg) => ("upstream_parse", msg),
    };
    upstream_err(
        stage,
        target_host,
        format!("{msg}（target={target_host}:443）"),
    )
}

/// 写出原始请求并在 `response_header_timeout_ms` 内读到上游响应头。
pub(crate) async fn exchange_head(
    stream: &mut dyn IoStream,
    request: &[u8],
    cfg: &UpstreamConfig,
    target_host: &str,
) -> Result<ResponseHead, UpstreamError> {
    let timeout_ms = cfg.response_header_timeout_ms.max(1);
    let work = async {
        stream
            .write_all(request)
            .await
            .map_err(|e| HeadErr::Write(format!("写入上游请求失败：{e}")))?;
        stream
            .flush()
            .await
            .map_err(|e| HeadErr::Write(format!("flush 上游请求失败：{e}")))?;
        read_head_inner(stream).await
    };
    match tokio::time::timeout(Duration::from_millis(timeout_ms), work).await {
        Err(_) => Err(UpstreamError::timeout(
            "response_header",
            timeout_ms,
            target_host,
        )),
        Ok(Ok(head)) => Ok(head),
        Ok(Err(err)) => Err(map_head_err(err, target_host)),
    }
}

/// 响应体分帧：HEAD/204/304/1xx 无体；chunked 优先于 Content-Length；否则读到 EOF。
pub(crate) fn response_framing(
    status: u16,
    method: &str,
    headers: &[(HeaderName, HeaderValue)],
) -> BodyFraming {
    if method.eq_ignore_ascii_case("HEAD")
        || status == 204
        || status == 304
        || (100..200).contains(&status)
    {
        return BodyFraming::None;
    }
    let mut chunked = false;
    let mut content_length: Option<u64> = None;
    for (name, value) in headers {
        match name.as_str() {
            "transfer-encoding" => {
                if let Ok(text) = value.to_str()
                    && text.to_ascii_lowercase().contains("chunked")
                {
                    chunked = true;
                }
            }
            "content-length" => {
                if let Ok(text) = value.to_str()
                    && let Ok(n) = text.trim().parse::<u64>()
                {
                    content_length = Some(n);
                }
            }
            _ => {}
        }
    }
    if chunked {
        return BodyFraming::Chunked;
    }
    if let Some(n) = content_length {
        return BodyFraming::Length(n);
    }
    BodyFraming::Eof
}

/// 响应头过滤：剥逐跳头与 `Connection` 列出的头；chunked 时去掉 `Content-Length`；
/// `keep_upgrade=true` 仅用于 WS 101（保留 `Connection`/`Upgrade`）。
pub(crate) fn filter_response_headers(
    headers: &[(HeaderName, HeaderValue)],
    framing: BodyFraming,
    keep_upgrade: bool,
) -> Vec<(HeaderName, HeaderValue)> {
    let nominated = connection_tokens(headers);
    let mut out = Vec::new();
    for (name, value) in headers {
        let lower = name.as_str();
        if lower == "connection" || lower == "upgrade" {
            if keep_upgrade {
                out.push((name.clone(), value.clone()));
            }
            continue;
        }
        if is_hop_by_hop(lower) || nominated.iter().any(|token| token == lower) {
            continue;
        }
        if lower == "content-length" && matches!(framing, BodyFraming::Chunked) {
            continue;
        }
        out.push((name.clone(), value.clone()));
    }
    out
}
