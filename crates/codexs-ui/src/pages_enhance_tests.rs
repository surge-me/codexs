//! pages_enhance 的单元测试：导航元数据、状态文案、设置摘要、预览文本、守护节流与状态。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use codexs_core::enhance::{ContinuityStatus, EnhanceStatus};
use serde_json::{Map, Value};

use crate::ff_ui::PillKind;
use crate::nav::Page;
use crate::pages_enhance::*;

fn obj(text: &str) -> Map<String, Value> {
    serde_json::from_str::<Map<String, Value>>(text).expect("测试 JSON 应为对象")
}

fn sample_status() -> EnhanceStatus {
    let target = PathBuf::from("codex-home").join("AGENTS.md");
    EnhanceStatus {
        enabled: true,
        state_error: None,
        doc_error: None,
        instruction: Some("## 个性化增强（Codexs）".to_string()),
        target_path: target.clone(),
        resolved_path: target,
        block_present: true,
        in_sync: true,
        error: None,
    }
}

fn sample_continuity() -> ContinuityStatus {
    ContinuityStatus {
        enabled: true,
        block_present: true,
        in_sync: true,
        state_error: None,
        error: None,
    }
}

#[test]
fn enhance_pages_nav_metadata() {
    assert_eq!(Page::from_name("enhance"), Some(Page::Personalization));
    assert_eq!(
        Page::from_name("personalization"),
        Some(Page::Personalization)
    );
    assert_eq!(Page::from_name("continuity"), Some(Page::Continuity));
    assert_eq!(Page::Personalization.nav_label(), "个性化增强");
    assert_eq!(Page::Continuity.nav_label(), "压缩续接");
    assert_eq!(Page::Personalization.title(), "个性化增强");
    assert_eq!(Page::Continuity.title(), "压缩续接");
    let subtitle = Page::Personalization.subtitle();
    assert!(
        subtitle.contains("个性化") && subtitle.contains("AGENTS.md"),
        "个性化增强 subtitle 应说明个性化与 AGENTS.md：{subtitle}"
    );
    let subtitle = Page::Continuity.subtitle();
    assert!(
        subtitle.contains("压缩续接")
            && subtitle.contains("接续状态")
            && subtitle.contains("AGENTS.md"),
        "压缩续接 subtitle 应说明接续状态与 AGENTS.md：{subtitle}"
    );
    let aliases = Page::Personalization.search_aliases();
    for alias in [
        "增强",
        "增强设置",
        "个性化",
        "个人化",
        "personality",
        "enhance",
        "enhanced settings",
    ] {
        assert!(aliases.contains(&alias), "个性化增强页缺少别名：{alias}");
    }
    let aliases = Page::Continuity.search_aliases();
    for alias in ["压缩续接", "续接", "上下文压缩", "continuity", "compaction"] {
        assert!(aliases.contains(&alias), "压缩续接页缺少别名：{alias}");
    }
    assert_eq!(Page::Personalization.icon(), crate::theme::Icon::Sliders);
    assert_eq!(Page::Continuity.icon(), crate::theme::Icon::Sliders);
    let group = Page::NAV_GROUPS
        .iter()
        .find(|(name, _)| *name == "增强功能")
        .expect("应有增强功能分组");
    assert_eq!(group.1, &[Page::Personalization, Page::Continuity]);
    let switch_group = Page::NAV_GROUPS
        .iter()
        .find(|(name, _)| *name == "功能开关")
        .expect("应有功能开关分组");
    assert_eq!(switch_group.1, &[Page::Features, Page::Lab]);
}

#[test]
fn sidebar_search_reaches_enhance_pages() {
    for query in [
        "增强",
        "增强设置",
        "个性化",
        "个人化",
        "personality",
        "enhance",
        "enhanced settings",
    ] {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Personalization),
            "「{query}」未命中个性化增强页"
        );
    }
    for query in ["压缩续接", "续接", "上下文压缩", "continuity", "compaction"] {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Continuity),
            "「{query}」未命中压缩续接页"
        );
    }
}

