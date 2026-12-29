//! service_openai 的单元测试：预测（假上游 HTTP + rollout 文件）、图像路径映射、转写地址。

use codexs_core::config::CodexsConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::handlers;
use crate::handlers_extra4_tests::setup;
use crate::state::RuntimeData;

use super::*;

const PREDICTION_PATH: &str = "/backend-api/codex-app-server/prediction";

struct FakeRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl FakeRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("上游请求体不是 JSON")
    }
}

fn http_reply(status: u16, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// 起本地假上游：按顺序接受 `replies.len()` 个连接，逐个读完整请求、回对应响应，返回收到的请求列表。
async fn spawn_upstream(
    replies: Vec<String>,
) -> (String, tokio::task::JoinHandle<Vec<FakeRequest>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let head_end = loop {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "上游连接提前关闭");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let mut lines = head.split("\r\n");
            let request_line = lines.next().unwrap_or("");
            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let headers: Vec<(String, String)> = lines
                .filter_map(|line| {
                    line.split_once(':')
                        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                })
                .collect();
            let content_length = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(0);
            while buf.len() < head_end + 4 + content_length {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "上游请求体不完整");
                buf.extend_from_slice(&chunk[..n]);
            }
            let body = buf[head_end + 4..head_end + 4 + content_length].to_vec();
            let _ = socket.write_all(reply.as_bytes()).await;
            let _ = socket.flush().await;
            drop(socket);
            requests.push(FakeRequest {
                method,
                path,
                headers,
                body,
            });
        }
        requests
    });
    (format!("http://{addr}"), handle)
}

fn header_map(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        let key: http::HeaderName = name.parse().unwrap();
        map.insert(key, value.parse().unwrap());
    }
    map
}

async fn dispatch(
    handler: &str,
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    method: &str,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<HandlerResponse, HandlerError> {
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method,
        path,
        query: "",
        headers,
        body,
    };
    handlers::dispatch(handler, &ctx)
        .await
        .expect("handler 未注册")
}

fn rollout_message(role: &str, text: &str) -> Value {
    let kind = if role == "user" {
        "input_text"
    } else {
        "output_text"
    };
    json!({
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": role,
            "content": [{"type": kind, "text": text}],
        }
    })
}

fn write_session(cfg: &CodexsConfig, thread_id: &str, lines: &[Value]) {
    let dir = cfg.client.codex_home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("rollout-2026-12-26T00-00-00-{thread_id}.jsonl"));
    let mut text = String::new();
    for line in lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    std::fs::write(path, text).unwrap();
}

fn prediction_request(thread_id: &str, expected_turn_id: &str, trigger: Option<Value>) -> Value {
    let mut body = json!({
        "threadId": thread_id,
        "expectedTurnId": expected_turn_id,
    });
    if let Some(trigger) = trigger {
        body["generationTrigger"] = trigger;
    }
    body
}

#[tokio::test]
async fn prediction_adapts_rollout_to_chat_completions() {
    let (_dir, cfg, mut runtime) = setup("prediction-ok");
    let reply = http_reply(
        200,
        "application/json",
        r#"{"choices":[{"message":{"content":"\"继续\""}}]}"#,
    );
    let (base, upstream) = spawn_upstream(vec![reply]).await;
    runtime.services = json!({
        "prediction": {"base_url": base, "api_key": "k", "model": "pred-model"}
    });
    write_session(
        &cfg,
        "thread-1",
        &[
            rollout_message("user", "帮我写个函数"),
            rollout_message("assistant", "好的，写什么函数？"),
        ],
    );
    let body = prediction_request("thread-1", "turn-9", Some(json!({"kind": "auto"}))).to_string();
    let resp = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 200);
    let payload: Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(payload["suggestion"], "继续");
    assert_eq!(payload["sourceTurnId"], "turn-9");
    assert_eq!(payload["sourceThreadId"], "thread-1");
    assert_eq!(payload["model"], "pred-model");
    assert_eq!(payload["generationTrigger"], json!({"kind": "auto"}));
    let response_id = payload["responseId"].as_str().unwrap();
    assert!(
        response_id.starts_with(&format!("pred-{}-", std::process::id())),
        "responseId={response_id}"
    );
    let reqs = upstream.await.unwrap();
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/chat/completions");
    assert_eq!(req.header("Content-Type"), Some("application/json"));
    assert_eq!(req.header("Accept"), Some("application/json"));
    assert_eq!(req.header("Authorization"), Some("Bearer k"));
    let sent = req.json();
    assert_eq!(sent["model"], "pred-model");
    assert!(sent.get("max_tokens").is_none());
    assert!(sent.get("temperature").is_none());
    let messages = sent["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(
        messages[0]["content"],
        crate::prediction_adapter::SYSTEM_PROMPT
    );
    assert_eq!(
        messages[1],
        json!({"role": "user", "content": "帮我写个函数"})
    );
    assert_eq!(
        messages[2],
        json!({"role": "assistant", "content": "好的，写什么函数？"})
    );
}

