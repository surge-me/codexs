//! 401 单飞刷新（规格 §5.5）：仅 `oauth_client_id` 非空且 `official/auth.json` 有 `refresh_token` 时启用。
//!
//! 每个 profile 同一时刻至多一个刷新在飞：并发 401 在互斥锁上排队，先到者经同一 CONNECT 发
//! `POST https://auth.openai.com/oauth/token`（标准 OAuth2 `refresh_token` grant），成功后备份 + 原子写
//! `official/auth.json`；后到者看到 access_token 已变化直接复用，或命中同 `refresh_token` 的缓存结果
//! （失败也只打一次网络）。审计只记 `result=<ok/fail> profile=official`，不记任何 token 片段。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use codexs_core::upstream_config::UpstreamConfig;
use http::HeaderMap;
use serde_json::Value;

use crate::official_mode::{EVENT_OFFICIAL_TOKEN_REFRESH, audit_row};
use crate::passthrough::read_all_body;
use crate::proxy_connect::{exchange_head, open_tunnel};
use crate::state::AppState;

const REFRESH_HOST: &str = "auth.openai.com";
const REFRESH_PATH: &str = "/oauth/token";
const MAX_REFRESH_RESPONSE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
enum RefreshOutcome {
    Ok(String),
    Fail,
}

impl RefreshOutcome {
    fn into_option(self) -> Option<String> {
        match self {
            RefreshOutcome::Ok(token) => Some(token),
            RefreshOutcome::Fail => None,
        }
    }
}

const REFRESH_CACHE_TTL: Duration = Duration::from_secs(5);

struct RefreshInner {
    /// 最近一次刷新尝试：`(失败请求的 access_token, refresh_token, 结果, 时刻)`。
    last: Option<(String, String, RefreshOutcome, Instant)>,
}

/// 挂在 `AppState` 上的 401 刷新协调器。
pub struct RefreshCoordinator {
    inner: tokio::sync::Mutex<RefreshInner>,
}

impl Default for RefreshCoordinator {
    fn default() -> Self {
        Self {
            inner: tokio::sync::Mutex::new(RefreshInner { last: None }),
        }
    }
}

impl RefreshCoordinator {
    pub fn new() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone)]
struct AuthTokens {
    access_token: String,
    refresh_token: String,
}

fn auth_json_path(state: &AppState) -> PathBuf {
    state.config.official_codex_home().join("auth.json")
}

fn read_auth_doc(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn tokens_from_doc(doc: &Value) -> Option<AuthTokens> {
    let tokens = doc.get("tokens")?;
    let access_token = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let refresh_token = tokens
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(AuthTokens {
        access_token,
        refresh_token,
    })
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

async fn perform_refresh(
    cfg: &UpstreamConfig,
    refresh_token: &str,
) -> Result<(String, Option<String>), String> {
    let client_id = cfg.oauth_client_id.trim();
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        url_encode(refresh_token),
        url_encode(client_id)
    );
    let request = format!(
        "POST {REFRESH_PATH} HTTP/1.1\r\nHost: {REFRESH_HOST}\r\nContent-Type: application/x-www-form-urlencoded\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let mut stream = open_tunnel(cfg, REFRESH_HOST)
        .await
        .map_err(|error| error.message)?;
    let head = exchange_head(stream.as_mut(), request.as_bytes(), cfg, REFRESH_HOST)
        .await
        .map_err(|error| error.message)?;
    let status = head.status;
    let (_, response_body) = read_all_body(
        stream.as_mut(),
        head,
        "POST",
        MAX_REFRESH_RESPONSE_BYTES,
        cfg,
        REFRESH_HOST,
    )
    .await
    .map_err(|error| error.message)?;
    if status != 200 {
        return Err(format!("refresh endpoint status={status}"));
    }
    let value: Value = serde_json::from_slice(&response_body)
        .map_err(|e| format!("refresh response not json: {e}"))?;
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| "refresh response missing access_token".to_string())?
        .to_string();
    let refresh_token = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    Ok((access_token, refresh_token))
}

fn write_auth_tokens(
    path: &Path,
    doc: &Value,
    new_access: &str,
    new_refresh: Option<&str>,
) -> Result<(), String> {
    let mut doc = doc.clone();
    let tokens = doc
        .get_mut("tokens")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "auth.json 缺少 tokens 对象".to_string())?;
    tokens.insert(
        "access_token".to_string(),
        Value::String(new_access.to_string()),
    );
    if let Some(refresh) = new_refresh
        && !refresh.is_empty()
    {
        tokens.insert(
            "refresh_token".to_string(),
            Value::String(refresh.to_string()),
        );
    }
    let mut text =
        serde_json::to_string_pretty(&doc).map_err(|e| format!("序列化 auth.json 失败：{e}"))?;
    text.push('\n');
    codexs_core::backup::write_with_backup(path, &text)
        .map_err(|e| format!("写 auth.json 失败：{e}"))?;
    Ok(())
}

