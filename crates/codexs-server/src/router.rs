//! HTTP 分发：chatgpt/auth 与 ab 监听、未建模策略、错误体。

use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use codexs_core::config::UnmodeledMode;
use codexs_core::routes::{RouteDef, match_route};
use http::{HeaderMap, Request, Response as HttpResponse};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::upgrade::OnUpgrade;
use serde_json::json;

use crate::handlers;
use crate::official_mode::{
    Decision, EVENT_OFFICIAL_INTERCEPT, EVENT_OFFICIAL_UNMODELED_BLOCKED,
    EVENT_OFFICIAL_UPSTREAM_ERROR, audit_row, classify,
};
use crate::passthrough::PassthroughMeta;
use crate::proxy_connect::UpstreamError;
use crate::state::{
    AppState, CODE_HANDLER_ERROR, CODE_UNMODELED_EMPTY, CODE_UNMODELED_ROUTE, EVENT_HANDLER_ERROR,
    EVENT_REQUEST, EVENT_UNMODELED, HandlerError, HandlerResponse, IncomingRequest, MAX_BODY_BYTES,
    RequestLog, RuntimeData,
};

/// 监听种类：chatgpt/auth 走路由清单，ab 走 `/v1/initialize*` 固定行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenerKind {
    Chatgpt,
    Ab,
}

pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// 从 `Host` 头取主机名：去端口、小写；IPv6 去方括号。
pub fn extract_host(headers: &HeaderMap) -> String {
    let raw = headers
        .get(http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if let Some(rest) = raw.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return rest[..end].to_string();
    }
    raw.split(':').next().unwrap_or("").to_string()
}

/// 统一响应构造：JSON 带 `Content-Type: application/json` 与 `Cache-Control: no-store`；
/// `HEAD` 保留 `Content-Length` 但不发正文；204 不发 `Content-Type`。
pub fn finalize_response(
    method: &str,
    status: u16,
    body: Bytes,
    content_type: Option<&str>,
    cache_control: bool,
    extra_headers: &[(String, String)],
) -> HttpResponse<Full<Bytes>> {
    let is_head = handlers::method_is(method, "HEAD");
    let length = body.len();
    let mut builder = HttpResponse::builder().status(status);
    if let Some(ct) = content_type {
        builder = builder.header("content-type", ct);
    }
    if cache_control {
        builder = builder.header("cache-control", "no-store");
    }
    for (name, value) in extra_headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let body = if is_head && status != 204 {
        builder = builder.header("content-length", length.to_string());
        Bytes::new()
    } else {
        body
    };
    builder
        .body(Full::new(body))
        .unwrap_or_else(|_| HttpResponse::new(Full::new(Bytes::new())))
}

/// 契约 §6 错误体：`{"error":{"code","message","method","host","path"}}`；`message` 过脱敏。
pub fn error_body(code: &str, message: &str, method: &str, host: &str, path: &str) -> Vec<u8> {
    let message = codexs_core::redact::redact_text(message);
    let value = json!({
        "error": {
            "code": code,
            "message": message,
            "method": method,
            "host": host,
            "path": path,
        }
    });
    serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec())
}

/// `Full<Bytes>` 响应转统一流式响应体（规格 §6.4）。
pub fn boxed(resp: HttpResponse<Full<Bytes>>) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    resp.map(|body| {
        body.map_err(|never: std::convert::Infallible| -> std::io::Error { match never {} })
            .boxed()
    })
}

pub fn error_response(
    method: &str,
    status: u16,
    code: &str,
    message: &str,
    host: &str,
    path: &str,
) -> HttpResponse<Full<Bytes>> {
    let body = Bytes::from(error_body(code, message, method, host, path));
    finalize_response(method, status, body, Some("application/json"), true, &[])
}

fn static_body(state: &AppState, body_name: &str) -> Result<Bytes, String> {
    if body_name.is_empty() {
        return Err("static route 缺少 body 文件名".to_string());
    }
    if let Some(bytes) = state.cached_static(body_name) {
        return Ok(bytes);
    }
    let path = state.config.routes.responses_dir.join(body_name);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let bytes = Bytes::from(bytes);
            state.cache_static(body_name, bytes.clone());
            Ok(bytes)
        }
        Err(e) => Err(format!(
            "static response file {} 读取失败：{e}",
            path.display()
        )),
    }
}