#[tokio::test]
async fn prediction_response_ids_are_unique_and_trigger_defaults_null() {
    let (_dir, cfg, mut runtime) = setup("prediction-ids");
    let reply = || {
        http_reply(
            200,
            "application/json",
            r#"{"choices":[{"message":{"content":"继续"}}]}"#,
        )
    };
    let (base, upstream) = spawn_upstream(vec![reply(), reply()]).await;
    runtime.services = json!({
        "prediction": {"base_url": base, "api_key": "", "model": "m"}
    });
    write_session(&cfg, "thread-ids", &[rollout_message("user", "hi")]);
    let body = prediction_request("thread-ids", "turn-1", None).to_string();
    let headers = HeaderMap::new();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let resp = dispatch(
            "prediction_proxy",
            &runtime,
            &cfg,
            "POST",
            PREDICTION_PATH,
            &headers,
            body.as_bytes(),
        )
        .await
        .unwrap();
        assert_eq!(resp.status, 200);
        let payload: Value = serde_json::from_slice(&resp.body).unwrap();
        assert!(payload["generationTrigger"].is_null());
        ids.push(payload["responseId"].as_str().unwrap().to_string());
    }
    assert_ne!(ids[0], ids[1]);
    assert!(ids.iter().all(|id| id.starts_with("pred-")));
    let reqs = upstream.await.unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].header("Authorization"), None);
}

#[tokio::test]
async fn prediction_conversation_request_returns_404() {
    let (_dir, cfg, mut runtime) = setup("prediction-conv");
    runtime.services = json!({
        "prediction": {"base_url": "http://127.0.0.1:1", "api_key": "", "model": "m"}
    });
    let body = json!({"conversationId": "c1", "expectedMessageId": "m1"}).to_string();
    let resp = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 404);
    let payload: Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(payload["detail"], "prediction: 仅支持本地 thread 预测");
}

#[tokio::test]
async fn prediction_rejects_invalid_thread_and_missing_expected_turn() {
    let (_dir, cfg, mut runtime) = setup("prediction-invalid");
    runtime.services = json!({
        "prediction": {"base_url": "http://127.0.0.1:1", "api_key": "", "model": "m"}
    });
    let headers = HeaderMap::new();
    let long = "a".repeat(129);
    for bad in ["../escape", "a b", long.as_str()] {
        let body = json!({"threadId": bad, "expectedTurnId": "t"}).to_string();
        let resp = dispatch(
            "prediction_proxy",
            &runtime,
            &cfg,
            "POST",
            PREDICTION_PATH,
            &headers,
            body.as_bytes(),
        )
        .await
        .unwrap();
        assert_eq!(resp.status, 404, "threadId={bad:?}");
        let payload: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(payload["detail"], "prediction: threadId 非法");
    }
    for body in [
        json!({"threadId": "thread-1"}),
        json!({"threadId": "thread-1", "expectedTurnId": "  "}),
    ] {
        let text = body.to_string();
        let resp = dispatch(
            "prediction_proxy",
            &runtime,
            &cfg,
            "POST",
            PREDICTION_PATH,
            &headers,
            text.as_bytes(),
        )
        .await
        .unwrap();
        assert_eq!(resp.status, 404);
        let payload: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(payload["detail"], "prediction: 缺少 expectedTurnId");
    }
}

