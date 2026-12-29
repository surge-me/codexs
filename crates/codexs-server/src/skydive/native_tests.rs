//! 原生 Skydive 后端测试：信令坏请求/配置/代理分支（本文件），
//! 本机回环 WebRTC E2E 在 `native_e2e_tests.rs`。

use codexs_core::config::CodexsConfig;
use codexs_core::skydive_config::SkydiveConfig;
use http::HeaderMap;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::handlers_extra4_tests::setup;
use crate::router::{SKYDIVE_OFFER_READ_LIMIT, body_limit};
use crate::service_proxy::skydive_proxy;
use crate::skydive::signaling::{
    CACHE_EXPIRES_HEADER, CACHE_EXPIRES_TTL_SECS, MAX_OFFER_BYTES, MAX_SESSION_BYTES,
    MAX_SNAPSHOT_BYTES, cache_expires_at, iso8601_utc, parse_input, parse_inspect, parse_screen,
};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse, MAX_BODY_BYTES, RuntimeData};

#[path = "native_e2e_tests.rs"]
mod e2e;

fn native_services() -> Value {
    json!({
        "skydive": {
            "mode": "native",
            "base_url": "http://127.0.0.1:9",
            "api_key": "test-key",
            "model": "main-model",
            "vision": false,
            "audio": "none",
            "asr": {"base_url": "", "api_key": "", "model": ""},
            "guardian": {"mode": "main"},
            "reasoning_effort": "medium",
            "speed": "balanced",
            "frame_interval_ms": 1000,
            "max_frames": 8
        }
    })
}

async fn call_proxy(
    runtime: &RuntimeData,
    cfg: &CodexsConfig,
    body: &[u8],
) -> Result<HandlerResponse, HandlerError> {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method: "POST",
        path: "/realtime/sd",
        query: "",
        headers: &headers,
        body,
    };
    skydive_proxy(&ctx).await
}

async fn call_json(runtime: &RuntimeData, cfg: &CodexsConfig, body: &[u8]) -> (u16, Value) {
    let response = call_proxy(runtime, cfg, body)
        .await
        .expect("信令应返回 HandlerResponse 而非 HandlerError");
    assert_eq!(response.content_type.as_deref(), Some("application/json"));
    assert!(!response.cache_control);
    let value: Value =
        serde_json::from_slice(&response.body).unwrap_or_else(|e| panic!("信令响应不是 JSON：{e}"));
    (response.status, value)
}

#[tokio::test]
async fn incomplete_native_config_returns_503() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-503");
    runtime.services = json!({"skydive": {"mode": "native"}});
    let err = call_proxy(&runtime, &cfg, b"{}").await.unwrap_err();
    assert_eq!(err.status, 503);
    assert!(
        err.detail
            .contains("Skydive 配置不完整（「Codexs 自己处理」模式）")
    );
    assert!(err.detail.contains("base_url"));
    assert!(err.detail.contains("model"));
}

#[tokio::test]
async fn proxy_mode_keeps_forwarding_branch() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-proxy");
    runtime.services = json!({"skydive": {"base_url": ""}});
    assert!(!SkydiveConfig::from_services(&runtime.services).is_native());
    let err = call_proxy(&runtime, &cfg, b"{}").await.unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("Skydive 接口未配置"));
    assert!(err.detail.contains("「Skydive」页"));
    assert!(err.detail.contains("Codexs 自己处理"));
}

