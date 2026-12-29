//! 双模式 CLI：`codexs mode show|set`、`codexs profile ensure official`，
//! 以及 profile 感知的 `codex-config` 与 `auth write` 凭据隔离。
//!
//! 口径见 `docs/specs/dual-mode-routing.md` §2.3、§3.1–§3.4：CLI 只做步骤 1–3
//! （hosts 只读校验 → profile 目录/模板 → `mode::set_mode` 持锁备份原子写），
//! 不启停任何进程。所有覆盖写经 [`files::write_with_backup`]。

use std::path::{Component, Path, PathBuf};

use codexs_core::config::CodexsConfig;
use codexs_core::error::CodexsError;
use codexs_core::mode::{self, MODE_REASON_MAX_CHARS, ModeFile, ModeRead};

use crate::files;
use crate::{CodexConfigCmd, CtlError, CtlResult, ModeCmd, ProfileCmd, ProfileName};

/// official profile 的最小 `config.toml` 模板：仅 `model_provider = "openai"`，
/// 不含 `openai_base_url` / `[model_providers.*]`，不引用 Magpie 模型目录。
pub const OFFICIAL_CONFIG_TEMPLATE: &str = "model_provider = \"openai\"\n";

/// `mode set` 未给 `--reason` 时的审计默认值。
pub const DEFAULT_REASON: &str = "user_switch";

/// CLI 切换后打印的重启提示（CLI 不启停任何进程）。
pub const RESTART_HINT: &str = "请退出并重启 Codex（UI 可代做进程重启与清 DNS）";

/// profile 目录解析：local = 展开后的 `client.codex_home`；official = 展开后的 `official_codex_home()`。
pub fn profile_dir(cfg: &CodexsConfig, profile: ProfileName) -> PathBuf {
    let raw = match profile {
        ProfileName::Local => cfg.client.codex_home.clone(),
        ProfileName::Official => cfg.official_codex_home(),
    };
    files::expand_client_path(&raw)
}

/// profile 目录/模板准备结果（供 CLI 输出与测试断言）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEnsure {
    pub profile: ProfileName,
    pub dir: PathBuf,
    pub dir_created: bool,
    pub config_path: PathBuf,
    pub config_created: bool,
}

/// 校验/创建 profile 目录；`official` 另在 `config.toml` 缺失时写入最小模板，已存在不覆盖。
pub fn ensure_profile(cfg: &CodexsConfig, profile: ProfileName) -> CtlResult<ProfileEnsure> {
    let dir = profile_dir(cfg, profile);
    let dir_created = if dir.exists() {
        if !dir.is_dir() {
            return Err(CtlError::failed(format!(
                "profile 路径不是目录：{}",
                dir.display()
            )));
        }
        false
    } else {
        std::fs::create_dir_all(&dir).map_err(|e| CtlError::io(&dir, e))?;
        true
    };
    let config_path = dir.join("config.toml");
    let mut config_created = false;
    if profile == ProfileName::Official {
        if config_path.exists() {
            if !config_path.is_file() {
                return Err(CtlError::failed(format!(
                    "official config.toml 不是文件：{}",
                    config_path.display()
                )));
            }
        } else {
            files::write_with_backup(&config_path, OFFICIAL_CONFIG_TEMPLATE)?;
            config_created = true;
        }
    }
    Ok(ProfileEnsure {
        profile,
        dir,
        dir_created,
        config_path,
        config_created,
    })
}

/// 步骤 1：只读校验 hosts 3 条齐全；缺条目中止并提示 `codexs hosts ensure`（不写 hosts）。
pub fn check_hosts_ready(cfg: &CodexsConfig) -> CtlResult<()> {
    let path = files::expand_client_path(&cfg.client.hosts_file);
    let text = CodexsError::read_to_string(&path)?;
    let missing = files::missing_hosts_entries(&text);
    if missing.is_empty() {
        return Ok(());
    }
    let listed = missing
        .iter()
        .map(|entry| format!("{} {}", entry.ip, entry.host))
        .collect::<Vec<_>>()
        .join("、");
    Err(CtlError::failed(format!(
        "hosts 缺少 {} 条（{}）：{}；请先运行 codexs hosts ensure 补齐",
        missing.len(),
        path.display(),
        listed
    )))
}

