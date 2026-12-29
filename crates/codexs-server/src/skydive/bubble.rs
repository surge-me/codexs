//! Skydive 回复气泡命令下发：`reply_bubble_actions` 校验后经命令通道发 `computer.annotations.clear` 与 `computer.ink`。

use crate::skydive::agent::{SessionInner, capture_candidates, log_command, next_capture_ntp_ms};
use crate::skydive::commands;
use crate::skydive::events;
use crate::skydive::guardian::SafetyOutcome;
use crate::skydive::prompt;
use crate::skydive::session::log_event;
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{ERROR_CHARS, lock};

/// 会话 offer 的 `session.context`（由信令解析出的 `screen`/`inspect` 拼回；原文未进 `SessionConfig`）。
pub(crate) fn session_context_text(screen: (u32, u32), inspect: Option<(u32, u32)>) -> String {
    match inspect {
        Some((w, h)) => format!("Screen {}×{}, inspect {w}×{h}.", screen.0, screen.1),
        None => format!("Screen {}×{}.", screen.0, screen.1),
    }
}

/// 记录一条 planner 通知（与 `PlannerHost::notice` 同口径）。
pub(crate) fn planner_notice(inner: &SessionInner, message: &str) {
    log_event(
        inner,
        format!("planner_notice: {}", truncate(message, ERROR_CHARS)),
    );
}

/// 按字符数截断文本（超长只留前 `max_chars` 个字符）。
pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

pub(crate) fn validated_bubble_actions(inner: &SessionInner, text: &str) -> Vec<Value> {
    commands::reply_bubble_actions(text, inner.screen)
        .into_iter()
        .filter(|action| match commands::validate_command(action) {
            Ok(()) => true,
            Err(reason) => {
                lock(&inner.history).push_result(format!("rejected: {reason}"));
                false
            }
        })
        .collect()
}
async fn send_display_command(
    inner: &SessionInner,
    action: &Value,
    command_id: &str,
    capture_ms: i64,
    queued: bool,
) -> Result<(), String> {
    let check_number = inner.checks.fetch_add(1, Ordering::Relaxed) + 1;
    let check_id = format!("chk-{check_number}");
    inner.send(events::safety_started(&check_id)).await?;
    inner
        .send(events::safety_finished(
            &check_id,
            SafetyOutcome::Allowed.as_str(),
            None,
        ))
        .await?;
    let begin_seq = lock(&inner.batch).next();
    inner
        .send(events::commands(
            begin_seq,
            &[commands::begin_update(action, command_id, capture_ms)],
        ))
        .await?;
    let ready_seq = lock(&inner.batch).next();
    inner
        .send(events::commands(
            ready_seq,
            &[commands::ready_update(action, command_id, capture_ms)],
        ))
        .await?;
    log_command(inner, command_id, action, capture_ms);
    if queued {
        lock(&inner.history).push_result(prompt::queued_line(command_id, action));
    }
    Ok(())
}
/// `computer.ink` `text1` 回复文本提取（`computer.annotations.clear`、`@label `、空串、含 NUL 或超长返回 `None`）。
pub(crate) fn reply_text(action: &Value) -> Option<&str> {
    let kind = action.get("type").and_then(Value::as_str)?;
    let short = kind.rsplit('.').next().unwrap_or_default();
    let is_reply = (short == "ink" && action.get("tool").and_then(Value::as_str) == Some("text1"))
        || (short == "text1" && action.get("points").is_some_and(Value::is_array));
    if !is_reply {
        return None;
    }
    let text = action.get("text").and_then(Value::as_str)?;
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("@label ")
        || text.contains('\0')
        || text.len() > 65_536
    {
        return None;
    }
    Some(text)
}

/// planner 提示上屏文案前缀与总长上限（超长保留首尾，确保恢复指引不被截掉）。
pub(crate) const NOTICE_PREFIX: &str = "Planner: ";
pub(crate) const NOTICE_MAX_CHARS: usize = 200;
/// 超长时保留的首部/尾部字符数（首 120 + `…` + 尾 70 = 191 ≤ 200）。
pub(crate) const NOTICE_HEAD_CHARS: usize = 120;
pub(crate) const NOTICE_TAIL_CHARS: usize = 70;
/// 与上一条相同文案在该窗口内不重复显示。
pub(crate) const NOTICE_REPEAT_WINDOW: Duration = Duration::from_secs(5);
/// notice 等待首帧/SR 的最长时间与轮询间隔（capture_ms==0 时）。
const NOTICE_CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);
const NOTICE_CAPTURE_POLL: Duration = Duration::from_millis(20);

