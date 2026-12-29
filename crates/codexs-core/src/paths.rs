//! 路径展开：`~` 家目录、`{system_root}` 系统根、`{program_files}` 程序目录、相对路径按配置所在目录解析。

use std::path::{Path, PathBuf};

use crate::error::{CodexsError, Result};

/// 当前用户家目录（Windows 读 `USERPROFILE`，其余读 `HOME`）。
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

/// 展开 `~`、`~/x`、`{system_root}`、`{program_files}` 前缀；其它 `{...}` 占位符原样保留并报错。
pub fn expand(raw: &str) -> Result<PathBuf> {
    let program_files = std::env::var("ProgramFiles").ok();
    expand_with(raw, program_files.as_deref())
}

/// `expand` 的可注入版本：`{program_files}` 取自参数，便于单测不改进程环境。
fn expand_with(raw: &str, program_files: Option<&str>) -> Result<PathBuf> {
    let s = raw.trim();
    if s == "~" || s.starts_with("~/") || s.starts_with("~\\") {
        let home = home_dir().ok_or_else(|| {
            CodexsError::Config("无法确定家目录（USERPROFILE / HOME 均未设置）".into())
        })?;
        let rest = s.trim_start_matches('~').trim_start_matches(['/', '\\']);
        return Ok(if rest.is_empty() {
            home
        } else {
            home.join(rest)
        });
    }
    if let Some(rest) = s.strip_prefix("{system_root}") {
        let root = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("windir"))
            .map_err(|_| {
                CodexsError::Config("无法确定系统根（SystemRoot / windir 均未设置）".into())
            })?;
        let rest = rest.trim_start_matches(['/', '\\']);
        let base = PathBuf::from(root);
        return Ok(if rest.is_empty() {
            base
        } else {
            base.join(rest)
        });
    }
    if let Some(rest) = s.strip_prefix("{program_files}") {
        let root = program_files
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CodexsError::Config("无法确定程序目录（ProgramFiles 环境变量未设置）".into())
            })?;
        let rest = rest.trim_start_matches(['/', '\\']);
        let base = PathBuf::from(root);
        return Ok(if rest.is_empty() {
            base
        } else {
            base.join(rest)
        });
    }
    if let Some(i) = s.find('{') {
        return Err(CodexsError::Config(format!(
            "路径里出现未知占位符（位置 {i}）：{s}"
        )));
    }
    Ok(PathBuf::from(s))
}

/// 相对路径按 `base` 解析；绝对路径原样返回。
pub fn resolve(base: &Path, raw: &Path) -> PathBuf {
    if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        base.join(raw)
    }
}

/// 把 `~`、`{system_root}` 与 `{program_files}` 展开后再按 `base` 解析相对路径。
pub fn resolve_str(base: &Path, raw: &str) -> Result<PathBuf> {
    Ok(resolve(base, &expand(raw)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_program_files_placeholder() {
        let root = "/fake/program-files";
        let expanded = expand_with(
            "{program_files}/WindowsApps/OpenAI.Codex_*__pkg/app/resources/codex.exe",
            Some(root),
        )
        .expect("占位符应能展开");
        assert_eq!(
            expanded,
            PathBuf::from(root).join("WindowsApps/OpenAI.Codex_*__pkg/app/resources/codex.exe")
        );
        assert_eq!(
            expand_with("{program_files}", Some(root)).expect("单独占位符应能展开"),
            PathBuf::from(root)
        );
        assert!(expand_with("{program_files}/x", None).is_err());
        assert!(expand_with("{program_files}/x", Some("  ")).is_err());
        assert!(expand_with("{unknown}/x", Some(root)).is_err());
    }
}
