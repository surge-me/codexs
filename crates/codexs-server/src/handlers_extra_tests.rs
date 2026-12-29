//! handlers_extra 的单元测试（从 handlers_extra.rs 拆出，保持单文件 ≤800 行）。

use super::*;
use crate::upstream::{parse_http_response, parse_url};

#[test]
fn parse_url_handles_scheme_port_path_and_query() {
    let url =
        parse_url("http://127.0.0.1:3425/backend-api/codex/models?client_version=0.180.0").unwrap();
    assert_eq!(url.scheme, "http");
    assert_eq!(url.host, "127.0.0.1");
    assert_eq!(url.port, 3425);
    assert_eq!(
        url.path_and_query,
        "/backend-api/codex/models?client_version=0.180.0"
    );
    let url = parse_url("https://api.example.test").unwrap();
    assert_eq!(url.port, 443);
    assert_eq!(url.path_and_query, "/");
    assert!(parse_url("ftp://x").is_err());
    assert!(parse_url("no-scheme").is_err());
}

#[test]
fn parse_http_response_reads_content_length_and_chunked() {
    let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
    let resp = parse_http_response(raw).unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(
        header_value(&resp.headers, "content-type"),
        Some("application/json")
    );
    assert_eq!(resp.body, b"{\"ok\":true}");

    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
    let resp = parse_http_response(chunked).unwrap();
    assert_eq!(resp.body, b"hello world");
    assert!(parse_http_response(b"garbage").is_err());
}

