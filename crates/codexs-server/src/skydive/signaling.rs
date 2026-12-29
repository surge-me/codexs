//! Skydive 信令处理：`POST /realtime/sd` 的原生实现（校验 offer、生成会话 ID、
//! 建 WebRTC 连接并返回 201 answer，后台启动会话任务）。
//!
//! 规格依据：`docs/specs/skydive-protocol.md` §2（体 ≤10 MiB、201 ≤1 MiB、
//! `input` ≤8 条且总长 ≤2048）。

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use codexs_core::skydive_config::SkydiveConfig;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

use crate::skydive::events::SessionRestore;
use crate::skydive::session::{self, SessionConfig};
use crate::skydive::transport;
use crate::state::{HandlerCtx, HandlerError, HandlerResponse, LogSink};

/// 请求体上限 10 MiB（规格 §2.4）。
pub const MAX_OFFER_BYTES: usize = 10 * 1024 * 1024;
/// `session` 对象序列化上限 8 MiB（规格 §2.4）。
pub const MAX_SESSION_BYTES: usize = 8 * 1024 * 1024;
/// `session.state_snapshot` 序列化上限 7 MiB（规格 §2.4）。
pub const MAX_SNAPSHOT_BYTES: usize = 7 * 1024 * 1024;
/// `session.input` 最多 8 条。
pub const MAX_INPUT_ITEMS: usize = 8;
/// `session.input` 单条文本上限 2048 字节。
pub const MAX_INPUT_TEXT_BYTES: usize = 2048;
/// 201 响应头 `OpenAI-Cache-Expires-At` 的有效期（秒）。
///
/// Skydive 客户端在 201 后读取该响应头并按 ISO8601 解析为本地预约（reservation）的过期时间；
/// 头缺失或时间已过时客户端抛 `Missing or expired WebRTC reservation.` 并销毁 PeerConnection。
pub const CACHE_EXPIRES_TTL_SECS: u64 = 300;
/// 201 响应头名（客户端 `value(forHTTPHeaderField:)` 读取）。
pub const CACHE_EXPIRES_HEADER: &str = "OpenAI-Cache-Expires-At";

/// 把 Unix 秒格式化为 ISO8601 UTC（`YYYY-MM-DDTHH:MM:SSZ`，与客户端 `Date.ISO8601FormatStyle` 对齐）。
pub fn iso8601_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs = unix_secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

/// 当前时刻 + [`CACHE_EXPIRES_TTL_SECS`] 的 ISO8601 UTC 字符串。
pub fn cache_expires_at(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso8601_utc(secs.saturating_add(CACHE_EXPIRES_TTL_SECS))
}

fn json_error(status: u16, message: &str) -> HandlerResponse {
    let body = serde_json::to_vec(&json!({"error": {"message": message}})).unwrap_or_default();
    HandlerResponse {
        status,
        body: Bytes::from(body),
        content_type: Some("application/json".to_string()),
        cache_control: false,
        extra_headers: Vec::new(),
    }
}

fn bad_request(message: &str) -> Result<HandlerResponse, HandlerError> {
    Ok(json_error(400, message))
}

fn new_session_id() -> Result<String, String> {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 16];
    rng.fill(&mut bytes)
        .map_err(|_| "生成 Skydive 会话 ID 失败".to_string())?;
    let mut id = String::with_capacity(3 + 32);
    id.push_str("sd-");
    for byte in bytes {
        let _ = write!(id, "{byte:02x}");
    }
    Ok(id)
}

/// 解析单条 `input` 的 `content`：对象取 `content.text`；数组取首个
/// `type == "input_text"` 且 `text` 为字符串的项的 `text`（没有则空串）。
///
/// 数组元素必须是对象；元素 `text` 出现且非 null 时必须是字符串（错误串沿用对象形态风格）。
fn input_content_text(content: &Value) -> Result<String, String> {
    match content {
        Value::Object(content) => match content.get("text") {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(text)) => Ok(text.clone()),
            Some(_) => Err("The Skydive session `input` item text must be a string.".to_string()),
        },
        Value::Array(parts) => {
            let mut selected: Option<&str> = None;
            for part in parts {
                let Some(map) = part.as_object() else {
                    return Err(
                        "The Skydive session `input` content item must be an object.".to_string(),
                    );
                };
                let text = match map.get("text") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(text)) => Some(text.as_str()),
                    Some(_) => {
                        return Err(
                            "The Skydive session `input` item text must be a string.".to_string()
                        );
                    }
                };
                if selected.is_none()
                    && map.get("type").and_then(Value::as_str) == Some("input_text")
                    && let Some(text) = text
                {
                    selected = Some(text);
                }
            }
            Ok(selected.unwrap_or("").to_string())
        }
        _ => Err(
            "The Skydive session `input` item content must be an object or an array.".to_string(),
        ),
    }
}

