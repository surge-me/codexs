//! pages_lab 的单元测试：导航元数据、状态提示文案、开关判定、底部路径与侧栏搜索。

use codexs_ctl::experimental::{LabFeature, LabStatus};

use super::*;
use crate::nav::Page;

fn sample_status() -> LabStatus {
    LabStatus {
        catalog_path: Some("data/model_catalog.json".to_string()),
        catalog_error: None,
        model_count: 3,
        persistent_count: 1,
        all_levels_count: 2,
        auto_compact_count: 3,
        codex_exe: Some("codex.exe".to_string()),
        codex_exe_error: None,
        persistent_guard: true,
        all_model_persistent_on: false,
        all_levels_on: false,
        auto_compact_on: false,
        effort_visibility: false,
        effort_visibility_applied: false,
    }
}

#[test]
fn page_from_name_and_nav_metadata() {
    assert_eq!(Page::from_name("lab"), Some(Page::Lab));
    assert_eq!(Page::Lab.nav_label(), "实验性功能");
    assert_eq!(Page::Lab.title(), "实验性功能");
    let subtitle = Page::Lab.subtitle();
    assert!(
        subtitle.contains("非官方"),
        "subtitle 应说明非官方：{subtitle}"
    );
    assert!(
        subtitle.contains("备份"),
        "subtitle 应说明自动备份：{subtitle}"
    );
    assert!(
        subtitle.contains("还原"),
        "subtitle 应说明可还原：{subtitle}"
    );
    let aliases = Page::Lab.search_aliases();
    for alias in [
        "实验性功能",
        "实验室",
        "魔法",
        "持续模式",
        "全模型",
        "档位",
        "自动压缩",
        "lab",
    ] {
        assert!(aliases.contains(&alias), "实验性功能页缺少别名：{alias}");
    }
}

#[test]
fn features_page_renamed_to_official_switches() {
    assert_eq!(Page::Features.nav_label(), "官方功能开关");
    let subtitle = Page::Features.subtitle();
    assert!(
        subtitle.contains("官方"),
        "官方功能开关 subtitle 应说明官方口径：{subtitle}"
    );
    assert!(
        !subtitle.contains("实验功能"),
        "官方功能开关 subtitle 不应再写实验功能：{subtitle}"
    );
    let group = Page::NAV_GROUPS
        .iter()
        .find(|(name, _)| *name == "功能开关")
        .expect("应有功能开关分组");
    assert_eq!(
        group.1,
        &[Page::Features, Page::Lab][..],
        "实验性功能应与官方功能开关同组"
    );
    assert_eq!(Page::Lab.icon(), crate::theme::Icon::Sliders);
}

#[test]
fn lab_categories_cover_every_feature_once() {
    let listed: Vec<LabFeature> = LAB_CATEGORIES
        .iter()
        .flat_map(|(_, features)| features.iter().copied())
        .collect();
    assert_eq!(listed.len(), LabFeature::ALL.len());
    for feature in LabFeature::ALL {
        let count = listed.iter().filter(|f| **f == feature).count();
        assert_eq!(count, 1, "{feature:?} 应恰好出现在一个分类里");
    }
    assert!(LAB_CATEGORIES.iter().all(|(name, _)| !name.is_empty()));
}

#[test]
fn info_bar_states_unofficial_backup_and_restore() {
    assert!(INFO_BAR.contains("非官方"));
    assert!(INFO_BAR.contains("自动备份"));
    assert!(INFO_BAR.contains("还原"));
    assert!(INFO_BAR.contains("Codexs"));
}

#[test]
fn short_note_stays_under_thirty_chars_and_keeps_keywords() {
    assert!(
        SHORT_NOTE.chars().count() <= 30,
        "常驻短句应 ≤30 字：{} 字",
        SHORT_NOTE.chars().count()
    );
    for kw in ["非官方", "备份", "还原"] {
        assert!(SHORT_NOTE.contains(kw), "短句缺少关键词 {kw}：{SHORT_NOTE}");
    }
}

