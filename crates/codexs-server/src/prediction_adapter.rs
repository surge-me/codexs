//! 输入框预测适配：会话 rollout 尾部读取、建议提取与 chat/completions 请求组装。
//!
//! 只读 `ctx.config.client.codex_home`：先查 `state_5.sqlite` 的 `threads.rollout_path`，
//! 失败或缺失再扫 `sessions/` 与 `archived_sessions/`（明文 `.jsonl` 与 `.jsonl.zst`）；
//! 明文文件从尾部按 64KB 块倒读（最多 4MB），zst 文件流式解压但内存只保留解压后尾部
//! ≤4MB 窗口，均不整文件读入。

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use ruzstd::decoding::StreamingDecoder;
use serde_json::{Value, json};

/// 发给上游 chat/completions 的 system 提示语。
pub const SYSTEM_PROMPT: &str = "You predict the next message the user will type in a coding-assistant conversation. \
Read the conversation and reply with ONLY the text of the most likely next user message — one short line, \
in the same language the user writes in, no quotes, no explanation, no prefix.";

/// 倒读块大小。
const TAIL_CHUNK_BYTES: u64 = 64 * 1024;
/// 最多扫描的文件尾部字节数。
const TAIL_SCAN_BYTES: u64 = 4 * 1024 * 1024;
/// 最多带回的历史消息条数。
const MAX_HISTORY_MESSAGES: usize = 6;
/// 单条消息字符上限。
const MAX_MESSAGE_CHARS: usize = 2000;
/// 历史消息总字符上限。
const MAX_TOTAL_CHARS: usize = 8000;
/// 会话目录递归深度上限（`sessions/` 根为 0）。
const MAX_DIR_DEPTH: usize = 6;
/// 单条建议字符上限。
const MAX_SUGGESTION_CHARS: usize = 200;
/// Codex 线程状态库文件名。
const STATE_DB_FILE: &str = "state_5.sqlite";
/// zstd 普通帧魔数（小端读成 u32）。
const ZSTD_FRAME_MAGIC: u32 = 0xFD2F_B528;
/// zstd 可跳过帧魔数掩码（`0x184D2A50..=0x184D2A5F`）。
const ZSTD_SKIPPABLE_MASK: u32 = 0xFFFF_FFF0;
/// zstd 可跳过帧魔数基值。
const ZSTD_SKIPPABLE_MAGIC: u32 = 0x184D_2A50;
/// 解压尾部窗口容量（与 `TAIL_SCAN_BYTES` 一致）。
const TAIL_KEEP_BYTES: usize = TAIL_SCAN_BYTES as usize;

