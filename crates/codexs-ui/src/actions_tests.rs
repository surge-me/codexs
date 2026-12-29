//! `actions::write_auth_json` 的 official 目标拒绝守卫测试（295-F1）。
//! 只用 `std::env::temp_dir()` 下的唯一临时目录，不碰真实 `~/.codex` 或 `data/`。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use codexs_core::config::CodexsConfig;

use super::write_auth_json;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "codexs-ui-actions-{tag}-{}-{nanos}",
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

fn config_text(codex_home: &str, official_home: &str) -> String {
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
         statsig_snapshot = \"s.json\"\n\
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
         codex_home = \"{codex_home}\"\n\
         official_codex_home = \"{official_home}\"\n\
         hosts_file = \"hosts\"\n"
    )
}

fn setup(tag: &str, codex_home: &str, official_home: &str) -> (TempDir, CodexsConfig) {
    let dir = TempDir::new(tag);
    let config_path = dir.path().join("codexs.toml");
    fs::write(&config_path, config_text(codex_home, official_home)).expect("应能写临时配置");
    fs::create_dir_all(dir.path().join("data")).expect("应能创建 data 目录");
    fs::write(
        dir.path().join("data/a.json"),
        r#"{"account_id":"acc-0001","user_id":"user-0001","account_user_id":"acc-user-0001","email":"dev@example.test","plan_type":"pro","structure":"personal","name":"Dev"}"#,
    )
    .expect("应能写账号夹具");
    let cfg = CodexsConfig::load(&config_path).expect("应能加载临时配置");
    (dir, cfg)
}

#[test]
fn write_auth_json_rejects_official_targets_without_writing() {
    for (tag, codex_home, official_home) in [
        ("same", "codex-home", "codex-home"),
        ("under", "codex-home-official/nested", "codex-home-official"),
        (
            "dotdot",
            "codex-home-official/../codex-home-official",
            "codex-home-official",
        ),
    ] {
        let (_dir, cfg) = setup(tag, codex_home, official_home);
        let err = write_auth_json(&cfg).expect_err("official 目标应拒绝写 auth.json");
        assert!(err.contains("拒绝写入 auth.json"), "tag={tag} err={err}");
        let official = codexs_ctl::mode_cmd::profile_dir(&cfg, codexs_ctl::ProfileName::Official);
        assert!(
            !official.join("auth.json").exists(),
            "tag={tag} 不应写 official/auth.json"
        );
        assert!(
            !cfg.client.codex_home.join("auth.json").exists(),
            "tag={tag} 不应写目标 auth.json"
        );
    }
}

#[test]
fn write_auth_json_allows_local_and_sibling_prefix_dir() {
    let (_dir, cfg) = setup("local", "codex-home", "codex-home-official");
    let local = codexs_ctl::mode_cmd::profile_dir(&cfg, codexs_ctl::ProfileName::Local);
    fs::create_dir_all(&local).expect("应能建 local 目录");
    let (path, backup) = write_auth_json(&cfg).expect("local 目标应允许写 auth.json");
    assert_eq!(path, local.join("auth.json"));
    assert!(backup.is_none(), "新建文件无需备份");
    let text = fs::read_to_string(&path).expect("应能读 auth.json");
    assert!(
        text.contains("fake-local-refresh-token-not-usable"),
        "{text}"
    );
    assert!(!cfg.official_codex_home().join("auth.json").exists());

    // 负向对照：仅前缀相同的兄弟目录（codex-home-official2）不是 official，应允许写。
    let (_dir2, cfg2) = setup("sibling", "codex-home-official2", "codex-home-official");
    fs::create_dir_all(&cfg2.client.codex_home).expect("应能建兄弟目录");
    let (sibling_auth, _) = write_auth_json(&cfg2).expect("兄弟目录不应被误判为 official");
    assert_eq!(sibling_auth, cfg2.client.codex_home.join("auth.json"));
    assert!(!cfg2.official_codex_home().join("auth.json").exists());
}
