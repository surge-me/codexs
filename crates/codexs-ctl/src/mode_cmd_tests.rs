//! mode / profile / codex-config / auth write 凭据隔离单测：
//! 全部使用 `std::env::temp_dir()` 下的唯一临时目录，不触碰真实 `data/` 与 `~/.codex`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Parser;
use codexs_core::config::CodexsConfig;
use codexs_core::mode::{self, Mode, ModeRead};

use crate::mode_cmd;
use crate::mode_cmd::{DEFAULT_REASON, ModeStatus, OFFICIAL_CONFIG_TEMPLATE, ProfileEnsure};
use crate::{AuthCmd, Cli, CodexConfigCmd, Command, ModeCmd, ProfileCmd, ProfileName};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "codexs-ctl-mode-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("应能创建临时目录");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FULL_HOSTS: &str =
    "127.0.0.1 ab.chatgpt.com\n127.0.0.2 chatgpt.com\n127.0.0.2 auth.openai.com\n";

fn config_text(official_home: Option<&str>) -> String {
    let official_line = official_home
        .map(|p| format!("official_codex_home = \"{p}\"\n"))
        .unwrap_or_default();
    format!(
        "[server]\n\
         chatgpt_listen = \"127.0.0.2:18443\"\n\
         ab_listen = \"127.0.0.1:18443\"\n\
         admin_listen = \"127.0.0.1:18787\"\n\
         [server.tls]\n\
         ca_cert = \"ca.crt\"\n\
         ca_key = \"ca.key\"\n\
         chatgpt_cert = \"b.crt\"\n\
         chatgpt_key = \"b.key\"\n\
         ab_cert = \"s.crt\"\n\
         ab_key = \"s.key\"\n\
         chatgpt_san = [\"chatgpt.com\"]\n\
         ab_san = [\"ab.chatgpt.com\"]\n\
         validity_days = 1\n\
         [data]\n\
         dir = \"data\"\n\
         account = \"a.json\"\n\
         user_settings = \"u.json\"\n\
         services = \"s.json\"\n\
         statsig_snapshot = \"snap.json\"\n\
         [routes]\n\
         manifest = \"routes.toml\"\n\
         responses_dir = \"responses\"\n\
         [plans]\n\
         catalog = \"plans.toml\"\n\
         [unmodeled]\n\
         mode = \"error\"\n\
         status = 404\n\
         [log]\n\
         file = \"server.jsonl\"\n\
         level = \"info\"\n\
         [client]\n\
         codex_home = \"codex-home\"\n\
         hosts_file = \"hosts\"\n\
         {official_line}"
    )
}

fn account_json() -> String {
    serde_json::json!({
        "account_id": "acc-0001",
        "user_id": "user-0001",
        "account_user_id": "acc-user-0001",
        "email": "dev@example.test",
        "plan_type": "pro",
        "structure": "personal",
        "name": "Dev"
    })
    .to_string()
}

fn setup_with(
    tag: &str,
    hosts: &str,
    official_home: Option<&str>,
) -> (TempDir, PathBuf, CodexsConfig) {
    let dir = TempDir::new(tag);
    let config_path = dir.path().join("codexs.toml");
    fs::write(&config_path, config_text(official_home)).expect("应能写入临时配置");
    fs::create_dir_all(dir.path().join("data")).expect("应能创建 data 目录");
    fs::create_dir_all(dir.path().join("codex-home")).expect("应能创建 local codex_home");
    fs::write(dir.path().join("hosts"), hosts).expect("应能写入 hosts 夹具");
    fs::write(dir.path().join("data/a.json"), account_json()).expect("应能写入账号夹具");
    let cfg = CodexsConfig::load(&config_path).expect("应能加载临时配置");
    (dir, config_path, cfg)
}

fn setup(tag: &str) -> (TempDir, PathBuf, CodexsConfig) {
    setup_with(tag, FULL_HOSTS, None)
}