#[test]
fn enhance_state_loaded_flags_distinguish_placeholder_and_result() {
    let mut state = EnhanceState::default();
    assert!(!state.loaded());
    assert!(!state.continuity_loaded());
    state.status = Some(Err(String::new()));
    state.continuity = Some(Err(String::new()));
    assert!(!state.loaded(), "加载中占位不算已加载");
    assert!(!state.continuity_loaded(), "加载中占位不算已加载");
    state.status = Some(Ok(sample_status()));
    assert!(state.loaded());
    assert!(!state.continuity_loaded(), "两个页面各自判定就绪");
    state.continuity = Some(Ok(sample_continuity()));
    assert!(state.continuity_loaded());
    state.status = Some(Err("读取失败".to_string()));
    assert!(state.loaded(), "有错误信息也算已返回");
}

#[test]
fn continuity_preview_hints_match_page_semantics() {
    use crate::pages_enhance_continuity::CONTINUITY_OFF_HINT;
    assert!(CONTINUITY_OFF_HINT.contains("已关闭"));
    assert!(CONTINUITY_OFF_HINT.contains("续接"));
    assert!(!CONTINUITY_OFF_HINT.contains("默认"));
    // 续接指令预览与 core 渲染同源，含「接续状态」。
    let instruction = codexs_core::enhance::render_continuity_instruction();
    assert!(instruction.contains("上下文压缩续接（Codexs）"));
    assert!(instruction.contains("## 接续状态"));
}

#[test]
fn search_index_has_enhance_page_entries() {
    for (query, label) in [
        ("个性化增强", "个性化增强"),
        ("立即同步个性化增强", "立即同步个性化增强"),
    ] {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Personalization && entry.label == label),
            "「{query}」未命中个性化增强页的 {label} 索引条目"
        );
    }
    for (query, label) in [
        ("压缩续接", "压缩续接"),
        ("开启压缩续接", "开启压缩续接"),
        ("关闭压缩续接", "关闭压缩续接"),
        ("立即同步压缩续接", "立即同步压缩续接"),
    ] {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Continuity && entry.label == label),
            "「{query}」未命中压缩续接页的 {label} 索引条目"
        );
    }
}

#[test]
fn info_bar_names_disguised_backend_and_managed_block() {
    assert!(INFO_BAR.contains("伪后端（伪装的后端）"));
    assert!(!INFO_BAR.contains("假后端"), "说明条不应写「假后端」");
    assert!(INFO_BAR.contains("AGENTS.md"));
    assert!(INFO_BAR.contains("个性化"));
    for kw in [
        "温暖",
        "热情",
        "表情符号",
        "可视化回答",
        "条理清晰",
        "自定义指令",
    ] {
        assert!(INFO_BAR.contains(kw), "说明条缺少关键词 {kw}");
    }
}

#[test]
fn status_line_covers_synced_unsynced_disabled_and_error() {
    let synced = sample_status();
    assert!(status_line(&synced).contains("已生效并同步"));

    let mut unsynced = sample_status();
    unsynced.in_sync = false;
    unsynced.block_present = false;
    let text = status_line(&unsynced);
    assert!(text.contains("未同步"), "未同步状态文案不符：{text}");
    assert!(text.contains("10 秒"), "未同步状态应说明守护：{text}");

    let mut disabled = sample_status();
    disabled.enabled = false;
    disabled.in_sync = false;
    assert!(status_line(&disabled).contains("已关闭"));

    let mut broken = sample_status();
    broken.error = Some("AGENTS.md 中 Codexs 托管块标记异常".to_string());
    let text = status_line(&broken);
    assert!(text.starts_with("出错："), "出错状态文案不符：{text}");
    assert!(text.contains("标记异常"));

    let mut state_bad = sample_status();
    state_bad.state_error = Some("解析 enhance_state.json 失败".to_string());
    assert!(status_line(&state_bad).contains("出错："));
    let mut doc_bad = sample_status();
    doc_bad.doc_error = Some("解析 fake_personalization.json 失败".to_string());
    assert!(status_line(&doc_bad).contains("出错："));
}

