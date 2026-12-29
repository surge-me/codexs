//! 外部服务上游转发：skydive / voice / cua / dictation（含 WebSocket 升级隧道）。
//!
//! 上游地址、密钥与模型来自 `fake_services.json` 的对应块；留空是显式 503 提示。
//! WebSocket 客户端握手与帧编解码在 `ws_client.rs`；标准 OpenAI 兼容适配在 `service_openai.rs`
//! 与 `voice_adapter.rs`；听写流式翻译器在 `dictation_translate.rs`（本模块负责上游 WS 握手与
//! 缓冲转写的 multipart 上传）。听写的 WebSocket 升级由 `router::serve_https` 在分发前转交
//! [`try_upgrade_proxy`]，非升级请求仍走 `dispatch_extra` 的 `dictation_proxy` 普通转发。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{HeaderMap, Response as HttpResponse};
use http_body_util::Full;
use hyper::upgrade::OnUpgrade;
use serde_json::Value;

use codexs_core::routes::match_route;

use crate::dictation_translate::{DEFAULT_CLOSE_TIMEOUT, Plan, UpstreamConn};
use crate::openai_url::{openai_url, ws_scheme_to_http};
use crate::router::{error_response, finalize_response};
use crate::state::{
    AppState, CODE_HANDLER_ERROR, EVENT_HANDLER_ERROR, EVENT_REQUEST, HandlerCtx, HandlerError,
    HandlerResponse, IncomingRequest, RequestLog,
};
use crate::upstream::{ParsedUrl, http_request};
use crate::ws_client::{
    HandshakeOutcome, IoStream, connect_upstream, host_header, perform_handshake, random_ws_key,
    write_handshake, ws_accept,
};

pub(crate) const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(120);
/// 听写上游连接 + WebSocket 握手的总超时。
const DICTATION_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
/// 缓冲转写失败消息长度上限。
const MAX_ERROR_CHARS: usize = 300;

static BOUNDARY_SEQ: AtomicU64 = AtomicU64::new(0);

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

// ---- 外部服务上游（skydive / voice / cua / prediction / dictation / images）----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceUpstream {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