fn backups_in(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.bak-");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .map(|name| name.to_string_lossy().starts_with(&prefix))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

fn official_dir(cfg: &CodexsConfig) -> PathBuf {
    mode_cmd::profile_dir(cfg, ProfileName::Official)
}

#[test]
fn mode_show_missing_is_local_default() {
    let (_dir, _config, cfg) = setup("show-missing");
    let status = mode_cmd::mode_status(&cfg.data.dir);
    assert!(matches!(status, ModeStatus::Missing { .. }), "{status:?}");
    let text = mode_cmd::render_mode_show(&status);
    assert!(text.contains("local（默认）"), "{text}");
    assert!(text.contains("（缺失）"), "{text}");
    assert_eq!(
        mode_cmd::cmd_mode(&cfg, ModeCmd::Show).expect("缺失应成功退出"),
        0
    );
}

#[test]
fn mode_show_valid_prints_marker_fields() {
    let (_dir, _config, cfg) = setup("show-valid");
    let file =
        mode::set_mode(&cfg.data.dir, Mode::Official, "ui", "manual").expect("应能写 marker");
    let status = mode_cmd::mode_status(&cfg.data.dir);
    match &status {
        ModeStatus::Valid { file: got, path } => {
            assert_eq!(got, &file);
            assert_eq!(path, &mode::mode_path(&cfg.data.dir));
        }
        other => panic!("应为 Valid：{other:?}"),
    }
    let text = mode_cmd::render_mode_show(&status);
    assert!(text.contains("mode: official"), "{text}");
    assert!(text.contains("epoch: 1"), "{text}");
    assert!(text.contains("updated_by: ui"), "{text}");
    assert!(text.contains("reason: manual"), "{text}");
    assert_eq!(
        mode_cmd::cmd_mode(&cfg, ModeCmd::Show).expect("有效 marker 应成功"),
        0
    );
}

#[test]
fn mode_show_invalid_reports_path_and_reason_nonzero() {
    let (_dir, _config, cfg) = setup("show-invalid");
    let path = mode::mode_path(&cfg.data.dir);
    fs::write(&path, "{broken").expect("应能写入损坏 marker");
    let status = mode_cmd::mode_status(&cfg.data.dir);
    assert!(matches!(status, ModeStatus::Invalid { .. }), "{status:?}");
    let rendered = mode_cmd::render_mode_show(&status);
    assert!(rendered.contains(&path.display().to_string()), "{rendered}");
    assert!(rendered.contains("parse"), "{rendered}");
    let err = mode_cmd::cmd_mode(&cfg, ModeCmd::Show).expect_err("非法 marker 应非零退出");
    assert_eq!(err.exit_code(), 1);
    let msg = err.to_string();
    assert!(msg.contains(&path.display().to_string()), "{msg}");
    assert!(msg.contains("parse"), "{msg}");
}

#[test]
fn mode_set_writes_marker_increments_epoch_and_keeps_backup() {
    let (_dir, _config, cfg) = setup("set-epoch");
    let first =
        mode_cmd::set_mode_from_cli(&cfg, ProfileName::Local, Some("one")).expect("首次切换应成功");
    assert_eq!(first.file.mode, Mode::Local);
    assert_eq!(first.file.epoch, 1);
    assert_eq!(first.file.updated_by, "cli");
    assert_eq!(first.file.reason, "one");
    assert!(!first.profile.dir_created, "local 目录已存在");

    let old_text = fs::read_to_string(mode::mode_path(&cfg.data.dir)).expect("应能读 marker");
    let second =
        mode_cmd::set_mode_from_cli(&cfg, ProfileName::Official, None).expect("第二次切换应成功");
    assert_eq!(second.file.mode, Mode::Official);
    assert_eq!(second.file.epoch, 2);
    assert_eq!(second.file.reason, DEFAULT_REASON);
    assert!(second.profile.dir_created, "official 目录应新建");
    assert!(second.profile.config_created, "official 模板应新建");
    assert_eq!(
        fs::read_to_string(&second.profile.config_path).expect("应能读模板"),
        OFFICIAL_CONFIG_TEMPLATE
    );

    match mode::read_mode(&cfg.data.dir) {
        ModeRead::Valid(file) => assert_eq!(file, second.file),
        other => panic!("marker 应有效：{other:?}"),
    }
    let backups = backups_in(&cfg.data.dir, "mode.json");
    assert_eq!(
        backups.len(),
        1,
        "覆盖旧 marker 应生成 1 份备份：{backups:?}"
    );
    assert_eq!(
        fs::read_to_string(&backups[0]).expect("应能读备份"),
        old_text
    );

    assert_eq!(
        mode_cmd::cmd_mode(
            &cfg,
            ModeCmd::Set {
                mode: ProfileName::Local,
                reason: Some("back".to_string()),
            },
        )
        .expect("cmd_mode set 应成功"),
        0
    );
    match mode::read_mode(&cfg.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Local);
            assert_eq!(file.epoch, 3);
            assert_eq!(file.reason, "back");
        }
        other => panic!("marker 应有效：{other:?}"),
    }
}

