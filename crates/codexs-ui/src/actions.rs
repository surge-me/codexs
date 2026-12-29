//! 数据加载与写文件动作。
//!
//! 所有覆盖用户文件的写入都经 `codexs_ctl::files::write_with_backup`（先备份再原子写）；
//! 失败一律返回 `Err(String)`，由界面横幅显示，不吞错。

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::plan::{PlanCatalog, PlanSpec};
use codexs_core::routes::RouteManifest;
use codexs_core::statsig::StatsigSnapshot;
use codexs_core::user_settings::{UserSettings, parse_setting_value};
use codexs_ctl::admin_client::AdminClient;
use codexs_ctl::doctor::{self, Check};
use codexs_ctl::files;
use serde_json::Value;

// 日志解析/读取已迁到 `pages_diag`；这里重导出以保持 `actions::LogEntry` 与 `actions::read_log_tail` 调用点不变。
pub(crate) use crate::pages_diag::{LogEntry, read_log_tail};
pub(crate) use crate::reload_notice::notify_server_reload;

// ---- 账号 / 档位 / 数据文件 ----
pub fn load_account(cfg: &CodexsConfig) -> Result<Account, String> {
    Account::load(&cfg.data.account).map_err(|e| e.to_string())
}
pub fn load_catalog(cfg: &CodexsConfig) -> Result<PlanCatalog, String> {
    PlanCatalog::load(&cfg.plans.catalog).map_err(|e| e.to_string())
}
pub fn count_routes(cfg: &CodexsConfig) -> Result<usize, String> {
    RouteManifest::load(&cfg.routes.manifest)
        .map(|manifest| manifest.routes.len())
        .map_err(|e| e.to_string())
}
/// 档位窗口摘要：`仅周窗口 7 天` / `5 小时 + 周窗口 7 天` / 通用兜底。
pub fn plan_window_summary(spec: &PlanSpec) -> String {
    let primary = spec.primary.limit_window_seconds;
    match &spec.secondary {
        None if primary == 604_800 => "仅周窗口 7 天".to_string(),
        None => format!("仅 {}", human_window(primary)),
        Some(secondary) if primary == 18_000 && secondary.limit_window_seconds == 604_800 => {
            "5 小时 + 周窗口 7 天".to_string()
        }
        Some(secondary) => format!(
            "{} + {}",
            human_window(primary),
            human_window(secondary.limit_window_seconds)
        ),
    }
}
fn human_window(seconds: u64) -> String {
    if seconds == 604_800 {
        "周窗口 7 天".to_string()
    } else if seconds % 3600 == 0 {
        format!("{} 小时", seconds / 3600)
    } else if seconds % 60 == 0 {
        format!("{} 分钟", seconds / 60)
    } else {
        format!("{seconds} 秒")
    }
}
/// 账号档案 JSON 文本（校验字段非空）。
pub fn account_json(account: &Account) -> Result<String, String> {
    account.validate().map_err(|e| e.to_string())?;
    let mut text =
        serde_json::to_string_pretty(account).map_err(|e| format!("序列化账号失败：{e}"))?;
    text.push('\n');
    Ok(text)
}
pub fn save_account(cfg: &CodexsConfig, account: &Account) -> Result<Option<PathBuf>, String> {
    let text = account_json(account)?;
    files::write_with_backup(&cfg.data.account, &text).map_err(|e| e.to_string())
}
/// 用磁盘上的账号档案生成并写入 `<codex_home>/auth.json`。
/// 凭据隔离（规格 §3.4）：目标目录等于/位于 official profile 之下时拒绝，不写文件。
pub fn write_auth_json(cfg: &CodexsConfig) -> Result<(PathBuf, Option<PathBuf>), String> {
    let home = files::expand_client_path(&cfg.client.codex_home);
    codexs_ctl::mode_cmd::reject_official_auth_target(cfg, &home).map_err(|e| e.to_string())?;
    let account = Account::load(&cfg.data.account).map_err(|e| e.to_string())?;
    let text = codexs_ctl::commands::build_auth_json(&account, chrono::Utc::now());
    let path = home.join("auth.json");
    let backup = files::write_with_backup(&path, &text).map_err(|e| e.to_string())?;
    Ok((path, backup))
}