/// 从 `fake_services.json` 的 `block` 块取上游地址、密钥与模型；缺块或空地址是 503 提示。
pub fn service_config(
    services: &Value,
    block: &str,
    label: &str,
) -> Result<ServiceUpstream, HandlerError> {
    let block_obj = services.get(block).and_then(Value::as_object);
    let base_url = block_obj
        .and_then(|b| b.get("base_url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    if base_url.is_empty() {
        return Err(HandlerError {
            status: 503,
            detail: format!(
                "{label} 接口未配置：请在 codexs-ui 的「模型与接口」页填写{label}接口地址（data/fake_services.json 的 {block}.base_url）"
            ),
        });
    }
    let field = |key: &str| {
        block_obj
            .and_then(|b| b.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Ok(ServiceUpstream {
        base_url,
        api_key: field("api_key"),
        model: field("model"),
    })
}

/// 转发头：`Content-Type` / `Accept`（若有）、`Authorization: Bearer`（key 非空）、
/// `{model_header}`（model 非空）。
pub fn service_headers(
    up: &ServiceUpstream,
    model_header: &str,
    content_type: Option<&str>,
    accept: Option<&str>,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    if let Some(ct) = content_type {
        headers.push(("Content-Type".to_string(), ct.to_string()));
    }
    if let Some(accept) = accept {
        headers.push(("Accept".to_string(), accept.to_string()));
    }
    if !up.api_key.is_empty() {
        headers.push((
            "Authorization".to_string(),
            format!("Bearer {}", up.api_key),
        ));
    }
    if !up.model.is_empty() {
        headers.push((model_header.to_string(), up.model.clone()));
    }
    headers
}

fn service_url(base_url: &str, path: &str, query: &str) -> String {
    let sep = if query.is_empty() { "" } else { "?" };
    format!("{base_url}{path}{sep}{query}")
}

async fn forward_service(
    ctx: &HandlerCtx<'_>,
    block: &str,
    label: &str,
    model_header: &str,
) -> Result<HandlerResponse, HandlerError> {
    let up = service_config(&ctx.runtime.services, block, label)?;
    let url = service_url(&up.base_url, ctx.path, ctx.query);
    let headers = service_headers(
        &up,
        model_header,
        header_str(ctx.headers, "content-type"),
        header_str(ctx.headers, "accept"),
    );
    let resp = http_request(&url, ctx.method, &headers, ctx.body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("{block} proxy error: {e}")))?;
    let content_type = header_value(&resp.headers, "content-type")
        .unwrap_or("application/json")
        .to_string();
    // Skydive 客户端要求 201 带 `OpenAI-Cache-Expires-At`（ISO8601 UTC）；上游给了就原样透传，缺了不补。
    // freefall 用 `cf-mitigated: challenge` 区分 Cloudflare 挑战，同样原样透传、缺了不补。
    let mut extra_headers = Vec::new();
    if block == "skydive"
        && let Some(value) = header_value(
            &resp.headers,
            crate::skydive::signaling::CACHE_EXPIRES_HEADER,
        )
    {
        extra_headers.push((
            crate::skydive::signaling::CACHE_EXPIRES_HEADER.to_string(),
            value.to_string(),
        ));
    }
    if block == "skydive"
        && let Some(value) = header_value(&resp.headers, "cf-mitigated")
    {
        extra_headers.push(("cf-mitigated".to_string(), value.to_string()));
    }
    Ok(HandlerResponse {
        status: resp.status,
        body: Bytes::from(resp.body),
        content_type: Some(content_type),
        cache_control: false,
        extra_headers,
    })
}

pub async fn skydive_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let cfg = codexs_core::skydive_config::SkydiveConfig::from_services(&ctx.runtime.services);
    if cfg.is_native() {
        return crate::skydive::handle_signaling(ctx).await;
    }
    if cfg.trimmed().base_url.is_empty() {
        return Err(HandlerError {
            status: 503,
            detail: "Skydive 接口未配置：请在 codexs-ui 的「Skydive」页把运行模式设为「Codexs 自己处理（用下面填的模型接口）」并填写主控模型接口地址（用第三方模型网关如 Magpie 就选这个），或改为「转发给外部 Skydive 服务」并填写外部 Skydive 服务地址（data/fake_services.json 的 skydive.base_url）"
                .to_string(),
        });
    }
    forward_service(ctx, "skydive", "Skydive", "X-Skydive-Model").await
}
pub async fn voice_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    crate::voice_adapter::voice_proxy(ctx).await
}
pub async fn cua_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    forward_service(ctx, "cua", "电脑操控实时通道", "X-Cua-Model").await
}
pub async fn dictation_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    forward_service(ctx, "dictation", "听写流式", "X-Dictation-Model").await
}

// ---- 听写流式 WebSocket 升级 ----

/// 仅处理 `Upgrade: websocket` 且路由 handler 为 `dictation_proxy` 的请求；其余返回 `None`。
pub async fn try_upgrade_proxy(
    state: &Arc<AppState>,
    req: &IncomingRequest,
    on_upgrade: OnUpgrade,
) -> Option<HttpResponse<Full<Bytes>>> {
    if !is_websocket_upgrade(&req.headers) {
        return None;
    }
    let runtime = state.runtime();
    let matched = match_route(&runtime.routes, &req.host, &req.method, &req.path)?;
    if matched.route.handler != "dictation_proxy" {
        return None;
    }
    let route_id = matched.route.id.clone();
    Some(dictation_ws(state, req, on_upgrade, route_id).await)
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    header_str(headers, "upgrade").is_some_and(|v| v.trim().eq_ignore_ascii_case("websocket"))
}

