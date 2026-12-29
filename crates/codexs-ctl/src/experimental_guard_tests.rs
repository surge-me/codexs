//! experimental 守护与设置记忆测试：开关意图记在状态文件，模型目录/用户设置被重写后按意图补回。

use super::*;

#[test]
fn guard_tick_reapplies_levels_and_auto_compact_after_catalog_rewrite() {
    let dir = TempDir::new("guard-levels");
    let mut m1 = model("m1", &["low", "high"]);
    m1[AUTO_COMPACT_KEY] = json!(1234);
    let original = json!({"models": [m1, model("m2", &["low"])]});
    let (cfg, catalog) = setup(
        dir.path(),
        vec![
            {
                let mut m = model("m1", &["low", "high"]);
                m[AUTO_COMPACT_KEY] = json!(1234);
                m
            },
            model("m2", &["low"]),
        ],
    );
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    apply_env(&cfg, LabFeature::DisableAutoCompact, true, None).unwrap();
    assert!(!load_state(&cfg).unwrap().persistent_guard);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);

    // 模拟 Magpie 重启重写模型目录：全档位与自动压缩补丁都被抹掉。
    write_json(&catalog, &original);
    let msg = tick_env(&cfg, None).unwrap().expect("守护应补回");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    assert!(msg.contains("关闭自动压缩"), "msg={msg}");
    let cat = read_json(&catalog);
    let models = cat["models"].as_array().unwrap();
    assert!(models.iter().all(all_levels_done));
    assert!(models.iter().all(compact_done));
    // 原值记录保留，之后手动关闭仍能还原。
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_originals["m1"], vec!["low", "high"]);
    assert_eq!(state.auto_compact_originals["m1"], Some(Number::from(1234)));
    assert_eq!(tick_env(&cfg, None).unwrap(), None);

    apply_env(&cfg, LabFeature::AllReasoningLevels, false, None).unwrap();
    apply_env(&cfg, LabFeature::DisableAutoCompact, false, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    let efforts: Vec<&str> = levels
        .iter()
        .map(|l| l["effort"].as_str().unwrap())
        .collect();
    assert_eq!(efforts, vec!["low", "high"]);
    assert_eq!(cat["models"][0][AUTO_COMPACT_KEY], json!(1234));
    assert_eq!(tick_env(&cfg, None).unwrap(), None, "关闭后不应再补回");
}

