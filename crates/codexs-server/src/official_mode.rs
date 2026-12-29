//! 官方模式状态与路由分类（规格 `docs/specs/dual-mode-routing.md` §2、§4、§9）。
//!
//! - 模式快照：`<data.dir>/mode.json` 按 `(mtime, len)` 缓存，缺失 → `local`；非法 → 保留最近有效并
//!   每文件版本记一次 `mode_invalid`；启动无最近有效 → 回落 `local` 并记。
//! - 开关缓存：`<data.dir>/official_routes.json` 走 `load_with_last_valid`，记 `official_routes_invalid`；
//!   配置里命中身份簇硬清单的拦截 id 被拒绝并记 `official_intercept_rejected`（每版本一次）。
//! - 分类顺序：身份簇硬清单 → 拦截清单（master 且开启且命中且未被拒绝）→ 已建模透传 → 未建模透传/404。

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use bytes::Bytes;
use codexs_core::mode::{Mode, ModeFile, ModeRead, mode_path, read_mode};
use codexs_core::official_routes::{
    INTERCEPT_IDS, OfficialRoutes, OfficialRoutesLoad, OfficialRoutesStatus, official_routes_path,
};
use codexs_core::routes::{RouteDef, match_route, pattern_matches};
use http::Response as HttpResponse;
use http_body_util::combinators::BoxBody;

use crate::router::{boxed, elapsed_ms, error_response};
use crate::state::{AppState, EVENT_REQUEST, RequestLog};

pub const EVENT_MODE_SWITCH: &str = "mode_switch";
#[allow(dead_code)]
pub const EVENT_MODE_SWITCH_FAILED: &str = "mode_switch_failed";
pub const EVENT_MODE_INVALID: &str = "mode_invalid";
pub const EVENT_OFFICIAL_PASSTHROUGH: &str = "official_passthrough";
pub const EVENT_OFFICIAL_INTERCEPT: &str = "official_intercept";
pub const EVENT_OFFICIAL_UNMODELED_PASSTHROUGH: &str = "official_unmodeled_passthrough";
pub const EVENT_OFFICIAL_UNMODELED_BLOCKED: &str = "official_unmodeled_blocked";
pub const EVENT_OFFICIAL_INTERCEPT_REJECTED: &str = "official_intercept_rejected";
pub const EVENT_OFFICIAL_ROUTES_INVALID: &str = "official_routes_invalid";
pub const EVENT_OFFICIAL_UPSTREAM_ERROR: &str = "official_upstream_error";
pub const EVENT_OFFICIAL_BODY_REJECTED: &str = "official_body_rejected";
pub const EVENT_OFFICIAL_STREAM_ABORTED: &str = "official_stream_aborted";
pub const EVENT_OFFICIAL_TOKEN_REFRESH: &str = "official_token_refresh";

/// 规格 §9 的 13 个审计事件（`mode_switch_failed` 由 UI/CLI 写者记录）。
#[allow(dead_code)]
pub const AUDIT_EVENTS: [&str; 13] = [
    EVENT_MODE_SWITCH,
    EVENT_MODE_SWITCH_FAILED,
    EVENT_MODE_INVALID,
    EVENT_OFFICIAL_PASSTHROUGH,
    EVENT_OFFICIAL_INTERCEPT,
    EVENT_OFFICIAL_UNMODELED_PASSTHROUGH,
    EVENT_OFFICIAL_UNMODELED_BLOCKED,
    EVENT_OFFICIAL_INTERCEPT_REJECTED,
    EVENT_OFFICIAL_ROUTES_INVALID,
    EVENT_OFFICIAL_UPSTREAM_ERROR,
    EVENT_OFFICIAL_BODY_REJECTED,
    EVENT_OFFICIAL_STREAM_ABORTED,
    EVENT_OFFICIAL_TOKEN_REFRESH,
];

pub const CODE_UPSTREAM_NOT_CONFIGURED: &str = "codexs.upstream_not_configured";
pub const CODE_UPSTREAM_PROXY_UNSUPPORTED: &str = "codexs.upstream_proxy_unsupported";
pub const CODE_UPSTREAM_PROXY_ERROR: &str = "codexs.upstream_proxy_error";
pub const CODE_UPSTREAM_TLS_ERROR: &str = "codexs.upstream_tls_error";
pub const CODE_UPSTREAM_TIMEOUT: &str = "codexs.upstream_timeout";
pub const CODE_UPSTREAM_ERROR: &str = "codexs.upstream_error";
pub const CODE_UPSTREAM_BODY_TOO_LARGE: &str = "codexs.upstream_body_too_large";
pub const CODE_WS_PASSTHROUGH_UNSUPPORTED: &str = "codexs.ws_passthrough_unsupported";
pub const CODE_BAD_REQUEST: &str = "codexs.bad_request";