#[tokio::test]
async fn rejects_malformed_bodies_with_400() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-400");
    runtime.services = native_services();
    let cases: [(&str, &str); 8] = [
        ("not json", "not valid JSON"),
        ("[]", "JSON object"),
        ("{}", "`session`"),
        (
            r#"{"session":{"type":"other","computer":{}},"transport":{"type":"webrtc","sdp":"x"}}"#,
            "`skydive`",
        ),
        (
            r#"{"session":{"type":"skydive"},"transport":{"type":"webrtc","sdp":"x"}}"#,
            "`computer`",
        ),
        (
            r#"{"session":{"type":"skydive","computer":{}}}"#,
            "`transport`",
        ),
        (
            r#"{"session":{"type":"skydive","computer":{}},"transport":{"type":"http","sdp":"x"}}"#,
            "`webrtc`",
        ),
        (
            r#"{"session":{"type":"skydive","computer":{}},"transport":{"type":"webrtc","sdp":""}}"#,
            "`sdp`",
        ),
    ];
    for (body, needle) in cases {
        let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
        assert_eq!(status, 400, "body={body}");
        let message = value["error"]["message"].as_str().unwrap_or("");
        assert!(
            message.contains(needle),
            "body={body} message={message:?} 应包含 {needle:?}"
        );
    }
}

#[test]
fn body_limit_is_route_aware() {
    assert_eq!(SKYDIVE_OFFER_READ_LIMIT, 12 * 1024 * 1024);
    assert_eq!(MAX_BODY_BYTES, 4 * 1024 * 1024);
    assert_eq!(
        body_limit("chatgpt.com", "POST", "/realtime/sd"),
        SKYDIVE_OFFER_READ_LIMIT
    );
    assert_eq!(
        body_limit("chatgpt.com", "*", "/realtime/sd"),
        SKYDIVE_OFFER_READ_LIMIT
    );
    assert_eq!(
        body_limit("chatgpt.com", "POST", "/realtime/cua"),
        MAX_BODY_BYTES
    );
    assert_eq!(
        body_limit("ab.chatgpt.com", "POST", "/realtime/sd"),
        MAX_BODY_BYTES
    );
}

#[tokio::test]
async fn rejects_oversized_offer_with_413() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-413");
    runtime.services = native_services();
    let body = vec![b' '; MAX_OFFER_BYTES + 512 * 1024];
    let (status, value) = call_json(&runtime, &cfg, &body).await;
    assert_eq!(status, 413);
    assert_eq!(
        value["error"]["message"],
        "The Skydive offer exceeds the 10 MiB limit."
    );
}

#[tokio::test]
async fn accepts_4_5_mib_offer_at_handler_and_returns_400() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-4_5mib");
    runtime.services = native_services();
    let mut body =
        br#"{"session":{"type":"skydive","computer":{}},"transport":{"type":"http","sdp":"x"},"pad":""#
            .to_vec();
    body.extend(vec![b' '; 4 * 1024 * 1024 + 512 * 1024]);
    body.extend_from_slice(br#""}"#);
    assert!(body.len() > MAX_BODY_BYTES);
    assert!(body.len() < MAX_OFFER_BYTES);
    let (status, value) = call_json(&runtime, &cfg, &body).await;
    assert_eq!(status, 400);
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("`webrtc`")
    );
}

