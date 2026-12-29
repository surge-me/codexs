//! 子命令实现与分发（见 `docs/architecture/contracts.md` §7）。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use codexs_core::account::Account;
use codexs_core::config::CodexsConfig;
use codexs_core::error::CodexsError;
use codexs_core::jwt;
use codexs_core::plan::PlanCatalog;
use codexs_core::routes::RouteManifest;
use codexs_core::statsig::StatsigSnapshot;
use codexs_core::user_settings::{UserSettings, parse_setting_value};
use serde_json::Value;

use crate::admin_client::AdminClient;
use crate::doctor;
use crate::files;
use crate::{
    AccountCmd, AuthCmd, Cli, Command, ContinuityCmd, CtlError, CtlResult, EnhanceCmd, FeatureCmd,
    HostsCmd, LogsArgs, SettingsCmd,
};

pub fn run(cli: Cli) -> CtlResult<u8> {
    match cli.command {
        Command::Doctor => cmd_doctor(cli.config.as_deref()),
        other => {
            let (config_path, cfg) = load_config(cli.config.as_deref())?;
            dispatch(&config_path, &cfg, other)
        }
    }
}

fn load_config(explicit: Option<&Path>) -> CtlResult<(PathBuf, CodexsConfig)> {
    if let Some(path) = explicit
        && !path.is_file()
    {
        return Err(CtlError::config(format!(
            "配置文件不存在：{}",
            path.display()
        )));
    }
    CodexsConfig::discover(explicit).map_err(|e| CtlError::config(e.to_string()))
}

fn dispatch(config_path: &Path, cfg: &CodexsConfig, command: Command) -> CtlResult<u8> {
    match command {
        Command::Status => cmd_status(config_path, cfg),
        Command::Doctor => Ok(doctor::run(config_path, cfg) as u8),
        Command::Server { cmd } => crate::server::cmd_server(config_path, cfg, cmd),
        Command::Logs(args) => cmd_logs(cfg, &args),
        Command::Admin { cmd } => crate::admin_client::cmd_admin(cfg, cmd),
        Command::Account { cmd } => cmd_account(cfg, cmd),
        Command::Auth { cmd } => cmd_auth(cfg, cmd),
        Command::Feature { cmd } => cmd_feature(cfg, cmd),
        Command::Settings { cmd } => cmd_settings(cfg, cmd),
        Command::Hosts { cmd } => cmd_hosts(cfg, cmd),
        Command::Cert { cmd } => crate::certificates::cmd_cert(cfg, cmd),
        Command::CodexConfig { cmd } => crate::mode_cmd::cmd_codex_config(cfg, cmd),
        Command::Threads { cmd } => crate::threads::cmd_threads(cfg, cmd),
        Command::Enhance { cmd } => cmd_enhance(cfg, cmd),
        Command::Mode { cmd } => crate::mode_cmd::cmd_mode(cfg, cmd),
        Command::Profile { cmd } => crate::mode_cmd::cmd_profile(cfg, cmd),
    }
}

fn cmd_enhance(cfg: &CodexsConfig, cmd: EnhanceCmd) -> CtlResult<u8> {
    let text = match cmd {
        EnhanceCmd::Status => crate::enhance::status(cfg),
        EnhanceCmd::Sync => crate::enhance::sync(cfg).map_err(CtlError::failed)?,
        EnhanceCmd::On => crate::enhance::set_enabled(cfg, true).map_err(CtlError::failed)?,
        EnhanceCmd::Off => crate::enhance::set_enabled(cfg, false).map_err(CtlError::failed)?,
        EnhanceCmd::Preview => crate::enhance::preview(cfg).map_err(CtlError::failed)?,
        EnhanceCmd::Continuity { cmd } => match cmd {
            ContinuityCmd::On => crate::enhance::continuity_on(cfg).map_err(CtlError::failed)?,
            ContinuityCmd::Off => crate::enhance::continuity_off(cfg).map_err(CtlError::failed)?,
        },
    };
    println!("{text}");
    Ok(0)
}