/// 一条历史消息（只保留 user / assistant 两种角色）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// threadId 只允许 `[A-Za-z0-9_-]` 且长度 ≤128（先 trim）。
pub fn valid_thread_id(raw: &str) -> bool {
    let id = raw.trim();
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 按字符边界截断到 `limit` 个字符（不足则原样返回）。
pub fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// 定位会话 rollout 文件：
/// 1. 先只读查 `<codex_home>/state_5.sqlite` 的 `threads.rollout_path`（按 threadId 原值）；
///    相对路径按 codex_home 解析，解析后必须在盘才采用；库缺失/打开/查询失败一律忽略；
/// 2. 回退在 `sessions/` 与 `archived_sessions/` 下递归（深度 ≤6）查找文件名以
///    `-{thread_id}.jsonl` 或 `-{thread_id}.jsonl.zst` 结尾的文件，多个命中取 mtime 最新。
pub fn find_session_file(codex_home: &Path, thread_id: &str) -> Option<PathBuf> {
    if let Some(path) = rollout_path_from_state_db(codex_home, thread_id) {
        return Some(path);
    }
    let lower_id = thread_id.to_ascii_lowercase();
    let suffix_plain = format!("-{lower_id}.jsonl");
    let suffix_zst = format!("-{lower_id}.jsonl.zst");
    let mut best: Option<(PathBuf, SystemTime)> = None;
    for sub in ["sessions", "archived_sessions"] {
        let root = codex_home.join(sub);
        if root.is_dir() {
            scan_dir(&root, &suffix_plain, &suffix_zst, 0, &mut best);
        }
    }
    best.map(|(path, _)| path)
}

/// 从 `state_5.sqlite` 只读查 `threads.rollout_path`；任何错误返回 `None` 由调用方回退扫描。
/// 只读查询遇锁最多等 100ms（失败即回退扫描，不阻塞请求线程数秒）。
fn rollout_path_from_state_db(codex_home: &Path, thread_id: &str) -> Option<PathBuf> {
    let db_path = codex_home.join(STATE_DB_FILE);
    if !db_path.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(100));
    let raw = conn
        .query_row(
            "SELECT rollout_path FROM threads WHERE id = ?1",
            params![thread_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .ok()?
        .flatten()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(raw);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        codex_home.join(candidate)
    };
    if resolved.is_file() {
        return Some(resolved);
    }
    // state 行指向的明文 rollout 已删除时，探测同名 `.jsonl.zst` 兄弟文件。
    let mut sibling = resolved.into_os_string();
    sibling.push(".zst");
    let sibling = PathBuf::from(sibling);
    sibling.is_file().then_some(sibling)
}

fn scan_dir(
    dir: &Path,
    suffix_plain: &str,
    suffix_zst: &str,
    depth: usize,
    best: &mut Option<(PathBuf, SystemTime)>,
) {
    if depth > MAX_DIR_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            scan_dir(&path, suffix_plain, suffix_zst, depth + 1, best);
        } else if file_type.is_file() {
            let name = entry.file_name();
            let name = name.to_string_lossy().to_ascii_lowercase();
            if !name.ends_with(suffix_plain) && !name.ends_with(suffix_zst) {
                continue;
            }
            let mtime = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let newer = match best {
                Some((_, current)) => mtime > *current,
                None => true,
            };
            if newer {
                *best = Some((path, mtime));
            }
        }
    }
}

/// 读取会话文件尾部并返回最后至多 6 条消息（按时间正序、已截断）。
/// `.jsonl` 走倒读；`.jsonl.zst` 流式解压后只保留解压尾部 ≤4 MiB 窗口。
pub fn load_session_messages(path: &Path) -> io::Result<Vec<ChatMessage>> {
    let (window, drop_first) = if is_zst_file(path) {
        read_zst_tail_window(path)?
    } else {
        read_tail_window(path)?
    };
    Ok(parse_rollout_tail(&window, drop_first))
}

fn is_zst_file(path: &Path) -> bool {
    path.file_name()
        .map(|name| {
            name.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".zst")
        })
        .unwrap_or(false)
}

/// 从文件尾部按 64KB 块倒读，最多 `TAIL_SCAN_BYTES`；返回 `(窗口字节, 首行是否不完整)`。
fn read_tail_window(path: &Path) -> std::io::Result<(Vec<u8>, bool)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_SCAN_BYTES);
    let drop_first = if start == 0 {
        false
    } else {
        file.seek(SeekFrom::Start(start - 1))?;
        let mut prev = [0u8; 1];
        file.read_exact(&mut prev)?;
        prev[0] != b'\n'
    };
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut pos = len;
    while pos > start {
        let take = TAIL_CHUNK_BYTES.min(pos - start);
        let chunk_start = pos - take;
        file.seek(SeekFrom::Start(chunk_start))?;
        let mut buf = vec![0u8; take as usize];
        file.read_exact(&mut buf)?;
        chunks.push(buf);
        pos = chunk_start;
    }
    let mut window = Vec::with_capacity((len - start) as usize);
    for chunk in chunks.iter().rev() {
        window.extend_from_slice(chunk);
    }
    Ok((window, drop_first))
}

