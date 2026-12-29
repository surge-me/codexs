//! Skydive 数据通道事件编解码：客户端→服务端解析、服务端→客户端构造。
//!
//! 规格依据：`docs/specs/skydive-protocol.md` §4。单个通道事件上限 65,536 字节；
//! 所有构造器都保证输出不超过该上限（超限时截断或丢弃尾部内容，见各函数注释）。

use serde_json::{Map, Value, json};

use crate::skydive::guardian::MAX_EXPLANATION_CHARS;

/// 数据通道单事件最大字节数（客户端硬限制，规格 §4.1）。
pub const MAX_EVENT_BYTES: usize = 65_536;

/// 客户端→服务端事件（已解析）。
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    InputTextAppend {
        event_id: Option<String>,
        text: String,
        source: Option<String>,
    },
    InputAppend {
        event_id: Option<String>,
        input: Value,
    },
    CommandResults {
        event_id: Option<String>,
        results: Vec<CommandResult>,
    },
    SessionClose {
        event_id: Option<String>,
    },
    AudioClear,
    ToolResultSubmit {
        call_id: String,
        status: String,
        output: Option<String>,
    },
    TelemetryReport {
        records: Vec<Value>,
    },
    /// 客户端上报错误：`{type:"client.error", code?, command_id?, message?, …}`（字段均可缺）。
    ClientError {
        code: Option<String>,
        command_id: Option<String>,
        message: Option<String>,
    },
    Other {
        kind: String,
    },
}

/// `computer.command.results` 的单个结果元素。
#[derive(Debug, Clone, PartialEq)]
pub struct CommandResult {
    pub command_id: String,
    pub status: String,
    pub code: Option<String>,
    pub timestamp: Option<f64>,
    pub output: Option<Value>,
}

/// 事件解析失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    InvalidJson,
    InvalidEvent(String),
}

fn invalid(message: impl Into<String>) -> ParseError {
    ParseError::InvalidEvent(message.into())
}

/// 事件 `type` 合法性：字母数字与 `-._`，非空且 ≤80 字符（规格 §4.1）。
fn valid_event_type(kind: &str) -> bool {
    !kind.is_empty()
        && kind.chars().count() <= 80
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn optional_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, ParseError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid(format!("field `{key}` must be a string"))),
    }
}

fn required_string(map: &Map<String, Value>, key: &str) -> Result<String, ParseError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| invalid(format!("missing string field `{key}`")))
}

fn parse_command_result(value: &Value) -> Result<CommandResult, ParseError> {
    let Some(map) = value.as_object() else {
        return Err(invalid("command result must be an object"));
    };
    let command_id = required_string(map, "command_id")?;
    let status = required_string(map, "status")?;
    let code = optional_string(map, "code")?;
    let timestamp = match map.get("timestamp") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_f64()
                .ok_or_else(|| invalid("field `timestamp` must be a number"))?,
        ),
    };
    let output = match map.get("output") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.clone()),
    };
    Ok(CommandResult {
        command_id,
        status,
        code,
        timestamp,
        output,
    })
}

/// 解析一条客户端→服务端事件文本（单行 JSON）。
///
/// 先按 UTF-8 字节长度判定 `TooLarge`（>65,536），再解析 JSON；顶层须为对象且含
/// 合法标识符 `type`。已知 type 结构不符返回 `InvalidEvent`，未知合法 type 归入
/// `Other { kind }`（不报错）。
pub fn parse_client_event(text: &str) -> Result<ClientEvent, ParseError> {
    if text.len() > MAX_EVENT_BYTES {
        return Err(ParseError::TooLarge);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| ParseError::InvalidJson)?;
    let Some(map) = value.as_object() else {
        return Err(invalid("event must be a JSON object"));
    };
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("missing string field `type`"))?;
    if !valid_event_type(kind) {
        return Err(invalid(format!("invalid event type: {kind:?}")));
    }
    match kind {
        "input.text.append" => {
            let event_id = optional_string(map, "event_id")?;
            let text = required_string(map, "text")?;
            let source = optional_string(map, "source")?;
            Ok(ClientEvent::InputTextAppend {
                event_id,
                text,
                source,
            })
        }
        "input.append" => {
            let event_id = optional_string(map, "event_id")?;
            let input = map
                .get("input")
                .filter(|value| !value.is_null())
                .cloned()
                .ok_or_else(|| invalid("missing field `input`"))?;
            Ok(ClientEvent::InputAppend { event_id, input })
        }
        "computer.command.results" => {
            let event_id = optional_string(map, "event_id")?;
            let raw = map
                .get("results")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("field `results` must be an array"))?;
            let mut results = Vec::with_capacity(raw.len());
            for item in raw {
                results.push(parse_command_result(item)?);
            }
            Ok(ClientEvent::CommandResults { event_id, results })
        }
        "session.close" => {
            let event_id = optional_string(map, "event_id")?;
            Ok(ClientEvent::SessionClose { event_id })
        }
        "audio_clear" => Ok(ClientEvent::AudioClear),
        "tool.result.submit" => {
            let _event_id = optional_string(map, "event_id")?;
            let call_id = required_string(map, "call_id")?;
            let status = required_string(map, "status")?;
            let output = optional_string(map, "output")?;
            Ok(ClientEvent::ToolResultSubmit {
                call_id,
                status,
                output,
            })
        }
        "telemetry.report" => {
            let _event_id = optional_string(map, "event_id")?;
            let raw = map
                .get("records")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("field `records` must be an array"))?;
            if let Some(bad) = raw.iter().find(|item| !item.is_object()) {
                return Err(invalid(format!(
                    "telemetry record must be an object: {bad}"
                )));
            }
            Ok(ClientEvent::TelemetryReport {
                records: raw.clone(),
            })
        }
        "client.error" => {
            // 客户端上报错误（字段名来自补证，均按可选处理：非字符串视为缺省，不因此丢弃事件）。
            let text_field = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_string);
            Ok(ClientEvent::ClientError {
                code: text_field("code"),
                command_id: text_field("command_id"),
                message: text_field("message"),
            })
        }
        _ => Ok(ClientEvent::Other {
            kind: kind.to_string(),
        }),
    }
}

