//! 官方 HTTP 透传（规格 §6）：上游请求原样、流式响应（SSE 不解析不重排）、有界背压通道、
//! 取消/空闲超时审计。`PassthroughBody` 由上游读任务经 `tokio::sync::mpsc` 推帧，Drop 取消上游任务。

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use codexs_core::upstream_config::UpstreamConfig;
use http::{HeaderMap, HeaderName, HeaderValue, Response as HttpResponse, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Frame, SizeHint};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::official_mode::{
    EVENT_OFFICIAL_PASSTHROUGH, EVENT_OFFICIAL_STREAM_ABORTED,
    EVENT_OFFICIAL_UNMODELED_PASSTHROUGH, audit_row,
};
use crate::proxy_connect::{
    BodyFraming, ResponseHead, UpstreamError, UpstreamErrorKind, exchange_head,
    filter_response_headers, is_hop_by_hop, open_tunnel, response_framing, trim_ascii,
};
use crate::state::{AppState, EVENT_REQUEST, IncomingRequest, RequestLog};
use crate::ws_client::IoStream;

/// 有界通道容量（帧）。
pub(crate) const BODY_CHANNEL_CAPACITY: usize = 16;
/// 单帧读取上限（16 帧 × 64 KiB = 1 MiB 高水位）。
pub(crate) const BODY_CHUNK_MAX: usize = 64 * 1024;

const PHASE_ACTIVE: u8 = 0;
const PHASE_COMPLETED: u8 = 1;
const PHASE_CANCELLED: u8 = 2;
const PHASE_IDLE: u8 = 3;
const PHASE_UPSTREAM: u8 = 4;

/// 透传元数据：目标 host、命中的 route_id 与审计标记。
#[derive(Debug, Clone)]
pub(crate) struct PassthroughMeta {
    pub target_host: String,
    pub route_id: Option<String>,
    pub identity: bool,
    pub unmodeled: bool,
}

