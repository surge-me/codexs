//! Skydive `computer.*` 命令校验、更新信封构造与 `batch_seq` 计数器。
//!
//! 规格依据：`docs/specs/skydive-protocol-commands.md` §1–§4。本模块只做纯逻辑，
//! 不执行命令、不发网络请求。

use serde_json::{Map, Value, json};

/// 33 种 `computer.<suffix>` 命令后缀（顺序与客户端静态表一致）。
pub const COMMAND_SUFFIXES: [&str; 33] = [
    "move",
    "click",
    "drag",
    "scroll",
    "press",
    "hold",
    "hotkey",
    "text",
    "sleep",
    "wait",
    "stop",
    "hangup",
    "release",
    "inspect",
    "box",
    "fill",
    "rect",
    "line",
    "platter",
    "circle",
    "arc",
    "polyline",
    "label",
    "canvas",
    "ink",
    "angle",
    "confirm",
    "confirm.cancel",
    "canvas.list",
    "annotations.clear",
    "task.activate",
    "task.dismiss",
    "task.finish",
];

/// `batch_seq` 默认首值：逆向补证确认初值 = 1
/// （`docs/evidence/skydive/2026-12-26-233-implementation-details.md` §1）。
pub const DEFAULT_FIRST_BATCH_SEQ: u64 = 1;

const INK_TOOLS: [&str; 11] = [
    "pen",
    "pen2",
    "pen3",
    "pen4",
    "pen5",
    "pen6",
    "pen7",
    "bg",
    "eraser",
    "selection",
    "text1",
];

const INK_GESTURES: [&str; 10] = [
    "stroke", "hold", "lift", "move", "down", "on", "off", "copy", "cut", "paste",
];

const ERR_ARG: &str = "Invalid Skydive command argument.";
const ERR_POINT: &str = "Invalid Skydive point.";
const ERR_POLYLINE: &str = "Invalid Skydive polyline.";
const ERR_TASK_ID: &str = "Invalid Skydive task ID.";
const ERR_WAIT: &str = "Invalid Skydive wait timestamp.";
const ERR_REVIEW: &str = "Invalid Skydive review target or duration.";
const ERR_LINE_BREAK: &str = "Invalid line break in a Skydive command.";

/// 非空且不含任何空白字符（对应客户端 `Character.isWhitespace` 校验）。
fn non_blank(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_whitespace)
}

fn string<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    map.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ERR_ARG.to_string())
}

fn non_blank_str<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    let text = string(map, key)?;
    if non_blank(text) {
        Ok(text)
    } else {
        Err(ERR_ARG.to_string())
    }
}

fn integer(map: &Map<String, Value>, key: &str) -> Result<i64, String> {
    map.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| ERR_ARG.to_string())
}

fn number(map: &Map<String, Value>, key: &str) -> Result<f64, String> {
    map.get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(|| ERR_ARG.to_string())
}

fn validate_point_value(value: &Value) -> Result<(i64, i64), String> {
    let Some(items) = value.as_array() else {
        return Err(ERR_ARG.to_string());
    };
    if items.len() != 2 {
        return Err(ERR_POINT.to_string());
    }
    let x = items[0].as_i64().ok_or_else(|| ERR_ARG.to_string())?;
    let y = items[1].as_i64().ok_or_else(|| ERR_ARG.to_string())?;
    Ok((x, y))
}

fn point(map: &Map<String, Value>, key: &str) -> Result<(i64, i64), String> {
    let value = map.get(key).ok_or_else(|| ERR_ARG.to_string())?;
    validate_point_value(value)
}