#[test]
fn mcp_jsonrpc_matches_legacy_shapes() {
    let init =
        jsonrpc_reply(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "local-fake-mcp");
    let tools = jsonrpc_reply(br#"{"id":null,"method":"tools/list"}"#).unwrap();
    assert!(tools["id"].is_null());
    assert_eq!(tools["result"], json!({"tools": []}));
    let other = jsonrpc_reply(br#"{"id":"x","method":"unknown"}"#).unwrap();
    assert_eq!(other["result"], json!({}));
    assert!(jsonrpc_reply(br#"{"method":"tools/list"}"#).is_none());
    assert!(jsonrpc_reply(b"not-json").is_none());
    assert!(jsonrpc_reply(b"").is_none());
}

#[test]
fn pricing_config_maps_country_and_currency_codes() {
    assert_eq!(pricing_country_config("us")["country_code"], "US");
    assert_eq!(pricing_country_config("")["country_code"], "US");
    let jpy = pricing_country_config("JPY");
    assert_eq!(jpy["currency_config"]["symbol_code"], "JPY");
    assert_eq!(jpy["currency_config"]["minor_unit_exponent"], 0);
    // 旧表只认货币码 / EU 国家 / GB / CH；国家码 JP 不在表内 → USD。
    assert_eq!(
        pricing_country_config("JP")["currency_config"]["symbol_code"],
        "USD"
    );
    let de = pricing_country_config("DE");
    assert_eq!(de["currency_config"]["symbol_code"], "EUR");
    assert_eq!(de["currency_config"]["minor_unit_exponent"], 2);
    assert_eq!(
        pricing_country_config("GB")["currency_config"]["symbol_code"],
        "GBP"
    );
    assert_eq!(
        pricing_country_config("CH")["currency_config"]["symbol_code"],
        "CHF"
    );
    assert_eq!(
        pricing_country_config("KRW")["currency_config"]["symbol_code"],
        "KRW"
    );
    assert_eq!(
        pricing_country_config("KRW")["currency_config"]["minor_unit_exponent"],
        0
    );
    assert_eq!(
        pricing_country_config("XX")["currency_config"]["symbol_code"],
        "USD"
    );
    assert_eq!(
        pricing_country_config("JP")["currency_config"]["amount_per_credit"],
        0.01
    );
}

#[test]
fn model_mappings_follow_legacy_rules() {
    let raw = json!({"models": [
        {"slug": "m1", "display_name": "Model One", "description": "d",
         "supported_reasoning_levels": [
             {"effort": "low", "description": "fast"},
             {"effort": "high"},
             {"effort": "high", "description": "dup"},
             {"reasoningEffort": "max"}
         ], "default_reasoning_level": "high", "max_tokens": 9000, "priority": 7},
        {"slug": "m1", "display_name": "Dup"},
        {"slug": "m2", "supported_reasoning_efforts": [{"reasoning_effort": "none"}]}
    ]});
    let wham = wham_models_from_raw(&raw);
    let models = wham["models"].as_array().unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["slug"], "m1");
    assert_eq!(models[0]["display_name"], "Model One");
    assert_eq!(models[0]["visibility"], "list");
    assert_eq!(models[0]["priority"], 7);
    assert_eq!(models[0]["default_reasoning_level"], "high");
    assert_eq!(
        models[0]["supported_reasoning_levels"][0],
        json!({"effort": "low", "description": "fast"})
    );
    assert_eq!(
        models[0]["supported_reasoning_levels"][1],
        json!({"effort": "high", "description": ""})
    );
    assert_eq!(
        models[0]["supported_reasoning_levels"][2],
        json!({"effort": "high", "description": "dup"})
    );
    assert_eq!(
        models[0]["supported_reasoning_levels"][3],
        json!({"effort": "max", "description": ""})
    );
    assert_eq!(models[1]["priority"], 3);
    assert_eq!(models[1]["default_reasoning_level"], "high");

    let catalog = models_catalog_from_raw(&raw);
    let cat_models = catalog["models"].as_array().unwrap();
    assert_eq!(cat_models.len(), 2);
    assert_eq!(cat_models[0]["title"], "Model One");
    assert_eq!(cat_models[0]["default_thinking_effort"], "extended");
    assert_eq!(cat_models[0]["max_tokens"], 9000);
    assert_eq!(cat_models[0]["priority"], 1);
    let efforts = cat_models[0]["thinking_efforts"].as_array().unwrap();
    assert_eq!(efforts.len(), 3);
    assert_eq!(
        efforts[0],
        json!({"thinking_effort": "min", "full_label": "低", "short_label": "低"})
    );
    assert_eq!(efforts[1]["thinking_effort"], "extended");
    assert_eq!(efforts[2]["thinking_effort"], "max");
    assert_eq!(cat_models[1]["default_thinking_effort"], "extended");
    assert_eq!(
        cat_models[1]["thinking_efforts"][0]["thinking_effort"],
        "zero"
    );
    assert_eq!(catalog["default_model_slug"], "m1");
    assert_eq!(
        catalog["internal_groups"][0]["model_ids"],
        json!(["m1", "m2"])
    );
}

#[test]
fn magpie_config_requires_block_and_base_url() {
    assert!(magpie_config(&json!({})).is_err());
    assert!(magpie_config(&json!({"magpie": {"base_url": ""}})).is_err());
    let cfg = magpie_config(
        &json!({"magpie": {"base_url": "http://127.0.0.1:3425/", "token": "magpie"}}),
    )
    .unwrap();
    assert_eq!(cfg.base_url, "http://127.0.0.1:3425");
    assert_eq!(cfg.token, "magpie");
}

#[test]
fn dedupe_backend_models_keeps_first_slug_and_hides_entries() {
    let raw = json!({"models": [
        {"slug": "xiaoyiwork/a", "display_name": "A", "visibility": "list", "priority": 1,
         "supported_reasoning_levels": [{"effort": "high", "description": "h"}]},
        {"slug": "xiaoyiwork/b", "display_name": "B", "visibility": "list", "priority": 2},
        {"slug": "xiaoyiwork/a", "display_name": "A plugin", "visibility": "list", "priority": 101},
        {"slug": "xiaoyiwork/b", "display_name": "B plugin", "visibility": "list", "priority": 102},
        {"slug": "xiaoyiwork/a", "display_name": "A again", "visibility": "list", "priority": 201}
    ]});
    let out = dedupe_backend_models(raw.to_string().as_bytes()).expect("应能整理模型列表");
    let doc: Value = serde_json::from_slice(&out).unwrap();
    let models = doc["models"].as_array().unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["slug"], "xiaoyiwork/a");
    assert_eq!(models[0]["display_name"], "A");
    assert_eq!(models[0]["visibility"], "hide");
    assert_eq!(models[0]["priority"], 1);
    assert_eq!(models[0]["supported_reasoning_levels"][0]["effort"], "high");
    assert_eq!(models[1]["slug"], "xiaoyiwork/b");
    assert_eq!(models[1]["display_name"], "B");
    assert_eq!(models[1]["visibility"], "hide");
}

#[test]
fn dedupe_backend_models_keeps_slugless_and_passes_through_non_catalog_json() {
    let raw = json!({"models": [
        {"slug": "m1", "visibility": "list"},
        {"display_name": "无 slug"},
        {"slug": "", "display_name": "空 slug"},
        {"slug": "m1", "visibility": "list"}
    ], "extra": true});
    let out = dedupe_backend_models(raw.to_string().as_bytes()).unwrap();
    let doc: Value = serde_json::from_slice(&out).unwrap();
    let models = doc["models"].as_array().unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[0]["visibility"], "hide");
    assert_eq!(models[1]["display_name"], "无 slug");
    assert!(
        models[1].get("visibility").is_none(),
        "无 slug 条目不应被写 visibility"
    );
    assert_eq!(models[2]["display_name"], "空 slug");
    assert!(
        models[2].get("visibility").is_none(),
        "空 slug 条目不应被写 visibility"
    );
    assert_eq!(doc["extra"], true);

    assert!(dedupe_backend_models(b"not-json").is_none());
    assert!(dedupe_backend_models(br#"{"models": {}}"#).is_none());
    assert!(dedupe_backend_models(br#"{"data": []}"#).is_none());
    let empty = dedupe_backend_models(br#"{"models": []}"#).unwrap();
    let doc: Value = serde_json::from_slice(&empty).unwrap();
    assert_eq!(doc["models"], json!([]));
}

#[test]
fn wham_models_prefers_visible_duplicate_over_hidden_backend_copy() {
    let raw = json!({"models": [
        {"slug": "m1", "display_name": "隐藏副本", "visibility": "hide", "priority": 1},
        {"slug": "m1", "display_name": "插件副本", "visibility": "list", "priority": 101},
        {"slug": "m2", "display_name": "隐藏副本2", "visibility": "hide", "priority": 2},
        {"slug": "m2", "display_name": "隐藏副本3", "visibility": "hide", "priority": 3},
        {"slug": "m3", "display_name": "可见在前", "visibility": "list", "priority": 4},
        {"slug": "m3", "display_name": "隐藏在后", "visibility": "hide", "priority": 5}
    ]});
    let wham = wham_models_from_raw(&raw);
    let models = wham["models"].as_array().unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[0]["display_name"], "插件副本");
    assert_eq!(models[0]["visibility"], "list");
    assert_eq!(models[0]["priority"], 101);
    assert_eq!(models[1]["display_name"], "隐藏副本2");
    assert_eq!(models[1]["visibility"], "hide");
    assert_eq!(models[2]["display_name"], "可见在前");
    assert_eq!(models[2]["visibility"], "list");
}

#[test]
fn codex_models_proxy_route_is_wired_to_codex_models_handler() {
    let m = crate::handlers_extra4_tests::manifest();
    let matched =
        codexs_core::routes::match_route(&m.routes, "", "GET", "/backend-api/codex/models")
            .expect("GET /backend-api/codex/models 应匹配路由");
    assert_eq!(matched.route.id, "codex_models_proxy");
    assert_eq!(matched.route.handler, "codex_models");
    assert_eq!(matched.route.method, "*");
    assert_eq!(matched.route.path, "/backend-api/codex/models");
    let route = m
        .routes
        .iter()
        .find(|r| r.id == "codex_models_proxy")
        .expect("routes.toml 应有 codex_models_proxy");
    assert_eq!(route.handler, "codex_models");
}

struct SeenRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl SeenRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

async fn spawn_magpie(replies: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<SeenRequest>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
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
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            drop(socket);
            seen.push(SeenRequest {
                method,
                path,
                headers,
            });
        }
        seen
    });
    (format!("http://{addr}"), handle)
}

fn http_reply(status: u16, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn call_codex_models(
    runtime: &crate::state::RuntimeData,
    cfg: &codexs_core::config::CodexsConfig,
    query: &str,
) -> Result<HandlerResponse, HandlerError> {
    let headers = HeaderMap::new();
    let ctx = HandlerCtx {
        runtime,
        config: cfg,
        method: "GET",
        path: "/backend-api/codex/models",
        query,
        headers: &headers,
        body: &[],
    };
    crate::handlers::dispatch("codex_models", &ctx)
        .await
        .expect("handler 未注册")
}

#[tokio::test]
async fn codex_models_route_dedupes_hides_and_passes_through_errors() {
    let (_dir, cfg, mut runtime) = crate::handlers_extra4_tests::setup("codex-models");
    let upstream_body = json!({"models": [
        {"slug": "xiaoyiwork/a", "display_name": "A", "visibility": "list", "priority": 1},
        {"slug": "xiaoyiwork/b", "display_name": "B", "visibility": "list", "priority": 2},
        {"slug": "xiaoyiwork/a", "display_name": "A plugin", "visibility": "list", "priority": 101},
        {"slug": "xiaoyiwork/b", "display_name": "B plugin", "visibility": "list", "priority": 102}
    ]})
    .to_string();
    // 404 也带 models 数组：验证只有 200 才改写（去重+标 hide），非 200 原样透传。
    let not_found_body = r#"{"models":[{"slug":"x","visibility":"list"}],"error":"nope"}"#;
    let (base, handle) = spawn_magpie(vec![
        http_reply(200, "application/json", &upstream_body),
        http_reply(404, "application/json", not_found_body),
        http_reply(200, "text/plain", "not-json"),
    ])
    .await;
    runtime.services = json!({"magpie": {"base_url": base, "token": "magpie"}});

    let resp = call_codex_models(&runtime, &cfg, "client_version=0.180.0")
        .await
        .unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.content_type.as_deref(), Some("application/json"));
    let doc: Value = serde_json::from_slice(&resp.body).unwrap();
    let models = doc["models"].as_array().unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["slug"], "xiaoyiwork/a");
    assert_eq!(models[0]["display_name"], "A");
    assert_eq!(models[0]["visibility"], "hide");
    assert_eq!(models[1]["slug"], "xiaoyiwork/b");
    assert_eq!(models[1]["visibility"], "hide");

    let resp = call_codex_models(&runtime, &cfg, "client_version=0.180.0")
        .await
        .unwrap();
    assert_eq!(resp.status, 404);
    assert_eq!(&resp.body[..], not_found_body.as_bytes());

    let resp = call_codex_models(&runtime, &cfg, "").await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.content_type.as_deref(), Some("text/plain"));
    assert_eq!(&resp.body[..], b"not-json");

    let seen = handle.await.unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].method, "GET");
    assert_eq!(
        seen[0].path,
        "/backend-api/codex/models?client_version=0.180.0"
    );
    assert_eq!(seen[0].header("authorization"), Some("Bearer magpie"));
    assert_eq!(seen[2].path, "/backend-api/codex/models");
}

