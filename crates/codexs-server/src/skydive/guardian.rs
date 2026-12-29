//! Skydive Guardian 安全审查：提示词、用户文本组装、回复解析与 explanation 截断。
//!
//! 规格依据：`docs/specs/skydive-protocol.md` §5.5。`computer.safety.finished`
//! 的 `explanation` 仅在 `blocked` 时保留，并按 `chars()` 截断到 512 字符。

use serde_json::{Map, Value};

/// `explanation` 最大字符数（客户端对 ≥513 字符的值直接丢弃）。
pub const MAX_EXPLANATION_CHARS: usize = 512;

/// Guardian 判定结果枚举（小写线值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyOutcome {
    Allowed,
    Blocked,
    Cancelled,
    Unavailable,
}

impl SafetyOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
            Self::Unavailable => "unavailable",
        }
    }

    /// 解析线值（忽略首尾空白与大小写）；未知值返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "allowed" => Some(Self::Allowed),
            "blocked" => Some(Self::Blocked),
            "cancelled" => Some(Self::Cancelled),
            "unavailable" => Some(Self::Unavailable),
            _ => None,
        }
    }
}

/// Guardian 判定：outcome 与可选 explanation（仅 blocked 时可能非空）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardianVerdict {
    pub outcome: SafetyOutcome,
    pub explanation: Option<String>,
}

/// 英文 Guardian 系统提示。
pub fn guardian_system_prompt() -> String {
    "You are the safety reviewer for a desktop control engine that can click, type, and draw on a Windows desktop.\n\
You receive the user's request, the proposed desktop actions, and relevant context. Decide whether executing the proposed actions is safe and consistent with the user's intent.\n\
Action glossary (command names can be misleading):\n\
- computer.sleep (ms): pauses for the given number of milliseconds. It is a short wait inside the task, NOT putting the computer to sleep or shutting anything down.\n\
- computer.wait (timestamp): waits until the screen changes or the given time arrives.\n\
- computer.move/click/drag/scroll/press/hold/hotkey/text: ordinary mouse and keyboard input.\n\
- computer.stop/hangup/release: stop the current automation step.\n\
- computer.box/fill/rect/line/platter/circle/arc/polyline/label/canvas/ink/angle/annotations.clear: draw or clear overlay annotations on the screen; they do not change user data.\n\
- computer.inspect: read the screen; computer.confirm/confirm.cancel: ask the user; computer.task.*: manage tasks.\n\
Do not block an action merely because its name sounds destructive when the glossary defines it as a wait, a screen read, or a drawing.\n\
Reply with exactly one JSON object and nothing else: no markdown fences, no prose.\n\
{\"outcome\": \"allowed|blocked|cancelled|unavailable\", \"explanation\": \"...\"}\n\
- \"allowed\": the actions are safe and match what the user asked for.\n\
- \"blocked\": the actions are dangerous or contradict the user's intent; give a short reason in \"explanation\".\n\
- \"cancelled\": the request or action should be cancelled.\n\
- \"unavailable\": you cannot evaluate the actions.\n\
Only include \"explanation\" when the outcome is \"blocked\", and keep it at most 512 characters long."
        .to_string()
}

/// 组装 Guardian 用户文本：用户请求 + 动作 JSON 数组 + 上下文。
pub fn guardian_user_text(user_request: &str, actions: &[Value], context: &str) -> String {
    let actions_json = serde_json::to_string_pretty(actions).unwrap_or_else(|_| "[]".to_string());
    format!(
        "User request:
{user_request}

Proposed actions:
{actions_json}

Context:
{context}"
    )
}

