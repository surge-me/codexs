//! `codexs doctor`：环境体检。
//!
//! 检查项：配置可加载；hosts 条目；证书存在且未过期；server admin `/health`；
//! 账号档位 vs `auth.json` JWT 的 `chatgpt_plan_type` 一致；未建模请求计数；
//! 数据文件可解析；上游（Magpie/prediction）连通性；Codex `config.toml` 可解析。
//!
//! 有 FAIL ⇒ 退出码 1；全部 PASS/WARN ⇒ 0。纯判定函数单列，便于单元测试。

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant};

use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::error::CodexsError;
use codexs_core::jwt;
use codexs_core::statsig::StatsigSnapshot;
use codexs_core::user_settings::UserSettings;
use serde_json::Value;

use crate::admin_client::AdminClient;
use crate::files;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

fn check(name: &'static str, status: CheckStatus, detail: impl Into<String>) -> Check {
    Check {
        name,
        status,
        detail: detail.into(),
    }
}

/// 配置加载失败时的最小体检输出（其余检查项依赖配置，无法继续）。
pub fn run_config_failed(err: &str) -> i32 {
    println!("[FAIL] 配置可加载：{err}");
    println!("doctor: 0 PASS, 0 WARN, 1 FAIL");
    1
}

/// 执行全部检查并返回结果列表（CLI 与 codexs-ui 复用）。
pub fn collect(config_path: &Path, cfg: &CodexsConfig) -> Vec<Check> {
    let now = chrono::Utc::now().timestamp();
    let mut checks = Vec::new();
    checks.push(check(
        "配置可加载",
        CheckStatus::Pass,
        format!("{}", config_path.display()),
    ));
    checks.push(
        match CodexsError::read_to_string(&files::expand_client_path(&cfg.client.hosts_file)) {
            Ok(text) => {
                let (status, detail) = evaluate_hosts(&text);
                check("hosts 条目", status, detail)
            }
            Err(e) => check(
                "hosts 条目",
                CheckStatus::Fail,
                format!("读取 hosts 失败：{e}"),
            ),
        },
    );
    checks.push(check_certs(cfg, now));
    let (health_check, health_json) = check_admin_health(cfg);
    checks.push(health_check);
    checks.push(check_account_vs_auth(cfg));
    let unmodeled = health_json
        .as_ref()
        .and_then(|v| v.get("unmodeled_count"))
        .and_then(Value::as_u64);
    let (status, detail) = classify_unmodeled(unmodeled);
    checks.push(check("未建模请求计数", status, detail));
    checks.push(check_data_files(cfg));
    checks.push(check_upstreams(cfg));
    checks.push(check_codex_config(cfg));
    checks
}

/// 执行全部检查并打印；返回进程退出码（有 FAIL ⇒ 1，否则 0）。
pub fn run(config_path: &Path, cfg: &CodexsConfig) -> i32 {
    let checks = collect(config_path, cfg);
    let mut pass = 0usize;
    let mut warn = 0usize;
    let mut fail = 0usize;
    for item in &checks {
        println!("[{}] {}：{}", item.status.label(), item.name, item.detail);
        match item.status {
            CheckStatus::Pass => pass += 1,
            CheckStatus::Warn => warn += 1,
            CheckStatus::Fail => fail += 1,
        }
    }
    println!("doctor: {pass} PASS, {warn} WARN, {fail} FAIL");
    if fail > 0 { 1 } else { 0 }
}