/// 流式解压 `.jsonl.zst`（支持多帧与可跳过帧），内存只保留解压尾部 ≤4 MiB 窗口；
/// 返回 `(窗口字节, 首行是否不完整)`，语义与 `read_tail_window` 一致。
fn read_zst_tail_window(path: &Path) -> io::Result<(Vec<u8>, bool)> {
    let mut file = File::open(path)?;
    let mut tail = TailWindow::new();
    let mut buf = vec![0u8; TAIL_CHUNK_BYTES as usize];
    let mut saw_any = false;
    loop {
        let mut magic = [0u8; 4];
        let n = read_up_to(&mut file, &mut magic)?;
        if n == 0 {
            if !saw_any {
                return Err(invalid_data("zstd 文件为空（0 字节）"));
            }
            break;
        }
        if n < 4 {
            return Err(invalid_data("zstd 文件尾部不完整（帧头不足 4 字节）"));
        }
        let magic_value = u32::from_le_bytes(magic);
        if magic_value & ZSTD_SKIPPABLE_MASK == ZSTD_SKIPPABLE_MAGIC {
            let mut len_bytes = [0u8; 4];
            file.read_exact(&mut len_bytes)?;
            let len = u64::from(u32::from_le_bytes(len_bytes));
            let copied = io::copy(&mut file.by_ref().take(len), &mut io::sink())?;
            if copied != len {
                return Err(invalid_data("zstd 可跳过帧长度超出文件"));
            }
            saw_any = true;
            continue;
        }
        if magic_value != ZSTD_FRAME_MAGIC {
            return Err(invalid_data(&format!(
                "非 zstd 帧魔数：0x{magic_value:08X}"
            )));
        }
        saw_any = true;
        file.seek(SeekFrom::Current(-4))?;
        let mut decoder = StreamingDecoder::new(&mut file)
            .map_err(|e| invalid_data(&format!("zstd 解压失败：{e}")))?;
        loop {
            let read = decoder
                .read(&mut buf)
                .map_err(|e| invalid_data(&format!("zstd 解压失败：{e}")))?;
            if read == 0 {
                break;
            }
            tail.push(&buf[..read]);
        }
    }
    Ok(tail.finish())
}

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// 流式解压时的定长环形尾部窗口：最多保留最后 `TAIL_KEEP_BYTES` 字节，
/// 并记录窗口前一字节以判断窗口开头是否切在行中间。
struct TailWindow {
    buf: Vec<u8>,
    write: usize,
    len: usize,
    dropped_byte: Option<u8>,
}

impl TailWindow {
    fn new() -> Self {
        Self {
            buf: vec![0u8; TAIL_KEEP_BYTES],
            write: 0,
            len: 0,
            dropped_byte: None,
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let cap = self.buf.len();
        let mut data = chunk;
        if data.len() >= cap {
            let skip = data.len() - cap;
            self.dropped_byte = if skip > 0 {
                Some(data[skip - 1])
            } else if self.len > 0 {
                Some(self.buf[(self.write + cap - 1) % cap])
            } else {
                None
            };
            data = &data[skip..];
            self.buf.copy_from_slice(data);
            self.write = 0;
            self.len = cap;
            return;
        }
        let overflow = (self.len + data.len()).saturating_sub(cap);
        if overflow > 0 {
            let oldest = (self.write + cap - self.len) % cap;
            let last_dropped = (oldest + overflow - 1) % cap;
            self.dropped_byte = Some(self.buf[last_dropped]);
        }
        let first = (cap - self.write).min(data.len());
        self.buf[self.write..self.write + first].copy_from_slice(&data[..first]);
        if first < data.len() {
            self.buf[..data.len() - first].copy_from_slice(&data[first..]);
        }
        self.write = (self.write + data.len()) % cap;
        self.len = (self.len + data.len()).min(cap);
    }

    fn finish(self) -> (Vec<u8>, bool) {
        let cap = self.buf.len();
        let mut out = Vec::with_capacity(self.len);
        if self.len > 0 {
            let start = (self.write + cap - self.len) % cap;
            if start < self.write {
                out.extend_from_slice(&self.buf[start..self.write]);
            } else {
                out.extend_from_slice(&self.buf[start..]);
                out.extend_from_slice(&self.buf[..self.write]);
            }
        }
        let drop_first = self.dropped_byte.is_some_and(|b| b != b'\n');
        (out, drop_first)
    }
}

/// 解析 rollout 尾部窗口：只取 `response_item`/`message` 的 user/assistant 消息，
/// 过滤注入的 user 消息，从尾部倒着取最后 6 条并按时间正序返回；
/// 每条截断到 2000 字符，总长超 8000 字符时从最旧的消息开始丢。
/// `truncated_head` 为真表示窗口开头切在文件中间，首行不完整需丢弃。
pub fn parse_rollout_tail(window: &[u8], truncated_head: bool) -> Vec<ChatMessage> {
    let text = String::from_utf8_lossy(window);
    let mut lines: Vec<&str> = text.lines().collect();
    if truncated_head && !lines.is_empty() {
        lines.remove(0);
    }
    let mut picked: Vec<ChatMessage> = Vec::new();
    for line in lines.iter().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(message) = message_from_line(&value) else {
            continue;
        };
        picked.push(message);
        if picked.len() >= MAX_HISTORY_MESSAGES {
            break;
        }
    }
    picked.reverse();
    let mut messages: Vec<ChatMessage> = picked
        .into_iter()
        .map(|message| ChatMessage {
            role: message.role,
            content: truncate_chars(&message.content, MAX_MESSAGE_CHARS),
        })
        .collect();
    let mut total: usize = messages.iter().map(|m| m.content.chars().count()).sum();
    while total > MAX_TOTAL_CHARS && !messages.is_empty() {
        let dropped = messages.remove(0);
        total -= dropped.content.chars().count();
    }
    messages
}

