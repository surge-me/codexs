//! 实时语音 WebRTC 适配：把 Codex 的 calls / connections 请求翻译成标准 OpenAI GA
//! `POST /v1/realtime/calls`（multipart：`sdp` + `session`，`session.type = "realtime"`）。
//!
//! 客户端两类请求：
//! - `POST /backend-api/wham/realtime/calls`（`{sdp, session}`）→ 回 answer SDP（`application/sdp`）
//!   + `Location: /v1/realtime/calls/<call_id>`；
//! - `POST /realtime/v1/voice/connections`（`{app, transport:{type:"webrtc", sdp}}`）→ 回 JSON
//!   `{call_id, transport:{type:"webrtc", sdp}}`（call_id 以 `live_` 开头，calls 的 Location 末段以 `rtc_` 开头）。

use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use serde_json::{Map, Value, json};

use crate::openai_url::openai_url;
use crate::service_proxy::{UPSTREAM_TIMEOUT, service_config};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::upstream::http_request;

const CALLS_SUFFIX: &str = "/wham/realtime/calls";
const CONNECTIONS_SUFFIX: &str = "/realtime/v1/voice/connections";

static BOUNDARY_SEQ: AtomicU64 = AtomicU64::new(0);
static CALL_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceClass {
    Calls,
    Connections,
}

fn classify_path(path: &str) -> Option<VoiceClass> {
    if path.ends_with(CALLS_SUFFIX) {
        Some(VoiceClass::Calls)
    } else if path.ends_with(CONNECTIONS_SUFFIX) {
        Some(VoiceClass::Connections)
    } else {
        None
    }
}

fn next_seq(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed) + 1
}

/// calls 类：从客户端 `session` 对象复制，去掉 Codex 专用键，迁移 `voice` → `audio.output.voice`。
fn calls_session(body: &Value, up_model: &str) -> Value {
    let mut session = body
        .get("session")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for key in ["delegation", "initial_items", "voice_session_id"] {
        session.remove(key);
    }
    let voice = match session.get("voice") {
        Some(Value::String(voice)) => Some(voice.clone()),
        _ => None,
    };
    if let Some(voice) = voice {
        session.remove("voice");
        if !session.contains_key("audio") {
            session.insert("audio".to_string(), json!({"output": {"voice": voice}}));
        }
    }
    let has_type = session
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| !kind.is_empty());
    if !has_type {
        session.insert("type".to_string(), json!("realtime"));
    }
    if !up_model.is_empty() {
        session.insert("model".to_string(), json!(up_model));
    }
    Value::Object(session)
}

