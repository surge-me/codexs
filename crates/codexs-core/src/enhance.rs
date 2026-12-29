//! 增强设置（个性化增强 / 压缩续接）：把设置页「个性化」文档翻译成风格指令，写入 `codex_home/AGENTS.md` 的 Codexs 托管块。
//! 口径见 `docs/specs/enhanced-settings.md`：只做纯计算与本地文件读写（不发网络请求）；写前先备份再原子写，无变化不写不备份；
//! 标记异常报错且不改文件；符号链接跟随真实目标写入、不替换链接；测试一律用临时目录，不触碰真实 `~/.codex`。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::backup;
use crate::config::CodexsConfig;
use crate::enhance_lock::acquire_sync_lock;
use crate::error::CodexsError;

/// 个性化托管块开始标记。
pub const BLOCK_BEGIN: &str = "<!-- codexs:enhance:personalization:begin -->";
/// 个性化托管块结束标记。
pub const BLOCK_END: &str = "<!-- codexs:enhance:personalization:end -->";
/// 压缩续接托管块开始标记。
pub const CONTINUITY_BLOCK_BEGIN: &str = "<!-- codexs:enhance:continuity:begin -->";
/// 压缩续接托管块结束标记。
pub const CONTINUITY_BLOCK_END: &str = "<!-- codexs:enhance:continuity:end -->";
/// 增强设置状态文件名（位于 `data.dir` 下）。
pub const ENHANCE_STATE_FILE: &str = "enhance_state.json";

/// 设置页个性化文档文件名（位于 `data.dir` 下）。
const PERSONALIZATION_FILE: &str = "fake_personalization.json";

const TITLE: &str = "## 个性化增强（Codexs）";
const INTRO: &str = "以下内容来自用户在本机的个性化设置，请在回答中尽量遵循：";

/// 基础风格和语气：`(key, 中文名, 性格描述)`（取自 `config/responses/personality_types.json`）。
const PERSONALITY_TYPES: [(&str, &str, &str); 4] = [
    ("cynic", "愤世嫉俗", "带一点冷幽默和怀疑精神的犀利口吻。"),
    ("robot", "机器人", "简洁直接、不带情绪的机械式回答。"),
    ("listener", "倾听者", "耐心体贴，先理解你的处境再给出回应。"),
    (
        "nerd",
        "书呆子",
        "乐于深入细节，喜欢补充知识背景和原理解释。",
    ),
];

/// 4 项个性化程度：`(key, 中文名, 更少描述, 更多描述)`（取自 `config/responses/personality_trait_types.json`）。
const PERSONALITY_TRAITS: [(&str, &str, &str, &str); 4] = [
    (
        "warm",
        "温暖",
        "语气更克制，少一些情感表达。",
        "语气更友善、更体贴。",
    ),
    (
        "enthusiastic",
        "热情",
        "语气更平静、少一些热情。",
        "语气更有活力、更积极。",
    ),
    (
        "emoji",
        "表情符号",
        "尽量少用或不用表情符号。",
        "更频繁地使用表情符号。",
    ),
    (
        "scannable",
        "条理清晰",
        "以连贯段落为主，减少列表和标题。",
        "多用列表、小标题和要点，方便快速扫读。",
    ),
];

/// `settings["response_presentation"]`（对象 `.mode` 或字符串）优先，其次 `doc["responsePresentation"]` 字符串，缺省 `"rich"`。
pub fn response_presentation_mode(
    doc: &Map<String, Value>,
    settings: &Map<String, Value>,
) -> String {
    if let Some(value) = settings.get("response_presentation") {
        let mode = match value {
            Value::Object(map) => map.get("mode").and_then(Value::as_str),
            Value::String(text) => Some(text.as_str()),
            _ => None,
        };
        if let Some(mode) = mode.filter(|mode| !mode.is_empty()) {
            return mode.to_string();
        }
    }
    if let Some(mode) = doc
        .get("responsePresentation")
        .and_then(Value::as_str)
        .filter(|mode| !mode.is_empty())
    {
        return mode.to_string();
    }
    "rich".to_string()
}

