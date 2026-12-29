//! 最小 admin API HTTP/1.1 客户端（明文、回环），只依赖 `std::net::TcpStream`。
//!
//! 支持 `Content-Length`、`Transfer-Encoding: chunked` 与连接关闭（EOF）三种正文定界；
//! 响应解析是纯函数，便于单元测试。

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use codexs_core::config::CodexsConfig;
use serde_json::Value;

use crate::{AdminCmd, CtlError, CtlResult};

/// 响应体大小上限（防止异常响应拖垮内存）。
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("连接 admin {addr} 失败：{source}")]
    Connect {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("写入 admin 请求 {path} 失败：{source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("读取 admin 响应失败：{source}")]
    Read {
        #[source]
        source: std::io::Error,
    },
    #[error("admin 响应不完整或无法解析：{0}")]
    Parse(String),
}

pub struct AdminClient {
    addr: SocketAddr,
    timeout: Duration,
}

impl AdminClient {
    pub fn new(addr: SocketAddr) -> Self {
        Self {
            addr,
            timeout: Duration::from_secs(3),
        }
    }

    pub fn with_timeout(addr: SocketAddr, timeout: Duration) -> Self {
        Self { addr, timeout }
    }

    pub fn get(&self, path: &str) -> Result<AdminResponse, AdminError> {
        self.request("GET", path)
    }

    pub fn post(&self, path: &str) -> Result<AdminResponse, AdminError> {
        self.request("POST", path)
    }

    fn request(&self, method: &str, path: &str) -> Result<AdminResponse, AdminError> {
        let mut stream =
            TcpStream::connect_timeout(&self.addr, self.timeout).map_err(|source| {
                AdminError::Connect {
                    addr: self.addr,
                    source,
                }
            })?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|source| AdminError::Read { source })?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|source| AdminError::Write {
                path: path.to_string(),
                source,
            })?;
        let host = format_host(self.addr);
        let extra = if method == "POST" {
            "Content-Length: 0\r\n"
        } else {
            ""
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAccept: application/json\r\nConnection: close\r\n{extra}\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|source| AdminError::Write {
                path: path.to_string(),
                source,
            })?;
        stream.flush().map_err(|source| AdminError::Write {
            path: path.to_string(),
            source,
        })?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => return parse_complete(&buf, true),
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(resp) = try_parse(&buf, false)? {
                        return Ok(resp);
                    }
                    if buf.len() > MAX_RESPONSE_BYTES {
                        return Err(AdminError::Parse(format!(
                            "响应超过上限 {MAX_RESPONSE_BYTES} 字节"
                        )));
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if buf.is_empty() {
                        return Err(AdminError::Read { source: e });
                    }
                    return parse_complete(&buf, true);
                }
                Err(e) => return Err(AdminError::Read { source: e }),
            }
        }
    }
}

fn format_host(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V4(v4) => format!("{}:{}", v4.ip(), v4.port()),
        SocketAddr::V6(v6) => format!("[{}]:{}", v6.ip(), v6.port()),
    }
}

fn parse_complete(raw: &[u8], eof: bool) -> Result<AdminResponse, AdminError> {
    match try_parse(raw, eof)? {
        Some(resp) => Ok(resp),
        None => Err(AdminError::Parse(
            "响应不完整（缺头部结束标记或正文长度不足）".to_string(),
        )),
    }
}

fn try_parse(raw: &[u8], eof: bool) -> Result<Option<AdminResponse>, AdminError> {
    let Some(head_end) = find_subsequence(raw, b"\r\n\r\n") else {
        return Ok(None);
    };
    let head = String::from_utf8_lossy(&raw[..head_end]);
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| AdminError::Parse("缺少状态行".to_string()))?;
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/") {
        return Err(AdminError::Parse(format!(
            "状态行不是 HTTP 响应：{status_line:?}"
        )));
    }
    let code_text = parts
        .next()
        .ok_or_else(|| AdminError::Parse(format!("状态行缺状态码：{status_line:?}")))?;
    let status: u16 = code_text
        .parse()
        .map_err(|_| AdminError::Parse(format!("状态码不是数字：{code_text:?}")))?;
    if !(100..=599).contains(&status) {
        return Err(AdminError::Parse(format!("状态码越界：{status}")));
    }
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(AdminError::Parse(format!("响应头格式错误：{line:?}")));
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name == "content-length" {
            let n: usize = value
                .parse()
                .map_err(|_| AdminError::Parse(format!("Content-Length 非法：{value:?}")))?;
            content_length = Some(n);
        } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        }
    }
    let body_bytes = &raw[head_end + 4..];
    let body = if chunked {
        match decode_chunked(body_bytes)? {
            Some(bytes) => bytes,
            None => {
                if eof {
                    return Err(AdminError::Parse("chunked 响应未正常结束".to_string()));
                }
                return Ok(None);
            }
        }
    } else if let Some(len) = content_length {
        if body_bytes.len() < len {
            if eof {
                return Err(AdminError::Parse(format!(
                    "正文长度不足：需要 {len}，实际 {}",
                    body_bytes.len()
                )));
            }
            return Ok(None);
        }
        body_bytes[..len].to_vec()
    } else {
        if !eof {
            return Ok(None);
        }
        body_bytes.to_vec()
    };
    Ok(Some(AdminResponse {
        status,
        body: String::from_utf8_lossy(&body).into_owned(),
    }))
}

