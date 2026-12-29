//! 服务运行时状态：数据快照、请求日志、统计与环形缓冲。
//!
//! 运行数据（账号、路由、档位、服务配置、Statsig 快照、用户设置）在启动时加载，
//! `/reload` 或数据文件变更（见 [`crate::refresh`]）时整体重建并原子替换；
//! 请求日志按契约 §5 写 JSONL 文件并向 stdout 打一行。

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use bytes::Bytes;
use chrono::{SecondsFormat, Utc};
use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::error::{CodexsError, Result};
use codexs_core::plan::PlanCatalog;
use codexs_core::routes::{RouteDef, RouteManifest};
use codexs_core::user_settings::UserSettings;
use http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

use crate::official_mode::OfficialState;
use crate::refresh::{DataStamps, StampsState};
use crate::token_refresh::RefreshCoordinator;

/// `/requests` 环形缓冲上限（契约 §4：`limit` 上限 500）。
pub const REQUESTS_RING_CAP: usize = 500;
/// `/unmodeled` 环形缓冲上限（契约 §3：最近 200 条）。
pub const UNMODELED_RING_CAP: usize = 200;
/// 单请求体默认上限（旧 `_read_body` 的 4 MiB）；`/realtime/sd` 的路由感知上限见
/// `router::SKYDIVE_OFFER_READ_LIMIT`（12 MiB）。
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

pub const EVENT_REQUEST: &str = "request";
pub const EVENT_UNMODELED: &str = "unmodeled_route";
pub const EVENT_SERVER_START: &str = "server_start";
pub const EVENT_SERVER_STOP: &str = "server_stop";
pub const EVENT_RELOAD: &str = "reload";
pub const EVENT_AUTO_RELOAD: &str = "auto_reload";
pub const EVENT_AUTO_RELOAD_FAILED: &str = "auto_reload_failed";
pub const EVENT_HANDLER_ERROR: &str = "handler_error";

pub const CODE_UNMODELED_ROUTE: &str = "codexs.unmodeled_route";
pub const CODE_UNMODELED_EMPTY: &str = "codexs.unmodeled_empty";
pub const CODE_HANDLER_ERROR: &str = "codexs.handler_error";
pub const CODE_NOT_FOUND: &str = "codexs.not_found";

/// 运行数据快照（启动与 `/reload` 时从磁盘重建）。
pub struct RuntimeData {
    pub account: Account,
    pub routes: Vec<RouteDef>,
    pub plans: PlanCatalog,
    pub services: Value,
    pub statsig_raw: Bytes,
    pub settings: Mutex<UserSettings>,
}

impl RuntimeData {
    pub fn load(cfg: &CodexsConfig) -> Result<Self> {
        let account = Account::load(&cfg.data.account)?;
        let routes = RouteManifest::load(&cfg.routes.manifest)?.routes;
        let plans = PlanCatalog::load(&cfg.plans.catalog)?;
        let services = load_services(&cfg.data.services)?;
        let statsig_raw = load_statsig(&cfg.data.statsig_snapshot)?;
        let settings = UserSettings::load(&cfg.data.user_settings)?;
        Ok(Self {
            account,
            routes,
            plans,
            services,
            statsig_raw,
            settings: Mutex::new(settings),
        })
    }

    /// 取 `fake_services.json` 里的一个对象块（如 `magpie` / `transcribe`）。
    pub fn service_block(&self, name: &str) -> Option<&serde_json::Map<String, Value>> {
        self.services.get(name).and_then(Value::as_object)
    }
}

fn load_services(path: &Path) -> Result<Value> {
    let text = CodexsError::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text).map_err(|source| CodexsError::Json {
        path: path.to_path_buf(),
        source,
    })?;
    if !value.is_object() {
        return Err(CodexsError::Config(format!(
            "{} 顶层不是 JSON 对象",
            path.display()
        )));
    }
    Ok(value)
}