#[test]
fn mode_set_hosts_missing_aborts_without_writing() {
    let hosts_partial = "127.0.0.1 ab.chatgpt.com\n";
    let (dir, _config, cfg) = setup_with("set-hosts", hosts_partial, None);
    let hosts_path = dir.path().join("hosts");
    let before = fs::read(&hosts_path).expect("应能读 hosts 夹具");
    let err = mode_cmd::set_mode_from_cli(&cfg, ProfileName::Official, None)
        .expect_err("hosts 缺失应中止");
    assert_eq!(err.exit_code(), 1);
    let msg = err.to_string();
    assert!(msg.contains("hosts 缺少 2 条"), "{msg}");
    assert!(msg.contains("codexs hosts ensure"), "{msg}");
    assert!(msg.contains("127.0.0.2 chatgpt.com"), "{msg}");
    assert!(msg.contains("127.0.0.2 auth.openai.com"), "{msg}");
    assert!(!mode::mode_path(&cfg.data.dir).exists(), "不应写 marker");
    assert!(!official_dir(&cfg).exists(), "不应创建 official 目录");
    assert_eq!(
        fs::read(&hosts_path).expect("应能读 hosts"),
        before,
        "hosts 应只读"
    );
}

#[test]
fn profile_ensure_official_creates_template_and_never_overwrites() {
    let (_dir, _config, cfg) = setup("profile-ensure");
    let first: ProfileEnsure =
        mode_cmd::ensure_profile(&cfg, ProfileName::Official).expect("首次 ensure 应成功");
    assert!(first.dir_created);
    assert!(first.config_created);
    assert_eq!(first.dir, official_dir(&cfg));
    assert_eq!(first.config_path, official_dir(&cfg).join("config.toml"));
    let template = fs::read_to_string(&first.config_path).expect("应能读模板");
    assert_eq!(template, OFFICIAL_CONFIG_TEMPLATE);
    assert!(!template.contains("openai_base_url"));
    assert!(!template.contains("[model_providers"));
    assert!(!template.to_lowercase().contains("magpie"));

    let custom = "model_provider = \"openai\"\n# keep me\n";
    fs::write(&first.config_path, custom).expect("应能改写模板作夹具");
    let second = mode_cmd::ensure_profile(&cfg, ProfileName::Official).expect("再次 ensure 应成功");
    assert!(!second.dir_created, "目录已存在不应重复创建");
    assert!(!second.config_created, "已存在 config.toml 不应覆盖");
    assert_eq!(
        fs::read_to_string(&first.config_path).expect("应能读 config"),
        custom
    );

    assert_eq!(
        mode_cmd::cmd_profile(
            &cfg,
            ProfileCmd::Ensure {
                profile: ProfileName::Official,
            },
        )
        .expect("profile ensure official 应幂等"),
        0
    );
    let err = mode_cmd::cmd_profile(
        &cfg,
        ProfileCmd::Ensure {
            profile: ProfileName::Local,
        },
    )
    .expect_err("profile ensure local 应拒绝");
    assert_eq!(err.exit_code(), 2);
}