/// `mode set` 的结果（marker + profile 准备情况）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeSetOutcome {
    pub file: ModeFile,
    pub profile: ProfileEnsure,
}

/// 按规格 §2.3 步骤 1–3 切换模式：hosts 只读校验 → profile 目录/模板 → 持锁备份原子写 marker。
/// 不启停任何进程；任一步失败非零退出且原模式不变。
pub fn set_mode_from_cli(
    cfg: &CodexsConfig,
    target: ProfileName,
    reason: Option<&str>,
) -> CtlResult<ModeSetOutcome> {
    let reason = reason.unwrap_or(DEFAULT_REASON);
    if reason.chars().count() > MODE_REASON_MAX_CHARS {
        return Err(CtlError::usage(format!(
            "--reason 超过 {MODE_REASON_MAX_CHARS} 字"
        )));
    }
    check_hosts_ready(cfg)?;
    let profile = ensure_profile(cfg, target)?;
    let file = mode::set_mode(&cfg.data.dir, target.as_mode(), "cli", reason)?;
    Ok(ModeSetOutcome { file, profile })
}

/// `mode show` 的状态（缺失 / 有效 / 非法），非法带路径与原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeStatus {
    Missing { path: PathBuf },
    Valid { path: PathBuf, file: ModeFile },
    Invalid { path: PathBuf, reason: String },
}

/// 读取 `<data.dir>/mode.json` 并归类。
pub fn mode_status(data_dir: &Path) -> ModeStatus {
    let path = mode::mode_path(data_dir);
    match mode::read_mode(data_dir) {
        ModeRead::Missing => ModeStatus::Missing { path },
        ModeRead::Valid(file) => ModeStatus::Valid { path, file },
        ModeRead::Invalid { reason } => ModeStatus::Invalid { path, reason },
    }
}

/// 渲染 `mode show` 输出；非法时返回的文本即错误消息（含路径与原因）。
pub fn render_mode_show(status: &ModeStatus) -> String {
    match status {
        ModeStatus::Missing { path } => {
            format!("mode: local（默认）\nmode.json: {}（缺失）", path.display())
        }
        ModeStatus::Valid { path, file } => format!(
            "mode: {}\nepoch: {}\nupdated_at: {}\nupdated_by: {}\nreason: {}\nmode.json: {}",
            file.mode,
            file.epoch,
            file.updated_at,
            file.updated_by,
            file.reason,
            path.display()
        ),
        ModeStatus::Invalid { path, reason } => {
            format!("mode.json 非法（{}）：{reason}", path.display())
        }
    }
}

/// `codexs mode show|set`。
pub fn cmd_mode(cfg: &CodexsConfig, cmd: ModeCmd) -> CtlResult<u8> {
    match cmd {
        ModeCmd::Show => {
            let status = mode_status(&cfg.data.dir);
            if matches!(status, ModeStatus::Invalid { .. }) {
                return Err(CtlError::failed(render_mode_show(&status)));
            }
            println!("{}", render_mode_show(&status));
            Ok(0)
        }
        ModeCmd::Set {
            mode: target,
            reason,
        } => {
            let outcome = set_mode_from_cli(cfg, target, reason.as_deref())?;
            println!(
                "已切换到 {} 模式（epoch {}，updated_by cli，reason {:?}）",
                outcome.file.mode, outcome.file.epoch, outcome.file.reason
            );
            println!("mode.json: {}", mode::mode_path(&cfg.data.dir).display());
            println!("profile: {}", outcome.profile.dir.display());
            println!("{RESTART_HINT}");
            Ok(0)
        }
    }
}

