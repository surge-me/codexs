//! `skydive::model` 的单元测试（由 `model.rs` 以 `#[path]` 引入）。

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use codexs_core::skydive_config::Endpoint;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use super::*;

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).await.expect("read request");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]);
            let content_length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.trim().eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// 起一个只响应一次的本地假 HTTP 服务；返回（base_url, 读到的完整请求文本）。
async fn serve_once(status: u16, body: &'static str) -> (String, JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind fake server");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let request = read_http_request(&mut stream).await;
        let reason = if status == 200 { "OK" } else { "Error" };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(response.as_bytes())
            .await
            .expect("write response");
        stream.flush().await.expect("flush response");
        let _ = stream.shutdown().await;
        request
    });
    (format!("http://{addr}"), handle)
}

fn endpoint(base_url: String, api_key: &str, model: &str) -> Endpoint {
    Endpoint {
        base_url,
        api_key: api_key.to_string(),
        model: model.to_string(),
    }
}

#[test]
fn chat_url_appends_endpoint_and_normalizes_ws_scheme() {
    assert_eq!(
        chat_url("https://api.openai.com"),
        "https://api.openai.com/v1/chat/completions"
    );
    assert_eq!(
        chat_url("https://api.openai.com/v1"),
        "https://api.openai.com/v1/chat/completions"
    );
    assert_eq!(
        chat_url("wss://host.example/v1"),
        "https://host.example/v1/chat/completions"
    );
    assert_eq!(
        chat_url("ws://127.0.0.1:9000"),
        "http://127.0.0.1:9000/v1/chat/completions"
    );
}

#[test]
fn build_user_content_text_only() {
    let content = build_user_content("hello", &[], None);
    assert_eq!(content, json!([{"type": "text", "text": "hello"}]));
}

#[test]
fn build_user_content_includes_jpeg_frames_and_wav_audio() {
    let first = Arc::new(vec![0xFF, 0xD8, 0xFF, 0xE0]);
    let second = Arc::new(vec![0xFF, 0xD8, 0x01]);
    let wav = b"RIFF....WAVE".to_vec();
    let content = build_user_content("look", &[first.clone(), second.clone()], Some(&wav));
    let parts = content.as_array().expect("content array");
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0], json!({"type": "text", "text": "look"}));
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(
        parts[1]["image_url"]["url"],
        format!(
            "data:image/jpeg;base64,{}",
            STANDARD.encode(first.as_slice())
        )
    );
    assert_eq!(
        parts[2]["image_url"]["url"],
        format!(
            "data:image/jpeg;base64,{}",
            STANDARD.encode(second.as_slice())
        )
    );
    assert_eq!(parts[3]["type"], "input_audio");
    assert_eq!(parts[3]["input_audio"]["data"], STANDARD.encode(&wav));
    assert_eq!(parts[3]["input_audio"]["format"], "wav");
}

#[test]
fn build_messages_orders_system_history_and_user_content() {
    let user = json!([{"type": "text", "text": "hi"}]);
    let with_history = build_messages("sys", "[user] earlier", user.clone());
    let messages = with_history.as_array().expect("messages array");
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0], json!({"role": "system", "content": "sys"}));
    assert_eq!(
        messages[1],
        json!({"role": "user", "content": "[user] earlier"})
    );
    assert_eq!(messages[2], json!({"role": "user", "content": user}));

    let no_history = build_messages("sys", "", json!([{"type": "text", "text": "x"}]));
    let messages = no_history.as_array().expect("messages array");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[1]["role"], "user");
}

#[test]
fn wav_from_pcm_writes_riff_header_and_samples() {
    let pcm = [1i16, -2, 300, i16::MIN];
    let wav = wav_from_pcm(&pcm, 48_000);
    assert_eq!(wav.len(), 44 + pcm.len() * 2);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 8);
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(u32::from_le_bytes(wav[16..20].try_into().unwrap()), 16);
    assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
    assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 96_000);
    assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 2);
    assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
    assert_eq!(&wav[36..40], b"data");
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
    for (index, sample) in pcm.iter().enumerate() {
        let start = 44 + index * 2;
        let decoded = i16::from_le_bytes(wav[start..start + 2].try_into().unwrap());
        assert_eq!(decoded, *sample);
    }
}

#[test]
fn wav_from_pcm_empty_has_header_only() {
    let wav = wav_from_pcm(&[], 16_000);
    assert_eq!(wav.len(), 44);
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
    assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 32_000);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 0);
}

#[tokio::test]
async fn chat_completion_returns_string_content_and_sends_request_body() {
    let (base, handle) = serve_once(
        200,
        r#"{"choices":[{"message":{"role":"assistant","content":"hello there"}}]}"#,
    )
    .await;
    let ep = endpoint(base, "sk-test", "model-a");
    let messages = json!([{"role": "user", "content": "ping"}]);
    let content = chat_completion(&ep, &messages, Duration::from_secs(5), None)
        .await
        .expect("chat completion");
    assert_eq!(content, "hello there");

    let request = handle.await.expect("server task");
    assert!(
        request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"),
        "request={request}"
    );
    assert!(request.contains("\r\nContent-Type: application/json\r\n"));
    assert!(request.contains("\r\nAuthorization: Bearer sk-test\r\n"));
    let (_, body) = request.split_once("\r\n\r\n").expect("request body");
    let sent: Value = serde_json::from_str(body).expect("json body");
    assert_eq!(sent["model"], "model-a");
    assert_eq!(sent["temperature"], 0.2);
    assert_eq!(sent["stream"], false);
    assert_eq!(sent["messages"], messages);
}