#[test]
fn mode_set_official_keeps_existing_config_toml() {
    let (_dir, _config, cfg) = setup("set-official-existing");
    let dir = official_dir(&cfg);
    fs::create_dir_all(&dir).expect("应能创建 official 目录");
    let config_path = dir.join("config.toml");
    let existing = "model_provider = \"magpie\"\n# user-owned\n";
    fs::write(&config_path, existing).expect("应能写入已有 config.toml");

    let outcome =
        mode_cmd::set_mode_from_cli(&cfg, ProfileName::Official, None).expect("切换应成功");
    assert!(!outcome.profile.dir_created);
    assert!(!outcome.profile.config_created);
    assert_eq!(
        fs::read_to_string(&config_path).expect("应能读 config.toml"),
        existing
    );
    assert_eq!(outcome.file.mode, Mode::Official);
}

#[test]
fn mode_set_invalid_old_marker_refuses_overwrite() {
    let (_dir, _config, cfg) = setup("set-invalid-old");
    let path = mode::mode_path(&cfg.data.dir);
    let corrupt = "{broken";
    fs::write(&path, corrupt).expect("应能写入损坏 marker");
    let err = mode_cmd::set_mode_from_cli(&cfg, ProfileName::Official, Some("x"))
        .expect_err("非法旧 marker 应拒绝覆盖");
    assert_eq!(err.exit_code(), 1);
    let msg = err.to_string();
    assert!(msg.contains("非法"), "{msg}");
    assert_eq!(fs::read_to_string(&path).expect("应能读 marker"), corrupt);
    assert!(
        backups_in(&cfg.data.dir, "mode.json").is_empty(),
        "拒绝覆盖时不应生成备份"
    );
}

#[test]
fn mode_set_reason_too_long_is_usage_error_without_side_effects() {
    let (_dir, _config, cfg) = setup("set-reason");
    let long = "x".repeat(121);
    let err = mode_cmd::set_mode_from_cli(&cfg, ProfileName::Official, Some(&long))
        .expect_err("超长 reason 应拒绝");
    assert_eq!(err.exit_code(), 2);
    assert!(!mode::mode_path(&cfg.data.dir).exists());
    assert!(!official_dir(&cfg).exists());
}

#[test]
fn auth_write_rejects_official_target_and_writes_nothing() {
    let (dir, config_path, cfg) = setup("auth-official");
    let official = official_dir(&cfg);
    let _ = mode_cmd::ensure_profile(&cfg, ProfileName::Official).expect("应能建 official 目录");
    let nested = official.join("nested");
    let dotdot = official.join("..").join("codex-home-official");

    for target in [
        official.clone(),
        nested.clone(),
        dotdot.clone(),
        official.join("sub").join("deep"),
    ] {
        let err = mode_cmd::reject_official_auth_target(&cfg, &target)
            .expect_err("official 目标应被拒绝");
        assert_eq!(err.exit_code(), 1);
        let msg = err.to_string();
        assert!(msg.contains("拒绝写入 auth.json"), "{msg}");
        assert!(msg.contains("official profile"), "{msg}");
    }

    for target in [official.clone(), nested.clone(), dotdot.clone()] {
        let res = crate::commands::run(Cli {
            config: Some(config_path.clone()),
            command: Command::Auth {
                cmd: AuthCmd::Write {
                    codex_home: Some(target),
                },
            },
        });
        assert!(res.is_err(), "显式指向 official 应非零退出");
        assert!(
            !official.join("auth.json").exists(),
            "official/auth.json 不应被写"
        );
        assert!(!nested.exists(), "拒绝时不应创建目标子目录");
    }

    // 缺省 local 行为不变：写 <codex_home>/auth.json。
    let res = crate::commands::run(Cli {
        config: Some(config_path.clone()),
        command: Command::Auth {
            cmd: AuthCmd::Write { codex_home: None },
        },
    })
    .expect("local 缺省写 auth.json 应成功");
    assert_eq!(res, 0);
    let local_auth = dir.path().join("codex-home/auth.json");
    let text = fs::read_to_string(&local_auth).expect("应能读 local auth.json");
    assert!(text.contains("fake-local-refresh-token-not-usable"));
    assert!(!official.join("auth.json").exists());

    // 负向对照：仅前缀相同的兄弟目录（codex-home-official2）不是 official，应允许写。
    let sibling = dir.path().join("codex-home-official2");
    let res = crate::commands::run(Cli {
        config: Some(config_path.clone()),
        command: Command::Auth {
            cmd: AuthCmd::Write {
                codex_home: Some(sibling.clone()),
            },
        },
    })
    .expect("兄弟目录不应被误判为 official");
    assert_eq!(res, 0);
    assert!(sibling.join("auth.json").is_file());
}