fn decode_chunked(mut data: &[u8]) -> Result<Option<Vec<u8>>, AdminError> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = find_subsequence(data, b"\r\n") else {
            return Ok(None);
        };
        let size_line = std::str::from_utf8(&data[..pos])
            .map_err(|_| AdminError::Parse("chunk 长度行不是 UTF-8".to_string()))?;
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| AdminError::Parse(format!("chunk 长度非法：{size_text:?}")))?;
        let rest = &data[pos + 2..];
        if size == 0 {
            // 空块之后：无 trailer 是 "\r\n"；有 trailer 则以 "\r\n\r\n" 结束。
            if rest.starts_with(b"\r\n") || find_subsequence(rest, b"\r\n\r\n").is_some() {
                return Ok(Some(out));
            }
            return Ok(None);
        }
        if rest.len() < size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&rest[..size]);
        if &rest[size..size + 2] != b"\r\n" {
            return Err(AdminError::Parse("chunk 数据后缺少 CRLF".to_string()));
        }
        data = &rest[size + 2..];
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub fn cmd_admin(cfg: &CodexsConfig, cmd: AdminCmd) -> CtlResult<u8> {
    let client = AdminClient::new(cfg.admin_addr()?);
    let path = match cmd {
        AdminCmd::Health => "/health".to_string(),
        AdminCmd::Routes => "/routes".to_string(),
        AdminCmd::Requests { limit } => match limit {
            Some(n) => format!("/requests?limit={n}"),
            None => "/requests".to_string(),
        },
        AdminCmd::Unmodeled => "/unmodeled".to_string(),
        AdminCmd::Stats => "/stats".to_string(),
    };
    let resp = client
        .get(&path)
        .map_err(|e| CtlError::failed(format!("admin GET {path} 失败：{e}")))?;
    if (200..300).contains(&resp.status) {
        print_json_or_raw(&resp.body);
        Ok(0)
    } else {
        eprintln!(
            "admin GET {path} 返回 HTTP {}：{}",
            resp.status,
            resp.body.trim()
        );
        Ok(1)
    }
}

pub fn print_json_or_raw(body: &str) {
    let text = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or_else(|| body.trim_end().to_string());
    println!("{text}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_content_length_response() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let resp = parse_complete(raw, false).expect("应能解析");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "{\"ok\":true}");
    }

    #[test]
    fn parses_chunked_response() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"ok\r\n7\r\n\":true}\r\n0\r\n\r\n";
        let resp = parse_complete(raw, false).expect("应能解析 chunked");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "{\"ok\":true}");
    }

    #[test]
    fn chunked_incomplete_waits_for_more() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"ok\r\n";
        assert!(try_parse(raw, false).expect("未完成不应报错").is_none());
        let eof_err = parse_complete(raw, true).expect_err("截断的 chunked 应报错");
        assert!(matches!(eof_err, AdminError::Parse(_)));
    }

    #[test]
    fn content_length_needs_full_body_unless_eof() {
        let partial = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n12345";
        assert!(try_parse(partial, false).expect("未完成不应报错").is_none());
        assert!(parse_complete(partial, true).is_err());
        let no_length = b"HTTP/1.1 200 OK\r\n\r\nabc";
        assert!(
            try_parse(no_length, false)
                .expect("无长度需等 EOF")
                .is_none()
        );
        let resp = parse_complete(no_length, true).expect("EOF 后应能解析");
        assert_eq!(resp.body, "abc");
    }

    #[test]
    fn rejects_bad_status_line_and_status_code() {
        let bad = b"NOTHTTP 200 OK\r\n\r\n";
        assert!(matches!(
            parse_complete(bad, true),
            Err(AdminError::Parse(_))
        ));
        let bad_code = b"HTTP/1.1 abc OK\r\n\r\n";
        assert!(matches!(
            parse_complete(bad_code, true),
            Err(AdminError::Parse(_))
        ));
        let out_of_range = b"HTTP/1.1 999 Weird\r\n\r\n";
        assert!(matches!(
            parse_complete(out_of_range, true),
            Err(AdminError::Parse(_))
        ));
        let bad_header = b"HTTP/1.1 200 OK\r\nBrokenHeader\r\n\r\n";
        assert!(matches!(
            parse_complete(bad_header, true),
            Err(AdminError::Parse(_))
        ));
    }

    #[test]
    fn client_get_and_post_over_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("应能监听回环临时端口");
        let addr = listener.local_addr().expect("应有本地地址");
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("应能接受连接");
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).expect("应能读取请求");
                requests.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let body = r#"{"ok":true}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).expect("应能写响应");
            }
            requests
        });
        let client = AdminClient::with_timeout(addr, Duration::from_secs(2));
        let get_resp = client.get("/health").expect("GET 应成功");
        assert_eq!(get_resp.status, 200);
        assert_eq!(get_resp.body, r#"{"ok":true}"#);
        let post_resp = client.post("/shutdown").expect("POST 应成功");
        assert_eq!(post_resp.status, 200);
        let requests = handle.join().expect("测试线程应正常结束");
        assert!(requests[0].starts_with("GET /health HTTP/1.1\r\n"));
        assert!(requests[0].contains("Host: 127.0.0.1:"));
        assert!(requests[0].contains("Connection: close\r\n"));
        assert!(requests[1].starts_with("POST /shutdown HTTP/1.1\r\n"));
        assert!(requests[1].contains("Content-Length: 0\r\n"));
    }
}
