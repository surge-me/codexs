//! Skydive 主控模型提示词、用户轮文本组装、模型回复解析与会话历史摘要。
//!
//! 规格依据：`docs/specs/skydive-protocol.md` §5–§6 与任务卡 233 契约。
//! 本模块只生成/解析文本，不发网络请求。

use std::collections::HashSet;

use codexs_core::skydive_config::SkydiveConfig;
use serde_json::{Map, Value};

use crate::skydive::events::CommandResult;

/// 默认保留的历史条数上限。
pub const DEFAULT_HISTORY_MAX: usize = 40;
/// 命令参数摘要（`type` + 去掉 `type` 的紧凑 JSON）最多保留的字符数（含截断省略号）。
pub const COMMAND_SUMMARY_MAX_CHARS: usize = 120;

/// 30 种客户端可执行 `computer.*` 命令的参数要点（供系统提示词内嵌）。
const COMMAND_GUIDE: &str = r#"- computer.move: x and y, each {"absolute": N} (N >= 0) or {"relative": N} (signed integer)
- computer.click: button (non-empty string without whitespace, e.g. "left")
- computer.drag: button (non-empty string without whitespace)
- computer.scroll: dy and dx integers
- computer.press: key (non-empty string without whitespace) or character (used when key is absent)
- computer.hold: key or character (same rules as press)
- computer.hotkey: name (non-empty string without whitespace)
- computer.text: text string
- computer.sleep: ms number of milliseconds
- computer.wait: timestamp finite number
- computer.stop: no arguments
- computer.hangup: no arguments
- computer.release: no arguments
- computer.inspect: no arguments
- computer.fill: from Point, to Point, optional radius number
- computer.rect: from Point, to Point, optional radius number
- computer.line: from Point, to Point, optional radius number
- computer.platter: from Point, to Point, optional radius number
- computer.arc: center Point, radius number, start_degrees number, end_degrees number
- computer.polyline: points array of 2 to 64 Points
- computer.canvas: canvas_id (non-empty string without whitespace), optional title string, origin Point, size Point
- computer.ink: fields at the top level next to type: tool, optional gesture, optional color string, optional size number, optional speed number, optional text string, points; tool is one of pen, pen2, pen3, pen4, pen5, pen6, pen7, bg, eraser, selection, text1; for pen and pen2..pen7, size must be 4.0 to 9.0 (the client rejects other sizes with "Invalid pen size. Use 4.0...9.0."); gesture is one of stroke, hold, lift, move, down, on, off, copy, cut, paste; points is a non-empty array of "x,y" strings
- computer.angle: degrees number
- computer.confirm: at [x, y] with two numbers in 0..=32768, ms in (0, 10000], action string of 1 to 32 characters without line breaks
- computer.confirm.cancel: no arguments
- computer.canvas.list: no arguments
- computer.annotations.clear: no arguments
- computer.task.activate: task_id positive integer
- computer.task.dismiss: task_id positive integer
- computer.task.finish: task_id positive integer
Semantics:
- drag (computer.drag) presses and holds the button, moves, then releases it (press-drag-release).
- scroll (computer.scroll): negative dy scrolls down, positive dy scrolls up.
- hold with character keeps a physical key down across commands (Windows/Linux), e.g. hold character:"w"; release takes no arguments and releases all held keys.
- Windows has no named hotkeys: prefer hold/press/release key combinations over computer.hotkey.
"#;

