//! admin API：CRL（证书吊销列表）分发点。
//!
//! 口径见 `docs/architecture/contracts.md` §4：`GET /codexs/crl` 返回由 CA 现签的空 CRL（DER，
//! `Content-Type: application/pkix-crl`）。叶子证书的 CRL 分发点写的是同一 URL（`codexs_core::certs::crl_url`），
//! schannel 客户端（如 Skydive.exe 的 URLSession / libcurl）校验叶子证书时按它拉取 CRL 完成吊销检查。
//! 失败返回 500 文本「生成 CRL 失败：…」（不吞错）。

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use codexs_core::certs;
use http::{StatusCode, header};

use crate::state::AppState;

/// 挂到 admin router 上的 CRL 路由（在 `with_state` 之前 merge）。
pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route(certs::CRL_PATH, get(get_crl))
}

/// `GET /codexs/crl`：用当前配置的 CA 现签 CRL 并返回 DER。
pub(crate) async fn get_crl(State(state): State<Arc<AppState>>) -> Response {
    let tls = &state.config.server.tls;
    match certs::generate_crl(&tls.ca_cert, &tls.ca_key) {
        Ok(der) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/pkix-crl")],
            der,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            format!("生成 CRL 失败：{e}"),
        )
            .into_response(),
    }
}