// ---- Statsig 功能开关 ----
pub fn load_snapshot(cfg: &CodexsConfig) -> Result<StatsigSnapshot, String> {
    StatsigSnapshot::load(&cfg.data.statsig_snapshot).map_err(|e| e.to_string())
}
/// 改 gate：先从磁盘重读最新快照（不拿界面内存里的旧快照整份写回），只改目标 gate，
/// 经 `write_with_backup` 备份并原子保存；返回新快照与备份路径。
pub fn set_gate(
    cfg: &CodexsConfig,
    id: &str,
    value: bool,
) -> Result<(StatsigSnapshot, Option<PathBuf>), String> {
    let mut next = load_snapshot(cfg)?;
    next.set_gate(id, value).map_err(|e| e.to_string())?;
    let text =
        serde_json::to_string(next.raw()).map_err(|e| format!("序列化功能开关快照失败：{e}"))?;
    let backup =
        files::write_with_backup(&cfg.data.statsig_snapshot, &text).map_err(|e| e.to_string())?;
    Ok((next, backup))
}

// ---- 用户设置（fake_user_settings.json） ----

#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Bool(bool),
    Number(String),
    Text(String),
    Json(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingRow {
    pub key: String,
    pub kind: SettingKind,
}
pub fn setting_row_from_value(key: &str, value: &Value) -> SettingRow {
    let kind = match value {
        Value::Bool(flag) => SettingKind::Bool(*flag),
        Value::Number(number) => SettingKind::Number(number.to_string()),
        Value::String(text) => SettingKind::Text(text.clone()),
        other => SettingKind::Json(other.to_string()),
    };
    SettingRow {
        key: key.to_string(),
        kind,
    }
}
pub fn setting_row_to_value(row: &SettingRow) -> Result<Value, String> {
    match &row.kind {
        SettingKind::Bool(flag) => Ok(Value::Bool(*flag)),
        SettingKind::Number(raw) => {
            let trimmed = raw.trim();
            if let Ok(int) = trimmed.parse::<i64>() {
                return Ok(Value::from(int));
            }
            if let Ok(uint) = trimmed.parse::<u64>() {
                return Ok(Value::from(uint));
            }
            match trimmed.parse::<f64>() {
                Ok(float) if float.is_finite() => Ok(Value::from(float)),
                _ => Err(format!("键 {} 不是合法数字：{raw:?}", row.key)),
            }
        }
        SettingKind::Text(text) => Ok(Value::String(text.clone())),
        SettingKind::Json(raw) => serde_json::from_str::<Value>(raw)
            .map_err(|e| format!("键 {} 的 JSON 非法：{e}", row.key)),
    }
}
pub fn load_setting_rows(path: &Path) -> Result<Vec<SettingRow>, String> {
    let settings = UserSettings::load(path).map_err(|e| e.to_string())?;
    Ok(settings
        .as_map()
        .iter()
        .map(|(key, value)| setting_row_from_value(key, value))
        .collect())
}
/// 新增行：值按 CLI 同款规则解析（bool / 数字 / JSON / 其余按字符串）。
pub fn new_setting_row(key: &str, raw_value: &str) -> Result<SettingRow, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("键不能为空".to_string());
    }
    let value = match raw_value.parse::<u64>() {
        Ok(uint) if raw_value.parse::<i64>().is_err() => Value::from(uint),
        _ => parse_setting_value(raw_value),
    };
    Ok(setting_row_from_value(key, &value))
}
#[cfg(test)]
pub fn render_settings(rows: &[SettingRow]) -> Result<String, String> {
    let mut map = serde_json::Map::new();
    for row in rows {
        let key = row.key.trim();
        if key.is_empty() {
            return Err("存在空键，无法保存".to_string());
        }
        if map.contains_key(key) {
            return Err(format!("键重复：{key}"));
        }
        map.insert(key.to_string(), setting_row_to_value(row)?);
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(map))
        .map_err(|e| format!("序列化用户设置失败：{e}"))?;
    text.push('\n');
    Ok(text)
}
/// 保存用户设置：读最新磁盘 JSON，把 `rows` 相对基线 `base` 的增/删/改合并进去（外部写入的其它键保留），
/// 先备份再原子写；返回（备份路径，合并后的完整文本）。磁盘文件缺失或不可解析时报错、不写。
pub fn save_setting_rows(
    cfg: &CodexsConfig,
    base: &[SettingRow],
    rows: &[SettingRow],
) -> Result<(Option<PathBuf>, String), String> {
    let disk = std::fs::read_to_string(&cfg.data.user_settings).map_err(|e| {
        format!(
            "读取用户设置失败（{}）：{e}",
            cfg.data.user_settings.display()
        )
    })?;
    let text = crate::merge::merge_settings_text(base, rows, &disk)?;
    let backup =
        files::write_with_backup(&cfg.data.user_settings, &text).map_err(|e| e.to_string())?;
    Ok((backup, text))
}