async fn spawn_fake_upstream(
    body: &'static str,
    expires: Option<&'static str>,
    cf_mitigated: Option<&'static str>,
) -> (String, tokio::sync::oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let head_end = loop {
            let Ok(n) = stream.read(&mut chunk).await else {
                return;
            };
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut content_length = 0usize;
        for line in head.lines().skip(1) {
            if let Some((name, value)) = line.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
        let body_start = head_end + 4;
        while buf.len() < body_start + content_length {
            let Ok(n) = stream.read(&mut chunk).await else {
                break;
            };
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let end = buf.len().min(body_start + content_length);
        let request_body = String::from_utf8_lossy(&buf[body_start..end]).to_string();
        let _ = tx.send(format!("{head}\n\n{request_body}"));
        let expires_line = match expires {
            Some(value) => format!("OpenAI-Cache-Expires-At: {value}\r\n"),
            None => String::new(),
        };
        let cf_line = match cf_mitigated {
            Some(value) => format!("cf-mitigated: {value}\r\n"),
            None => String::new(),
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{expires_line}{cf_line}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;
    });
    (format!("http://127.0.0.1:{}", addr.port()), rx)
}

#[test]
fn parse_screen_reads_model_coordinate_space_from_context() {
    // 真机 offer 的 session.context 首两行（2026-12-27 实测；第三行是默认保存目录，与解析无关）。
    let real =
        "Screen 1024×576, inspect 1504×846.\nDefault text1 SIZE=10.7\nDefault save folder: <dir>";
    assert_eq!(parse_screen(Some(real)), Some((1024, 576)));
    assert_eq!(
        parse_screen(Some("Screen 1920x1080, inspect 1504x846.")),
        Some((1920, 1080))
    );
    assert_eq!(parse_screen(Some("Screen 1280X720")), Some((1280, 720)));
    assert_eq!(
        parse_screen(Some("prefix Screen 800×600 suffix")),
        Some((800, 600))
    );

    assert_eq!(parse_screen(None), None);
    assert_eq!(parse_screen(Some("")), None);
    assert_eq!(parse_screen(Some("inspect 1504×846.")), None);
    assert_eq!(parse_screen(Some("Screen 1024×")), None);
    assert_eq!(parse_screen(Some("Screen ×576")), None);
    assert_eq!(parse_screen(Some("Screen 1024*576")), None);
    assert_eq!(parse_screen(Some("Screen 0×576")), None);
    assert_eq!(parse_screen(Some("Screen 1024×0")), None);
    assert_eq!(
        parse_screen(Some("Screen 16384×16384")),
        Some((16384, 16384))
    );
    assert_eq!(parse_screen(Some("Screen 16385×576")), None);
    assert_eq!(parse_screen(Some("Screen 1024×16385")), None);
    assert_eq!(parse_screen(Some("Screen 99999999×576")), None);
    assert_eq!(parse_screen(Some("Screen 1024×99999999")), None);
}

#[test]
fn parse_screen_falls_back_to_controlling_a_size() {
    assert_eq!(
        parse_screen(Some("You are controlling a 1024x576 display.")),
        Some((1024, 576))
    );
    assert_eq!(
        parse_screen(Some("controlling a 1920X1080 display")),
        Some((1920, 1080))
    );
    assert_eq!(
        parse_screen(Some("controlling a 800×600 screen")),
        Some((800, 600))
    );
    // Screen 形态优先；Screen 解析失败时才用兜底。
    assert_eq!(
        parse_screen(Some("Screen 1024×576, controlling a 1920x1080")),
        Some((1024, 576))
    );
    assert_eq!(
        parse_screen(Some("Screen 0×576, controlling a 1920x1080")),
        Some((1920, 1080))
    );
    assert_eq!(parse_screen(Some("controlling a 0x576")), None);
    assert_eq!(parse_screen(Some("controlling a 1024x0")), None);
    assert_eq!(
        parse_screen(Some("controlling a 16384x16384")),
        Some((16384, 16384))
    );
    assert_eq!(parse_screen(Some("controlling a 16385x576")), None);
    assert_eq!(parse_screen(Some("controlling a 1024x16385")), None);
    assert_eq!(parse_screen(Some("controlling a 99999999x576")), None);
    assert_eq!(parse_screen(Some("controlling a 1024x99999999")), None);
    assert_eq!(parse_screen(Some("controlling a 1024x")), None);
    assert_eq!(parse_screen(Some("controlling a 1024*576")), None);
}

#[test]
fn parse_inspect_reads_frame_pixel_size_from_context() {
    let real =
        "Screen 1024×576, inspect 1504×846.\nDefault text1 SIZE=10.7\nDefault save folder: <dir>";
    assert_eq!(parse_inspect(Some(real)), Some((1504, 846)));
    assert_eq!(
        parse_inspect(Some("Screen 1920x1080, inspect 2560x1440.")),
        Some((2560, 1440))
    );
    assert_eq!(parse_inspect(Some("inspect 800X600")), Some((800, 600)));
    // 缺 inspect 段或格式不符返回 None（不影响会话，只是不告知模型 Frame size）。
    assert_eq!(parse_inspect(None), None);
    assert_eq!(parse_inspect(Some("Screen 1024×576")), None);
    assert_eq!(parse_inspect(Some("inspect 1504×")), None);
    assert_eq!(parse_inspect(Some("inspect 0×846")), None);
    assert_eq!(parse_inspect(Some("inspect 1504×99999999")), None);
}

#[test]
fn iso8601_utc_formats_known_vectors() {
    assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso8601_utc(1798383706), "2026-12-27T15:01:46Z");
    assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(iso8601_utc(1_709_164_800), "2024-02-29T00:00:00Z");
}

#[test]
fn cache_expires_at_is_ttl_in_the_future() {
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_798_383_706);
    let value = cache_expires_at(now);
    assert_eq!(value, iso8601_utc(1_798_383_706 + CACHE_EXPIRES_TTL_SECS));
    assert_eq!(value, "2026-12-27T15:06:46Z");
    assert_eq!(value.len(), 20, "必须是 YYYY-MM-DDTHH:MM:SSZ");
    assert!(value.ends_with('Z'));
}