/// 英文系统提示：执行器角色、输出 JSON 形状（say/report/actions）、30 种命令参数要点与当前默认档位。
pub fn system_prompt(cfg: &SkydiveConfig) -> String {
    format!(
        "You are the Windows desktop executor behind Skydive. You watch the screen and carry out the planner's directive by controlling the mouse, keyboard, and drawings.

Reply with exactly one JSON object and nothing else: no markdown fences, no text before or after it.
{{\"say\": \"<short message for the user>\", \"report\": \"<short report for the planner>\", \"actions\": [ ... ]}}

Rules:
- Do one action, or one clearly defined group of actions, at a time. After an action, wait for its result before deciding the next step.
- The user request may be a [Planner] directive, queue, message or hold from the planner: [Planner] text is the source of instructions. Work through the queue in order, one step at a time.
- \"say\" is a short sentence shown to the user on screen as a text bubble; it may be empty. Keep it on one line (line breaks are replaced by spaces). Do not start \"say\" with \"[To Planner]\": that prefix is reserved for reports to the planner.
- Each \"say\" replaces the previous bubble on screen. Do not repeat or rephrase what you already said in earlier turns; when you have nothing new to tell the user, leave \"say\" empty.
- \"report\" is a short note for the planner, delivered to it as \"[To Planner] …\", and is not shown to the user; use it to report blockers, problems, or that a step is finished. It may be empty.
- Do not repeat an action that already succeeded unless its result failed or the newest frame shows the screen did not change.
- \"actions\" is an array of computer.* command objects; it may be empty when you only want to reply, report, or wait.
- Coordinates are integers in the screen coordinate space given as \"Screen size\" in the user message: the origin is the top-left corner, x increases to the right and y increases downward. The Skydive client maps that space to the physical display; never output physical pixels or normalized coordinates (0-1 or 0-1000).
- The attached frames may differ in size from the screen space: when the user message gives \"Frame size\", frames are that many pixels wide and tall. Convert a position you measure in a frame: x = round(pixel_x * ScreenWidth / FrameWidth), y = round(pixel_y * ScreenHeight / FrameHeight). Without \"Frame size\" the frames match the screen space. A Point is [x, y] with two integers.
- Up to {max_frames} frames are attached; the newest frame is last. Base coordinates on the newest (last) frame.
- move coordinates use {{\"absolute\": N}} (N >= 0) or {{\"relative\": N}} (signed integer), e.g. {{\"type\":\"computer.move\",\"x\":{{\"absolute\":512}},\"y\":{{\"absolute\":288}}}}.
- Command string arguments must be non-empty and contain no whitespace unless stated otherwise.
- The results of executed commands are returned to you as text together with a new frame of the screen.
- After a command result arrives you are called again with a fresh frame. A turn ends when you run out of work or meet an unfinished prerequisite, and only a new user message or a [Planner] message starts another turn. When the work is done, when you are blocked, or when you are waiting for the user, return an empty \"actions\" array to end the turn. Use computer.sleep or computer.wait only to wait for screen changes caused by an action you just took, not to get called again. If the client cannot execute a command (for example computer.box, computer.circle, or computer.label), do not retry with another command: report it and end the turn.
- The user may talk to you by voice: their speech is transcribed to text and arrives as the user request. You receive only that text (no audio), so answer the transcribed request instead of saying you cannot hear the user.

Supported commands (30):
{COMMAND_GUIDE}
Current defaults: reasoning_effort = {reasoning}, speed = {speed}.
",
        reasoning = cfg.reasoning_effort,
        speed = cfg.speed,
        max_frames = cfg.max_frames,
    )
}

fn result_line(result: &CommandResult) -> String {
    match &result.code {
        Some(code) => format!("{} {} [{}]", result.command_id, result.status, code),
        None => format!("{} {}", result.command_id, result.status),
    }
}

/// 把用户请求、屏幕尺寸、送检视频帧像素尺寸、帧数、语音转写与上一轮命令结果拼成一段用户轮文本。
///
/// 可选段（`screen`、`frame_size`（送检帧像素尺寸，输出为 `Frame size`）、`transcript`、空 `results`）
/// 缺省时不输出对应段落。
pub fn user_text(
    request: &str,
    screen: Option<(u32, u32)>,
    frame_size: Option<(u32, u32)>,
    frame_count: usize,
    results: &[CommandResult],
    transcript: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("User request:");
    out.push('\n');
    out.push_str(request);
    out.push('\n');
    if let Some((width, height)) = screen {
        out.push_str(&format!("\nScreen size: {width}x{height}\n"));
    }
    if let Some((width, height)) = frame_size {
        out.push_str(&format!("Frame size: {width}x{height}\n"));
    }
    out.push_str(&format!("\nFrames attached: {frame_count}\n"));
    if let Some(transcript) = transcript {
        out.push('\n');
        out.push_str("Voice transcript:");
        out.push('\n');
        out.push_str(transcript);
        out.push('\n');
    }
    if !results.is_empty() {
        out.push('\n');
        out.push_str("Previous command results:");
        out.push('\n');
        for result in results {
            out.push_str(&result_line(result));
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// 模型回复：`say` 文本、给 planner 的 `report` 与待执行动作列表。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelReply {
    pub say: String,
    pub report: String,
    pub actions: Vec<Value>,
}

fn actions_from_array(items: Vec<Value>) -> Result<ModelReply, String> {
    if let Some(bad) = items.iter().find(|item| !item.is_object()) {
        return Err(format!("model reply action must be a JSON object: {bad}"));
    }
    Ok(ModelReply {
        say: String::new(),
        report: String::new(),
        actions: items,
    })
}

fn parse_reply_object(map: &Map<String, Value>) -> Result<ModelReply, String> {
    let say = match map.get("say") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("model reply `say` must be a string".to_string()),
    };
    let report = match map.get("report") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err("model reply `report` must be a string".to_string()),
    };
    let actions = match map.get("actions") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => actions_from_array(items.clone())?.actions,
        Some(_) => return Err("model reply `actions` must be an array".to_string()),
    };
    Ok(ModelReply {
        say,
        report,
        actions,
    })
}

/// 从回复文本中收集候选 JSON 片段：优先首个 `{` 到最后一个 `}`（或首个 `[` 到最后一个
/// `]`，取先出现的定界符），再兜底整段文本。
fn json_candidates(text: &str) -> Vec<&str> {
    let first_brace = text.find('{');
    let first_bracket = text.find('[');
    let bracket_first = match (first_bracket, first_brace) {
        (Some(bracket), Some(brace)) => bracket < brace,
        (Some(_), None) => true,
        _ => false,
    };
    let brace_slice = first_brace
        .zip(text.rfind('}'))
        .filter(|(start, end)| start < end)
        .map(|(start, end)| &text[start..=end]);
    let bracket_slice = first_bracket
        .zip(text.rfind(']'))
        .filter(|(start, end)| start < end)
        .map(|(start, end)| &text[start..=end]);
    let mut out = Vec::new();
    if bracket_first {
        if let Some(slice) = bracket_slice {
            out.push(slice);
        }
        if let Some(slice) = brace_slice {
            out.push(slice);
        }
    } else {
        if let Some(slice) = brace_slice {
            out.push(slice);
        }
        if let Some(slice) = bracket_slice {
            out.push(slice);
        }
    }
    if !out.contains(&text) {
        out.push(text);
    }
    out
}

/// 解析模型回复文本：容忍 ```json 代码块与前后杂文字；整体为数组时视为 `actions`。
///
/// 对象里 `say`/`report` 缺失/`null` 记为空串，`actions` 缺失/`null` 记为空数组；`say`/`report`
/// 非字符串、`actions` 非数组或任一元素非对象返回 `Err`。
pub fn parse_model_reply(text: &str) -> Result<ModelReply, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("model reply is empty".to_string());
    }
    let mut last_error = "model reply does not contain a JSON object or array".to_string();
    for candidate in json_candidates(trimmed) {
        let value: Value = match serde_json::from_str(candidate) {
            Ok(value) => value,
            Err(error) => {
                last_error = format!("invalid JSON in model reply: {error}");
                continue;
            }
        };
        match value {
            Value::Object(map) => return parse_reply_object(&map),
            Value::Array(items) => return actions_from_array(items),
            _ => last_error = "model reply must be a JSON object or array".to_string(),
        }
    }
    Err(last_error)
}

/// 命令参数摘要：`type` + 去掉 `type` 后的紧凑 JSON（无其余字段时只输出 `type`），
/// 超过 [`COMMAND_SUMMARY_MAX_CHARS`] 字符截断并以 `…` 结尾。
pub fn command_summary(action: &Value) -> String {
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let rest = match action.as_object() {
        Some(map) => {
            let mut map = map.clone();
            map.remove("type");
            if map.is_empty() {
                String::new()
            } else {
                Value::Object(map).to_string()
            }
        }
        None => action.to_string(),
    };
    let summary = if rest.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} {rest}")
    };
    if summary.chars().count() <= COMMAND_SUMMARY_MAX_CHARS {
        summary
    } else {
        let mut out: String = summary
            .chars()
            .take(COMMAND_SUMMARY_MAX_CHARS.saturating_sub(1))
            .collect();
        out.push('…');
        out
    }
}

