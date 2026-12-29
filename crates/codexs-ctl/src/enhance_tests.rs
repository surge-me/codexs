//! `enhance` 模块与 CLI 单测：全部使用临时目录，不触碰真实 `data/` 与 `~/.codex`。

use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use codexs_core::config::CodexsConfig;
use codexs_core::enhance::{BLOCK_BEGIN, CONTINUITY_BLOCK_BEGIN, agents_md_path, state_path};

use crate::enhance;
use crate::{Cli, Command, ContinuityCmd, EnhanceCmd};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-ctl-enhance-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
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

fn config_text() -> String {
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
     hosts_file = \"hosts\"\n"
        .to_string()
}

fn setup(
    tag: &str,
    personalization: Option<&str>,
    user_settings: Option<&str>,
) -> (TempDir, PathBuf, CodexsConfig) {
    let dir = TempDir::new(tag);
    let config_path = dir.path().join("codexs.toml");
    fs::write(&config_path, config_text()).unwrap();
    fs::create_dir_all(dir.path().join("data")).unwrap();
    fs::create_dir_all(dir.path().join("codex-home")).unwrap();
    if let Some(text) = personalization {
        fs::write(dir.path().join("data/fake_personalization.json"), text).unwrap();
    }
    if let Some(text) = user_settings {
        fs::write(dir.path().join("data/u.json"), text).unwrap();
    }
    let cfg = CodexsConfig::load(&config_path).expect("应能加载临时配置");
    (dir, config_path, cfg)
}

const CYNIC_DOC: &str = r#"{
  "enabled": true,
  "personality_type_selection": "cynic",
  "personality_traits": {"emoji": "less"},
  "role_user_message": "后端工程师"
}"#;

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

#[test]
fn status_preview_and_sync_flow() {
    let (dir, _path, cfg) = setup("flow", None, Some("{}"));
    let st = enhance::status(&cfg);
    assert!(st.contains("个性化增强：已启用"), "{st}");
    assert!(st.contains("托管块：不存在"), "{st}");
    assert!(st.contains("同步状态：已同步"), "{st}");
    assert!(st.contains("注入指令：无"), "{st}");
    assert!(!st.contains("错误"), "{st}");
    assert_eq!(
        enhance::preview(&cfg).unwrap(),
        "当前个性化设置为默认，无需注入"
    );

    // 写入非默认个性化文档：预览给出正文，状态变为未同步。
    fs::write(dir.path().join("data/fake_personalization.json"), CYNIC_DOC).unwrap();
    let st = enhance::status(&cfg);
    assert!(st.contains("同步状态：未同步"), "{st}");
    assert!(st.contains("注入指令：有（"), "{st}");
    let preview = enhance::preview(&cfg).unwrap();
    assert!(preview.starts_with("## 个性化增强（Codexs）"), "{preview}");
    assert!(preview.contains("- 风格与语气：愤世嫉俗"), "{preview}");
    assert!(preview.contains("- 表情符号：更少"), "{preview}");
    assert!(preview.contains("- 用户背景：后端工程师"), "{preview}");

    let first = enhance::sync(&cfg).unwrap();
    assert!(first.contains("已写入个性化托管块"), "{first}");
    assert!(!first.contains("备份："), "新建文件不应有备份：{first}");
    let agents = agents_md_path(&cfg);
    let written = fs::read_to_string(&agents).unwrap();
    assert!(written.starts_with(BLOCK_BEGIN), "{written}");
    assert!(written.contains("- 风格与语气：愤世嫉俗"), "{written}");

    let second = enhance::sync(&cfg).unwrap();
    assert!(second.contains("无需改动"), "{second}");
    assert!(backups_in(&cfg.client.codex_home, "AGENTS.md").is_empty());
    let st = enhance::status(&cfg);
    assert!(st.contains("托管块：存在"), "{st}");
    assert!(st.contains("同步状态：已同步"), "{st}");

    // 改设置：替换并备份。
    fs::write(
        dir.path().join("data/fake_personalization.json"),
        r#"{"enabled": true, "personality_type_selection": "nerd"}"#,
    )
    .unwrap();
    let third = enhance::sync(&cfg).unwrap();
    assert!(third.contains("已写入个性化托管块"), "{third}");
    assert!(third.contains("备份："), "{third}");
    let backups = backups_in(&cfg.client.codex_home, "AGENTS.md");
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), written);
    assert!(fs::read_to_string(&agents).unwrap().contains("书呆子"));
}

