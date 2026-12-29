//! pages_skydive 的单元测试：导航元数据、读写往返、校验提示、模式联动、文案扫描与状态机。
use super::*;
use crate::nav::Page;
use codexs_core::skydive_config::{
    AUDIO_MODES, Endpoint, FRAME_INTERVAL_MS_MAX, GUARDIAN_MODES, GuardianConfig, MAX_FRAMES_MAX,
    REASONING_EFFORTS, SPEEDS, SkydiveConfig,
};
use serde_json::{Value, json};
use std::path::PathBuf;
const SKYDIVE_ALIASES: &str =
    "skydive 电脑操控 操控 助手 主控 视觉 语音识别 asr guardian 安全审查 思考强度 速度 抽帧 原生";
fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
    std::fs::create_dir_all(&dir).expect("应能建临时目录");
    dir
}
#[test]
fn page_from_name_and_nav_metadata() {
    assert_eq!(Page::from_name("skydive"), Some(Page::Skydive));
    assert_eq!(Page::Skydive.nav_label(), "Skydive");
    assert_eq!(Page::Skydive.title(), "Skydive");
    let subtitle = Page::Skydive.subtitle();
    for needle in ["电脑操控", "模型"] {
        assert!(
            subtitle.contains(needle),
            "subtitle 应含 {needle}：{subtitle}"
        );
    }
    let aliases = Page::Skydive.search_aliases();
    for alias in SKYDIVE_ALIASES.split_whitespace() {
        assert!(aliases.contains(&alias), "Skydive 页缺少别名：{alias}");
    }
    let group = Page::NAV_GROUPS
        .iter()
        .find(|(name, _)| *name == "模型与助手")
        .expect("应有模型与助手分组");
    let pos = group
        .1
        .iter()
        .position(|page| *page == Page::Skydive)
        .expect("Skydive 应在模型与助手分组");
    assert_eq!(
        group.1[pos - 1],
        Page::Models,
        "Skydive 应排在模型与接口之后"
    );
}
#[test]
fn sidebar_search_reaches_skydive_page() {
    for query in SKYDIVE_ALIASES.split_whitespace() {
        let hits = crate::nav::search(query, 20);
        assert!(
            hits.iter().any(|entry| entry.page == Page::Skydive),
            "「{query}」未命中 Skydive 页"
        );
    }
}
#[test]
fn load_and_save_roundtrip_preserves_unknown_keys_and_other_blocks() {
    let dir = temp_dir("skydive-roundtrip");
    let path = dir.join("fake_services.json");
    let src = json!({
        "_readme": "keep", "custom": {"x": true},
        "llm": {"base_url": "https://llm.example.test/v1", "api_key": "k", "model": "m", "extra": 1},
        "skydive": {
            "mode": "proxy", "base_url": "", "api_key": "", "model": "",
            "vision": true, "audio": "asr",
            "asr": {"base_url": "", "api_key": "", "model": "", "nested_extra": 2},
            "guardian": {"mode": "off", "base_url": "", "api_key": "", "model": "", "x": 3},
            "reasoning_effort": "medium", "speed": "balanced",
            "frame_interval_ms": 1000, "max_frames": 8, "extra": true
        }
    });
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&src).expect("应能序列化测试数据"),
    )
    .expect("应能写临时文件");
    let mut form = load_skydive(&path).expect("应能读取 skydive 配置");
    assert_eq!(form.mode, MODE_PROXY);
    assert!(form.vision);
    assert_eq!(form.asr, Endpoint::default());
    assert_eq!(form.guardian, GuardianConfig::default());
    form.mode = MODE_NATIVE.to_string();
    form.base_url = " https://api.example.test/v1/ ".into();
    form.api_key = " key ".into();
    form.model = " gpt-5 ".into();
    form.vision = false;
    form.audio = AUDIO_NATIVE.to_string();
    form.asr = Endpoint {
        base_url: "https://asr.example.test/v1/".into(),
        api_key: "asr-key".into(),
        model: "whisper-1".into(),
    };
    form.guardian = GuardianConfig {
        mode: GUARDIAN_SEPARATE.into(),
        base_url: "https://guardian.example.test/v1".into(),
        api_key: "g-key".into(),
        model: "gpt-5-mini".into(),
    };
    form.reasoning_effort = "high".into();
    form.speed = "fast".into();
    form.frame_interval_ms = 500;
    form.max_frames = 4;
    let (backup, saved) = save_skydive_config(&path, &form).expect("应能保存");
    assert!(backup.is_some(), "应生成备份");
    assert_eq!(saved.base_url, "https://api.example.test/v1");
    assert_eq!(saved.api_key, "key");
    assert_eq!(saved.model, "gpt-5");
    let text = std::fs::read_to_string(&path).expect("应能读回");
    let doc: Value = serde_json::from_str(&text).expect("应为合法 JSON");
    assert_eq!(doc["_readme"], "keep");
    assert_eq!(doc["custom"]["x"], true);
    assert_eq!(doc["llm"]["extra"], 1);
    assert_eq!(doc["llm"]["base_url"], "https://llm.example.test/v1");
    assert_eq!(doc["skydive"]["extra"], true);
    assert_eq!(doc["skydive"]["asr"]["nested_extra"], 2);
    assert_eq!(doc["skydive"]["guardian"]["x"], 3);
    assert_eq!(doc["skydive"]["mode"], "native");
    assert_eq!(doc["skydive"]["vision"], false);
    assert_eq!(doc["skydive"]["audio"], "native");
    assert_eq!(
        doc["skydive"]["asr"]["base_url"],
        "https://asr.example.test/v1"
    );
    assert_eq!(doc["skydive"]["guardian"]["mode"], "separate");
    assert_eq!(doc["skydive"]["reasoning_effort"], "high");
    assert_eq!(doc["skydive"]["speed"], "fast");
    assert_eq!(doc["skydive"]["frame_interval_ms"], 500);
    assert_eq!(doc["skydive"]["max_frames"], 4);
    let reloaded = load_skydive(&path).expect("应能再读");
    assert_eq!(reloaded, saved);
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn load_defaults_errors_and_new_file_save() {
    let dir = temp_dir("skydive-defaults");
    let missing = dir.join("missing.json");
    let empty = dir.join("empty.json");
    std::fs::write(&empty, "  ").expect("应能写临时文件");
    for path in [&missing, &empty] {
        let loaded = load_skydive(path).expect("缺失/空文件应返回默认配置");
        assert_eq!(loaded, SkydiveConfig::default());
    }
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "not json").expect("应能写临时文件");
    assert!(load_skydive(&bad).is_err());
    let arr = dir.join("arr.json");
    std::fs::write(&arr, "[1, 2]").expect("应能写临时文件");
    assert!(load_skydive(&arr).is_err());
    assert!(apply_skydive_form("not json", &SkydiveConfig::default()).is_err());
    let created = apply_skydive_form("{}", &SkydiveConfig::default()).expect("空对象应能应用");
    let doc: Value = serde_json::from_str(&created).expect("应为合法 JSON");
    assert_eq!(doc["skydive"]["mode"], "native");
    assert_eq!(doc["skydive"]["reasoning_effort"], "low");
    assert_eq!(doc["skydive"]["guardian"]["mode"], "off");
    let fresh = dir.join("fresh.json");
    let (backup, saved) =
        save_skydive_config(&fresh, &SkydiveConfig::default()).expect("新文件应能保存");
    assert!(backup.is_none(), "新文件无备份");
    assert_eq!(saved, SkydiveConfig::default());
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&fresh).expect("应能读回"))
        .expect("合法 JSON");
    assert_eq!(doc["skydive"]["mode"], "native");
    assert_eq!(doc["skydive"]["frame_interval_ms"], 200);
    assert_eq!(doc["skydive"]["max_frames"], 1);
    let planner = &doc["skydive"]["planner"];
    assert_eq!(planner["enabled"], false);
    assert_eq!(planner["mode"], "step");
    assert_eq!(planner["tools"], "full");
    assert_eq!(planner["model"], "");
    assert_eq!(planner["interval_seconds"], 15);
    assert_eq!(planner["review_on_report"], true);
    assert_eq!(planner["reasoning_effort"], "low");
    assert_eq!(planner["service_tier"], "");
    assert_eq!(planner["instructions"], "");
    assert_eq!(planner["brief"], "");
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn problems_appear_in_validation_lines() {
    let cfg = SkydiveConfig::from_value(&json!({
        "mode": "native",
        "audio": "asr",
        "guardian": {"mode": "separate"},
        "planner": {"mode": "auto", "tools": "bogus", "interval_seconds": 4, "model": "bad model", "reasoning_effort": "LOW", "service_tier": "bad-tier"},
        "reasoning_effort": "turbo",
        "speed": "warp",
        "frame_interval_ms": 10,
        "max_frames": 0
    }));
    let problems = cfg.problems();
    let lines = problem_lines(&cfg);
    assert_eq!(lines, problems, "渲染行直接使用 problems() 文案");
    for needle in [
        "base_url",
        "model",
        "ASR",
        "Guardian 独立模型",
        "planner.mode",
        "planner.tools",
        "planner.interval_seconds",
        "planner.model",
        "planner.reasoning_effort",
        "planner.service_tier",
        "reasoning_effort",
        "speed",
        "frame_interval_ms",
        "max_frames",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(needle)),
            "校验提示缺少 {needle}：{lines:?}"
        );
    }
    let proxy = SkydiveConfig::from_value(&json!({"mode": "proxy"}));
    assert!(problem_lines(&proxy).is_empty());
}
#[test]
fn mode_audio_guardian_linkage() {
    let proxy = SkydiveConfig::from_value(&json!({"mode": "proxy", "audio": "asr"}));
    assert!(!asr_required(&proxy), "proxy 模式不要求 ASR");
    assert!(proxy.problems().is_empty());
    let native_asr = SkydiveConfig::from_value(&json!({
        "mode": "native",
        "base_url": "https://api.example.test/v1",
        "model": "m",
        "audio": "asr",
        "asr": {"base_url": "", "model": ""}
    }));
    assert!(asr_required(&native_asr));
    assert!(native_asr.problems().iter().any(|p| p.contains("ASR")));
    let native_audio = SkydiveConfig::from_value(&json!({
        "mode": "native",
        "base_url": "https://api.example.test/v1",
        "model": "m",
        "audio": "native",
        "asr": {"base_url": "", "model": ""}
    }));
    assert!(!asr_required(&native_audio));
    assert!(
        native_audio.problems().is_empty(),
        "{:?}",
        native_audio.problems()
    );
    let mut separate = native_audio.clone();
    separate.guardian.mode = GUARDIAN_SEPARATE.to_string();
    assert!(guardian_uses_separate(&separate));
    assert!(
        separate
            .problems()
            .iter()
            .any(|p| p.contains("Guardian 独立模型"))
    );
    separate.guardian.mode = GUARDIAN_MAIN.to_string();
    assert!(!guardian_uses_separate(&separate));
    assert!(separate.problems().is_empty());
    separate.guardian.mode = GUARDIAN_OFF.to_string();
    assert!(guardian_is_off(&separate));
    assert!(!guardian_uses_separate(&separate));
    assert!(separate.problems().is_empty(), "{:?}", separate.problems());
}
#[test]
fn option_tables_cover_core_enums() {
    assert_eq!(
        MODE_OPTIONS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        vec![MODE_PROXY, MODE_NATIVE]
    );
    assert_eq!(
        AUDIO_OPTIONS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        AUDIO_MODES.to_vec()
    );
    assert_eq!(
        GUARDIAN_OPTIONS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        GUARDIAN_MODES.to_vec()
    );
    assert_eq!(
        REASONING_OPTIONS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        REASONING_EFFORTS.to_vec()
    );
    assert_eq!(
        SPEED_OPTIONS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        SPEEDS.to_vec()
    );
    assert_eq!(REASONING_OPTIONS.len(), 9);
    assert_eq!(SPEED_OPTIONS.len(), 3);
    assert_eq!(
        option_label(&MODE_OPTIONS, " Native "),
        "Codexs 自己处理（用下面填的模型接口）"
    );
    assert_eq!(option_label(&AUDIO_OPTIONS, "asr"), "先语音识别（ASR）");
    assert_eq!(option_label(&MODE_OPTIONS, "bogus"), "bogus");
    assert_eq!(FRAME_INTERVAL_MS_MAX, 10_000);
    assert_eq!(MAX_FRAMES_MAX, 32);
}
#[test]
fn mode_copy_disambiguates_third_party_models() {
    let proxy = option_label(&MODE_OPTIONS, MODE_PROXY);
    let native = option_label(&MODE_OPTIONS, MODE_NATIVE);
    assert_eq!(native, "Codexs 自己处理（用下面填的模型接口）");
    assert_eq!(proxy, "转发给外部 Skydive 服务（需另有服务端）");
    let mut texts: Vec<&str> = vec![
        INFO_BAR,
        MODE_DESC,
        MAIN_MODEL_DESC,
        MODEL_DESC,
        ASR_SECTION_DESC,
        proxy.as_str(),
        native.as_str(),
    ];
    for row in CAPABILITY_ROWS {
        texts.push(row[0]);
        texts.push(row[1]);
    }
    for text in texts {
        assert!(
            !text.contains("原生"),
            "Skydive 页文案不应再出现「原生」：{text}"
        );
    }
    for text in [INFO_BAR, MODE_DESC] {
        assert!(text.contains("第三方"), "说明应点明第三方模型：{text}");
        assert!(text.contains("Magpie"), "说明应举 Magpie 为例：{text}");
    }
}
#[test]
fn visible_copy_avoids_internal_paths_and_other_headers() {
    let mut texts: Vec<&str> = vec![
        INFO_BAR,
        MODE_DESC,
        MAIN_MODEL_DESC,
        crate::ff_ui::BASE_DESC_PREFIX,
        KEY_DESC,
        MODEL_DESC,
        VISION_DESC,
        AUDIO_DESC,
        FRAME_INTERVAL_DESC,
        MAX_FRAMES_DESC,
        ASR_SECTION_DESC,
        ASR_MODEL_DESC,
        GUARDIAN_SECTION_DESC,
        GUARDIAN_MODE_DESC,
        GUARDIAN_MAIN_NOTE,
        GUARDIAN_OFF_NOTE,
        GUARDIAN_ORDER_NOTE,
        REASONING_DESC,
        SPEED_DESC,
        SAVE_TIP,
    ];
    for (_, label) in MODE_OPTIONS
        .iter()
        .chain(AUDIO_OPTIONS.iter())
        .chain(GUARDIAN_OPTIONS.iter())
        .chain(REASONING_OPTIONS.iter())
        .chain(SPEED_OPTIONS.iter())
    {
        texts.push(label);
    }
    for row in CAPABILITY_ROWS {
        texts.push(row[0]);
        texts.push(row[1]);
    }
    for text in texts {
        for bad in [
            "/backend-api",
            "fake_services.json",
            "wham/",
            "/realtime/v1",
            "X-Voice-Model",
            "X-Cua-Model",
            "X-Prediction-Model",
            "X-Dictation-Model",
            "X-Images-Model",
        ] {
            assert!(!text.contains(bad), "可见文案「{text}」不应包含 {bad}");
        }
        let without_skydive_header = text.replace("X-Skydive-Model", "");
        assert!(
            !without_skydive_header.contains("X-"),
            "可见文案「{text}」包含未允许的内部请求头"
        );
    }
    assert!(
        CAPABILITY_ROWS
            .iter()
            .any(|row| row[0].contains("TTS") && row[1].contains("没有服务端语音"))
    );
    assert!(
        CAPABILITY_ROWS
            .iter()
            .any(|row| row[1].contains("computer.commands"))
    );
    assert!(
        CAPABILITY_ROWS
            .iter()
            .any(|row| row[1].contains("started→finished"))
    );
    assert!(CAPABILITY_ROWS.iter().any(|row| {
        row[1].contains("/v1/chat/completions") && row[1].contains("/v1/audio/transcriptions")
    }));
    assert!(MAIN_MODEL_DESC.contains("X-Skydive-Model"));
}
#[test]
fn base_placeholder_desc_and_max_frames_hint_follow_local_provider() {
    use crate::ff_ui::{
        BASE_DESC_PREFIX as P, base_desc, base_desc_from, base_ph, base_ph_from,
        max_frames_high_note, resolve_base_url,
    };
    let local = "http://127.0.0.1:3425/v1";
    assert_eq!(base_ph_from(Some(local.into())), local);
    let desc_local = base_desc_from(Some(local.into()));
    assert_eq!(desc_local, format!("{P}{local}"));
    assert_eq!(base_ph_from(None), "https://api.openai.com/v1");
    let desc_none = base_desc_from(None);
    assert!(desc_none.starts_with(P));
    assert!(!desc_none.contains("/backend-api"));
    let ph = base_ph();
    assert!(ph.starts_with("http"));
    assert!(!ph.contains("/backend-api"));
    let desc = base_desc();
    assert!(desc.starts_with(P) && desc.ends_with(ph));
    assert!(!desc.contains("/backend-api"));
    assert_eq!(crate::ff_ui::KEY_PH, "sk-…");
    assert_eq!(resolve_base_url(None), "https://api.openai.com/v1");
    assert_eq!(resolve_base_url(Some(local.into())), local);
    for n in [0, 1, 2] {
        assert_eq!(max_frames_high_note(n), None);
    }
    for n in [3, 8, 32] {
        assert!(max_frames_high_note(n).is_some());
    }
    assert!(crate::ff_ui::MAX_FRAMES_HIGH_NOTE.chars().count() <= 30);
}
#[test]
fn state_tracks_loading_success_and_error() {
    let mut state = SkydiveState::default();
    assert!(!state.loaded);
    assert!(!state.loading);
    assert!(state.form.is_none());
    assert!(state.load_error.is_none());
    state.start_loading();
    assert!(state.loading && !state.loaded && state.form.is_none());
    let form = SkydiveConfig::from_value(&json!({
        "mode": "native",
        "frame_interval_ms": 500,
        "max_frames": 4
    }));
    state.set_loaded(form.clone());
    assert!(state.loaded && !state.loading);
    assert_eq!(state.form, Some(form));
    assert_eq!(state.frame_interval_text, "500");
    assert_eq!(state.max_frames_text, "4");
    assert!(!state.dirty);
    state.dirty = true;
    state.set_error("boom".into());
    assert!(state.loaded && !state.loading);
    assert!(state.form.is_none());
    assert_eq!(state.load_error.as_deref(), Some("boom"));
    assert!(!state.dirty);
}
#[test]
fn skydive_theme_constants_and_hero_gradient_match_freefall_tokens() {
    use crate::theme::ff as sky;
    use egui::Color32;
    assert_eq!(sky::CANOPY, Color32::from_rgb(0xFF, 0x72, 0x46));
    assert_eq!(sky::CANOPY_HI, Color32::from_rgb(0xFF, 0x9C, 0x73));
    assert_eq!(sky::CANOPY_DEEP, Color32::from_rgb(0xF0, 0x58, 0x2B));
    assert_eq!(
        sky::CANOPY_SOFT,
        Color32::from_rgba_unmultiplied(0xFF, 0x72, 0x46, 41)
    );
    assert_eq!(sky::ACTION, Color32::from_rgb(0xC9, 0x3C, 0x12));
    assert_eq!(sky::SKY, Color32::from_rgb(0x7E, 0xAF, 0xFF));
    assert_eq!(sky::HOLD, Color32::from_rgb(0xFF, 0xBB, 0x2E));
    assert_eq!(sky::CUTAWAY, Color32::from_rgb(0xFF, 0x55, 0x77));
    assert_eq!(sky::LANDED, Color32::from_rgb(0x38, 0xC9, 0x8B));
    assert_eq!(sky::STRATOS, Color32::from_rgb(0x0E, 0x12, 0x22));
    assert_eq!(sky::CARD_ON, Color32::from_rgb(0x3A, 0x26, 0x20));
    assert_eq!(
        sky::SKY_GRADIENT,
        [
            [0x12, 0x1A, 0x33],
            [0x1E, 0x27, 0x47],
            [0x3B, 0x2E, 0x4A],
            [0x5A, 0x35, 0x42],
        ]
    );
    assert_eq!(crate::ff_ui::HERO_RADIUS, 14);
    assert!((132.0..=160.0).contains(&crate::ff_ui::HERO_HEIGHT));
}
fn wcag_luminance(rgb: [u8; 3]) -> f64 {
    let channel = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}
