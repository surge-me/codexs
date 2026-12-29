//! codexs-core：Codexs 的配置、领域模型与共享契约。
//!
//! 设计约束（见 `docs/architecture/contracts.md`）：
//! - 一切机器相关路径、账户值、档位限额都来自 `config/` 与 `data/`，本 crate 不写死任何具体值；
//! - 解析失败一律带路径与原始错误返回，不用默认值掩盖；
//! - 写入文件走「临时文件 + 替换」的原子写，调用方负责备份。

pub mod account;
pub mod backup;
pub mod certs;
pub mod config;
pub mod enhance;
mod enhance_lock;
pub mod error;
pub mod jwt;
pub mod mode;
pub mod official_routes;
pub mod paths;
pub mod plan;
pub mod redact;
pub mod routes;
pub mod skydive_config;
pub mod skydive_provider;
pub mod statsig;
pub mod upstream_config;
pub mod user_settings;

pub use error::{CodexsError, Result};

/// 版本号。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod certs_tests;
#[cfg(test)]
mod enhance_continuity_tests;
#[cfg(test)]
mod enhance_extra_tests;
#[cfg(test)]
mod enhance_tests;
