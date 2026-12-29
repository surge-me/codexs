//! admin API：个性化增强与压缩续接的状态、开关与手动同步。
//!
//! 口径见 `docs/specs/enhanced-settings.md` 与 `docs/architecture/contracts.md` §4：
//! `GET/POST /enhance/personalization`、`POST /enhance/personalization/sync`、
//! `GET/POST /enhance/continuity`；失败返回 500 `{"error":"…"}`。

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use codexs_core::enhance::{self, ContinuityStatus, EnhanceStatus, SyncReport};
use http::StatusCode;
use serde_json::{Map, Value, json};

use crate::state::AppState;

/// 挂到 admin router 上的增强设置路由（在 `with_state` 之前 merge）。
pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/enhance/personalization",
            get(get_personalization).post(set_personalization),
        )
        .route("/enhance/personalization/sync", post(sync_personalization))
        .route(
            "/enhance/continuity",
            get(get_continuity).post(set_continuity),
        )
}

fn status_map(status: &EnhanceStatus) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("enabled".to_string(), json!(status.enabled));
    map.insert("in_sync".to_string(), json!(status.in_sync));
    map.insert("block_present".to_string(), json!(status.block_present));
    map.insert("instruction".to_string(), json!(status.instruction));
    map.insert(
        "target_path".to_string(),
        json!(status.target_path.display().to_string()),
    );
    map.insert(
        "resolved_path".to_string(),
        json!(status.resolved_path.display().to_string()),
    );
    map.insert("error".to_string(), json!(status.error));
    map.insert("state_error".to_string(), json!(status.state_error));
    map.insert("doc_error".to_string(), json!(status.doc_error));
    map
}

fn continuity_status_map(status: &ContinuityStatus) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("enabled".to_string(), json!(status.enabled));
    map.insert("block_present".to_string(), json!(status.block_present));
    map.insert("in_sync".to_string(), json!(status.in_sync));
    map.insert("state_error".to_string(), json!(status.state_error));
    map.insert("error".to_string(), json!(status.error));
    map
}

fn report_fields(report: &SyncReport) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("changed".to_string(), json!(report.changed));
    map.insert(
        "backup".to_string(),
        json!(report.backup.as_ref().map(|p| p.display().to_string())),
    );
    map
}

fn error_response(status: StatusCode, message: String) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn parse_enabled_body(body: &Bytes) -> Result<bool, Response> {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(error) => {
            return Err(error_response(
                StatusCode::BAD_REQUEST,
                format!("请求体不是合法 JSON：{error}"),
            ));
        }
    };
    parsed
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            error_response(
                StatusCode::BAD_REQUEST,
                "请求体需为 {\"enabled\": bool}".to_string(),
            )
        })
}

/// `GET /enhance/personalization`：状态 JSON。
pub(crate) async fn get_personalization(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(Value::Object(status_map(&enhance::status(&state.config))))
}

/// `POST /enhance/personalization`：body `{"enabled": bool}` → 写状态并同步。
pub(crate) async fn set_personalization(
    State(state): State<Arc<AppState>>,
    body: Bytes,
) -> Response {
    let enabled = match parse_enabled_body(&body) {
        Ok(enabled) => enabled,
        Err(response) => return response,
    };
    match enhance::set_personalization_enabled(&state.config, enabled) {
        Ok((report, notice)) => {
            let mut out = status_map(&enhance::status(&state.config));
            for (key, value) in report_fields(&report) {
                out.insert(key, value);
            }
            out.insert("notice".to_string(), json!(notice));
            Json(Value::Object(out)).into_response()
        }
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// `POST /enhance/personalization/sync`：立即同步两个托管块。
pub(crate) async fn sync_personalization(State(state): State<Arc<AppState>>) -> Response {
    match enhance::sync_all(&state.config) {
        Ok(report) => {
            let mut out = status_map(&enhance::status(&state.config));
            for (key, value) in report_fields(&report) {
                out.insert(key, value);
            }
            Json(Value::Object(out)).into_response()
        }
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// `GET /enhance/continuity`：压缩续接状态 JSON。
pub(crate) async fn get_continuity(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(Value::Object(continuity_status_map(
        &enhance::continuity_status(&state.config),
    )))
}

/// `POST /enhance/continuity`：body `{"enabled": bool}` → 写状态并同步两个托管块。
pub(crate) async fn set_continuity(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let enabled = match parse_enabled_body(&body) {
        Ok(enabled) => enabled,
        Err(response) => return response,
    };
    match enhance::set_continuity_enabled(&state.config, enabled) {
        Ok((report, notice)) => {
            let mut out = continuity_status_map(&enhance::continuity_status(&state.config));
            for (key, value) in report_fields(&report) {
                out.insert(key, value);
            }
            out.insert("notice".to_string(), json!(notice));
            Json(Value::Object(out)).into_response()
        }
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}