#[test]
fn set_enabled_on_and_off_flow() {
    let (_dir, _path, cfg) = setup("toggle", Some(CYNIC_DOC), Some("{}"));
    let on = enhance::set_enabled(&cfg, true).unwrap();
    assert!(on.contains("已启用个性化增强"), "{on}");
    assert!(on.contains("已写入个性化托管块"), "{on}");
    assert!(agents_md_path(&cfg).exists());
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["personalization_enabled"], true);

    let off = enhance::set_enabled(&cfg, false).unwrap();
    assert!(off.contains("已关闭个性化增强"), "{off}");
    assert!(off.contains("已移除个性化托管块"), "{off}");
    assert!(off.contains("备份："), "{off}");
    assert_eq!(fs::read_to_string(agents_md_path(&cfg)).unwrap(), "");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["personalization_enabled"], false);
    let st = enhance::status(&cfg);
    assert!(st.contains("个性化增强：已关闭"), "{st}");
    assert!(st.contains("同步状态：已同步"), "{st}");

    let on_again = enhance::set_enabled(&cfg, true).unwrap();
    assert!(on_again.contains("已写入个性化托管块"), "{on_again}");
    assert!(
        fs::read_to_string(agents_md_path(&cfg))
            .unwrap()
            .contains("- 风格与语气：愤世嫉俗")
    );
}

#[test]
fn guard_tick_syncs_out_of_sync_and_reports_errors() {
    // 默认设置且续接关闭：无需动作。
    let (_dir_default, _p1, cfg_default) = setup("guard-default", None, Some("{}"));
    enhance::continuity_off(&cfg_default).unwrap();
    assert_eq!(enhance::guard_tick(&cfg_default).unwrap(), None);

    // 有非默认设置但未同步：补同步并返回提示，第二次为空。
    let (_dir, _p2, cfg) = setup("guard", Some(CYNIC_DOC), Some("{}"));
    let first = enhance::guard_tick(&cfg)
        .unwrap()
        .expect("未同步应返回提示");
    assert!(first.contains("已写入个性化托管块"), "{first}");
    assert!(first.contains("已写入压缩续接托管块"), "{first}");
    assert!(agents_md_path(&cfg).exists());
    assert_eq!(enhance::guard_tick(&cfg).unwrap(), None);

    // 个性化默认、续接开启且未同步：守护只补写续接块。
    let (_dir_c, _p6, cfg_c) = setup("guard-continuity", None, Some("{}"));
    let continuity_msg = enhance::guard_tick(&cfg_c)
        .unwrap()
        .expect("续接未同步应返回提示");
    assert!(
        continuity_msg.contains("已写入压缩续接托管块"),
        "{continuity_msg}"
    );
    let content = fs::read_to_string(agents_md_path(&cfg_c)).unwrap();
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(!content.contains(BLOCK_BEGIN), "{content}");
    assert_eq!(enhance::guard_tick(&cfg_c).unwrap(), None);

    // 关闭状态：即使有非默认设置也不注入。
    let (_dir_off, _p3, cfg_off) = setup("guard-off", Some(CYNIC_DOC), Some("{}"));
    enhance::set_enabled(&cfg_off, false).unwrap();
    enhance::continuity_off(&cfg_off).unwrap();
    assert_eq!(enhance::guard_tick(&cfg_off).unwrap(), None);
    assert!(!agents_md_path(&cfg_off).exists());

    // 标记异常：返回 Err 且不改文件。
    let (dir_bad, _p4, cfg_bad) = setup("guard-bad", Some(CYNIC_DOC), Some("{}"));
    let agents = agents_md_path(&cfg_bad);
    let broken = format!("原文\n{BLOCK_BEGIN}\n");
    fs::write(&agents, &broken).unwrap();
    let error = enhance::guard_tick(&cfg_bad).expect_err("标记异常应报错");
    assert!(
        error.contains("AGENTS.md 中 Codexs 托管块标记异常"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&agents).unwrap(), broken);
    let _ = dir_bad;

    // 文档损坏：返回 Err。
    let (dir_corrupt, _p5, cfg_corrupt) = setup("guard-corrupt", Some("{bad"), Some("{}"));
    let error = enhance::guard_tick(&cfg_corrupt).expect_err("文档损坏应报错");
    assert!(error.contains("fake_personalization.json"), "{error}");
    let _ = dir_corrupt;
}

#[test]
fn cli_enhance_subcommands_exit_zero_and_failure_exit_one() {
    let (dir, config_path, cfg) = setup("cli", Some(CYNIC_DOC), Some("{}"));
    let run = |cmd: EnhanceCmd| {
        crate::commands::run(Cli {
            config: Some(config_path.clone()),
            command: Command::Enhance { cmd },
        })
    };
    assert_eq!(run(EnhanceCmd::Status).unwrap(), 0);
    assert_eq!(run(EnhanceCmd::Preview).unwrap(), 0);
    assert_eq!(run(EnhanceCmd::On).unwrap(), 0);
    assert!(agents_md_path(&cfg).exists());
    assert_eq!(run(EnhanceCmd::Sync).unwrap(), 0);
    assert_eq!(run(EnhanceCmd::Off).unwrap(), 0);
    assert!(
        !fs::read_to_string(agents_md_path(&cfg))
            .unwrap()
            .contains(BLOCK_BEGIN)
    );

    // 标记异常：sync 返回 Failed（退出码 1）。
    let agents = agents_md_path(&cfg);
    fs::write(&agents, format!("{BLOCK_BEGIN}\n")).unwrap();
    let error = run(EnhanceCmd::Sync).expect_err("标记异常应失败");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error
            .to_string()
            .contains("AGENTS.md 中 Codexs 托管块标记异常")
    );

    // 文档损坏：preview 返回 Failed（退出码 1）。
    fs::write(dir.path().join("data/fake_personalization.json"), "{bad").unwrap();
    let error = run(EnhanceCmd::Preview).expect_err("损坏文档预览应失败");
    assert_eq!(error.exit_code(), 1);
    assert!(error.to_string().contains("fake_personalization.json"));
}