// ---- Codex config.toml ----

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexForm {
    pub model_provider: String,
    pub model: String,
    pub openai_base_url: String,
    pub model_catalog_json: String,
    /// 原本不是字符串的标量键：输入框为空时保持原值，不删键。
    pub non_string_scalars: Vec<String>,
    pub features: Vec<(String, bool)>,
    /// `[desktop]` 段的布尔键（字符串/数组/子表等非布尔项不收集，原样保留）。
    pub desktop: Vec<(String, bool)>,
    pub plugins: Vec<(String, bool)>,
}
pub fn codex_config_path(cfg: &CodexsConfig) -> PathBuf {
    files::expand_client_path(&cfg.client.codex_home).join("config.toml")
}
pub(crate) fn read_optional_text(path: &Path) -> Result<String, String> {
    if path.is_file() {
        std::fs::read_to_string(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))
    } else {
        Ok(String::new())
    }
}
pub fn load_codex_form(cfg: &CodexsConfig) -> Result<CodexForm, String> {
    let text = read_optional_text(&codex_config_path(cfg))?;
    parse_codex_form(&text)
}
pub fn parse_codex_form(text: &str) -> Result<CodexForm, String> {
    let doc = files::parse_toml_document(text)?;
    let table = doc.as_table();
    let mut non_string_scalars = Vec::new();
    let mut s = |k: &str| match table.get(k) {
        None => String::new(),
        Some(item) => match item.as_str() {
            Some(text) => text.to_string(),
            None => {
                non_string_scalars.push(k.to_string());
                String::new()
            }
        },
    };
    let model_provider = s("model_provider");
    let model = s("model");
    let openai_base_url = s("openai_base_url");
    let model_catalog_json = s("model_catalog_json");
    drop(s);
    Ok(CodexForm {
        model_provider,
        model,
        openai_base_url,
        model_catalog_json,
        non_string_scalars,
        features: collect_bools(table.get("features")),
        desktop: collect_bools(table.get("desktop")),
        plugins: collect_plugins(table.get("plugins")),
    })
}
fn collect_bools(item: Option<&toml_edit::Item>) -> Vec<(String, bool)> {
    let Some(item) = item else {
        return Vec::new();
    };
    if let Some(table) = item.as_table() {
        let iter = table.iter();
        return iter
            .filter_map(|(k, v)| v.as_bool().map(|b| (k.to_string(), b)))
            .collect();
    }
    let Some(inline) = item.as_value().and_then(|v| v.as_inline_table()) else {
        return Vec::new();
    };
    inline
        .iter()
        .filter_map(|(k, v)| v.as_bool().map(|b| (k.to_string(), b)))
        .collect()
}
fn collect_plugins(item: Option<&toml_edit::Item>) -> Vec<(String, bool)> {
    let Some(item) = item else {
        return Vec::new();
    };
    if let Some(table) = item.as_table() {
        let iter = table.iter();
        return iter
            .filter_map(|(n, p)| plugin_enabled(p).map(|f| (n.to_string(), f)))
            .collect();
    }
    let Some(inline) = item.as_value().and_then(|v| v.as_inline_table()) else {
        return Vec::new();
    };
    inline
        .iter()
        .filter_map(|(n, p)| {
            let flag = p.as_inline_table()?.get("enabled")?.as_bool()?;
            Some((n.to_string(), flag))
        })
        .collect()
}
fn plugin_enabled(item: &toml_edit::Item) -> Option<bool> {
    if let Some(table) = item.as_table() {
        return table.get("enabled").and_then(|entry| entry.as_bool());
    }
    let inline = item.as_value()?.as_inline_table()?;
    inline.get("enabled")?.as_bool()
}