/// 用户自定义文本里若出现两对托管块标记原串，替换为方括号形式，避免破坏块边界。
fn escape_markers(text: &str) -> String {
    text.replace(BLOCK_BEGIN, "[codexs:enhance:personalization:begin]")
        .replace(BLOCK_END, "[codexs:enhance:personalization:end]")
        .replace(CONTINUITY_BLOCK_BEGIN, "[codexs:enhance:continuity:begin]")
        .replace(CONTINUITY_BLOCK_END, "[codexs:enhance:continuity:end]")
}

fn custom_text(doc: &Map<String, Value>, key: &str) -> Option<String> {
    let text = doc.get(key)?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(escape_markers(text))
}

/// 把个性化文档翻译成指令正文；`enabled == false` 或全部为默认值时返回 `None`。
///
/// 固定顺序：标题 + 说明行 + `- ` 列表：① 风格与语气；② 温暖/热情/表情符号/条理清晰（更少/更多）；
/// ③ 可视化回答（仅 `standard`）；④ 称呼/用户背景/其它需要知道的/自定义指令（trim 后非空才写）。
pub fn render_personalization_instruction(
    doc: &Map<String, Value>,
    response_mode: Option<&str>,
) -> Option<String> {
    if matches!(doc.get("enabled"), Some(Value::Bool(false))) {
        return None;
    }
    let mut lines: Vec<String> = Vec::new();

    if let Some(selection) = doc
        .get("personality_type_selection")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty() && *key != "default")
    {
        let line = match PERSONALITY_TYPES
            .iter()
            .find(|(key, _, _)| *key == selection)
        {
            Some((_, label, description)) => format!("风格与语气：{label}——{description}"),
            // 未知取值同样转义标记，避免写坏托管块边界后自锁。
            None => format!("风格与语气：{}", escape_markers(selection)),
        };
        lines.push(line);
    }

    if let Some(traits) = doc.get("personality_traits").and_then(Value::as_object) {
        for (key, label, less, more) in PERSONALITY_TRAITS {
            let Some(level) = traits.get(key).and_then(Value::as_str) else {
                continue;
            };
            let (level_label, description) = match level {
                "less" => ("更少", less),
                "more" => ("更多", more),
                _ => continue,
            };
            lines.push(format!("{label}：{level_label}——{description}"));
        }
    }

    if response_mode == Some("standard") {
        lines
            .push("可视化回答：标准——回答以纯文本为主，不使用富媒体或交互式可视化内容".to_string());
    }

    if let Some(name) = custom_text(doc, "name_user_message") {
        lines.push(format!("称呼：用户希望被称为「{name}」"));
    }
    if let Some(role) = custom_text(doc, "role_user_message") {
        lines.push(format!("用户背景：{role}"));
    }
    if let Some(other) = custom_text(doc, "other_user_message") {
        lines.push(format!("其它需要知道的：{other}"));
    }
    if let Some(custom) = custom_text(doc, "traits_model_message") {
        lines.push(format!("自定义指令：{custom}"));
    }

    if lines.is_empty() {
        return None;
    }
    let mut out = String::new();
    out.push_str(TITLE);
    out.push('\n');
    out.push_str(INTRO);
    for line in lines {
        out.push_str("\n- ");
        out.push_str(&line);
    }
    Some(out)
}

/// 压缩续接指令正文（静态文案）：要求压缩摘要写「接续状态」，压缩后从它继续。
pub fn render_continuity_instruction() -> String {
    [
        "## 上下文压缩续接（Codexs）",
        "以下规则用于上下文压缩前后接续，请在生成压缩摘要与压缩后继续工作时遵循：",
        "- 生成上下文压缩摘要时，必须写一节「## 接续状态」：说明最后一条助手消息正在做什么、当前回合执行到哪一步、压缩后下一个具体动作；不要写「取决于用户」这类空话。",
        "- 压缩后直接从「接续状态」继续未完成的动作：不要重新回应已经回复过的旧消息，不要重做摘要里已完成的事项，开头先说明「接着做什么」。",
    ]
    .join("\n")
}