/// 校验 `session.input` 并取首项 `content` 文本作为初始请求。
///
/// `content` 为对象（真机形态）或数组（freefall 形态）均可。
pub fn parse_input(value: Option<&Value>) -> Result<String, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(String::new());
    };
    let Some(items) = value.as_array() else {
        return Err("The Skydive session `input` must be an array.".to_string());
    };
    if items.len() > MAX_INPUT_ITEMS {
        return Err(format!(
            "The Skydive session `input` exceeds {MAX_INPUT_ITEMS} items."
        ));
    }
    let mut initial = String::new();
    for (index, item) in items.iter().enumerate() {
        let Some(map) = item.as_object() else {
            return Err("The Skydive session `input` item must be an object.".to_string());
        };
        let text = match map.get("content") {
            None | Some(Value::Null) => String::new(),
            Some(content) => input_content_text(content)?,
        };
        if text.len() > MAX_INPUT_TEXT_BYTES {
            return Err(format!(
                "The Skydive session `input` item exceeds {MAX_INPUT_TEXT_BYTES} bytes."
            ));
        }
        if index == 0 {
            initial = text;
        }
    }
    Ok(initial)
}

/// 从 offer 的 `session.context` 解析模型坐标空间尺寸（真机形如 `Screen 1024×576, inspect 1504×846.`）。
///
/// 识别 `Screen <宽>×<高>`（乘号也接受 ASCII `x`/`X`）；解析失败时兜底找 freefall 形态
/// `controlling a <宽>x<高>`（同样接受 `x`/`X`/`×`）；缺失、格式不符或数值为 0/超过 16,384 时返回 `None`。
pub fn parse_screen(context: Option<&str>) -> Option<(u32, u32)> {
    let text = context?;
    parse_context_size(text, "Screen ").or_else(|| parse_context_size(text, "controlling a "))
}

/// 从 offer 的 `session.context` 解析 `inspect <宽>×<高>`：客户端自用 inspect 图尺寸（仅日志对照）。
///
/// 真机 `Screen 1024×576, inspect 1504×846.`：inspect 与 Screen 同比例但更大（1504/1024 = 846/576 = 1.46875）。
/// 2026-12-28 真机 `model_request frame_size=1024x576` 实测：native 后端送检的视频帧解码尺寸等于 Screen
/// （1024×576），不等于 inspect；`Frame size` 以解码帧为准，inspect 不参与换算。规则同 [`parse_screen`]。
pub fn parse_inspect(context: Option<&str>) -> Option<(u32, u32)> {
    parse_context_size(context?, "inspect ")
}

fn parse_context_size(text: &str, label: &str) -> Option<(u32, u32)> {
    let start = text.find(label)? + label.len();
    let rest = &text[start..];
    let width_digits = rest.chars().take_while(char::is_ascii_digit).count();
    if width_digits == 0 {
        return None;
    }
    let (width_text, after_width) = rest.split_at(width_digits);
    let after_sep = after_width
        .strip_prefix('×')
        .or_else(|| after_width.strip_prefix('x'))
        .or_else(|| after_width.strip_prefix('X'))?;
    let height_digits = after_sep.chars().take_while(char::is_ascii_digit).count();
    if height_digits == 0 {
        return None;
    }
    let width: u32 = width_text.parse().ok()?;
    let height: u32 = after_sep[..height_digits].parse().ok()?;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return None;
    }
    Some((width, height))
}

/// 诊断：抽取 SDP 的 `a=candidate:` 行摘要（协议/类型/地址:端口），最多 8 条。
///
/// 用于排查 `data_channel_open_timeout` 时 ICE 停在 `Checking` 的原因（客户端与本机候选是否匹配）。
pub fn candidate_summary(sdp: &str) -> String {
    let mut parts = Vec::new();
    for line in sdp.lines() {
        let Some(rest) = line.trim().strip_prefix("a=candidate:") else {
            continue;
        };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() >= 8 {
            parts.push(format!(
                "{}/{} {}:{}",
                fields[2], fields[7], fields[4], fields[5]
            ));
        }
        if parts.len() >= 8 {
            break;
        }
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join(", ")
    }
}