fn check_certs(cfg: &CodexsConfig, now: i64) -> Check {
    let tls = &cfg.server.tls;
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    for (label, path) in [
        ("ca", &tls.ca_cert),
        ("chatgpt", &tls.chatgpt_cert),
        ("ab", &tls.ab_cert),
    ] {
        match files::inspect_cert(path) {
            Ok(info) => {
                let (status, detail) = evaluate_expiry(info.not_after, now);
                match status {
                    CheckStatus::Fail => {
                        problems.push(format!("{label} 证书 {} {detail}", path.display()));
                    }
                    CheckStatus::Warn => warnings.push(format!("{label} {detail}")),
                    CheckStatus::Pass => {}
                }
            }
            Err(e) => problems.push(format!("{label} 证书不可用：{e}")),
        }
    }
    for (label, path) in [
        ("ca", &tls.ca_key),
        ("chatgpt", &tls.chatgpt_key),
        ("ab", &tls.ab_key),
    ] {
        if !path.is_file() {
            problems.push(format!("{label} 私钥缺失：{}", path.display()));
        }
    }
    if !problems.is_empty() {
        check("证书文件", CheckStatus::Fail, problems.join("；"))
    } else if !warnings.is_empty() {
        check("证书文件", CheckStatus::Warn, warnings.join("；"))
    } else {
        check(
            "证书文件",
            CheckStatus::Pass,
            "CA/chatgpt/ab 证书存在、可解析且未过期，私钥齐全",
        )
    }
}

fn check_admin_health(cfg: &CodexsConfig) -> (Check, Option<Value>) {
    let addr = match cfg.admin_addr() {
        Ok(addr) => addr,
        Err(e) => {
            return (
                check(
                    "server admin /health",
                    CheckStatus::Fail,
                    format!("admin_listen 非法：{e}"),
                ),
                None,
            );
        }
    };
    let client = AdminClient::with_timeout(addr, Duration::from_secs(2));
    let resp = match client.get("/health") {
        Ok(resp) => resp,
        Err(e) => {
            return (
                check(
                    "server admin /health",
                    CheckStatus::Fail,
                    format!("不可达（{addr}）：{e}"),
                ),
                None,
            );
        }
    };
    if resp.status != 200 {
        return (
            check(
                "server admin /health",
                CheckStatus::Fail,
                format!("HTTP {}：{}", resp.status, resp.body.trim()),
            ),
            None,
        );
    }
    let json: Value = match serde_json::from_str(&resp.body) {
        Ok(v) => v,
        Err(e) => {
            return (
                check(
                    "server admin /health",
                    CheckStatus::Fail,
                    format!("响应不是合法 JSON：{e}"),
                ),
                None,
            );
        }
    };
    if json.get("ok").and_then(Value::as_bool) != Some(true) {
        return (
            check(
                "server admin /health",
                CheckStatus::Fail,
                format!("ok 字段不是 true：{}", resp.body.trim()),
            ),
            Some(json),
        );
    }
    let version = json.get("version").and_then(Value::as_str).unwrap_or("?");
    let uptime = json
        .get("uptime_ms")
        .and_then(Value::as_u64)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "?".to_string());
    (
        check(
            "server admin /health",
            CheckStatus::Pass,
            format!("{addr} ok，version={version}，uptime_ms={uptime}"),
        ),
        Some(json),
    )
}

fn check_account_vs_auth(cfg: &CodexsConfig) -> Check {
    let account = match Account::load(&cfg.data.account) {
        Ok(a) => a,
        Err(e) => {
            return check(
                "账号档位 vs auth.json",
                CheckStatus::Fail,
                format!("账号档案读取失败：{e}"),
            );
        }
    };
    let auth_path = files::expand_client_path(&cfg.client.codex_home).join("auth.json");
    let text = match CodexsError::read_to_string(&auth_path) {
        Ok(t) => t,
        Err(e) => {
            return check(
                "账号档位 vs auth.json",
                CheckStatus::Fail,
                format!("读取 auth.json 失败：{e}"),
            );
        }
    };
    let auth_plan = match plan_from_auth_json(&text) {
        Ok(p) => p,
        Err(e) => {
            return check(
                "账号档位 vs auth.json",
                CheckStatus::Fail,
                format!("auth.json 解析失败：{e}"),
            );
        }
    };
    let (status, detail) = evaluate_plan_consistency(&account.plan_type, Some(&auth_plan));
    check("账号档位 vs auth.json", status, detail)
}