#[tokio::test]
async fn prediction_missing_model_returns_503() {
    let (_dir, cfg, mut runtime) = setup("prediction-nomodel");
    runtime.services = json!({
        "prediction": {"base_url": "http://127.0.0.1:1", "api_key": "k", "model": "  "}
    });
    let body = prediction_request("thread-1", "turn-1", None).to_string();
    let resp = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 503);
    let payload: Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(
        payload["detail"],
        "输入框预测 未填模型：请在 codexs-ui 的「模型与接口」页填写输入框预测的模型"
    );
}

#[tokio::test]
async fn prediction_missing_session_returns_404() {
    let (_dir, cfg, mut runtime) = setup("prediction-nosession");
    runtime.services = json!({
        "prediction": {"base_url": "http://127.0.0.1:1", "api_key": "", "model": "m"}
    });
    write_session(&cfg, "other-thread", &[rollout_message("user", "别的会话")]);
    let body = prediction_request("thread-1", "turn-1", None).to_string();
    let resp = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 404);
    let payload: Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(payload["detail"], "prediction: 找不到该会话的本地记录");
}

#[tokio::test]
async fn prediction_corrupt_rollout_returns_explicit_error() {
    let (_dir, cfg, mut runtime) = setup("prediction-corrupt");
    runtime.services = json!({"prediction": {"base_url": "http://127.0.0.1:1", "model": "m"}});
    let path = cfg.client.codex_home.join("sessions/a-b.jsonl.zst");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"not-zstd").unwrap();
    let body = prediction_request("b", "turn-1", None).to_string();
    let err = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap_err();
    assert!(err.status == 500 && err.detail.contains("rollout"));
}

#[tokio::test]
async fn prediction_upstream_error_returns_502_with_truncated_summary() {
    let (_dir, cfg, mut runtime) = setup("prediction-500");
    let reply = http_reply(500, "text/plain", &"e".repeat(400));
    let (base, upstream) = spawn_upstream(vec![reply]).await;
    runtime.services = json!({
        "prediction": {"base_url": base, "api_key": "k", "model": "m"}
    });
    write_session(&cfg, "thread-err", &[rollout_message("user", "hi")]);
    let body = prediction_request("thread-err", "turn-1", None).to_string();
    let err = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, 502);
    assert_eq!(
        err.detail,
        format!("prediction 上游返回 500：{}", "e".repeat(300))
    );
    assert_eq!(upstream.await.unwrap().len(), 1);
}

#[tokio::test]
async fn prediction_upstream_empty_suggestion_returns_404() {
    let (_dir, cfg, mut runtime) = setup("prediction-empty");
    let replies = vec![
        http_reply(
            200,
            "application/json",
            r#"{"choices":[{"message":{"content":"   "}}]}"#,
        ),
        http_reply(
            200,
            "application/json",
            r#"{"choices":[{"message":{"content":""}}]}"#,
        ),
        http_reply(200, "application/json", r#"{"choices":[]}"#),
    ];
    let (base, upstream) = spawn_upstream(replies).await;
    runtime.services = json!({
        "prediction": {"base_url": base, "api_key": "k", "model": "m"}
    });
    write_session(&cfg, "thread-empty", &[rollout_message("user", "hi")]);
    let body = prediction_request("thread-empty", "turn-1", None).to_string();
    let headers = HeaderMap::new();
    for _ in 0..3 {
        let resp = dispatch(
            "prediction_proxy",
            &runtime,
            &cfg,
            "POST",
            PREDICTION_PATH,
            &headers,
            body.as_bytes(),
        )
        .await
        .unwrap();
        assert_eq!(resp.status, 404);
        let payload: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(payload["detail"], "prediction: 上游没有给出建议");
    }
    assert_eq!(upstream.await.unwrap().len(), 3);
}

#[tokio::test]
async fn prediction_upstream_invalid_json_returns_502() {
    let (_dir, cfg, mut runtime) = setup("prediction-badjson");
    let (base, upstream) =
        spawn_upstream(vec![http_reply(200, "application/json", "not-json")]).await;
    runtime.services = json!({
        "prediction": {"base_url": base, "api_key": "k", "model": "m"}
    });
    write_session(&cfg, "thread-bad", &[rollout_message("user", "hi")]);
    let body = prediction_request("thread-bad", "turn-1", None).to_string();
    let err = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, 502);
    assert!(err.detail.contains("prediction 上游 JSON 解析失败"));
    assert_eq!(upstream.await.unwrap().len(), 1);
}