fn cmd_doctor(explicit: Option<&Path>) -> CtlResult<u8> {
    if let Some(path) = explicit
        && !path.is_file()
    {
        let msg = format!("配置文件不存在：{}", path.display());
        return Ok(doctor::run_config_failed(&msg) as u8);
    }
    match CodexsConfig::discover(explicit) {
        Ok((path, cfg)) => Ok(doctor::run(&path, &cfg) as u8),
        Err(e) => Ok(doctor::run_config_failed(&e.to_string()) as u8),
    }
}

// ---------------------------------------------------------------------------
// status
// ---------------------------------------------------------------------------

fn cmd_status(config_path: &Path, cfg: &CodexsConfig) -> CtlResult<u8> {
    println!("codexs {}", codexs_core::VERSION);
    println!("config: {}", config_path.display());
    let admin_addr = cfg.admin_addr()?;
    let client = AdminClient::new(admin_addr);
    let health = match client.get("/health") {
        Ok(resp) if resp.status == 200 => serde_json::from_str::<Value>(&resp.body).ok(),
        _ => None,
    };
    match &health {
        Some(v) => {
            let version = v.get("version").and_then(Value::as_str).unwrap_or("?");
            let uptime = v
                .get("uptime_ms")
                .and_then(Value::as_u64)
                .map(|u| u.to_string())
                .unwrap_or_else(|| "?".to_string());
            match crate::server::read_pid_file(config_path).ok() {
                Some(pid) => {
                    println!("server: running（pid {pid}，version {version}，uptime_ms {uptime}）")
                }
                None => println!("server: running（version {version}，uptime_ms {uptime}）"),
            }
            let unmodeled = v
                .get("unmodeled_count")
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".to_string());
            println!("unmodeled: {unmodeled}");
        }
        None => println!("server: stopped（admin {admin_addr} 不可达或 /health 异常）"),
    }
    match Account::load(&cfg.data.account) {
        Ok(acct) => println!(
            "account: {} <{}> account_id={}",
            acct.plan_type, acct.email, acct.account_id
        ),
        Err(e) => println!("account: 无法读取：{e}"),
    }
    match RouteManifest::load(&cfg.routes.manifest) {
        Ok(manifest) => println!(
            "routes: {}（manifest {}）",
            manifest.routes.len(),
            cfg.routes.manifest.display()
        ),
        Err(e) => println!("routes: 无法读取：{e}"),
    }
    match CodexsError::read_to_string(&files::expand_client_path(&cfg.client.hosts_file)) {
        Ok(text) => {
            let missing = files::missing_hosts_entries(&text);
            if missing.is_empty() {
                println!("hosts: ok");
            } else {
                println!("hosts: 缺少 {} 条", missing.len());
            }
        }
        Err(e) => println!("hosts: 无法读取：{e}"),
    }
    println!(
        "codex_home: {}",
        files::expand_client_path(&cfg.client.codex_home).display()
    );
    println!("log: {}", cfg.log.file.display());
    Ok(0)
}

// ---------------------------------------------------------------------------
// logs / admin
// ---------------------------------------------------------------------------