/// move 的 x/y 坐标对象：`{"absolute": u64}` 或 `{"relative": i64}`。
fn coord(map: &Map<String, Value>, key: &str) -> Result<(), String> {
    let value = map.get(key).ok_or_else(|| ERR_ARG.to_string())?;
    let Some(object) = value.as_object() else {
        return Err(ERR_ARG.to_string());
    };
    match object.get("absolute") {
        Some(absolute) if !absolute.is_null() => {
            if absolute.as_u64().is_none() {
                return Err(ERR_ARG.to_string());
            }
            Ok(())
        }
        _ => {
            if object.get("relative").and_then(Value::as_i64).is_none() {
                return Err(ERR_ARG.to_string());
            }
            Ok(())
        }
    }
}

/// 公共可选键：`drawing_id`（非空无空白字符串）、`style`（对象）。
fn validate_common_optional(map: &Map<String, Value>) -> Result<(), String> {
    if let Some(drawing_id) = map.get("drawing_id") {
        if !drawing_id.as_str().is_some_and(non_blank) {
            return Err(ERR_ARG.to_string());
        }
    }
    if let Some(style) = map.get("style") {
        if !style.is_object() {
            return Err(ERR_ARG.to_string());
        }
    }
    Ok(())
}

fn validate_no_args(suffix: &str, map: &Map<String, Value>) -> Result<(), String> {
    if map.len() == 1 && map.contains_key("type") {
        return Ok(());
    }
    let message = match suffix {
        "inspect" => "inspect takes no arguments.".to_string(),
        "annotations.clear" => "clear takes no arguments.".to_string(),
        other => format!("{other} takes no arguments."),
    };
    Err(message)
}

/// Ink 点串 `<x>,<y>`：含逗号，且只由数字与 `+-.,` 组成（客户端 DSL 校验 `Invalid ink delta.` 的同一口径）。
fn valid_ink_point(text: &str) -> bool {
    text.contains(',')
        && text
            .chars()
            .all(|ch| matches!(ch, '0'..='9' | '+' | '-' | '.' | ','))
}

fn validate_ink(map: &Map<String, Value>) -> Result<(), String> {
    // 客户端 `sub_140888790`（Command 解码器）对 `computer.ink` 把同一个 Decoder 交给 Ink 解码器
    // `sub_140888320`：Ink 的键（tool/gesture/color/size/speed/points/text）与 `type` 同层，不嵌套。
    // 2026-12-28 真机实证：顶层字段可解码并执行 `text1`（屏幕出现文字）；嵌套在 `timestamp`/`ink` 下
    // 抛 `Swift.DecodingError.keyNotFound`，客户端回 `Invalid Skydive command.`。
    let tool = map
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| "Unknown ink tool.".to_string())?;
    if !INK_TOOLS.contains(&tool) {
        return Err("Unknown ink tool.".to_string());
    }
    if let Some(gesture) = map.get("gesture").filter(|value| !value.is_null()) {
        let Some(gesture) = gesture.as_str() else {
            return Err(ERR_ARG.to_string());
        };
        if !INK_GESTURES.contains(&gesture) {
            return Err(ERR_ARG.to_string());
        }
    }
    if let Some(color) = map.get("color").filter(|value| !value.is_null()) {
        if color.as_str().is_none() {
            return Err(ERR_ARG.to_string());
        }
    }
    for key in ["size", "speed"] {
        if let Some(value) = map.get(key).filter(|value| !value.is_null()) {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return Err(ERR_ARG.to_string());
            }
        }
    }
    if let Some(text) = map.get("text").filter(|value| !value.is_null()) {
        if text.as_str().is_none() {
            return Err(ERR_ARG.to_string());
        }
    }
    let points = map
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| "Supply at least one drawing point.".to_string())?;
    if points.is_empty() {
        return Err("Supply at least one drawing point.".to_string());
    }
    for point in points {
        let Some(text) = point.as_str() else {
            return Err(ERR_POINT.to_string());
        };
        if !valid_ink_point(text) {
            return Err(ERR_POINT.to_string());
        }
    }
    if tool == "text1" {
        // 客户端 DSL 构造器 `sub_14087F6F0` 对 text1 的要求：points 恰 1 个、无 speed、text 非空且无 LF/CR。
        if points.len() != 1 {
            return Err(ERR_POINT.to_string());
        }
        if map.get("speed").filter(|value| !value.is_null()).is_some() {
            return Err(ERR_ARG.to_string());
        }
        let Some(text) = map.get("text").and_then(Value::as_str) else {
            return Err(ERR_ARG.to_string());
        };
        if text.is_empty() {
            return Err(ERR_ARG.to_string());
        }
        if text.contains('\n') || text.contains('\r') {
            return Err(ERR_LINE_BREAK.to_string());
        }
    }
    Ok(())
}