fn wcag_contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (wcag_luminance(a), wcag_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}
#[test]
fn primary_action_contrast_tradeoff_matches_comment() {
    use crate::theme::ff as sky;
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    let white = [255, 255, 255];
    let action = wcag_contrast(rgb(sky::ACTION), white);
    let canopy = wcag_contrast(rgb(sky::CANOPY), white);
    assert!(action >= 4.5, "ACTION 白字应过 WCAG AA：{action:.3}");
    assert!(canopy < 4.5, "canopy 白字不应过 AA：{canopy:.3}");
    assert!(
        (action - 5.08).abs() < 0.05,
        "ACTION 白字约 5.08:1：{action:.3}"
    );
    assert!(
        (canopy - 2.71).abs() < 0.05,
        "canopy 白字约 2.71:1：{canopy:.3}"
    );
    let source = include_str!("theme.rs");
    assert!(source.contains("5.08") && source.contains("2.71") && source.contains("AA"));
}
#[test]
fn page_status_copy_and_pill_kinds_cover_four_states() {
    use crate::ff_ui::PillKind;
    use crate::theme::ff as sky;
    let cases = [
        (
            page_status(true, false, false, 0, false),
            "已加载 · 与配置一致",
            PillKind::Landed,
        ),
        (
            page_status(true, false, false, 0, true),
            "有未保存改动",
            PillKind::Hold,
        ),
        (
            page_status(true, false, false, 2, false),
            "校验 2 项问题",
            PillKind::Cutaway,
        ),
        (
            page_status(true, false, true, 0, false),
            "保存中…",
            PillKind::Sky,
        ),
        (
            page_status(true, true, false, 0, false),
            "读取失败",
            PillKind::Cutaway,
        ),
        (
            page_status(false, false, false, 0, false),
            "正在加载…",
            PillKind::Sky,
        ),
    ];
    for (status, text, kind) in cases {
        assert_eq!(status.text(), text);
        assert_eq!(status.kind(), kind);
    }
    assert_eq!(page_status(false, true, true, 3, true), PageStatus::Saving);
    assert_eq!(
        page_status(false, true, false, 3, true),
        PageStatus::LoadFailed
    );
    assert_eq!(
        page_status(false, false, false, 3, true),
        PageStatus::Loading
    );
    assert_eq!(
        page_status(true, false, false, 3, true),
        PageStatus::Problems(3)
    );
    assert_eq!(page_status(true, false, false, 0, true), PageStatus::Dirty);
    assert_eq!(status_problems(4), "校验 4 项问题");
    assert_eq!(PillKind::Landed.color(), sky::LANDED);
    assert_eq!(PillKind::Sky.color(), sky::SKY);
    assert_eq!(PillKind::Hold.color(), sky::HOLD);
    assert_eq!(PillKind::Cutaway.color(), sky::CUTAWAY);
    assert_eq!(STATUS_LOADED, "已加载 · 与配置一致");
    assert_eq!(STATUS_DIRTY, "有未保存改动");
    assert_eq!(STATUS_SAVING, "保存中…");
    assert_eq!(STATUS_LOAD_FAILED, "读取失败");
}
#[test]
fn segment_tables_and_selection_logic_cover_core_enums() {
    use crate::ff_ui::{segment_label, segment_selected};
    assert_eq!(
        MODE_SEGMENTS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        vec![MODE_PROXY, MODE_NATIVE]
    );
    assert_eq!(
        AUDIO_SEGMENTS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        AUDIO_MODES.to_vec()
    );
    assert_eq!(
        GUARDIAN_SEGMENTS
            .iter()
            .map(|(value, _)| *value)
            .collect::<Vec<_>>(),
        GUARDIAN_MODES.to_vec()
    );
    assert_eq!(segment_selected(&MODE_SEGMENTS, " Native "), Some(1));
    assert_eq!(segment_selected(&MODE_SEGMENTS, "proxy"), Some(0));
    assert_eq!(segment_selected(&MODE_SEGMENTS, "bogus"), None);
    assert_eq!(segment_label(&AUDIO_SEGMENTS, "asr"), "先 ASR");
    assert_eq!(segment_label(&GUARDIAN_SEGMENTS, "off"), "关闭");
    assert_eq!(segment_label(&MODE_SEGMENTS, " bogus "), "bogus");
    for (_, label) in MODE_SEGMENTS
        .iter()
        .chain(AUDIO_SEGMENTS.iter())
        .chain(GUARDIAN_SEGMENTS.iter())
    {
        assert!(!label.is_empty());
        assert!(!label.contains("原生"), "分段标签不应含「原生」：{label}");
        assert!(!label.contains("X-") && !label.contains('/'));
    }
    for text in [
        STATUS_LOADING,
        STATUS_LOADED,
        STATUS_DIRTY,
        STATUS_SAVING,
        STATUS_LOAD_FAILED,
    ] {
        assert!(!text.contains("原生"), "状态文案不应含「原生」：{text}");
        assert!(!text.contains("X-") && !text.contains('/'));
    }
}
#[test]
fn hero_band_allocates_full_height_in_headless_context() {
    use crate::ff_ui::{HERO_HEIGHT, PillKind, hero_band};
    let ctx = egui::Context::default();
    let mut advanced = 0.0_f32;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let before = ui.cursor().top();
        let _ = hero_band(ui, "Skydive", "副标题", ("已加载", PillKind::Landed), None);
        advanced = ui.cursor().top() - before;
    });
    output.drop_without_applying_deltas();
    assert!(
        (advanced - HERO_HEIGHT).abs() < 0.5,
        "hero 游标推进应≈{HERO_HEIGHT}：{advanced}"
    );
}
#[test]
fn card_badge_text_meets_wcag_aa_for_semantic_colors() {
    use crate::theme::{Theme, ff as sky};
    let theme = Theme::default();
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    let ink = rgb(theme.ink);
    for (name, color) in [
        ("CANOPY", sky::CANOPY),
        ("CUTAWAY", sky::CUTAWAY),
        ("LANDED", sky::LANDED),
        ("HOLD", sky::HOLD),
    ] {
        let fill = theme.surface.lerp_to_gamma(color, 0.2);
        let contrast = wcag_contrast(rgb(fill), ink);
        assert!(
            contrast >= 4.5,
            "{name} 徽章 ink 字/底对比度应 ≥4.5:1：{contrast:.3}"
        );
    }
    let source = include_str!("ff_ui.rs");
    let start = source.find("pub fn badge(").expect("ff_ui 应有 badge");
    let body = &source[start..];
    let body = &body[..body.find("\n}\n").expect("badge 应有函数体")];
    assert!(body.contains("let fill = badge_fill(theme, color);"));
    assert!(body.contains("painter.galley(pos, galley, theme.ink);"));
}
#[test]
fn primary_button_states_keep_wcag_aa() {
    use crate::ff_ui::primary_fill;
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    let white = [255, 255, 255];
    for (name, pressed, hovered) in [
        ("base", false, false),
        ("hover", false, true),
        ("pressed", true, false),
        ("pressed+hover", true, true),
    ] {
        let fill = primary_fill(true, pressed, hovered);
        let contrast = wcag_contrast(rgb(fill), white);
        assert!(
            contrast >= 4.5,
            "主按钮 {name} 白字对比度应 ≥4.5:1：{contrast:.3}"
        );
    }
    let base = wcag_contrast(rgb(primary_fill(true, false, false)), white);
    let hover = wcag_contrast(rgb(primary_fill(true, false, true)), white);
    let pressed = wcag_contrast(rgb(primary_fill(true, true, false)), white);
    assert!(
        base < hover && hover < pressed,
        "悬停/按下应依次更暗：{base:.3}/{hover:.3}/{pressed:.3}"
    );
    let source = include_str!("theme.rs");
    assert!(source.contains("6.05") && source.contains("7.29"));
}
#[test]
fn segmented_track_is_visible_against_card_background() {
    use crate::ff_ui::segment_track;
    use crate::theme::Theme;
    let theme = Theme::default();
    let track = segment_track(&theme);
    assert_eq!(track, theme.surface);
    assert_ne!(track, theme.field, "分段轨道应区别于卡片底色 theme.field");
}
#[test]
fn segmented_keeps_option_order_in_rtl_parent() {
    use crate::ff_ui::{Opt, segmented};
    use crate::theme::Theme;
    let opts: [Opt; 2] = [("proxy", "转发给外部服务"), ("native", "Codexs 自己处理")];
    let mut value = "native".to_string();
    let theme = Theme::default();
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let mut rects = [egui::Rect::NOTHING; 2];
    let output = ctx.run_ui(input, |ui| {
        let rtl = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(rtl, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(330.0, 60.0), rtl, |ui| {
                ui.set_width(330.0);
                segmented(ui, &theme, "test-order", &opts, &mut value);
            });
        });
        let id = |i| egui::Id::unique(("segment", "test-order", i));
        for (i, slot) in rects.iter_mut().enumerate() {
            *slot = ui.ctx().read_response(id(i)).expect("应注册分段").rect;
        }
    });
    output.drop_without_applying_deltas();
    assert!(
        rects[0].left() < rects[1].left(),
        "RTL 父布局下 options[0] 应在左：{rects:?}"
    );
    assert!(rects[0].right() <= rects[1].left());
    assert_eq!(value, "native");
}
#[test]
fn toggle_switch_dim_and_cursor_follow_enabled_state() {
    use crate::ff_ui::{switch_cursor, switch_dim};
    assert_eq!(switch_dim(true), 1.0);
    assert!((switch_dim(false) - 0.45).abs() < 1e-6);
    assert_eq!(switch_cursor(true), egui::CursorIcon::PointingHand);
    assert_eq!(switch_cursor(false), egui::CursorIcon::Default);
    let source = include_str!("ff_ui.rs");
    let start = source
        .find("pub fn toggle_switch(")
        .expect("ff_ui 应有 toggle_switch");
    let body = &source[start..];
    let body = &body[..body.find("\n}\n").expect("toggle_switch 应有函数体")];
    assert!(body.contains(".gamma_multiply(dim)"));
    assert!(body.contains("Color32::from_white_alpha((255.0 * dim) as u8)"));
    assert!(body.contains("switch_cursor(enabled)"));
}
