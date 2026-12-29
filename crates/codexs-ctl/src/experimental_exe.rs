//! codex.exe 定位与内嵌模型目录模板提取（`experimental` 的子模块）。

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use codexs_core::config::CodexsConfig;
use serde::Deserialize;
use serde_json::Value;

use super::{ASTRA_SLUG, PERSISTENT_KEY, Res};

const PERSISTENT_BUDGET_KEY: &str = "persistent_turn_budget";
const SCAN_BACK_WINDOW: usize = 20_000;
const JSON_OBJECT_CAP: usize = 6_000_000;

/// 从 codex.exe 提取出的 gpt-6.3-astra 模板。
pub(super) struct Tmpl {
    pub(super) messages: Value,
    pub(super) descriptions: BTreeMap<String, String>,
}
/// codex.exe 内嵌模型目录的最小反序列化结构（其余字段忽略）。
#[derive(Deserialize)]
struct EmbeddedCatalog {
    models: Vec<EmbeddedModel>,
}
#[derive(Deserialize)]
struct EmbeddedModel {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    model_messages: Value,
    #[serde(default)]
    supported_reasoning_levels: Vec<EmbeddedLevel>,
}
#[derive(Deserialize)]
struct EmbeddedLevel {
    #[serde(default)]
    effort: String,
    #[serde(default)]
    description: String,
}

pub(super) fn locate_exe(cfg: &CodexsConfig, bin: Option<&Path>) -> Res<PathBuf> {
    if let Some(bin) = bin.filter(|b| b.is_file()) {
        return Ok(bin.to_path_buf());
    }
    let raw = cfg.client.codex_exe.to_string_lossy();
    if raw.trim().is_empty() {
        return Err("未配置 client.codex_exe（可设 CODEX_BIN）".into());
    }
    let exe_path = codexs_core::paths::expand(&raw).map_err(|e| e.to_string())?;
    if !exe_path.to_string_lossy().contains('*') {
        if exe_path.is_file() {
            return Ok(exe_path);
        }
        return Err(format!("codex.exe 不存在：{}", exe_path.display()));
    }
    resolve_wildcard(&exe_path)
}

/// 通配符段枚举父目录下的匹配目录，取最终文件 mtime 最新者。
fn resolve_wildcard(configured: &Path) -> Res<PathBuf> {
    let p = configured.display().to_string();
    let comps: Vec<Component<'_>> = configured.components().collect();
    let idx = comps
        .iter()
        .position(|c| c.as_os_str().to_string_lossy().contains('*'))
        .ok_or_else(|| format!("client.codex_exe 通配符无法解析：{p}"))?;
    let base: PathBuf = comps[..idx].iter().map(|c| c.as_os_str()).collect();
    let pattern = comps[idx].as_os_str().to_string_lossy().into_owned();
    let rest: PathBuf = comps[idx + 1..].iter().map(|c| c.as_os_str()).collect();
    let base_s = base.display().to_string();
    let entries = std::fs::read_dir(&base).map_err(|e| format!("枚举 {base_s} 失败：{e}"))?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取目录项失败（{base_s}）：{e}"))?;
        let candidate = entry.path().join(&rest);
        if !wildcard_match(&pattern, &entry.file_name().to_string_lossy()) || !candidate.is_file() {
            continue;
        }
        let Ok(mtime) = std::fs::metadata(&candidate).and_then(|m| m.modified()) else {
            continue;
        };
        let newer = best
            .as_ref()
            .is_none_or(|(t, bp)| mtime > *t || (mtime == *t && candidate > *bp));
        if newer {
            best = Some((mtime, candidate));
        }
    }
    best.map(|(_, path)| path)
        .ok_or_else(|| format!("未找到匹配的 codex.exe：{p}（{pattern}）"))
}