pub const IDENTITY_HOST_AUTH: &str = "auth.openai.com";
pub const IDENTITY_HOST_CHATGPT: &str = "chatgpt.com";

/// 规格 §4.2 身份簇硬清单：`chatgpt.com` 上的精确路径（任意方法）。
pub const IDENTITY_CHATGPT_PATHS: [&str; 11] = [
    "/backend-api/me",
    "/backend-api/codex/profiles/me",
    "/backend-api/codex/accounts/check",
    "/backend-api/models",
    "/backend-api/models/",
    "/backend-api/tpp/models",
    "/backend-api/tpp/models/",
    "/backend-api/codex/models",
    "/backend-api/wham/models",
    "/backend-api/codex/wham/models",
    "/backend-api/codex/responses",
];

/// 规格 §4.3 拦截表的一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterceptRule {
    pub id: &'static str,
    /// `None` = 任意 host。
    pub host: Option<&'static str>,
    /// `None` = 任意方法。
    pub method: Option<&'static str>,
    pub path: &'static str,
    pub handler: &'static str,
}

/// 规格 §4.3 的 12 个拦截规则（顺序与 `INTERCEPT_IDS` 一致，handler 与 `config/routes.toml` 一致）。
pub const INTERCEPT_RULES: [InterceptRule; 12] = [
    InterceptRule {
        id: "skydive_realtime",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/realtime/sd",
        handler: "skydive_proxy",
    },
    InterceptRule {
        id: "voice_realtime_connections",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/realtime/v1/voice/connections",
        handler: "voice_proxy",
    },
    InterceptRule {
        id: "voice_realtime_calls",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/wham/realtime/calls",
        handler: "voice_proxy",
    },
    InterceptRule {
        id: "cua_realtime",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/realtime/cua",
        handler: "cua_proxy",
    },
    InterceptRule {
        id: "prediction",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/codex-app-server/prediction",
        handler: "prediction_proxy",
    },
    InterceptRule {
        id: "dictation_stream",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/dictation/stream",
        handler: "dictation_proxy",
    },
    InterceptRule {
        id: "dictation_stream_v2",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/dictation/v2/stream",
        handler: "dictation_proxy",
    },
    InterceptRule {
        id: "images_generations",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/codex/images/generations",
        handler: "images_proxy",
    },
    InterceptRule {
        id: "images_edits",
        host: Some(IDENTITY_HOST_CHATGPT),
        method: None,
        path: "/backend-api/codex/images/edits",
        handler: "images_proxy",
    },
    InterceptRule {
        id: "transcribe",
        host: None,
        method: Some("POST"),
        path: "/backend-api/transcribe",
        handler: "transcribe",
    },
    InterceptRule {
        id: "dictation_stream_connect_info",
        host: None,
        method: None,
        path: "/backend-api/codex/dictation-stream-connect-info",
        handler: "dictation_stream_connect_info",
    },
    InterceptRule {
        id: "skydive_feedback_complete",
        host: None,
        method: Some("POST"),
        path: "/backend-api/conversation/voice/skydive/feedback/complete",
        handler: "static",
    },
];

/// 分类结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 身份簇硬清单：直接透传（审计 `identity=1`）。
    IdentityPassthrough,
    /// 拦截命中：走本地 handler。
    Intercept { route_id: String, handler: String },
    /// 已建模路由：透传并记命中 `route_id`。
    ModeledPassthrough { route_id: String },
    /// 未建模且 `unmodeled_passthrough=true`：透传 + 审计。
    UnmodeledPassthrough,
    /// 未建模且 `unmodeled_passthrough=false`：404。
    UnmodeledBlocked,
}

/// 请求开头的模式快照（请求内不变）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSnapshot {
    pub mode: Mode,
    pub epoch: u64,
}

impl ModeSnapshot {
    pub fn local() -> Self {
        Self {
            mode: Mode::Local,
            epoch: 0,
        }
    }

    pub fn is_official(&self) -> bool {
        self.mode == Mode::Official
    }
}