#[test]
fn error_lines_list_each_non_empty_error() {
    let clean = sample_status();
    assert!(error_lines(&clean).is_empty());

    let mut broken = sample_status();
    broken.state_error = Some("状态损坏".to_string());
    broken.doc_error = Some("文档损坏".to_string());
    broken.error = Some("标记异常".to_string());
    let lines = error_lines(&broken);
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("状态文件错误") && lines[0].contains("状态损坏"));
    assert!(lines[1].contains("个性化文档错误") && lines[1].contains("文档损坏"));
    assert!(lines[2].contains("错误：") && lines[2].contains("标记异常"));
}

#[test]
fn target_lines_note_symlink_and_ignore_verbatim_prefix() {
    let same = sample_status();
    let (target, note) = target_lines(&same);
    assert_eq!(
        target,
        PathBuf::from("codex-home")
            .join("AGENTS.md")
            .display()
            .to_string()
    );
    assert!(note.is_none());

    let mut linked = sample_status();
    linked.resolved_path = PathBuf::from("real-codex-home").join("AGENTS.md");
    let (_, note) = target_lines(&linked);
    let note = note.expect("不同路径应注明符号链接");
    assert!(
        note.contains("符号链接 → 真实文件"),
        "符号链接说明不符：{note}"
    );
    assert!(note.contains("real-codex-home"));

    let mut prefixed = sample_status();
    prefixed.resolved_path = PathBuf::from("\\\\?\\codex-home\\AGENTS.md");
    let (_, note) = target_lines(&prefixed);
    assert!(
        note.is_none(),
        "仅 Windows \\\\?\\ 前缀差异不应误报符号链接"
    );
}