/// 构造发往上游的 HTTP/1.1 原始请求：方法/path/query/头/体原样，剥逐跳头，`Host`=目标 host。
pub(crate) fn build_upstream_request(
    req: &IncomingRequest,
    target_host: &str,
    websocket: bool,
    bearer_override: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(req.body.len() + 1024);
    let target = if req.query.is_empty() {
        req.path.clone()
    } else {
        format!("{}?{}", req.path, req.query)
    };
    out.extend_from_slice(format!("{} {} HTTP/1.1\r\n", req.method, target).as_bytes());
    out.extend_from_slice(format!("Host: {target_host}\r\n").as_bytes());
    let has_content_length = req.headers.contains_key(http::header::CONTENT_LENGTH);
    let mut saw_upgrade = false;
    for (name, value) in req.headers.iter() {
        let lower = name.as_str();
        if lower == "host" || lower == "content-length" || lower == "connection" {
            continue;
        }
        if is_hop_by_hop(lower) {
            continue;
        }
        if lower == "upgrade" {
            if !websocket {
                continue;
            }
            saw_upgrade = true;
        }
        if bearer_override.is_some() && lower == "authorization" {
            continue;
        }
        out.extend_from_slice(name.as_str().as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    if let Some(token) = bearer_override {
        out.extend_from_slice(format!("Authorization: Bearer {token}\r\n").as_bytes());
    }
    if websocket {
        if !saw_upgrade {
            out.extend_from_slice(b"Upgrade: websocket\r\n");
        }
        out.extend_from_slice(b"Connection: Upgrade\r\n");
    } else {
        out.extend_from_slice(b"Connection: close\r\n");
        let method_has_body = ["POST", "PUT", "PATCH"]
            .iter()
            .any(|m| req.method.eq_ignore_ascii_case(m));
        if has_content_length || !req.body.is_empty() || method_has_body {
            out.extend_from_slice(format!("Content-Length: {}\r\n", req.body.len()).as_bytes());
        }
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&req.body);
    out
}

enum ReadFail {
    Idle,
    Io(String),
    Eof,
}

struct StreamBuf<'a> {
    stream: &'a mut dyn IoStream,
    buf: Vec<u8>,
    idle: Duration,
}

impl<'a> StreamBuf<'a> {
    fn new(stream: &'a mut dyn IoStream, leftover: Vec<u8>, idle: Duration) -> Self {
        Self {
            stream,
            buf: leftover,
            idle,
        }
    }

    fn take(&mut self, len: usize) -> Bytes {
        let len = len.min(self.buf.len());
        Bytes::from(self.buf.drain(..len).collect::<Vec<u8>>())
    }

    fn consume(&mut self, len: usize) {
        let len = len.min(self.buf.len());
        let _ = self.buf.drain(..len);
    }

    async fn fill(&mut self) -> Result<usize, ReadFail> {
        let mut chunk = [0u8; BODY_CHUNK_MAX];
        match tokio::time::timeout(self.idle, self.stream.read(&mut chunk)).await {
            Err(_) => Err(ReadFail::Idle),
            Ok(Err(e)) => Err(ReadFail::Io(e.to_string())),
            Ok(Ok(0)) => Err(ReadFail::Eof),
            Ok(Ok(n)) => {
                self.buf.extend_from_slice(&chunk[..n]);
                Ok(n)
            }
        }
    }

    async fn ensure(&mut self, len: usize) -> Result<(), ReadFail> {
        while self.buf.len() < len {
            self.fill().await?;
        }
        Ok(())
    }
}

struct StreamAudit {
    state: Arc<AppState>,
    host: String,
    method: String,
    path: String,
    route_id: Option<String>,
    status: u16,
    started: Instant,
    bytes: AtomicU64,
    phase: AtomicU8,
}

impl StreamAudit {
    fn new(
        state: Arc<AppState>,
        req: &IncomingRequest,
        meta: &PassthroughMeta,
        status: u16,
        started: Instant,
    ) -> Self {
        Self {
            state,
            host: req.host.clone(),
            method: req.method.clone(),
            path: req.path.clone(),
            route_id: meta.route_id.clone(),
            status,
            started,
            bytes: AtomicU64::new(0),
            phase: AtomicU8::new(PHASE_ACTIVE),
        }
    }

    fn finish(&self, phase: u8, reason: Option<&str>) {
        if self
            .phase
            .compare_exchange(PHASE_ACTIVE, phase, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let Some(reason) = reason else {
            return;
        };
        let bytes = self.bytes.load(Ordering::Relaxed);
        let duration_ms = self.started.elapsed().as_millis() as u64;
        self.state.log_event(audit_row(
            EVENT_OFFICIAL_STREAM_ABORTED,
            &self.host,
            &self.method,
            &self.path,
            self.status,
            duration_ms,
            self.route_id.clone(),
            Some("official_passthrough".to_string()),
            None,
            Some(format!("reason={reason} bytes={bytes}")),
        ));
    }
}

/// 上游响应体流式通道：`hyper::body::Body`，有界背压，Drop 取消上游任务。
pub struct PassthroughBody {
    rx: Mutex<mpsc::Receiver<Result<Frame<Bytes>, io::Error>>>,
    task: JoinHandle<()>,
    audit: Arc<StreamAudit>,
}

impl Body for PassthroughBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let mut rx = self.get_mut().rx.lock().unwrap_or_else(|e| e.into_inner());
        rx.poll_recv(cx)
    }

    fn is_end_stream(&self) -> bool {
        false
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}

impl Drop for PassthroughBody {
    fn drop(&mut self) {
        self.task.abort();
        self.audit.finish(PHASE_CANCELLED, Some("cancelled"));
    }
}

enum PumpFail {
    Idle,
    Upstream(String),
    Cancelled,
}

fn map_read_fail(fail: ReadFail, eof_msg: &str) -> PumpFail {
    match fail {
        ReadFail::Idle => PumpFail::Idle,
        ReadFail::Io(msg) => PumpFail::Upstream(msg),
        ReadFail::Eof => PumpFail::Upstream(eof_msg.to_string()),
    }
}

async fn send_frame(
    tx: &mpsc::Sender<Result<Frame<Bytes>, io::Error>>,
    frame: Frame<Bytes>,
) -> Result<(), PumpFail> {
    tx.send(Ok(frame)).await.map_err(|_| PumpFail::Cancelled)
}

async fn send_data(
    tx: &mpsc::Sender<Result<Frame<Bytes>, io::Error>>,
    audit: &StreamAudit,
    bytes: Bytes,
) -> Result<(), PumpFail> {
    if bytes.is_empty() {
        return Ok(());
    }
    audit.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
    send_frame(tx, Frame::data(bytes)).await
}

async fn read_trailers(src: &mut StreamBuf<'_>) -> Result<Option<HeaderMap>, PumpFail> {
    if src.buf.starts_with(b"\r\n") {
        src.consume(2);
        return Ok(None);
    }
    loop {
        if let Some(pos) = src.buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let mut map = HeaderMap::new();
            for line in src.buf[..pos].split(|b| *b == b'\n') {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                if line.is_empty() {
                    continue;
                }
                if let Some(colon) = line.iter().position(|b| *b == b':')
                    && let (Ok(name), Ok(value)) = (
                        HeaderName::from_bytes(trim_ascii(&line[..colon])),
                        HeaderValue::from_bytes(trim_ascii(&line[colon + 1..])),
                    )
                {
                    map.append(name, value);
                }
            }
            src.consume(pos + 4);
            return Ok(Some(map));
        }
        if src.buf.len() > 64 * 1024 {
            return Err(PumpFail::Upstream("chunked trailer 过大".to_string()));
        }
        match src.fill().await {
            Ok(_) => {}
            Err(ReadFail::Eof) => {
                return Err(PumpFail::Upstream("chunked trailer 未结束".to_string()));
            }
            Err(fail) => return Err(map_read_fail(fail, "chunked trailer 未结束")),
        }
    }
}

