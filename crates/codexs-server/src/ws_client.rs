//! 最小 WebSocket 客户端（握手构造、升级判定、错误透传）与 RFC6455 帧编解码：
//! 听写流式翻译器与隧道共用。
//!
//! 从 `service_proxy.rs` 拆出，便于听写翻译器（`dictation_translate.rs`）独立复用。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[cfg(test)]
use http::HeaderMap;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::digest;

#[cfg(test)]
use crate::service_proxy::ServiceUpstream;
use crate::state::{HandlerError, MAX_BODY_BYTES};
#[cfg(test)]
use crate::upstream::parse_url;
use crate::upstream::{self, ParsedUrl, parse_http_response, response_complete};

pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(test)]
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const MAX_HANDSHAKE_BYTES: usize = 64 * 1024;

/// RFC6455 单个帧/分片消息的载荷上限（听写音频帧远小于此）。
pub(crate) const MAX_WS_PAYLOAD: usize = 8 * 1024 * 1024;

pub(crate) const WS_OP_TEXT: u8 = 0x1;
pub(crate) const WS_OP_BINARY: u8 = 0x2;
pub(crate) const WS_OP_CLOSE: u8 = 0x8;
pub(crate) const WS_OP_PING: u8 = 0x9;
pub(crate) const WS_OP_PONG: u8 = 0xA;
const WS_OP_CONTINUATION: u8 = 0x0;
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[cfg(test)]
fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

pub(crate) trait IoStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> IoStream for T {}

pub(crate) enum HandshakeOutcome {
    Upgrade {
        accept: String,
        protocol: Option<String>,
        leftover: Vec<u8>,
    },
    Passthrough {
        status: u16,
        content_type: String,
        body: Vec<u8>,
    },
}

/// 计算 `Sec-WebSocket-Accept`：`base64(sha1(key + RFC6455 GUID))`。
pub(crate) fn ws_accept(key: &str) -> String {
    let mut input = Vec::with_capacity(key.len() + WS_GUID.len());
    input.extend_from_slice(key.trim().as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    let digest = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, &input);
    STANDARD.encode(digest.as_ref())
}

static RANDOM_SEQ: AtomicU64 = AtomicU64::new(0);

