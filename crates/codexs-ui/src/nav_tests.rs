//! nav 的单元测试（从 nav.rs 拆出，保持单文件 ≤800 行）。

use std::collections::HashSet;

use super::*;

const ALL_PAGES: [Page; 13] = [
    Page::Overview,
    Page::Account,
    Page::Mode,
    Page::Features,
    Page::Lab,
    Page::Personalization,
    Page::Continuity,
    Page::Settings,
    Page::Codex,
    Page::Models,
    Page::Skydive,
    Page::Diagnostics,
    Page::Logs,
];

fn page_name(page: Page) -> &'static str {
    match page {
        Page::Overview => "overview",
        Page::Account => "account",
        Page::Mode => "mode",
        Page::Features => "features",
        Page::Lab => "lab",
        Page::Personalization => "personalization",
        Page::Continuity => "continuity",
        Page::Settings => "settings",
        Page::Codex => "codex",
        Page::Models => "models",
        Page::Skydive => "skydive",
        Page::Diagnostics => "diagnostics",
        Page::Logs => "logs",
    }
}

#[test]
fn page_names_roundtrip_for_smoke_flag() {
    let pages: Vec<Page> = Page::NAV_GROUPS
        .iter()
        .flat_map(|(_, pages)| pages.iter().copied())
        .collect();
    assert_eq!(pages.len(), 13);
    for page in pages {
        assert_eq!(Page::from_name(page_name(page)), Some(page));
    }
    assert_eq!(
        Page::from_name("enhance"),
        Some(Page::Personalization),
        "旧页面名 enhance 仍指向个性化增强"
    );
    assert_eq!(Page::from_name("bogus"), None);
}

#[test]
fn nav_labels_are_unique_and_aliases_present() {
    let mut labels: HashSet<&str> = HashSet::new();
    for page in ALL_PAGES {
        assert!(
            labels.insert(page.nav_label()),
            "重复页面名：{}",
            page.nav_label()
        );
        assert!(!page.search_aliases().is_empty(), "{page:?} 缺少搜索别名");
        assert!(!page.title().is_empty());
        assert!(!page.subtitle().is_empty());
    }
    assert_eq!(labels.len(), ALL_PAGES.len());
}

#[test]
fn nav_groups_cover_all_pages_without_duplicates() {
    assert_eq!(Page::NAV_GROUPS.len(), 7);
    let pages: Vec<Page> = Page::NAV_GROUPS
        .iter()
        .flat_map(|(_, pages)| pages.iter().copied())
        .collect();
    assert_eq!(pages.len(), ALL_PAGES.len());
    for page in ALL_PAGES {
        let count = pages.iter().filter(|p| **p == page).count();
        assert_eq!(count, 1, "{page:?} 出现 {count} 次");
    }
}

#[test]
fn nav_groups_follow_clear_categories() {
    let names: Vec<&str> = Page::NAV_GROUPS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        vec![
            "",
            "账号",
            "模型与助手",
            "功能开关",
            "增强功能",
            "偏好与配置",
            "本地服务"
        ]
    );
    let group = |name: &str| -> &[Page] {
        Page::NAV_GROUPS
            .iter()
            .find(|(group, _)| *group == name)
            .map(|(_, pages)| *pages)
            .unwrap_or_else(|| panic!("缺少分组：{name}"))
    };
    assert_eq!(group(""), &[Page::Overview]);
    assert_eq!(group("账号"), &[Page::Account, Page::Mode]);
    assert_eq!(group("模型与助手"), &[Page::Models, Page::Skydive]);
    assert_eq!(group("功能开关"), &[Page::Features, Page::Lab]);
    assert_eq!(
        group("增强功能"),
        &[Page::Personalization, Page::Continuity]
    );
    assert_eq!(group("偏好与配置"), &[Page::Settings, Page::Codex]);
    assert_eq!(group("本地服务"), &[Page::Diagnostics, Page::Logs]);
}

#[test]
fn mode_page_nav_metadata_and_search() {
    assert_eq!(Page::from_name("mode"), Some(Page::Mode));
    assert_eq!(Page::Mode.nav_label(), "运行模式");
    assert_eq!(Page::Mode.title(), "运行模式");
    let subtitle = Page::Mode.subtitle();
    assert!(
        subtitle.contains("local") && subtitle.contains("official"),
        "{subtitle}"
    );
    assert!(subtitle.contains("CODEX_HOME"), "{subtitle}");
    assert!(Page::Mode.search_aliases().contains(&"运行模式"));
    assert_eq!(Page::Mode.icon(), crate::theme::Icon::Shield);
    for query in ["运行模式", "双模式", "官方模式", "本地模式", "mode"] {
        let hits = search(query, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Mode),
            "「{query}」未命中运行模式页"
        );
    }
}

#[test]
fn search_matches_save_across_pages() {
    let hits = search("保存", 50);
    for page in [Page::Account, Page::Settings, Page::Codex, Page::Models] {
        assert!(
            hits.iter().any(|entry| entry.page == page),
            "「保存」未命中 {page:?}"
        );
    }
}

#[test]
fn search_matches_voice_across_pages() {
    let hits = search("语音", 50);
    assert!(hits.iter().any(|entry| entry.page == Page::Settings));
    assert!(hits.iter().any(|entry| entry.page == Page::Models));
}

#[test]
fn search_matches_provider_in_models() {
    let hits = search("提供方", 50);
    assert!(hits.iter().any(|entry| entry.page == Page::Models));
}