/// `codexs profile ensure official`（幂等；local 不新建）。
pub fn cmd_profile(cfg: &CodexsConfig, cmd: ProfileCmd) -> CtlResult<u8> {
    match cmd {
        ProfileCmd::Ensure { profile } => {
            if profile != ProfileName::Official {
                return Err(CtlError::usage(
                    "profile ensure 仅支持 official（local 即现有 codex_home，不新建）",
                ));
            }
            let result = ensure_profile(cfg, profile)?;
            if result.dir_created {
                println!("已创建 official profile 目录：{}", result.dir.display());
            } else {
                println!("official profile 目录已存在：{}", result.dir.display());
            }
            if result.config_created {
                println!(
                    "已写入最小 config.toml 模板：{}",
                    result.config_path.display()
                );
            } else {
                println!(
                    "config.toml 已存在，保留不覆盖：{}",
                    result.config_path.display()
                );
            }
            Ok(0)
        }
    }
}

/// 凭据隔离（§3.4）：目标目录等于/位于 official profile 之下 → 拒绝（不写文件）。
pub fn reject_official_auth_target(cfg: &CodexsConfig, target_home: &Path) -> CtlResult<()> {
    let official = profile_dir(cfg, ProfileName::Official);
    let target = files::expand_client_path(target_home);
    if path_is_same_or_under(&target, &official) {
        return Err(CtlError::failed(format!(
            "拒绝写入 auth.json：目标目录 {} 位于 official profile（{}）之下；\
             official/auth.json 只能由 Codex 登录写入，codexs auth write 仅允许 local profile",
            target.display(),
            official.display()
        )));
    }
    Ok(())
}

fn path_is_same_or_under(child: &Path, base: &Path) -> bool {
    let child_abs = absolutize_lexical(child);
    let base_abs = absolutize_lexical(base);
    if path_prefix_match(&child_abs, &base_abs) {
        return true;
    }
    match (std::fs::canonicalize(child), std::fs::canonicalize(base)) {
        (Ok(child_canon), Ok(base_canon)) => path_prefix_match(&child_canon, &base_canon),
        _ => false,
    }
}

fn absolutize_lexical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn path_prefix_match(child: &Path, base: &Path) -> bool {
    let child = child.to_string_lossy().replace('\\', "/");
    let base = base.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let (child, base) = (child.to_lowercase(), base.to_lowercase());
    let base = base.trim_end_matches('/');
    let child = child.trim_end_matches('/');
    if base.is_empty() {
        return false;
    }
    child == base
        || (child.len() > base.len()
            && child.starts_with(base)
            && child.as_bytes().get(base.len()) == Some(&b'/'))
}

/// official profile 敏感键的段级清单（点分段后按 `-` 归一为 `_` 整段精确匹配）。
const SENSITIVE_KEY_SEGMENTS: &[&str] = &[
    "auth",
    "auth_mode",
    "auth_json",
    "tokens",
    "credential",
    "credentials",
    "bearer",
    "apikey",
    "experimental_bearer_token",
    "x_openai_actor_authorization",
];

/// official profile 禁止通过 `codex-config` 读写的敏感键（auth / tokens / OPENAI_API_KEY 等相关）。
///
/// 按点分段整段判定（`-` 归一为 `_`、忽略大小写）：`auth`、`tokens`、`token`、`api_key`、
/// `openai_api_key`、`secret`、`password`、`credential`、`bearer`、`client_secret`、
/// `refresh_token`、`access_token`、`id_token`、`code_verifier` 等段命中即拒；
/// 段内含敏感词但非凭据键的（`requires_openai_auth`、`model_auto_compact_token_limit`）放行。
pub fn is_sensitive_official_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if lower.contains("auth.json") {
        return true;
    }
    lower.split('.').any(|raw| {
        let seg = raw.trim();
        if seg.is_empty() {
            return false;
        }
        let seg_norm = seg.replace('-', "_");
        SENSITIVE_KEY_SEGMENTS.contains(&seg_norm.as_str())
            || codexs_core::redact::is_sensitive_field(&seg_norm)
            || codexs_core::redact::is_sensitive_header(seg)
    })
}