#[test]
fn cli_parses_enhance_subcommands() {
    let parse = |args: &[&str]| Cli::try_parse_from(args).expect("应能解析 CLI 参数");
    assert!(matches!(
        parse(&["codexs", "enhance", "status"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Status
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "sync"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Sync
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "on"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::On
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "off"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Off
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "preview"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Preview
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "continuity", "on"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Continuity {
                cmd: ContinuityCmd::On
            }
        }
    ));
    assert!(matches!(
        parse(&["codexs", "enhance", "continuity", "off"]).command,
        Command::Enhance {
            cmd: EnhanceCmd::Continuity {
                cmd: ContinuityCmd::Off
            }
        }
    ));
    assert!(Cli::try_parse_from(["codexs", "enhance", "bogus"]).is_err());
    assert!(Cli::try_parse_from(["codexs", "enhance", "continuity", "bogus"]).is_err());
}

#[test]
fn continuity_on_off_and_status_output() {
    let (_dir, _path, cfg) = setup("continuity", Some(CYNIC_DOC), Some("{}"));
    let st = enhance::status(&cfg);
    assert!(st.contains("压缩续接：已启用"), "{st}");
    assert!(st.contains("续接块：不存在"), "{st}");
    assert!(st.contains("续接同步：未同步"), "{st}");
    assert!(!st.contains("续接错误"), "{st}");

    let on = enhance::continuity_on(&cfg).unwrap();
    assert!(on.contains("已启用压缩续接"), "{on}");
    assert!(on.contains("已写入压缩续接托管块"), "{on}");
    assert!(on.contains("已写入个性化托管块"), "{on}");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["continuity_enabled"], true);
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains(BLOCK_BEGIN), "{content}");
    let st = enhance::status(&cfg);
    assert!(st.contains("压缩续接：已启用"), "{st}");
    assert!(st.contains("续接块：存在"), "{st}");
    assert!(st.contains("续接同步：已同步"), "{st}");

    let again = enhance::continuity_on(&cfg).unwrap();
    assert!(again.contains("无需改动"), "{again}");

    let off = enhance::continuity_off(&cfg).unwrap();
    assert!(off.contains("已关闭压缩续接"), "{off}");
    assert!(off.contains("已移除压缩续接托管块"), "{off}");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
    assert_eq!(state["continuity_enabled"], false);
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(!content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert!(content.contains(BLOCK_BEGIN), "{content}");
    let st = enhance::status(&cfg);
    assert!(st.contains("压缩续接：已关闭"), "{st}");
    assert!(st.contains("续接块：不存在"), "{st}");
    assert!(st.contains("续接同步：已同步"), "{st}");

    // 续接块标记损坏：状态输出带续接错误。
    fs::write(
        agents_md_path(&cfg),
        format!("{content}{CONTINUITY_BLOCK_BEGIN}\n"),
    )
    .unwrap();
    let st = enhance::status(&cfg);
    assert!(st.contains("续接错误："), "{st}");
    assert!(st.contains("续接同步：未同步"), "{st}");
}

#[test]
fn cli_enhance_continuity_subcommands_exit_zero_and_failure_exit_one() {
    let (_dir, config_path, cfg) = setup("cli-continuity", Some(CYNIC_DOC), Some("{}"));
    let run = |cmd: EnhanceCmd| {
        crate::commands::run(Cli {
            config: Some(config_path.clone()),
            command: Command::Enhance { cmd },
        })
    };
    assert_eq!(
        run(EnhanceCmd::Continuity {
            cmd: ContinuityCmd::On
        })
        .unwrap(),
        0
    );
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");
    assert_eq!(
        run(EnhanceCmd::Continuity {
            cmd: ContinuityCmd::Off
        })
        .unwrap(),
        0
    );
    let content = fs::read_to_string(agents_md_path(&cfg)).unwrap();
    assert!(!content.contains(CONTINUITY_BLOCK_BEGIN), "{content}");

    // 标记异常：失败退出码 1。
    let agents = agents_md_path(&cfg);
    fs::write(&agents, format!("{CONTINUITY_BLOCK_BEGIN}\n")).unwrap();
    let error = run(EnhanceCmd::Continuity {
        cmd: ContinuityCmd::On,
    })
    .expect_err("标记异常应失败");
    assert_eq!(error.exit_code(), 1);
    assert!(
        error
            .to_string()
            .contains("AGENTS.md 中 Codexs 托管块标记异常")
    );
}