#[tokio::test]
async fn prediction_empty_history_still_sends_system_prompt() {
    let (_dir, cfg, mut runtime) = setup("prediction-nohist");
    let reply = http_reply(
        200,
        "application/json",
        r#"{"choices":[{"message":{"content":"继续"}}]}"#,
    );
    let (base, upstream) = spawn_upstream(vec![reply]).await;
    runtime.services = json!({
        "prediction": {"base_url": format!("{base}/v1"), "api_key": "k", "model": "m"}
    });
    write_session(
        &cfg,
        "thread-nohist",
        &[json!({"type": "session_meta", "payload": {}})],
    );
    let body = prediction_request("thread-nohist", "turn-1", None).to_string();
    let resp = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 200);
    let reqs = upstream.await.unwrap();
    let req = &reqs[0];
    assert_eq!(req.path, "/v1/chat/completions");
    let sent = req.json();
    let messages = sent["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(
        messages[0]["content"],
        crate::prediction_adapter::SYSTEM_PROMPT
    );
}

#[tokio::test]
async fn images_generations_and_edits_map_to_openai_paths() {
    for (path, want_path) in [
        (
            "/backend-api/codex/images/generations",
            "/v1/images/generations",
        ),
        ("/backend-api/codex/images/edits", "/v1/images/edits"),
    ] {
        let (_dir, cfg, mut runtime) = setup("images-path");
        let reply_body = r#"{"data":[{"b64_json":"abc"}]}"#;
        let (base, upstream) =
            spawn_upstream(vec![http_reply(200, "application/json", reply_body)]).await;
        runtime.services = json!({
            "images": {"base_url": base, "api_key": "k", "model": "cfg-model"}
        });
        let headers = header_map(&[
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ]);
        let body = br#"{"prompt":"a cat","model":"client-model"}"#;
        let resp = dispatch("images_proxy", &runtime, &cfg, "POST", path, &headers, body)
            .await
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body.as_ref(), reply_body.as_bytes());
        assert_eq!(resp.content_type.as_deref(), Some("application/json"));
        assert!(!resp.cache_control);
        assert!(resp.extra_headers.is_empty());

        let reqs = upstream.await.unwrap();
        assert_eq!(reqs.len(), 1);
        let req = &reqs[0];
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, want_path, "path={path}");
        assert_eq!(req.header("Content-Type"), Some("application/json"));
        assert_eq!(req.header("Accept"), Some("application/json"));
        assert_eq!(req.header("Authorization"), Some("Bearer k"));
        assert_eq!(req.header("X-Images-Model"), None);
        let sent = req.json();
        assert_eq!(sent["model"], "cfg-model");
        assert_eq!(sent["prompt"], "a cat");
    }
}