fn max_string_len(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len(),
        Value::Array(items) => items.iter().map(max_string_len).max().unwrap_or(0),
        Value::Object(map) => map.values().map(max_string_len).max().unwrap_or(0),
        _ => 0,
    }
}

fn shrink_first_with_len(value: &mut Value, target: usize) -> bool {
    match value {
        Value::String(text) if text.len() == target => {
            let mut cut = target / 2;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            true
        }
        Value::Array(items) => items
            .iter_mut()
            .any(|item| shrink_first_with_len(item, target)),
        Value::Object(map) => map
            .values_mut()
            .any(|item| shrink_first_with_len(item, target)),
        _ => false,
    }
}

/// 把最长的字符串值减半（按 UTF-8 字符边界），直到序列化结果 ≤ 上限。
fn shrink_longest_string(value: &mut Value) -> bool {
    let longest = max_string_len(value);
    if longest == 0 {
        return false;
    }
    shrink_first_with_len(value, longest)
}

/// 序列化为单行 JSON，并保证不超过 65,536 字节（超限时逐次截短最长字符串）。
fn serialize_limited(value: &mut Value) -> String {
    let mut text = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    while text.len() > MAX_EVENT_BYTES && shrink_longest_string(value) {
        text = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    }
    text
}

/// `session.created.session.window_index` 的取值：假后端不区分窗口，固定 0。
///
/// 客户端要求该字段存在且 ≥0（缺失或为 null 时报
/// `Skydive did not restore the requested history session.`）。`confirmed`（2026-12-28 frida 实测）
pub const SESSION_WINDOW_INDEX: i64 = 0;

/// 客户端在 offer 里请求恢复的会话信息，`session.created.session` 必须回显。
///
/// 客户端 `sub_14087DD30` 把 `session.created.session` 与 offer 逐项比对（2026-12-28 frida 实测）：
/// - `state_revision` 缺失或与 offer 的 `session.state_snapshot.revision` 不等 →
///   `Skydive did not restore the requested task state revision.`；
/// - `history` 缺失或与 offer 的 `session.history` 不等 →
///   `Skydive did not restore the requested history session.`；
/// - `window_index` 缺失或为负 → 同样报 `Skydive did not restore the requested history session.`。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionRestore {
    /// offer 的 `session.history`（对象，原样回显；offer 未带时为 `None`，不回该键）。
    pub history: Option<Value>,
    /// offer 的 `session.state_snapshot.revision`（offer 未带时为 `None`，不回该键）。
    pub state_revision: Option<i64>,
}

/// `session.created` 回显 `history` 的大小上限（字节）。
///
/// 超过时不回 `history` 整键：`serialize_limited` 只会逐次截短最长字符串，对多键结构化的大对象既可能
/// 把 `id`/`type` 截空，也可能在字符串全缩空后仍超过 [`MAX_EVENT_BYTES`]；真实 `HistoryList` 只有 5 个短字段，
/// 远小于该上限。
pub const MAX_HISTORY_ECHO_BYTES: usize = MAX_EVENT_BYTES / 2;