async fn pump_inner(
    src: &mut StreamBuf<'_>,
    framing: BodyFraming,
    tx: &mpsc::Sender<Result<Frame<Bytes>, io::Error>>,
    audit: &StreamAudit,
) -> Result<(), PumpFail> {
    match framing {
        BodyFraming::None => Ok(()),
        BodyFraming::Eof => loop {
            if !src.buf.is_empty() {
                let len = src.buf.len().min(BODY_CHUNK_MAX);
                let bytes = src.take(len);
                send_data(tx, audit, bytes).await?;
                continue;
            }
            match src.fill().await {
                Ok(_) => {}
                Err(ReadFail::Eof) => return Ok(()),
                Err(fail) => return Err(map_read_fail(fail, "上游 EOF")),
            }
        },
        BodyFraming::Length(total) => {
            let mut remaining = total;
            while remaining > 0 {
                if src.buf.is_empty() {
                    match src.fill().await {
                        Ok(_) => {}
                        Err(ReadFail::Eof) => {
                            return Err(PumpFail::Upstream(
                                "上游在 Content-Length 完成前断开".to_string(),
                            ));
                        }
                        Err(fail) => return Err(map_read_fail(fail, "上游提前断开")),
                    }
                }
                let len = (src.buf.len() as u64)
                    .min(remaining)
                    .min(BODY_CHUNK_MAX as u64) as usize;
                let bytes = src.take(len);
                send_data(tx, audit, bytes).await?;
                remaining -= len as u64;
            }
            Ok(())
        }
        BodyFraming::Chunked => loop {
            let line_end = loop {
                if let Some(pos) = src.buf.windows(2).position(|w| w == b"\r\n") {
                    break pos;
                }
                if src.buf.len() > 4096 {
                    return Err(PumpFail::Upstream("chunk 长度行过长".to_string()));
                }
                match src.fill().await {
                    Ok(_) => {}
                    Err(ReadFail::Eof) => {
                        return Err(PumpFail::Upstream("chunked 响应在长度行前结束".to_string()));
                    }
                    Err(fail) => return Err(map_read_fail(fail, "chunked 响应提前结束")),
                }
            };
            let line = String::from_utf8_lossy(&src.buf[..line_end]).to_string();
            let size_text = line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16)
                .map_err(|_| PumpFail::Upstream(format!("chunk 长度非法：{size_text:?}")))?;
            src.consume(line_end + 2);
            if size == 0 {
                if let Some(trailers) = read_trailers(src).await?
                    && !trailers.is_empty()
                {
                    send_frame(tx, Frame::trailers(trailers)).await?;
                }
                return Ok(());
            }
            let mut remaining = size;
            while remaining > 0 {
                if src.buf.is_empty() {
                    match src.fill().await {
                        Ok(_) => {}
                        Err(ReadFail::Eof) => {
                            return Err(PumpFail::Upstream("chunk 数据不足".to_string()));
                        }
                        Err(fail) => return Err(map_read_fail(fail, "chunk 数据不足")),
                    }
                }
                let len = src.buf.len().min(remaining).min(BODY_CHUNK_MAX);
                let bytes = src.take(len);
                send_data(tx, audit, bytes).await?;
                remaining -= len;
            }
            src.ensure(2)
                .await
                .map_err(|fail| map_read_fail(fail, "chunk 结尾缺失"))?;
            if &src.buf[..2] != b"\r\n" {
                return Err(PumpFail::Upstream("chunk 结尾缺少 CRLF".to_string()));
            }
            src.consume(2);
        },
    }
}