#[test]
fn skydive_config_requires_base_url() {
    let err = service_config(&json!({}), "skydive", "Skydive").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("Skydive 接口未配置"));

    let err =
        service_config(&json!({"skydive": {"base_url": ""}}), "skydive", "Skydive").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("Skydive 接口未配置"));

    let err = service_config(
        &json!({"skydive": {"base_url": "   "}}),
        "skydive",
        "Skydive",
    )
    .unwrap_err();
    assert_eq!(err.status, 503);

    let cfg = service_config(
        &json!({"skydive": {"base_url": "http://127.0.0.1:9000/", "api_key": "k", "model": "m"}}),
        "skydive",
        "Skydive",
    )
    .unwrap();
    assert_eq!(cfg.base_url, "http://127.0.0.1:9000");
    assert_eq!(cfg.api_key, "k");
    assert_eq!(cfg.model, "m");

    let trimmed = service_config(
        &json!({"skydive": {"base_url": " http://127.0.0.1:9000// ", "api_key": " k ", "model": " m "}}),
        "skydive",
        "Skydive",
    )
    .unwrap();
    assert_eq!(trimmed.base_url, "http://127.0.0.1:9000");
    assert_eq!(trimmed.api_key, "k");
    assert_eq!(trimmed.model, "m");
}

