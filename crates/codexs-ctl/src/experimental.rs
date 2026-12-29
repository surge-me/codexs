//! 实验性功能页后端：Codexs 自带、非官方的 5 项本地实验能力。
//!
//! 口径见 `docs/specs/experimental-features.md`：写模型目录、用户设置、状态文件一律走
//! [`crate::files::write_with_backup`]（先备份再原子写）；模型目录路径与 gpt-6.3-astra 模板在
//! 运行时从 `codex_home/config.toml` 与 `codex.exe` 提取；失败带路径与原因返回，不吞错。

use std::collections::{BTreeMap, btree_map::Entry};
use std::path::{Path, PathBuf};
use std::time::Duration;

use codexs_core::config::CodexsConfig;
use codexs_core::error::CodexsError;
use codexs_core::user_settings::UserSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value, json};

use crate::admin_client::{AdminClient, AdminError};
use crate::files;

#[path = "experimental_exe.rs"]
mod experimental_exe;
#[cfg(test)]
use experimental_exe::wildcard_match;
use experimental_exe::{Tmpl, extract_template, locate_exe};
#[path = "experimental_levels.rs"]
mod experimental_levels;
#[cfg(test)]
use experimental_levels::canonical_levels;
use experimental_levels::{all_levels_done, apply_levels};

type Res<T> = Result<T, String>;
type Flags = (usize, usize, bool);

const STATE_FILE_NAME: &str = "experimental_state.json";
const CODEX_CONFIG_FILE: &str = "config.toml";
const CATALOG_KEY: &str = "model_catalog_json";
const PERSISTENT_EFFORT: &str = "persistent";
const PERSISTENT_KEY: &str = "persistent_instructions";
const LEVEL_ORDER: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];
#[rustfmt::skip]
const ALL_EFFORTS: [&str; 7] = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
const AUTO_COMPACT_KEY: &str = "auto_compact_token_limit";
const AUTO_COMPACT_LIMIT: i64 = 10_000_000;
const VISIBILITY_KEY: &str = "model_picker_reasoning_effort_visibility";
const ASTRA_SLUG: &str = "gpt-6.3-astra";
const RELOAD_TIMEOUT_MS: u64 = 1_500;