/// 上游读任务：分帧读并推入有界通道；空闲/上游失败时记录 `official_stream_aborted`。
async fn pump_body(
    mut stream: Box<dyn IoStream>,
    leftover: Vec<u8>,
    framing: BodyFraming,
    tx: mpsc::Sender<Result<Frame<Bytes>, io::Error>>,
    audit: Arc<StreamAudit>,
    idle_ms: u64,
) {
    let idle = Duration::from_millis(idle_ms.max(1));
    let result = {
        let mut src = StreamBuf::new(stream.as_mut(), leftover, idle);
        pump_inner(&mut src, framing, &tx, &audit).await
    };
    match result {
        Ok(()) => audit.finish(PHASE_COMPLETED, None),
        Err(PumpFail::Idle) => {
            audit.finish(PHASE_IDLE, Some("idle"));
            let _ = tx.try_send(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "upstream stream idle timeout",
            )));
        }
        Err(PumpFail::Upstream(msg)) => {
            audit.finish(PHASE_UPSTREAM, Some("upstream"));
            let _ = tx.try_send(Err(io::Error::other(msg)));
        }
        Err(PumpFail::Cancelled) => {}
    }
    drop(stream);
}

fn map_read_err(fail: ReadFail, target_host: &str, idle_ms: u64, eof_msg: &str) -> UpstreamError {
    match fail {
        ReadFail::Idle => UpstreamError::timeout("stream_idle", idle_ms, target_host),
        ReadFail::Io(msg) => UpstreamError::new(
            UpstreamErrorKind::UpstreamError,
            "upstream_read",
            target_host,
            format!("{msg}（target={target_host}:443）"),
        ),
        ReadFail::Eof => UpstreamError::new(
            UpstreamErrorKind::UpstreamError,
            "upstream_read",
            target_host,
            format!("{eof_msg}（target={target_host}:443）"),
        ),
    }
}

async fn read_chunked_all(
    src: &mut StreamBuf<'_>,
    max_bytes: usize,
    idle_ms: u64,
    target_host: &str,
) -> Result<Vec<u8>, UpstreamError> {
    let mut out = Vec::new();
    loop {
        let line_end = loop {
            if let Some(pos) = src.buf.windows(2).position(|w| w == b"\r\n") {
                break pos;
            }
            if src.buf.len() > 4096 {
                return Err(UpstreamError::new(
                    UpstreamErrorKind::UpstreamError,
                    "upstream_parse",
                    target_host,
                    format!("chunk 长度行过长（target={target_host}:443）"),
                ));
            }
            src.fill().await.map_err(|fail| {
                map_read_err(fail, target_host, idle_ms, "chunked 响应在长度行前结束")
            })?;
        };
        let line = String::from_utf8_lossy(&src.buf[..line_end]).to_string();
        let size_text = line.split(';').next().unwrap_or("").trim().to_string();
        let size = usize::from_str_radix(&size_text, 16).map_err(|_| {
            UpstreamError::new(
                UpstreamErrorKind::UpstreamError,
                "upstream_parse",
                target_host,
                format!("chunk 长度非法：{size_text:?}（target={target_host}:443）"),
            )
        })?;
        src.consume(line_end + 2);
        if size == 0 {
            loop {
                if src.buf.starts_with(b"\r\n") {
                    src.consume(2);
                    break;
                }
                if src.buf.windows(4).any(|w| w == b"\r\n\r\n") || src.buf.len() > 64 * 1024 {
                    break;
                }
                match src.fill().await {
                    Ok(_) => {}
                    Err(ReadFail::Eof) => break,
                    Err(fail) => {
                        return Err(map_read_err(
                            fail,
                            target_host,
                            idle_ms,
                            "chunked trailer 未结束",
                        ));
                    }
                }
            }
            break;
        }
        if out.len().saturating_add(size) > max_bytes {
            return Err(UpstreamError::new(
                UpstreamErrorKind::UpstreamError,
                "upstream_body_too_large",
                target_host,
                format!("上游响应体超过上限 {max_bytes}（target={target_host}:443）"),
            ));
        }
        let mut remaining = size;
        while remaining > 0 {
            if src.buf.is_empty() {
                src.fill()
                    .await
                    .map_err(|fail| map_read_err(fail, target_host, idle_ms, "chunk 数据不足"))?;
            }
            let len = src.buf.len().min(remaining);
            let bytes = src.take(len);
            out.extend_from_slice(&bytes);
            remaining -= len;
        }
        src.ensure(2)
            .await
            .map_err(|fail| map_read_err(fail, target_host, idle_ms, "chunk 结尾缺失"))?;
        if &src.buf[..2] != b"\r\n" {
            return Err(UpstreamError::new(
                UpstreamErrorKind::UpstreamError,
                "upstream_parse",
                target_host,
                format!("chunk 结尾缺少 CRLF（target={target_host}:443）"),
            ));
        }
        src.consume(2);
    }
    Ok(out)
}