fn build_block_with(begin: &str, end: &str, body: &str, eol: &str) -> String {
    let normalized = body.replace("\r\n", "\n").replace('\n', eol);
    format!("{begin}{eol}{normalized}{eol}{end}")
}

/// 个性化托管块文本：`BLOCK_BEGIN + eol + body（\n 换成 eol）+ eol + BLOCK_END`。
pub fn build_block(body: &str, eol: &str) -> String {
    build_block_with(BLOCK_BEGIN, BLOCK_END, body, eol)
}

fn eol_for(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn marker_error(begin: &str, end: &str, begin_count: usize, end_count: usize) -> String {
    format!(
        "AGENTS.md 中 Codexs 托管块标记异常：begin 出现 {begin_count} 次、end 出现 {end_count} 次（应各为 0 次，或各 1 次且 begin 在 end 之前），未修改文件（标记：{begin} / {end}）"
    )
}

/// 纯函数：在原文上应用或移除由 `begin` / `end` 标记的一对托管块。
///
/// - `eol`：原文含 `\r\n` 则 `\r\n`，否则 `\n`；
/// - 标记出现次数必须为 0，或 begin=1、end=1 且 begin<end，否则 `Err` 且不改内容；
/// - `Some(body)`：已有块原样替换 begin..end 区间；无块时空原文写 `block+eol`，非空原文写
///   `原文 + eol + eol + block + eol`（固定两个换行分隔）；
/// - `None`：无块原样返回；有块删 begin..end，并去掉 begin 前的一对 `eol`（若以 `eol+eol` 结尾）；
///   end 后紧跟的一个 `eol` 若后面没有其它内容则一并去掉（append→remove 精确还原原文），
///   若后面还有用户追加的内容则保留一个分隔 `eol`，避免前后两段粘连。
pub fn apply_block(
    original: &str,
    begin: &str,
    end: &str,
    block_body: Option<&str>,
) -> Result<String, String> {
    let eol = eol_for(original);
    let begin_count = original.matches(begin).count();
    let end_count = original.matches(end).count();
    let range = match (begin_count, end_count) {
        (0, 0) => None,
        (1, 1) => {
            let begin_pos = original.find(begin).unwrap_or(0);
            let end_pos = original.find(end).unwrap_or(0);
            if begin_pos >= end_pos {
                return Err(marker_error(begin, end, begin_count, end_count));
            }
            Some((begin_pos, end_pos + end.len()))
        }
        _ => return Err(marker_error(begin, end, begin_count, end_count)),
    };
    match (block_body, range) {
        (Some(body), Some((begin_pos, end_pos))) => {
            let block = build_block_with(begin, end, body, eol);
            let mut out = String::with_capacity(original.len() + block.len());
            out.push_str(&original[..begin_pos]);
            out.push_str(&block);
            out.push_str(&original[end_pos..]);
            Ok(out)
        }
        (Some(body), None) => {
            let block = build_block_with(begin, end, body, eol);
            if original.is_empty() {
                Ok(format!("{block}{eol}"))
            } else {
                Ok(format!("{original}{eol}{eol}{block}{eol}"))
            }
        }
        (None, Some((begin_pos, end_pos))) => {
            let before = &original[..begin_pos];
            let after = &original[end_pos..];
            let mut out = String::with_capacity(original.len());
            let double_eol = format!("{eol}{eol}");
            match before.strip_suffix(double_eol.as_str()) {
                Some(stripped) => out.push_str(stripped),
                None => out.push_str(before),
            }
            match after.strip_prefix(eol) {
                // 块尾换行后没有其它内容：连这个分隔换行一起去掉，append→remove 精确还原。
                Some("") => {}
                // 用户已在块后追加了内容：保留一个分隔换行，避免前后两段粘连。
                Some(rest) => {
                    if !out.is_empty() {
                        out.push_str(eol);
                    }
                    out.push_str(rest);
                }
                None => out.push_str(after),
            }
            Ok(out)
        }
        (None, None) => Ok(original.to_string()),
    }
}

/// 个性化托管块：`apply_block` 的固定标记封装。
pub fn apply_managed_block(original: &str, block_body: Option<&str>) -> Result<String, String> {
    apply_block(original, BLOCK_BEGIN, BLOCK_END, block_body)
}

/// 压缩续接托管块：`apply_block` 的固定标记封装。
pub fn apply_continuity_block(original: &str, block_body: Option<&str>) -> Result<String, String> {
    apply_block(
        original,
        CONTINUITY_BLOCK_BEGIN,
        CONTINUITY_BLOCK_END,
        block_body,
    )
}

/// `data/enhance_state.json` 结构；缺失字段按默认值处理。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EnhanceState {
    #[serde(default)]
    pub personalization_enabled: Option<bool>,
    #[serde(default)]
    pub continuity_enabled: Option<bool>,
}