/// 实验性功能页的 5 个功能项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabFeature {
    AllModelPersistent,
    AllReasoningLevels,
    DisableAutoCompact,
    PersistentGuard,
    ForceEffortVisibility,
}
impl LabFeature {
    /// 固定顺序的全部功能项（UI 列表按此顺序展示）。
    pub const ALL: [LabFeature; 5] = [
        Self::AllModelPersistent,
        Self::AllReasoningLevels,
        Self::DisableAutoCompact,
        Self::PersistentGuard,
        Self::ForceEffortVisibility,
    ];
    fn meta(self) -> (&'static str, &'static str) {
        match self {
            Self::AllModelPersistent => ("all_model_persistent", "全模型持续模式"),
            Self::AllReasoningLevels => ("all_reasoning_levels", "全档位解锁"),
            Self::DisableAutoCompact => ("disable_auto_compact", "关闭自动压缩"),
            Self::PersistentGuard => ("persistent_guard", "持续模式守护"),
            Self::ForceEffortVisibility => ("force_effort_visibility", "强制显示全部思考档位"),
        }
    }
    pub fn key(self) -> &'static str {
        self.meta().0
    }
    pub fn label(self) -> &'static str {
        self.meta().1
    }
}
/// 实验性功能页状态快照。
/// `*_on` / `effort_visibility` 是状态文件里记下的用户开关意图（`*_count` 是目录当前实际生效数）；
/// `effort_visibility_applied` 是本地用户设置当前是否已全开。
#[derive(Debug, Clone, Default)]
pub struct LabStatus {
    pub catalog_path: Option<String>,
    pub catalog_error: Option<String>,
    pub model_count: usize,
    pub persistent_count: usize,
    pub all_levels_count: usize,
    pub auto_compact_count: usize,
    pub codex_exe: Option<String>,
    pub codex_exe_error: Option<String>,
    pub persistent_guard: bool,
    pub all_model_persistent_on: bool,
    pub all_levels_on: bool,
    pub auto_compact_on: bool,
    pub effort_visibility: bool,
    pub effort_visibility_applied: bool,
}
/// `data/experimental_state.json` 结构；缺失字段按默认值处理。
/// `*_enabled` 是显式开关意图（`None` = 旧版状态未记录，按原值记录/当前生效状态推断）；
/// `*_originals` 是开启前的原值，用于关闭时还原。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct LabState {
    #[serde(default)]
    persistent_guard: bool,
    #[serde(default)]
    all_model_persistent_enabled: Option<bool>,
    #[serde(default)]
    all_levels_enabled: Option<bool>,
    #[serde(default)]
    auto_compact_enabled: Option<bool>,
    #[serde(default)]
    effort_visibility_enabled: Option<bool>,
    #[serde(default)]
    all_levels_originals: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    auto_compact_originals: BTreeMap<String, Option<Number>>,
    #[serde(default)]
    effort_visibility_original: Option<Value>,
}
impl LabState {
    /// 全档位解锁意图：显式记录优先，旧版状态按「有原值记录」推断。
    fn intent_all_levels(&self) -> bool {
        self.all_levels_enabled
            .unwrap_or(!self.all_levels_originals.is_empty())
    }
    /// 关闭自动压缩意图：显式记录优先，旧版状态按「有原值记录」推断。
    fn intent_auto_compact(&self) -> bool {
        self.auto_compact_enabled
            .unwrap_or(!self.auto_compact_originals.is_empty())
    }
    /// 全模型持续模式意图：显式记录优先，旧版状态按「守护开启或目录已全部持续模式」推断。
    fn intent_persistent(&self, catalog_all_persistent: bool) -> bool {
        self.all_model_persistent_enabled
            .unwrap_or(self.persistent_guard || catalog_all_persistent)
    }
    /// 强制显示档位意图：显式记录优先，旧版状态按用户设置当前是否全开推断。
    fn intent_visibility(&self, applied: bool) -> bool {
        self.effort_visibility_enabled.unwrap_or(applied)
    }
}
pub fn status(cfg: &CodexsConfig) -> Result<LabStatus, String> {
    status_env(cfg, env_bin().as_deref())
}
pub fn apply(cfg: &CodexsConfig, feature: LabFeature, enabled: bool) -> Result<String, String> {
    apply_env(cfg, feature, enabled, env_bin().as_deref())
}
pub fn guard_tick(cfg: &CodexsConfig) -> Result<Option<String>, String> {
    tick_env(cfg, env_bin().as_deref())
}
fn env_bin() -> Option<PathBuf> {
    std::env::var_os("CODEX_BIN")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}
