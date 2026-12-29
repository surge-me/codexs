//! 统一错误类型：每个变体都带出错位置（路径 / 键），不吞原始错误。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

/// 同进程原子写临时文件序号（TASK-203 低-1）：避免并发写共享同一 tmp 路径。
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum CodexsError {
    #[error("I/O 错误 {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("TOML 解析失败 {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("JSON 解析失败 {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("配置错误：{0}")]
    Config(String),
    #[error("未知档位 {0:?}：不在档位目录中")]
    UnknownPlan(String),
    #[error("找不到 gate：{0}")]
    GateNotFound(String),
    #[error("快照结构不符：{0}")]
    SnapshotShape(String),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, CodexsError>;

impl CodexsError {
    /// 读文件并把 I/O 错误包成带路径的变体。
    pub fn read_to_string(path: &std::path::Path) -> Result<String> {
        std::fs::read_to_string(path).map_err(|source| CodexsError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// 原子写文本：先写同目录临时文件再 rename；失败不破坏原文件。
    pub fn write_atomic(path: &std::path::Path, contents: &str) -> Result<()> {
        let dir = path
            .parent()
            .ok_or_else(|| CodexsError::Config(format!("路径没有父目录：{}", path.display())))?;
        std::fs::create_dir_all(dir).map_err(|source| CodexsError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| CodexsError::Config(format!("路径没有文件名：{}", path.display())))?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));
        std::fs::write(&tmp, contents).map_err(|source| CodexsError::Io {
            path: tmp.clone(),
            source,
        })?;
        if let Err(source) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(CodexsError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
        Ok(())
    }
}