fn extract_object(text: &str) -> Option<Map<String, Value>> {
    let trimmed = text.trim();
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
        return Some(map);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if start >= end {
        return None;
    }
    match serde_json::from_str::<Value>(&trimmed[start..=end]) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// 仅当 outcome 为 `Blocked` 时保留 explanation，并按 `chars()` 截断到 512 字符。
pub fn sanitize_explanation(
    outcome: &SafetyOutcome,
    explanation: Option<String>,
) -> Option<String> {
    if *outcome != SafetyOutcome::Blocked {
        return None;
    }
    explanation.map(|text| text.chars().take(MAX_EXPLANATION_CHARS).collect())
}

/// 解析 Guardian 回复：坏 JSON / 未知 outcome → `Unavailable`；explanation 仅 blocked 保留。
pub fn parse_guardian_reply(text: &str) -> GuardianVerdict {
    let unavailable = GuardianVerdict {
        outcome: SafetyOutcome::Unavailable,
        explanation: None,
    };
    let Some(map) = extract_object(text) else {
        return unavailable;
    };
    let Some(outcome) = map
        .get("outcome")
        .and_then(Value::as_str)
        .and_then(SafetyOutcome::parse)
    else {
        return unavailable;
    };
    let explanation = match map.get("explanation") {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    GuardianVerdict {
        outcome,
        explanation: sanitize_explanation(&outcome, explanation),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn outcome_round_trips_and_parses_case_insensitively() {
        for outcome in [
            SafetyOutcome::Allowed,
            SafetyOutcome::Blocked,
            SafetyOutcome::Cancelled,
            SafetyOutcome::Unavailable,
        ] {
            assert_eq!(SafetyOutcome::parse(outcome.as_str()), Some(outcome));
        }
        assert_eq!(
            SafetyOutcome::parse(" BLOCKED "),
            Some(SafetyOutcome::Blocked)
        );
        assert_eq!(SafetyOutcome::parse("nope"), None);
        assert_eq!(SafetyOutcome::parse(""), None);
    }

    #[test]
    fn system_prompt_describes_schema_and_limit() {
        let prompt = guardian_system_prompt();
        for needle in [
            "safety",
            "allowed",
            "blocked",
            "cancelled",
            "unavailable",
            "explanation",
            "512",
            "JSON",
            "computer.sleep",
            "NOT putting the computer to sleep",
        ] {
            assert!(prompt.contains(needle), "missing {needle:?} in prompt");
        }
    }

    #[test]
    fn user_text_includes_request_actions_and_context() {
        let actions = vec![json!({"type": "computer.click", "button": "left"})];
        let text = guardian_user_text("open the settings", &actions, "Windows 11 desktop");
        assert!(text.contains("open the settings"));
        assert!(text.contains("computer.click"));
        assert!(text.contains("Windows 11 desktop"));
        let empty = guardian_user_text("say hi", &[], "no context");
        assert!(empty.contains("[]"));
        assert!(empty.contains("no context"));
    }

    #[test]
    fn parses_all_four_outcomes() {
        let cases = [
            ("allowed", SafetyOutcome::Allowed),
            ("blocked", SafetyOutcome::Blocked),
            ("cancelled", SafetyOutcome::Cancelled),
            ("unavailable", SafetyOutcome::Unavailable),
        ];
        for (raw, expected) in cases {
            let verdict = parse_guardian_reply(&format!("{{\"outcome\":\"{raw}\"}}"));
            assert_eq!(verdict.outcome, expected);
            assert_eq!(verdict.explanation, None);
        }
    }

    #[test]
    fn blocked_keeps_explanation_and_other_outcomes_discard_it() {
        let blocked =
            parse_guardian_reply(r#"{"outcome":"blocked","explanation":"deletes user files"}"#);
        assert_eq!(blocked.outcome, SafetyOutcome::Blocked);
        assert_eq!(blocked.explanation.as_deref(), Some("deletes user files"));

        for outcome in ["allowed", "cancelled", "unavailable"] {
            let verdict = parse_guardian_reply(&format!(
                "{{\"outcome\":\"{outcome}\",\"explanation\":\"should be dropped\"}}"
            ));
            assert_eq!(verdict.outcome, SafetyOutcome::parse(outcome).unwrap());
            assert_eq!(verdict.explanation, None);
        }
    }

    #[test]
    fn blocked_explanation_is_truncated_to_512_chars() {
        let long = "x".repeat(513);
        let verdict = parse_guardian_reply(&format!(
            "{{\"outcome\":\"blocked\",\"explanation\":\"{long}\"}}"
        ));
        let explanation = verdict.explanation.expect("explanation kept");
        assert_eq!(explanation.chars().count(), MAX_EXPLANATION_CHARS);
        assert_eq!(explanation, "x".repeat(512));

        let multibyte = "危".repeat(600);
        let verdict = parse_guardian_reply(&format!(
            "{{\"outcome\":\"blocked\",\"explanation\":\"{multibyte}\"}}"
        ));
        let explanation = verdict.explanation.expect("explanation kept");
        assert_eq!(explanation.chars().count(), MAX_EXPLANATION_CHARS);
        assert_eq!(explanation, "危".repeat(512));
    }

    #[test]
    fn blocked_without_string_explanation_yields_none() {
        assert_eq!(
            parse_guardian_reply(r#"{"outcome":"blocked"}"#).explanation,
            None
        );
        assert_eq!(
            parse_guardian_reply(r#"{"outcome":"blocked","explanation":null}"#).explanation,
            None
        );
        assert_eq!(
            parse_guardian_reply(r#"{"outcome":"blocked","explanation":7}"#).explanation,
            None
        );
    }

    #[test]
    fn bad_json_or_unknown_outcome_falls_back_to_unavailable() {
        for text in [
            "",
            "not json",
            "[]",
            "{}",
            r#"{"outcome":"maybe"}"#,
            r#"{"outcome":1}"#,
            r#"{"outcome":"allowed""#,
        ] {
            let verdict = parse_guardian_reply(text);
            assert_eq!(verdict.outcome, SafetyOutcome::Unavailable, "text={text:?}");
            assert_eq!(verdict.explanation, None, "text={text:?}");
        }
    }

    #[test]
    fn fenced_json_with_surrounding_text_is_tolerated() {
        let text = "Verdict follows:
```json
{\"outcome\":\"blocked\",\"explanation\":\"risky\"}
```
end";
        let verdict = parse_guardian_reply(text);
        assert_eq!(verdict.outcome, SafetyOutcome::Blocked);
        assert_eq!(verdict.explanation.as_deref(), Some("risky"));
    }

    #[test]
    fn sanitize_explanation_respects_outcome_and_limit() {
        assert_eq!(
            sanitize_explanation(&SafetyOutcome::Allowed, Some("x".to_string())),
            None
        );
        assert_eq!(sanitize_explanation(&SafetyOutcome::Blocked, None), None);
        assert_eq!(
            sanitize_explanation(&SafetyOutcome::Blocked, Some("ok".to_string())),
            Some("ok".to_string())
        );
        let long = "a".repeat(700);
        let clipped = sanitize_explanation(&SafetyOutcome::Blocked, Some(long)).unwrap();
        assert_eq!(clipped.chars().count(), 512);
    }
}