fn client_wants_dictation_protocol(headers: &HeaderMap) -> bool {
    header_str(headers, "sec-websocket-protocol").is_some_and(|value| {
        value
            .split(',')
            .any(|token| token.trim().eq_ignore_ascii_case("chatgpt-dictation"))
    })
}

async fn dictation_ws(
    state: &Arc<AppState>,
    req: &IncomingRequest,
    on_upgrade: OnUpgrade,
    route_id: String,
) -> HttpResponse<Full<Bytes>> {
    let started = Instant::now();
    let handler_name = "dictation_proxy".to_string();
    let outcome = dictation_ws_inner(state, req, on_upgrade, route_id.clone()).await;
    let duration = started.elapsed().as_millis() as u64;
    match outcome {
        Ok(resp) => {
            state.log_request(RequestLog::request(
                EVENT_REQUEST,
                &req.host,
                &req.method,
                &req.path,
                resp.status().as_u16(),
                duration,
                Some(route_id),
                Some(handler_name),
                None,
            ));
            resp
        }
        Err(err) => {
            let detail = err.detail;
            let mut event = RequestLog::event(EVENT_HANDLER_ERROR, Some(detail.clone()));
            event.host = req.host.clone();
            event.method = req.method.clone();
            event.path = req.path.clone();
            event.status = err.status;
            event.duration_ms = duration;
            event.route_id = Some(route_id.clone());
            event.handler = Some(handler_name.clone());
            event.error_code = Some(CODE_HANDLER_ERROR.to_string());
            state.log_event(event);
            state.log_request(RequestLog::request(
                EVENT_REQUEST,
                &req.host,
                &req.method,
                &req.path,
                err.status,
                duration,
                Some(route_id),
                Some(handler_name),
                Some(CODE_HANDLER_ERROR.to_string()),
            ));
            error_response(
                &req.method,
                err.status,
                CODE_HANDLER_ERROR,
                &detail,
                &req.host,
                &req.path,
            )
        }
    }
}

async fn dictation_ws_inner(
    state: &Arc<AppState>,
    req: &IncomingRequest,
    on_upgrade: OnUpgrade,
    route_id: String,
) -> Result<HttpResponse<Full<Bytes>>, HandlerError> {
    let runtime = state.runtime();
    let up = service_config(&runtime.services, "dictation", "听写流式")?;
    let client_key = header_str(&req.headers, "sec-websocket-key")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let Some(client_key) = client_key else {
        return Err(HandlerError {
            status: 400,
            detail: "缺少 Sec-WebSocket-Key 请求头".to_string(),
        });
    };
    let parsed = crate::dictation_translate::upstream_target(&up.base_url)
        .map_err(|e| HandlerError::upstream(format!("dictation 上游地址非法：{e}")))?;
    let (upstream, upstream_error) = match connect_dictation_upstream(&parsed, &up).await {
        Ok((stream, leftover)) => (Some(UpstreamConn { stream, leftover }), None),
        Err(reason) => (None, Some(reason)),
    };
    let accept = ws_accept(&client_key);
    let mut extra: Vec<(String, String)> = vec![
        ("upgrade".to_string(), "websocket".to_string()),
        ("connection".to_string(), "Upgrade".to_string()),
        ("sec-websocket-accept".to_string(), accept.clone()),
    ];
    if client_wants_dictation_protocol(&req.headers) {
        extra.push((
            "sec-websocket-protocol".to_string(),
            "chatgpt-dictation".to_string(),
        ));
    }
    let plan = Plan {
        upstream,
        upstream_error,
        up,
        state: Arc::clone(state),
        host: req.host.clone(),
        path: req.path.clone(),
        route_id,
        close_timeout: DEFAULT_CLOSE_TIMEOUT,
    };
    tokio::spawn(crate::dictation_translate::run(on_upgrade, plan));
    Ok(finalize_response(
        &req.method,
        101,
        Bytes::new(),
        None,
        false,
        &extra,
    ))
}

