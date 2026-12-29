//! 标准 OpenAI 兼容接口适配：输入框预测走 chat/completions、图像生成/编辑路径映射
//! （转写在 `handlers_extra.rs`）。

use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use http::HeaderMap;
use serde_json::{Map, Value, json};

use crate::handlers::parse_json_body;
use crate::openai_url::{openai_images_url, openai_url};
use crate::prediction_adapter::{
    build_chat_request, extract_suggestion, find_session_file, load_session_messages,
    truncate_chars, valid_thread_id,
};
use crate::service_proxy::{UPSTREAM_TIMEOUT, service_config};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::upstream::http_request;

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// 顶层带 `detail` 的响应体（预测客户端按状态码判「无预测」，detail 用于排障）。
fn detail_response(status: u16, detail: &str) -> HandlerResponse {
    HandlerResponse {
        status,
        body: json!({"detail": detail}).to_string().into(),
        content_type: Some("application/json".to_string()),
        cache_control: true,
        extra_headers: Vec::new(),
    }
}

fn push_bearer(headers: &mut Vec<(String, String)>, api_key: &str) {
    if !api_key.is_empty() {
        headers.push(("Authorization".to_string(), format!("Bearer {api_key}")));
    }
}

/// 预测响应 `responseId` 的递增序号（`AtomicU64` 保证唯一非空）。
static NEXT_RESPONSE_ID: AtomicU64 = AtomicU64::new(1);

// ---- 输入框预测（cloud composer prediction）----

pub async fn prediction_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let up = service_config(&ctx.runtime.services, "prediction", "输入框预测")?;
    let request = match parse_json_body(ctx.body) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    let thread_id = request
        .get("threadId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if thread_id.is_empty() {
        return Ok(detail_response(404, "prediction: 仅支持本地 thread 预测"));
    }
    if !valid_thread_id(thread_id) {
        return Ok(detail_response(404, "prediction: threadId 非法"));
    }
    let expected_turn_id = request
        .get("expectedTurnId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if expected_turn_id.is_empty() {
        return Ok(detail_response(404, "prediction: 缺少 expectedTurnId"));
    }
    if up.model.is_empty() {
        return Ok(detail_response(
            503,
            "输入框预测 未填模型：请在 codexs-ui 的「模型与接口」页填写输入框预测的模型",
        ));
    }
    let generation_trigger = request
        .get("generationTrigger")
        .cloned()
        .unwrap_or(Value::Null);
    let Some(session_path) = find_session_file(&ctx.config.client.codex_home, thread_id) else {
        return Ok(detail_response(404, "prediction: 找不到该会话的本地记录"));
    };
    let history = match load_session_messages(&session_path) {
        Ok(history) => history,
        Err(e) => {
            return Err(HandlerError::internal(format!(
                "prediction 读取会话 rollout 失败（{}）：{e}",
                session_path.display()
            )));
        }
    };
    let payload = build_chat_request(&up.model, &history);
    let body = serde_json::to_vec(&payload)
        .map_err(|e| HandlerError::internal(format!("prediction 请求序列化失败：{e}")))?;
    let url = openai_url(&up.base_url, "/chat/completions");
    let mut headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    push_bearer(&mut headers, &up.api_key);
    let resp = http_request(&url, "POST", &headers, &body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("prediction proxy error: {e}")))?;
    if resp.status != 200 {
        let summary = truncate_chars(String::from_utf8_lossy(&resp.body).trim(), 300);
        return Err(HandlerError {
            status: 502,
            detail: format!("prediction 上游返回 {}：{}", resp.status, summary),
        });
    }
    let parsed: Value = serde_json::from_slice(&resp.body)
        .map_err(|e| HandlerError::upstream(format!("prediction 上游 JSON 解析失败：{e}")))?;
    let content = parsed
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    let suggestion = extract_suggestion(content);
    if suggestion.is_empty() {
        return Ok(detail_response(404, "prediction: 上游没有给出建议"));
    }
    let seq = NEXT_RESPONSE_ID.fetch_add(1, Ordering::Relaxed);
    Ok(HandlerResponse::json(&json!({
        "suggestion": suggestion,
        "responseId": format!("pred-{}-{seq}", std::process::id()),
        "sourceTurnId": expected_turn_id,
        "sourceThreadId": thread_id,
        "model": up.model,
        "generationTrigger": generation_trigger,
    })))
}

// ---- 图像生成/编辑（imagegen）----

/// 当 `model` 非空且请求体是 JSON 对象时覆盖 `model` 字段并重编码；否则原样返回。
fn override_model(body: &[u8], model: &str) -> Vec<u8> {
    if model.is_empty() {
        return body.to_vec();
    }
    let Some(Value::Object(mut obj)) = parse_json_body(body) else {
        return body.to_vec();
    };
    obj.insert("model".to_string(), Value::String(model.to_string()));
    serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| body.to_vec())
}

pub async fn images_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let up = service_config(&ctx.runtime.services, "images", "图像生成")?;
    let edits = ctx.path.ends_with("/images/edits");
    let url = openai_images_url(&up.base_url, edits);
    let body = override_model(ctx.body, &up.model);
    let request_content_type =
        header_str(ctx.headers, "content-type").unwrap_or("application/json");
    let mut headers = vec![("Content-Type".to_string(), request_content_type.to_string())];
    if let Some(accept) = header_str(ctx.headers, "accept") {
        headers.push(("Accept".to_string(), accept.to_string()));
    }
    push_bearer(&mut headers, &up.api_key);
    let resp = http_request(&url, "POST", &headers, &body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("images proxy error: {e}")))?;
    let content_type = header_value(&resp.headers, "content-type")
        .unwrap_or("application/json")
        .to_string();
    Ok(HandlerResponse {
        status: resp.status,
        body: Bytes::from(resp.body),
        content_type: Some(content_type),
        cache_control: false,
        extra_headers: Vec::new(),
    })
}

#[cfg(test)]
#[path = "service_openai_tests.rs"]
mod tests;