#[test]
fn auth_write_guard_honors_configured_official_codex_home() {
    let (_dir, _config, cfg) =
        setup_with("auth-custom-official", FULL_HOSTS, Some("custom-official"));
    let custom = mode_cmd::profile_dir(&cfg, ProfileName::Official);
    assert!(custom.ends_with("custom-official"), "{}", custom.display());
    assert!(mode_cmd::reject_official_auth_target(&cfg, &custom.join("child")).is_err());
    assert!(mode_cmd::reject_official_auth_target(&cfg, &cfg.client.codex_home).is_ok());
}

#[test]
fn codex_config_official_rejects_sensitive_keys_and_writes_nothing() {
    let (_dir, _config, cfg) = setup("config-sensitive");
    let ensured = mode_cmd::ensure_profile(&cfg, ProfileName::Official).expect("应能建 profile");
    let config_path = ensured.config_path.clone();
    let before = fs::read_to_string(&config_path).expect("应能读模板");
    let sensitive_keys = [
        "OPENAI_API_KEY",
        "auth.mode",
        "tokens.access_token",
        "auth_mode",
        "model_providers.openai.api_key",
        "refresh_token",
        "auth.json",
        "tokens",
        "token",
        "access_token",
        "id_token",
        "api_key",
        "openai_api_key",
        "secret",
        "password",
        "credential",
        "bearer",
        "client_secret",
        "code_verifier",
        "model_providers.magpie.experimental_bearer_token",
        "model_providers.magpie.http_headers.x-api-key",
    ];
    for key in sensitive_keys {
        assert!(
            mode_cmd::is_sensitive_official_key(key),
            "应判定为敏感键：{key}"
        );
        for cmd in [
            CodexConfigCmd::Set {
                key: key.to_string(),
                value: "\"x\"".to_string(),
                profile: ProfileName::Official,
            },
            CodexConfigCmd::Get {
                key: key.to_string(),
                profile: ProfileName::Official,
            },
            CodexConfigCmd::Unset {
                key: key.to_string(),
                profile: ProfileName::Official,
            },
        ] {
            let err = mode_cmd::cmd_codex_config(&cfg, cmd).expect_err("official 敏感键应拒绝");
            assert_eq!(err.exit_code(), 1);
            let msg = err.to_string();
            assert!(msg.contains("敏感键"), "{msg}");
        }
    }
    assert_eq!(
        fs::read_to_string(&config_path).expect("应能读 config"),
        before,
        "拒绝时不应改动 official config.toml"
    );
    assert!(
        backups_in(&ensured.dir, "config.toml").is_empty(),
        "拒绝时不应生成备份"
    );
    assert!(!ensured.dir.join("auth.json").exists());

    // local profile 行为不变：同样键允许读写（仅临时目录夹具）。
    let local_cfg = ensured
        .dir
        .parent()
        .expect("应能取父目录")
        .join("codex-home/config.toml");
    assert!(!local_cfg.exists());
    assert_eq!(
        mode_cmd::cmd_codex_config(
            &cfg,
            CodexConfigCmd::Set {
                key: "OPENAI_API_KEY".to_string(),
                value: "\"local-only\"".to_string(),
                profile: ProfileName::Local,
            },
        )
        .expect("local 应允许原行为"),
        0
    );
    assert!(local_cfg.is_file());
}