#[test]
fn personalization_summary_defaults_and_field_mapping() {
    let rows = personalization_summary(&Map::new(), &Map::new());
    assert_eq!(rows.len(), 7);
    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, SUMMARY_LABELS);
    let values: Vec<&str> = rows.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(
        values,
        vec![
            "默认",
            "默认",
            "默认",
            "默认",
            "丰富（默认）",
            "默认",
            "默认"
        ]
    );

    let doc = obj(r#"{
            "personality_type_selection": "cynic",
            "personality_traits": {
                "warm": "less",
                "enthusiastic": "more",
                "emoji": "less",
                "scannable": "more"
            },
            "traits_model_message": "  回答尽量简短  ",
            "responsePresentation": "standard"
        }"#);
    let rows = personalization_summary(&doc, &Map::new());
    let values: Vec<&str> = rows.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(
        values,
        vec![
            "愤世嫉俗",
            "更少",
            "更多",
            "更少",
            "标准",
            "更多",
            "回答尽量简短"
        ]
    );

    let settings = obj(r#"{"response_presentation": {"mode": "rich"}}"#);
    let rows = personalization_summary(&doc, &settings);
    assert_eq!(rows[4].1, "丰富（默认）");
    let settings = obj(r#"{"response_presentation": "standard"}"#);
    let rows = personalization_summary(&doc, &settings);
    assert_eq!(rows[4].1, "标准");

    let odd = obj(r#"{
            "personality_type_selection": "pirate",
            "personality_traits": {"warm": "default", "enthusiastic": "extreme"}
        }"#);
    let rows = personalization_summary(&odd, &Map::new());
    assert_eq!(rows[0].1, "pirate");
    assert_eq!(rows[1].1, "默认");
    assert_eq!(rows[2].1, "默认");
}

#[test]
fn preview_for_prefers_status_instruction_and_explains_empty() {
    let mut status = sample_status();
    let text = preview_for(&status, None);
    assert_eq!(
        text, "## 个性化增强（Codexs）",
        "有指令时原样显示 status.instruction"
    );
    assert_eq!(preview_display(Some(&text)), text);

    // 关闭开关：即使个性化文档非默认，也不显示正文，而是提示已关闭。
    status.enabled = false;
    status.instruction = None;
    status.in_sync = true;
    let summary = EnhanceSummary {
        rows: Vec::new(),
        doc_disabled: false,
    };
    let text = preview_for(&status, Some(&summary));
    assert_eq!(text, PREVIEW_DISABLED_HINT);
    assert!(text.contains("已关闭"));
    assert!(!text.contains("默认"), "关闭时不应提示默认：{text}");

    // 文档 enabled=false：提示已在 Codex 里关闭个性化，而不是默认。
    status.enabled = true;
    let doc_off = EnhanceSummary {
        rows: Vec::new(),
        doc_disabled: true,
    };
    let text = preview_for(&status, Some(&doc_off));
    assert_eq!(text, PREVIEW_DOC_OFF_HINT);
    assert!(text.contains("关闭个性化"), "{}", text);

    // 文档读取失败：提示读取失败。
    status.doc_error = Some("解析 fake_personalization.json 失败".to_string());
    assert_eq!(preview_for(&status, Some(&doc_off)), PREVIEW_ERROR_HINT);
    status.doc_error = None;

    // 全默认：默认提示。
    let text = preview_for(&status, Some(&summary));
    assert_eq!(text, PREVIEW_EMPTY_HINT);
    assert!(text.contains("当前个性化设置为默认，无需注入"));
    assert!(text.contains("自动同步"));
    assert_eq!(preview_display(None), PREVIEW_EMPTY_HINT);
    assert_eq!(preview_display(Some("   ")), PREVIEW_EMPTY_HINT);
}

#[test]
fn guard_due_throttles_and_error_banner_waits_sixty_seconds() {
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

    let base = Instant::now();
    let mut pending = None;
    let mut last = None;
    assert_eq!(take_guard_error(&mut pending, &mut last, base), None);
    pending = Some("增强设置守护失败：boom".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base).as_deref(),
        Some("增强设置守护失败：boom")
    );
    pending = Some("第二次".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base + Duration::from_secs(59)),
        None
    );
    pending = Some("第三次".to_string());
    assert_eq!(
        take_guard_error(&mut pending, &mut last, base + Duration::from_secs(60)).as_deref(),
        Some("第三次")
    );
}

#[test]
fn should_guard_requires_enabled_unsynced_and_error_free() {
    let mut status = sample_status();
    status.in_sync = false;
    assert!(should_guard(&status), "启用、未同步且无错误时应守护补同步");

    status.in_sync = true;
    assert!(!should_guard(&status), "已同步不需要守护");
    status.in_sync = false;

    status.enabled = false;
    assert!(!should_guard(&status), "已关闭不需要守护");
    status.enabled = true;

    status.error = Some("标记异常".to_string());
    assert!(!should_guard(&status), "有错误时不自动补同步");
    status.error = None;

    status.state_error = Some("状态损坏".to_string());
    assert!(!should_guard(&status));
    status.state_error = None;

    status.doc_error = Some("文档损坏".to_string());
    assert!(!should_guard(&status));
}

#[test]
fn enhance_state_default_loaded_and_action_labels() {
    let mut state = EnhanceState::default();
    assert!(state.status.is_none());
    assert!(state.continuity.is_none());
    assert!(state.pending.is_none());
    assert!(!state.guard_inflight);
    assert!(state.last_guard.is_none());
    assert!(state.guard_error.is_none());
    assert!(state.last_guard_error.is_none());
    assert!(state.last_notice.is_none());
    assert!(state.summary.is_none());
    assert!(!state.loaded());

    state.status = Some(Err(String::new()));
    assert!(!state.loaded(), "空错误串是加载中占位");
    state.status = Some(Err("boom".to_string()));
    assert!(state.loaded());
    state.status = Some(Ok(sample_status()));
    assert!(state.loaded());

    assert_eq!(EnhanceAction::Enable(true).label(), "开启个性化增强");
    assert_eq!(EnhanceAction::Enable(false).label(), "关闭个性化增强");
    assert_eq!(
        EnhanceAction::EnableContinuity(true).label(),
        "开启压缩续接"
    );
    assert_eq!(
        EnhanceAction::EnableContinuity(false).label(),
        "关闭压缩续接"
    );
    assert_eq!(EnhanceAction::Sync.label(), "同步增强设置");
}