/// connections 类：`{type:"realtime", model?, audio:{output:{voice?}}}`。
fn connections_session(body: &Value, up_model: &str) -> Value {
    let app = body.get("app").and_then(Value::as_object);
    let app_str = |key: &str| {
        app.and_then(|a| a.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let model = if up_model.is_empty() {
        app_str("model")
    } else {
        up_model.to_string()
    };
    let voice = app_str("voice");
    let mut output = Map::new();
    if !voice.is_empty() {
        output.insert("voice".to_string(), json!(voice));
    }
    let mut session = Map::new();
    session.insert("type".to_string(), json!("realtime"));
    if !model.is_empty() {
        session.insert("model".to_string(), json!(model));
    }
    session.insert(
        "audio".to_string(),
        json!({"output": Value::Object(output)}),
    );
    Value::Object(session)
}

fn extract_sdp(body: &Value, class: VoiceClass) -> Option<&str> {
    let raw = match class {
        VoiceClass::Calls => body.get("sdp"),
        VoiceClass::Connections => body.get("transport").and_then(|t| t.get("sdp")),
    };
    raw.and_then(Value::as_str)
        .filter(|sdp| !sdp.trim().is_empty())
}

fn multipart_body(boundary: &str, sdp: &str, session_json: &str) -> Vec<u8> {
    format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"sdp\"\r\nContent-Type: application/sdp\r\n\r\n{sdp}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"session\"\r\nContent-Type: application/json\r\n\r\n{session_json}\r\n--{boundary}--\r\n"
    )
    .into_bytes()
}

/// 从上游 `Location` 头取 call_id：去掉 `?` 后的最后一段（空则回退生成）。
fn extract_call_id(location: &str) -> String {
    let path = location.split('?').next().unwrap_or("");
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 按客户端 zod 约束规整 call_id：calls 需 `rtc_` 前缀（`^rtc_[^/?#]+$`），
/// connections 需 `live_` 前缀（`^live_[a-zA-Z0-9_-]+$`）。
fn normalize_call_id(raw: &str, prefix: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix(prefix)
        && !rest.is_empty()
        && rest
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Some(trimmed.to_string());
    }
    let sanitized: String = trimmed
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
        .collect();
    if sanitized.is_empty() {
        return None;
    }
    Some(format!("{prefix}{sanitized}"))
}

pub async fn voice_proxy(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let up = service_config(&ctx.runtime.services, "voice", "实时语音")?;
    let Some(class) = classify_path(ctx.path) else {
        return Err(HandlerError {
            status: 404,
            detail: format!("voice: 未知路径 {}", ctx.path),
        });
    };
    let body: Value = serde_json::from_slice(ctx.body).unwrap_or(Value::Null);
    let Some(sdp) = extract_sdp(&body, class) else {
        return Err(HandlerError {
            status: 400,
            detail: "voice: 缺少 SDP offer".to_string(),
        });
    };
    let session = match class {
        VoiceClass::Calls => calls_session(&body, &up.model),
        VoiceClass::Connections => connections_session(&body, &up.model),
    };
    let boundary = format!(
        "----codexs-{}-{}",
        std::process::id(),
        next_seq(&BOUNDARY_SEQ)
    );
    let payload = multipart_body(&boundary, sdp, &session.to_string());
    let mut headers = vec![
        (
            "Content-Type".to_string(),
            format!("multipart/form-data; boundary={boundary}"),
        ),
        (
            "Accept".to_string(),
            "application/sdp, application/json".to_string(),
        ),
    ];
    if !up.api_key.is_empty() {
        headers.push((
            "Authorization".to_string(),
            format!("Bearer {}", up.api_key),
        ));
    }
    let url = openai_url(&up.base_url, "/realtime/calls");
    let resp = http_request(&url, "POST", &headers, &payload, UPSTREAM_TIMEOUT)
        .await
        .map_err(|e| HandlerError::upstream(format!("voice proxy error: {e}")))?;
    if !(200..300).contains(&resp.status) {
        let content_type = resp
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| "application/json".to_string());
        return Ok(HandlerResponse {
            status: resp.status,
            body: Bytes::from(resp.body),
            content_type: Some(content_type),
            cache_control: false,
            extra_headers: Vec::new(),
        });
    }
    let answer = String::from_utf8_lossy(&resp.body).into_owned();
    let prefix = match class {
        VoiceClass::Calls => "rtc_",
        VoiceClass::Connections => "live_",
    };
    let call_id = resp
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .map(|(_, value)| extract_call_id(value))
        .and_then(|id| normalize_call_id(&id, prefix))
        .unwrap_or_else(|| format!("{prefix}{}_{}", std::process::id(), next_seq(&CALL_SEQ)));
    match class {
        VoiceClass::Calls => Ok(HandlerResponse {
            status: 200,
            body: Bytes::from(answer),
            content_type: Some("application/sdp".to_string()),
            cache_control: false,
            extra_headers: vec![(
                "location".to_string(),
                format!("/v1/realtime/calls/{call_id}"),
            )],
        }),
        VoiceClass::Connections => Ok(HandlerResponse::json(&json!({
            "call_id": call_id,
            "transport": {"type": "webrtc", "sdp": answer},
        }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::handlers_extra4_tests::setup;

    fn voice_runtime(
        base_url: &str,
    ) -> (
        crate::handlers_extra4_tests::TempDir,
        codexs_core::config::CodexsConfig,
        crate::state::RuntimeData,
    ) {
        let (dir, cfg, mut runtime) = setup("voice-adapter");
        runtime.services = json!({
            "voice": {"base_url": base_url, "api_key": "sk-voice", "model": "gpt-realtime"}
        });
        (dir, cfg, runtime)
    }

    async fn call_voice(
        runtime: &crate::state::RuntimeData,
        cfg: &codexs_core::config::CodexsConfig,
        path: &str,
        body: &Value,
    ) -> Result<HandlerResponse, HandlerError> {
        let headers = HeaderMap::new();
        let bytes = body.to_string();
        let ctx = HandlerCtx {
            runtime,
            config: cfg,
            method: "POST",
            path,
            query: "",
            headers: &headers,
            body: bytes.as_bytes(),
        };
        voice_proxy(&ctx).await
    }

    #[test]
    fn calls_session_strips_codex_keys_moves_voice_and_overrides_model() {
        let body = json!({
            "sdp": "v=0",
            "session": {
                "delegation": {"type": "client"},
                "initial_items": [{"x": 1}],
                "voice_session_id": "vs-1",
                "instructions": "hi",
                "model": "client-model",
                "voice": "alloy",
            }
        });
        let session = calls_session(&body, "gpt-realtime");
        assert_eq!(session["type"], "realtime");
        assert_eq!(session["model"], "gpt-realtime");
        assert_eq!(session["instructions"], "hi");
        assert_eq!(session["audio"]["output"]["voice"], "alloy");
        assert!(session.get("delegation").is_none());
        assert!(session.get("initial_items").is_none());
        assert!(session.get("voice_session_id").is_none());
        assert!(session.get("voice").is_none());

        // 配置 model 为空时保留请求里的 model；已有 audio 时保留原 audio 但仍移除顶层 voice。
        let body = json!({
            "session": {"type": "realtime", "model": "client-model", "voice": "alloy", "audio": {"output": {"voice": "sage"}}}
        });
        let session = calls_session(&body, "");
        assert_eq!(session["model"], "client-model");
        assert_eq!(session["audio"]["output"]["voice"], "sage");
        assert!(session.get("voice").is_none(), "顶层 voice 必须移除");
    }

    #[test]
    fn connections_session_uses_config_or_app_model_and_voice() {
        let body = json!({
            "app": {"product": "codex", "model": "app-model", "voice": "coral"},
            "transport": {"type": "webrtc", "sdp": "v=0"},
        });
        let session = connections_session(&body, "gpt-realtime");
        assert_eq!(
            session,
            json!({"type": "realtime", "model": "gpt-realtime", "audio": {"output": {"voice": "coral"}}})
        );
        let session = connections_session(&body, "");
        assert_eq!(session["model"], "app-model");
        let body =
            json!({"app": {"product": "codex"}, "transport": {"type": "webrtc", "sdp": "v=0"}});
        let session = connections_session(&body, "");
        assert_eq!(
            session,
            json!({"type": "realtime", "audio": {"output": {}}})
        );
    }

    #[test]
    fn multipart_body_has_sdp_and_session_parts() {
        let body = multipart_body("B", "v=0 offer", "{\"type\":\"realtime\"}");
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--B\r\nContent-Disposition: form-data; name=\"sdp\"\r\nContent-Type: application/sdp\r\n\r\nv=0 offer\r\n"));
        assert!(text.contains(
            "name=\"session\"\r\nContent-Type: application/json\r\n\r\n{\"type\":\"realtime\"}\r\n"
        ));
        assert!(text.ends_with("--B--\r\n"));
    }

    #[test]
    fn extract_call_id_takes_last_segment_without_query() {
        assert_eq!(extract_call_id("/v1/realtime/calls/rti_123?x=1"), "rti_123");
        assert_eq!(extract_call_id("rti_456"), "rti_456");
        assert_eq!(extract_call_id(""), "");
    }

    #[test]
    fn normalize_call_id_enforces_client_prefixes() {
        assert_eq!(
            normalize_call_id("rtc_abc", "rtc_").as_deref(),
            Some("rtc_abc")
        );
        assert_eq!(
            normalize_call_id("rti_abc", "rtc_").as_deref(),
            Some("rtc_rti_abc")
        );
        assert_eq!(
            normalize_call_id("call-1", "live_").as_deref(),
            Some("live_call-1")
        );
        assert_eq!(normalize_call_id("", "rtc_"), None);
        assert_eq!(normalize_call_id("///", "live_"), None);
    }

    #[tokio::test]
    async fn missing_sdp_returns_400_and_unknown_path_404() {
        let (_dir, cfg, runtime) = voice_runtime("http://127.0.0.1:1");
        let err = call_voice(
            &runtime,
            &cfg,
            "/backend-api/wham/realtime/calls",
            &json!({"session": {}}),
        )
        .await
        .expect_err("缺少 SDP 应 400");
        assert_eq!(err.status, 400);
        assert_eq!(err.detail, "voice: 缺少 SDP offer");
        let err = call_voice(&runtime, &cfg, "/backend-api/other", &json!({"sdp": "v=0"}))
            .await
            .expect_err("未知路径应 404");
        assert_eq!(err.status, 404);
    }

    type Captured = (String, Vec<(String, String)>, Vec<u8>);

    /// 起本地假上游：读一个 HTTP 请求（头 + Content-Length 正文）→ 回 `reply`。
    async fn fake_upstream(reply: String) -> (String, tokio::task::JoinHandle<Captured>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let head_end = loop {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "上游未读到完整请求头");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let mut lines = head.split("\r\n");
            let request_line = lines.next().unwrap_or("").to_string();
            let headers: Vec<(String, String)> = lines
                .filter_map(|line| line.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                .collect();
            let length = headers
                .iter()
                .find(|(k, _)| k == "content-length")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(0);
            while buf.len() < head_end + 4 + length {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "上游未读到完整请求体");
                buf.extend_from_slice(&chunk[..n]);
            }
            let body = buf[head_end + 4..head_end + 4 + length].to_vec();
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
            (request_line, headers, body)
        });
        (format!("http://{addr}"), task)
    }

    #[tokio::test]
    async fn calls_posts_multipart_and_returns_sdp_with_location() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Type: application/sdp\r\nLocation: /v1/realtime/calls/rti_abc?x=1\r\nContent-Length: 10\r\n\r\nv=0 answer".to_string();
        let (base, upstream) = fake_upstream(reply).await;
        let (_dir, cfg, runtime) = voice_runtime(&base);
        let body = json!({
            "sdp": "v=0 offer",
            "session": {"delegation": {"type": "client"}, "initial_items": [], "voice_session_id": "vs", "voice": "alloy", "instructions": "hi"}
        });
        let resp = call_voice(&runtime, &cfg, "/backend-api/wham/realtime/calls", &body)
            .await
            .expect("calls 应成功");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.content_type.as_deref(), Some("application/sdp"));
        assert_eq!(resp.body, Bytes::from_static(b"v=0 answer"));
        assert_eq!(
            resp.extra_headers,
            vec![(
                "location".to_string(),
                "/v1/realtime/calls/rtc_rti_abc".to_string()
            )]
        );
        let (request_line, headers, sent) = upstream.await.unwrap();
        assert_eq!(request_line, "POST /v1/realtime/calls HTTP/1.1");
        let header = |name: &str| {
            headers
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(header("authorization"), Some("Bearer sk-voice"));
        assert_eq!(header("accept"), Some("application/sdp, application/json"));
        let content_type = header("content-type").unwrap();
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let boundary = content_type.trim_start_matches("multipart/form-data; boundary=");
        let text = String::from_utf8(sent).unwrap();
        assert!(text.contains(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"sdp\"\r\nContent-Type: application/sdp\r\n\r\nv=0 offer\r\n")));
        assert!(text.contains("name=\"session\"\r\nContent-Type: application/json\r\n\r\n"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        assert!(text.contains("\"type\":\"realtime\""));
        assert!(text.contains("\"model\":\"gpt-realtime\""));
        assert!(text.contains("\"audio\":{\"output\":{\"voice\":\"alloy\"}}"));
        assert!(text.contains("\"instructions\":\"hi\""));
        assert!(!text.contains("delegation"));
        assert!(!text.contains("initial_items"));
        assert!(!text.contains("voice_session_id"));
    }

    #[tokio::test]
    async fn connections_returns_json_with_call_id_and_generated_id_fallback() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Type: application/sdp\r\nContent-Length: 10\r\n\r\nv=0 answer".to_string();
        let (base, upstream) = fake_upstream(reply).await;
        let (_dir, cfg, runtime) = voice_runtime(&base);
        let body = json!({
            "app": {"product": "codex", "model": "app-model", "voice": "coral"},
            "transport": {"type": "webrtc", "sdp": "v=0 offer"},
        });
        let resp = call_voice(&runtime, &cfg, "/realtime/v1/voice/connections", &body)
            .await
            .expect("connections 应成功");
        assert_eq!(resp.status, 200);
        assert!(resp.extra_headers.is_empty());
        let json: Value = serde_json::from_slice(&resp.body).unwrap();
        assert!(
            json["call_id"]
                .as_str()
                .unwrap()
                .starts_with(&format!("live_{}_", std::process::id()))
        );
        assert_eq!(json["transport"]["type"], "webrtc");
        assert_eq!(json["transport"]["sdp"], "v=0 answer");
        let (_request_line, _headers, sent) = upstream.await.unwrap();
        let text = String::from_utf8(sent).unwrap();
        assert!(text.contains("\"type\":\"realtime\""));
        assert!(text.contains("\"model\":\"gpt-realtime\""));
        assert!(text.contains("\"voice\":\"coral\""));
    }

    #[tokio::test]
    async fn upstream_error_passes_through_status_body_and_content_type() {
        let reply = "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 15\r\n\r\n{\"error\":\"bad\"}".to_string();
        let (base, _upstream) = fake_upstream(reply).await;
        let (_dir, cfg, runtime) = voice_runtime(&base);
        let body = json!({"sdp": "v=0 offer", "session": {}});
        let resp = call_voice(&runtime, &cfg, "/backend-api/wham/realtime/calls", &body)
            .await
            .expect("非 2xx 应透传");
        assert_eq!(resp.status, 401);
        assert_eq!(resp.content_type.as_deref(), Some("application/json"));
        assert_eq!(resp.body, Bytes::from_static(b"{\"error\":\"bad\"}"));
        assert!(resp.extra_headers.is_empty());
    }

    #[tokio::test]
    async fn dispatch_voice_proxy_configured_reaches_adapter_for_both_paths() {
        let (_dir, cfg, runtime) = voice_runtime("http://x");
        let headers = HeaderMap::new();
        for path in [
            "/backend-api/wham/realtime/calls",
            "/realtime/v1/voice/connections",
        ] {
            let ctx = HandlerCtx {
                runtime: &runtime,
                config: &cfg,
                method: "POST",
                path,
                query: "",
                headers: &headers,
                body: b"{}",
            };
            let err = crate::handlers::dispatch("voice_proxy", &ctx)
                .await
                .expect("handler 已注册")
                .expect_err("缺 SDP 应 400");
            assert_eq!(
                (err.status, err.detail.as_str()),
                (400, "voice: 缺少 SDP offer"),
                "path={path}"
            );
        }
    }
}