#[test]
fn skydive_headers_adds_bearer_and_model() {
    let up = ServiceUpstream {
        base_url: "http://127.0.0.1:9000".to_string(),
        api_key: "k".to_string(),
        model: "m".to_string(),
    };
    let headers = service_headers(
        &up,
        "X-Skydive-Model",
        Some("application/json"),
        Some("text/event-stream"),
    );
    assert_eq!(
        header_value(&headers, "Content-Type"),
        Some("application/json")
    );
    assert_eq!(header_value(&headers, "Accept"), Some("text/event-stream"));
    assert_eq!(header_value(&headers, "Authorization"), Some("Bearer k"));
    assert_eq!(header_value(&headers, "X-Skydive-Model"), Some("m"));

    let empty = ServiceUpstream {
        base_url: "http://127.0.0.1:9000".to_string(),
        api_key: String::new(),
        model: String::new(),
    };
    let headers = service_headers(&empty, "X-Skydive-Model", None, None);
    assert!(headers.is_empty());
    assert!(header_value(&headers, "Authorization").is_none());
    assert!(header_value(&headers, "X-Skydive-Model").is_none());
}

#[test]
fn service_config_requires_base_url_and_labels_block() {
    let err = service_config(&json!({"voice": {"base_url": ""}}), "voice", "实时语音").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("实时语音 接口未配置"));
    assert!(err.detail.contains("voice.base_url"));

    let err = service_config(&json!({}), "cua", "电脑操控实时通道").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("电脑操控实时通道 接口未配置"));
    assert!(err.detail.contains("cua.base_url"));

    let cfg = service_config(
        &json!({"cua": {"base_url": "http://127.0.0.1:9000/", "api_key": "k", "model": "m"}}),
        "cua",
        "电脑操控实时通道",
    )
    .unwrap();
    assert_eq!(cfg.base_url, "http://127.0.0.1:9000");
    assert_eq!(cfg.api_key, "k");
    assert_eq!(cfg.model, "m");
}