#[test]
fn continuity_status_line_covers_synced_unsynced_disabled_and_error() {
    let synced = sample_continuity();
    assert!(continuity_status_line(&synced).contains("已生效并同步"));

    let mut unsynced = sample_continuity();
    unsynced.in_sync = false;
    unsynced.block_present = false;
    let text = continuity_status_line(&unsynced);
    assert!(text.contains("未同步"), "未同步状态文案不符：{text}");
    assert!(text.contains("10 秒"), "未同步状态应说明守护：{text}");

    let mut disabled = sample_continuity();
    disabled.enabled = false;
    disabled.in_sync = false;
    let text = continuity_status_line(&disabled);
    assert!(text.contains("已关闭"), "{text}");

    let mut broken = sample_continuity();
    broken.error = Some("AGENTS.md 中 Codexs 托管块标记异常".to_string());
    let text = continuity_status_line(&broken);
    assert!(text.starts_with("出错："), "出错状态文案不符：{text}");
    assert!(text.contains("标记异常"));

    let mut state_bad = sample_continuity();
    state_bad.state_error = Some("解析 enhance_state.json 失败".to_string());
    assert!(continuity_status_line(&state_bad).contains("出错："));
}

#[test]
fn continuity_info_and_errors_name_disguised_backend() {
    assert!(CONTINUITY_INFO.contains("伪后端（伪装的后端）"));
    assert!(!CONTINUITY_INFO.contains("假后端"));
    assert!(CONTINUITY_INFO.contains("AGENTS.md"));
    assert!(CONTINUITY_INFO.contains("接续状态"));
    assert!(CONTINUITY_INFO.contains("提示词级约束"));

    let clean = sample_continuity();
    assert!(continuity_error_lines(&clean).is_empty());

    let mut broken = sample_continuity();
    broken.state_error = Some("状态损坏".to_string());
    broken.error = Some("标记异常".to_string());
    let lines = continuity_error_lines(&broken);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("续接状态文件错误") && lines[0].contains("状态损坏"));
    assert!(lines[1].contains("续接错误：") && lines[1].contains("标记异常"));
}

#[test]
fn enhance_status_pill_maps_status_line_prefixes_to_short_word_and_kind() {
    let mut status = sample_status();
    let (word, kind) = enhance_status_pill(&status);
    assert_eq!(word, "已同步");
    assert_eq!(kind, PillKind::Landed);
    assert_eq!(kind.color(), crate::theme::ff::LANDED);
    assert!(word.chars().count() <= 10, "状态短词应 ≤10 字：{word}");

    status.in_sync = false;
    status.block_present = false;
    let (word, kind) = enhance_status_pill(&status);
    assert_eq!(word, "未同步");
    assert_eq!(kind, PillKind::Hold);
    assert_eq!(kind.color(), crate::theme::ff::HOLD);
    assert!(word.chars().count() <= 10);

    status.enabled = false;
    let (word, kind) = enhance_status_pill(&status);
    assert_eq!(word, "已关闭");
    assert_eq!(kind, PillKind::Neutral);
    assert_eq!(kind.color(), crate::theme::ff::NEUTRAL);
    assert!(word.chars().count() <= 10);

    let mut broken = sample_status();
    broken.error = Some("标记异常".to_string());
    let (word, kind) = enhance_status_pill(&broken);
    assert_eq!(word, "出错");
    assert_eq!(kind, PillKind::Cutaway);
    assert_eq!(kind.color(), crate::theme::ff::CUTAWAY);
    assert!(word.chars().count() <= 10);

    let mut state_bad = sample_status();
    state_bad.state_error = Some("状态损坏".to_string());
    assert_eq!(enhance_status_pill(&state_bad), ("出错", PillKind::Cutaway));
    let mut doc_bad = sample_status();
    doc_bad.doc_error = Some("文档损坏".to_string());
    assert_eq!(enhance_status_pill(&doc_bad), ("出错", PillKind::Cutaway));

    assert_eq!(
        status_short("已生效并同步：一致"),
        ("已同步", PillKind::Landed)
    );
    assert_eq!(
        status_short("已关闭：不写入"),
        ("已关闭", PillKind::Neutral)
    );
    assert_eq!(status_short("出错：boom"), ("出错", PillKind::Cutaway));
    assert_eq!(
        status_short("已开启但 AGENTS.md 未同步"),
        ("未同步", PillKind::Hold)
    );
}