/// 状态文件（存在则必须可解析为 JSON；缺失不算错）。前 5 个来自 TASK-203；
/// 后 6 个为 TASK-205/208 新增，TASK-212 低-2 纳入校验。
const OPTIONAL_STATE_FILES: [&str; 11] = [
    "fake_personalization.json",
    "fake_cloud_prefs.json",
    "fake_notifications.json",
    "fake_plugins.json",
    "fake_user_rules.json",
    "fake_automations.json",
    "fake_pins.json",
    "fake_record.json",
    "fake_skill_state.json",
    "fake_browser_settings.json",
    "fake_automation_runs.json",
];

fn check_data_files(cfg: &CodexsConfig) -> Check {
    let mut problems = Vec::new();
    if let Err(e) = Account::load(&cfg.data.account) {
        problems.push(format!("account：{e}"));
    }
    if let Err(e) = UserSettings::load(&cfg.data.user_settings) {
        problems.push(format!("user_settings：{e}"));
    }
    match CodexsError::read_to_string(&cfg.data.services) {
        Ok(text) => {
            if let Err(e) = serde_json::from_str::<Value>(&text) {
                problems.push(format!("services（{}）：{e}", cfg.data.services.display()));
            }
        }
        Err(e) => problems.push(format!("services：{e}")),
    }
    if let Err(e) = StatsigSnapshot::load(&cfg.data.statsig_snapshot) {
        problems.push(format!("statsig_snapshot：{e}"));
    }
    for name in OPTIONAL_STATE_FILES {
        let path = cfg.data.dir.join(name);
        if path.is_file() {
            match CodexsError::read_to_string(&path) {
                Ok(text) => {
                    if let Err(e) = serde_json::from_str::<Value>(&text) {
                        problems.push(format!("{name}（{}）：{e}", path.display()));
                    }
                }
                Err(e) => problems.push(format!("{name}：{e}")),
            }
        }
    }
    if problems.is_empty() {
        check(
            "数据文件可解析",
            CheckStatus::Pass,
            "account / user_settings / services / statsig_snapshot 与状态文件（存在则解析）均可解析",
        )
    } else {
        check("数据文件可解析", CheckStatus::Fail, problems.join("；"))
    }
}

/// 上游 TCP 探测超时：每个上游最多 800ms。
const UPSTREAM_PROBE_TIMEOUT: Duration = Duration::from_millis(800);

/// 需要探测的上游块与不可达后果说明。
const UPSTREAM_SPECS: [(&str, &str); 2] = [
    ("magpie", "模型列表/预测转发会 500/502"),
    ("prediction", "输入框预测转发会 502"),
];

/// 探测 `fake_services.json` 中 `magpie` 与 `prediction` 的 `base_url` 连通性。
fn check_upstreams(cfg: &CodexsConfig) -> Check {
    let text = match CodexsError::read_to_string(&cfg.data.services) {
        Ok(text) => text,
        Err(e) => {
            return check(
                "上游连通性",
                CheckStatus::Warn,
                format!("services（{}）读取失败：{e}", cfg.data.services.display()),
            );
        }
    };
    let services: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(e) => {
            return check(
                "上游连通性",
                CheckStatus::Warn,
                format!("services（{}）解析失败：{e}", cfg.data.services.display()),
            );
        }
    };
    evaluate_upstreams(&services, UPSTREAM_PROBE_TIMEOUT)
}

/// 按 `services` JSON 探测上游：未配置跳过；全部可达 PASS；任一不可达或解析失败 WARN。
pub fn evaluate_upstreams(services: &Value, timeout: Duration) -> Check {
    let mut ok_notes = Vec::new();
    let mut problems = Vec::new();
    for (name, impact) in UPSTREAM_SPECS {
        let raw_value = services.get(name).and_then(|block| block.get("base_url"));
        let raw = match raw_value {
            None | Some(Value::Null) => "",
            Some(Value::String(text)) => text.trim(),
            Some(other) => {
                problems.push(format!("{name} base_url 无法解析（{other}）：不是字符串"));
                continue;
            }
        };
        if raw.is_empty() {
            ok_notes.push(format!("{name}：未配置"));
            continue;
        }
        let shown = redact_url(raw);
        match parse_host_port(raw) {
            Ok((host, port)) => {
                if probe_tcp(&host, port, timeout) {
                    ok_notes.push(format!("{name} {shown} 可达"));
                } else {
                    problems.push(format!(
                        "{name} {shown} 不可达：{impact}；请启动 Magpie 或改 fake_services.json"
                    ));
                }
            }
            Err(reason) => {
                problems.push(format!("{name} base_url 无法解析（{shown}）：{reason}"));
            }
        }
    }
    if problems.is_empty() {
        check("上游连通性", CheckStatus::Pass, ok_notes.join("；"))
    } else {
        let mut parts = problems;
        parts.extend(ok_notes);
        check("上游连通性", CheckStatus::Warn, parts.join("；"))
    }
}