#[test]
fn search_matches_native_model_in_models() {
    for q in ["原生模型", "native"] {
        let hits = search(q, 10);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == "Codex 原生模型"),
            "「{q}」未命中模型与接口页的 Codex 原生模型 条目"
        );
    }
}

#[test]
fn search_matches_service_source_in_models() {
    for (q, label) in [
        ("其他家", "Codex 原生模型"),
        ("其他家", "输入框预测"),
        ("主模型", "Codex 原生模型"),
        ("主模型", "对话模型"),
    ] {
        let hits = search(q, 20);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == label),
            "「{q}」未命中模型与接口页的 {label} 条目"
        );
    }
}

#[test]
fn search_matches_skydive_in_skydive_page() {
    for q in [
        "skydive",
        "电脑操控",
        "语音识别",
        "guardian",
        "思考强度",
        "抽帧",
    ] {
        let hits = search(q, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Skydive),
            "「{q}」未命中 Skydive 页"
        );
    }
    let hits = search("skydive", 10);
    assert!(
        hits.iter()
            .any(|entry| entry.page == Page::Skydive && entry.label == "Skydive"),
        "「skydive」未命中 Skydive 页的 Skydive 条目"
    );
}

#[test]
fn search_matches_voice_and_cua_in_models() {
    for (q, label) in [("实时语音", "实时语音"), ("cua", "电脑操控实时通道")] {
        let hits = search(q, 10);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == label),
            "「{q}」未命中模型与接口页的 {label} 条目"
        );
    }
}

#[test]
fn search_matches_plain_service_terms_in_models() {
    for q in ["openai 兼容", "将请求", "gpt-realtime", "gpt-4o-mini"] {
        let hits = search(q, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Models),
            "「{q}」未命中模型与接口页"
        );
    }
}

#[test]
fn search_matches_prediction_in_models() {
    for (q, hits) in [
        ("prediction", search("prediction", 10)),
        ("预测", search("预测", 10)),
    ] {
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == "输入框预测"),
            "「{q}」未命中模型与接口页的 输入框预测 条目"
        );
    }
}

#[test]
fn search_matches_dictation_in_models() {
    for q in ["听写流式", "dictation"] {
        let hits = search(q, 10);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == "听写流式"),
            "「{q}」未命中模型与接口页的 听写流式 条目"
        );
    }
}

#[test]
fn search_matches_images_in_models() {
    for q in ["图像生成", "imagegen"] {
        let hits = search(q, 10);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Models && entry.label == "图像生成接口"),
            "「{q}」未命中模型与接口页的 图像生成接口 条目"
        );
    }
}

#[test]
fn search_rejects_removed_advanced_services() {
    // 界面已移除「高级：其它转发接口」折叠区（search / llm 为保留字段，不露出界面），
    // 侧栏搜索不应再命中这两条索引（移除前分别命中联网搜索与通用大模型两条条目）。
    assert!(search("联网搜索", 10).is_empty());
    assert!(search("llm", 10).is_empty());
}

#[test]
fn search_matches_named_config_and_server_switches_in_features() {
    for (q, label) in [
        ("dynamic_configs", "具名配置开关"),
        ("layer_configs", "具名配置开关"),
        ("记忆", "具名配置开关"),
        ("实时语音", "具名配置开关"),
        ("服务端", "服务端功能开关"),
        ("输入框预测", "服务端功能开关"),
        ("prediction", "服务端功能开关"),
        ("自动充值", "服务端功能开关"),
        ("信任联系人", "服务端功能开关"),
        ("desktop", "桌面端设置开关"),
        ("composer-predictions-enabled", "桌面端设置开关"),
        ("输入框预测", "桌面端设置开关"),
    ] {
        let hits = search(q, 20);
        assert!(
            hits.iter()
                .any(|entry| entry.page == Page::Features && entry.label == label),
            "「{q}」未命中官方功能开关页的 {label} 条目"
        );
    }
}

#[test]
fn search_rejects_blank_and_unknown_queries() {
    assert!(search("", 10).is_empty());
    assert!(search("   ", 10).is_empty());
    assert!(search("zzzz", 10).is_empty());
}

#[test]
fn search_respects_limit_and_is_case_insensitive() {
    let all = search("模型", 100);
    assert!(all.len() > 3, "「模型」命中过少：{}", all.len());
    assert_eq!(search("模型", 3).len(), 3);
    assert_eq!(search("模型", 0).len(), 0);
    assert!(
        search("模型列表", 10)
            .iter()
            .any(|entry| entry.label == "模型列表上游")
    );
    assert!(
        search("magpie", 10)
            .iter()
            .any(|entry| entry.label == "模型列表上游")
    );
    assert!(
        search("  MAGPIE  ", 10)
            .iter()
            .any(|entry| entry.label == "模型列表上游")
    );
}

#[test]
fn search_index_pages_and_labels_are_valid() {
    let grouped: Vec<Page> = Page::NAV_GROUPS
        .iter()
        .flat_map(|(_, pages)| pages.iter().copied())
        .collect();
    let mut labels: HashSet<&str> = HashSet::new();
    for entry in SEARCH_INDEX {
        assert!(
            grouped.contains(&entry.page),
            "页面不在 NAV_GROUPS：{:?}",
            entry.page
        );
        assert!(!entry.label.trim().is_empty(), "存在空 label");
        assert!(labels.insert(entry.label), "label 重复：{}", entry.label);
    }
    assert!(
        SEARCH_INDEX.len() >= 40,
        "索引条目偏少：{}",
        SEARCH_INDEX.len()
    );
}