#[test]
fn sensitive_key_rule_is_segment_level() {
    for key in [
        "auth",
        "tokens",
        "token",
        "api_key",
        "openai_api_key",
        "secret",
        "password",
        "credential",
        "bearer",
        "client_secret",
        "refresh_token",
        "access_token",
        "id_token",
        "code_verifier",
        "experimental_bearer_token",
    ] {
        assert!(mode_cmd::is_sensitive_official_key(key), "应拒：{key}");
    }
    for key in [
        "requires_openai_auth",
        "model_auto_compact_token_limit",
        "model_providers.magpie.requires_openai_auth",
        "model",
        "model_provider",
        "features.memories",
        "model_providers.magpie.env_key",
    ] {
        assert!(!mode_cmd::is_sensitive_official_key(key), "应放行：{key}");
    }
}

#[test]
fn codex_config_official_writes_non_sensitive_key_with_backup() {
    let (_dir, _config, cfg) = setup("config-official-ok");
    let ensured = mode_cmd::ensure_profile(&cfg, ProfileName::Official).expect("应能建 profile");
    let config_path = ensured.config_path.clone();
    let template = fs::read_to_string(&config_path).expect("应能读模板");

    assert!(!mode_cmd::is_sensitive_official_key("model"));
    assert!(!mode_cmd::is_sensitive_official_key("model_provider"));
    assert_eq!(
        mode_cmd::cmd_codex_config(
            &cfg,
            CodexConfigCmd::Set {
                key: "model".to_string(),
                value: "\"gpt-5\"".to_string(),
                profile: ProfileName::Official,
            },
        )
        .expect("非敏感键应允许写"),
        0
    );
    let updated = fs::read_to_string(&config_path).expect("应能读 config");
    assert!(updated.contains("model = \"gpt-5\""), "{updated}");
    assert!(updated.contains("model_provider = \"openai\""), "{updated}");
    let backups = backups_in(&ensured.dir, "config.toml");
    assert_eq!(backups.len(), 1, "覆盖前应备份：{backups:?}");
    assert_eq!(
        fs::read_to_string(&backups[0]).expect("应能读备份"),
        template
    );

    assert_eq!(
        mode_cmd::cmd_codex_config(
            &cfg,
            CodexConfigCmd::Get {
                key: "model".to_string(),
                profile: ProfileName::Official,
            },
        )
        .expect("非敏感键应允许读"),
        0
    );
    assert_eq!(
        mode_cmd::cmd_codex_config(
            &cfg,
            CodexConfigCmd::Unset {
                key: "model".to_string(),
                profile: ProfileName::Official,
            },
        )
        .expect("非敏感键应允许删"),
        0
    );
    let after = fs::read_to_string(&config_path).expect("应能读 config");
    assert!(!after.contains("model = "), "{after}");
    assert_eq!(backups_in(&ensured.dir, "config.toml").len(), 2);

    // 缺省 profile = local：写 <codex_home>/config.toml，不碰 official。
    let local_cfg = cfg
        .client
        .codex_home
        .parent()
        .expect("应能取父目录")
        .join("codex-home/config.toml");
    assert_eq!(
        mode_cmd::cmd_codex_config(
            &cfg,
            CodexConfigCmd::Set {
                key: "model".to_string(),
                value: "\"gpt-5-mini\"".to_string(),
                profile: ProfileName::Local,
            },
        )
        .expect("local 应允许写"),
        0
    );
    let local_text = fs::read_to_string(&local_cfg).expect("应能读 local config");
    assert!(
        local_text.contains("model = \"gpt-5-mini\""),
        "{local_text}"
    );
    assert_eq!(
        fs::read_to_string(&config_path).expect("应能读 official config"),
        after,
        "local 写不应改动 official"
    );
}

