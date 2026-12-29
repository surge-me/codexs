//! pages_mode 的单元测试：导航元数据、命令构造、纯状态映射、切换流程编排与页面源码接线。
//! 全部使用 `std::env::temp_dir()` 下的唯一临时目录与 FakeRunner，不实际杀进程、
//! 不改 hosts、不碰真实 `~/.codex` 或 `data/`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::app::Page;
use codexs_core::config::CodexsConfig;
use codexs_core::mode::{self, Mode, ModeRead};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "codexs-ui-mode-{tag}-{}-{nanos}",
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

const CONFIG_TEXT: &str = "[server]\n\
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
hosts_file = \"hosts\"\n";

fn setup(tag: &str, hosts: &str) -> (TempDir, CodexsConfig) {
    let dir = TempDir::new(tag);
    let config_path = dir.path().join("codexs.toml");
    fs::write(&config_path, CONFIG_TEXT).expect("应能写入临时配置");
    fs::create_dir_all(dir.path().join("data")).expect("应能创建 data 目录");
    fs::create_dir_all(dir.path().join("codex-home")).expect("应能创建 local codex_home");
    fs::write(dir.path().join("hosts"), hosts).expect("应能写入 hosts 夹具");
    let cfg = CodexsConfig::load(&config_path).expect("应能加载临时配置");
    (dir, cfg)
}

fn official_dir(cfg: &CodexsConfig) -> PathBuf {
    mode_cmd::profile_dir(cfg, ProfileName::Official)
}

#[derive(Default)]
struct FakeRunner {
    calls: Vec<String>,
    fail_taskkill: Option<&'static str>,
    fail_flush: bool,
    fail_launch: bool,
}

impl SwitchRunner for FakeRunner {
    fn taskkill(&mut self, image: &str) -> Result<(), String> {
        self.calls.push(format!("taskkill:{image}"));
        if self.fail_taskkill == Some(image) {
            Err(format!("模拟结束 {image} 失败"))
        } else {
            Ok(())
        }
    }

    fn flush_dns(&mut self) -> Result<(), String> {
        self.calls.push("flush_dns".to_string());
        if self.fail_flush {
            Err("模拟 flushdns 失败".to_string())
        } else {
            Ok(())
        }
    }

    fn launch_codex(&mut self, codex_home: &Path) -> Result<(), String> {
        self.calls.push(format!("launch:{}", codex_home.display()));
        if self.fail_launch {
            Err("模拟启动 Codex 失败".to_string())
        } else {
            Ok(())
        }
    }
}

#[test]
fn page_from_name_nav_metadata_and_group() {
    assert_eq!(Page::from_name("mode"), Some(Page::Mode));
    assert_eq!(Page::Mode.nav_label(), "运行模式");
    assert_eq!(Page::Mode.title(), "运行模式");
    let subtitle = Page::Mode.subtitle();
    assert!(
        subtitle.contains("local") && subtitle.contains("official"),
        "subtitle={subtitle}"
    );
    assert!(subtitle.contains("CODEX_HOME"), "subtitle={subtitle}");
    assert!(Page::Mode.search_aliases().contains(&"运行模式"));
    assert_eq!(Page::Mode.icon(), crate::theme::Icon::Shield);
    let group = Page::NAV_GROUPS
        .iter()
        .find(|(name, _)| *name == "账号")
        .expect("应有账号分组");
    assert_eq!(group.1, &[Page::Account, Page::Mode]);
}

#[test]
fn confirm_text_lists_all_steps_and_protected_processes() {
    for needle in [
        "写",
        "marker",
        "Codex",
        "Skydive",
        "DNS",
        "CODEX_HOME",
        "codexs-server",
        "codexs-ui",
        "Magpie",
        "不会结束",
    ] {
        assert!(
            CONFIRM_STEPS_TEXT.contains(needle),
            "确认弹窗应包含 {needle}：{CONFIRM_STEPS_TEXT}"
        );
    }
}

