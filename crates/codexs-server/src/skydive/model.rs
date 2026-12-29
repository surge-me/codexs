//! Skydive 主控模型的 OpenAI 兼容客户端：chat/completions 与音频转写。
//!
//! 只做请求构造、HTTP 发送与响应解析；HTTP 走 `crate::upstream::http_request`，
//! 转写复用 `crate::service_proxy::dictation_transcribe`。

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use codexs_core::skydive_config::Endpoint;
use serde_json::{Value, json};

use crate::service_proxy::ServiceUpstream;

/// 主控 chat 请求默认超时。
pub const CHAT_TIMEOUT: Duration = Duration::from_secs(120);

/// 错误摘要最多保留的字符数。
const ERROR_BODY_CHARS: usize = 300;

/// 主控 chat 接口地址：`{base}/v1/chat/completions`（`ws(s)://` 规范为 http(s)）。
pub fn chat_url(base_url: &str) -> String {
    crate::openai_url::ws_scheme_to_http(&crate::openai_url::openai_url(
        base_url,
        "/chat/completions",
    ))
}

/// 构造 user 消息的 content 数组：文本、JPEG 帧（data URL）、可选 WAV 音频。
pub fn build_user_content(text: &str, frames: &[Arc<Vec<u8>>], audio_wav: Option<&[u8]>) -> Value {
    let mut content = Vec::with_capacity(1 + frames.len() + usize::from(audio_wav.is_some()));
    content.push(json!({"type": "text", "text": text}));
    for frame in frames {
        let encoded = STANDARD.encode(frame.as_slice());
        content.push(json!({
            "type": "image_url",
            "image_url": {"url": format!("data:image/jpeg;base64,{encoded}")},
        }));
    }
    if let Some(wav) = audio_wav {
        content.push(json!({
            "type": "input_audio",
            "input_audio": {"data": STANDARD.encode(wav), "format": "wav"},
        }));
    }
    Value::Array(content)
}

/// 组装消息数组：system；非空历史文本作为一条 user；最后一条 user 携带本轮 content。
pub fn build_messages(system: &str, history_text: &str, user_content: Value) -> Value {
    let mut messages = Vec::with_capacity(3);
    messages.push(json!({"role": "system", "content": system}));
    if !history_text.is_empty() {
        messages.push(json!({"role": "user", "content": history_text}));
    }
    messages.push(json!({"role": "user", "content": user_content}));
    Value::Array(messages)
}

fn summarize_body(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    compact.chars().take(ERROR_BODY_CHARS).collect()
}

fn extract_content(value: &Value) -> Result<String, String> {
    let content = value
        .pointer("/choices/0/message/content")
        .ok_or_else(|| "chat 响应缺少 choices[0].message.content".to_string())?;
    match content {
        Value::String(text) => Ok(text.clone()),
        Value::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                if part.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        out.push_str(text);
                    }
                }
            }
            Ok(out)
        }
        _ => Err("chat 响应 content 必须是字符串或数组".to_string()),
    }
}

/// 把 Skydive 9 档思考强度映射成 OpenAI 兼容 `reasoning_effort` 取值（标准词表 none/minimal/low/medium/high/xhigh）。
///
/// 标准词表没有的细分档位就近合并：`xlow` → `minimal`，`2xhigh`/`3xhigh`/`max` → `xhigh`；未知值返回 `None`（不发送）。
/// Magpie 的 `/v1/chat/completions` 同样优先读顶层 `reasoning_effort`（`none` 关思考，其余按模型档位拟合后转发上游），
/// 其它 OpenAI 兼容网关按各自支持的词表校验。
pub fn api_reasoning_effort(level: &str) -> Option<&'static str> {
    match level.trim().to_ascii_lowercase().as_str() {
        "none" => Some("none"),
        "xlow" => Some("minimal"),
        "low" => Some("low"),
        "medium" => Some("medium"),
        "high" => Some("high"),
        "xhigh" | "2xhigh" | "3xhigh" | "max" => Some("xhigh"),
        _ => None,
    }
}

/// 调用 OpenAI 兼容 `chat/completions`，返回 `choices[0].message.content` 文本。
///
/// `reasoning_effort` 非空时请求体带顶层 `"reasoning_effort"`（标准 OpenAI 字段，Magpie 也认）；`None` 时不带该键。
/// 非 200 响应返回 `Err`（含状态码与截断到约 300 字符的响应体）；JSON 解析失败、
/// 缺少 `content` 字段或字段类型不符同样返回 `Err`。
pub async fn chat_completion(
    ep: &Endpoint,
    messages: &Value,
    timeout: Duration,
    reasoning_effort: Option<&str>,
) -> Result<String, String> {
    let url = chat_url(&ep.base_url);
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if !ep.api_key.is_empty() {
        headers.push((
            "Authorization".to_string(),
            format!("Bearer {}", ep.api_key),
        ));
    }
    let mut body = json!({
        "model": ep.model.as_str(),
        "messages": messages,
        "temperature": 0.2,
        "stream": false,
    });
    if let Some(effort) = reasoning_effort {
        body["reasoning_effort"] = json!(effort);
    }
    let body_bytes = serde_json::to_vec(&body).map_err(|e| format!("构造 chat 请求失败：{e}"))?;
    let response = crate::upstream::http_request(&url, "POST", &headers, &body_bytes, timeout)
        .await
        .map_err(|e| format!("chat 上游请求失败：{e}"))?;
    if response.status != 200 {
        return Err(format!(
            "chat 上游返回 HTTP {}：{}",
            response.status,
            summarize_body(&response.body)
        ));
    }
    let value: Value =
        serde_json::from_slice(&response.body).map_err(|e| format!("chat 响应不是 JSON：{e}"))?;
    extract_content(&value)
}

/// 把 s16le 单声道 PCM 包成 44 字节 RIFF/WAVE 头 + 数据。
pub fn wav_from_pcm(pcm: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let riff_len = 36u32.saturating_add(data_len);
    let mut out = Vec::with_capacity(44 + pcm.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&sample_rate.saturating_mul(2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// 用 ASR 端点转写 WAV（复用 `service_proxy::dictation_transcribe`）。
pub async fn transcribe_wav(ep: &Endpoint, wav: &[u8]) -> Result<String, String> {
    let upstream = ServiceUpstream {
        base_url: ep.base_url.clone(),
        api_key: ep.api_key.clone(),
        model: ep.model.clone(),
    };
    crate::service_proxy::dictation_transcribe(&upstream, None, wav).await
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
