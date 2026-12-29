//! pages_features 的单元测试：具名 gate 映射、文案对齐与额外具名 gate 表。

use std::collections::HashSet;

use codexs_core::statsig::gate_id_for_name;

use super::*;

#[test]
fn codex_gate_names_map_to_documented_ids() {
    assert_eq!(CODEX_GATE_NAMES.len(), 33);
    let mut ids: Vec<String> = CODEX_GATE_NAMES
        .iter()
        .map(|name| gate_id_for_name(name))
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 33, "33 条具名 gate 的 ID 应互不相同");
    for (name, expected) in [
        ("codex-app-skydive", "1240807495"),
        (
            "codex-app-background-paginated-rollout-migration",
            "218512289",
        ),
        ("codex_rollout_desktop_global_state_sqlite", "3852262993"),
        ("codex_unified_projects", "2880010779"),
        ("compaction_image_budget", "1386777251"),
        ("chatgpt_project_local_thread_links", "1622903274"),
        ("dots_backup_meeting_audio", "2554258922"),
        ("chatgpt-spaces-sheets-desktop-cloud-tools", "3046515807"),
        ("fast_dot_spot", "3675853499"),
        ("codex_daybreak_program_propagation", "3915811017"),
        ("dots_listen_accepted_window", "4010810533"),
    ] {
        assert_eq!(gate_id_for_name(name), expected, "name={name}");
    }
}

#[test]
fn gate_plain_labels_align_with_codex_gate_names() {
    assert_eq!(GATE_LABELS.len(), CODEX_GATE_NAMES.len());
    for (name, (label, desc)) in CODEX_GATE_NAMES.iter().zip(GATE_LABELS) {
        assert!(!label.trim().is_empty(), "{name} 缺中文名");
        assert!(!desc.trim().is_empty(), "{name} 缺说明");
    }
}

#[test]
fn gate_descriptions_explain_what_they_do() {
    let expected = [
        "在后台慢慢整理旧数据，平时感觉不到；关掉不影响使用",
        "限制从云端一次拉取的历史记录条数；关掉会一次加载更多",
        "把没聊完的会话在另一台设备上接着聊",
        "点“停止”时立刻中断正在进行的操作，而不是等它自己结束",
        "开启 Daybreak 功能的入口",
        "Daybreak 入口跟着模型列表走，不单独控制",
        "聊天里的图片滚到了再加载，省流量",
        "压缩本机保存的聊天记录，占更少磁盘",
        "在插件/应用市场里显示 OpenAI 官方精选的内容",
        "自动刷新工具的使用授权状态",
        "上一轮还没跑完时，你补充的消息先排队，跑完自动继续",
        "开启 Skydive（跳伞）相关入口",
        "在会话里显示时间线形式的历史记录",
        "让工作线程也能使用技能（Skills）",
        "额度用完时自动充值（需要绑定支付方式）",
        "允许把会话生成分享链接发给别人",
        "用新版统一入口设置自定义指令",
        "测试用，普通使用不用开",
        "每天向系统注册推送通知（macOS）",
        "启用新版的应用启动/退出流程",
        "在桌面端直接预览云端内容",
        "连接远程主机时使用 QUIC 协议",
        "用 API Key 自动发现可用的模型",
        "把桌面端的全局状态改存到 SQLite 数据库",
        "允许同时运行多个智能体（多任务并行）",
        "把项目列表换成新版统一视图",
        "上下文压缩时按预算保留图片，控制占用量",
        "把 ChatGPT 项目里的本地会话关联起来，方便在项目里找到",
        "会议录音自动备份，防止丢失",
        "在桌面端 Spaces 里使用云端表格工具",
        "用快捷方式更快打开 Dot 搜索 / 助手",
        "把 Daybreak 计划设置下发到客户端",
        "允许 Dot 在已接受的窗口内持续聆听",
    ];
    for (idx, want) in expected.iter().enumerate() {
        assert_eq!(GATE_LABELS[idx].1, *want, "idx={idx}");
    }
    assert_eq!(
        SWITCH_TIP,
        "打开 / 关闭这个功能。改动会立即写入本地开关快照（自动备份），保存后自动通知本地服务重载，立即生效"
    );
    assert_eq!(
        GROUP_NOTE,
        "这些是 Codex 官方功能开关，不确定时保持默认即可"
    );
}