fn handle_unmodeled(
    state: &AppState,
    req: &IncomingRequest,
    started: Instant,
) -> HttpResponse<Full<Bytes>> {
    let (status, code, body, extra): (u16, &str, Vec<u8>, Vec<(String, String)>) =
        match state.config.unmodeled.mode {
            UnmodeledMode::Error => {
                let status = state.config.unmodeled.status;
                let message = format!("unmodeled route: {} {}{}", req.method, req.host, req.path);
                let body = error_body(
                    CODE_UNMODELED_ROUTE,
                    &message,
                    &req.method,
                    &req.host,
                    &req.path,
                );
                (status, CODE_UNMODELED_ROUTE, body, Vec::new())
            }
            UnmodeledMode::Empty => (
                200,
                CODE_UNMODELED_EMPTY,
                b"{}".to_vec(),
                vec![("x-codexs-unmodeled".to_string(), "1".to_string())],
            ),
        };
    let duration = elapsed_ms(started);
    state.log_request(RequestLog::request(
        EVENT_UNMODELED,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        None,
        None,
        Some(code.to_string()),
    ));
    finalize_response(
        &req.method,
        status,
        Bytes::from(body),
        Some("application/json"),
        true,
        &extra,
    )
}

#[allow(clippy::too_many_arguments)]
fn log_request_row(
    state: &AppState,
    event: &str,
    req: &IncomingRequest,
    status: u16,
    duration: u64,
    route_id: Option<String>,
    handler: Option<String>,
    error_code: Option<String>,
) {
    state.log_request(RequestLog::request(
        event,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        route_id,
        handler,
        error_code,
    ));
}

/// 运行本地路由（static 或 handlers::dispatch），供本地模式与官方拦截共用。
async fn dispatch_route(
    state: &AppState,
    runtime: &RuntimeData,
    req: &IncomingRequest,
    route: &RouteDef,
) -> Result<HandlerResponse, HandlerError> {
    if route.handler == "static" {
        match static_body(state, route.body.as_deref().unwrap_or("")) {
            Ok(body) => Ok(HandlerResponse {
                status: route.status.unwrap_or(200),
                body,
                content_type: Some("application/json".to_string()),
                cache_control: true,
                extra_headers: Vec::new(),
            }),
            Err(detail) => Err(HandlerError::internal(detail)),
        }
    } else {
        let ctx = crate::state::HandlerCtx {
            runtime,
            config: &state.config,
            method: &req.method,
            path: &req.path,
            query: &req.query,
            headers: &req.headers,
            body: &req.body,
        };
        match handlers::dispatch(&route.handler, &ctx).await {
            Some(result) => result,
            None => Err(HandlerError::internal(format!(
                "unknown handler: {}",
                route.handler
            ))),
        }
    }
}