fn validate_confirm(map: &Map<String, Value>) -> Result<(), String> {
    let at = map
        .get("at")
        .and_then(Value::as_array)
        .filter(|items| items.len() == 2)
        .ok_or_else(|| ERR_REVIEW.to_string())?;
    for item in at {
        let Some(value) = item.as_f64().filter(|value| value.is_finite()) else {
            return Err(ERR_REVIEW.to_string());
        };
        if !(0.0..=32768.0).contains(&value) {
            return Err(ERR_REVIEW.to_string());
        }
    }
    let ms = map
        .get("ms")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(|| ERR_REVIEW.to_string())?;
    if !(ms > 0.0 && ms <= 10_000.0) {
        return Err(ERR_REVIEW.to_string());
    }
    let action = map
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| ERR_REVIEW.to_string())?;
    let length = action.chars().count();
    if !(1..=32).contains(&length) || action.contains('\n') || action.contains('\r') {
        return Err(ERR_REVIEW.to_string());
    }
    Ok(())
}

/// 按规格 §1–§3 校验一条 `computer.*` 命令 JSON 对象。
///
/// `type` 须以 `computer.` 开头且后缀在 [`COMMAND_SUFFIXES`] 内；无参数命令只允许
/// `type` 键；其余命令按参数表校验，未知额外键忽略（公共可选键 `drawing_id`/`style`
/// 若出现须为字符串/对象）。
pub fn validate_command(value: &Value) -> Result<(), String> {
    let Some(map) = value.as_object() else {
        return Err("Skydive command must be a JSON object.".to_string());
    };
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "Skydive command is missing string field `type`.".to_string())?;
    let Some(suffix) = kind.strip_prefix("computer.") else {
        return Err(format!("Unsupported Skydive command {kind}"));
    };
    if !COMMAND_SUFFIXES.contains(&suffix) {
        return Err(format!("Unsupported Skydive command {kind}"));
    }
    if matches!(
        suffix,
        "stop"
            | "hangup"
            | "release"
            | "inspect"
            | "confirm.cancel"
            | "canvas.list"
            | "annotations.clear"
    ) {
        return validate_no_args(suffix, map);
    }
    validate_common_optional(map)?;
    match suffix {
        "move" => {
            coord(map, "x")?;
            coord(map, "y")?;
        }
        "click" | "drag" => {
            non_blank_str(map, "button")?;
        }
        "scroll" => {
            integer(map, "dy")?;
            integer(map, "dx")?;
        }
        "press" | "hold" => {
            if map.contains_key("key") {
                non_blank_str(map, "key")?;
            } else {
                non_blank_str(map, "character")?;
            }
        }
        "hotkey" => {
            non_blank_str(map, "name")?;
        }
        "text" => {
            string(map, "text")?;
        }
        "sleep" => {
            number(map, "ms")?;
        }
        "wait" => {
            let timestamp = map
                .get("timestamp")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite());
            if timestamp.is_none() {
                return Err(ERR_WAIT.to_string());
            }
        }
        "box" | "fill" | "rect" | "line" | "platter" => {
            point(map, "from")?;
            point(map, "to")?;
            if map.contains_key("radius") {
                number(map, "radius")?;
            }
        }
        "circle" => {
            point(map, "center")?;
            number(map, "radius")?;
        }
        "arc" => {
            point(map, "center")?;
            number(map, "radius")?;
            number(map, "start_degrees")?;
            number(map, "end_degrees")?;
        }
        "polyline" => {
            let points = map
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| ERR_POLYLINE.to_string())?;
            if !(2..=64).contains(&points.len()) {
                return Err(ERR_POLYLINE.to_string());
            }
            for point in points {
                validate_point_value(point)?;
            }
        }
        "label" => {
            point(map, "at")?;
            let text = string(map, "text")?;
            if text.contains('\n') || text.contains('\r') {
                return Err(ERR_LINE_BREAK.to_string());
            }
        }
        "canvas" => {
            non_blank_str(map, "canvas_id")?;
            if map.contains_key("title") {
                string(map, "title")?;
            }
            point(map, "origin")?;
            point(map, "size")?;
        }
        "ink" => validate_ink(map)?,
        "angle" => {
            number(map, "degrees")?;
        }
        "confirm" => validate_confirm(map)?,
        "task.activate" | "task.dismiss" | "task.finish" => {
            let task_id = map
                .get("task_id")
                .and_then(Value::as_i64)
                .filter(|value| *value > 0);
            if task_id.is_none() {
                return Err(ERR_TASK_ID.to_string());
            }
        }
        _ => return Err(format!("Unsupported Skydive command {kind}")),
    }
    Ok(())
}