fn guard_official_key(profile: ProfileName, key: &str) -> CtlResult<()> {
    if profile == ProfileName::Official && is_sensitive_official_key(key) {
        return Err(CtlError::failed(format!(
            "拒绝在 official profile 上操作敏感键 {key:?}（auth / tokens / OPENAI_API_KEY 相关键禁止通过 \
             codex-config 读写；auth.json 永不通过该通道写）"
        )));
    }
    Ok(())
}

fn codex_config_path(cfg: &CodexsConfig, profile: ProfileName) -> PathBuf {
    profile_dir(cfg, profile).join("config.toml")
}

/// `codexs codex-config get|set|unset`（profile 感知；official 拒绝敏感键）。
pub fn cmd_codex_config(cfg: &CodexsConfig, cmd: CodexConfigCmd) -> CtlResult<u8> {
    let profile_label = |profile: ProfileName| {
        if profile == ProfileName::Official {
            "（profile official）"
        } else {
            ""
        }
    };
    match cmd {
        CodexConfigCmd::Get { key, profile } => {
            let segs = files::key_segments(&key).map_err(CtlError::usage)?;
            guard_official_key(profile, &key)?;
            let path = codex_config_path(cfg, profile);
            let text = CodexsError::read_to_string(&path)?;
            let doc = files::parse_toml_document(&text)
                .map_err(|e| CtlError::failed(format!("{}：{e}", path.display())))?;
            let rendered = files::get_toml_path(doc.as_table(), &segs).ok_or_else(|| {
                CtlError::failed(format!("键不存在：{key}（{}）", path.display()))
            })?;
            println!("{rendered}");
            Ok(0)
        }
        CodexConfigCmd::Set {
            key,
            value,
            profile,
        } => {
            let segs = files::key_segments(&key).map_err(CtlError::usage)?;
            guard_official_key(profile, &key)?;
            let path = codex_config_path(cfg, profile);
            if value.contains('\n') || value.contains('\r') {
                return Err(CtlError::usage("TOML_VALUE 不能包含换行"));
            }
            let parsed = files::parse_toml_value(&value).map_err(CtlError::usage)?;
            let rendered = parsed.to_string();
            // official 缺失 config.toml 时先写最小模板（`model_provider = "openai"`）再设键。
            if profile == ProfileName::Official && !path.is_file() {
                ensure_profile(cfg, ProfileName::Official)?;
            }
            let text = if path.is_file() {
                CodexsError::read_to_string(&path)?
            } else {
                String::new()
            };
            let mut doc = files::parse_toml_document(&text)
                .map_err(|e| CtlError::failed(format!("{}：{e}", path.display())))?;
            files::set_toml_path(doc.as_table_mut(), &segs, parsed).map_err(CtlError::failed)?;
            let out = doc.to_string();
            let backup = files::write_with_backup(&path, &out)?;
            println!("已设置 {key} = {rendered}{}", profile_label(profile));
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
        CodexConfigCmd::Unset { key, profile } => {
            let segs = files::key_segments(&key).map_err(CtlError::usage)?;
            guard_official_key(profile, &key)?;
            let path = codex_config_path(cfg, profile);
            let text = CodexsError::read_to_string(&path)?;
            let mut doc = files::parse_toml_document(&text)
                .map_err(|e| CtlError::failed(format!("{}：{e}", path.display())))?;
            if !files::remove_toml_path(doc.as_table_mut(), &segs) {
                return Err(CtlError::failed(format!(
                    "键不存在：{key}（{}）",
                    path.display()
                )));
            }
            let out = doc.to_string();
            let backup = files::write_with_backup(&path, &out)?;
            println!("已删除 {key}{}", profile_label(profile));
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
    }
}