/// 读状态文件：缺失 → 默认；读取/解析失败 → `Err`。
pub fn load_state(path: &Path) -> Result<EnhanceState, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(EnhanceState::default());
        }
        Err(error) => return Err(format!("读取 {} 失败：{error}", path.display())),
    };
    serde_json::from_str(&text).map_err(|error| format!("解析 {} 失败：{error}", path.display()))
}

fn save_state(path: &Path, state: &EnhanceState) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("序列化 {} 失败：{error}", path.display()))?;
    text.push('\n');
    CodexsError::write_atomic(path, &text)
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))
}

/// 状态文件路径：`cfg.data.dir/enhance_state.json`。
pub fn state_path(cfg: &CodexsConfig) -> PathBuf {
    cfg.data.dir.join(ENHANCE_STATE_FILE)
}

/// 托管块目标路径：`cfg.client.codex_home/AGENTS.md`。
pub fn agents_md_path(cfg: &CodexsConfig) -> PathBuf {
    cfg.client.codex_home.join("AGENTS.md")
}

/// 解析实际写入目标：存在则 `canonicalize`（跟随符号链接，写到真实文件，不替换链接本身）；
/// 不存在则原路径；悬空链接报错。
pub fn resolve_write_target(path: &Path) -> Result<PathBuf, String> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => std::fs::canonicalize(path).map_err(|error| {
            format!(
                "解析目标 {} 失败（悬空符号链接？）：{error}",
                path.display()
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(error) => Err(format!("检查目标 {} 失败：{error}", path.display())),
    }
}

fn load_optional_object(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("读取 {} 失败：{error}", path.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{} 顶层不是 JSON 对象", path.display())),
    }
}

/// 一次同步的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// 实际写入目标（已解析符号链接）。
    pub target: PathBuf,
    /// 内容是否有变化（无变化不写不备份）。
    pub changed: bool,
    /// 写入前的备份路径（新建或未变化为 `None`）。
    pub backup: Option<PathBuf>,
    /// 个性化增强是否启用（状态文件缺失按启用处理）。
    pub enabled: bool,
    /// 本次是否写入了个性化托管块（关闭或无个性化设置时为 `false`，即移除块）。
    pub block_applied: bool,
    /// 本次是否写入了压缩续接托管块（关闭为 `false`，即移除块）。
    pub continuity_applied: bool,
}

fn read_existing_target(cfg: &CodexsConfig) -> Result<(PathBuf, String), String> {
    let target = resolve_write_target(&agents_md_path(cfg))?;
    let existing = match std::fs::read_to_string(&target) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("读取 {} 失败：{error}", target.display())),
    };
    Ok((target, existing))
}

fn write_if_changed(
    target: &Path,
    existing: &str,
    updated: &str,
) -> Result<(bool, Option<PathBuf>), String> {
    if updated == existing {
        return Ok((false, None));
    }
    let backup = backup::backup_file(target)
        .map_err(|error| format!("备份 {} 失败，未写入：{error}", target.display()))?;
    CodexsError::write_atomic(target, updated)
        .map_err(|error| format!("写入 {} 失败：{error}", target.display()))?;
    Ok((true, backup))
}

fn personalization_body(cfg: &CodexsConfig, enabled: bool) -> Result<Option<String>, String> {
    let doc = load_optional_object(&cfg.data.dir.join(PERSONALIZATION_FILE))?;
    let settings = load_optional_object(&cfg.data.user_settings)?;
    let mode = response_presentation_mode(&doc, &settings);
    let rendered = render_personalization_instruction(&doc, Some(mode.as_str()));
    Ok(if enabled { rendered } else { None })
}