/// 单段通配匹配：仅 `*` 有意义，可多次出现。
pub(super) fn wildcard_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let Some(mut rest) = name.strip_prefix(parts[0]) else {
        return false;
    };
    let last = parts[parts.len() - 1];
    for part in &parts[1..parts.len() - 1] {
        let Some(pos) = rest.find(part) else {
            return false;
        };
        rest = &rest[pos + part.len()..];
    }
    rest.ends_with(last)
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    (!needle.is_empty() && hay.len() >= needle.len())
        .then(|| hay.windows(needle.len()).position(|w| w == needle))
        .flatten()
}
fn rfind_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    (!needle.is_empty() && hay.len() >= needle.len())
        .then(|| hay.windows(needle.len()).rposition(|w| w == needle))
        .flatten()
}
/// 找 `"slug"\s*:\s*"gpt-6.3-astra"` 中 `"slug"` 的起始偏移。
fn find_slug(data: &[u8]) -> Option<usize> {
    let (target, key) = (ASTRA_SLUG.as_bytes(), &b"\"slug\""[..]);
    let trim = |end: usize| {
        data[..end]
            .iter()
            .rposition(|c| !c.is_ascii_whitespace())
            .map_or(0, |i| i + 1)
    };
    let mut search = 0usize;
    while let Some(rel) = find_bytes(&data[search..], target) {
        let at = search + rel;
        let quoted = at > 0 && data[at - 1] == b'"' && data.get(at + target.len()) == Some(&b'"');
        if quoted {
            let k = trim(at - 1);
            if k > 0 && data[k - 1] == b':' {
                let m = trim(k - 1);
                if m >= key.len() && &data[m - key.len()..m] == key {
                    return Some(m - key.len());
                }
            }
        }
        search = at + target.len();
    }
    None
}

/// 字符串感知的花括号配对，返回对象结束偏移（不含）；超过上限或未闭合返回 None。
fn object_end(data: &[u8], start: usize, cap: usize) -> Option<usize> {
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    let limit = data.len().min(start.saturating_add(cap));
    for (i, &b) in data[start..limit].iter().enumerate() {
        if in_str {
            match (esc, b) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if b == b'}' && depth == 0 {
            return Some(start + i + 1);
        }
    }
    None
}

pub(super) fn extract_template(exe: &Path) -> Res<Tmpl> {
    let p = exe.display().to_string();
    let data = std::fs::read(exe).map_err(|e| format!("读取 codex.exe 失败（{p}）：{e}"))?;
    let pos = find_slug(&data).ok_or_else(|| format!("{p} 缺 gpt-6.3-astra"))?;
    let low = pos.saturating_sub(SCAN_BACK_WINDOW);
    let models_key = rfind_bytes(&data[low..pos], b"\"models\"")
        .map(|r| low + r)
        .ok_or_else(|| format!("{p} 缺 models"))?;
    let start = rfind_bytes(&data[low..models_key], b"{")
        .map(|r| low + r)
        .ok_or_else(|| format!("{p} 缺起始花括号"))?;
    let end = object_end(&data, start, JSON_OBJECT_CAP)
        .ok_or_else(|| format!("{p} 花括号不配对或超 {JSON_OBJECT_CAP} 字节"))?;
    let catalog: EmbeddedCatalog = serde_json::from_slice(&data[start..end])
        .map_err(|e| format!("{p} 内嵌目录 JSON 解析失败：{e}"))?;
    let astra = catalog
        .models
        .into_iter()
        .find(|m| m.slug == ASTRA_SLUG)
        .ok_or_else(|| format!("{p} 内嵌目录缺少 {ASTRA_SLUG}"))?;
    let messages = astra.model_messages;
    if !messages.is_object() {
        return Err(format!("{p} 的 {ASTRA_SLUG} model_messages 非对象"));
    }
    for key in [PERSISTENT_KEY, PERSISTENT_BUDGET_KEY] {
        if messages.get(key).is_none() {
            return Err(format!("{p} 的 {ASTRA_SLUG} 缺 {key}"));
        }
    }
    let descriptions = astra
        .supported_reasoning_levels
        .into_iter()
        .map(|l| (l.effort, l.description))
        .collect();
    Ok(Tmpl {
        messages,
        descriptions,
    })
}