#[test]
fn enabled_count_counts_intent_flags() {
    let status = sample_status();
    assert_eq!(enabled_count(&status), 1, "示例状态只开了守护");
    let mut all_on = sample_status();
    all_on.all_model_persistent_on = true;
    all_on.all_levels_on = true;
    all_on.auto_compact_on = true;
    all_on.effort_visibility = true;
    assert_eq!(enabled_count(&all_on), 5);
    let mut none = sample_status();
    none.persistent_guard = false;
    assert_eq!(enabled_count(&none), 0);
}

#[test]
fn short_state_shows_compact_counts_and_guard_words() {
    let status = sample_status();
    assert_eq!(
        short_state(&LabFeature::AllModelPersistent, &status),
        "已启用 1/3 个模型"
    );
    assert_eq!(
        short_state(&LabFeature::AllReasoningLevels, &status),
        "已解锁 2/3 个模型"
    );
    assert_eq!(
        short_state(&LabFeature::DisableAutoCompact, &status),
        "已关闭 3/3 个模型"
    );
    assert_eq!(short_state(&LabFeature::PersistentGuard, &status), "守护中");
    assert_eq!(
        short_state(&LabFeature::ForceEffortVisibility, &status),
        "未全开"
    );
    let mut guard_off = sample_status();
    guard_off.persistent_guard = false;
    assert_eq!(
        short_state(&LabFeature::PersistentGuard, &guard_off),
        "未开启"
    );
    let mut applied = sample_status();
    applied.effort_visibility = true;
    applied.effort_visibility_applied = true;
    assert_eq!(
        short_state(&LabFeature::ForceEffortVisibility, &applied),
        "已全开"
    );
    let mut covered = sample_status();
    covered.effort_visibility = true;
    assert_eq!(
        short_state(&LabFeature::ForceEffortVisibility, &covered),
        "被覆盖"
    );
    for feature in LabFeature::ALL {
        let text = short_state(&feature, &status);
        assert!(
            text.chars().count() <= 20,
            "{feature:?} 短计数应 ≤20 字：{text}"
        );
    }
}

#[test]
fn experimental_scope_note_covers_catalog_old_threads_restart_and_unlisted() {
    for kw in ["模型目录", "旧线程", "重启", "目录外"] {
        assert!(
            EXPERIMENTAL_SCOPE_NOTE.contains(kw),
            "作用范围说明缺少关键词 {kw}：{EXPERIMENTAL_SCOPE_NOTE}"
        );
    }
    assert!(EXPERIMENTAL_SCOPE_NOTE.contains("model_catalog_json"));
    assert!(EXPERIMENTAL_SCOPE_NOTE.contains("persistent"));
    assert!(EXPERIMENTAL_SCOPE_NOTE.contains("10 秒"));
    assert!(EXPERIMENTAL_SCOPE_NOTE.contains("experimental_state.json"));
}