/// 展示用：去掉 URL 中的 `userinfo@`（避免把内嵌凭据打到终端或诊断页）。
pub fn redact_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some(scheme_end) = trimmed.find("://") else {
        return trimmed.to_string();
    };
    let rest = &trimmed[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return trimmed.to_string();
    };
    format!("{}{}", &trimmed[..scheme_end + 3], &rest[at + 1..])
}

/// 解析 `http://`/`https://` 地址的 `host` 与端口（默认 80/443）。
pub fn parse_host_port(raw: &str) -> Result<(String, u16), String> {
    let trimmed = raw.trim();
    let (after_scheme, default_port) = if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        (&trimmed[7..], 80u16)
    } else if trimmed
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        (&trimmed[8..], 443u16)
    } else {
        return Err("仅支持 http:// 或 https:// 地址".to_string());
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    if authority.is_empty() {
        return Err("缺少主机".to_string());
    }
    if let Some(stripped) = authority.strip_prefix('[') {
        let (host, rest) = stripped
            .split_once(']')
            .ok_or_else(|| "IPv6 地址缺少 ]".to_string())?;
        if host.is_empty() {
            return Err("缺少主机".to_string());
        }
        let port = if rest.is_empty() {
            default_port
        } else if let Some(port_text) = rest.strip_prefix(':') {
            parse_port(port_text)?
        } else {
            return Err("主机后有多余字符".to_string());
        };
        return Ok((host.to_string(), port));
    }
    if let Some((host, port_text)) = authority.rsplit_once(':') {
        if host.is_empty() {
            return Err("缺少主机".to_string());
        }
        if host.contains(':') {
            return Err("IPv6 地址需用 [] 包裹".to_string());
        }
        return Ok((host.to_string(), parse_port(port_text)?));
    }
    Ok((authority.to_string(), default_port))
}

fn parse_port(text: &str) -> Result<u16, String> {
    let port: u16 = text.parse().map_err(|_| format!("端口非法：{text}"))?;
    if port == 0 {
        return Err("端口不能为 0".to_string());
    }
    Ok(port)
}

fn probe_tcp(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    let addrs: Vec<SocketAddr> = addrs.collect();
    if addrs.is_empty() {
        return false;
    }
    let deadline = Instant::now() + timeout;
    for (index, addr) in addrs.iter().enumerate() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        // 剩余地址平分剩余预算（至少 1ms），避免排在前面的地址（如 ::1）耗尽整个超时。
        let left = (addrs.len() - index) as u32;
        let share = (remaining / left)
            .max(Duration::from_millis(1))
            .min(remaining);
        if TcpStream::connect_timeout(addr, share).is_ok() {
            return true;
        }
    }
    false
}

fn check_codex_config(cfg: &CodexsConfig) -> Check {
    let path = files::expand_client_path(&cfg.client.codex_home).join("config.toml");
    if !path.is_file() {
        return check(
            "Codex config.toml",
            CheckStatus::Warn,
            format!("不存在，跳过：{}", path.display()),
        );
    }
    match CodexsError::read_to_string(&path) {
        Ok(text) => match parse_codex_config(&text) {
            Ok(()) => check(
                "Codex config.toml",
                CheckStatus::Pass,
                format!("{} 可解析", path.display()),
            ),
            Err(e) => check(
                "Codex config.toml",
                CheckStatus::Fail,
                format!("{} 解析失败：{e}", path.display()),
            ),
        },
        Err(e) => check(
            "Codex config.toml",
            CheckStatus::Fail,
            format!("读取失败：{e}"),
        ),
    }
}

