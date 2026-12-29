//! 官方 WebSocket 透传（规格 §4.3/§6/§10.1）：Upgrade 隧道经 CONNECT+TLS 发原请求，
//! 101 原样回传并用 `hyper::upgrade::on` 拿客户端流后双向 copy（取消/半关闭/关闭两侧）；
//! 上游非 101 原样返回；缺少升级句柄时返回 501 `codexs.ws_passthrough_unsupported`。

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use bytes::Bytes;
use http::Response as HttpResponse;
use http_body_util::BodyExt;
use http_body_util::combinators::BoxBody;
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::official_mode::{EVENT_OFFICIAL_STREAM_ABORTED, audit_row};
use crate::passthrough::{
    PassthroughMeta, boxed_full_response, build_upstream_request, log_passthrough_success,
    read_all_body,
};
use crate::proxy_connect::{
    UpstreamError, exchange_head, filter_response_headers, open_tunnel, response_framing,
};
use crate::state::{AppState, IncomingRequest};
use crate::ws_client::IoStream;

const MAX_WS_ERROR_BODY_BYTES: usize = 4 * 1024 * 1024;

async fn copy_half<R, W>(
    mut reader: R,
    mut writer: W,
    prefix: Vec<u8>,
    bytes: Arc<AtomicU64>,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if !prefix.is_empty() {
        writer.write_all(&prefix).await?;
        bytes.fetch_add(prefix.len() as u64, Ordering::Relaxed);
    }
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).await?;
        writer.flush().await?;
        bytes.fetch_add(n as u64, Ordering::Relaxed);
    }
    writer.shutdown().await?;
    Ok(())
}

/// 双向 copy：一侧干净 EOF 只半关闭对端写方向，另一侧继续；任一侧出错关闭两侧。
async fn relay(
    client: TokioIo<Upgraded>,
    upstream: Box<dyn IoStream>,
    leftover: Vec<u8>,
) -> (Option<&'static str>, u64) {
    let (client_read, client_write) = tokio::io::split(client);
    let (up_read, up_write) = tokio::io::split(upstream);
    let bytes = Arc::new(AtomicU64::new(0));
    let mut c2u = Box::pin(copy_half(client_read, up_write, Vec::new(), bytes.clone()));
    let mut u2c = Box::pin(copy_half(up_read, client_write, leftover, bytes.clone()));
    let mut c2u_done = false;
    let mut u2c_done = false;
    while !(c2u_done && u2c_done) {
        tokio::select! {
            result = &mut c2u, if !c2u_done => {
                c2u_done = true;
                if result.is_err() {
                    return (Some("cancelled"), bytes.load(Ordering::Relaxed));
                }
            }
            result = &mut u2c, if !u2c_done => {
                u2c_done = true;
                if result.is_err() {
                    return (Some("upstream"), bytes.load(Ordering::Relaxed));
                }
            }
        }
    }
    (None, bytes.load(Ordering::Relaxed))
}

#[allow(clippy::too_many_arguments)]
fn log_ws_aborted(
    state: &AppState,
    host: &str,
    method: &str,
    path: &str,
    route_id: Option<String>,
    reason: &str,
    bytes: u64,
    started: Instant,
) {
    let duration = started.elapsed().as_millis() as u64;
    state.log_event(audit_row(
        EVENT_OFFICIAL_STREAM_ABORTED,
        host,
        method,
        path,
        101,
        duration,
        route_id,
        Some("official_passthrough".to_string()),
        None,
        Some(format!("reason={reason} bytes={bytes}")),
    ));
}

/// 官方 WebSocket 透传入口；`on_upgrade` 缺失返回 501 对应错误。
pub(crate) async fn forward_ws(
    state: &Arc<AppState>,
    req: &IncomingRequest,
    on_upgrade: Option<OnUpgrade>,
    meta: &PassthroughMeta,
    started: Instant,
) -> Result<HttpResponse<BoxBody<Bytes, io::Error>>, UpstreamError> {
    let Some(on_upgrade) = on_upgrade else {
        return Err(UpstreamError::ws_unsupported(&meta.target_host));
    };
    let cfg = &state.config.upstream;
    let request_bytes = build_upstream_request(req, &meta.target_host, true, None);
    let mut stream = open_tunnel(cfg, &meta.target_host).await?;
    let head = exchange_head(stream.as_mut(), &request_bytes, cfg, &meta.target_host).await?;
    if head.status != 101 {
        let status = head.status;
        let (headers, body) = read_all_body(
            stream.as_mut(),
            head,
            &req.method,
            MAX_WS_ERROR_BODY_BYTES,
            cfg,
            &meta.target_host,
        )
        .await?;
        let resp = boxed_full_response(status, headers, Bytes::from(body), &meta.target_host)?;
        log_passthrough_success(state, req, meta, status, started);
        return Ok(resp);
    }
    let framing = response_framing(head.status, &req.method, &head.headers);
    let headers = filter_response_headers(&head.headers, framing, true);
    let full = http_body_util::Full::new(Bytes::new()).map_err(|never| match never {});
    let mut resp = HttpResponse::new(BoxBody::new(full));
    *resp.status_mut() = http::StatusCode::SWITCHING_PROTOCOLS;
    for (name, value) in headers {
        resp.headers_mut().append(name, value);
    }
    log_passthrough_success(state, req, meta, 101, started);
    let state_task = state.clone();
    let host = req.host.clone();
    let method = req.method.clone();
    let path = req.path.clone();
    let route_id = meta.route_id.clone();
    let leftover = head.leftover;
    tokio::spawn(async move {
        let upgraded = match on_upgrade.await {
            Ok(upgraded) => upgraded,
            Err(_) => {
                log_ws_aborted(
                    &state_task,
                    &host,
                    &method,
                    &path,
                    route_id,
                    "cancelled",
                    0,
                    started,
                );
                return;
            }
        };
        let (reason, bytes) = relay(TokioIo::new(upgraded), stream, leftover).await;
        if let Some(reason) = reason {
            log_ws_aborted(
                &state_task,
                &host,
                &method,
                &path,
                route_id,
                reason,
                bytes,
                started,
            );
        }
    });
    Ok(resp)
}

#[cfg(test)]
#[path = "ws_passthrough_tests.rs"]
mod tests;