fn cmd_logs(cfg: &CodexsConfig, args: &LogsArgs) -> CtlResult<u8> {
    let text = CodexsError::read_to_string(&cfg.log.file)?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(args.n);
    for line in &lines[start..] {
        if args.json {
            println!("{line}");
        } else {
            println!("{}", files::format_log_line(line));
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// account / auth
// ---------------------------------------------------------------------------

fn cmd_account(cfg: &CodexsConfig, cmd: AccountCmd) -> CtlResult<u8> {
    let path = &cfg.data.account;
    match cmd {
        AccountCmd::Show => {
            let acct = Account::load(path)?;
            println!("account_id: {}", acct.account_id);
            println!("user_id: {}", acct.user_id);
            println!("account_user_id: {}", acct.account_user_id);
            println!("email: {}", acct.email);
            println!("plan_type: {}", acct.plan_type);
            println!("structure: {}", acct.structure);
            println!("name: {}", acct.name);
            Ok(0)
        }
        AccountCmd::Set {
            plan,
            email,
            name,
            user_id,
            account_id,
        } => {
            if plan.is_none()
                && email.is_none()
                && name.is_none()
                && user_id.is_none()
                && account_id.is_none()
            {
                return Err(CtlError::usage(
                    "account set 至少需要一个字段：--plan / --email / --name / --user-id / --account-id",
                ));
            }
            let original = Account::load(path)?;
            let mut acct = original.clone();
            let mut changed = Vec::new();
            if let Some(plan) = plan {
                let catalog = PlanCatalog::load(&cfg.plans.catalog)?;
                let spec = catalog.lookup(&plan)?;
                if acct.plan_type != spec.id {
                    changed.push(format!("plan_type: {} -> {}", acct.plan_type, spec.id));
                    acct.plan_type = spec.id.clone();
                }
            }
            if let Some(email) = email
                && acct.email != email
            {
                changed.push(format!("email: {} -> {email}", acct.email));
                acct.email = email;
            }
            if let Some(name) = name
                && acct.name != name
            {
                changed.push(format!("name: {} -> {name}", acct.name));
                acct.name = name;
            }
            if let Some(user_id) = user_id
                && acct.user_id != user_id
            {
                changed.push(format!("user_id: {} -> {user_id}", acct.user_id));
                acct.user_id = user_id;
            }
            if let Some(account_id) = account_id
                && acct.account_id != account_id
            {
                changed.push(format!("account_id: {} -> {account_id}", acct.account_id));
                acct.account_id = account_id;
            }
            acct.validate()?;
            if acct == original {
                println!("account: 无改动");
                return Ok(0);
            }
            let backup = files::backup_file(path)?;
            acct.save(path)?;
            for line in &changed {
                println!("{line}");
            }
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
    }
}

fn cmd_auth(cfg: &CodexsConfig, cmd: AuthCmd) -> CtlResult<u8> {
    match cmd {
        AuthCmd::Write { codex_home } => {
            let home = codex_home
                .map(|p| files::expand_client_path(&p))
                .unwrap_or_else(|| files::expand_client_path(&cfg.client.codex_home));
            crate::mode_cmd::reject_official_auth_target(cfg, &home)?;
            let acct = Account::load(&cfg.data.account)?;
            let text = build_auth_json(&acct, Utc::now());
            let path = home.join("auth.json");
            let backup = files::write_with_backup(&path, &text)?;
            println!("已写入 {}（{} 字节）", path.display(), text.len());
            println!("account_id: {}", acct.account_id);
            println!("plan_type: {}", acct.plan_type);
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
    }
}

/// 按旧 `write_fake_auth.py` 的字段形状构造 `auth.json` 文本。
pub fn build_auth_json(acct: &Account, now: DateTime<Utc>) -> String {
    let token = jwt::make_jwt_now(acct, now);
    let doc = serde_json::json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": Value::Null,
        "tokens": {
            "id_token": token.clone(),
            "access_token": token,
            "refresh_token": "fake-local-refresh-token-not-usable",
            "account_id": acct.account_id.as_str(),
        },
        "last_refresh": now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    });
    let mut text = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| doc.to_string());
    text.push('\n');
    text
}

// ---------------------------------------------------------------------------
// feature / settings
// ---------------------------------------------------------------------------

fn cmd_feature(cfg: &CodexsConfig, cmd: FeatureCmd) -> CtlResult<u8> {
    let path = &cfg.data.statsig_snapshot;
    match cmd {
        FeatureCmd::List { all } => {
            let snap = StatsigSnapshot::load(path)?;
            let gates = snap.all_gates();
            let mut shown = 0usize;
            for gate in &gates {
                if !all && !gate.value {
                    continue;
                }
                println!("{}\t{}", gate.id, gate.value);
                shown += 1;
            }
            let note = if all {
                ""
            } else {
                "（仅已启用；加 --all 显示全部）"
            };
            eprintln!("共 {} 条 gate，显示 {} 条{note}", gates.len(), shown);
            Ok(0)
        }
        FeatureCmd::Search { query, limit } => {
            let snap = StatsigSnapshot::load(path)?;
            let hits = snap.search(&query, limit);
            for gate in &hits {
                println!("{}\t{}", gate.id, gate.value);
            }
            let note = if hits.len() >= limit {
                format!("（达到上限 {limit}，可能已截断）")
            } else {
                String::new()
            };
            eprintln!("命中 {} 条{note}", hits.len());
            Ok(0)
        }
        FeatureCmd::Get { key } => {
            let snap = StatsigSnapshot::load(path)?;
            let info = snap.gate(&key)?;
            let name = snap
                .raw()
                .get("feature_gates")
                .and_then(Value::as_object)
                .and_then(|m| m.get(&info.id))
                .and_then(|g| g.get("name"))
                .and_then(Value::as_str);
            println!("id: {}", info.id);
            if let Some(name) = name {
                println!("name: {name}");
            }
            println!("value: {}", info.value);
            Ok(0)
        }
        FeatureCmd::Enable { key } => {
            set_feature(path, &key, true)?;
            Ok(0)
        }
        FeatureCmd::Disable { key } => {
            set_feature(path, &key, false)?;
            Ok(0)
        }
    }
}

fn set_feature(path: &Path, key: &str, value: bool) -> CtlResult<()> {
    let mut snap = StatsigSnapshot::load(path)?;
    let current = snap.gate(key)?;
    if current.value == value {
        println!("gate {}（{}）已为 {value}，无需改动", key, current.id);
        return Ok(());
    }
    let updated = snap.set_gate(key, value)?;
    let backup = files::backup_file(path)?;
    snap.save(path)?;
    println!(
        "gate {}（{}）：{} -> {value}",
        key, updated.id, current.value
    );
    if let Some(bak) = backup {
        println!("备份: {}", bak.display());
    }
    Ok(())
}

fn cmd_settings(cfg: &CodexsConfig, cmd: SettingsCmd) -> CtlResult<u8> {
    let path = &cfg.data.user_settings;
    match cmd {
        SettingsCmd::List => {
            let settings = UserSettings::load(path)?;
            for (key, value) in settings.as_map() {
                println!("{key} = {value}");
            }
            Ok(0)
        }
        SettingsCmd::Get { key } => {
            require_key(&key)?;
            let settings = UserSettings::load(path)?;
            match settings.get(&key) {
                Some(value) => {
                    println!("{value}");
                    Ok(0)
                }
                None => Err(CtlError::failed(format!("设置键不存在：{key}"))),
            }
        }
        SettingsCmd::Set { key, value } => {
            require_key(&key)?;
            let mut settings = UserSettings::load(path)?;
            let parsed = parse_setting_value(&value);
            if settings.get(&key) == Some(&parsed) {
                println!("{key} = {parsed}（未变化，无需写入）");
                return Ok(0);
            }
            settings.set(key.as_str(), parsed.clone());
            let backup = files::backup_file(path)?;
            settings.save(path)?;
            println!("{key} = {parsed}");
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
        SettingsCmd::Unset { key } => {
            require_key(&key)?;
            let mut settings = UserSettings::load(path)?;
            if !settings.unset(&key) {
                return Err(CtlError::failed(format!("设置键不存在：{key}")));
            }
            let backup = files::backup_file(path)?;
            settings.save(path)?;
            println!("已删除设置键：{key}");
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
    }
}

fn require_key(key: &str) -> CtlResult<()> {
    if key.trim().is_empty() {
        return Err(CtlError::usage("KEY 不能为空"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// hosts / cert（codex-config 见 mode_cmd.rs）
// ---------------------------------------------------------------------------

fn cmd_hosts(cfg: &CodexsConfig, cmd: HostsCmd) -> CtlResult<u8> {
    let expanded = files::expand_client_path(&cfg.client.hosts_file);
    let path = expanded.as_path();
    match cmd {
        HostsCmd::Check => {
            let text = CodexsError::read_to_string(path)?;
            let missing = files::missing_hosts_entries(&text);
            for entry in &files::REQUIRED_HOSTS {
                if missing.contains(entry) {
                    println!("[MISSING] {} {}", entry.ip, entry.host);
                } else {
                    println!("[OK] {} {}", entry.ip, entry.host);
                }
            }
            if missing.is_empty() {
                println!("hosts: 全部条目齐全");
                Ok(0)
            } else {
                println!(
                    "hosts: 缺少 {} 条（运行 codexs hosts ensure 补齐）",
                    missing.len()
                );
                Ok(1)
            }
        }
        HostsCmd::Ensure => {
            let text = if path.exists() {
                CodexsError::read_to_string(path)?
            } else {
                String::new()
            };
            let missing = files::missing_hosts_entries(&text);
            if missing.is_empty() {
                println!("hosts: 全部条目已存在，无需改动");
                return Ok(0);
            }
            let updated = files::append_missing_hosts(&text, &missing);
            let backup = files::backup_file(path).map_err(|e| {
                CtlError::failed(format!("备份 hosts 失败（需要管理员权限？）：{e}"))
            })?;
            CodexsError::write_atomic(path, &updated).map_err(|e| {
                CtlError::failed(format!("写入 hosts 失败（需要管理员权限？）：{e}"))
            })?;
            for entry in &missing {
                println!("已追加 {} {}", entry.ip, entry.host);
            }
            if let Some(bak) = backup {
                println!("备份: {}", bak.display());
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn setting_value_parsing_matches_core_contract() {
        assert_eq!(parse_setting_value("true"), json!(true));
        assert_eq!(parse_setting_value("false"), json!(false));
        assert_eq!(parse_setting_value("null"), Value::Null);
        assert_eq!(parse_setting_value("42"), json!(42));
        assert_eq!(parse_setting_value("3.5"), json!(3.5));
        assert_eq!(parse_setting_value("[1,2]"), json!([1, 2]));
        assert_eq!(parse_setting_value("{\"a\":1}"), json!({"a": 1}));
        assert_eq!(parse_setting_value("hello"), json!("hello"));
        // 负控：非法 JSON 数组不静默丢弃，按字符串处理。
        assert_eq!(parse_setting_value("[1,"), json!("[1,"));
    }

    #[test]
    fn auth_json_matches_legacy_shape() {
        let acct = Account {
            account_id: "acct-1".to_string(),
            user_id: "user-1".to_string(),
            account_user_id: "acct-1-user-1".to_string(),
            email: "u@example.test".to_string(),
            plan_type: "pro".to_string(),
            structure: "personal".to_string(),
            name: "Test".to_string(),
        };
        let now = DateTime::parse_from_rfc3339("2026-12-25T04:15:00Z")
            .expect("固定时间应可解析")
            .with_timezone(&Utc);
        let text = build_auth_json(&acct, now);
        let doc: Value = serde_json::from_str(&text).expect("auth.json 应是合法 JSON");
        assert_eq!(doc["auth_mode"], "chatgpt");
        assert!(doc["OPENAI_API_KEY"].is_null());
        assert_eq!(doc["last_refresh"], "2026-12-25T04:15:00Z");
        let tokens = &doc["tokens"];
        assert_eq!(
            tokens["refresh_token"],
            "fake-local-refresh-token-not-usable"
        );
        assert_eq!(tokens["account_id"], "acct-1");
        assert_eq!(tokens["id_token"], tokens["access_token"]);
        let claims = jwt::decode_claims(tokens["id_token"].as_str().expect("id_token 应为字符串"))
            .expect("JWT 应可解码");
        assert_eq!(jwt::claim_plan(&claims).as_deref(), Some("pro"));
        assert_eq!(jwt::claim_account_id(&claims).as_deref(), Some("acct-1"));
    }
}