/// 有界读完整个响应体（401 刷新响应、WS 非 101 握手响应等小体场景）。
pub(crate) async fn read_all_body(
    stream: &mut dyn IoStream,
    head: ResponseHead,
    method: &str,
    max_bytes: usize,
    cfg: &UpstreamConfig,
    target_host: &str,
) -> Result<(Vec<(HeaderName, HeaderValue)>, Vec<u8>), UpstreamError> {
    let framing = response_framing(head.status, method, &head.headers);
    let headers = filter_response_headers(&head.headers, framing, false);
    let idle_ms = cfg.stream_idle_timeout_ms.max(1);
    let mut src = StreamBuf::new(stream, head.leftover, Duration::from_millis(idle_ms));
    let body = match framing {
        BodyFraming::None => Vec::new(),
        BodyFraming::Length(total) => {
            if total as usize > max_bytes {
                return Err(UpstreamError::new(
                    UpstreamErrorKind::UpstreamError,
                    "upstream_body_too_large",
                    target_host,
                    format!("上游响应体超过上限 {max_bytes}（target={target_host}:443）"),
                ));
            }
            let mut out = Vec::with_capacity(total as usize);
            while (out.len() as u64) < total {
                if src.buf.is_empty() {
                    src.fill().await.map_err(|fail| {
                        map_read_err(
                            fail,
                            target_host,
                            idle_ms,
                            "上游在 Content-Length 完成前断开",
                        )
                    })?;
                }
                let need = (total - out.len() as u64).min(src.buf.len() as u64) as usize;
                let bytes = src.take(need);
                out.extend_from_slice(&bytes);
            }
            out
        }
        BodyFraming::Chunked => read_chunked_all(&mut src, max_bytes, idle_ms, target_host).await?,
        BodyFraming::Eof => {
            let mut out = Vec::new();
            loop {
                if !src.buf.is_empty() {
                    let len = src.buf.len().min(BODY_CHUNK_MAX);
                    if out.len() + len > max_bytes {
                        return Err(UpstreamError::new(
                            UpstreamErrorKind::UpstreamError,
                            "upstream_body_too_large",
                            target_host,
                            format!("上游响应体超过上限 {max_bytes}（target={target_host}:443）"),
                        ));
                    }
                    let bytes = src.take(len);
                    out.extend_from_slice(&bytes);
                    continue;
                }
                match src.fill().await {
                    Ok(_) => {}
                    Err(ReadFail::Eof) => break,
                    Err(fail) => return Err(map_read_err(fail, target_host, idle_ms, "上游 EOF")),
                }
            }
            out
        }
    };
    Ok((headers, body))
}

