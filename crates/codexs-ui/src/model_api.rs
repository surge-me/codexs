//! 模型提供方、模型目录与顶层模型设置的纯逻辑（重导出到 `actions`，避免 actions.rs 超 800 行）。

use crate::actions::{codex_config_path, load_codex_form, read_optional_text};
use codexs_core::config::CodexsConfig;
use codexs_ctl::files;
use serde_json::Value;
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;
// ---- 模型与接口（model_providers / 模型目录 / fake_services.json） ----
type Res<T> = Result<T, String>;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelOption {
    pub slug: String,
    pub display_name: String,
    pub input_modalities: Vec<String>,
}
pub(crate) fn jstr(v: Option<&Value>, key: &str) -> String {
    let x = v.and_then(|v| v.get(key));
    x.and_then(Value::as_str).unwrap_or("").to_string()
}
fn jlist(v: Option<&Value>) -> Vec<String> {
    let Some(a) = v.and_then(Value::as_array) else {
        return vec![];
    };
    let mut out = Vec::new();
    for i in a {
        if let Some(s) = i.as_str() {
            out.push(s.to_string());
        }
    }
    out
}
/// 读取 `<codex_home>/<model_catalog_json>`；未设置、文件缺失或解析失败返回空。
pub fn load_model_catalog(cfg: &CodexsConfig) -> Vec<ModelOption> {
    let form = match load_codex_form(cfg) {
        Ok(form) => form,
        Err(_) => return vec![],
    };
    let raw = form.model_catalog_json.trim().to_string();
    if raw.is_empty() {
        return vec![];
    }
    let expanded = files::expand_client_path(Path::new(&raw));
    let home = files::expand_client_path(&cfg.client.codex_home);
    let path = if expanded.is_absolute() {
        expanded
    } else {
        home.join(expanded)
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return vec![];
    };
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        return vec![];
    };
    let mut out = Vec::new();
    let models = doc.get("models").and_then(Value::as_array);
    for m in models.into_iter().flatten() {
        let slug = jstr(Some(m), "slug").trim().to_string();
        if slug.is_empty() {
            continue;
        }
        let mut name = jstr(Some(m), "display_name");
        if name.trim().is_empty() {
            name = slug.clone();
        }
        let mut input = jlist(m.get("input_modalities"));
        if input.is_empty() {
            let legacy = m.get("modalities").and_then(|x| x.get("input"));
            input = jlist(legacy);
        }
        out.push(ModelOption {
            slug,
            display_name: name,
            input_modalities: input,
        });
    }
    out
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProviderAuth {
    #[default]
    Token,
    EnvKey,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderForm {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub auth: ProviderAuth,
    /// 固定令牌或环境变量名（按 `auth` 解释）。
    pub secret: String,
    /// 是否写入 `requires_openai_auth = true`（与令牌/环境变量并存，不互斥）。
    pub requires_openai_auth: bool,
    /// 每行一条 `Key: Value`。
    pub headers_text: String,
    pub request_max_retries: String,
    pub stream_max_retries: String,
    pub stream_idle_timeout_ms: String,
    pub wire_api: String,
    pub original_id: Option<String>,
}
fn tstr(t: &toml::Table, key: &str) -> String {
    t.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}
fn tnum(t: &toml::Table, key: &str) -> String {
    let v = t.get(key).and_then(|v| v.as_integer());
    v.map(|v| v.to_string()).unwrap_or_default()
}
pub fn load_providers(text: &str) -> Res<Vec<ProviderForm>> {
    let doc: toml::Value = toml::from_str(text).map_err(|e| format!("TOML 解析失败：{e}"))?;
    let table = doc.get("model_providers").and_then(|v| v.as_table());
    let mut out = Vec::new();
    for (id, item) in table.into_iter().flatten() {
        let Some(t) = item.as_table() else {
            continue;
        };
        let env_key = tstr(t, "env_key");
        let token = tstr(t, "experimental_bearer_token");
        let requires_openai_auth = t
            .get("requires_openai_auth")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let (auth, secret) = if !env_key.is_empty() {
            (ProviderAuth::EnvKey, env_key)
        } else {
            (ProviderAuth::Token, token)
        };
        let mut headers_text = String::new();
        if let Some(h) = t.get("http_headers").and_then(|v| v.as_table()) {
            let mut lines = Vec::new();
            for (k, v) in h {
                if let Some(v) = v.as_str() {
                    lines.push(format!("{k}: {v}"));
                }
            }
            headers_text = lines.join("\n");
        }
        out.push(ProviderForm {
            id: id.clone(),
            name: tstr(t, "name"),
            base_url: tstr(t, "base_url"),
            auth,
            secret,
            requires_openai_auth,
            headers_text,
            request_max_retries: tnum(t, "request_max_retries"),
            stream_max_retries: tnum(t, "stream_max_retries"),
            stream_idle_timeout_ms: tnum(t, "stream_idle_timeout_ms"),
            wire_api: tstr(t, "wire_api"),
            original_id: Some(id.clone()),
        });
    }
    Ok(out)
}
fn parse_headers(text: &str) -> Res<Vec<(String, String)>> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            return Err(format!("请求头第 {} 行应为 Key: Value：{line}", i + 1));
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() {
            return Err(format!("请求头第 {} 行应为 Key: Value：{line}", i + 1));
        }
        out.push((k.to_string(), v.to_string()));
    }
    Ok(out)
}
fn parse_opt_int(label: &str, raw: &str, min: i64) -> Res<Option<i64>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let n = raw.parse::<i64>();
    let n = n.map_err(|_| format!("{label} 必须是整数：{raw:?}"))?;
    if n < min {
        return Err(format!("{label} 不能小于 {min}：{n}"));
    }
    Ok(Some(n))
}
fn put(d: &mut DocumentMut, segs: &[&str], v: Option<toml_edit::Value>) -> Res<()> {
    let segs: Vec<String> = segs.iter().map(|s| s.to_string()).collect();
    if let Some(v) = v {
        return files::set_toml_path(d.as_table_mut(), &segs, v);
    }
    files::remove_toml_path(d.as_table_mut(), &segs);
    Ok(())
}
fn pv(d: &mut DocumentMut, id: &str, key: &str, v: Option<toml_edit::Value>) -> Res<()> {
    put(d, &["model_providers", id, key], v)
}
fn valid_id(id: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !id.is_empty() && id.chars().all(ok)
}
/// 新增或编辑 `[model_providers.<id>]`；`original_id` 非空表示编辑（改名会同步默认提供方）。
pub fn apply_provider(text: &str, form: &ProviderForm, original_id: Option<&str>) -> Res<String> {
    let mut doc = files::parse_toml_document(text)?;
    let id = form.id.trim();
    if !valid_id(id) {
        return Err("提供方标识不合法：只能使用字母、数字、- 和 _，不能包含 . 或空格".into());
    }
    let original = original_id.map(str::trim).filter(|s| !s.is_empty());
    let table = doc.as_table();
    let ps = table.get("model_providers").and_then(|i| i.as_table_like());
    if original != Some(id) && ps.is_some_and(|t| t.get(id).is_some()) {
        return Err(format!("提供方 {id} 已存在；请换一个标识或直接编辑它"));
    }
    let base_url = form.base_url.trim();
    if base_url.is_empty() {
        return Err("接口地址 base_url 不能为空".into());
    }
    let raw_name = form.name.trim();
    let name = if raw_name.is_empty() { id } else { raw_name };
    let headers = parse_headers(&form.headers_text)?;
    let req = parse_opt_int("request_max_retries", &form.request_max_retries, 0)?;
    let stream = parse_opt_int("stream_max_retries", &form.stream_max_retries, 0)?;
    let timeout = parse_opt_int("stream_idle_timeout_ms", &form.stream_idle_timeout_ms, 1)?;
    let secret = form.secret.trim();
    if secret.is_empty() && !form.requires_openai_auth {
        return Err("密钥或环境变量名不能为空".into());
    }
    if let Some(old) = original.filter(|old| *old != id) {
        let ps = doc.as_table_mut().get_mut("model_providers");
        if let Some(ps) = ps.and_then(|i| i.as_table_like_mut()) {
            if let Some(item) = ps.remove(old) {
                ps.insert(id, item);
            }
        }
        let default = doc.as_table().get("model_provider");
        if default.and_then(|i| i.as_str()) == Some(old) {
            put(&mut doc, &["model_provider"], Some(id.into()))?;
        }
    }
    pv(&mut doc, id, "name", Some(name.into()))?;
    pv(&mut doc, id, "base_url", Some(base_url.into()))?;
    pv(&mut doc, id, "wire_api", Some("responses".into()))?;
    let token = (form.auth == ProviderAuth::Token && !secret.is_empty()).then(|| secret.into());
    let env = (form.auth == ProviderAuth::EnvKey && !secret.is_empty()).then(|| secret.into());
    let openai = form.requires_openai_auth.then_some(true.into());
    pv(&mut doc, id, "experimental_bearer_token", token)?;
    pv(&mut doc, id, "env_key", env)?;
    pv(&mut doc, id, "requires_openai_auth", openai)?;
    pv(&mut doc, id, "http_headers", None)?;
    for (k, v) in &headers {
        let segs = ["model_providers", id, "http_headers", k];
        put(&mut doc, &segs, Some(v.as_str().into()))?;
    }
    let nums = [
        ("request_max_retries", req),
        ("stream_max_retries", stream),
        ("stream_idle_timeout_ms", timeout),
    ];
    for (key, value) in nums {
        pv(&mut doc, id, key, value.map(toml_edit::Value::from))?;
    }
    Ok(doc.to_string())
}
/// 删除 `[model_providers.<id>]`；若它是默认提供方，`model_provider` 改为 `openai`。
pub fn remove_provider(text: &str, id: &str) -> Res<String> {
    let mut doc = files::parse_toml_document(text)?;
    let id = id.trim();
    let ps = doc.as_table_mut().get_mut("model_providers");
    let ps = ps.and_then(|i| i.as_table_like_mut());
    if !ps.is_some_and(|p| p.remove(id).is_some()) {
        return Err(format!("找不到提供方 {id}"));
    }
    let table = doc.as_table();
    let left = table.get("model_providers").and_then(|i| i.as_table_like());
    if left.is_some_and(|t| t.is_empty()) {
        let _ = doc.as_table_mut().remove("model_providers");
    }
    let default = doc.as_table().get("model_provider");
    if default.and_then(|i| i.as_str()) == Some(id) {
        put(&mut doc, &["model_provider"], Some("openai".into()))?;
    }
    Ok(doc.to_string())
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelsTop {
    pub model: String,
    pub review_model: String,
    pub model_provider: String,
    pub openai_base_url: String,
    pub model_catalog_json: String,
}
pub fn parse_models_top(text: &str) -> Res<ModelsTop> {
    let doc: toml::Value = toml::from_str(text).map_err(|e| format!("TOML 解析失败：{e}"))?;
    let get = |k: &str| {
        doc.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    Ok(ModelsTop {
        model: get("model"),
        review_model: get("review_model"),
        model_provider: get("model_provider"),
        openai_base_url: get("openai_base_url"),
        model_catalog_json: get("model_catalog_json"),
    })
}
pub fn load_models_top(cfg: &CodexsConfig) -> Res<ModelsTop> {
    let text = read_optional_text(&codex_config_path(cfg))?;
    parse_models_top(&text)
}
/// 把顶层模型字段相对基线 `base` 的改动应用到原 TOML 文本（未改动的键不碰磁盘）。
pub fn apply_models_top(text: &str, base: &ModelsTop, top: &ModelsTop) -> Res<String> {
    crate::merge::apply_models_top_diff(text, base, top)
}
/// 读最新 `config.toml`、按基线合并顶层模型字段、备份并写回；返回（备份路径，写后全文）。
pub fn save_models_top(
    cfg: &CodexsConfig,
    base: &ModelsTop,
    top: &ModelsTop,
) -> Res<(Option<PathBuf>, String)> {
    let path = codex_config_path(cfg);
    let text = read_optional_text(&path)?;
    let output = apply_models_top(&text, base, top)?;
    let backup = files::write_with_backup(&path, &output).map_err(|e| e.to_string())?;
    Ok((backup, output))
}
pub fn read_codex_text(cfg: &CodexsConfig) -> Res<String> {
    read_optional_text(&codex_config_path(cfg))
}
/// 写入 `cfg.client.codex_home/config.toml`（先自动备份）。
pub fn save_codex_text(cfg: &CodexsConfig, text: &str) -> Res<Option<PathBuf>> {
    files::write_with_backup(&codex_config_path(cfg), text).map_err(|e| e.to_string())
}