/// `session.created`：首事件，`session.id` 须与信令 answer 的会话 ID 一致，
/// 并回显 offer 请求的 `state_revision`、`history` 与 `window_index`。
pub fn session_created(session_id: &str, restore: &SessionRestore) -> String {
    let mut session = Map::new();
    session.insert("id".to_string(), json!(session_id));
    if let Some(revision) = restore.state_revision {
        session.insert("state_revision".to_string(), json!(revision));
    }
    if let Some(history) = &restore.history
        && serde_json::to_string(history).is_ok_and(|text| text.len() <= MAX_HISTORY_ECHO_BYTES)
    {
        session.insert("history".to_string(), history.clone());
    }
    session.insert("window_index".to_string(), json!(SESSION_WINDOW_INDEX));
    let mut value = json!({"type": "session.created", "session": Value::Object(session)});
    serialize_limited(&mut value)
}

/// `session.closed`：服务端关闭会话；reason 取 `client_closed`/`expired`/`protocol_error`/`server_closed`。
pub fn session_closed(reason: &str) -> String {
    let mut value = json!({"type": "session.closed", "reason": reason});
    serialize_limited(&mut value)
}

/// `input.accepted`：输入回执，`delivery` 固定 `"inference_transport"`。
pub fn input_accepted(client_event_id: &str, submission_id: Option<&str>) -> String {
    let mut object = Map::new();
    object.insert("type".to_string(), json!("input.accepted"));
    object.insert("delivery".to_string(), json!("inference_transport"));
    object.insert("client_event_id".to_string(), json!(client_event_id));
    if let Some(submission_id) = submission_id {
        object.insert("submission_id".to_string(), json!(submission_id));
    }
    serialize_limited(&mut Value::Object(object))
}

/// `computer.safety.started`：Guardian 检查开始。
pub fn safety_started(check_id: &str) -> String {
    let mut value = json!({"type": "computer.safety.started", "check_id": check_id});
    serialize_limited(&mut value)
}

/// `computer.safety.finished`：Guardian 检查结束。
///
/// `explanation` 仅在 `outcome == "blocked"` 时输出，并按 `chars()` 截断到 512 字符
/// （客户端对 ≥513 字符的 explanation 会丢弃）。
pub fn safety_finished(check_id: &str, outcome: &str, explanation: Option<&str>) -> String {
    let mut object = Map::new();
    object.insert("type".to_string(), json!("computer.safety.finished"));
    object.insert("check_id".to_string(), json!(check_id));
    object.insert("outcome".to_string(), json!(outcome));
    if outcome == "blocked" {
        if let Some(explanation) = explanation {
            let clipped: String = explanation.chars().take(MAX_EXPLANATION_CHARS).collect();
            object.insert("explanation".to_string(), json!(clipped));
        }
    }
    serialize_limited(&mut Value::Object(object))
}

/// `error`：服务端错误事件。
pub fn error_event(code: &str, message: &str) -> String {
    let mut value = json!({
        "type": "error",
        "error": {"code": code, "message": message},
    });
    serialize_limited(&mut value)
}

/// `computer.commands`：命令批次。
///
/// 超限策略：从尾部逐个丢弃 `updates` 直到序列化结果 ≤65,536 字节（最坏只剩空
/// `updates` 数组，`batch_seq` 保留）；保证返回合法单行 JSON。
pub fn commands(batch_seq: u64, updates: &[Value]) -> String {
    let mut kept: Vec<Value> = updates.to_vec();
    loop {
        let mut map = Map::new();
        map.insert("type".to_string(), json!("computer.commands"));
        map.insert("batch_seq".to_string(), json!(batch_seq));
        map.insert("updates".to_string(), Value::Array(kept.clone()));
        let text = serde_json::to_string(&Value::Object(map)).unwrap_or_else(|_| "{}".to_string());
        if text.len() <= MAX_EVENT_BYTES || kept.is_empty() {
            return text;
        }
        kept.pop();
    }
}

/// `computer.inspect.started`：inspect 计时（时间戳字段名按客户端事件键 `input_video_capture_ntp_ms`）。
pub fn inspect_started(input_video_capture_ntp_ms: f64) -> String {
    let mut value = json!({
        "type": "computer.inspect.started",
        "input_video_capture_ntp_ms": input_video_capture_ntp_ms,
    });
    serialize_limited(&mut value)
}

/// `computer.label.updated`：更新屏幕元素标签；`title` 缺省时不输出该键。
pub fn label_updated(label_id: &str, title: Option<&str>) -> String {
    let mut object = Map::new();
    object.insert("type".to_string(), json!("computer.label.updated"));
    object.insert("label_id".to_string(), json!(label_id));
    if let Some(title) = title {
        object.insert("title".to_string(), json!(title));
    }
    serialize_limited(&mut Value::Object(object))
}

/// `telemetry.frame`：帧遥测。
pub fn frame_telemetry(frame_id: &str, observed_at_ntp_ms: f64) -> String {
    let mut value = json!({
        "type": "telemetry.frame",
        "frame_id": frame_id,
        "observed_at_ntp_ms": observed_at_ntp_ms,
    });
    serialize_limited(&mut value)
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