pub(crate) fn boxed_full_response(
    status: u16,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Bytes,
    target_host: &str,
) -> Result<HttpResponse<BoxBody<Bytes, io::Error>>, UpstreamError> {
    let code = StatusCode::from_u16(status).map_err(|_| {
        UpstreamError::new(
            UpstreamErrorKind::UpstreamError,
            "upstream_parse",
            target_host,
            format!("上游状态码非法：{status}（target={target_host}:443）"),
        )
    })?;
    let full = Full::new(body).map_err(|never| match never {});
    let mut resp = HttpResponse::new(BoxBody::new(full));
    *resp.status_mut() = code;
    for (name, value) in headers {
        resp.headers_mut().append(name, value);
    }
    Ok(resp)
}

pub(crate) fn log_passthrough_success(
    state: &AppState,
    req: &IncomingRequest,
    meta: &PassthroughMeta,
    status: u16,
    started: Instant,
) {
    let duration = started.elapsed().as_millis() as u64;
    let handler = Some("official_passthrough".to_string());
    let mut detail = format!("upstream={}", meta.target_host);
    if meta.identity {
        detail.push_str(" identity=1");
    }
    state.log_event(audit_row(
        EVENT_OFFICIAL_PASSTHROUGH,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        meta.route_id.clone(),
        handler.clone(),
        None,
        Some(detail),
    ));
    if meta.unmodeled {
        state.log_event(audit_row(
            EVENT_OFFICIAL_UNMODELED_PASSTHROUGH,
            &req.host,
            &req.method,
            &req.path,
            status,
            duration,
            None,
            handler.clone(),
            None,
            Some("unmodeled=1".to_string()),
        ));
    }
    state.log_request(RequestLog::request(
        EVENT_REQUEST,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        meta.route_id.clone(),
        handler,
        None,
    ));
}

/// 官方 HTTP 透传：建隧道 → 发原请求 → 401 单飞刷新（至多重试 1 次）→ 流式回传。
pub(crate) async fn forward_http(
    state: &Arc<AppState>,
    req: &IncomingRequest,
    meta: &PassthroughMeta,
    started: Instant,
) -> Result<HttpResponse<BoxBody<Bytes, io::Error>>, UpstreamError> {
    let cfg = &state.config.upstream;
    let request_bytes = build_upstream_request(req, &meta.target_host, false, None);
    let mut stream = open_tunnel(cfg, &meta.target_host).await?;
    let mut head = exchange_head(stream.as_mut(), &request_bytes, cfg, &meta.target_host).await?;
    if head.status == 401
        && !meta.target_host.eq_ignore_ascii_case("auth.openai.com")
        && !cfg.oauth_client_id.is_empty()
    {
        let failed_token = crate::token_refresh::extract_bearer(&req.headers);
        if let Some(token) =
            crate::token_refresh::refresh_after_401(state, cfg, failed_token.as_deref()).await
        {
            let retry_bytes = build_upstream_request(req, &meta.target_host, false, Some(&token));
            drop(stream);
            stream = open_tunnel(cfg, &meta.target_host).await?;
            head = exchange_head(stream.as_mut(), &retry_bytes, cfg, &meta.target_host).await?;
        }
    }
    let framing = response_framing(head.status, &req.method, &head.headers);
    let headers = filter_response_headers(&head.headers, framing, false);
    let code = StatusCode::from_u16(head.status).map_err(|_| {
        UpstreamError::new(
            UpstreamErrorKind::UpstreamError,
            "upstream_parse",
            &meta.target_host,
            format!(
                "上游状态码非法：{}（target={}:443）",
                head.status, meta.target_host
            ),
        )
    })?;
    let (tx, rx) = mpsc::channel(BODY_CHANNEL_CAPACITY);
    let audit = Arc::new(StreamAudit::new(
        state.clone(),
        req,
        meta,
        head.status,
        started,
    ));
    let pump_audit = audit.clone();
    let idle_ms = cfg.stream_idle_timeout_ms;
    let leftover = head.leftover;
    let task = tokio::spawn(async move {
        pump_body(stream, leftover, framing, tx, pump_audit, idle_ms).await;
    });
    let body = PassthroughBody {
        rx: Mutex::new(rx),
        task,
        audit,
    };
    let mut resp = HttpResponse::new(BoxBody::new(body));
    *resp.status_mut() = code;
    for (name, value) in headers {
        resp.headers_mut().append(name, value);
    }
    log_passthrough_success(state, req, meta, head.status, started);
    Ok(resp)
}

#[cfg(test)]
#[path = "passthrough_tests.rs"]
mod tests;
