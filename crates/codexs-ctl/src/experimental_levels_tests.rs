//! 思考档位官方顺序重排与全档位解锁测试（`experimental_levels` 的子模块，TASK-254）。

use super::*;

fn efforts_of_levels(levels: &[Value]) -> Vec<&str> {
    levels
        .iter()
        .map(|l| l["effort"].as_str().unwrap())
        .collect()
}

fn level_desc<'a>(levels: &'a [Value], effort: &str) -> &'a str {
    levels.iter().find(|l| l["effort"] == effort).unwrap()["description"]
        .as_str()
        .unwrap()
}

#[test]
fn all_reasoning_levels_on_off_restores_originals() {
    let dir = TempDir::new("levels");
    let (cfg, catalog) = setup(
        dir.path(),
        vec![
            model("m1", &["low", "high"]),
            model("m2", &["low", "medium", "high", "xhigh", "max", "ultra"]),
        ],
    );
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(
        efforts_of_levels(levels),
        vec!["low", "medium", "high", "xhigh", "max", "ultra"]
    );
    assert_eq!(level_desc(levels, "medium"), "d-medium");
    assert_eq!(level_desc(levels, "xhigh"), "d-xhigh");
    assert_eq!(level_desc(levels, "low"), "orig-low");
    assert_eq!(level_desc(levels, "high"), "orig-high");
    let state = load_state(&cfg).unwrap();
    assert_eq!(
        state.all_levels_originals["m1"],
        vec!["low".to_string(), "high".to_string()]
    );
    assert!(!state.all_levels_originals.contains_key("m2"));
    let n = backups(&catalog).len();
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    assert_eq!(backups(&catalog).len(), n);
    apply_env(&cfg, LabFeature::AllReasoningLevels, false, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(efforts_of_levels(levels), vec!["low", "high"]);
    assert_eq!(levels[0]["description"], "orig-low");
    assert!(load_state(&cfg).unwrap().all_levels_originals.is_empty());
}

#[test]
fn all_reasoning_levels_adds_missing_levels_in_canonical_order_with_persistent() {
    let dir = TempDir::new("levels-fill");
    let original = ["low", "high", "max", "ultra", "persistent"];
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &original)]);
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(
        efforts_of_levels(levels),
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
    assert_eq!(level_desc(levels, "medium"), "d-medium");
    assert_eq!(level_desc(levels, "xhigh"), "d-xhigh");
    assert_eq!(level_desc(levels, "low"), "orig-low");
    assert_eq!(level_desc(levels, "persistent"), "orig-persistent");
    assert_eq!(
        load_state(&cfg).unwrap().all_levels_originals["m1"],
        original.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    apply_env(&cfg, LabFeature::AllReasoningLevels, false, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(efforts_of_levels(levels), original.to_vec());
}

#[test]
fn all_reasoning_levels_reorders_scrambled_levels_to_canonical_order() {
    let dir = TempDir::new("levels-reorder");
    // TASK-253 上线后的真实目录形态：插件原档 low, high, max, ultra, persistent，
    // 旧实现把 medium / xhigh 追加在 ultra 之后，滑块标签因此错位。
    let scrambled = [
        "low",
        "high",
        "max",
        "ultra",
        "medium",
        "xhigh",
        "persistent",
    ];
    let (cfg, catalog) = setup(dir.path(), vec![model("m1", &scrambled)]);
    assert!(!all_levels_done(&read_json(&catalog)["models"][0]));
    apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(
        efforts_of_levels(levels),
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
    // 已有条目原样保留（描述不动）。
    assert_eq!(level_desc(levels, "low"), "orig-low");
    assert_eq!(level_desc(levels, "medium"), "orig-medium");
    assert_eq!(level_desc(levels, "xhigh"), "orig-xhigh");
    assert_eq!(level_desc(levels, "persistent"), "orig-persistent");
    // 原值记录开启前的乱序列表，关闭后按原顺序恢复。
    assert_eq!(
        load_state(&cfg).unwrap().all_levels_originals["m1"],
        scrambled.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    apply_env(&cfg, LabFeature::AllReasoningLevels, false, None).unwrap();
    let cat = read_json(&catalog);
    let levels = cat["models"][0]["supported_reasoning_levels"]
        .as_array()
        .unwrap();
    assert_eq!(efforts_of_levels(levels), scrambled.to_vec());
}

#[test]
fn all_reasoning_levels_skips_models_without_slug() {
    let dir = TempDir::new("levels-noslug");
    let slugless = json!({
        "base_instructions": "base",
        "supported_reasoning_levels": [{"effort": "low", "description": "orig-low"}]
    });
    let (cfg, catalog) = setup(dir.path(), vec![slugless]);
    let msg = apply_env(&cfg, LabFeature::AllReasoningLevels, true, None).unwrap();
    assert!(msg.contains("无需修改"), "msg={msg}");
    let cat = read_json(&catalog);
    assert_eq!(
        efforts_of_levels(
            cat["models"][0]["supported_reasoning_levels"]
                .as_array()
                .unwrap()
        ),
        vec!["low"]
    );
    assert!(load_state(&cfg).unwrap().all_levels_originals.is_empty());
    assert_eq!(backups(&catalog).len(), 0);
    assert_eq!(status_env(&cfg, None).unwrap().all_levels_count, 0);
    assert_eq!(tick_env(&cfg, None).unwrap(), None);
}

#[test]
fn canonical_levels_reorders_dedupes_and_keeps_unknown_entries_at_end() {
    let current = vec![
        json!({"effort": "high", "description": "h1"}),
        json!({"effort": "custom", "description": "c"}),
        json!({"effort": "minimal", "description": "m"}),
        json!({"effort": "high", "description": "h2"}),
        json!({"effort": "low", "description": "l"}),
        json!({"description": "no-effort"}),
        json!("junk"),
        json!({"effort": "persistent", "description": "p", "extra": 1}),
    ];
    let out = canonical_levels(&current, None);
    let efforts: Vec<Option<&str>> = out
        .iter()
        .map(|l| l.get("effort").and_then(Value::as_str))
        .collect();
    assert_eq!(
        efforts,
        vec![
            Some("minimal"),
            Some("low"),
            Some("medium"),
            Some("high"),
            Some("xhigh"),
            Some("max"),
            Some("ultra"),
            Some("persistent"),
            Some("custom"),
            None,
            None
        ]
    );
    assert_eq!(out[3]["description"], "h1");
    assert_eq!(out[7]["extra"], 1);
    assert_eq!(out[2]["description"], "");
    assert_eq!(out[8]["description"], "c");
    assert_eq!(out[9]["description"], "no-effort");
    assert_eq!(out[10], json!("junk"));
    // none / minimal / persistent 不补，只补 LEVEL_ORDER 六档。
    let only_low = vec![json!({"effort": "low", "description": "l"})];
    let out = canonical_levels(&only_low, None);
    assert_eq!(
        out.iter()
            .map(|l| l["effort"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["low", "medium", "high", "xhigh", "max", "ultra"]
    );
    assert!(canonical_levels(&[], None).len() == 6);
}

#[test]
fn all_levels_done_requires_canonical_order_without_duplicates() {
    let done = |efforts: &[&str]| all_levels_done(&model("m", efforts));
    assert!(done(&["low", "medium", "high", "xhigh", "max", "ultra"]));
    assert!(done(&[
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent"
    ]));
    assert!(done(&[
        "minimal",
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent"
    ]));
    assert!(done(&[
        "low", "medium", "high", "xhigh", "max", "ultra", "custom"
    ]));
    // 乱序（旧实现把 medium / xhigh 追加到 ultra 之后）判未完成。
    assert!(!done(&["low", "high", "max", "ultra", "medium", "xhigh"]));
    assert!(!done(&[
        "low",
        "high",
        "max",
        "ultra",
        "medium",
        "xhigh",
        "persistent"
    ]));
    assert!(!done(&["low", "medium", "high", "xhigh", "max"]));
    assert!(!done(&[
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
        "persistent"
    ]));
    assert!(!done(&[
        "low", "medium", "high", "xhigh", "max", "ultra", "low"
    ]));
    assert!(!done(&[
        "low", "minimal", "medium", "high", "xhigh", "max", "ultra"
    ]));
    assert!(!done(&[
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
        "ultra"
    ]));
}