#[test]
fn state_hints_match_status_counts() {
    let status = sample_status();
    assert_eq!(
        state_hint(&LabFeature::AllModelPersistent, &status),
        "已启用 1/3 个模型；先关闭持续模式守护再切换"
    );
    let mut unlocked = sample_status();
    unlocked.persistent_guard = false;
    assert_eq!(
        state_hint(&LabFeature::AllModelPersistent, &unlocked),
        "已启用 1/3 个模型"
    );
    assert_eq!(
        state_hint(&LabFeature::AllReasoningLevels, &status),
        "2/3 个模型已解锁"
    );
    assert_eq!(
        state_hint(&LabFeature::DisableAutoCompact, &status),
        "3/3 个模型已关闭"
    );
    assert_eq!(
        state_hint(&LabFeature::PersistentGuard, &status),
        "开启后每 10 秒检查模型目录，已开启的持续模式、全档位解锁、关闭自动压缩、强制显示档位被覆盖会自动补回"
    );
    assert_eq!(
        state_hint(&LabFeature::ForceEffortVisibility, &status),
        "本地用户设置里的可用档位：未全开"
    );
    let mut applied = sample_status();
    applied.effort_visibility = true;
    applied.effort_visibility_applied = true;
    assert_eq!(
        state_hint(&LabFeature::ForceEffortVisibility, &applied),
        "已开启（本地用户设置里的可用档位：已全开）"
    );
    let mut covered = sample_status();
    covered.effort_visibility = true;
    assert_eq!(
        state_hint(&LabFeature::ForceEffortVisibility, &covered),
        "已开启（本地用户设置被覆盖，守护会自动补回）"
    );
    // 意图开启：目录计数为 0 也显示已开启，并提示守护会补回。
    let mut wiped = sample_status();
    wiped.all_levels_on = true;
    wiped.all_levels_count = 0;
    wiped.auto_compact_on = true;
    wiped.auto_compact_count = 0;
    wiped.all_model_persistent_on = true;
    wiped.persistent_count = 0;
    assert_eq!(
        state_hint(&LabFeature::AllReasoningLevels, &wiped),
        "已开启（目录被覆盖，当前 0/3 生效，守护会自动补回）"
    );
    assert_eq!(
        state_hint(&LabFeature::DisableAutoCompact, &wiped),
        "已开启（目录被覆盖，当前 0/3 生效，守护会自动补回）"
    );
    assert_eq!(
        state_hint(&LabFeature::AllModelPersistent, &wiped),
        "已开启（目录被覆盖，当前 0/3 生效，守护会自动补回）；先关闭持续模式守护再切换"
    );
    let mut full = sample_status();
    full.all_levels_on = true;
    full.all_levels_count = 3;
    assert_eq!(
        state_hint(&LabFeature::AllReasoningLevels, &full),
        "已开启（3/3 个模型当前生效）"
    );
}

#[test]
fn enabled_flags_follow_intent_not_catalog_counts() {
    let status = sample_status();
    assert!(!is_enabled(&LabFeature::AllModelPersistent, &status));
    assert!(!is_enabled(&LabFeature::AllReasoningLevels, &status));
    assert!(!is_enabled(&LabFeature::DisableAutoCompact, &status));
    assert!(is_enabled(&LabFeature::PersistentGuard, &status));
    assert!(!is_enabled(&LabFeature::ForceEffortVisibility, &status));
    // 计数全满但意图未记录为开启：开关仍显示关（旧版状态按原值推断，不会凭空点亮）。
    let mut counts_full = sample_status();
    counts_full.persistent_count = 3;
    counts_full.all_levels_count = 3;
    counts_full.auto_compact_count = 3;
    assert!(!is_enabled(&LabFeature::AllModelPersistent, &counts_full));
    assert!(!is_enabled(&LabFeature::AllReasoningLevels, &counts_full));
    assert!(!is_enabled(&LabFeature::DisableAutoCompact, &counts_full));
    // 意图开启但目录被重写（计数 0/0）：开关仍显示开。
    let mut intent_only = LabStatus {
        model_count: 0,
        persistent_count: 0,
        all_levels_count: 0,
        auto_compact_count: 0,
        all_model_persistent_on: true,
        all_levels_on: true,
        auto_compact_on: true,
        effort_visibility: true,
        ..sample_status()
    };
    assert!(is_enabled(&LabFeature::AllModelPersistent, &intent_only));
    assert!(is_enabled(&LabFeature::AllReasoningLevels, &intent_only));
    assert!(is_enabled(&LabFeature::DisableAutoCompact, &intent_only));
    assert!(is_enabled(&LabFeature::ForceEffortVisibility, &intent_only));
    intent_only.all_levels_on = false;
    assert!(!is_enabled(&LabFeature::AllReasoningLevels, &intent_only));
}

#[test]
fn every_lab_feature_has_label_key_and_description() {
    assert_eq!(LabFeature::ALL.len(), 5);
    for feature in LabFeature::ALL {
        assert!(!feature.key().trim().is_empty(), "存在空 key");
        assert!(
            !feature.label().trim().is_empty(),
            "{} 缺中文名",
            feature.key()
        );
        assert!(
            !describe(&feature).trim().is_empty(),
            "{} 缺说明",
            feature.key()
        );
    }
}