fn dictation_upstream_handshake(parsed: &ParsedUrl, up: &ServiceUpstream, key: &str) -> String {
    let mut handshake = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n",
        parsed.path_and_query,
        host_header(parsed),
    );
    if !up.api_key.is_empty() {
        handshake.push_str(&format!("Authorization: Bearer {}\r\n", up.api_key));
    }
    handshake.push_str("\r\n");
    handshake
}

/// 连接听写上游并完成 WS 握手：成功返回（流, leftover），任何失败返回原因串（转缓冲模式）。
async fn connect_dictation_upstream(
    parsed: &ParsedUrl,
    up: &ServiceUpstream,
) -> Result<(Box<dyn IoStream>, Vec<u8>), String> {
    let key = random_ws_key();
    let expected = ws_accept(&key);
    let handshake = dictation_upstream_handshake(parsed, up, &key);
    let work = async {
        let mut stream = connect_upstream(parsed).await?;
        write_handshake(stream.as_mut(), &handshake)
            .await
            .map_err(|e| e.detail)?;
        match perform_handshake(stream.as_mut()).await? {
            HandshakeOutcome::Upgrade {
                accept,
                protocol,
                leftover,
            } => {
                if accept == expected {
                    Ok((stream, leftover))
                } else {
                    Err(format!(
                        "上游 Sec-WebSocket-Accept 不匹配（subprotocol={protocol:?}）：{accept}"
                    ))
                }
            }
            HandshakeOutcome::Passthrough {
                status,
                content_type,
                body,
            } => {
                let summary = summarize_body(&body);
                Err(format!(
                    "上游握手返回 HTTP {status}（{content_type}）：{summary}"
                ))
            }
        }
    };
    tokio::time::timeout(DICTATION_HANDSHAKE_TIMEOUT, work)
        .await
        .map_err(|_| {
            format!(
                "上游连接或握手超时（{} 秒）",
                DICTATION_HANDSHAKE_TIMEOUT.as_secs()
            )
        })?
}

// ---- 听写缓冲转写上传（`/audio/transcriptions`）----

fn multipart_boundary() -> String {
    let seq = BOUNDARY_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    format!("----codexs-{}-{seq}", std::process::id())
}

fn push_form_text(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
        .as_bytes(),
    );
}

fn summarize_body(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    compact.chars().take(MAX_ERROR_CHARS).collect()
}

fn truncate_message(message: String) -> String {
    message.chars().take(MAX_ERROR_CHARS).collect()
}

/// 缓冲转写上传地址：`{base}/v1/audio/transcriptions`，`ws(s)://` 规范为 http(s)。
fn dictation_transcribe_url(base_url: &str) -> String {
    ws_scheme_to_http(&openai_url(base_url, "/audio/transcriptions"))
}