#[tokio::test]
async fn images_v1_base_headers_defaults_and_passthrough() {
    let (_dir, cfg, mut runtime) = setup("images-v1");
    let reply = http_reply(201, "text/plain", "created");
    let (base, upstream) = spawn_upstream(vec![reply]).await;
    runtime.services = json!({
        "images": {"base_url": format!("{base}/v1"), "api_key": "", "model": ""}
    });
    let body = br#"{"prompt":"raw"}"#;
    let resp = dispatch(
        "images_proxy",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/codex/images/edits",
        &HeaderMap::new(),
        body,
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 201);
    assert_eq!(resp.body.as_ref(), b"created");
    assert_eq!(resp.content_type.as_deref(), Some("text/plain"));
    assert!(!resp.cache_control);
    assert!(resp.extra_headers.is_empty());

    let reqs = upstream.await.unwrap();
    let req = &reqs[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/images/edits");
    assert!(!req.path.contains("/v1/v1"));
    assert_eq!(req.header("Content-Type"), Some("application/json"));
    assert_eq!(req.header("Accept"), None);
    assert_eq!(req.header("Authorization"), None);
    assert_eq!(req.header("X-Images-Model"), None);
    assert_eq!(req.body, body.to_vec());
}

#[tokio::test]
async fn transcribe_accepts_root_and_v1_base_urls() {
    for suffix in ["", "/v1"] {
        let (_dir, cfg, mut runtime) = setup("transcribe");
        let reply = http_reply(200, "application/json", r#"{"text":"你好"}"#);
        let (base, upstream) = spawn_upstream(vec![reply]).await;
        runtime.services = json!({
            "transcribe": {
                "base_url": format!("{base}{suffix}"),
                "api_key": "tk",
                "model": "whisper-1",
            }
        });
        let headers = header_map(&[("content-type", "multipart/form-data; boundary=b")]);
        let resp = dispatch(
            "transcribe",
            &runtime,
            &cfg,
            "POST",
            "/backend-api/transcribe",
            &headers,
            b"--b--",
        )
        .await
        .unwrap();
        assert_eq!(resp.status, 200);
        let payload: Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(payload, json!({"text": "你好"}));

        let reqs = upstream.await.unwrap();
        assert_eq!(reqs.len(), 1);
        let req = &reqs[0];
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/audio/transcriptions", "suffix={suffix:?}");
        assert_eq!(req.header("Authorization"), Some("Bearer tk"));
        assert_eq!(
            req.header("Content-Type"),
            Some("multipart/form-data; boundary=b")
        );
        assert_eq!(req.body, b"--b--".to_vec());
    }
}

#[tokio::test]
async fn transcribe_without_key_returns_empty_text() {
    let (_dir, cfg, mut runtime) = setup("transcribe-empty");
    runtime.services = json!({
        "transcribe": {"base_url": "http://127.0.0.1:1", "api_key": "", "model": ""}
    });
    let resp = dispatch(
        "transcribe",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/transcribe",
        &HeaderMap::new(),
        b"data",
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 200);
    let payload: Value = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(payload, json!({"text": ""}));
}

#[tokio::test]
async fn transcribe_upstream_non_200_returns_502() {
    let (_dir, cfg, mut runtime) = setup("transcribe-500");
    let (base, upstream) = spawn_upstream(vec![http_reply(500, "text/plain", "boom")]).await;
    runtime.services = json!({
        "transcribe": {"base_url": base, "api_key": "tk", "model": "whisper-1"}
    });
    let err = dispatch(
        "transcribe",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/transcribe",
        &HeaderMap::new(),
        b"data",
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, 502);
    assert!(err.detail.contains("transcribe upstream status 500"));
    assert_eq!(upstream.await.unwrap().len(), 1);
}

/// 假上游接受连接后立即断开，触发 `http_request` 网络错误。
async fn spawn_drop_upstream() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((socket, _)) = listener.accept().await {
            drop(socket);
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn upstream_network_error_returns_502() {
    let (_dir, cfg, mut runtime) = setup("net-error");
    let base = spawn_drop_upstream().await;
    runtime.services = json!({
        "images": {"base_url": base, "api_key": "k", "model": "m"},
        "prediction": {"base_url": base, "api_key": "k", "model": "m"},
    });
    let err = dispatch(
        "images_proxy",
        &runtime,
        &cfg,
        "POST",
        "/backend-api/codex/images/generations",
        &HeaderMap::new(),
        br#"{"prompt":"x"}"#,
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, 502);
    assert!(err.detail.contains("images proxy error"));

    write_session(&cfg, "thread-net", &[rollout_message("user", "hi")]);
    let body = prediction_request("thread-net", "turn-1", None).to_string();
    let err = dispatch(
        "prediction_proxy",
        &runtime,
        &cfg,
        "POST",
        PREDICTION_PATH,
        &HeaderMap::new(),
        body.as_bytes(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.status, 502);
    assert!(err.detail.contains("prediction proxy error"));
}

#[test]
fn override_model_rewrites_only_json_objects() {
    let body = override_model(br#"{"model":"client-model","prompt":"x"}"#, "cfg-model");
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["model"], "cfg-model");
    assert_eq!(parsed["prompt"], "x");
    for raw in [&b"not-json"[..], br#"[{"model":"x"}]"#] {
        assert_eq!(override_model(raw, "cfg-model"), raw.to_vec());
    }
    let original = br#"{"model":"client-model"}"#;
    assert_eq!(override_model(original, ""), original.to_vec());
}