#[test]
fn footer_lines_show_paths_or_errors() {
    let status = sample_status();
    let (catalog, exe) = footer_lines(&status);
    assert_eq!(catalog, "模型目录：data/model_catalog.json");
    assert_eq!(exe, "codex.exe：codex.exe");
    let mut bad = sample_status();
    bad.catalog_error = Some("目录不存在".to_string());
    bad.codex_exe_error = Some("找不到 codex.exe".to_string());
    let (catalog, exe) = footer_lines(&bad);
    assert!(catalog.contains("读取失败") && catalog.contains("目录不存在"));
    assert!(exe.contains("找不到 codex.exe"));
    let missing = LabStatus {
        catalog_path: None,
        codex_exe: None,
        ..sample_status()
    };
    let (catalog, exe) = footer_lines(&missing);
    assert_eq!(catalog, "模型目录：未配置");
    assert_eq!(exe, "codex.exe：未找到");
}

#[test]
fn lab_state_default_and_loaded() {
    let state = LabState::default();
    assert!(state.status.is_none());
    assert!(state.pending.is_none());
    assert!(!state.guard_inflight);
    assert!(state.last_guard.is_none());
    assert!(state.guard_error.is_none());
    assert!(state.last_guard_error.is_none());
    assert!(!state.loaded());
    let loading = LabState {
        status: Some(Err(String::new())),
        ..LabState::default()
    };
    assert!(!loading.loaded(), "空错误串是加载中占位");
    let failed = LabState {
        status: Some(Err("boom".to_string())),
        ..LabState::default()
    };
    assert!(failed.loaded());
    let ok = LabState {
        status: Some(Ok(sample_status())),
        ..LabState::default()
    };
    assert!(ok.loaded());
}

#[test]
fn sidebar_search_reaches_lab_page() {
    for query in [
        "实验性功能",
        "实验室",
        "魔法",
        "持续模式",
        "全模型",
        "档位",
        "自动压缩",
        "lab",
    ] {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Lab),
            "「{query}」未命中实验性功能页"
        );
    }
    let hits = crate::nav::search("官方功能开关", 20);
    assert!(
        hits.iter().any(|entry| entry.page == Page::Features),
        "「官方功能开关」未命中官方功能开关页"
    );
}

#[test]
fn guard_dispatch_and_apply_guards() {
    let now = Instant::now();
    assert!(guard_due(None, now, false, false, false));
    assert!(
        !guard_due(None, now, false, true, false),
        "pending 时不派发"
    );
    assert!(!guard_due(None, now, true, false, false), "在途时不派发");
    assert!(!guard_due(None, now, false, false, true), "忙时不派发");
    assert!(!guard_due(
        Some(now),
        now + Duration::from_secs(9),
        false,
        false,
        false
    ));
    assert!(guard_due(
        Some(now),
        now + Duration::from_secs(10),
        false,
        false,
        false
    ));
    assert!(can_start_apply(false, false));
    assert!(!can_start_apply(true, false));
    assert!(!can_start_apply(false, true));
}

#[test]
fn guard_locked_switch_and_error_throttle() {
    let status = sample_status();
    assert!(!switch_editable(
        &LabFeature::AllModelPersistent,
        &status,
        false
    ));
    assert!(!switch_editable(
        &LabFeature::AllModelPersistent,
        &status,
        true
    ));
    assert!(switch_editable(
        &LabFeature::AllReasoningLevels,
        &status,
        false
    ));
    let mut unlocked = sample_status();
    unlocked.persistent_guard = false;
    assert!(switch_editable(
        &LabFeature::AllModelPersistent,
        &unlocked,
        false
    ));

    let base = Instant::now();
    let mut pending = None;
    let mut last = None;
    assert_eq!(take_guard_error(&mut pending, &mut last, base), None);
    pending = Some("持续模式守护失败：boom".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base).as_deref(),
        Some("持续模式守护失败：boom")
    );
    assert!(pending.is_none());
    pending = Some("第二次".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base + Duration::from_secs(59)),
        None
    );
    assert!(pending.is_none());
    pending = Some("第三次".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base + Duration::from_secs(60)).as_deref(),
        Some("第三次")
    );
}