/// 把 WAV 上传到 `{base}/v1/audio/transcriptions`（multipart），成功返回 `text`。
pub(crate) async fn dictation_transcribe(
    up: &ServiceUpstream,
    language: Option<&str>,
    wav: &[u8],
) -> Result<String, String> {
    let url = dictation_transcribe_url(&up.base_url);
    let boundary = multipart_boundary();
    let mut body = Vec::with_capacity(wav.len() + 1024);
    let file_head = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    );
    body.extend_from_slice(file_head.as_bytes());
    body.extend_from_slice(wav);
    body.extend_from_slice(b"\r\n");
    let model = crate::dictation_translate::dictation_model(up);
    push_form_text(&mut body, &boundary, "model", &model);
    push_form_text(&mut body, &boundary, "response_format", "json");
    if let Some(language) = language {
        push_form_text(&mut body, &boundary, "language", language);
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let mut headers = vec![(
        "Content-Type".to_string(),
        format!("multipart/form-data; boundary={boundary}"),
    )];
    if !up.api_key.is_empty() {
        headers.push((
            "Authorization".to_string(),
            format!("Bearer {}", up.api_key),
        ));
    }
    let resp = http_request(&url, "POST", &headers, &body, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| truncate_message(format!("转写上游请求失败：{e}")))?;
    if resp.status != 200 {
        let summary = summarize_body(&resp.body);
        return Err(truncate_message(format!(
            "转写上游返回 HTTP {}：{summary}",
            resp.status
        )));
    }
    let value: Value = serde_json::from_slice(&resp.body).map_err(|e| {
        truncate_message(format!(
            "转写响应不是 JSON：{e}；{}",
            summarize_body(&resp.body)
        ))
    })?;
    match value.get("text").and_then(Value::as_str) {
        Some(text) => Ok(text.to_string()),
        None => Err(truncate_message(format!(
            "转写响应缺少 text 字段：{}",
            summarize_body(&resp.body)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            let key: http::HeaderName = name.parse().unwrap();
            map.insert(key, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn websocket_upgrade_header_is_trimmed_and_case_insensitive() {
        let ws = headers(&[("upgrade", " WebSocket ")]);
        let h2c = headers(&[("upgrade", "h2c")]);
        assert!(is_websocket_upgrade(&ws));
        assert!(!is_websocket_upgrade(&h2c));
        assert!(!is_websocket_upgrade(&HeaderMap::new()));
    }

    #[test]
    fn dictation_protocol_detection_matches_token() {
        let wanted = headers(&[(
            "sec-websocket-protocol",
            "openai-bearer.x, chatgpt-dictation",
        )]);
        assert!(client_wants_dictation_protocol(&wanted));
        let other = headers(&[("sec-websocket-protocol", "openai-bearer.x")]);
        assert!(!client_wants_dictation_protocol(&other));
        assert!(!client_wants_dictation_protocol(&HeaderMap::new()));
    }

    #[test]
    fn dictation_upstream_handshake_has_only_standard_openai_headers() {
        let parsed = crate::dictation_translate::upstream_target("https://api.openai.com").unwrap();
        let up = ServiceUpstream {
            base_url: "https://api.openai.com".to_string(),
            api_key: "sk-test".to_string(),
            model: "whisper-x".to_string(),
        };
        let handshake = dictation_upstream_handshake(&parsed, &up, "key-1");
        let expected = [
            "GET /v1/realtime?intent=transcription HTTP/1.1\r\n",
            "Host: api.openai.com\r\n",
            "Upgrade: websocket\r\n",
            "Connection: Upgrade\r\n",
            "Sec-WebSocket-Version: 13\r\n",
            "Sec-WebSocket-Key: key-1\r\n",
            "Authorization: Bearer sk-test\r\n",
        ];
        for line in expected {
            assert!(handshake.contains(line), "缺少行：{line:?}");
        }
        for absent in [
            "X-Dictation-Model",
            "Sec-WebSocket-Protocol",
            "Origin:",
            "User-Agent:",
            "model=",
        ] {
            assert!(!handshake.contains(absent), "不应出现 {absent}");
        }
        assert!(handshake.ends_with("\r\n\r\n"));
        let no_key = ServiceUpstream {
            base_url: "https://api.openai.com".to_string(),
            api_key: String::new(),
            model: String::new(),
        };
        assert!(!dictation_upstream_handshake(&parsed, &no_key, "k").contains("Authorization"));
    }

    #[test]
    fn dictation_transcribe_url_normalizes_ws_scheme_to_http() {
        assert_eq!(
            dictation_transcribe_url("wss://host/v1"),
            "https://host/v1/audio/transcriptions"
        );
        assert_eq!(
            dictation_transcribe_url("ws://127.0.0.1:9000"),
            "http://127.0.0.1:9000/v1/audio/transcriptions"
        );
        assert_eq!(
            dictation_transcribe_url("https://api.openai.com"),
            "https://api.openai.com/v1/audio/transcriptions"
        );
    }
}