#[test]
fn command_builders_use_expected_programs_args_and_env() {
    let taskkill = taskkill_command("codex.exe");
    assert_eq!(taskkill.get_program(), "taskkill");
    let args: Vec<String> = taskkill
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, vec!["/IM", "codex.exe", "/F"]);

    let flush = flush_dns_command();
    assert_eq!(flush.get_program(), "ipconfig");
    let flush_args: Vec<String> = flush
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(flush_args, vec!["/flushdns"]);

    let launcher = codex_launcher_in(Path::new("base-root"));
    let tail: Vec<String> = launcher
        .components()
        .skip(1)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        tail,
        vec!["Microsoft", "WindowsApps", "chatgpt-desktop.exe"]
    );

    let cmd = launch_codex_command(Path::new("launcher.exe"), Path::new("profile-dir"));
    assert_eq!(cmd.get_program(), "launcher.exe");
    let envs: Vec<(String, Option<String>)> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(
        envs.iter()
            .any(|(k, v)| k == "CODEX_HOME" && v.as_deref() == Some("profile-dir")),
        "启动命令应带 CODEX_HOME：{envs:?}"
    );
}

#[test]
fn mode_pill_and_ui_state_map_states() {
    let (_dir, cfg) = setup("ui-state", FULL_HOSTS);
    let mut state = ModeUiState::default();
    assert_eq!(
        mode_pill(state.status.as_ref(), false),
        ("正在读取…", PillKind::Sky)
    );
    assert_eq!(
        mode_pill(state.status.as_ref(), true),
        ("切换中…", PillKind::Sky)
    );
    assert_eq!(state.current_mode(), Mode::Local);
    assert_eq!(state.next_target(), Mode::Official);
    assert!(!state.is_invalid());
    state.refresh(&cfg);
    assert!(matches!(state.status, Some(ModeStatus::Missing { .. })));
    assert_eq!(
        mode_pill(state.status.as_ref(), false),
        ("本地模式", PillKind::Neutral)
    );
    mode::set_mode(&cfg.data.dir, Mode::Official, "ui", "x").expect("应能写 marker");
    state.refresh(&cfg);
    assert_eq!(state.current_mode(), Mode::Official);
    assert_eq!(state.next_target(), Mode::Local);
    assert!(!state.is_invalid());
    assert_eq!(
        mode_pill(state.status.as_ref(), false),
        ("官方模式", PillKind::Sky)
    );
    fs::write(mode::mode_path(&cfg.data.dir), "{bad").expect("应能写损坏 marker");
    state.refresh(&cfg);
    assert!(state.is_invalid());
    assert_eq!(state.current_mode(), Mode::Local);
    assert_eq!(
        mode_pill(state.status.as_ref(), false),
        ("marker 非法", PillKind::Cutaway)
    );
    fs::remove_file(mode::mode_path(&cfg.data.dir)).expect("应能删除损坏 marker");
    mode::set_mode(&cfg.data.dir, Mode::Local, "ui", "fix").expect("删除损坏 marker 后写 local");
    state.refresh(&cfg);
    assert_eq!(
        mode_pill(state.status.as_ref(), false),
        ("本地模式", PillKind::Landed)
    );
}
#[test]
fn switch_aborts_when_hosts_missing() {
    let (_dir, cfg) = setup("hosts-missing", "127.0.0.2 chatgpt.com\n");
    let mut runner = FakeRunner::default();
    let outcome = run_switch(&cfg, Mode::Official, SWITCH_REASON, &mut runner);
    assert!(
        matches!(&outcome.result, SwitchResult::Aborted { stage: 1, .. }),
        "{:?}",
        outcome.result
    );
    assert!(runner.calls.is_empty(), "hosts 缺失时不应执行任何外部动作");
    assert_eq!(outcome.steps.len(), 1);
    assert!(outcome.steps[0].is_failed());
    assert!(matches!(mode::read_mode(&cfg.data.dir), ModeRead::Missing));
    assert!(
        !official_dir(&cfg).exists(),
        "中止时不应创建 official profile"
    );
    let summary = outcome.summary();
    assert!(summary.contains("mode_switch_failed stage=1"), "{summary}");
}

