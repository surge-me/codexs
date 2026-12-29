//! Skydive 协议纯逻辑层（不依赖 WebRTC/网络）：事件编解码、33 命令校验、
//! 模型提示与回复解析、Guardian 判定。
//!
//! 规格依据：`docs/specs/skydive-protocol.md` 与
//! `docs/specs/skydive-protocol-commands.md`。纯逻辑层之外，本模块还包含原生后端
//! 的 WebRTC 传输（`transport`）、信令（`signaling`）、会话（`session`）与模型
//! 代理循环（`agent`）。
#![allow(dead_code)]

pub mod agent;
pub mod capture;
pub mod commands;
pub mod events;
pub mod executor;
pub mod guardian;
pub mod media;
pub mod model;
pub mod planner;
pub mod prompt;
pub mod session;
pub mod signaling;
pub mod transport;

use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

/// 原生模式信令入口（由 `service_proxy::skydive_proxy` 在 `is_native()` 时调用）。
pub async fn handle_signaling(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    signaling::handle(ctx).await
}

#[cfg(test)]
#[path = "skydive/native_tests.rs"]
mod native_tests;