#[test]
fn continuity_status_pill_maps_status_line_prefixes_to_short_word_and_kind() {
    let mut status = sample_continuity();
    let (word, kind) = continuity_status_pill(&status);
    assert_eq!(word, "已同步");
    assert_eq!(kind, PillKind::Landed);
    assert_eq!(kind.color(), crate::theme::ff::LANDED);
    assert!(word.chars().count() <= 10, "状态短词应 ≤10 字：{word}");

    status.in_sync = false;
    status.block_present = false;
    let (word, kind) = continuity_status_pill(&status);
    assert_eq!(word, "未同步");
    assert_eq!(kind, PillKind::Hold);
    assert_eq!(kind.color(), crate::theme::ff::HOLD);

    status.enabled = false;
    let (word, kind) = continuity_status_pill(&status);
    assert_eq!(word, "已关闭");
    assert_eq!(kind, PillKind::Neutral);
    assert_eq!(kind.color(), crate::theme::ff::NEUTRAL);

    let mut broken = sample_continuity();
    broken.error = Some("标记异常".to_string());
    let (word, kind) = continuity_status_pill(&broken);
    assert_eq!(word, "出错");
    assert_eq!(kind, PillKind::Cutaway);
    assert_eq!(kind.color(), crate::theme::ff::CUTAWAY);

    let mut state_bad = sample_continuity();
    state_bad.state_error = Some("状态损坏".to_string());
    assert_eq!(
        continuity_status_pill(&state_bad),
        ("出错", PillKind::Cutaway)
    );
}

#[test]
fn continuity_off_short_text_is_brief_and_keeps_keywords() {
    use crate::pages_enhance_continuity::{CONTINUITY_OFF_HINT, CONTINUITY_OFF_SHORT};
    assert!(
        CONTINUITY_OFF_SHORT.chars().count() <= 30,
        "关闭态短句应 ≤30 字：{CONTINUITY_OFF_SHORT}"
    );
    assert!(CONTINUITY_OFF_SHORT.contains("已关闭"));
    assert!(CONTINUITY_OFF_SHORT.contains("续接"));
    assert!(!CONTINUITY_OFF_SHORT.contains("默认"));
    assert!(CONTINUITY_OFF_HINT.contains("AGENTS.md"));
    assert!(CONTINUITY_OFF_HINT.contains("已关闭"));
}

#[test]
fn should_guard_continuity_requires_enabled_unsynced_and_error_free() {
    let mut status = sample_continuity();
    status.in_sync = false;
    assert!(
        should_guard_continuity(&status),
        "启用、未同步且无错误时应守护"
    );
    status.in_sync = true;
    assert!(!should_guard_continuity(&status), "已同步不需要守护");
    status.in_sync = false;
    status.enabled = false;
    assert!(!should_guard_continuity(&status), "已关闭不需要守护");
    status.enabled = true;
    status.error = Some("标记异常".to_string());
    assert!(!should_guard_continuity(&status), "有错误时不自动补同步");
    status.error = None;
    status.state_error = Some("状态损坏".to_string());
    assert!(!should_guard_continuity(&status));
}