#[test]
fn switch_aborts_when_ensure_profile_fails() {
    let (dir, cfg) = setup("ensure-fail", FULL_HOSTS);
    fs::write(dir.path().join("codex-home-official"), b"not a dir")
        .expect("应能写占位文件使 official 目录创建失败");
    let mut runner = FakeRunner::default();
    let outcome = run_switch(&cfg, Mode::Official, SWITCH_REASON, &mut runner);
    assert!(
        matches!(&outcome.result, SwitchResult::Aborted { stage: 2, .. }),
        "{:?}",
        outcome.result
    );
    assert!(runner.calls.is_empty());
    assert_eq!(outcome.steps.len(), 2);
    assert!(!outcome.steps[0].is_failed());
    assert!(outcome.steps[1].is_failed());
    assert!(matches!(mode::read_mode(&cfg.data.dir), ModeRead::Missing));
    assert!(outcome.summary().contains("mode_switch_failed stage=2"));
}

#[test]
fn switch_aborts_when_set_mode_fails_on_invalid_marker() {
    let (_dir, cfg) = setup("set-fail", FULL_HOSTS);
    let marker = mode::mode_path(&cfg.data.dir);
    fs::write(&marker, "{broken").expect("应能写损坏 marker");
    let mut runner = FakeRunner::default();
    let outcome = run_switch(&cfg, Mode::Local, SWITCH_REASON, &mut runner);
    assert!(
        matches!(&outcome.result, SwitchResult::Aborted { stage: 3, .. }),
        "{:?}",
        outcome.result
    );
    assert!(runner.calls.is_empty());
    assert_eq!(
        fs::read_to_string(&marker).expect("marker 应可读"),
        "{broken",
        "写失败不应改动原 marker"
    );
    assert!(outcome.summary().contains("mode_switch_failed stage=3"));
}

#[test]
fn taskkill_failure_rolls_back_marker_and_reports_mode_switch_failed() {
    let (_dir, cfg) = setup("kill-fail", FULL_HOSTS);
    mode::set_mode(&cfg.data.dir, Mode::Official, "cli", "init")
        .expect("应能写初始 official marker");
    let mut runner = FakeRunner {
        fail_taskkill: Some("Skydive.exe"),
        ..Default::default()
    };
    let outcome = run_switch(&cfg, Mode::Local, SWITCH_REASON, &mut runner);
    match &outcome.result {
        SwitchResult::RolledBack {
            stage: 4,
            rollback: Ok(()),
            ..
        } => {}
        other => panic!("应为第 4 步回滚：{other:?}"),
    }
    assert_eq!(
        runner.calls,
        vec![
            "taskkill:codex.exe".to_string(),
            "taskkill:Skydive.exe".to_string()
        ],
        "结束进程失败后不应继续清 DNS 或启动 Codex"
    );
    assert_eq!(
        outcome.rollback_target(),
        None,
        "已自动回滚，不再给回滚按钮"
    );
    match mode::read_mode(&cfg.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Official, "应回滚到旧模式 official");
            assert_eq!(file.epoch, 3, "初始 1 → 写目标 2 → 回滚 3");
        }
        other => panic!("应回滚为有效 marker：{other:?}"),
    }
    let summary = outcome.summary();
    assert!(summary.contains("mode_switch_failed stage=4"), "{summary}");
    assert!(summary.contains("已回滚到 official"), "{summary}");
}

#[test]
fn flush_dns_failure_is_visible_but_continues() {
    let (_dir, cfg) = setup("dns-fail", FULL_HOSTS);
    let official = official_dir(&cfg);
    let mut runner = FakeRunner {
        fail_flush: true,
        ..Default::default()
    };
    let outcome = run_switch(&cfg, Mode::Official, SWITCH_REASON, &mut runner);
    assert!(
        matches!(outcome.result, SwitchResult::Switched),
        "{:?}",
        outcome.result
    );
    assert_eq!(outcome.steps.len(), 6);
    assert!(outcome.steps[4].is_failed(), "第 5 步清 DNS 应标记失败");
    assert!(
        matches!(outcome.steps[5].status, StepStatus::Ok(_)),
        "清 DNS 失败后仍应继续启动 Codex"
    );
    assert_eq!(
        runner.calls.last().cloned(),
        Some(format!("launch:{}", official.display()))
    );
    assert!(outcome.summary().contains("清 DNS 失败"));
    assert!(matches!(
        mode::read_mode(&cfg.data.dir),
        ModeRead::Valid(file) if file.mode == Mode::Official
    ));
}