fn status_env(cfg: &CodexsConfig, bin: Option<&Path>) -> Res<LabStatus> {
    let state = load_state(cfg)?;
    let visibility_applied = visibility_active(cfg)?;
    let mut status = LabStatus {
        persistent_guard: state.persistent_guard,
        all_levels_on: state.intent_all_levels(),
        auto_compact_on: state.intent_auto_compact(),
        effort_visibility: state.intent_visibility(visibility_applied),
        effort_visibility_applied: visibility_applied,
        ..LabStatus::default()
    };
    match catalog_path(cfg) {
        Ok(path) => {
            status.catalog_path = Some(path.display().to_string());
            let result = load_catalog(&path).and_then(|c| fill_counts(&c, &mut status));
            status.catalog_error = result.err();
        }
        Err(e) => status.catalog_error = Some(e),
    }
    let all_persistent = status.model_count > 0 && status.persistent_count == status.model_count;
    status.all_model_persistent_on = state.intent_persistent(all_persistent);
    match locate_exe(cfg, bin) {
        Ok(path) => status.codex_exe = Some(path.display().to_string()),
        Err(e) => status.codex_exe_error = Some(e),
    }
    Ok(status)
}
fn apply_env(cfg: &CodexsConfig, f: LabFeature, on: bool, bin: Option<&Path>) -> Res<String> {
    match f {
        LabFeature::AllModelPersistent => apply_persistent(cfg, on, bin),
        LabFeature::AllReasoningLevels => apply_levels(cfg, on, bin),
        LabFeature::DisableAutoCompact => {
            let l = LabFeature::DisableAutoCompact.label();
            apply_stateful(cfg, l, on, compact_models)
        }
        LabFeature::PersistentGuard => apply_guard(cfg, on, bin),
        LabFeature::ForceEffortVisibility => apply_visibility(cfg, on),
    }
}
/// 守护检查（每 10 秒）：模型目录/用户设置被 Magpie/Codex 重写后，按状态文件里的开关意图把已开启的补回。
/// - 先去掉模型目录里同 slug 的重复条目（TASK-253：Magpie 每小时自合并会把「隐藏后端副本 + 可见插件副本」写回目录）；
/// - 全档位解锁、关闭自动压缩、全模型持续模式：意图取 `*_enabled`（旧版状态缺失时按原值记录/守护标记/当前目录推断）；
/// - 强制显示全部思考档位：意图开启但本地用户设置未全开时重新写入并通知重载。
fn tick_env(cfg: &CodexsConfig, bin: Option<&Path>) -> Res<Option<String>> {
    let mut state = load_state(cfg)?;
    let visibility_applied = visibility_active(cfg)?;
    let path = match catalog_path(cfg) {
        Ok(p) if p.is_file() => p,
        _ => return Ok(None),
    };
    let mut catalog = load_catalog(&path)?;
    let mut messages: Vec<String> = Vec::new();
    let removed = dedupe_models(&mut catalog);
    if removed > 0 {
        write_json(&path, &catalog)?;
        messages.push(format!("模型目录去重：移除 {removed} 条重复模型"));
    }
    let models = catalog.get("models").and_then(Value::as_array);
    let Some(models) = models else {
        return Ok(messages.pop());
    };
    if models.is_empty() {
        return Ok(messages.pop());
    }
    let all_persistent = models.iter().all(persistent_done);
    migrate_intent(cfg, &mut state, all_persistent, visibility_applied)?;
    if state.intent_all_levels()
        && models
            .iter()
            .any(|m| slug_of(m).is_some() && !all_levels_done(m))
    {
        let msg = apply_levels(cfg, true, bin)?;
        messages.push(format!("全档位解锁：{msg}"));
    }
    if state.intent_auto_compact() && models.iter().any(|m| !compact_done(m)) {
        let msg = apply_stateful(
            cfg,
            LabFeature::DisableAutoCompact.label(),
            true,
            compact_models,
        )?;
        messages.push(format!("关闭自动压缩：{msg}"));
    }
    if state.intent_persistent(all_persistent) && !all_persistent {
        let msg = apply_persistent(cfg, true, bin)?;
        messages.push(format!("全模型持续模式：{msg}"));
    }
    if state.intent_visibility(visibility_applied) && !visibility_applied {
        let msg = apply_visibility(cfg, true)?;
        messages.push(format!("强制显示全部思考档位：{msg}"));
    }
    if messages.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!("守护已自动重应用：{}", messages.join("；"))))
}

/// 去掉模型目录里同 `slug` 的重复条目：同 `slug` 有可见条目（`visibility != "hide"`）时保留第一条可见的，
/// 否则保留第一条；无 `slug` 的条目原样保留。返回移除条数（0 表示无需改动）。
fn dedupe_models(catalog: &mut Value) -> usize {
    let Some(models) = catalog.get_mut("models").and_then(Value::as_array_mut) else {
        return 0;
    };
    let hidden = |m: &Value| m.get("visibility").and_then(Value::as_str) == Some("hide");
    let mut keep = vec![true; models.len()];
    let mut chosen: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..models.len() {
        let Some(slug) = slug_of(&models[i]) else {
            continue;
        };
        match chosen.get(&slug).copied() {
            None => {
                chosen.insert(slug, i);
            }
            Some(j) if hidden(&models[j]) && !hidden(&models[i]) => {
                keep[j] = false;
                chosen.insert(slug, i);
            }
            Some(_) => keep[i] = false,
        }
    }
    let removed = keep.iter().filter(|k| !**k).count();
    if removed == 0 {
        return 0;
    }
    let mut index = 0usize;
    models.retain(|_| {
        let k = keep[index];
        index += 1;
        k
    });
    removed
}