/// 一次请求使用的开关快照 + 被拒绝的拦截 id 集合。
#[derive(Debug, Clone)]
pub struct RoutesSnapshot {
    pub routes: OfficialRoutes,
    pub rejected: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileVersion {
    modified: Option<SystemTime>,
    len: Option<u64>,
}

fn file_version(path: &Path) -> Option<FileVersion> {
    let meta = fs::metadata(path).ok()?;
    Some(FileVersion {
        modified: meta.modified().ok(),
        len: Some(meta.len()),
    })
}

#[derive(Default)]
struct ModeCache {
    observed: bool,
    version: Option<FileVersion>,
    last_valid: Option<ModeFile>,
    last_logged_invalid: Option<Option<FileVersion>>,
}

#[derive(Default)]
struct RoutesCache {
    observed: bool,
    version: (Option<FileVersion>, Option<FileVersion>),
    last_valid: Option<OfficialRoutes>,
    last_logged_invalid: Option<Option<FileVersion>>,
    last_rejected_version: Option<(Option<FileVersion>, Option<FileVersion>)>,
    routes: OfficialRoutes,
    rejected: Vec<String>,
}

/// 挂在 `AppState` 上的模式/开关缓存（只读、不加锁文件）。
#[derive(Default)]
pub struct OfficialState {
    mode: Mutex<ModeCache>,
    routes: Mutex<RoutesCache>,
}

impl OfficialState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn event_row(
    event: &str,
    host: &str,
    method: &str,
    path: &str,
    status: u16,
    duration_ms: u64,
    route_id: Option<String>,
    handler: Option<String>,
    error_code: Option<String>,
    detail: Option<String>,
) -> RequestLog {
    let mut entry = RequestLog::request(
        event,
        host,
        method,
        path,
        status,
        duration_ms,
        route_id,
        handler,
        error_code,
    );
    entry.detail = detail;
    entry
}

/// 审计/错误事件行构造（`ts` 自动填，字段白名单见规格 §9）。
#[allow(clippy::too_many_arguments)]
pub fn audit_row(
    event: &str,
    host: &str,
    method: &str,
    path: &str,
    status: u16,
    duration_ms: u64,
    route_id: Option<String>,
    handler: Option<String>,
    error_code: Option<String>,
    detail: Option<String>,
) -> RequestLog {
    event_row(
        event,
        host,
        method,
        path,
        status,
        duration_ms,
        route_id,
        handler,
        error_code,
        detail,
    )
}

fn reason_kind(reason: &str) -> &str {
    reason
        .split_once(':')
        .map(|(kind, _)| kind.trim())
        .filter(|kind| !kind.is_empty())
        .unwrap_or(reason)
}

fn snapshot_from(cache: &ModeCache) -> ModeSnapshot {
    match &cache.last_valid {
        Some(file) => ModeSnapshot {
            mode: file.mode,
            epoch: file.epoch,
        },
        None => ModeSnapshot::local(),
    }
}

/// 取当前模式快照（按文件版本缓存；变化时重读并记录 `mode_switch` / `mode_invalid`）。
pub fn mode_snapshot(state: &AppState) -> ModeSnapshot {
    let data_dir = &state.config.data.dir;
    let path = mode_path(data_dir);
    let version = file_version(&path);
    let mut pending: Vec<RequestLog> = Vec::new();
    let snapshot = {
        let mut cache = state
            .official
            .mode
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.observed && cache.version == version {
            snapshot_from(&cache)
        } else {
            let previous = cache.last_valid.clone();
            match read_mode(data_dir) {
                ModeRead::Missing => {
                    cache.last_valid = None;
                    cache.last_logged_invalid = None;
                }
                ModeRead::Valid(file) => {
                    if let Some(prev) = &previous
                        && (prev.epoch != file.epoch || prev.mode != file.mode)
                    {
                        pending.push(event_row(
                            EVENT_MODE_SWITCH,
                            "",
                            "",
                            "",
                            0,
                            0,
                            None,
                            None,
                            None,
                            Some(format!(
                                "{}->{} epoch={} actor={}",
                                prev.mode, file.mode, file.epoch, file.updated_by
                            )),
                        ));
                    }
                    cache.last_valid = Some(file);
                    cache.last_logged_invalid = None;
                }
                ModeRead::Invalid { reason } => {
                    if cache.last_logged_invalid != Some(version) {
                        pending.push(event_row(
                            EVENT_MODE_INVALID,
                            "",
                            "",
                            "",
                            0,
                            0,
                            None,
                            None,
                            None,
                            Some(format!(
                                "path={} reason={}",
                                path.display(),
                                reason_kind(&reason)
                            )),
                        ));
                        cache.last_logged_invalid = Some(version);
                    }
                }
            }
            cache.version = version;
            cache.observed = true;
            snapshot_from(&cache)
        }
    };
    for entry in pending {
        state.log_event(entry);
    }
    snapshot
}

fn normalize_host(host: &str) -> String {
    let raw = host.trim().to_ascii_lowercase();
    if let Some(rest) = raw.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return rest[..end].to_string();
    }
    raw.split(':').next().unwrap_or("").to_string()
}