fn message_from_line(value: &Value) -> Option<ChatMessage> {
    if value.get("type").and_then(Value::as_str) != Some("response_item") {
        return None;
    }
    let payload = value.get("payload")?;
    if payload.get("type").and_then(Value::as_str) != Some("message") {
        return None;
    }
    let role = payload.get("role").and_then(Value::as_str)?;
    if role != "user" && role != "assistant" {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for item in payload.get("content").and_then(Value::as_array)? {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        if kind != "input_text" && kind != "output_text" {
            continue;
        }
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            parts.push(text);
        }
    }
    let content = parts.join("\n");
    if content.trim().is_empty() {
        return None;
    }
    if role == "user" && is_injected_user(&content) {
        return None;
    }
    Some(ChatMessage {
        role: role.to_string(),
        content,
    })
}

/// 注入的 user 消息：trim 后以 `<` 开头，或以三类固定前缀开头的一律跳过。
fn is_injected_user(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with('<')
        || trimmed.starts_with("# AGENTS.md instructions")
        || trimmed.starts_with("Side conversation boundary")
        || trimmed.starts_with("# Response annotations")
}

/// 组装上游 chat/completions 请求体：只发 `model` 与 `messages`（不带 max_tokens / temperature）。
pub fn build_chat_request(model: &str, history: &[ChatMessage]) -> Value {
    let mut messages: Vec<Value> = Vec::with_capacity(history.len() + 1);
    messages.push(json!({"role": "system", "content": SYSTEM_PROMPT}));
    for message in history {
        messages.push(json!({"role": message.role, "content": message.content}));
    }
    json!({"model": model, "messages": messages})
}

/// 从上游 `choices[0].message.content` 提取建议：trim → 第一条非空行 → 去首尾包裹引号 →
/// trim → 按字符截断到 200 字。
pub fn extract_suggestion(content: &str) -> String {
    let mut text = content
        .trim()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    loop {
        let stripped = strip_wrapping_quotes(text);
        if stripped.len() == text.len() {
            break;
        }
        text = stripped.trim();
    }
    truncate_chars(text, MAX_SUGGESTION_CHARS)
}

fn strip_wrapping_quotes(text: &str) -> &str {
    for (open, close) in [("\"", "\""), ("'", "'"), ("“", "”")] {
        if let Some(rest) = text.strip_prefix(open)
            && let Some(inner) = rest.strip_suffix(close)
        {
            return inner;
        }
    }
    text
}

#[cfg(test)]
#[path = "prediction_adapter_tests.rs"]
mod tests;