/// 把表单相对加载基线 `base` 的改动应用到原 TOML 文本（保留未知字段、注释与格式；未改动的键不碰磁盘）。
pub fn apply_codex_form(text: &str, base: &CodexForm, form: &CodexForm) -> Result<String, String> {
    crate::merge::apply_codex_form_diff(text, base, form)
}
pub fn save_codex_form(
    cfg: &CodexsConfig,
    base: &CodexForm,
    form: &CodexForm,
) -> Result<Option<PathBuf>, String> {
    let path = codex_config_path(cfg);
    let text = read_optional_text(&path)?;
    let output = apply_codex_form(&text, base, form)?;
    files::write_with_backup(&path, &output).map_err(|e| e.to_string())
}

// 模型提供方/目录/顶层模型设置实现已迁到 `model_api.rs`（为守住单文件 800 行），这里重导出保持 `actions::*` 调用点不变。
pub(crate) use crate::model_api::*;

// Codexs 服务转发的模型接口（fake_services.json）实现已迁到 `services_form.rs`（为守住单文件 800 行），这里重导出保持 `actions::*` 调用点不变。
pub(crate) use crate::services_form::*;

// ---- 诊断：doctor / hosts / 证书 / admin / 未建模 ----

pub fn run_doctor(config_path: &Path, cfg: &CodexsConfig) -> Vec<Check> {
    doctor::collect(config_path, cfg)
}

#[derive(Debug, Clone)]
pub struct HostsStatus {
    pub path: PathBuf,
    pub present: Vec<bool>,
    pub error: Option<String>,
}

pub fn load_hosts_status(cfg: &CodexsConfig) -> HostsStatus {
    let path = files::expand_client_path(&cfg.client.hosts_file);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let present = files::REQUIRED_HOSTS
                .iter()
                .map(|e| files::hosts_entry_present(&text, e))
                .collect();
            HostsStatus {
                present,
                path,
                error: None,
            }
        }
        Err(e) => HostsStatus {
            present: vec![false; files::REQUIRED_HOSTS.len()],
            path,
            error: Some(format!("读取 hosts 失败：{e}")),
        },
    }
}

#[derive(Debug, Clone, Default)]
pub struct HostsEnsure {
    pub added: Vec<String>,
    pub backup: Option<PathBuf>,
}

pub fn ensure_hosts(cfg: &CodexsConfig) -> Result<HostsEnsure, String> {
    let path = files::expand_client_path(&cfg.client.hosts_file);
    let text = if path.exists() {
        std::fs::read_to_string(&path).map_err(|e| format!("读取 hosts 失败：{e}"))?
    } else {
        String::new()
    };
    let missing = files::missing_hosts_entries(&text);
    if missing.is_empty() {
        return Ok(HostsEnsure::default());
    }
    let updated = files::append_missing_hosts(&text, &missing);
    let backup = files::write_with_backup(&path, &updated)
        .map_err(|e| format!("写入 hosts 失败（需要管理员权限？）：{e}"))?;
    let added = missing
        .iter()
        .map(|entry| format!("{} {}", entry.ip, entry.host))
        .collect();
    Ok(HostsEnsure { added, backup })
}

#[derive(Debug, Clone)]
pub struct CertSummary {
    pub label: &'static str,
    pub path: PathBuf,
    pub info: Result<files::CertInfo, String>,
}

pub fn load_certs(cfg: &CodexsConfig) -> Vec<CertSummary> {
    let tls = &cfg.server.tls;
    [
        ("chatgpt", &tls.chatgpt_cert),
        ("ab", &tls.ab_cert),
        ("CA", &tls.ca_cert),
    ]
    .into_iter()
    .map(|(label, path)| CertSummary {
        label,
        path: path.clone(),
        info: files::inspect_cert(path).map_err(|e| e.to_string()),
    })
    .collect()
}

fn admin_json(cfg: &CodexsConfig, timeout_ms: u64, path: &str) -> Result<Value, String> {
    let addr = cfg.admin_addr().map_err(|e| e.to_string())?;
    let client = AdminClient::with_timeout(addr, Duration::from_millis(timeout_ms));
    let resp = client.get(path).map_err(|e| e.to_string())?;
    if resp.status != 200 {
        return Err(format!("HTTP {}：{}", resp.status, resp.body.trim()));
    }
    serde_json::from_str(&resp.body).map_err(|e| format!("响应不是合法 JSON：{e}"))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    pub version: String,
    pub uptime_ms: u64,
    pub routes: Option<u64>,
    pub unmodeled_count: Option<u64>,
    pub listeners: Vec<String>,
    pub plan_type: Option<String>,
    pub email: Option<String>,
}