/// planner 提示显示文本：加 `Planner: ` 前缀；超过 [`NOTICE_MAX_CHARS`] 时保留首
/// [`NOTICE_HEAD_CHARS`] + `…` + 尾 [`NOTICE_TAIL_CHARS`]，避免截掉尾部恢复指引。
pub(crate) fn notice_display_text(message: &str) -> String {
    let full = format!("{NOTICE_PREFIX}{message}");
    let count = full.chars().count();
    if count <= NOTICE_MAX_CHARS {
        return full;
    }
    let head: String = full.chars().take(NOTICE_HEAD_CHARS).collect();
    let tail: String = full.chars().skip(count - NOTICE_TAIL_CHARS).collect();
    format!("{head}…{tail}")
}

/// 简单限流：与上一条相同文案在 [`NOTICE_REPEAT_WINDOW`] 内不重复显示。
pub(crate) fn notice_allowed(
    last: &mut Option<(String, Instant)>,
    text: &str,
    now: Instant,
) -> bool {
    if let Some((previous, at)) = last
        && previous == text
        && now.saturating_duration_since(*at) < NOTICE_REPEAT_WINDOW
    {
        return false;
    }
    *last = Some((text.to_string(), now));
    true
}

pub(crate) async fn send_display_bubble(
    inner: &SessionInner,
    actions: &[Value],
) -> Result<(), String> {
    for action in actions {
        let base = next_capture_ntp_ms(inner).await;
        for capture_ms in capture_candidates(base) {
            if capture_ms > 0 {
                inner
                    .last_capture_ms
                    .fetch_max(capture_ms, Ordering::Relaxed);
            }
            let command_number = inner.commands.fetch_add(1, Ordering::Relaxed) + 1;
            let command_id = format!("cmd-{command_number}");
            lock(&inner.display_only).insert(command_id.clone());
            inner
                .control
                .register_command_gen(&command_id, inner.control.current_generation());
            let kind = action
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            inner
                .control
                .register_command(&command_id, kind, reply_text(action));
            send_display_command(inner, action, &command_id, capture_ms, true).await?;
        }
    }
    Ok(())
}

/// notice 专用动作：只取 `computer.ink` `text1`（不先 `annotations.clear`），经命令校验过滤。
pub(crate) fn notice_actions(inner: &SessionInner, text: &str) -> Vec<Value> {
    commands::reply_bubble_actions(text, inner.screen)
        .into_iter()
        .filter(|action| action["type"] == "computer.ink")
        .filter(|action| match commands::validate_command(action) {
            Ok(()) => true,
            Err(reason) => {
                log_event(inner, format!("planner_notice_rejected: {reason}"));
                false
            }
        })
        .collect()
}

/// 等待可用的抓拍毫秒（`next_capture_ntp_ms > 0`）；超时返回 0。
async fn wait_notice_capture(inner: &SessionInner, timeout: Duration) -> i64 {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let capture_ms = next_capture_ntp_ms(inner).await;
        if capture_ms > 0 {
            return capture_ms;
        }
        if tokio::time::Instant::now() >= deadline {
            return 0;
        }
        tokio::time::sleep(NOTICE_CAPTURE_POLL).await;
    }
}

/// planner 提示专用上屏通道（F3/F4）：只发 `computer.ink` `text1`，不清 say 气泡/画迹；
/// `display_only` + 世代登记 + `register_command(…, None)`（不回灌 `Observation::Reply`），
/// 不写 History；同一时刻只允许一条 notice 显示（`SessionInner::notice_lock` 串行）。
/// `capture_ms == 0` 时等待首帧/SR 至多 [`NOTICE_CAPTURE_TIMEOUT`]，超时记
/// `planner_notice_skipped capture_ms=0` 不发送。
pub(crate) async fn send_notice_bubble(inner: &SessionInner, text: &str) -> Result<(), String> {
    send_notice_bubble_with_timeout(inner, text, NOTICE_CAPTURE_TIMEOUT).await
}

pub(crate) async fn send_notice_bubble_with_timeout(
    inner: &SessionInner,
    text: &str,
    timeout: Duration,
) -> Result<(), String> {
    let _serial = inner.notice_lock.lock().await;
    let actions = notice_actions(inner, text);
    let Some(action) = actions.first() else {
        return Ok(());
    };
    let capture_ms = wait_notice_capture(inner, timeout).await;
    if capture_ms <= 0 {
        log_event(inner, "planner_notice_skipped capture_ms=0".to_string());
        return Ok(());
    }
    let command_number = inner.commands.fetch_add(1, Ordering::Relaxed) + 1;
    let command_id = format!("cmd-{command_number}");
    lock(&inner.display_only).insert(command_id.clone());
    inner
        .control
        .register_command_gen(&command_id, inner.control.current_generation());
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    inner.control.register_command(&command_id, kind, None);
    send_display_command(inner, action, &command_id, capture_ms, false).await
}