#[tokio::test]
async fn proxy_mode_forwards_request_to_upstream() {
    let upstream_body = r#"{"ok":true,"source":"fake-upstream"}"#;
    let (base_url, rx) =
        spawn_fake_upstream(upstream_body, Some("2026-12-27T15:30:00Z"), None).await;
    let (_dir, cfg, mut runtime) = setup("skydive-proxy-forward");
    runtime.services = json!({
        "skydive": {"base_url": base_url, "api_key": "k", "model": "m"}
    });
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        "application/json".parse().unwrap(),
    );
    headers.insert(http::header::ACCEPT, "application/json".parse().unwrap());
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "POST",
        path: "/realtime/sd",
        query: "a=1",
        headers: &headers,
        body: br#"{"hello":"skydive"}"#,
    };
    let response = skydive_proxy(&ctx)
        .await
        .expect("proxy 分支应转发并返回上游响应");
    assert_eq!(response.status, 200);
    assert_eq!(response.content_type.as_deref(), Some("application/json"));
    assert!(!response.cache_control);
    assert_eq!(response.body.as_ref(), upstream_body.as_bytes());
    assert_eq!(
        response.extra_headers,
        vec![(
            CACHE_EXPIRES_HEADER.to_string(),
            "2026-12-27T15:30:00Z".to_string()
        )],
        "上游的 OpenAI-Cache-Expires-At 必须透传给客户端"
    );

    let received = tokio::time::timeout(std::time::Duration::from_secs(5), rx)
        .await
        .expect("等待假上游请求超时")
        .expect("假上游未收到请求");
    let (head, body) = received.split_once("\n\n").expect("请求缺少头体分隔");
    let mut lines = head.lines();
    assert_eq!(lines.next(), Some("POST /realtime/sd?a=1 HTTP/1.1"));
    let headers_lower: Vec<String> = lines.map(|line| line.to_ascii_lowercase()).collect();
    for expected in [
        "authorization: bearer k",
        "x-skydive-model: m",
        "content-type: application/json",
        "accept: application/json",
    ] {
        assert!(
            headers_lower.iter().any(|line| line == expected),
            "缺少请求头 {expected:?}：{headers_lower:?}"
        );
    }
    assert_eq!(body, r#"{"hello":"skydive"}"#);
}

#[tokio::test]
async fn proxy_mode_omits_expires_header_when_upstream_has_none() {
    let upstream_body = r#"{"ok":true}"#;
    let (base_url, _rx) = spawn_fake_upstream(upstream_body, None, None).await;
    let (_dir, cfg, mut runtime) = setup("skydive-proxy-no-expires");
    runtime.services = json!({
        "skydive": {"base_url": base_url, "api_key": "k", "model": "m"}
    });
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "POST",
        path: "/realtime/sd",
        query: "",
        headers: &headers,
        body: br#"{"hello":"skydive"}"#,
    };
    let response = skydive_proxy(&ctx)
        .await
        .expect("proxy 分支应转发并返回上游响应");
    assert_eq!(response.status, 200);
    assert_eq!(response.body.as_ref(), upstream_body.as_bytes());
    assert!(
        response.extra_headers.is_empty(),
        "上游没有 OpenAI-Cache-Expires-At 时不得凭空补头：{:?}",
        response.extra_headers
    );
}