#[test]
fn guard_tick_unlocks_new_model_added_by_magpie() {
    let dir = TempDir::new("guard-newmodel");
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &["low"])]);
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    // Magpie 重写目录并新增 m3：已解锁的 m1 保留，m3 未解锁。
    write_json(
        &catalog,
        &json!({"models": [
            model("m1", &["low", "medium", "high", "xhigh", "max", "ultra"]),
            model("m3", &["low"])
        ]}),
    );
    let msg = tick_env(&cfg, None).unwrap().expect("守护应解锁新模型");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    let cat = read_json(&catalog);
    let models = cat["models"].as_array().unwrap();
    assert!(models.iter().all(all_levels_done));
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_originals["m1"], vec!["low"]);
    assert_eq!(state.all_levels_originals["m3"], vec!["low"]);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn intent_is_remembered_and_status_stays_on_after_catalog_rewrite() {
    let dir = TempDir::new("guard-intent");
    let mut m1 = model("m1", &["low", "high"]);
    m1[AUTO_COMPACT_KEY] = json!(1234);
    let original = json!({"models": [m1.clone(), model("m2", &["low"])]});
    let (cfg, catalog) = setup(dir.path(), vec![m1, model("m2", &["low"])]);
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    apply_env(&cfg, LabFeature::DisableAutoCompact, true, None).unwrap();
    apply_env(&cfg, LabFeature::AllModelPersistent, true, None).unwrap();
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_enabled, Some(true));
    assert_eq!(state.auto_compact_enabled, Some(true));
    assert_eq!(state.all_model_persistent_enabled, Some(true));
    assert!(status_env(&cfg, None).unwrap().all_levels_on);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);

    // 模拟 Magpie 重启重写模型目录：所有补丁被抹掉，计数归零。
    write_json(&catalog, &original);
    let st = status_env(&cfg, None).unwrap();
    assert_eq!(st.all_levels_count, 0);
    assert_eq!(st.auto_compact_count, 0);
    assert_eq!(st.persistent_count, 0);
    assert!(st.all_levels_on, "意图应仍为开启");
    assert!(st.auto_compact_on, "意图应仍为开启");
    assert!(st.all_model_persistent_on, "意图应仍为开启");

    let msg = tick_env(&cfg, None).unwrap().expect("守护应按意图补回");
    for kw in ["全档位解锁", "关闭自动压缩", "全模型持续模式"] {
        assert!(msg.contains(kw), "msg={msg}");
    }
    let st = status_env(&cfg, None).unwrap();
    assert_eq!(st.all_levels_count, 2);
    assert_eq!(st.auto_compact_count, 2);
    assert_eq!(st.persistent_count, 2);
    assert!(st.all_levels_on && st.auto_compact_on && st.all_model_persistent_on);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn legacy_state_without_intent_flags_falls_back_and_migrates() {
    let dir = TempDir::new("guard-legacy");
    let (cfg, _catalog) = setup(dir.path(), vec![model("m1", &["low", "high"])]);
    write_json(
        &state_file(&cfg),
        &json!({
            "persistent_guard": true,
            "all_levels_originals": {"m1": ["low", "high"]},
            "auto_compact_originals": {},
            "effort_visibility_original": null
        }),
    );
    let st = status_env(&cfg, None).unwrap();
    assert!(st.all_levels_on, "旧版状态有原值记录应按开启推断");
    assert!(!st.auto_compact_on);
    assert!(st.all_model_persistent_on, "旧版状态守护开启应按开启推断");
    assert!(!st.effort_visibility);
    let msg = tick_env(&cfg, None).unwrap().expect("旧版状态也应补回");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    assert!(msg.contains("全模型持续模式"), "msg={msg}");
    // 首次守护把推断出的意图落盘，之后是显式记忆。
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_enabled, Some(true));
    assert_eq!(state.auto_compact_enabled, Some(false));
    assert_eq!(state.all_model_persistent_enabled, Some(true));
    assert_eq!(state.effort_visibility_enabled, Some(false));
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn enable_when_catalog_already_full_still_records_intent() {
    let dir = TempDir::new("guard-intent-noop");
    let full = model("m1", &["low", "medium", "high", "xhigh", "max", "ultra"]);
    let (cfg, catalog) = setup(dir.path(), vec![full]);
    let msg = apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    assert!(msg.contains("无需修改"), "msg={msg}");
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_enabled, Some(true));
    assert!(state.all_levels_originals.is_empty());
    assert!(status_env(&cfg, None).unwrap().all_levels_on);
    // Magpie 重写后只剩两档：意图仍在，守护按重写后的档位记原值并补回。
    write_json(
        &catalog,
        &json!({"models": [model("m1", &["low", "high"])]}),
    );
    let st = status_env(&cfg, None).unwrap();
    assert!(st.all_levels_on);
    assert_eq!(st.all_levels_count, 0);
    let msg = tick_env(&cfg, None).unwrap().expect("应按意图补回");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    assert!(
        read_json(&catalog)["models"][0]["supported_reasoning_levels"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| ["low", "medium", "high", "xhigh", "max", "ultra"]
                .contains(&l["effort"].as_str().unwrap()))
    );
    assert_eq!(
        load_state(&cfg).unwrap().all_levels_originals["m1"],
        vec!["low", "high"]
    );
    // 关闭：恢复为重写后记录的原始档位，意图置为关闭，守护不再补回。
    apply_env(&cfg, LabFeature::AllReasoningLevels, false, None).unwrap();
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.all_levels_enabled, Some(false));
    assert!(state.all_levels_originals.is_empty());
    assert!(!status_env(&cfg, None).unwrap().all_levels_on);
    let efforts: Vec<String> = read_json(&catalog)["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["effort"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(efforts, vec!["low".to_string(), "high".to_string()]);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn guard_tick_reapplies_visibility_when_settings_rewritten() {
    let dir = TempDir::new("guard-visibility");
    let exe = fake_exe(&dir.path().join("bin"), "codex.exe", "desc", false);
    let cfg = write_config(dir.path(), &closed_addr(), &slash_path(&exe));
    let catalog = dir.path().join("codex-home").join("magpie-models.json");
    write_codex_config(&dir.path().join("codex-home"), "magpie-models.json");
    write_json(&catalog, &json!({"models": [model("m1", &["low"])]}));
    write_json(&cfg.data.user_settings, &json!({"voice_enabled": true}));
    apply_env(&cfg, LabFeature::ForceEffortVisibility, true, None).unwrap();
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.effort_visibility_enabled, Some(true));
    let st = status_env(&cfg, None).unwrap();
    assert!(st.effort_visibility && st.effort_visibility_applied);
    // 模拟本地用户设置被重写：强制档位键丢失。
    write_json(&cfg.data.user_settings, &json!({"voice_enabled": true}));
    let st = status_env(&cfg, None).unwrap();
    assert!(st.effort_visibility, "意图应仍为开启");
    assert!(!st.effort_visibility_applied);
    let msg = tick_env(&cfg, None)
        .unwrap()
        .expect("守护应补回强制显示档位");
    assert!(msg.contains("强制显示全部思考档位"), "msg={msg}");
    let settings = read_json(&cfg.data.user_settings);
    assert_eq!(settings[VISIBILITY_KEY], forced_visibility());
    assert_eq!(settings["voice_enabled"], true);
    assert!(status_env(&cfg, None).unwrap().effort_visibility_applied);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
    // 关闭后不再补回。
    apply_env(&cfg, LabFeature::ForceEffortVisibility, false, None).unwrap();
    let state = load_state(&cfg).unwrap();
    assert_eq!(state.effort_visibility_enabled, Some(false));
    assert!(!status_env(&cfg, None).unwrap().effort_visibility);
    write_json(&cfg.data.user_settings, &json!({"voice_enabled": true}));
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn guard_tick_reorders_scrambled_catalog_and_keeps_originals() {
    let dir = TempDir::new("guard-reorder");
    let original = ["low", "high", "max", "ultra", "persistent"];
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &original)]);
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    // 模拟旧实现（TASK-253 线上目录形态）把 medium / xhigh 追加到 ultra 之后。
    let scrambled = [
        "low",
        "high",
        "max",
        "ultra",
        "medium",
        "xhigh",
        "persistent",
    ];
    write_json(&catalog, &json!({"models": [model("m1", &scrambled)]}));
    assert_eq!(status_env(&cfg, None).unwrap().all_levels_count, 0);
    let msg = tick_env(&cfg, None).unwrap().expect("守护应重排乱序档位");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    let efforts: Vec<&str> = levels
        .iter()
        .map(|l| l["effort"].as_str().unwrap())
        .collect();
    assert_eq!(
        efforts,
        vec![
            "low",
            "medium",
            "high",
            "xhigh",
            "max",
            "ultra",
            "persistent"
        ]
    );
    assert!(all_levels_done(&cat["models"][0]));
    // 既有原值记录不被乱序列表覆盖。
    assert_eq!(
        load_state(&cfg).unwrap().all_levels_originals["m1"],
        original.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    assert_eq!(status_env(&cfg, None).unwrap().all_levels_count, 1);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn guard_tick_skips_slugless_models_for_all_levels() {
    let dir = TempDir::new("guard-noslug");
    let slugless = json!({
        "base_instructions": "base",
        "supported_reasoning_levels": [{"effort": "low", "description": "orig-low"}]
    });
    let (cfg, catalog) = setup(dir.path(), vec![slugless]);
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    let before = fs::read(&catalog).unwrap();
    assert_eq!(
        tick_env(&cfg, None).unwrap(),
        None,
        "无 slug 模型不触发全档位补回"
    );
    assert_eq!(fs::read(&catalog).unwrap(), before);
    assert_eq!(status_env(&cfg, None).unwrap().all_levels_count, 0);
}

#[test]
fn dedupe_models_keeps_first_visible_entry_per_slug() {
    let mut cat = json!({"models": [
        {"slug": "m1", "visibility": "hide", "display_name": "后端副本"},
        {"slug": "m1", "visibility": "list", "display_name": "插件副本"},
        {"slug": "m2", "visibility": "list", "display_name": "m2 第一条"},
        {"slug": "m2", "visibility": "list", "display_name": "m2 第二条"},
        {"slug": "m3", "visibility": "hide", "display_name": "m3 隐藏1"},
        {"slug": "m3", "visibility": "hide", "display_name": "m3 隐藏2"},
        {"display_name": "无 slug 1"},
        {"slug": "", "display_name": "空 slug 1"},
        {"slug": "", "display_name": "空 slug 2"},
        {"display_name": "无 slug 2"}
    ]});
    assert_eq!(dedupe_models(&mut cat), 3);
    let models = cat["models"].as_array().unwrap();
    let names: Vec<&str> = models
        .iter()
        .map(|m| m["display_name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "插件副本",
            "m2 第一条",
            "m3 隐藏1",
            "无 slug 1",
            "空 slug 1",
            "空 slug 2",
            "无 slug 2"
        ]
    );
    assert_eq!(models[0]["visibility"], "list");
    assert_eq!(dedupe_models(&mut cat), 0);
    assert_eq!(dedupe_models(&mut json!({"models": "x"})), 0);
    assert_eq!(dedupe_models(&mut json!({})), 0);
}

#[test]
fn guard_tick_dedupes_and_reapplies_in_same_tick() {
    let dir = TempDir::new("guard-dedupe-reapply");
    let (cfg, catalog) = setup(
        dir.path(),
        vec![model("m1", &["low"]), model("m1", &["low"])],
    );
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    // 模拟 Magpie 重写：重复条目 + 档位被抹掉。
    write_json(
        &catalog,
        &json!({"models": [model("m1", &["low"]), model("m1", &["low"])]}),
    );
    let msg = tick_env(&cfg, None).unwrap().expect("应去重并补回");
    assert!(msg.contains("模型目录去重"), "msg={msg}");
    assert!(msg.contains("全档位解锁"), "msg={msg}");
    let cat = read_json(&catalog);
    let models = cat["models"].as_array().unwrap();
    assert_eq!(models.len(), 1);
    assert!(all_levels_done(&models[0]));
}

#[test]
fn guard_tick_dedupes_duplicated_catalog_and_writes_backup() {
    let dir = TempDir::new("guard-dedupe");
    let mut visible = model("m1", &["low", "high"]);
    visible["visibility"] = json!("list");
    let mut hidden = visible.clone();
    hidden["visibility"] = json!("hide");
    hidden["priority"] = json!(2);
    let (cfg, catalog) = setup(dir.path(), vec![visible.clone(), visible, hidden]);
    write_json(
        &state_file(&cfg),
        &json!({
            "persistent_guard": false,
            "all_model_persistent_enabled": false,
            "all_levels_enabled": false,
            "auto_compact_enabled": false,
            "effort_visibility_enabled": false
        }),
    );
    let msg = tick_env(&cfg, None).unwrap().expect("应去重");
    assert!(msg.contains("模型目录去重"), "msg={msg}");
    assert!(msg.contains("2"), "msg={msg}");
    let cat = read_json(&catalog);
    let models = cat["models"].as_array().unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0]["slug"], "m1");
    assert_eq!(models[0]["visibility"], "list");
    assert_eq!(backups(&catalog).len(), 1);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}