fn load_statsig(path: &Path) -> Result<Bytes> {
    let bytes = std::fs::read(path).map_err(|source| CodexsError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    // 只校验 JSON 语法，不把 7 MB 快照构造成 Value 常驻内存。
    serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).map_err(|source| {
        CodexsError::Json {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(Bytes::from(bytes))
}

/// 请求日志一行（契约 §5 公共字段 + 可选 `detail`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestLog {
    pub ts: String,
    pub event: String,
    pub host: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub duration_ms: u64,
    pub route_id: Option<String>,
    pub handler: Option<String>,
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl RequestLog {
    pub fn now_ts() -> String {
        Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
    }

    /// 非请求事件行（`server_start` / `server_stop` / `reload` 等）。
    pub fn event(event: &str, detail: Option<String>) -> Self {
        Self {
            ts: Self::now_ts(),
            event: event.to_string(),
            host: String::new(),
            method: String::new(),
            path: String::new(),
            status: 0,
            duration_ms: 0,
            route_id: None,
            handler: None,
            error_code: None,
            detail,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request(
        event: &str,
        host: &str,
        method: &str,
        path: &str,
        status: u16,
        duration_ms: u64,
        route_id: Option<String>,
        handler: Option<String>,
        error_code: Option<String>,
    ) -> Self {
        Self {
            ts: Self::now_ts(),
            event: event.to_string(),
            host: host.to_string(),
            method: method.to_string(),
            path: path.to_string(),
            status,
            duration_ms,
            route_id,
            handler,
            error_code,
            detail: None,
        }
    }

    /// 脱敏副本：所有字符串字段统一过 `redact_text`（写日志、进环形缓冲、admin 返回前）。
    pub fn sanitized(&self) -> Self {
        let clean = |value: &str| codexs_core::redact::redact_text(value);
        Self {
            ts: self.ts.clone(),
            event: self.event.clone(),
            host: clean(&self.host),
            method: clean(&self.method),
            path: clean(&self.path),
            status: self.status,
            duration_ms: self.duration_ms,
            route_id: self.route_id.as_deref().map(clean),
            handler: self.handler.as_deref().map(clean),
            error_code: self.error_code.as_deref().map(clean),
            detail: self.detail.as_deref().map(clean),
        }
    }
}

/// 有界环形缓冲：满时丢最旧的一条。
pub struct RingBuffer<T> {
    cap: usize,
    items: VecDeque<T>,
}

impl<T> RingBuffer<T> {
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self {
            cap,
            items: VecDeque::with_capacity(cap.min(1024)),
        }
    }

    pub fn push(&mut self, item: T) {
        if self.items.len() >= self.cap {
            self.items.pop_front();
        }
        self.items.push_back(item);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 最近 `n` 条（按时间顺序，旧在前）。
    pub fn last_n(&self, n: usize) -> Vec<&T> {
        let skip = self.items.len().saturating_sub(n);
        self.items.iter().skip(skip).collect()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Stats {
    pub requests_total: u64,
    pub unmodeled_total: u64,
    pub by_status: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

impl LogLevel {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "trace" => Some(Self::Trace),
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// JSONL 日志写入器：文件受 `log.level` 过滤，stdout 始终打印人类可读一行。
pub struct LogSink {
    path: PathBuf,
    level: LogLevel,
    file: Mutex<File>,
}

impl LogSink {
    pub fn open(path: &Path, level: &str) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| CodexsError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|source| CodexsError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let level = LogLevel::parse(level)
            .ok_or_else(|| CodexsError::Config(format!("log.level 非法：{level:?}")))?;
        Ok(Self {
            path: path.to_path_buf(),
            level,
            file: Mutex::new(file),
        })
    }

    pub fn write(&self, entry: &RequestLog) {
        let entry = entry.sanitized();
        let event_level = if entry.event == EVENT_HANDLER_ERROR {
            LogLevel::Error
        } else if is_warn_event(&entry.event) {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        if event_level >= self.level {
            match serde_json::to_string(&entry) {
                Ok(line) => {
                    let _global = crate::state_store::lock_log();
                    let mut guard = self.file.lock().unwrap_or_else(|e| e.into_inner());
                    if let Err(e) = writeln!(guard, "{line}") {
                        eprintln!("[log] 写入 {} 失败：{e}", self.path.display());
                    }
                }
                Err(e) => eprintln!("[log] 序列化日志失败：{e}"),
            }
        }
        println!("{}", human_line(&entry));
    }
}

fn is_official_warn_event(event: &str) -> bool {
    matches!(
        event,
        crate::official_mode::EVENT_OFFICIAL_UPSTREAM_ERROR
            | crate::official_mode::EVENT_OFFICIAL_BODY_REJECTED
            | crate::official_mode::EVENT_OFFICIAL_STREAM_ABORTED
            | crate::official_mode::EVENT_MODE_INVALID
            | crate::official_mode::EVENT_OFFICIAL_ROUTES_INVALID
            | crate::official_mode::EVENT_OFFICIAL_INTERCEPT_REJECTED
    )
}

fn is_warn_event(event: &str) -> bool {
    crate::state_store::is_file_warn_event(event) || is_official_warn_event(event)
}

pub(crate) fn human_line(entry: &RequestLog) -> String {
    let level = if entry.event == EVENT_HANDLER_ERROR {
        "ERROR"
    } else if crate::state_store::is_console_warn_event(&entry.event)
        || is_official_warn_event(&entry.event)
    {
        "WARN"
    } else {
        "INFO"
    };
    let mut line = format!(
        "{} {} {} {} {} {} -> {}",
        entry.ts, level, entry.event, entry.method, entry.host, entry.path, entry.status
    );
    if let Some(route) = &entry.route_id {
        line.push_str(&format!(" route={route}"));
    }
    if let Some(handler) = &entry.handler {
        line.push_str(&format!(" handler={handler}"));
    }
    if let Some(code) = &entry.error_code {
        line.push_str(&format!(" code={code}"));
    }
    if let Some(detail) = &entry.detail {
        line.push_str(&format!(" detail={detail}"));
    }
    codexs_core::redact::redact_text(&line)
}

/// 共享服务状态（`Arc<AppState>`）。
pub struct AppState {
    pub config: CodexsConfig,
    pub(crate) runtime: RwLock<Arc<RuntimeData>>,
    pub(crate) stamps: Mutex<StampsState>,
    pub log: LogSink,
    pub started_at: Instant,
    requests: Mutex<RingBuffer<RequestLog>>,
    unmodeled: Mutex<RingBuffer<RequestLog>>,
    stats: Mutex<Stats>,
    static_cache: Mutex<HashMap<String, Bytes>>,
    pub(crate) official: OfficialState,
    pub(crate) refresh: RefreshCoordinator,
    pub shutdown: watch::Sender<bool>,
}

impl AppState {
    pub fn new(config: CodexsConfig, runtime: RuntimeData) -> Result<Arc<Self>> {
        let stamps = StampsState::initial(&config);
        let log = LogSink::open(&config.log.file, &config.log.level)?;
        let (shutdown, _) = watch::channel(false);
        Ok(Arc::new(Self {
            config,
            runtime: RwLock::new(Arc::new(runtime)),
            stamps: Mutex::new(stamps),
            log,
            started_at: Instant::now(),
            requests: Mutex::new(RingBuffer::new(REQUESTS_RING_CAP)),
            unmodeled: Mutex::new(RingBuffer::new(UNMODELED_RING_CAP)),
            stats: Mutex::new(Stats::default()),
            static_cache: Mutex::new(HashMap::new()),
            official: OfficialState::new(),
            refresh: RefreshCoordinator::new(),
            shutdown,
        }))
    }

    pub fn runtime(&self) -> Arc<RuntimeData> {
        crate::refresh::runtime_with_auto_reload(self)
    }

    /// 重新加载全部数据；失败时保留旧快照。成功时同步 6 个文件 stamps、清空失败指纹与静态响应缓存。
    pub fn reload(&self) -> Result<Vec<&'static str>> {
        let stamps = DataStamps::capture(&self.config);
        let fresh = RuntimeData::load(&self.config)?;
        {
            let mut guard = self.runtime.write().unwrap_or_else(|e| e.into_inner());
            *guard = Arc::new(fresh);
            let mut state = self.stamps.lock().unwrap_or_else(|e| e.into_inner());
            state.current = stamps;
            state.failed = None;
        }
        self.clear_static_cache();
        Ok(vec![
            "account",
            "user_settings",
            "routes",
            "plans",
            "services",
            "statsig",
        ])
    }

    pub fn cached_static(&self, body: &str) -> Option<Bytes> {
        self.static_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(body)
            .cloned()
    }

    pub fn cache_static(&self, body: &str, bytes: Bytes) {
        self.static_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(body.to_string(), bytes);
    }

    pub fn clear_static_cache(&self) {
        self.static_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// 记录一次请求（含未建模请求）：进环形缓冲、更新统计并写日志（写入前统一脱敏）。
    pub fn log_request(&self, entry: RequestLog) {
        let entry = entry.sanitized();
        let unmodeled = entry.event == EVENT_UNMODELED;
        {
            let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
            stats.requests_total += 1;
            *stats.by_status.entry(entry.status.to_string()).or_insert(0) += 1;
            if unmodeled {
                stats.unmodeled_total += 1;
            }
        }
        self.requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(entry.clone());
        if unmodeled {
            self.unmodeled
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(entry.clone());
        }
        self.log.write(&entry);
    }

    /// 只写日志，不进请求环形缓冲与统计（`server_start` / `reload` / `handler_error` 等事件）。
    pub fn log_event(&self, entry: RequestLog) {
        let entry = entry.sanitized();
        self.log.write(&entry);
    }

    pub fn recent_requests(&self, limit: usize) -> Vec<RequestLog> {
        let guard = self.requests.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .last_n(limit)
            .into_iter()
            .map(RequestLog::sanitized)
            .collect()
    }

    pub fn unmodeled_items(&self) -> Vec<RequestLog> {
        let guard = self.unmodeled.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .last_n(UNMODELED_RING_CAP)
            .into_iter()
            .map(RequestLog::sanitized)
            .collect()
    }

    pub fn unmodeled_count(&self) -> u64 {
        self.stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unmodeled_total
    }

    pub fn stats_snapshot(&self) -> Stats {
        self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn request_shutdown(&self) {
        let _ = self.shutdown.send(true);
    }
}

/// handler 的返回值：状态码、正文与响应头策略。
#[derive(Debug, Clone)]
pub struct HandlerResponse {
    pub status: u16,
    pub body: Bytes,
    /// `None` 表示不发 `Content-Type`（如 204）。
    pub content_type: Option<String>,
    /// 是否加 `Cache-Control: no-store`（JSON 响应加，代理透传与 204 不加）。
    pub cache_control: bool,
    /// 额外响应头（如实时语音 calls 的 `location`）；普通响应留空。
    pub extra_headers: Vec<(String, String)>,
}

impl HandlerResponse {
    pub fn json(value: &Value) -> Self {
        let body = serde_json::to_vec(value).expect("serde_json::Value 序列化不会失败");
        Self {
            status: 200,
            body: Bytes::from(body),
            content_type: Some("application/json".to_string()),
            cache_control: true,
            extra_headers: Vec::new(),
        }
    }

    pub fn no_content() -> Self {
        Self {
            status: 204,
            body: Bytes::new(),
            content_type: None,
            cache_control: false,
            extra_headers: Vec::new(),
        }
    }
}

/// handler 内部错误：统一映射为 `codexs.handler_error` 错误体并写 `handler_error` 日志。
#[derive(Debug, Clone)]
pub struct HandlerError {
    pub status: u16,
    pub detail: String,
}

impl HandlerError {
    pub fn internal(detail: impl Into<String>) -> Self {
        Self {
            status: 500,
            detail: detail.into(),
        }
    }

    pub fn upstream(detail: impl Into<String>) -> Self {
        Self {
            status: 502,
            detail: detail.into(),
        }
    }
}

/// 动态 handler 的请求上下文。
pub struct HandlerCtx<'a> {
    pub runtime: &'a RuntimeData,
    pub config: &'a CodexsConfig,
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub headers: &'a HeaderMap,
    pub body: &'a [u8],
}

/// 与传输层解耦的请求（便于单元测试直接调用分发逻辑）。
pub struct IncomingRequest {
    pub method: String,
    pub host: String,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// admin API（契约 §4）：明文 HTTP、仅回环监听。
pub mod admin {
    use std::collections::HashMap;
    use std::sync::Arc;

    use axum::extract::{Query, State};
    use axum::response::{IntoResponse, Response as AxumResponse};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use http::{Response as HttpResponse, StatusCode};
    use serde_json::{Value, json};

    use crate::router::{error_body, extract_host};
    use crate::state::{
        AppState, CODE_HANDLER_ERROR, CODE_NOT_FOUND, EVENT_HANDLER_ERROR, EVENT_RELOAD,
        RequestLog, Stats,
    };

    pub fn admin_router(state: Arc<AppState>) -> Router {
        Router::new()
            .route("/health", get(admin_health))
            .route("/routes", get(admin_routes))
            .route("/requests", get(admin_requests))
            .route("/unmodeled", get(admin_unmodeled))
            .route("/stats", get(admin_stats))
            .route("/reload", post(admin_reload))
            .route("/shutdown", post(admin_shutdown))
            .merge(crate::enhance_admin::routes())
            .merge(crate::crl_admin::routes())
            .fallback(admin_not_found)
            .with_state(state)
    }

    pub(crate) async fn admin_health(State(state): State<Arc<AppState>>) -> Json<Value> {
        let runtime = state.runtime();
        let listeners = vec![
            format!("chatgpt https://{}", state.config.server.chatgpt_listen),
            format!("ab https://{}", state.config.server.ab_listen),
            format!("admin http://{}", state.config.server.admin_listen),
        ];
        Json(json!({
            "ok": true,
            "version": codexs_core::VERSION,
            "uptime_ms": state.started_at.elapsed().as_millis() as u64,
            "account": {
                "plan_type": runtime.account.plan_type,
                "email": runtime.account.email,
            },
            "routes": runtime.routes.len(),
            "unmodeled_count": state.unmodeled_count(),
            "listeners": listeners,
        }))
    }

    async fn admin_routes(State(state): State<Arc<AppState>>) -> Json<Value> {
        let runtime = state.runtime();
        let routes: Vec<Value> = runtime
            .routes
            .iter()
            .map(|route| {
                json!({
                    "id": route.id,
                    "host": route.host,
                    "method": route.method,
                    "path": route.path,
                    "handler": route.handler,
                })
            })
            .collect();
        Json(json!({"count": routes.len(), "routes": routes}))
    }

    async fn admin_requests(
        State(state): State<Arc<AppState>>,
        Query(params): Query<HashMap<String, String>>,
    ) -> Json<Value> {
        let limit = params
            .get("limit")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(50)
            .min(500);
        Json(json!({"items": state.recent_requests(limit)}))
    }

    async fn admin_unmodeled(State(state): State<Arc<AppState>>) -> Json<Value> {
        Json(json!({
            "count": state.unmodeled_count(),
            "items": state.unmodeled_items(),
        }))
    }

    async fn admin_stats(State(state): State<Arc<AppState>>) -> Json<Stats> {
        Json(state.stats_snapshot())
    }

    async fn admin_reload(State(state): State<Arc<AppState>>) -> AxumResponse {
        match state.reload() {
            Ok(reloaded) => {
                let mut entry = RequestLog::event(
                    EVENT_RELOAD,
                    Some(format!("reloaded: {}", reloaded.join(","))),
                );
                entry.host = "admin".to_string();
                entry.method = "POST".to_string();
                entry.path = "/reload".to_string();
                entry.status = 200;
                state.log_event(entry);
                (
                    StatusCode::OK,
                    Json(json!({"ok": true, "reloaded": reloaded})),
                )
                    .into_response()
            }
            Err(e) => {
                let detail = codexs_core::redact::redact_text(&format!("reload failed: {e}"));
                let mut entry = RequestLog::event(EVENT_HANDLER_ERROR, Some(detail.clone()));
                entry.host = "admin".to_string();
                entry.method = "POST".to_string();
                entry.path = "/reload".to_string();
                entry.status = 500;
                entry.error_code = Some(CODE_HANDLER_ERROR.to_string());
                state.log_event(entry);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({
                        "error": {
                            "code": CODE_HANDLER_ERROR,
                            "message": detail,
                            "method": "POST",
                            "host": "admin",
                            "path": "/reload",
                        }
                    })),
                )
                    .into_response()
            }
        }
    }

    async fn admin_shutdown(State(state): State<Arc<AppState>>) -> Json<Value> {
        state.request_shutdown();
        Json(json!({"ok": true, "message": "shutting down"}))
    }

    async fn admin_not_found(req: axum::extract::Request) -> AxumResponse {
        let method = req.method().as_str().to_string();
        let path = req.uri().path().to_string();
        let host = extract_host(req.headers());
        let body = error_body(
            CODE_NOT_FOUND,
            "unknown admin endpoint",
            &method,
            &host,
            &path,
        );
        HttpResponse::builder()
            .status(StatusCode::NOT_FOUND)
            .header("content-type", "application/json")
            .header("cache-control", "no-store")
            .body(axum::body::Body::from(body))
            .unwrap_or_else(|_| HttpResponse::new(axum::body::Body::empty()))
            .into_response()
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