#[test]
fn launch_failure_offers_rollback_without_auto_second_switch() {
    let (_dir, cfg) = setup("launch-fail", FULL_HOSTS);
    let official = official_dir(&cfg);
    let mut runner = FakeRunner {
        fail_launch: true,
        ..Default::default()
    };
    let outcome = run_switch(&cfg, Mode::Official, SWITCH_REASON, &mut runner);
    assert!(
        matches!(&outcome.result, SwitchResult::LaunchFailed { .. }),
        "{:?}",
        outcome.result
    );
    assert_eq!(outcome.rollback_target(), Some(Mode::Local));
    assert_eq!(outcome.steps.len(), 6);
    assert!(outcome.steps[5].is_failed());
    assert_eq!(
        runner.calls,
        vec![
            "taskkill:codex.exe".to_string(),
            "taskkill:Skydive.exe".to_string(),
            "flush_dns".to_string(),
            format!("launch:{}", official.display()),
        ]
    );
    match mode::read_mode(&cfg.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Official, "不自动二次切换");
            assert_eq!(file.epoch, 1, "只写过一次 marker");
        }
        other => panic!("unexpected marker: {other:?}"),
    }
    let summary = outcome.summary();
    assert!(summary.contains("mode_switch_failed stage=6"), "{summary}");
    assert!(summary.contains("回滚到local模式"), "{summary}");
}

#[test]
fn success_path_runs_steps_in_order_for_official_and_local() {
    let (_dir, cfg) = setup("ok-official", FULL_HOSTS);
    let official = official_dir(&cfg);
    let mut runner = FakeRunner::default();
    let outcome = run_switch(&cfg, Mode::Official, SWITCH_REASON, &mut runner);
    assert!(
        matches!(outcome.result, SwitchResult::Switched),
        "{:?}",
        outcome.result
    );
    assert!(!outcome.is_error());
    assert_eq!(outcome.target, Mode::Official);
    assert_eq!(outcome.old_mode, Mode::Local);
    assert_eq!(outcome.rollback_target(), None);
    assert_eq!(outcome.steps.len(), 6);
    assert!(
        outcome
            .steps
            .iter()
            .all(|s| matches!(s.status, StepStatus::Ok(_)))
    );
    assert_eq!(
        runner.calls,
        vec![
            "taskkill:codex.exe".to_string(),
            "taskkill:Skydive.exe".to_string(),
            "flush_dns".to_string(),
            format!("launch:{}", official.display()),
        ]
    );
    match mode::read_mode(&cfg.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Official);
            assert_eq!(file.epoch, 1);
            assert_eq!(file.updated_by, "ui");
            assert_eq!(file.reason, SWITCH_REASON);
        }
        other => panic!("应写入有效 marker：{other:?}"),
    }
    assert_eq!(
        fs::read_to_string(official.join("config.toml")).expect("official config.toml 应存在"),
        mode_cmd::OFFICIAL_CONFIG_TEMPLATE
    );
    assert!(outcome.summary().contains("已切换到 official 模式"));

    let (_dir2, cfg2) = setup("ok-local", FULL_HOSTS);
    mode::set_mode(&cfg2.data.dir, Mode::Official, "cli", "init").expect("应能写初始 marker");
    let local = mode_cmd::profile_dir(&cfg2, ProfileName::Local);
    let mut runner2 = FakeRunner::default();
    let outcome2 = run_switch(&cfg2, Mode::Local, SWITCH_REASON, &mut runner2);
    assert!(
        matches!(outcome2.result, SwitchResult::Switched),
        "{:?}",
        outcome2.result
    );
    assert_eq!(outcome2.old_mode, Mode::Official);
    assert!(
        matches!(outcome2.steps[1].status, StepStatus::Ok(_)),
        "local 目标也应校验/创建 profile 目录：{:?}",
        outcome2.steps[1].status
    );
    assert!(
        outcome2.steps[1].detail().contains("local profile 就绪"),
        "detail={}",
        outcome2.steps[1].detail()
    );
    assert_eq!(
        runner2.calls.last().cloned(),
        Some(format!("launch:{}", local.display()))
    );
    match mode::read_mode(&cfg2.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Local);
            assert_eq!(file.epoch, 2);
        }
        other => panic!("unexpected marker: {other:?}"),
    }
}