#[test]
fn codex_config_official_set_on_missing_config_writes_template_first() {
    let (_dir, _config, cfg) = setup("config-official-missing");
    let official = official_dir(&cfg);
    let config_path = official.join("config.toml");
    assert!(!config_path.exists());
    for (key, value) in [
        ("model", "\"gpt-5\""),
        ("requires_openai_auth", "true"),
        ("model_auto_compact_token_limit", "1000"),
    ] {
        assert_eq!(
            mode_cmd::cmd_codex_config(
                &cfg,
                CodexConfigCmd::Set {
                    key: key.to_string(),
                    value: value.to_string(),
                    profile: ProfileName::Official,
                },
            )
            .unwrap_or_else(|e| panic!("official 非敏感键 {key} 应允许写：{e}")),
            0
        );
    }
    let text = fs::read_to_string(&config_path).expect("应能读 official config.toml");
    assert!(text.contains("model_provider = \"openai\""), "{text}");
    assert!(text.contains("model = \"gpt-5\""), "{text}");
    assert!(text.contains("requires_openai_auth = true"), "{text}");
    assert!(
        text.contains("model_auto_compact_token_limit = 1000"),
        "{text}"
    );

    // 负控：敏感键在 config.toml 缺失时同样拒绝，且不创建目录/文件。
    let (_dir2, _config2, cfg2) = setup("config-official-missing-sensitive");
    let err = mode_cmd::cmd_codex_config(
        &cfg2,
        CodexConfigCmd::Set {
            key: "OPENAI_API_KEY".to_string(),
            value: "\"x\"".to_string(),
            profile: ProfileName::Official,
        },
    )
    .expect_err("敏感键应拒绝");
    assert_eq!(err.exit_code(), 1);
    assert!(
        !official_dir(&cfg2).exists(),
        "拒绝时不应创建 official 目录"
    );
}

#[test]
fn cli_parses_mode_profile_and_codex_config_flags() {
    let cli = Cli::try_parse_from(["codexs", "mode", "show"]).expect("mode show 应可解析");
    assert!(matches!(cli.command, Command::Mode { cmd: ModeCmd::Show }));

    let cli = Cli::try_parse_from(["codexs", "mode", "set", "official", "--reason", "manual"])
        .expect("mode set 应可解析");
    match cli.command {
        Command::Mode {
            cmd: ModeCmd::Set { mode, reason },
        } => {
            assert_eq!(mode, ProfileName::Official);
            assert_eq!(reason.as_deref(), Some("manual"));
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(Cli::try_parse_from(["codexs", "mode", "set", "auto"]).is_err());

    let cli = Cli::try_parse_from(["codexs", "profile", "ensure", "official"])
        .expect("profile ensure 应可解析");
    assert!(matches!(
        cli.command,
        Command::Profile {
            cmd: ProfileCmd::Ensure {
                profile: ProfileName::Official
            }
        }
    ));

    let cli = Cli::try_parse_from([
        "codexs",
        "codex-config",
        "set",
        "model",
        "\"gpt-5\"",
        "--profile",
        "official",
    ])
    .expect("codex-config --profile 应可解析");
    match cli.command {
        Command::CodexConfig {
            cmd: CodexConfigCmd::Set { profile, .. },
        } => assert_eq!(profile, ProfileName::Official),
        other => panic!("unexpected: {other:?}"),
    }
    let cli = Cli::try_parse_from(["codexs", "codex-config", "get", "model"])
        .expect("codex-config 缺省 profile 应可解析");
    match cli.command {
        Command::CodexConfig {
            cmd: CodexConfigCmd::Get { profile, .. },
        } => assert_eq!(profile, ProfileName::Local),
        other => panic!("unexpected: {other:?}"),
    }
}