/// 身份簇硬清单（规格 §4.2）：`auth.openai.com` 全部路径 + `chatgpt.com` 的 me/models/responses 精确路径。
pub fn is_identity_cluster(host: &str, path: &str) -> bool {
    let host = normalize_host(host);
    if host == IDENTITY_HOST_AUTH {
        return true;
    }
    host == IDENTITY_HOST_CHATGPT && IDENTITY_CHATGPT_PATHS.contains(&path)
}

fn route_hits_identity(route: &RouteDef) -> bool {
    let host = route.host.as_deref();
    // 显式指向 auth.openai.com 的路由命中其「任意路径」硬清单。
    if host.is_some_and(|h| h.eq_ignore_ascii_case(IDENTITY_HOST_AUTH)) {
        return true;
    }
    let matches_chatgpt = host.is_none_or(|h| h.eq_ignore_ascii_case(IDENTITY_HOST_CHATGPT));
    if !matches_chatgpt {
        return false;
    }
    IDENTITY_CHATGPT_PATHS
        .iter()
        .any(|path| pattern_matches(&route.path, path).is_some())
}

fn rule_hits_identity(rule: &InterceptRule) -> bool {
    if rule
        .host
        .is_some_and(|h| h.eq_ignore_ascii_case(IDENTITY_HOST_AUTH))
    {
        return true;
    }
    let matches_chatgpt = rule
        .host
        .is_none_or(|h| h.eq_ignore_ascii_case(IDENTITY_HOST_CHATGPT));
    matches_chatgpt && IDENTITY_CHATGPT_PATHS.contains(&rule.path)
}

fn compute_rejected(routes_cfg: &OfficialRoutes, manifest: &[RouteDef]) -> Vec<String> {
    let mut rejected = Vec::new();
    for id in INTERCEPT_IDS {
        if routes_cfg.intercepts.get(id).copied() != Some(true) {
            continue;
        }
        let manifest_hit = manifest
            .iter()
            .any(|route| route.id == id && route_hits_identity(route));
        let rule_hit = INTERCEPT_RULES
            .iter()
            .find(|rule| rule.id == id)
            .is_some_and(rule_hits_identity);
        if manifest_hit || rule_hit {
            rejected.push(id.to_string());
        }
    }
    rejected
}

/// 取当前开关快照（按 `official_routes.json` + 路由清单版本缓存）。
pub fn routes_snapshot(state: &AppState, manifest: &[RouteDef]) -> RoutesSnapshot {
    let data_dir = &state.config.data.dir;
    let path = official_routes_path(data_dir);
    let routes_version = file_version(&path);
    let manifest_version = file_version(&state.config.routes.manifest);
    let version = (routes_version, manifest_version);
    let mut pending: Vec<RequestLog> = Vec::new();
    let snapshot = {
        let mut cache = state
            .official
            .routes
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.observed && cache.version == version {
            RoutesSnapshot {
                routes: cache.routes.clone(),
                rejected: cache.rejected.iter().cloned().collect(),
            }
        } else {
            let load: OfficialRoutesLoad =
                OfficialRoutes::load_with_last_valid(&path, cache.last_valid.as_ref());
            let mut invalid_reasons: Vec<String> = Vec::new();
            match load.status {
                OfficialRoutesStatus::Missing => {}
                OfficialRoutesStatus::Loaded => {
                    if !load.reasons.is_empty() {
                        invalid_reasons = load.reasons.clone();
                    }
                }
                OfficialRoutesStatus::Invalid => {
                    invalid_reasons = load.reasons.clone();
                }
            }
            cache.routes = load.routes.clone();
            cache.last_valid = Some(load.routes.clone());
            if !invalid_reasons.is_empty() && cache.last_logged_invalid != Some(routes_version) {
                pending.push(event_row(
                    EVENT_OFFICIAL_ROUTES_INVALID,
                    "",
                    "",
                    "",
                    0,
                    0,
                    None,
                    None,
                    None,
                    Some(format!(
                        "path={} reason={}",
                        path.display(),
                        invalid_reasons.join("; ")
                    )),
                ));
                cache.last_logged_invalid = Some(routes_version);
            }
            let rejected = compute_rejected(&cache.routes, manifest);
            if cache.last_rejected_version != Some(version) {
                for id in &rejected {
                    pending.push(event_row(
                        EVENT_OFFICIAL_INTERCEPT_REJECTED,
                        "",
                        "",
                        "",
                        0,
                        0,
                        Some(id.clone()),
                        None,
                        None,
                        Some("identity_cluster".to_string()),
                    ));
                }
                cache.last_rejected_version = Some(version);
            }
            cache.rejected = rejected;
            cache.version = version;
            cache.observed = true;
            RoutesSnapshot {
                routes: cache.routes.clone(),
                rejected: cache.rejected.iter().cloned().collect(),
            }
        }
    };
    for entry in pending {
        state.log_event(entry);
    }
    snapshot
}