#[tokio::test]
async fn validates_input_items_and_text_limits() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-input");
    runtime.services = native_services();
    let base = r#"{"session":{"type":"skydive","computer":{},"input":INPUT},"transport":{"type":"webrtc","sdp":"x"}}"#;

    let nine = json!(vec![
        json!({"type": "message", "content": {"type": "input_text", "text": "hi"}});
        9
    ]);
    let body = base.replace("INPUT", &nine.to_string());
    let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
    assert_eq!(status, 400);
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("`input`")
    );

    let long = "a".repeat(2049);
    let one = json!([{"type": "message", "content": {"type": "input_text", "text": long}}]);
    let body = base.replace("INPUT", &one.to_string());
    let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
    assert_eq!(status, 400);
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("2048")
    );

    for bad in [
        json!({"not": "array"}),
        json!([{"content": 1}]),
        json!(["text"]),
    ] {
        let body = base.replace("INPUT", &bad.to_string());
        let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
        assert_eq!(status, 400, "input={bad}");
        assert!(value["error"]["message"].as_str().is_some());
    }
}

#[tokio::test]
async fn accept_offer_failure_returns_500_with_reason() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-offer");
    runtime.services = native_services();
    let body = json!({
        "session": {
            "type": "skydive",
            "computer": {"platform": "windows"},
            "input": [{"type": "message", "content": {"type": "input_text", "text": "hello"}}]
        },
        "transport": {"type": "webrtc", "dcid": 0, "sdp": "not a valid sdp"}
    })
    .to_string();
    let err = call_proxy(&runtime, &cfg, body.as_bytes())
        .await
        .unwrap_err();
    assert_eq!(err.status, 500);
    assert!(err.detail.contains("Skydive WebRTC offer 处理失败"));
    assert!(!err.detail.is_empty());
}

#[test]
fn parse_input_accepts_object_and_array_content() {
    // 真机对象形态不变。
    let object = json!([{
        "type": "message",
        "content": {"type": "input_text", "text": "hi"}
    }]);
    assert_eq!(parse_input(Some(&object)).unwrap(), "hi");

    // 数组单元素（freefall 形态）。
    let single = json!([{
        "type": "message",
        "content": [{"type": "input_text", "text": "hello"}]
    }]);
    assert_eq!(parse_input(Some(&single)).unwrap(), "hello");

    // 空数组 → 空串。
    let empty = json!([{"type": "message", "content": []}]);
    assert_eq!(parse_input(Some(&empty)).unwrap(), "");

    // 数组项 text:null 视为缺省跳过（与对象形态一致）→ 空串。
    let null_text = json!([{
        "type": "message",
        "content": [{"type": "input_text", "text": null}]
    }]);
    assert_eq!(parse_input(Some(&null_text)).unwrap(), "");

    // 多项只取首个 input_text 且 text 为字符串的项；非 input_text 项跳过。
    let multi = json!([{
        "type": "message",
        "content": [
            {"type": "input_image", "image_url": "x"},
            {"type": "input_text", "text": "first"},
            {"type": "input_text", "text": "second"}
        ]
    }]);
    assert_eq!(parse_input(Some(&multi)).unwrap(), "first");

    // 数组元素非对象 → Err。
    let bad_elem = json!([{"type": "message", "content": ["text"]}]);
    assert!(parse_input(Some(&bad_elem)).is_err());

    // text 非字符串 → Err。
    let bad_text = json!([{"type": "message", "content": [{"type": "input_text", "text": 5}]}]);
    assert!(parse_input(Some(&bad_text)).is_err());

    // 数组内文本同样受 2048 字节上限约束。
    let long = "a".repeat(2049);
    let too_long = json!([{
        "type": "message",
        "content": [{"type": "input_text", "text": long}]
    }]);
    let err = parse_input(Some(&too_long)).unwrap_err();
    assert!(err.contains("2048"));
}