fn log_refresh(state: &AppState, ok: bool, started: Instant) {
    let duration = started.elapsed().as_millis() as u64;
    let result = if ok { "ok" } else { "fail" };
    state.log_event(audit_row(
        EVENT_OFFICIAL_TOKEN_REFRESH,
        "",
        "",
        "",
        0,
        duration,
        None,
        None,
        None,
        Some(format!("result={result} profile=official")),
    ));
}

/// 从请求头取 `Authorization: Bearer <token>` 的 token 部分（仅内存比较，不入日志）。
pub(crate) fn extract_bearer(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())?;
    let (scheme, rest) = raw.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    (!token.is_empty()).then(|| token.to_string())
}

/// 401 后尝试单飞刷新；返回新的 access_token（刷新成功时），否则 `None`（原样透传 401）。
pub(crate) async fn refresh_after_401(
    state: &AppState,
    cfg: &UpstreamConfig,
    failed_token: Option<&str>,
) -> Option<String> {
    if cfg.oauth_client_id.trim().is_empty() {
        return None;
    }
    let path = auth_json_path(state);
    let initial_doc = read_auth_doc(&path)?;
    let initial = tokens_from_doc(&initial_doc)?;
    if initial.refresh_token.is_empty() {
        return None;
    }
    let failed_token = failed_token
        .map(str::to_string)
        .unwrap_or_else(|| initial.access_token.clone());

    let mut inner = state.refresh.inner.lock().await;
    // 等锁期间其它请求可能已完成刷新：access_token 已不是失败时那个则直接复用。
    if let Some(current_doc) = read_auth_doc(&path)
        && let Some(current) = tokens_from_doc(&current_doc)
        && !current.access_token.is_empty()
        && current.access_token != failed_token
    {
        return Some(current.access_token);
    }
    if let Some((cached_failed, cached_refresh, outcome, at)) = &inner.last
        && cached_failed == &failed_token
        && cached_refresh == &initial.refresh_token
        && at.elapsed() < REFRESH_CACHE_TTL
    {
        return outcome.clone().into_option();
    }

    let started = Instant::now();
    match perform_refresh(cfg, &initial.refresh_token).await {
        Ok((new_access, new_refresh)) => {
            let base_doc = read_auth_doc(&path).unwrap_or_else(|| initial_doc.clone());
            match write_auth_tokens(&path, &base_doc, &new_access, new_refresh.as_deref()) {
                Ok(()) => {
                    log_refresh(state, true, started);
                    inner.last = Some((
                        failed_token.clone(),
                        initial.refresh_token.clone(),
                        RefreshOutcome::Ok(new_access.clone()),
                        Instant::now(),
                    ));
                    Some(new_access)
                }
                Err(_) => {
                    log_refresh(state, false, started);
                    inner.last = Some((
                        failed_token.clone(),
                        initial.refresh_token.clone(),
                        RefreshOutcome::Fail,
                        Instant::now(),
                    ));
                    None
                }
            }
        }
        Err(_) => {
            log_refresh(state, false, started);
            inner.last = Some((
                failed_token.clone(),
                initial.refresh_token.clone(),
                RefreshOutcome::Fail,
                Instant::now(),
            ));
            None
        }
    }
}

#[cfg(test)]
#[path = "token_refresh_tests.rs"]
mod tests;