/// 回复文字气泡的默认屏幕尺寸（模型坐标空间；offer 的 `session.context` 缺失或解析失败时使用）。
pub const DEFAULT_SCREEN_SIZE: (u32, u32) = (1024, 576);
/// 回复文字气泡最多保留的字符数（超出截断并以 `…` 结尾）。
pub const REPLY_BUBBLE_MAX_CHARS: usize = 600;
/// 估算每个字符在模型坐标空间里占的宽度（用于把气泡水平居中）。
const REPLY_BUBBLE_CHAR_WIDTH: u32 = 7;
/// 气泡距屏幕边缘的最小留白。
const REPLY_BUBBLE_MARGIN: u32 = 24;
/// 气泡纵向位置 = 屏幕高度 / 该除数（放在顶部输入条下方，不挡主要操作区）。
const REPLY_BUBBLE_TOP_DIVISOR: u32 = 9;
/// `text1` 笔迹默认字号：offer 的 `session.context` 写明 `Default text1 SIZE=10.7`。
const INK_TEXT1_SIZE: f64 = 10.7;

/// 把模型 `say` 规整成可放进 `text1` 笔迹的一行文字。
///
/// 任意空白（含 LF/CR/TAB）折叠为单个空格，去首尾空白；超过 [`REPLY_BUBBLE_MAX_CHARS`]
/// 截断并以 `…` 结尾（保证不含 LF/CR，能通过 [`validate_command`]）。
pub fn sanitize_bubble_text(say: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in say.chars() {
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(ch);
    }
    let trimmed = out.trim();
    if trimmed.chars().count() <= REPLY_BUBBLE_MAX_CHARS {
        trimmed.to_string()
    } else {
        let mut cut: String = trimmed.chars().take(REPLY_BUBBLE_MAX_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

/// 模型 `say` → 屏幕回复气泡命令：先 `computer.annotations.clear` 清掉上一轮标注，再
/// `computer.ink`（`tool: "text1"`）把文字画到屏幕顶部居中（起点按估算字宽水平居中，留
/// [`REPLY_BUBBLE_MARGIN`] 边距；`points` 是 `"x,y"` 点串）。
///
/// 规整后文字为空时返回空列表；返回的每条命令都能通过 [`validate_command`]。
///
/// 2026-12-28 真机实证：`computer.label` 在此版客户端必失败（整串送入 DSL 解析器后落到按键名回退，
/// `client.error` 报 `Key label X,Y : … is unavailable in the current keyboard layout`）；改用
/// `computer.ink` `text1` 后文字可见（截图见 252 轮 devlog）。`text1` 还要求 `points` 至多 1 个、
/// 无 `speed`、`text` 非空且不含 LF/CR（客户端 DSL 构造器 `sub_14087F6F0` 校验）。
pub fn reply_bubble_actions(say: &str, screen: (u32, u32)) -> Vec<Value> {
    let text = sanitize_bubble_text(say);
    if text.is_empty() {
        return Vec::new();
    }
    let (width, height) = (screen.0.max(1), screen.1.max(1));
    let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    let text_width = chars.saturating_mul(REPLY_BUBBLE_CHAR_WIDTH);
    let max_width = width
        .saturating_sub(REPLY_BUBBLE_MARGIN.saturating_mul(2))
        .max(1);
    let half = text_width.min(max_width) / 2;
    let x = (width / 2).saturating_sub(half);
    // 纵向取 高度 ÷ 9，但不超过 高度 ÷ 2（屏高 ≤ 24 时边距不再把 y 顶到 height，保证 y < height）。
    let y = (height / REPLY_BUBBLE_TOP_DIVISOR).max(REPLY_BUBBLE_MARGIN.min(height / 2));
    vec![
        json!({"type": "computer.annotations.clear"}),
        json!({
            "type": "computer.ink",
            "tool": "text1",
            "size": INK_TEXT1_SIZE,
            "points": [format!("{x},{y}")],
            "text": text
        }),
    ]
}

/// `{"op":"begin","command":…,"command_id":…,"input_video_capture_ntp_ms":<ts>}`。
///
/// 逆向补证（`docs/evidence/skydive/2026-12-26-233-implementation-details.md` §2）：
/// 客户端 Update 解码器对任何 op 都要求 `command`（完整命令对象）、`command_id`
/// 与 `input_video_capture_ntp_ms`（Int64，≤0 视为无值）；`ready` 不能只带 `command_id`。
/// 2026-12-28 实测：该值必须是客户端抓拍图片的 NTP 毫秒（`CaptureClock` 换算），0/nil 会被
/// 客户端以 `skipped [stale_context]` 跳过。
pub fn begin_update(command: &Value, command_id: &str, input_video_capture_ntp_ms: i64) -> Value {
    json!({
        "op": "begin",
        "command": command,
        "command_id": command_id,
        "input_video_capture_ntp_ms": input_video_capture_ntp_ms
    })
}

/// `{"op":"ready","command":…,"command_id":…,"input_video_capture_ntp_ms":<ts>}`。
pub fn ready_update(command: &Value, command_id: &str, input_video_capture_ntp_ms: i64) -> Value {
    json!({
        "op": "ready",
        "command": command,
        "command_id": command_id,
        "input_video_capture_ntp_ms": input_video_capture_ntp_ms
    })
}

/// `{"op":"cancelled","command":…,"command_id":…,"input_video_capture_ntp_ms":<ts>}`。
pub fn cancelled_update(
    command: &Value,
    command_id: &str,
    input_video_capture_ntp_ms: i64,
) -> Value {
    json!({
        "op": "cancelled",
        "command": command,
        "command_id": command_id,
        "input_video_capture_ntp_ms": input_video_capture_ntp_ms
    })
}

/// `computer.commands.batch_seq` 期望值计数器（严格 +1；首值由构造参数决定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchSeq {
    next: u64,
}

impl Default for BatchSeq {
    fn default() -> Self {
        Self::new(DEFAULT_FIRST_BATCH_SEQ)
    }
}

impl BatchSeq {
    pub fn new(first: u64) -> Self {
        Self { next: first }
    }

    /// 先返回当前期望值，再自增 1（回绕用 `wrapping_add`，避免调试构建溢出 panic）。
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u64 {
        let current = self.next;
        self.next = self.next.wrapping_add(1);
        current
    }

    pub fn peek(&self) -> u64 {
        self.next
    }

    pub fn reset(&mut self, first: u64) {
        self.next = first;
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