pub fn fetch_health(cfg: &CodexsConfig) -> Result<Health, String> {
    let value = admin_json(cfg, 350, "/health")?;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    let account = value.get("account");
    let listeners = value
        .get("listeners")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Ok(Health {
        version: text(&value, "version").unwrap_or_else(|| "?".to_string()),
        uptime_ms: number("uptime_ms").unwrap_or(0),
        routes: number("routes"),
        unmodeled_count: number("unmodeled_count"),
        listeners,
        plan_type: account.and_then(|acct| text(acct, "plan_type")),
        email: account.and_then(|acct| text(acct, "email")),
    })
}

// ---- 路径整理与未建模列表 ----

/// 把配置解析出的路径整理成可读形式（折叠 `.` 与 `..`，不访问磁盘）。
pub fn display_path(path: &Path) -> String {
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if matches!(parts.last(), Some(Component::Normal(_))) => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.into_iter().collect::<PathBuf>().display().to_string()
}

#[derive(Debug, Clone, Default)]
pub struct UnmodeledData {
    pub count: u64,
    pub items: Vec<LogEntry>,
}

pub fn fetch_unmodeled(cfg: &CodexsConfig) -> Result<UnmodeledData, String> {
    let value = admin_json(cfg, 800, "/unmodeled")?;
    let count = value.get("count").and_then(Value::as_u64).unwrap_or(0);
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(LogEntry::from_value).collect())
        .unwrap_or_default();
    Ok(UnmodeledData { count, items })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_json_roundtrips_and_rejects_empty_fields() {
        let account: Account = serde_json::from_str(
            r#"{"account_id":"a","user_id":"u","account_user_id":"au","email":"u@example.test","plan_type":"pro","structure":"personal","name":"Test"}"#,
        )
        .expect("应能构造测试账号");
        let text = account_json(&account).expect("应能序列化账号");
        assert!(text.ends_with('\n'));
        let parsed: Account = serde_json::from_str(&text).expect("应能解析回账号");
        assert_eq!(parsed, account);
        let mut empty = account.clone();
        empty.email = "  ".to_string();
        assert!(account_json(&empty).is_err());
    }
    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }
    fn write_test_cfg(dir: &Path) -> PathBuf {
        let text = "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"127.0.0.1:8787\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 3650\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"fake_services.json\"\nstatsig_snapshot = \"s.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n";
        let path = dir.join("codexs.toml");
        std::fs::write(&path, text).expect("应能写测试配置");
        path
    }
    #[test]
    fn provider_add_rename_remove_preserves_comments_and_default() {
        let src = "# 顶部注释\nmodel_provider = \"magpie\"\nmodel = \"m1\"\n\n# 提供方注释\n[model_providers.magpie]\nname = \"magpie\"\nbase_url = \"http://127.0.0.1:3425/v1\"\nwire_api = \"responses\"\nexperimental_bearer_token = \"t0\"\n\n[model_providers.magpie.http_headers]\nx-a = \"1\"\n";
        let list = load_providers(src).expect("应能解析提供方");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].auth, ProviderAuth::Token);
        assert_eq!(list[0].secret, "t0");
        assert_eq!(list[0].headers_text, "x-a: 1");
        let form = ProviderForm {
            id: "local".into(),
            base_url: "http://127.0.0.1:8080/v1".into(),
            auth: ProviderAuth::EnvKey,
            secret: "MY_KEY".into(),
            headers_text: "X-One: a\nX-Two: b".into(),
            request_max_retries: "4".into(),
            stream_max_retries: "5".into(),
            ..Default::default()
        };
        let added = apply_provider(src, &form, None).expect("应能新增提供方");
        let fresh =
            apply_provider("model = \"m\"\n", &form, None).expect("应能新建 model_providers");
        assert_eq!(load_providers(&fresh).expect("应能解析新建结果").len(), 1);
        assert!(added.contains("# 顶部注释") && added.contains("# 提供方注释"));
        let list2 = load_providers(&added).expect("应能再解析");
        assert_eq!(list2.len(), 2);
        let local = list2.iter().find(|p| p.id == "local").expect("应有 local");
        assert_eq!(local.auth, ProviderAuth::EnvKey);
        assert_eq!(local.request_max_retries, "4");
        assert_eq!(local.wire_api, "responses");
        assert_eq!(local.headers_text, "X-One: a\nX-Two: b");
        let mut renamed = list2
            .iter()
            .find(|p| p.id == "magpie")
            .cloned()
            .expect("应有 magpie");
        renamed.id = "magpie2".into();
        renamed.requires_openai_auth = true;
        renamed.secret.clear();
        renamed.headers_text.clear();
        let out = apply_provider(&added, &renamed, Some("magpie")).expect("应能改名");
        assert!(out.contains("# 提供方注释") && out.contains("model_provider = \"magpie2\""));
        let list3 = load_providers(&out).expect("应能解析改名结果");
        let renamed_saved = list3.iter().find(|p| p.id == "magpie2");
        assert!(renamed_saved.is_some_and(|p| p.requires_openai_auth));
        let removed = remove_provider(&out, "magpie2").expect("应能删除默认提供方");
        assert!(removed.contains("# 顶部注释") && removed.contains("model_provider = \"openai\""));
        let left = load_providers(&removed).expect("应能解析删除结果");
        assert!(left.iter().all(|p| p.id != "magpie2"));
        let mut bad = form.clone();
        bad.id = "bad.id".into();
        assert!(apply_provider(src, &bad, None).is_err());
        bad.id = "has space".into();
        assert!(apply_provider(src, &bad, None).is_err());
    }
    #[test]
    fn model_catalog_parses_and_models_top_roundtrips() {
        let dir = temp_dir("catalog");
        let home = dir.join("codex-home");
        std::fs::create_dir_all(&home).expect("应能建目录");
        let cat = r#"{"models":[{"slug":"a/1","display_name":"Model A","input_modalities":["text","image"]},{"slug":"b/2","modalities":{"input":["text"]}},{"display_name":"no slug"}]}"#;
        std::fs::write(home.join("magpie-models.json"), cat).expect("应能写目录文件");
        std::fs::write(
            home.join("config.toml"),
            "model = \"old\"\nmodel_catalog_json = \"magpie-models.json\"\n",
        )
        .expect("应能写配置");
        let cfg = CodexsConfig::load(&write_test_cfg(&dir)).expect("应能加载测试配置");
        let list = load_model_catalog(&cfg);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].display_name, "Model A");
        assert_eq!(
            list[0].input_modalities,
            vec!["text".to_string(), "image".to_string()]
        );
        assert_eq!(list[1].display_name, "b/2");
        assert_eq!(list[1].input_modalities, vec!["text".to_string()]);
        let src = "# c\nmodel = \"old\"\nmodel_provider = \"magpie\"\nopenai_base_url = \"x\"\n";
        let top = parse_models_top(src).expect("应能解析顶层模型");
        let mut edited = top.clone();
        edited.model = "new".into();
        edited.review_model = "rev".into();
        edited.openai_base_url = String::new();
        let out = apply_models_top(src, &top, &edited).expect("应能写回顶层模型");
        assert!(
            out.contains("# c")
                && out.contains("model = \"new\"")
                && out.contains("review_model = \"rev\"")
        );
        assert!(!out.contains("openai_base_url"));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn provider_roundtrip_keeps_openai_auth_with_token_and_headers() {
        let src = "# c\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\nexperimental_bearer_token = \"magpie\"\nrequires_openai_auth = true\n[model_providers.magpie.http_headers]\nx-openai-actor-authorization = \"magpie\"\n";
        let list = load_providers(src).expect("应能解析");
        let p = &list[0];
        assert_eq!(p.auth, ProviderAuth::Token);
        assert_eq!(p.secret, "magpie");
        assert!(p.requires_openai_auth);
        assert_eq!(p.headers_text, "x-openai-actor-authorization: magpie");
        let out = apply_provider(src, p, Some("magpie")).expect("应能保存");
        assert!(out.contains("# c"));
        assert!(out.contains("experimental_bearer_token = \"magpie\""));
        assert!(out.contains("requires_openai_auth = true"));
        assert!(out.contains("x-openai-actor-authorization = \"magpie\""));
    }
    #[test]
    fn provider_save_writes_openai_auth_only_when_set() {
        let src = "[model_providers.p]\nbase_url = \"http://x/v1\"\nexperimental_bearer_token = \"tok\"\n";
        let mut form = load_providers(src).expect("应能解析").remove(0);
        let only_token = apply_provider("", &form, None).expect("应能保存");
        assert!(only_token.contains("experimental_bearer_token = \"tok\""));
        assert!(!only_token.contains("requires_openai_auth"));
        form.secret.clear();
        form.requires_openai_auth = true;
        let only_openai = apply_provider("", &form, None).expect("应能保存");
        assert!(only_openai.contains("requires_openai_auth = true"));
        assert!(!only_openai.contains("experimental_bearer_token"));
        form.requires_openai_auth = false;
        assert_eq!(
            apply_provider("", &form, None),
            Err("密钥或环境变量名不能为空".into())
        );
    }
    #[test]
    fn codex_form_desktop_parses_bools_only_and_preserves_other_keys() {
        let source = "# top\n[desktop]\n# keep desktop comment\ncomposer-predictions-enabled = false\nlocaleOverride = \"zh-CN\"\nenabled-reasoning-efforts = [\"low\", \"high\"]\nusePointerCursors = false\n\n[desktop.appearanceDarkChromeTheme]\naccent = \"x\"\n";
        let form = parse_codex_form(source).expect("应能解析 Codex 配置");
        assert_eq!(
            form.desktop,
            vec![
                ("composer-predictions-enabled".to_string(), false),
                ("usePointerCursors".to_string(), false),
            ]
        );
        let mut edited = form.clone();
        edited.desktop[0].1 = true;
        edited.desktop[1].1 = true;
        edited
            .desktop
            .push(("composer-spell-check".to_string(), false));
        let output = apply_codex_form(source, &form, &edited).expect("应能写入 desktop 开关");
        for kept in ["# keep desktop comment", "localeOverride = \"zh-CN\""] {
            assert!(output.contains(kept), "应保留 {kept}；output={output}");
        }
        assert!(output.contains("enabled-reasoning-efforts = [\"low\", \"high\"]"));
        assert!(output.contains("[desktop.appearanceDarkChromeTheme]"));
        assert!(output.contains("accent = \"x\""));
        let reparsed = parse_codex_form(&output).expect("输出应可再次解析");
        let value = |key: &str| {
            reparsed
                .desktop
                .iter()
                .find(|(n, _)| n == key)
                .map(|(_, b)| *b)
        };
        assert_eq!(value("composer-predictions-enabled"), Some(true));
        assert_eq!(value("usePointerCursors"), Some(true));
        assert_eq!(value("composer-spell-check"), Some(false));
    }
    #[test]
    fn codex_form_desktop_colon_key_roundtrips() {
        // 含 `:` 的键由 toml_edit 自动加引号；实测 `browser-family-enabled:edge` 可解析并写回。
        let source = "[desktop]\n\"browser-family-enabled:edge\" = true\n";
        let form = parse_codex_form(source).expect("应能解析含冒号的键");
        assert_eq!(
            form.desktop,
            vec![("browser-family-enabled:edge".to_string(), true)]
        );
        let mut edited = form.clone();
        edited.desktop[0].1 = false;
        edited
            .desktop
            .push(("browser-family-enabled:chrome".to_string(), true));
        let output = apply_codex_form(source, &form, &edited).expect("应能写入含冒号的键");
        assert!(
            output.contains("\"browser-family-enabled:edge\""),
            "output={output}"
        );
        assert_eq!(
            parse_codex_form(&output)
                .expect("输出应是合法 TOML")
                .desktop,
            edited.desktop
        );
    }
    #[test]
    fn codex_form_features_removes_deleted_bool_keys_and_keeps_non_bool() {
        let source = "[features]\n# keep comment\nmemories = true\nother = true\nlabel = \"x\"\n";
        let form = parse_codex_form(source).expect("应能解析 Codex 配置");
        assert_eq!(
            form.features,
            vec![("memories".to_string(), true), ("other".to_string(), true)]
        );
        let mut edited = form.clone();
        edited.features.retain(|(name, _)| name != "other");
        edited.features.push(("fast_mode".to_string(), true));
        let output = apply_codex_form(source, &form, &edited).expect("应能删除功能开关");
        assert!(!output.contains("other"), "output={output}");
        assert!(output.contains("memories = true"));
        assert!(output.contains("fast_mode = true"));
        assert!(output.contains("label = \"x\""));
        assert!(output.contains("# keep comment"));
        let reparsed = parse_codex_form(&output).expect("输出应可再次解析");
        assert_eq!(reparsed.features.len(), 2);
        assert!(reparsed.features.contains(&("fast_mode".to_string(), true)));
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod auth_guard_tests;