#[test]
fn service_headers_use_per_service_model_header() {
    let up = ServiceUpstream {
        base_url: "http://127.0.0.1:9000".to_string(),
        api_key: "k".to_string(),
        model: "m".to_string(),
    };
    let voice = service_headers(&up, "X-Voice-Model", Some("application/json"), None);
    assert_eq!(
        header_value(&voice, "Content-Type"),
        Some("application/json")
    );
    assert_eq!(header_value(&voice, "Authorization"), Some("Bearer k"));
    assert_eq!(header_value(&voice, "X-Voice-Model"), Some("m"));
    assert!(header_value(&voice, "X-Cua-Model").is_none());

    let cua = service_headers(&up, "X-Cua-Model", None, Some("text/event-stream"));
    assert_eq!(header_value(&cua, "Accept"), Some("text/event-stream"));
    assert_eq!(header_value(&cua, "X-Cua-Model"), Some("m"));
    assert!(header_value(&cua, "X-Voice-Model").is_none());

    let skydive = service_headers(&up, "X-Skydive-Model", None, None);
    assert_eq!(header_value(&skydive, "X-Skydive-Model"), Some("m"));

    let empty = ServiceUpstream {
        base_url: "http://127.0.0.1:9000".to_string(),
        api_key: String::new(),
        model: String::new(),
    };
    for model_header in ["X-Voice-Model", "X-Cua-Model", "X-Skydive-Model"] {
        let headers = service_headers(&empty, model_header, None, None);
        assert!(headers.is_empty(), "空 key/model 不应带 {model_header}");
        assert!(header_value(&headers, "Authorization").is_none());
    }
}

#[test]
fn prediction_service_config_and_headers() {
    let err = service_config(
        &json!({"prediction": {"base_url": ""}}),
        "prediction",
        "输入框预测",
    )
    .unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("输入框预测 接口未配置"));
    assert!(err.detail.contains("prediction.base_url"));

    let up = service_config(
        &json!({"prediction": {"base_url": "http://127.0.0.1:9000/", "api_key": "k", "model": "m"}}),
        "prediction",
        "输入框预测",
    )
    .unwrap();
    assert_eq!(up.base_url, "http://127.0.0.1:9000");
    assert_eq!(up.api_key, "k");
    assert_eq!(up.model, "m");

    let headers = service_headers(&up, "X-Prediction-Model", Some("application/json"), None);
    assert_eq!(
        header_value(&headers, "Content-Type"),
        Some("application/json")
    );
    assert_eq!(header_value(&headers, "Authorization"), Some("Bearer k"));
    assert_eq!(header_value(&headers, "X-Prediction-Model"), Some("m"));
}

#[test]
fn dictation_service_config_requires_base_url_and_trims() {
    let err = service_config(
        &json!({"dictation": {"base_url": ""}}),
        "dictation",
        "听写流式",
    )
    .unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("听写流式 接口未配置"));
    assert!(err.detail.contains("dictation.base_url"));

    let err = service_config(&json!({}), "dictation", "听写流式").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("dictation.base_url"));

    let cfg = service_config(
        &json!({"dictation": {"base_url": " ws://127.0.0.1:9000/ ", "api_key": " k ", "model": " m "}}),
        "dictation",
        "听写流式",
    )
    .unwrap();
    assert_eq!(cfg.base_url, "ws://127.0.0.1:9000");
    assert_eq!(cfg.api_key, "k");
    assert_eq!(cfg.model, "m");
}

#[test]
fn images_service_config_requires_base_url_and_trims() {
    let err = service_config(
        &json!({"images": {"base_url": "   "}}),
        "images",
        "图像生成",
    )
    .unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("图像生成 接口未配置"));
    assert!(err.detail.contains("images.base_url"));

    let err = service_config(&json!({}), "images", "图像生成").unwrap_err();
    assert_eq!(err.status, 503);
    assert!(err.detail.contains("images.base_url"));

    let cfg = service_config(
        &json!({"images": {"base_url": " http://127.0.0.1:9000// ", "api_key": " k ", "model": " m "}}),
        "images",
        "图像生成",
    )
    .unwrap();
    assert_eq!(cfg.base_url, "http://127.0.0.1:9000");
    assert_eq!(cfg.api_key, "k");
    assert_eq!(cfg.model, "m");
}