/// 账号档位与 `auth.json` JWT 的 `chatgpt_plan_type` 是否一致。
pub fn evaluate_plan_consistency(
    account_plan: &str,
    auth_plan: Option<&str>,
) -> (CheckStatus, String) {
    match auth_plan {
        None => (
            CheckStatus::Fail,
            "auth.json JWT 中缺少 chatgpt_plan_type".to_string(),
        ),
        Some(plan) if plan.trim() == account_plan.trim() => {
            (CheckStatus::Pass, format!("一致：{}", account_plan.trim()))
        }
        Some(plan) => (
            CheckStatus::Fail,
            format!(
                "不一致：account={}，auth.json JWT={}",
                account_plan.trim(),
                plan.trim()
            ),
        ),
    }
}

/// 证书有效期判定：已过期 FAIL；剩余不足 30 天 WARN；否则 PASS。
pub fn evaluate_expiry(not_after_ts: i64, now_ts: i64) -> (CheckStatus, String) {
    let remaining = not_after_ts - now_ts;
    let date = files::format_unix_ts(not_after_ts);
    if remaining <= 0 {
        return (CheckStatus::Fail, format!("已过期（到期 {date}）"));
    }
    let days = remaining / 86_400;
    if days < 30 {
        (
            CheckStatus::Warn,
            format!("即将到期（剩余 {days} 天，到期 {date}）"),
        )
    } else {
        (
            CheckStatus::Pass,
            format!("有效（剩余 {days} 天，到期 {date}）"),
        )
    }
}

/// 未建模请求计数判定：0 PASS；大于 0 或读不到 WARN。
pub fn classify_unmodeled(count: Option<u64>) -> (CheckStatus, String) {
    match count {
        None => (
            CheckStatus::Warn,
            "无法读取未建模计数（admin 不可达或 /health 缺字段）".to_string(),
        ),
        Some(0) => (CheckStatus::Pass, "未建模请求计数：0".to_string()),
        Some(n) => (
            CheckStatus::Warn,
            format!("未建模请求计数：{n}（存在未建模请求，检查 routes.toml）"),
        ),
    }
}

/// 解析 Codex `config.toml` 文本。
pub fn parse_codex_config(text: &str) -> Result<(), String> {
    toml::from_str::<toml::Value>(text)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 从 `auth.json` 文本取 JWT 载荷中的 `chatgpt_plan_type`。
pub fn plan_from_auth_json(text: &str) -> Result<String, String> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| format!("auth.json 不是合法 JSON：{e}"))?;
    let tokens = doc
        .get("tokens")
        .ok_or_else(|| "auth.json 缺 tokens 对象".to_string())?;
    let token = tokens
        .get("id_token")
        .and_then(Value::as_str)
        .or_else(|| tokens.get("access_token").and_then(Value::as_str))
        .ok_or_else(|| "auth.json 的 tokens 缺 id_token/access_token".to_string())?;
    let claims = jwt::decode_claims(token).map_err(|e| format!("JWT 解码失败：{e}"))?;
    jwt::claim_plan(&claims).ok_or_else(|| "JWT 载荷缺 chatgpt_plan_type".to_string())
}

/// hosts 文本是否包含全部必需条目。
pub fn evaluate_hosts(content: &str) -> (CheckStatus, String) {
    let missing = files::missing_hosts_entries(content);
    if missing.is_empty() {
        (CheckStatus::Pass, "3 条必需条目齐全".to_string())
    } else {
        let list = missing
            .iter()
            .map(|e| format!("{} {}", e.ip, e.host))
            .collect::<Vec<_>>()
            .join("，");
        (
            CheckStatus::Fail,
            format!("缺少 {} 条：{list}", missing.len()),
        )
    }
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;