#[test]
fn api_reasoning_effort_maps_skydive_levels_to_openai_values() {
    for (level, expected) in [
        ("none", Some("none")),
        ("xlow", Some("minimal")),
        ("low", Some("low")),
        ("medium", Some("medium")),
        ("high", Some("high")),
        ("xhigh", Some("xhigh")),
        ("2xhigh", Some("xhigh")),
        ("3xhigh", Some("xhigh")),
        ("max", Some("xhigh")),
        (" HIGH ", Some("high")),
        ("turbo", None),
        ("", None),
    ] {
        assert_eq!(api_reasoning_effort(level), expected, "level={level:?}");
    }
}

#[tokio::test]
async fn chat_completion_sends_reasoning_effort_when_given() {
    let (base, handle) = serve_once(
        200,
        r#"{"choices":[{"message":{"role":"assistant","content":"ok"}}]}"#,
    )
    .await;
    let ep = endpoint(base, "", "m");
    let content = chat_completion(
        &ep,
        &json!([{"role": "user", "content": "ping"}]),
        Duration::from_secs(5),
        Some("xhigh"),
    )
    .await
    .expect("chat completion");
    assert_eq!(content, "ok");
    let request = handle.await.expect("server task");
    let (_, body) = request.split_once("\r\n\r\n").expect("request body");
    let sent: Value = serde_json::from_str(body).expect("json body");
    assert_eq!(sent["reasoning_effort"], "xhigh");
    assert!(
        sent.get("reasoning").is_none(),
        "只发标准 reasoning_effort，不发 reasoning 对象"
    );
}

#[tokio::test]
async fn chat_completion_omits_reasoning_effort_when_none() {
    let (base, handle) = serve_once(
        200,
        r#"{"choices":[{"message":{"role":"assistant","content":"ok"}}]}"#,
    )
    .await;
    let ep = endpoint(base, "", "m");
    chat_completion(
        &ep,
        &json!([{"role": "user", "content": "ping"}]),
        Duration::from_secs(5),
        None,
    )
    .await
    .expect("chat completion");
    let request = handle.await.expect("server task");
    let (_, body) = request.split_once("\r\n\r\n").expect("request body");
    let sent: Value = serde_json::from_str(body).expect("json body");
    assert!(sent.get("reasoning_effort").is_none());
}

#[tokio::test]
async fn chat_completion_joins_array_content_parts() {
    let (base, handle) = serve_once(
        200,
        r#"{"choices":[{"message":{"content":[{"type":"text","text":"part-1 "},{"type":"image_url","image_url":{"url":"data:x"}},{"type":"text","text":"part-2"}]}}]}"#,
    )
    .await;
    let ep = endpoint(base, "", "m");
    let content = chat_completion(
        &ep,
        &json!([{"role": "user", "content": "x"}]),
        Duration::from_secs(5),
        None,
    )
    .await
    .expect("chat completion");
    assert_eq!(content, "part-1 part-2");
    let request = handle.await.expect("server task");
    assert!(!request.contains("Authorization:"));
}

#[tokio::test]
async fn chat_completion_reports_http_error_with_status_and_body() {
    let (base, handle) = serve_once(503, r#"{"error":"overloaded"}"#).await;
    let ep = endpoint(base, "", "m");
    let err = chat_completion(&ep, &json!([]), Duration::from_secs(5), None)
        .await
        .expect_err("http error");
    assert!(err.contains("503"), "err={err}");
    assert!(err.contains("overloaded"), "err={err}");
    let _ = handle.await;
}

#[tokio::test]
async fn chat_completion_truncates_long_error_body() {
    let long_body: &'static str = Box::leak("x".repeat(1_000).into_boxed_str());
    let (base, _handle) = serve_once(500, long_body).await;
    let ep = endpoint(base, "", "m");
    let err = chat_completion(&ep, &json!([]), Duration::from_secs(5), None)
        .await
        .expect_err("http error");
    assert!(err.contains("500"), "err={err}");
    assert_eq!(err.matches('x').count(), 300);
}

#[tokio::test]
async fn chat_completion_rejects_invalid_json_and_missing_content() {
    let (base, _handle) = serve_once(200, "not-json").await;
    let ep = endpoint(base, "", "m");
    let err = chat_completion(&ep, &json!([]), Duration::from_secs(5), None)
        .await
        .expect_err("invalid json");
    assert!(err.contains("JSON"), "err={err}");

    let (base, _handle) = serve_once(200, r#"{"choices":[]}"#).await;
    let ep = endpoint(base, "", "m");
    let err = chat_completion(&ep, &json!([]), Duration::from_secs(5), None)
        .await
        .expect_err("missing content");
    assert!(err.contains("choices[0].message.content"), "err={err}");
}

#[tokio::test]
async fn transcribe_wav_posts_multipart_and_returns_text() {
    let (base, handle) = serve_once(200, r#"{"text":"hello voice"}"#).await;
    let ep = endpoint(base, "sk-asr", "asr-1");
    let wav = wav_from_pcm(&[0i16; 480], 48_000);
    let text = transcribe_wav(&ep, &wav).await.expect("transcribe");
    assert_eq!(text, "hello voice");
    let request = handle.await.expect("server task");
    assert!(
        request.starts_with("POST /v1/audio/transcriptions HTTP/1.1\r\n"),
        "request={request}"
    );
    assert!(request.contains("multipart/form-data; boundary="));
    assert!(request.contains("Authorization: Bearer sk-asr\r\n"));
    assert!(request.contains("name=\"model\""));
    assert!(request.contains("asr-1"));
    assert!(request.contains("filename=\"audio.wav\""));
}