#[test]
fn extra_named_gates_are_complete_and_unique() {
    assert!(!EXTRA_NAMED_GATES.is_empty());
    let named: HashSet<String> = CODEX_GATE_NAMES
        .iter()
        .map(|name| gate_id_for_name(name))
        .collect();
    let mut ids: HashSet<String> = HashSet::new();
    for gate in EXTRA_NAMED_GATES {
        assert!(
            ids.insert(gate.id.to_string()),
            "额外具名 gate 的 id 重复：{}",
            gate.id
        );
        assert!(
            !named.contains(gate.id),
            "额外具名 gate 与 33 条具名 gate 的 ID 冲突：{}",
            gate.id
        );
        assert!(!gate.label.trim().is_empty(), "{} 缺中文名", gate.id);
        assert!(!gate.desc.trim().is_empty(), "{} 缺说明", gate.id);
    }
    let pred = EXTRA_NAMED_GATES
        .iter()
        .find(|gate| gate.id == PREDICTION_GATE_ID)
        .expect("应有输入框预测 gate");
    assert_eq!(PREDICTION_GATE_ID, "4290031608");
    assert_eq!(pred.label, "输入框预测");
    assert!(pred.desc.contains("桌面端") && pred.desc.contains("接口"));
    let server_pred = crate::feature_switches::SERVER_SWITCHES
        .iter()
        .find(|sw| sw.files.contains(&"wham_predictions_config.json"))
        .expect("应有输入框预测服务端开关");
    assert!(
        server_pred.desc.contains("桌面端"),
        "预测服务端开关说明应提到桌面端：{}",
        server_pred.desc
    );
}

#[test]
fn named_gate_ids_puts_extra_first_and_excludes_from_others() {
    let ids = named_gate_ids();
    assert_eq!(ids.len(), 34, "额外 1 + 具名 33");
    assert_eq!(ids[0], "4290031608");
    assert_eq!(ids[0], PREDICTION_GATE_ID);
    let codex_ids: HashSet<String> = ids.iter().cloned().collect();
    assert_eq!(codex_ids.len(), 34, "具名 gate id 应互不重复");
    assert!(codex_ids.contains("4290031608"));
    let others: Vec<&str> = ["4290031608", "1", "2"]
        .into_iter()
        .filter(|id| !codex_ids.contains(*id))
        .collect();
    assert_eq!(others, vec!["1", "2"], "额外 gate 不应留在「其余」里");
}

#[test]
fn gate_label_for_id_resolves_extra_named_and_falls_back() {
    assert_eq!(gate_label_for_id(PREDICTION_GATE_ID), "输入框预测");
    assert_eq!(gate_label_for_id("1240807495"), "Skydive 模式");
    assert_eq!(gate_label_for_id("no-such-gate"), "no-such-gate");
}

fn temp_cfg(tag: &str) -> (std::path::PathBuf, codexs_core::config::CodexsConfig) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("codexs-ui-pf-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(dir.join("data")).expect("应能建 data 目录");
    let text = "[server]\nchatgpt_listen = \"127.0.0.2:443\"\nab_listen = \"127.0.0.1:443\"\nadmin_listen = \"127.0.0.1:7878\"\n[server.tls]\nca_cert = \"ca.crt\"\nca_key = \"ca.key\"\nchatgpt_cert = \"b.crt\"\nchatgpt_key = \"b.key\"\nab_cert = \"s.crt\"\nab_key = \"s.key\"\nchatgpt_san = [\"chatgpt.com\"]\nab_san = [\"ab.chatgpt.com\"]\nvalidity_days = 3650\n[data]\ndir = \"data\"\naccount = \"a.json\"\nuser_settings = \"u.json\"\nservices = \"fake_services.json\"\nstatsig_snapshot = \"s.json\"\n[routes]\nmanifest = \"routes.toml\"\nresponses_dir = \"responses\"\n[plans]\ncatalog = \"plans.toml\"\n[unmodeled]\nmode = \"error\"\nstatus = 404\n[log]\nfile = \"server.jsonl\"\nlevel = \"info\"\n[client]\ncodex_home = \"codex-home\"\nhosts_file = \"hosts\"\n";
    let path = dir.join("codexs.toml");
    std::fs::write(&path, text).expect("应能写测试配置");
    let cfg = codexs_core::config::CodexsConfig::load(&path).expect("应能加载测试配置");
    (dir, cfg)
}

#[test]
fn snapshot_writes_reread_disk_and_keep_external_edits() {
    let (dir, cfg) = temp_cfg("fresh");
    let gate = gate_id_for_name("codex-app-skydive");
    let snap =
        format!(r#"{{"feature_gates":{{"{gate}":{{"value":true}},"111":{{"value":false}}}}}}"#);
    std::fs::write(&cfg.data.statsig_snapshot, &snap).expect("应能写快照");
    // 外部把另一个 gate 改成 true；随后 set_gate 只改目标 gate，外部改动保留。
    let ext = snap.replace(r#""111":{"value":false}"#, r#""111":{"value":true}"#);
    std::fs::write(&cfg.data.statsig_snapshot, &ext).expect("应能写外部改动");
    let (next, backup) = crate::actions::set_gate(&cfg, gate.as_str(), false).expect("应能写 gate");
    assert!(backup.is_some());
    assert!(
        next.gate("111").expect("应有外部 gate").value,
        "外部改动应保留"
    );
    assert!(!next.gate(gate.as_str()).expect("应有目标 gate").value);
    let on_disk = crate::actions::load_snapshot(&cfg).expect("应能读回");
    assert!(on_disk.gate("111").expect("应有外部 gate").value);
    assert!(!on_disk.gate(gate.as_str()).expect("应有目标 gate").value);
    assert!(crate::actions::set_gate(&cfg, "no_such_gate", true).is_err());
    let _ = std::fs::remove_dir_all(dir);
}