fn rule_matches(rule: &InterceptRule, host: &str, method: &str, path: &str) -> bool {
    let host_ok = rule.host.is_none_or(|h| h.eq_ignore_ascii_case(host));
    let method_ok = rule.method.is_none_or(|m| m.eq_ignore_ascii_case(method));
    host_ok && method_ok && rule.path == path
}

/// 规格 §4.1 分类：身份簇 → 拦截清单 → 已建模透传 → 未建模透传/404。
pub fn classify(
    snapshot: &RoutesSnapshot,
    manifest: &[RouteDef],
    host: &str,
    method: &str,
    path: &str,
    _upgrade: bool,
) -> Decision {
    let host = normalize_host(host);
    if is_identity_cluster(&host, path) {
        return Decision::IdentityPassthrough;
    }
    for rule in INTERCEPT_RULES.iter() {
        if !snapshot.routes.is_enabled(rule.id) || snapshot.rejected.contains(rule.id) {
            continue;
        }
        if rule_matches(rule, &host, method, path) {
            let handler = manifest
                .iter()
                .find(|route| route.id == rule.id)
                .map(|route| route.handler.clone())
                .unwrap_or_else(|| rule.handler.to_string());
            return Decision::Intercept {
                route_id: rule.id.to_string(),
                handler,
            };
        }
    }
    let lookup_method = if method.eq_ignore_ascii_case("HEAD") {
        "GET"
    } else {
        method
    };
    if let Some(matched) = match_route(manifest, &host, lookup_method, path) {
        return Decision::ModeledPassthrough {
            route_id: matched.route.id.clone(),
        };
    }
    if snapshot.routes.unmodeled_passthrough {
        Decision::UnmodeledPassthrough
    } else {
        Decision::UnmodeledBlocked
    }
}

/// 官方模式请求体读取失败：超限 → 413 `codexs.upstream_body_too_large`；其它 → 400。
pub fn handle_official_body_error(
    state: &AppState,
    host: &str,
    method: &str,
    path: &str,
    limit: usize,
    err: &(dyn std::error::Error + Send + Sync + 'static),
    started: Instant,
) -> HttpResponse<BoxBody<Bytes, std::io::Error>> {
    let duration = elapsed_ms(started);
    if err
        .downcast_ref::<http_body_util::LengthLimitError>()
        .is_some()
    {
        let code = CODE_UPSTREAM_BODY_TOO_LARGE;
        state.log_event(audit_row(
            EVENT_OFFICIAL_BODY_REJECTED,
            host,
            method,
            path,
            413,
            duration,
            None,
            None,
            Some(code.to_string()),
            Some(format!("limit={limit}")),
        ));
        state.log_request(RequestLog::request(
            EVENT_REQUEST,
            host,
            method,
            path,
            413,
            duration,
            None,
            None,
            Some(code.to_string()),
        ));
        let message = format!("official 请求体超过上限（limit={limit} bytes）");
        boxed(error_response(method, 413, code, &message, host, path))
    } else {
        let code = CODE_BAD_REQUEST;
        let detail = format!("request body read failed: {err}");
        state.log_event(audit_row(
            EVENT_OFFICIAL_UPSTREAM_ERROR,
            host,
            method,
            path,
            400,
            duration,
            None,
            None,
            Some(code.to_string()),
            Some("stage=request_body".to_string()),
        ));
        state.log_request(RequestLog::request(
            EVENT_REQUEST,
            host,
            method,
            path,
            400,
            duration,
            None,
            None,
            Some(code.to_string()),
        ));
        boxed(error_response(method, 400, code, &detail, host, path))
    }
}

#[cfg(test)]
#[path = "official_mode_tests.rs"]
mod tests;