fn extract_block_body(content: &str, begin: &str, end: &str) -> Option<String> {
    let begin_pos = content.find(begin)? + begin.len();
    let end_pos = content.find(end)?;
    if begin_pos > end_pos {
        return None;
    }
    let eol = eol_for(content);
    let inner = content[begin_pos..end_pos]
        .strip_prefix(eol)?
        .strip_suffix(eol)?;
    Some(inner.replace(eol, "\n"))
}

/// 合法托管块之后是否还有用户追加内容（去掉块尾紧跟的一个 eol 后仍非空；无合法块或标记畸形按 false）。
fn trailing_user_content(existing: &str) -> bool {
    let pairs = [
        (BLOCK_BEGIN, BLOCK_END),
        (CONTINUITY_BLOCK_BEGIN, CONTINUITY_BLOCK_END),
    ];
    pairs
        .into_iter()
        .filter(|(begin, end)| has_block(existing, begin, end))
        .filter_map(|(_, end)| existing.find(end).map(|pos| pos + end.len()))
        .max()
        .is_some_and(|pos| {
            let after = &existing[pos..];
            match after.strip_prefix(eol_for(existing)) {
                Some(rest) => !rest.is_empty(),
                None => !after.is_empty(),
            }
        })
}

/// 把个性化设置同步到 `codex_home/AGENTS.md` 的个性化托管块（不碰压缩续接块）；持跨进程同步锁串行，返回前释放。
pub fn sync_personalization(cfg: &CodexsConfig) -> Result<SyncReport, String> {
    let _lock = acquire_sync_lock(cfg)?;
    sync_personalization_locked(cfg)
}

fn sync_personalization_locked(cfg: &CodexsConfig) -> Result<SyncReport, String> {
    let state = load_state(&state_path(cfg))?;
    let enabled = state.personalization_enabled.unwrap_or(true);
    let body = personalization_body(cfg, enabled)?;
    let block_applied = body.is_some();
    let (target, existing) = read_existing_target(cfg)?;
    let continuity_body = (!trailing_user_content(&existing)
        && has_block(&existing, CONTINUITY_BLOCK_BEGIN, CONTINUITY_BLOCK_END))
    .then(|| extract_block_body(&existing, CONTINUITY_BLOCK_BEGIN, CONTINUITY_BLOCK_END))
    .flatten();
    let updated = match continuity_body {
        Some(continuity_body) => {
            let without_continuity = apply_continuity_block(&existing, None)?;
            let base = apply_managed_block(&without_continuity, None)?;
            let with_personalization = apply_managed_block(&base, body.as_deref())?;
            apply_continuity_block(&with_personalization, Some(&continuity_body))?
        }
        None => apply_managed_block(&existing, body.as_deref())?,
    };
    let (changed, backup) = write_if_changed(&target, &existing, &updated)?;
    Ok(SyncReport {
        target,
        changed,
        backup,
        enabled,
        block_applied,
        continuity_applied: false,
    })
}

/// 一次同步个性化与压缩续接两个托管块：只取一次锁、只读一次文件、只写一次、只备份一次。
pub fn sync_all(cfg: &CodexsConfig) -> Result<SyncReport, String> {
    let _lock = acquire_sync_lock(cfg)?;
    sync_all_locked(cfg)
}