/// 生成 `len` 字节伪随机数据：时间纳秒 ^ pid ^ 计数器播种，splitmix64 展开。
pub(crate) fn random_bytes(len: usize) -> Vec<u8> {
    let seq = RANDOM_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut state =
        nanos ^ ((std::process::id() as u64) << 32) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        out.extend_from_slice(&z.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// 上游握手用的 16 字节随机 `Sec-WebSocket-Key`（标准 base64）。
pub(crate) fn random_ws_key() -> String {
    STANDARD.encode(random_bytes(16))
}

#[cfg(test)]
fn normalize_ws_url(base_url: &str) -> String {
    let Some((scheme, rest)) = base_url.split_once("://") else {
        return base_url.to_string();
    };
    let mapped = match scheme.to_ascii_lowercase().as_str() {
        "ws" => "http",
        "wss" => "https",
        _ => return base_url.to_string(),
    };
    format!("{mapped}://{rest}")
}

/// 把 `ws://`/`wss://` 基址规范为 http/https，并拼出上游请求目标（基址路径 + 请求路径 + query）。
#[cfg(test)]
pub(crate) fn ws_target(
    base_url: &str,
    path: &str,
    query: &str,
) -> Result<(ParsedUrl, String), String> {
    let parsed = parse_url(&normalize_ws_url(base_url))?;
    let base_path = parsed.path_and_query.trim_end_matches('/').to_string();
    let query = if query.is_empty() {
        String::new()
    } else {
        format!("?{query}")
    };
    Ok((parsed, format!("{base_path}{path}{query}")))
}

pub(crate) fn host_header(parsed: &ParsedUrl) -> String {
    let default_port = if parsed.scheme == "https" { 443 } else { 80 };
    if parsed.port == default_port {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    }
}

#[cfg(test)]
pub(crate) fn build_handshake(
    target: &str,
    host: &str,
    up: &ServiceUpstream,
    req_headers: &HeaderMap,
) -> String {
    let mut lines = vec![
        format!("GET {target} HTTP/1.1"),
        format!("Host: {host}"),
        "Upgrade: websocket".to_string(),
        "Connection: Upgrade".to_string(),
    ];
    let raw_version = header_str(req_headers, "sec-websocket-version");
    let version = raw_version.unwrap_or("13").trim();
    let version = if version.is_empty() { "13" } else { version };
    lines.push(format!("Sec-WebSocket-Version: {version}"));
    for (source, name) in [
        ("sec-websocket-key", "Sec-WebSocket-Key"),
        ("sec-websocket-protocol", "Sec-WebSocket-Protocol"),
        ("origin", "Origin"),
        ("user-agent", "User-Agent"),
        ("x-client-request-id", "X-Client-Request-Id"),
    ] {
        let value = header_str(req_headers, source).map(str::trim);
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            lines.push(format!("{name}: {value}"));
        }
    }
    if !up.api_key.is_empty() {
        lines.push(format!("Authorization: Bearer {}", up.api_key));
    }
    if !up.model.is_empty() {
        lines.push(format!("X-Dictation-Model: {}", up.model));
    }
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

pub(crate) async fn connect_upstream(parsed: &ParsedUrl) -> Result<Box<dyn IoStream>, String> {
    let host = parsed.host.clone();
    let port = parsed.port;
    let label = format!("{host}:{port}");
    let https = parsed.scheme == "https";
    let work = async move {
        let tcp = TcpStream::connect((host.as_str(), port)).await;
        let tcp = tcp.map_err(|e| format!("连接 {host}:{port} 失败：{e}"))?;
        tcp.set_nodelay(true)
            .map_err(|e| format!("设置 TCP_NODELAY 失败：{e}"))?;
        if https {
            let connector = upstream::tls_connector()?;
            let server_name = ServerName::try_from(host.clone())
                .map_err(|e| format!("TLS server name 非法：{e}"))?;
            let stream = connector
                .connect(server_name, tcp)
                .await
                .map_err(|e| format!("TLS 握手失败：{e}"))?;
            Ok(Box::new(stream) as Box<dyn IoStream>)
        } else {
            Ok(Box::new(tcp) as Box<dyn IoStream>)
        }
    };
    tokio::time::timeout(CONNECT_TIMEOUT, work)
        .await
        .map_err(|_| format!("连接 {label} 超时"))?
}

pub(crate) async fn write_handshake(
    stream: &mut dyn IoStream,
    handshake: &str,
) -> Result<(), HandlerError> {
    let fail =
        |e: std::io::Error| HandlerError::upstream(format!("dictation 上游握手写入失败：{e}"));
    stream.write_all(handshake.as_bytes()).await.map_err(fail)?;
    stream.flush().await.map_err(fail)?;
    Ok(())
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn read_handshake_head(stream: &mut dyn IoStream) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(pos) = find_head_end(&buf) {
            let leftover = buf[pos + 4..].to_vec();
            buf.truncate(pos);
            return Ok((buf, leftover));
        }
        if buf.len() >= MAX_HANDSHAKE_BYTES {
            return Err(format!("握手响应头超过 {MAX_HANDSHAKE_BYTES} 字节上限"));
        }
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("读取握手响应失败：{e}"))?;
        if n == 0 {
            return Err("上游在握手响应头完整前关闭连接".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn parse_head(head: &[u8]) -> Result<(u16, Vec<(String, String)>), String> {
    let text = std::str::from_utf8(head).map_err(|e| format!("上游响应头不是 UTF-8：{e}"))?;
    let mut lines = text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "上游响应缺少状态行".to_string())?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("上游状态行非法：{status_line}"))?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    Ok((status, headers))
}

pub(crate) async fn perform_handshake(
    stream: &mut dyn IoStream,
) -> Result<HandshakeOutcome, String> {
    let (head, leftover) = read_handshake_head(stream).await?;
    let (status, headers) = parse_head(&head)?;
    if status == 101 {
        let accept = header_value(&headers, "sec-websocket-accept")
            .ok_or_else(|| "101 响应缺少 Sec-WebSocket-Accept".to_string())?
            .to_string();
        let protocol = header_value(&headers, "sec-websocket-protocol").map(str::to_string);
        return Ok(HandshakeOutcome::Upgrade {
            accept,
            protocol,
            leftover,
        });
    }
    let mut raw = head;
    raw.extend_from_slice(b"\r\n\r\n");
    raw.extend_from_slice(&leftover);
    loop {
        if raw.len() > MAX_BODY_BYTES {
            return Err("错误响应体过大".to_string());
        }
        if response_complete(&raw) {
            break;
        }
        let mut chunk = [0u8; 8192];
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("读取错误响应失败：{e}"))?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let resp = parse_http_response(&raw)?;
    let content_type = header_value(&resp.headers, "content-type")
        .unwrap_or("application/json")
        .to_string();
    Ok(HandshakeOutcome::Passthrough {
        status: resp.status,
        content_type,
        body: resp.body,
    })
}

// ---- 最小 RFC6455 帧编解码 ----

/// 读到的一条完整消息（文本/二进制分片已拼好；控制帧原样交给调用方）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
    Close,
    Ping(Vec<u8>),
    Pong(Vec<u8>),
}

/// 帧读取器：先消费握手 leftover，再按需从底层流读；支持分片与掩码。
/// 已读但未成帧的原始字节全部留在 `buf`，`read_message` 被 `select!` 取消也不丢字节。
pub(crate) struct FrameStream {
    buf: Vec<u8>,
    active: Option<(u8, Vec<u8>)>,
}

struct RawFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

impl FrameStream {
    pub(crate) fn new(leftover: Vec<u8>) -> Self {
        Self {
            buf: leftover,
            active: None,
        }
    }

    /// 从 `buf` 尝试解析一条完整帧：字节不足返回 `None`（不消费），非法帧返回 `Err`。
    fn parse_frame(&mut self) -> Result<Option<RawFrame>, String> {
        let buf = &self.buf;
        if buf.len() < 2 {
            return Ok(None);
        }
        let fin = buf[0] & 0x80 != 0;
        if buf[0] & 0x70 != 0 {
            return Err("WebSocket 帧带未支持的 RSV 位".to_string());
        }
        let opcode = buf[0] & 0x0F;
        let masked = buf[1] & 0x80 != 0;
        let mut len = u64::from(buf[1] & 0x7F);
        let mut offset = 2;
        if len == 126 {
            if buf.len() < offset + 2 {
                return Ok(None);
            }
            len = u64::from(u16::from_be_bytes([buf[offset], buf[offset + 1]]));
            offset += 2;
        } else if len == 127 {
            if buf.len() < offset + 8 {
                return Ok(None);
            }
            let mut ext = [0u8; 8];
            ext.copy_from_slice(&buf[offset..offset + 8]);
            len = u64::from_be_bytes(ext);
            offset += 8;
        }
        if len > MAX_WS_PAYLOAD as u64 {
            return Err(format!(
                "WebSocket 帧载荷 {len} 字节超过上限 {MAX_WS_PAYLOAD}"
            ));
        }
        if opcode >= 0x8 && (!fin || len > 125) {
            return Err("WebSocket 控制帧非法（分片或载荷超过 125 字节）".to_string());
        }
        let mask = if masked {
            if buf.len() < offset + 4 {
                return Ok(None);
            }
            let key = [
                buf[offset],
                buf[offset + 1],
                buf[offset + 2],
                buf[offset + 3],
            ];
            offset += 4;
            Some(key)
        } else {
            None
        };
        let end = offset + len as usize;
        if buf.len() < end {
            return Ok(None);
        }
        let mut payload = buf[offset..end].to_vec();
        if let Some(mask) = mask {
            for (i, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[i % 4];
            }
        }
        self.buf.drain(..end);
        Ok(Some(RawFrame {
            fin,
            opcode,
            payload,
        }))
    }

    /// 增量读帧：先解析 `buf`；不足时用取消安全的 `read` 追加，直到成帧或帧边界 EOF。
    async fn read_raw(&mut self, stream: &mut dyn IoStream) -> Result<Option<RawFrame>, String> {
        loop {
            if let Some(frame) = self.parse_frame()? {
                return Ok(Some(frame));
            }
            let mut chunk = [0u8; 4096];
            let n = match stream.read(&mut chunk).await {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("读取 WebSocket 帧失败：{e}")),
            };
            if n == 0 {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                return Err("WebSocket 帧中途断开".to_string());
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

fn message_from(opcode: u8, payload: Vec<u8>) -> WsMessage {
    if opcode == WS_OP_TEXT {
        WsMessage::Text(String::from_utf8_lossy(&payload).into_owned())
    } else {
        WsMessage::Binary(payload)
    }
}

/// 读一条完整消息（拼好 continuation 分片，控制帧可插在分片之间）；帧边界 EOF 返回 `Ok(None)`。
pub(crate) async fn read_message(
    reader: &mut FrameStream,
    stream: &mut dyn IoStream,
) -> Result<Option<WsMessage>, String> {
    loop {
        let Some(frame) = reader.read_raw(stream).await? else {
            if reader.active.is_some() {
                return Err("WebSocket 分片消息未结束连接即关闭".to_string());
            }
            return Ok(None);
        };
        match frame.opcode {
            WS_OP_CLOSE => return Ok(Some(WsMessage::Close)),
            WS_OP_PING => return Ok(Some(WsMessage::Ping(frame.payload))),
            WS_OP_PONG => return Ok(Some(WsMessage::Pong(frame.payload))),
            WS_OP_TEXT | WS_OP_BINARY => {
                if reader.active.is_some() {
                    return Err("WebSocket 分片消息未结束又收到新数据帧".to_string());
                }
                if frame.fin {
                    return Ok(Some(message_from(frame.opcode, frame.payload)));
                }
                reader.active = Some((frame.opcode, frame.payload));
            }
            WS_OP_CONTINUATION => {
                let Some((opcode, mut data)) = reader.active.take() else {
                    return Err("WebSocket continuation 帧缺少起始帧".to_string());
                };
                if data.len() + frame.payload.len() > MAX_WS_PAYLOAD {
                    return Err(format!("WebSocket 分片消息超过上限 {MAX_WS_PAYLOAD}"));
                }
                data.extend_from_slice(&frame.payload);
                if frame.fin {
                    return Ok(Some(message_from(opcode, data)));
                }
                reader.active = Some((opcode, data));
            }
            other => return Err(format!("不支持的 WebSocket opcode：0x{other:x}")),
        }
    }
}

/// 写一个完整帧；`mask=true` 用于发往上游（客户端角色），`mask=false` 用于回客户端（服务端角色）。
pub(crate) async fn write_frame(
    stream: &mut dyn IoStream,
    opcode: u8,
    payload: &[u8],
    mask: bool,
) -> Result<(), String> {
    let mut header = Vec::with_capacity(14);
    header.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    let mask_bit = if mask { 0x80 } else { 0 };
    if len < 126 {
        header.push(mask_bit | len as u8);
    } else if len <= u16::MAX as usize {
        header.push(mask_bit | 126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(mask_bit | 127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let fail = |e: std::io::Error| format!("写入 WebSocket 帧失败：{e}");
    if mask {
        let key = random_bytes(4);
        header.extend_from_slice(&key);
        let mut masked = payload.to_vec();
        for (i, byte) in masked.iter_mut().enumerate() {
            *byte ^= key[i % 4];
        }
        stream.write_all(&header).await.map_err(fail)?;
        stream.write_all(&masked).await.map_err(fail)?;
    } else {
        stream.write_all(&header).await.map_err(fail)?;
        stream.write_all(payload).await.map_err(fail)?;
    }
    stream.flush().await.map_err(fail)?;
    Ok(())
}

pub(crate) async fn write_text(
    stream: &mut dyn IoStream,
    text: &str,
    mask: bool,
) -> Result<(), String> {
    write_frame(stream, WS_OP_TEXT, text.as_bytes(), mask).await
}

pub(crate) async fn write_close(stream: &mut dyn IoStream, mask: bool) -> Result<(), String> {
    write_frame(stream, WS_OP_CLOSE, &[], mask).await
}

#[cfg(test)]
#[path = "ws_client_tests.rs"]
mod tests;