/// 处理原生模式的 Skydive 信令请求。
pub async fn handle(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let cfg = SkydiveConfig::from_services(&ctx.runtime.services).trimmed();
    let problems = cfg.problems();
    if !problems.is_empty() {
        return Err(HandlerError {
            status: 503,
            detail: format!(
                "Skydive 配置不完整（「Codexs 自己处理」模式）：{}",
                problems.join("；")
            ),
        });
    }
    if ctx.body.len() > MAX_OFFER_BYTES {
        return Ok(json_error(
            413,
            "The Skydive offer exceeds the 10 MiB limit.",
        ));
    }
    let value: Value = match serde_json::from_slice(ctx.body) {
        Ok(value) => value,
        Err(_) => return bad_request("The Skydive offer body is not valid JSON."),
    };
    let Some(root) = value.as_object() else {
        return bad_request("The Skydive offer must be a JSON object.");
    };
    let Some(session_value) = root.get("session").and_then(Value::as_object) else {
        return bad_request("The Skydive offer is missing the `session` object.");
    };
    let session_bytes = serde_json::to_vec(session_value)
        .map(|bytes| bytes.len())
        .unwrap_or(0);
    if session_bytes > MAX_SESSION_BYTES {
        return Ok(json_error(
            413,
            "The Skydive session exceeds the 8 MiB limit.",
        ));
    }
    if let Some(snapshot) = session_value.get("state_snapshot") {
        let snapshot_bytes = serde_json::to_vec(snapshot)
            .map(|bytes| bytes.len())
            .unwrap_or(0);
        if snapshot_bytes > MAX_SNAPSHOT_BYTES {
            return bad_request("The Skydive task snapshot exceeds the 7 MiB limit.");
        }
    }
    if session_value.get("type").and_then(Value::as_str) != Some("skydive") {
        return bad_request("Skydive session type must be `skydive`.");
    }
    if !session_value.get("computer").is_some_and(Value::is_object) {
        return bad_request("The Skydive session is missing the `computer` object.");
    }
    let Some(transport_value) = root.get("transport").and_then(Value::as_object) else {
        return bad_request("The Skydive offer is missing the `transport` object.");
    };
    if transport_value.get("type").and_then(Value::as_str) != Some("webrtc") {
        return bad_request("Skydive transport type must be `webrtc`.");
    }
    let Some(sdp) = transport_value
        .get("sdp")
        .and_then(Value::as_str)
        .filter(|sdp| !sdp.is_empty())
    else {
        return bad_request("Skydive transport is missing a non-empty `sdp`.");
    };
    let initial_request = match parse_input(session_value.get("input")) {
        Ok(text) => text,
        Err(message) => return bad_request(&message),
    };
    // `session.created` 必须回显 offer 请求的恢复信息，否则客户端在校验后销毁连接（见 `events::SessionRestore`）。
    let restore = SessionRestore {
        history: session_value
            .get("history")
            .filter(|value| value.is_object())
            .cloned(),
        state_revision: session_value
            .get("state_snapshot")
            .and_then(|snapshot| snapshot.get("revision"))
            .and_then(Value::as_i64),
    };
    // 模型坐标空间尺寸取自 offer 的 `session.context`（真机：`Screen 1024×576, inspect 1504×846.`）；
    // 缺失或解析失败回落默认值，回复文字气泡按该尺寸定位。
    let screen = parse_screen(session_value.get("context").and_then(Value::as_str))
        .unwrap_or(crate::skydive::commands::DEFAULT_SCREEN_SIZE);
    // 客户端自用 inspect 图尺寸（inspect W×H）：只记日志对照，不当作送检帧尺寸（帧尺寸来自解码帧），缺失不影响会话。
    let inspect = parse_inspect(session_value.get("context").and_then(Value::as_str));
    let session_id = match new_session_id() {
        Ok(id) => id,
        Err(detail) => {
            return Err(HandlerError {
                status: 500,
                detail,
            });
        }
    };
    let log = LogSink::open(&ctx.config.log.file, &ctx.config.log.level)
        .ok()
        .map(Arc::new);
    let accepted = match transport::accept_offer(sdp.to_string(), log.clone()).await {
        Ok(accepted) => accepted,
        Err(reason) => {
            return Err(HandlerError {
                status: 500,
                detail: format!("Skydive WebRTC offer 处理失败：{reason}"),
            });
        }
    };
    let answer_sdp = accepted.answer_sdp.clone();
    // 诊断：记录 offer/answer 的 ICE 候选摘要（通道超时停在 ice=Checking 时核对两端候选）。
    session::log_skydive_event(
        log.as_deref(),
        "skydive_v1_event",
        format!(
            "candidates offer=[{}] answer=[{}]",
            candidate_summary(sdp),
            candidate_summary(&answer_sdp)
        ),
    );
    let run_cfg = SessionConfig {
        cfg,
        session_id: session_id.clone(),
        initial_request,
        log,
        restore,
        screen,
        inspect,
    };
    tokio::spawn(session::run(run_cfg, accepted));
    let body = json!({
        "session": {"id": session_id},
        "transport": {"type": "webrtc", "sdp": answer_sdp},
    });
    let bytes = serde_json::to_vec(&body)
        .map_err(|error| HandlerError::internal(format!("编码 Skydive answer 失败：{error}")))?;
    Ok(HandlerResponse {
        status: 201,
        body: Bytes::from(bytes),
        content_type: Some("application/json".to_string()),
        cache_control: false,
        extra_headers: vec![(
            CACHE_EXPIRES_HEADER.to_string(),
            cache_expires_at(SystemTime::now()),
        )],
    })
}