/// 历史里的入队行：`queued cmd-N computer.click {"button":"left"}`。
pub fn queued_line(command_id: &str, action: &Value) -> String {
    format!("queued {command_id} {}", command_summary(action))
}

/// 同轮动作去重表：按动作的紧凑 JSON 去重，相同动作只返回一次 `true`。
#[derive(Default)]
pub struct SeenActions(HashSet<String>);

impl SeenActions {
    pub fn first_time(&mut self, action: &Value) -> bool {
        self.0.insert(action.to_string())
    }
}

/// 历史条目的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRole {
    User,
    Assistant,
    Result,
}

impl HistoryRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Result => "result",
        }
    }
}

/// 单条历史记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub role: HistoryRole,
    pub text: String,
}

/// 有界对话历史：只保留最近 `max` 条（默认 40），`render` 输出追加到 user 文本的摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    max: usize,
    entries: Vec<HistoryEntry>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_MAX)
    }
}

impl History {
    pub fn new(max: usize) -> Self {
        Self {
            max,
            entries: Vec::new(),
        }
    }

    fn push(&mut self, role: HistoryRole, text: String) {
        if self.max == 0 {
            return;
        }
        self.entries.push(HistoryEntry { role, text });
        while self.entries.len() > self.max {
            self.entries.remove(0);
        }
    }

    pub fn push_user(&mut self, text: impl Into<String>) {
        self.push(HistoryRole::User, text.into());
    }

    pub fn push_assistant(&mut self, text: impl Into<String>) {
        self.push(HistoryRole::Assistant, text.into());
    }

    pub fn push_result(&mut self, text: impl Into<String>) {
        self.push(HistoryRole::Result, text.into());
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// 每条渲染为 `[role] text`，按时间顺序以换行连接；空历史返回空串。
    pub fn render(&self) -> String {
        self.entries
            .iter()
            .map(|entry| format!("[{}] {}", entry.role.as_str(), entry.text))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