fn sync_all_locked(cfg: &CodexsConfig) -> Result<SyncReport, String> {
    let state = load_state(&state_path(cfg))?;
    let enabled = state.personalization_enabled.unwrap_or(true);
    let continuity_enabled = state.continuity_enabled.unwrap_or(true);
    let body = personalization_body(cfg, enabled)?;
    let block_applied = body.is_some();
    let continuity_body = continuity_enabled.then(render_continuity_instruction);
    let continuity_applied = continuity_body.is_some();
    let (target, existing) = read_existing_target(cfg)?;
    let updated = if trailing_user_content(&existing) {
        // 块后有用户内容：原位替换/追加/移除，不搬动块位置。
        let s = apply_managed_block(&existing, body.as_deref())?;
        apply_continuity_block(&s, continuity_body.as_deref())?
    } else {
        let base = apply_managed_block(&apply_continuity_block(&existing, None)?, None)?;
        let with_personalization = apply_managed_block(&base, body.as_deref())?;
        apply_continuity_block(&with_personalization, continuity_body.as_deref())?
    };
    let (changed, backup) = write_if_changed(&target, &existing, &updated)?;
    Ok(SyncReport {
        target,
        changed,
        backup,
        enabled,
        block_applied,
        continuity_applied,
    })
}

fn load_state_for_update(path: &Path) -> Result<(EnhanceState, Option<String>, bool), String> {
    match load_state(path) {
        Ok(state) => Ok((state, None, false)),
        Err(error) => {
            let backup = backup::backup_file(path)
                .map_err(|e| format!("{} 损坏（{error}），备份失败：{e}", path.display()))?;
            let notice = match &backup {
                Some(bak) => format!(
                    "{} 损坏，已备份到 {} 并从默认状态开始（{error}）",
                    path.display(),
                    bak.display()
                ),
                None => format!("{} 损坏，按默认状态开始（{error}）", path.display()),
            };
            Ok((EnhanceState::default(), Some(notice), backup.is_some()))
        }
    }
}

fn persist_state(path: &Path, state: &EnhanceState, already_backed_up: bool) -> Result<(), String> {
    if !already_backed_up {
        backup::backup_file(path)
            .map_err(|e| format!("备份 {} 失败，未写入：{e}", path.display()))?;
    }
    save_state(path, state)
}

/// 设置个性化增强开关：写 `data/enhance_state.json`（写前备份）后立即同步个性化块。
///
/// 状态文件损坏时先备份为 `<file>.bak-<stamp>` 并从默认状态开始，返回提示语（`notice`）。
/// 全程持有跨进程同步锁（与 [`sync_personalization`] 同一把）。注意先写状态文件再同步：
/// 同步失败时状态已落盘且返回 `Err`（调用方按失败处理，状态与错误在 `status()` 可见）。
pub fn set_personalization_enabled(
    cfg: &CodexsConfig,
    enabled: bool,
) -> Result<(SyncReport, Option<String>), String> {
    let _lock = acquire_sync_lock(cfg)?;
    let path = state_path(cfg);
    let (mut state, notice, already_backed_up) = load_state_for_update(&path)?;
    state.personalization_enabled = Some(enabled);
    persist_state(&path, &state, already_backed_up)?;
    let report = sync_personalization_locked(cfg)?;
    Ok((report, notice))
}

/// 设置压缩续接开关：写状态（损坏先备份并返回提示语）后，锁内同步两个托管块。
///
/// 先写状态再同步：同步失败时状态已落盘并返回 `Err`（同 [`set_personalization_enabled`]）。
pub fn set_continuity_enabled(
    cfg: &CodexsConfig,
    enabled: bool,
) -> Result<(SyncReport, Option<String>), String> {
    let _lock = acquire_sync_lock(cfg)?;
    let path = state_path(cfg);
    let (mut state, notice, already_backed_up) = load_state_for_update(&path)?;
    state.continuity_enabled = Some(enabled);
    persist_state(&path, &state, already_backed_up)?;
    let report = sync_all_locked(cfg)?;
    Ok((report, notice))
}

/// 个性化增强状态快照（`status()` 不返回 `Err`，问题放在字段里）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnhanceStatus {
    pub enabled: bool,
    pub state_error: Option<String>,
    pub doc_error: Option<String>,
    pub instruction: Option<String>,
    pub target_path: PathBuf,
    pub resolved_path: PathBuf,
    pub block_present: bool,
    pub in_sync: bool,
    pub error: Option<String>,
}

/// 文件是否含 1 对顺序正确的 `begin` / `end` 标记。
pub fn has_block(content: &str, begin: &str, end: &str) -> bool {
    if content.matches(begin).count() != 1 || content.matches(end).count() != 1 {
        return false;
    }
    match (content.find(begin), content.find(end)) {
        (Some(begin_pos), Some(end_pos)) => begin_pos < end_pos,
        _ => false,
    }
}