/// 旧版状态没有显式意图字段时，把按旧口径推断出的意图落盘（一次性迁移，之后就是显式记忆）。
fn migrate_intent(
    cfg: &CodexsConfig,
    state: &mut LabState,
    all_persistent: bool,
    visibility_applied: bool,
) -> Res<()> {
    let mut dirty = false;
    if state.all_levels_enabled.is_none() {
        state.all_levels_enabled = Some(state.intent_all_levels());
        dirty = true;
    }
    if state.auto_compact_enabled.is_none() {
        state.auto_compact_enabled = Some(state.intent_auto_compact());
        dirty = true;
    }
    if state.all_model_persistent_enabled.is_none() {
        state.all_model_persistent_enabled = Some(state.intent_persistent(all_persistent));
        dirty = true;
    }
    if state.effort_visibility_enabled.is_none() {
        state.effort_visibility_enabled = Some(state.intent_visibility(visibility_applied));
        dirty = true;
    }
    if dirty {
        write_json(&cfg.data.dir.join(STATE_FILE_NAME), state)?;
    }
    Ok(())
}
fn read_text(path: &Path, what: &str) -> Res<String> {
    CodexsError::read_to_string(path)
        .map_err(|e| format!("读取{what}失败（{}）：{e}", path.display()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Res<()> {
    let p = path.display().to_string();
    let mut s = serde_json::to_string_pretty(value).map_err(|e| format!("序列化 {p} 失败：{e}"))?;
    s.push('\n');
    files::write_with_backup(path, &s).map_err(|e| format!("写入 {p} 失败：{e}"))?;
    Ok(())
}

fn load_state(cfg: &CodexsConfig) -> Res<LabState> {
    let path = cfg.data.dir.join(STATE_FILE_NAME);
    if !path.exists() {
        return Ok(LabState::default());
    }
    let text = read_text(&path, "状态文件")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).map_err(|e| format!("解析状态文件失败（{}）：{e}", path.display()))
}

/// 读取 `codex_home/config.toml` 的 `model_catalog_json`，相对 codex_home 解析。
fn catalog_path(cfg: &CodexsConfig) -> Res<PathBuf> {
    let home = files::expand_client_path(&cfg.client.codex_home);
    let config_path = home.join(CODEX_CONFIG_FILE);
    let p = config_path.display().to_string();
    let text = read_text(&config_path, " Codex 配置")?;
    let doc: toml::Value = toml::from_str(&text).map_err(|e| format!("解析 {p} 失败：{e}"))?;
    let raw = doc
        .get(CATALOG_KEY)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{p} 缺 {CATALOG_KEY}"))?;
    let path = PathBuf::from(raw);
    Ok(if path.is_absolute() {
        path
    } else {
        home.join(path)
    })
}

fn load_catalog(path: &Path) -> Res<Value> {
    let text = read_text(path, "模型目录")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).map_err(|e| format!("解析模型目录失败（{}）：{e}", path.display()))
}

fn open_catalog(cfg: &CodexsConfig) -> Res<(PathBuf, Value)> {
    let path = catalog_path(cfg)?;
    let catalog = load_catalog(&path)?;
    models_ref(&catalog)?;
    Ok((path, catalog))
}

fn models_mut(catalog: &mut Value) -> Res<&mut [Value]> {
    match catalog.get_mut("models") {
        Some(Value::Array(models)) if !models.is_empty() => Ok(models.as_mut_slice()),
        _ => Err("模型目录缺少非空 models 数组".to_string()),
    }
}
fn models_ref(catalog: &Value) -> Res<&[Value]> {
    match catalog.get("models") {
        Some(Value::Array(models)) if !models.is_empty() => Ok(models.as_slice()),
        _ => Err("模型目录缺少非空 models 数组".to_string()),
    }
}
fn obj_mut(model: &mut Value) -> Res<&mut Map<String, Value>> {
    model
        .as_object_mut()
        .ok_or_else(|| "模型目录 models 含非对象元素".to_string())
}
fn level_effort(v: &Value) -> Option<&str> {
    v.get("effort").and_then(Value::as_str)
}
fn efforts_of(model: &Value) -> Vec<String> {
    let levels = model
        .get("supported_reasoning_levels")
        .and_then(Value::as_array);
    levels.map_or_else(Vec::new, |ls| {
        ls.iter()
            .filter_map(|l| level_effort(l).map(str::to_string))
            .collect()
    })
}
fn slug_of(model: &Value) -> Option<String> {
    model
        .get("slug")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
/// `model_messages` 是否为注入形态：`instructions_template` 为空/null 且含 `persistent_instructions`。
fn injected_messages(messages: &Value) -> bool {
    let Some(obj) = messages.as_object() else {
        return false;
    };
    let template = obj.get("instructions_template");
    let empty = matches!(template, None | Some(Value::Null))
        || matches!(template, Some(Value::String(s)) if s.is_empty());
    empty && obj.contains_key(PERSISTENT_KEY)
}

fn has_persistent(model: &Value) -> bool {
    efforts_of(model).iter().any(|e| e == PERSISTENT_EFFORT)
        && model.get("model_messages").is_some_and(injected_messages)
}

/// 模型已有非注入形态的自定义 `model_messages`（非空且不是注入形态）。
fn custom_messages(messages: Option<&Value>) -> bool {
    messages.is_some_and(|v| {
        !v.is_null() && !v.as_object().is_some_and(Map::is_empty) && !injected_messages(v)
    })
}

/// 守护完成判据：注入形态已就绪，或自定义 `model_messages` 已带 persistent 档位。
fn persistent_done(model: &Value) -> bool {
    has_persistent(model)
        || (efforts_of(model).iter().any(|e| e == PERSISTENT_EFFORT)
            && custom_messages(model.get("model_messages")))
}

/// 关闭自动压缩完成判据：`auto_compact_token_limit` 已设为上限值。
fn compact_done(model: &Value) -> bool {
    model.get(AUTO_COMPACT_KEY).and_then(Value::as_i64) == Some(AUTO_COMPACT_LIMIT)
}

fn ensure_levels(obj: &mut Map<String, Value>) -> Res<&mut Vec<Value>> {
    let value = obj
        .entry("supported_reasoning_levels")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !value.is_array() {
        *value = Value::Array(Vec::new());
    }
    value
        .as_array_mut()
        .ok_or_else(|| "supported_reasoning_levels 不是数组".to_string())
}

fn fill_counts(catalog: &Value, status: &mut LabStatus) -> Res<()> {
    let models = models_ref(catalog)?;
    status.model_count = models.len();
    for model in models {
        status.persistent_count += usize::from(has_persistent(model));
        status.all_levels_count += usize::from(all_levels_done(model));
        status.auto_compact_count += usize::from(compact_done(model));
    }
    Ok(())
}

/// 有状态功能的通用开关流程：开启先记原值/意图再写目录，关闭先恢复目录再清记录/意图。
fn apply_stateful<F>(cfg: &CodexsConfig, label: &str, on: bool, mut mutate: F) -> Res<String>
where
    F: FnMut(&mut Value, &mut LabState, bool) -> Res<Flags>,
{
    let (path, mut catalog) = open_catalog(cfg)?;
    let before = load_state(cfg)?;
    let mut state = before.clone();
    let p = path.display().to_string();
    let (changed, count, had) = mutate(&mut catalog, &mut state, on)?;
    let state_changed = state != before;
    if on {
        if state_changed {
            write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
        }
        if changed == 0 {
            return Ok(format!("「{label}」已开启：{count} 个模型无需修改"));
        }
        write_json(&path, &catalog)?;
        return Ok(format!("已开启「{label}」：{changed}/{count}（{p}）"));
    }
    if changed > 0 {
        write_json(&path, &catalog)?;
    }
    if state_changed {
        write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
    }
    if !had {
        return Ok(format!("「{label}」已关闭：无记录"));
    }
    if count == 0 {
        return Ok(format!("「{label}」已关闭：记录模型不在目录"));
    }
    Ok(format!("已关闭「{label}」：{count} 已恢复（{p}）"))
}

fn apply_persistent(cfg: &CodexsConfig, on: bool, bin: Option<&Path>) -> Res<String> {
    let mut state = load_state(cfg)?;
    if !on && state.persistent_guard {
        return Err(
            "持续模式守护开启中：请先关闭「持续模式守护」，再关闭「全模型持续模式」".to_string(),
        );
    }
    let (path, mut catalog) = open_catalog(cfg)?;
    let p = path.display().to_string();
    let before = state.clone();
    if on {
        let exe = locate_exe(cfg, bin)?;
        let tmpl = extract_template(&exe)?;
        state.all_model_persistent_enabled = Some(true);
        let (changed, total, skipped) = persistent_models(&mut catalog, Some(&tmpl), true)?;
        if state != before {
            write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
        }
        let note = if skipped > 0 {
            format!("，跳过 {skipped} 个已有自定义 model_messages 的模型")
        } else {
            String::new()
        };
        if changed == 0 {
            return Ok(format!(
                "全模型持续模式已开启：{total} 个模型无需修改{note}"
            ));
        }
        write_json(&path, &catalog)?;
        return Ok(format!(
            "已开启全模型持续模式：{changed}/{total}（{p}）{note}"
        ));
    }
    let (changed, total, _) = persistent_models(&mut catalog, None, false)?;
    state.all_model_persistent_enabled = Some(false);
    if changed > 0 {
        write_json(&path, &catalog)?;
    }
    if state != before {
        write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
    }
    if changed == 0 {
        return Ok(format!("全模型持续模式已关闭：{total} 个模型无需修改"));
    }
    Ok(format!("已关闭全模型持续模式：{changed}/{total}（{p}）"))
}

fn persistent_models(c: &mut Value, t: Option<&Tmpl>, on: bool) -> Res<(usize, usize, usize)> {
    let d = t
        .and_then(|x| x.descriptions.get(PERSISTENT_EFFORT))
        .cloned()
        .unwrap_or_default();
    let models = models_mut(c)?;
    let total = models.len();
    let (mut changed, mut skipped) = (0usize, 0usize);
    for model in models.iter_mut() {
        if on {
            let t = t.ok_or("缺少模型模板")?;
            let has = efforts_of(model).iter().any(|e| e == PERSISTENT_EFFORT);
            let custom = custom_messages(model.get("model_messages"));
            let obj = obj_mut(model)?;
            let before = Value::Object(obj.clone());
            if !has {
                ensure_levels(obj)?
                    .push(json!({"effort": PERSISTENT_EFFORT, "description": d.as_str()}));
            }
            if custom {
                skipped += 1;
            } else {
                // 克隆内置模板，但清空 GPT-6 指令模板与变量，保留持续指令与回合预算。
                let mut block = t.messages.clone();
                block["instructions_template"] = Value::String(String::new());
                block["instructions_variables"] = Value::Null;
                obj.insert("model_messages".into(), block);
            }
            changed += usize::from(Value::Object(obj.clone()) != before);
        } else if model.get("model_messages").is_some_and(injected_messages) {
            let obj = obj_mut(model)?;
            if let Some(Value::Array(levels)) = obj.get_mut("supported_reasoning_levels") {
                levels.retain(|l| level_effort(l) != Some(PERSISTENT_EFFORT));
            }
            obj.remove("model_messages");
            changed += 1;
        }
    }
    Ok((changed, total, skipped))
}

fn compact_models(c: &mut Value, s: &mut LabState, on: bool) -> Res<Flags> {
    let models = models_mut(c)?;
    let total = models.len();
    let had = !s.auto_compact_originals.is_empty();
    s.auto_compact_enabled = Some(on);
    let (mut changed, mut count) = (0usize, 0usize);
    for model in models.iter_mut() {
        if let Some(slug) = slug_of(model) {
            let obj = obj_mut(model)?;
            if on {
                if let Entry::Vacant(e) = s.auto_compact_originals.entry(slug) {
                    let orig = obj
                        .get(AUTO_COMPACT_KEY)
                        .and_then(Value::as_number)
                        .cloned();
                    e.insert(orig);
                }
                let before = obj.insert(AUTO_COMPACT_KEY.into(), Value::from(AUTO_COMPACT_LIMIT));
                changed += usize::from(before.as_ref() != obj.get(AUTO_COMPACT_KEY));
            } else if let Some(orig) = s.auto_compact_originals.remove(&slug) {
                count += 1;
                let before = match orig {
                    Some(n) => obj.insert(AUTO_COMPACT_KEY.into(), Value::Number(n)),
                    None => obj.remove(AUTO_COMPACT_KEY),
                };
                changed += usize::from(before.as_ref() != obj.get(AUTO_COMPACT_KEY));
            }
        }
    }
    let second = if on { total } else { count };
    Ok((changed, second, had))
}

fn apply_guard(cfg: &CodexsConfig, on: bool, bin: Option<&Path>) -> Res<String> {
    let mut state = load_state(cfg)?;
    if state.persistent_guard != on {
        state.persistent_guard = on;
        write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
    }
    if !on {
        return Ok("已关闭持续模式守护".to_string());
    }
    let message = apply_persistent(cfg, true, bin).map_err(|e| format!("守护应用失败：{e}"))?;
    Ok(format!("已开启持续模式守护；{message}"))
}
fn forced_visibility() -> Value {
    json!({"enabled": ALL_EFFORTS, "source": "user", "uses_defaults": false})
}
fn visibility_active(cfg: &CodexsConfig) -> Res<bool> {
    if !cfg.data.user_settings.is_file() {
        return Ok(false);
    }
    let settings = load_user_settings(cfg)?;
    let enabled = settings
        .get(VISIBILITY_KEY)
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_array);
    Ok(enabled.is_some_and(|list| {
        ALL_EFFORTS
            .iter()
            .all(|e| list.iter().any(|v| v.as_str() == Some(*e)))
    }))
}
fn load_user_settings(cfg: &CodexsConfig) -> Res<UserSettings> {
    let path = &cfg.data.user_settings;
    UserSettings::load(path).map_err(|e| format!("读取用户设置失败（{}）：{e}", path.display()))
}
fn reload_note(cfg: &CodexsConfig) -> String {
    let addr = match cfg.admin_addr() {
        Ok(addr) => addr,
        Err(e) => return format!("重载失败：{e}"),
    };
    let client = AdminClient::with_timeout(addr, Duration::from_millis(RELOAD_TIMEOUT_MS));
    match client.post("/reload") {
        Ok(resp) if (200..300).contains(&resp.status) => "已通知本地服务重载".to_string(),
        Ok(resp) => format!("重载失败：HTTP {}：{}", resp.status, resp.body.trim()),
        Err(AdminError::Connect { .. }) => "本地服务未运行，下次启动生效".to_string(),
        Err(e) => format!("重载失败：{e}"),
    }
}

fn apply_visibility(cfg: &CodexsConfig, on: bool) -> Res<String> {
    let path = &cfg.data.user_settings;
    let mut settings = load_user_settings(cfg)?;
    let mut state = load_state(cfg)?;
    let before = state.clone();
    if on {
        let forced = forced_visibility();
        let current = settings.get(VISIBILITY_KEY).cloned();
        if state.effort_visibility_enabled != Some(true)
            && state.effort_visibility_original.is_none()
            && current.as_ref() != Some(&forced)
        {
            state.effort_visibility_original = current;
        }
        state.effort_visibility_enabled = Some(true);
        if state != before {
            write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
        }
        if settings.get(VISIBILITY_KEY) != Some(&forced) {
            settings.set(VISIBILITY_KEY, forced);
            write_json(path, &Value::Object(settings.as_map().clone()))?;
        }
        return Ok(format!("已开启强制显示全部思考档位；{}", reload_note(cfg)));
    }
    let original = state.effort_visibility_original.take();
    let current = settings.get(VISIBILITY_KEY).cloned();
    if original.as_ref() != current.as_ref() {
        match &original {
            Some(value) => settings.set(VISIBILITY_KEY, value.clone()),
            None => _ = settings.unset(VISIBILITY_KEY),
        }
        write_json(path, &Value::Object(settings.as_map().clone()))?;
    }
    state.effort_visibility_enabled = Some(false);
    if state != before {
        write_json(&cfg.data.dir.join(STATE_FILE_NAME), &state)?;
    }
    Ok("已关闭强制显示全部思考档位".to_string())
}

#[cfg(test)]
#[path = "experimental_tests.rs"]
mod experimental_tests;