#[test]
fn local_target_creates_missing_codex_home_and_aborts_when_path_is_file() {
    let (_dir, cfg) = setup("local-create", FULL_HOSTS);
    mode::set_mode(&cfg.data.dir, Mode::Official, "cli", "init").expect("应能写初始 marker");
    let local = mode_cmd::profile_dir(&cfg, ProfileName::Local);
    fs::remove_dir_all(&local).expect("应能移除 local 目录夹具");
    let mut runner = FakeRunner::default();
    let outcome = run_switch(&cfg, Mode::Local, SWITCH_REASON, &mut runner);
    assert!(
        matches!(outcome.result, SwitchResult::Switched),
        "{:?}",
        outcome.result
    );
    assert!(local.is_dir(), "local 目录缺失时步骤 2 应创建");
    assert!(matches!(outcome.steps[1].status, StepStatus::Ok(_)));

    let (_dir2, cfg2) = setup("local-file", FULL_HOSTS);
    mode::set_mode(&cfg2.data.dir, Mode::Official, "cli", "init").expect("应能写初始 marker");
    let local2 = mode_cmd::profile_dir(&cfg2, ProfileName::Local);
    fs::remove_dir_all(&local2).expect("应能移除 local 目录夹具");
    fs::write(&local2, b"not a dir").expect("应能写占位文件");
    let mut runner2 = FakeRunner::default();
    let outcome2 = run_switch(&cfg2, Mode::Local, SWITCH_REASON, &mut runner2);
    assert!(
        matches!(&outcome2.result, SwitchResult::Aborted { stage: 2, .. }),
        "{:?}",
        outcome2.result
    );
    assert!(runner2.calls.is_empty(), "步骤 2 失败不应执行外部动作");
    match mode::read_mode(&cfg2.data.dir) {
        ModeRead::Valid(file) => {
            assert_eq!(file.mode, Mode::Official, "中止时 marker 应保持旧模式")
        }
        other => panic!("unexpected marker: {other:?}"),
    }
}

#[test]
fn rollback_failure_still_offers_manual_rollback() {
    let outcome = SwitchOutcome {
        target: Mode::Official,
        old_mode: Mode::Local,
        steps: Vec::new(),
        result: SwitchResult::RolledBack {
            stage: 4,
            error: "结束进程失败".to_string(),
            rollback: Err("回滚写失败".to_string()),
        },
    };
    assert_eq!(outcome.rollback_target(), Some(Mode::Local));
    let summary = outcome.summary();
    assert!(summary.contains("回滚失败"), "{summary}");
    assert!(summary.contains("回滚写失败"), "{summary}");
}

#[test]
fn page_and_shell_wiring_cover_mode_flow() {
    let mode_src = include_str!("pages_mode.rs");
    for needle in [
        "ff_ui::card(",
        "theme::banner_widget(",
        "ModeStatus::Invalid",
        "actions::load_hosts_status",
        "profile_dir",
        "CODEX_HOME",
        "codexs hosts ensure",
        "codexs-server",
        "codexs-ui",
        "Magpie",
        "taskkill",
        "Skydive.exe",
        "flushdns",
        "chatgpt-desktop.exe",
        "trait SwitchRunner",
        "struct SystemRunner",
        "fn run_switch",
        "fn start_switch",
        "show_mode_confirm",
        "LOCALAPPDATA",
    ] {
        assert!(mode_src.contains(needle), "pages_mode.rs 应包含 {needle}");
    }
    let shell_src = include_str!("shell.rs");
    for needle in [
        "Page::Mode => self.show_mode(ui)",
        "self.mode_actions(ui)",
        "mode_pill(",
    ] {
        assert!(shell_src.contains(needle), "shell.rs 应包含 {needle}");
    }
    let app_src = include_str!("app.rs");
    assert!(app_src.contains("self.mode.refresh(&self.cfg)"));
}