/// 计算当前状态：开关、状态文件/文档错误、将注入的正文、目标路径、块是否存在、是否已同步。
pub fn status(cfg: &CodexsConfig) -> EnhanceStatus {
    let target_path = agents_md_path(cfg);
    let (enabled, state_error) = match load_state(&state_path(cfg)) {
        Ok(state) => (state.personalization_enabled.unwrap_or(true), None),
        Err(error) => (true, Some(error)),
    };

    let doc_result = load_optional_object(&cfg.data.dir.join(PERSONALIZATION_FILE));
    let settings_result = load_optional_object(&cfg.data.user_settings);
    let doc_error = match (&doc_result, &settings_result) {
        (Err(error), _) => Some(error.clone()),
        (_, Err(error)) => Some(error.clone()),
        _ => None,
    };
    let instruction = match (&doc_result, &settings_result) {
        (Ok(doc), Ok(settings)) if enabled => {
            let mode = response_presentation_mode(doc, settings);
            render_personalization_instruction(doc, Some(mode.as_str()))
        }
        _ => None,
    };

    let (resolved_path, mut error) = match resolve_write_target(&target_path) {
        Ok(path) => (path, None),
        Err(err) => (target_path.clone(), Some(err)),
    };
    let existing = match std::fs::read_to_string(&resolved_path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(err) => {
            error.get_or_insert_with(|| format!("读取 {} 失败：{err}", resolved_path.display()));
            None
        }
    };
    let (block_present, in_sync) = match existing {
        Some(content) => {
            let block_present = has_block(&content, BLOCK_BEGIN, BLOCK_END);
            let in_sync = if error.is_none() && state_error.is_none() && doc_error.is_none() {
                match apply_managed_block(&content, instruction.as_deref()) {
                    Ok(expected) => expected == content,
                    Err(err) => {
                        error = Some(err);
                        false
                    }
                }
            } else {
                false
            };
            (block_present, in_sync)
        }
        None => (false, false),
    };

    EnhanceStatus {
        enabled,
        state_error,
        doc_error,
        instruction,
        target_path,
        resolved_path,
        block_present,
        in_sync,
        error,
    }
}

/// 压缩续接状态快照（不返回 `Err`，问题放在字段里）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuityStatus {
    pub enabled: bool,
    pub block_present: bool,
    pub in_sync: bool,
    pub state_error: Option<String>,
    pub error: Option<String>,
}

/// 计算压缩续接状态：开关、状态文件错误、续接块是否存在、是否已同步（只算续接块）。
pub fn continuity_status(cfg: &CodexsConfig) -> ContinuityStatus {
    let target_path = agents_md_path(cfg);
    let (enabled, state_error) = match load_state(&state_path(cfg)) {
        Ok(state) => (state.continuity_enabled.unwrap_or(true), None),
        Err(error) => (true, Some(error)),
    };
    let instruction = enabled.then(render_continuity_instruction);
    let (resolved_path, mut error) = match resolve_write_target(&target_path) {
        Ok(path) => (path, None),
        Err(err) => (target_path, Some(err)),
    };
    let existing = match std::fs::read_to_string(&resolved_path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(err) => {
            error.get_or_insert_with(|| format!("读取 {} 失败：{err}", resolved_path.display()));
            None
        }
    };
    let (block_present, in_sync) = match existing {
        Some(content) => {
            let block_present = has_block(&content, CONTINUITY_BLOCK_BEGIN, CONTINUITY_BLOCK_END);
            let in_sync = if error.is_none() && state_error.is_none() {
                match apply_continuity_block(&content, instruction.as_deref()) {
                    Ok(expected) => expected == content,
                    Err(err) => {
                        error = Some(err);
                        false
                    }
                }
            } else {
                false
            };
            (block_present, in_sync)
        }
        None => (false, false),
    };
    ContinuityStatus {
        enabled,
        block_present,
        in_sync,
        state_error,
        error,
    }
}