#[tokio::test]
async fn handler_accepts_array_input_content() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-input-array");
    runtime.services = native_services();
    let body = json!({
        "session": {
            "type": "skydive",
            "computer": {},
            "input": [{
                "type": "message",
                "content": [{"type": "input_text", "text": "hello"}]
            }]
        },
        "transport": {"type": "webrtc", "dcid": 0, "sdp": "x"}
    })
    .to_string();
    // 数组 content 不再被 input 校验 400 拒绝，而是走到 offer 解析（sdp 非法 → 500）。
    let err = call_proxy(&runtime, &cfg, body.as_bytes())
        .await
        .unwrap_err();
    assert_eq!(err.status, 500);
    assert!(err.detail.contains("Skydive WebRTC offer 处理失败"));
}

#[tokio::test]
async fn rejects_oversized_session_and_snapshot() {
    let (_dir, cfg, mut runtime) = setup("skydive-sig-size-limits");
    runtime.services = native_services();

    // session 对象序列化 > 8 MiB → 413。
    let session_pad = "a".repeat(MAX_SESSION_BYTES);
    let body = json!({
        "session": {"type": "skydive", "computer": {}, "pad": session_pad},
        "transport": {"type": "webrtc", "sdp": "x"}
    })
    .to_string();
    assert!(body.len() < MAX_OFFER_BYTES);
    let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
    assert_eq!(status, 413);
    assert_eq!(
        value["error"]["message"],
        "The Skydive session exceeds the 8 MiB limit."
    );

    // state_snapshot 序列化 > 7 MiB → 400。
    let snapshot_pad = "b".repeat(MAX_SNAPSHOT_BYTES);
    let body = json!({
        "session": {
            "type": "skydive",
            "computer": {},
            "state_snapshot": {"revision": 1, "pad": snapshot_pad}
        },
        "transport": {"type": "webrtc", "sdp": "x"}
    })
    .to_string();
    assert!(body.len() < MAX_OFFER_BYTES);
    let (status, value) = call_json(&runtime, &cfg, body.as_bytes()).await;
    assert_eq!(status, 400);
    assert_eq!(
        value["error"]["message"],
        "The Skydive task snapshot exceeds the 7 MiB limit."
    );
}

#[tokio::test]
async fn proxy_mode_forwards_cf_mitigated_header() {
    let upstream_body = r#"{"error":"challenge"}"#;
    let (base_url, _rx) = spawn_fake_upstream(
        upstream_body,
        Some("2026-12-27T15:30:00Z"),
        Some("challenge"),
    )
    .await;
    let (_dir, cfg, mut runtime) = setup("skydive-proxy-cf-mitigated");
    runtime.services = json!({
        "skydive": {"base_url": base_url, "api_key": "k", "model": "m"}
    });
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime: &runtime,
        config: &cfg,
        method: "POST",
        path: "/realtime/sd",
        query: "",
        headers: &headers,
        body: br#"{"hello":"skydive"}"#,
    };
    let response = skydive_proxy(&ctx)
        .await
        .expect("proxy 分支应转发并返回上游响应");
    assert_eq!(response.status, 200);
    assert_eq!(
        response.extra_headers,
        vec![
            (
                CACHE_EXPIRES_HEADER.to_string(),
                "2026-12-27T15:30:00Z".to_string()
            ),
            ("cf-mitigated".to_string(), "challenge".to_string()),
        ],
        "上游的 OpenAI-Cache-Expires-At 与 cf-mitigated 都必须原样透传给客户端"
    );
}