/// 处理一次 chatgpt.com / auth.openai.com 请求（local 模式；official 走 `serve_https` 的官方分支）。
pub async fn handle_chatgpt(state: &AppState, req: IncomingRequest) -> HttpResponse<Full<Bytes>> {
    let started = Instant::now();
    if handlers::method_is(&req.method, "OPTIONS") {
        let duration = elapsed_ms(started);
        log_request_row(state, EVENT_REQUEST, &req, 204, duration, None, None, None);
        return finalize_response(&req.method, 204, Bytes::new(), None, false, &[]);
    }

    let runtime = state.runtime();
    let lookup_method = if handlers::method_is(&req.method, "HEAD") {
        "GET"
    } else {
        req.method.as_str()
    };
    let Some(matched) = match_route(&runtime.routes, &req.host, lookup_method, &req.path) else {
        return handle_unmodeled(state, &req, started);
    };
    let route = matched.route;
    let route_id = Some(route.id.clone());
    let handler_name = route.handler.clone();
    let outcome = dispatch_route(state, runtime.as_ref(), &req, route).await;

    let duration = elapsed_ms(started);
    match outcome {
        Ok(resp) => {
            log_request_row(
                state,
                EVENT_REQUEST,
                &req,
                resp.status,
                duration,
                route_id,
                Some(handler_name),
                None,
            );
            finalize_response(
                &req.method,
                resp.status,
                resp.body,
                resp.content_type.as_deref(),
                resp.cache_control,
                &resp.extra_headers,
            )
        }
        Err(err) => {
            let detail = err.detail;
            state.log_event(RequestLog {
                ts: RequestLog::now_ts(),
                event: EVENT_HANDLER_ERROR.to_string(),
                host: req.host.clone(),
                method: req.method.clone(),
                path: req.path.clone(),
                status: err.status,
                duration_ms: duration,
                route_id: route_id.clone(),
                handler: Some(handler_name.clone()),
                error_code: Some(CODE_HANDLER_ERROR.to_string()),
                detail: Some(detail.clone()),
            });
            log_request_row(
                state,
                EVENT_REQUEST,
                &req,
                err.status,
                duration,
                route_id,
                Some(handler_name),
                Some(CODE_HANDLER_ERROR.to_string()),
            );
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

/// 处理一次 ab.chatgpt.com 请求（local 模式）：`GET/POST /v1/initialize*` 回快照原样字节，其余 204。
pub fn handle_ab(state: &AppState, req: IncomingRequest) -> HttpResponse<Full<Bytes>> {
    let started = Instant::now();
    let is_init = req.path.starts_with("/v1/initialize")
        && (handlers::method_is(&req.method, "GET") || handlers::method_is(&req.method, "POST"));
    let duration = elapsed_ms(started);
    if is_init {
        let bytes = state.runtime().statsig_raw.clone();
        log_request_row(
            state,
            EVENT_REQUEST,
            &req,
            200,
            duration,
            None,
            Some("ab_initialize".to_string()),
            None,
        );
        finalize_response(
            &req.method,
            200,
            bytes,
            Some("application/json"),
            false,
            &[],
        )
    } else {
        log_request_row(state, EVENT_REQUEST, &req, 204, duration, None, None, None);
        finalize_response(&req.method, 204, Bytes::new(), None, false, &[])
    }
}

/// `/realtime/sd` 读取上限 12 MiB（给 handler 对 10–12 MiB 返回规格 413 留余量，规格 §2.1）。
pub(crate) const SKYDIVE_OFFER_READ_LIMIT: usize = 12 * 1024 * 1024;

/// 路由感知请求体上限：`chatgpt.com` 的 `/realtime/sd`（路由 method `*`）12 MiB，其余 4 MiB。
pub(crate) fn body_limit(host: &str, method: &str, path: &str) -> usize {
    let _ = method; // 路由 method 为 `*`：POST 与任意方法均适用
    let skydive = host.eq_ignore_ascii_case("chatgpt.com") && path == "/realtime/sd";
    [MAX_BODY_BYTES, SKYDIVE_OFFER_READ_LIMIT][usize::from(skydive)]
}

const OFFICIAL_PASSTHROUGH_HANDLER: &str = "official_passthrough";

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(http::header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("websocket"))
}

fn log_official_intercept(
    state: &AppState,
    req: &IncomingRequest,
    route_id: &str,
    handler: &str,
    status: u16,
    duration: u64,
) {
    state.log_event(audit_row(
        EVENT_OFFICIAL_INTERCEPT,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        Some(route_id.to_string()),
        Some(handler.to_string()),
        None,
        None,
    ));
}

fn log_official_upstream_error(
    state: &AppState,
    req: &IncomingRequest,
    meta: &PassthroughMeta,
    err: &UpstreamError,
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    let duration = elapsed_ms(started);
    let status = err.status();
    let code = err.code();
    state.log_event(audit_row(
        EVENT_OFFICIAL_UPSTREAM_ERROR,
        &req.host,
        &req.method,
        &req.path,
        status,
        duration,
        meta.route_id.clone(),
        Some(OFFICIAL_PASSTHROUGH_HANDLER.to_string()),
        Some(code.to_string()),
        Some(err.audit_detail()),
    ));
    log_request_row(
        state,
        EVENT_REQUEST,
        req,
        status,
        duration,
        meta.route_id.clone(),
        Some(OFFICIAL_PASSTHROUGH_HANDLER.to_string()),
        Some(code.to_string()),
    );
    boxed(error_response(
        &req.method,
        status,
        code,
        &err.message,
        &req.host,
        &req.path,
    ))
}

async fn passthrough_flow(
    state: &Arc<AppState>,
    req: IncomingRequest,
    meta: PassthroughMeta,
    websocket: bool,
    on_upgrade: Option<OnUpgrade>,
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    if websocket {
        match crate::ws_passthrough::forward_ws(state, &req, on_upgrade, &meta, started).await {
            Ok(resp) => resp,
            Err(err) => log_official_upstream_error(state, &req, &meta, &err, started),
        }
    } else {
        match crate::passthrough::forward_http(state, &req, &meta, started).await {
            Ok(resp) => resp,
            Err(err) => log_official_upstream_error(state, &req, &meta, &err, started),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_official_intercept(
    state: &Arc<AppState>,
    req: IncomingRequest,
    runtime: &RuntimeData,
    route_id: String,
    handler: String,
    websocket: bool,
    on_upgrade: Option<OnUpgrade>,
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    if websocket
        && let Some(up) = on_upgrade
        && let Some(resp) = crate::service_proxy::try_upgrade_proxy(state, &req, up).await
    {
        let duration = elapsed_ms(started);
        let status = resp.status().as_u16();
        log_official_intercept(state, &req, &route_id, &handler, status, duration);
        log_request_row(
            state,
            EVENT_REQUEST,
            &req,
            status,
            duration,
            Some(route_id),
            Some(handler),
            None,
        );
        return boxed(resp);
    }
    let route = runtime.routes.iter().find(|route| route.id == route_id);
    let outcome = match route {
        Some(route) => dispatch_route(state, runtime, &req, route).await,
        None => Err(HandlerError::internal(format!(
            "intercept route missing: {route_id}"
        ))),
    };
    let duration = elapsed_ms(started);
    match outcome {
        Ok(resp) => {
            log_official_intercept(state, &req, &route_id, &handler, resp.status, duration);
            log_request_row(
                state,
                EVENT_REQUEST,
                &req,
                resp.status,
                duration,
                Some(route_id),
                Some(handler),
                None,
            );
            boxed(finalize_response(
                &req.method,
                resp.status,
                resp.body,
                resp.content_type.as_deref(),
                resp.cache_control,
                &resp.extra_headers,
            ))
        }
        Err(err) => {
            let detail = err.detail;
            log_official_intercept(state, &req, &route_id, &handler, err.status, duration);
            state.log_event(RequestLog {
                ts: RequestLog::now_ts(),
                event: EVENT_HANDLER_ERROR.to_string(),
                host: req.host.clone(),
                method: req.method.clone(),
                path: req.path.clone(),
                status: err.status,
                duration_ms: duration,
                route_id: Some(route_id.clone()),
                handler: Some(handler.clone()),
                error_code: Some(CODE_HANDLER_ERROR.to_string()),
                detail: Some(detail.clone()),
            });
            log_request_row(
                state,
                EVENT_REQUEST,
                &req,
                err.status,
                duration,
                Some(route_id),
                Some(handler),
                Some(CODE_HANDLER_ERROR.to_string()),
            );
            boxed(error_response(
                &req.method,
                err.status,
                CODE_HANDLER_ERROR,
                &detail,
                &req.host,
                &req.path,
            ))
        }
    }
}

async fn handle_official_chatgpt(
    state: &Arc<AppState>,
    req: IncomingRequest,
    on_upgrade: Option<OnUpgrade>,
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    let runtime = state.runtime();
    let snapshot = crate::official_mode::routes_snapshot(state, &runtime.routes);
    let websocket = is_websocket_upgrade(&req.headers);
    let decision = classify(
        &snapshot,
        &runtime.routes,
        &req.host,
        &req.method,
        &req.path,
        websocket,
    );
    match decision {
        Decision::IdentityPassthrough => {
            let meta = PassthroughMeta {
                target_host: req.host.clone(),
                route_id: None,
                identity: true,
                unmodeled: false,
            };
            passthrough_flow(state, req, meta, websocket, on_upgrade, started).await
        }
        Decision::ModeledPassthrough { route_id } => {
            let meta = PassthroughMeta {
                target_host: req.host.clone(),
                route_id: Some(route_id),
                identity: false,
                unmodeled: false,
            };
            passthrough_flow(state, req, meta, websocket, on_upgrade, started).await
        }
        Decision::UnmodeledPassthrough => {
            let meta = PassthroughMeta {
                target_host: req.host.clone(),
                route_id: None,
                identity: false,
                unmodeled: true,
            };
            passthrough_flow(state, req, meta, websocket, on_upgrade, started).await
        }
        Decision::UnmodeledBlocked => {
            let duration = elapsed_ms(started);
            let message = format!("unmodeled route: {} {}{}", req.method, req.host, req.path);
            state.log_event(audit_row(
                EVENT_OFFICIAL_UNMODELED_BLOCKED,
                &req.host,
                &req.method,
                &req.path,
                404,
                duration,
                None,
                None,
                Some(CODE_UNMODELED_ROUTE.to_string()),
                None,
            ));
            log_request_row(
                state,
                EVENT_REQUEST,
                &req,
                404,
                duration,
                None,
                None,
                Some(CODE_UNMODELED_ROUTE.to_string()),
            );
            boxed(error_response(
                &req.method,
                404,
                CODE_UNMODELED_ROUTE,
                &message,
                &req.host,
                &req.path,
            ))
        }
        Decision::Intercept { route_id, handler } => {
            handle_official_intercept(
                state,
                req,
                runtime.as_ref(),
                route_id,
                handler,
                websocket,
                on_upgrade,
                started,
            )
            .await
        }
    }
}

async fn handle_official_ab(
    state: &Arc<AppState>,
    req: IncomingRequest,
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    let meta = PassthroughMeta {
        target_host: "ab.chatgpt.com".to_string(),
        route_id: None,
        identity: false,
        unmodeled: false,
    };
    match crate::passthrough::forward_http(state, &req, &meta, started).await {
        Ok(resp) => resp,
        Err(err) => log_official_upstream_error(state, &req, &meta, &err, started),
    }
}

/// hyper 适配层：取模式快照、按模式读有界请求体，再分发到本地或官方分支。
pub async fn serve_https(
    state: Arc<AppState>,
    mut req: Request<Incoming>,
    kind: ListenerKind,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    let started = Instant::now();
    let snapshot = crate::official_mode::mode_snapshot(&state);
    let official = snapshot.is_official();
    let has_upgrade = req.headers().contains_key(http::header::UPGRADE);
    let on_upgrade = has_upgrade.then(|| hyper::upgrade::on(&mut req));
    let (parts, body) = req.into_parts();
    let method = parts.method.as_str().to_string();
    let host = extract_host(&parts.headers);
    let path = parts.uri.path().to_string();
    let query = parts.uri.query().unwrap_or("").to_string();
    let limit = if official {
        usize::try_from(state.config.upstream.max_request_body_bytes).unwrap_or(usize::MAX)
    } else {
        body_limit(&host, &method, &path)
    };
    let body = match Limited::new(body, limit).collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(e) => {
            if official {
                return crate::official_mode::handle_official_body_error(
                    &state,
                    &host,
                    &method,
                    &path,
                    limit,
                    e.as_ref(),
                    started,
                );
            }
            let detail = format!("request body read failed: {e}");
            let duration = elapsed_ms(started);
            state.log_event(RequestLog {
                ts: RequestLog::now_ts(),
                event: EVENT_HANDLER_ERROR.to_string(),
                host: host.clone(),
                method: method.clone(),
                path: path.clone(),
                status: 413,
                duration_ms: duration,
                route_id: None,
                handler: None,
                error_code: Some(CODE_HANDLER_ERROR.to_string()),
                detail: Some(detail.clone()),
            });
            state.log_request(RequestLog::request(
                EVENT_REQUEST,
                &host,
                &method,
                &path,
                413,
                duration,
                None,
                None,
                Some(CODE_HANDLER_ERROR.to_string()),
            ));
            return boxed(error_response(
                &method,
                413,
                CODE_HANDLER_ERROR,
                &detail,
                &host,
                &path,
            ));
        }
    };
    let request = IncomingRequest {
        method,
        host,
        path,
        query,
        headers: parts.headers,
        body,
    };
    if !official {
        if kind == ListenerKind::Chatgpt
            && let Some(up) = on_upgrade
            && let Some(resp) = crate::service_proxy::try_upgrade_proxy(&state, &request, up).await
        {
            return boxed(resp);
        }
        return match kind {
            ListenerKind::Chatgpt => boxed(handle_chatgpt(&state, request).await),
            ListenerKind::Ab => boxed(handle_ab(&state, request)),
        };
    }
    match kind {
        ListenerKind::Chatgpt => {
            handle_official_chatgpt(&state, request, on_upgrade, started).await
        }
        ListenerKind::Ab => handle_official_ab(&state, request, started).await,
    }
}

#[cfg(test)]
#[path = "router_tests.rs"]
mod tests;
