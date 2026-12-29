//! pages_services 的单元测试（从 pages_codex_tests.rs 迁入 svc_* 测试，并覆盖地址规则与预测三开关状态）。

use super::*;
use crate::pages_features::PREDICTION_GATE_ID;

fn ep(base: &str, model: &str) -> ServiceEndpoint {
    ServiceEndpoint {
        base_url: base.to_string(),
        api_key: String::new(),
        model: model.to_string(),
    }
}

#[test]
fn svc_title_appends_configured_marker_only_when_configured() {
    assert_eq!(svc_title("实时语音（通话）", false), "实时语音（通话）");
    assert_eq!(
        svc_title("实时语音（通话）", true),
        "实时语音（通话） · 已配置"
    );
}

#[test]
fn svc_is_custom_uses_base_url_or_session_flag() {
    assert!(!svc_is_custom("", false));
    assert!(svc_is_custom("", true));
    assert!(svc_is_custom("http://x", false));
    assert!(!svc_is_custom("   ", false));
    assert!(svc_is_custom("http://x", true));
}

#[test]
fn svc_native_note_covers_all_services() {
    for key in [
        "transcribe",
        "voice",
        "cua",
        "prediction",
        "dictation",
        "images",
    ] {
        assert!(
            !svc_native_note(key).trim().is_empty(),
            "{key} 缺少本地行为说明"
        );
    }
    assert!(svc_native_note("transcribe").contains("空文字"));
    assert!(svc_native_note("prediction").contains("503"));
    assert!(svc_native_note("cua").contains("专有通道"));
    assert_eq!(svc_native_note("skydive"), "", "Skydive 已迁出本页");
    assert_eq!(svc_native_note("unknown"), "");
}

#[test]
fn service_titles_and_model_descs_match_plain_copy() {
    for (spec, title, desc) in [
        (
            &TRANSCRIBE,
            "听写转写（语音转文字）",
            "转写模型，例如 whisper-1、gpt-4o-transcribe",
        ),
        (
            &VOICE,
            "实时语音（通话）",
            "实时语音模型，例如 gpt-realtime；留空则用客户端请求的模型",
        ),
        (&CUA, "电脑操控实时通道", "模型名；一般留空"),
        (
            &PREDICTION,
            "输入框预测",
            "预测用的对话模型，例如 gpt-4o-mini；必填",
        ),
        (
            &DICTATION,
            "听写流式（边说边出字）",
            "转写模型，例如 gpt-4o-mini-transcribe；留空默认 gpt-4o-mini-transcribe",
        ),
        (
            &IMAGES,
            "图像生成 / 编辑",
            "图像模型，例如 gpt-image-1；留空则用请求里的模型",
        ),
    ] {
        assert_eq!(spec.title, title, "key={}", spec.key);
        assert_eq!(spec.model_desc, desc, "key={}", spec.key);
    }
}

#[test]
fn visible_copy_avoids_internal_paths_and_header_names() {
    let forbidden = [
        "/backend-api",
        "/realtime/v1",
        "X-",
        "X-Voice-Model",
        "X-Cua-Model",
        "X-Skydive-Model",
        "X-Prediction-Model",
        "X-Dictation-Model",
        "X-Images-Model",
        "fake_services.json",
        "wham/realtime/calls",
    ];
    let mut texts: Vec<&str> = vec![
        INTRO,
        BASE_DESC,
        KEY_DESC,
        SOURCE_DESC,
        PROPRIETARY_NOTE,
        DICTATION_NOTE,
        MAGPIE_TITLE,
        MAGPIE_DESC,
        MAGPIE_PH,
        MAGPIE_TOKEN_DESC,
        model_note("prediction"),
        model_note("transcribe"),
        SKYDIVE_HANDOFF_TITLE,
        SKYDIVE_HANDOFF_DESC,
        SKYDIVE_GOTO_LABEL,
        SKYDIVE_GOTO_TIP,
    ];
    for row in PREDICTION_ROWS_COPY {
        texts.extend(row);
    }
    for spec in [&TRANSCRIBE, &VOICE, &CUA, &PREDICTION, &DICTATION, &IMAGES] {
        texts.push(spec.title);
        texts.push(spec.model_desc);
        texts.push(svc_native_note(spec.key));
    }
    for text in texts {
        for bad in forbidden {
            assert!(!text.contains(bad), "可见文案「{text}」不应包含 {bad}");
        }
    }
    assert!(BASE_DESC.contains("OpenAI 兼容接口地址"));
    assert!(KEY_DESC.contains("Authorization: Bearer"));
    assert!(PROPRIETARY_NOTE.contains("OpenAI 专有通道"));
    assert!(DICTATION_NOTE.contains("/v1/audio/transcriptions"));
    assert!(SKYDIVE_HANDOFF_TITLE.contains("电脑操控助手"));
    assert!(SKYDIVE_HANDOFF_DESC.contains("「Skydive」页"));
    assert!(SKYDIVE_GOTO_TIP.contains("Guardian"));
    assert!(model_note("prediction").contains("503"));
    assert!(model_note("transcribe").contains("不指定模型名称"));
    assert_eq!(PREDICTION_ROWS_COPY.len(), 3);
}

#[test]
fn openai_url_matches_server_rules() {
    let want = "https://api.openai.com/v1/chat/completions";
    for base in [
        "https://api.openai.com",
        "https://api.openai.com/",
        "https://api.openai.com/v1",
        "https://api.openai.com/v1/",
        "https://api.openai.com/v1/chat/completions",
        "https://api.openai.com/v1/chat/completions/",
    ] {
        assert_eq!(openai_url(base, "/chat/completions"), want, "base={base}");
    }
    assert_eq!(
        openai_url(
            " https://api.openai.com/V1/Chat/Completions ",
            "/chat/completions"
        ),
        "https://api.openai.com/V1/Chat/Completions"
    );
    assert_eq!(
        openai_url("http://127.0.0.1:3425/", "/chat/completions"),
        "http://127.0.0.1:3425/v1/chat/completions"
    );
    assert_eq!(
        openai_url("https://gw.example.com/openai/v1", "/audio/transcriptions"),
        "https://gw.example.com/openai/v1/audio/transcriptions"
    );
    assert_eq!(
        openai_url("https://gw.example.com/openai", "/audio/transcriptions"),
        "https://gw.example.com/openai/v1/audio/transcriptions"
    );
    assert_eq!(
        openai_url(
            "wss://api.openai.com/v1/realtime?intent=transcription",
            "/realtime"
        ),
        "wss://api.openai.com/v1/realtime?intent=transcription"
    );
    assert_eq!(
        openai_url("https://api.openai.com", "/realtime"),
        "https://api.openai.com/v1/realtime"
    );
    assert_eq!(
        openai_url("https://x.test/v1?api-version=1", "/chat/completions"),
        "https://x.test/v1/chat/completions?api-version=1"
    );
    assert_eq!(openai_url("https://x.test", ""), "https://x.test");
}

#[test]
fn append_query_keeps_existing_key_and_appends_new_one() {
    assert_eq!(
        append_query("wss://api.openai.com/v1/realtime", "intent=transcription"),
        "wss://api.openai.com/v1/realtime?intent=transcription"
    );
    assert_eq!(
        append_query(
            "wss://api.openai.com/v1/realtime?intent=transcription",
            "intent=transcription"
        ),
        "wss://api.openai.com/v1/realtime?intent=transcription"
    );
    assert_eq!(
        append_query("https://x.test/v1/realtime?a=1", "intent=transcription"),
        "https://x.test/v1/realtime?a=1&intent=transcription"
    );
    assert_eq!(
        append_query(
            "https://x.test/v1/realtime?a=1&intent=other",
            "intent=transcription"
        ),
        "https://x.test/v1/realtime?a=1&intent=other"
    );
}

#[test]
fn openai_images_url_maps_generations_and_edits_including_swapped_tail() {
    assert_eq!(
        openai_images_url("https://api.openai.com", false),
        "https://api.openai.com/v1/images/generations"
    );
    assert_eq!(
        openai_images_url("https://api.openai.com/v1/", true),
        "https://api.openai.com/v1/images/edits"
    );
    assert_eq!(
        openai_images_url("https://api.openai.com/v1/images/generations", false),
        "https://api.openai.com/v1/images/generations"
    );
    assert_eq!(
        openai_images_url("https://api.openai.com/v1/images/generations", true),
        "https://api.openai.com/v1/images/edits"
    );
    assert_eq!(
        openai_images_url("https://api.openai.com/v1/images/edits", false),
        "https://api.openai.com/v1/images/generations"
    );
    assert_eq!(
        openai_images_url("https://api.openai.com/v1/images/edits", true),
        "https://api.openai.com/v1/images/edits"
    );
}

#[test]
fn http_to_ws_converts_http_schemes_only() {
    assert_eq!(
        http_to_ws("http://127.0.0.1:3425/v1/realtime"),
        "ws://127.0.0.1:3425/v1/realtime"
    );
    assert_eq!(
        http_to_ws("https://api.openai.com/v1/realtime"),
        "wss://api.openai.com/v1/realtime"
    );
    assert_eq!(
        http_to_ws("HTTPS://api.openai.com/v1/realtime"),
        "wss://api.openai.com/v1/realtime"
    );
    assert_eq!(http_to_ws("ws://127.0.0.1:9000/x"), "ws://127.0.0.1:9000/x");
    assert_eq!(
        http_to_ws("wss://api.openai.com/v1/realtime"),
        "wss://api.openai.com/v1/realtime"
    );
    assert_eq!(http_to_ws("no-scheme"), "no-scheme");
}

#[test]
fn previews_show_unfilled_placeholder_when_base_empty() {
    for key in [
        "transcribe",
        "voice",
        "cua",
        "prediction",
        "dictation",
        "images",
    ] {
        assert_eq!(
            preview_for(key, &ep("", "m")),
            "未填写接口地址",
            "key={key}"
        );
        assert_eq!(
            preview_for(key, &ep("   ", "m")),
            "未填写接口地址",
            "key={key}"
        );
    }
    assert_eq!(magpie_preview(""), "未填写接口地址");
    assert_eq!(magpie_preview("  "), "未填写接口地址");
}

#[test]
fn previews_follow_server_url_rules() {
    assert_eq!(
        preview_for("transcribe", &ep("https://api.openai.com/v1", "")),
        "POST https://api.openai.com/v1/audio/transcriptions"
    );
    assert_eq!(
        preview_for("transcribe", &ep("http://127.0.0.1:3425", "")),
        "POST http://127.0.0.1:3425/v1/audio/transcriptions"
    );
    assert_eq!(
        preview_for("prediction", &ep("https://api.openai.com", "")),
        "POST https://api.openai.com/v1/chat/completions（未填模型）"
    );
    assert_eq!(
        preview_for(
            "prediction",
            &ep("https://api.openai.com/v1", "gpt-4o-mini")
        ),
        "POST https://api.openai.com/v1/chat/completions"
    );
    assert_eq!(
        preview_for(
            "images",
            &ep("https://api.openai.com/v1/images/generations", "")
        ),
        "POST https://api.openai.com/v1/images/generations 与 POST https://api.openai.com/v1/images/edits"
    );
    assert_eq!(
        preview_for("images", &ep("https://api.openai.com/v1", "")),
        "POST https://api.openai.com/v1/images/generations 与 POST https://api.openai.com/v1/images/edits"
    );
    assert_eq!(
        preview_for("voice", &ep("https://api.openai.com", "")),
        "POST https://api.openai.com/v1/realtime/calls（WebRTC 语音通话，SDP 协商）"
    );
    assert_eq!(
        preview_for("dictation", &ep("https://api.openai.com", "")),
        "WebSocket wss://api.openai.com/v1/realtime?intent=transcription"
    );
    assert_eq!(
        preview_for("dictation", &ep("http://127.0.0.1:3425/", "")),
        "WebSocket ws://127.0.0.1:3425/v1/realtime?intent=transcription"
    );
    assert_eq!(
        preview_for(
            "dictation",
            &ep("wss://api.openai.com/v1/realtime?intent=transcription", "")
        ),
        "WebSocket wss://api.openai.com/v1/realtime?intent=transcription"
    );
    assert_eq!(
        preview_for(
            "dictation",
            &ep("https://api.openai.com/v1/realtime?foo=1", "")
        ),
        "WebSocket wss://api.openai.com/v1/realtime?foo=1&intent=transcription"
    );
    assert_eq!(
        preview_for("cua", &ep("https://api.openai.com/v1/", "")),
        "POST https://api.openai.com/v1/realtime/cua（原样转发）"
    );
    assert_eq!(preview_for("skydive", &ep("https://example.com/", "")), "");
    assert_eq!(
        magpie_preview("https://example.com/"),
        "GET https://example.com/backend-api/codex/models?client_version=0.180.0"
    );
}

#[test]
fn prediction_toggle_lines_cover_all_on_states() {
    let lines = prediction_toggle_lines(Ok(Some(true)), Some(Ok(true)), Some(Ok(true)));
    assert_eq!(
        lines,
        [
            "桌面端设置「输入框预测」：已设置：开",
            "服务端开关「输入框预测」：开",
            "Statsig 开关 4290031608：开",
        ]
    );
    let lines = prediction_toggle_lines(Ok(None), Some(Ok(true)), Some(Ok(true)));
    assert_eq!(lines[0], "桌面端设置「输入框预测」：未设置（默认开）");
}

#[test]
fn prediction_toggle_lines_point_to_pages_when_off() {
    let lines = prediction_toggle_lines(Ok(Some(false)), Some(Ok(false)), Some(Ok(false)));
    assert_eq!(
        lines[0],
        "桌面端设置「输入框预测」：已设置：关（到「客户端配置」页打开）"
    );
    assert_eq!(
        lines[1],
        "服务端开关「输入框预测」：关（到「官方功能开关」页打开）"
    );
    assert_eq!(
        lines[2],
        "Statsig 开关 4290031608：关（到「官方功能开关」页 →「Codex 专属功能」→「输入框预测」打开）"
    );
}

#[test]
fn prediction_toggle_lines_report_read_failures_and_unloaded_snapshot() {
    let lines = prediction_toggle_lines(
        Err("读 config.toml 失败".to_string()),
        Some(Err("缺 wham_predictions_config.json".to_string())),
        Some(Err("gate not found".to_string())),
    );
    assert_eq!(lines[0], "桌面端设置「输入框预测」：读取失败");
    assert_eq!(
        lines[1],
        "服务端开关「输入框预测」：读取失败：缺 wham_predictions_config.json"
    );
    assert_eq!(lines[2], "Statsig 开关 4290031608：读取失败");

    let lines = prediction_toggle_lines(Ok(Some(true)), Some(Ok(true)), None);
    assert_eq!(
        lines[2],
        "Statsig 开关 4290031608：未加载（到「官方功能开关」页刷新）"
    );
    let lines = prediction_toggle_lines(Ok(Some(true)), None, Some(Ok(true)));
    assert_eq!(
        lines[1],
        "服务端开关「输入框预测」：未加载（到「官方功能开关」页刷新）"
    );
}

#[test]
fn missing_prediction_switches_covers_all_on_off_and_unknown_states() {
    assert!(missing_prediction_switches(Ok(Some(true)), Ok(true), Some(Ok(true))).is_empty());
    assert_eq!(
        missing_prediction_switches(Ok(Some(true)), Ok(true), Some(Ok(false))),
        vec!["功能开关"]
    );
    // 桌面端未设置（None）按默认开处理，不算缺。
    assert!(missing_prediction_switches(Ok(None), Ok(true), Some(Ok(true))).is_empty());
    // 读取失败、快照未加载或读取失败都计入缺失，不 panic。
    assert_eq!(
        missing_prediction_switches(Err("读 config.toml 失败".into()), Ok(true), Some(Ok(true))),
        vec!["桌面端开关"]
    );
    assert_eq!(
        missing_prediction_switches(Ok(Some(true)), Ok(true), Some(Err("gate not found".into()))),
        vec!["功能开关"]
    );
    assert_eq!(
        missing_prediction_switches(Ok(Some(false)), Ok(false), None),
        vec!["桌面端开关", "服务端开关", "功能开关"]
    );
    assert_eq!(
        missing_prediction_switches(Ok(Some(true)), Err("缺响应文件".into()), Some(Ok(true))),
        vec!["服务端开关"]
    );
}

#[test]
fn prediction_ready_requires_all_three_confirmed_on() {
    assert!(prediction_ready(Ok(Some(true)), Ok(true), Some(Ok(true))));
    assert!(prediction_ready(Ok(None), Ok(true), Some(Ok(true))));
    assert!(!prediction_ready(Ok(Some(false)), Ok(true), Some(Ok(true))));
    assert!(!prediction_ready(Ok(Some(true)), Ok(false), Some(Ok(true))));
    assert!(!prediction_ready(Ok(Some(true)), Ok(true), Some(Ok(false))));
    assert!(!prediction_ready(Ok(Some(true)), Ok(true), None));
    assert!(!prediction_ready(
        Ok(Some(true)),
        Ok(true),
        Some(Err("x".into()))
    ));
    assert!(!prediction_ready(
        Ok(Some(true)),
        Err("x".into()),
        Some(Ok(true))
    ));
}

#[test]
fn set_desktop_switch_inserts_and_overwrites_key() {
    let mut form = crate::actions::CodexForm::default();
    form.desktop.push(("other".to_string(), false));
    set_desktop_switch(&mut form, true);
    assert_eq!(
        form.desktop,
        vec![
            ("other".to_string(), false),
            (PREDICTION_DESKTOP_KEY.to_string(), true)
        ]
    );
    set_desktop_switch(&mut form, false);
    assert_eq!(
        form.desktop,
        vec![
            ("other".to_string(), false),
            (PREDICTION_DESKTOP_KEY.to_string(), false)
        ],
        "覆盖已有键，不新增重复项"
    );
    assert_eq!(form.desktop.len(), 2);
}

#[test]
fn prediction_server_index_finds_wham_predictions() {
    let idx = prediction_server_index().expect("应有输入框预测服务端开关");
    let sw = &feature_switches::SERVER_SWITCHES[idx];
    assert!(sw.files.contains(&PREDICTION_SERVER_FILE));
    assert_eq!(sw.field, "is_enabled");
}

#[test]
fn prediction_open_plan_treats_unset_desktop_as_already_on() {
    use crate::feature_switches::{PredictionOpenPlan, prediction_open_plan};

    let off = PredictionOpenPlan {
        gate: false,
        server: false,
        desktop: false,
    };
    assert_eq!(
        prediction_open_plan(Some(true), true, true),
        off,
        "全开不写"
    );
    assert_eq!(
        prediction_open_plan(None, true, true),
        off,
        "未设置默认开不写"
    );
    assert_eq!(
        prediction_open_plan(Some(false), true, true),
        PredictionOpenPlan {
            desktop: true,
            ..off
        },
        "显式关闭才写桌面端"
    );
    assert_eq!(
        prediction_open_plan(Some(true), true, false),
        PredictionOpenPlan { gate: true, ..off },
        "仅 gate 关时只开 gate"
    );
    assert_eq!(
        prediction_open_plan(Some(true), false, true),
        PredictionOpenPlan {
            server: true,
            ..off
        },
        "仅服务端关时只开服务端"
    );
}

#[test]
fn prediction_open_base_reports_all_failed_partial_and_success() {
    use crate::feature_switches::prediction_open_base;

    let failed = prediction_open_base(&[], &[], &["功能开关：快照缺失".to_string()]);
    assert!(
        failed.starts_with("打开「输入框预测」失败：功能开关：快照缺失"),
        "{failed}"
    );
    assert!(!failed.contains("备份"), "{failed}");
    assert!(!failed.contains("无（新建文件）"), "{failed}");
    assert!(!failed.contains("已成功的已写入"), "{failed}");

    let backup = std::path::PathBuf::from("a.bak");
    let shown = backup.display().to_string();
    let backups = vec![backup];
    let partial = prediction_open_base(
        &["服务端开关"],
        &backups,
        &["桌面端开关：config.toml 不可写".to_string()],
    );
    assert!(partial.contains("已打开：服务端开关"), "{partial}");
    assert!(
        partial.contains("失败项：桌面端开关：config.toml 不可写"),
        "{partial}"
    );
    assert!(partial.contains(&shown), "{partial}");
    assert!(partial.contains("重启 Codex 后生效"), "{partial}");

    let ok = prediction_open_base(&["功能开关", "服务端开关", "桌面端开关"], &backups, &[]);
    assert_eq!(
        ok,
        format!("已打开「输入框预测」的三处开关（备份：{shown}）；重启 Codex 后生效")
    );
}

#[test]
fn apply_prediction_form_updates_key_in_place_and_replaces_only_on_err() {
    use crate::actions::CodexForm;
    use crate::feature_switches::apply_prediction_form;

    let mut current: Result<CodexForm, String> = Ok(CodexForm {
        model: "edited-in-form".to_string(),
        desktop: vec![(PREDICTION_DESKTOP_KEY.to_string(), false)],
        ..CodexForm::default()
    });
    let saved = CodexForm {
        desktop: vec![(PREDICTION_DESKTOP_KEY.to_string(), true)],
        ..CodexForm::default()
    };
    apply_prediction_form(&mut current, true, saved.clone());
    let form = current.expect("Ok 时应保持 Ok");
    assert_eq!(form.model, "edited-in-form", "期间其它编辑应保留");
    assert!(
        form.desktop
            .iter()
            .any(|(key, value)| key == PREDICTION_DESKTOP_KEY && *value)
    );

    let mut failed: Result<CodexForm, String> = Err("读取失败".to_string());
    apply_prediction_form(&mut failed, false, saved);
    let form = failed.expect("Err 时应替换为写盘用的表单");
    assert_eq!(
        form.desktop,
        vec![(PREDICTION_DESKTOP_KEY.to_string(), true)]
    );
}

#[test]
fn prediction_gate_id_matches_extra_named_gate() {
    assert_eq!(PREDICTION_GATE_ID, "4290031608");
    assert_eq!(
        crate::pages_features::EXTRA_NAMED_GATES[0].id,
        PREDICTION_GATE_ID
    );
}

#[test]
fn configured_service_count_counts_base_urls_custom_flags_and_magpie() {
    use crate::actions::ServicesForm;
    let mut form = ServicesForm::default();
    let mut custom = HashSet::new();
    assert_eq!(configured_service_count(&form, &custom), 0);
    form.transcribe.base_url = "https://api.openai.com/v1".to_string();
    assert_eq!(configured_service_count(&form, &custom), 1);
    custom.insert("voice".to_string());
    assert_eq!(configured_service_count(&form, &custom), 2);
    form.magpie.token = "tok".to_string();
    assert_eq!(configured_service_count(&form, &custom), 3);
    form.images.base_url = "   ".to_string();
    assert_eq!(
        configured_service_count(&form, &custom),
        3,
        "空白地址不算已配置"
    );
    form.magpie.base_url = "https://example.com".to_string();
    assert_eq!(
        configured_service_count(&form, &custom),
        3,
        "magpie 只计一次"
    );
    form.cua.base_url = "https://x.test".to_string();
    assert_eq!(configured_service_count(&form, &custom), 4);
}

#[test]
fn native_short_stays_under_thirty_chars_and_says_not_forwarded() {
    assert!(
        NATIVE_SHORT.chars().count() <= 30,
        "len={}",
        NATIVE_SHORT.chars().count()
    );
    assert!(NATIVE_SHORT.contains("Codex 原生"));
    assert!(NATIVE_SHORT.contains("不转发"));
}

fn fn_body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("源码应有 {signature}"));
    let open = start + src[start..].find('{').expect("函数应有函数体");
    let mut depth = 0usize;
    for (i, b) in src.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..=i];
                }
            }
            _ => {}
        }
    }
    panic!("{signature} 花括号未闭合");
}

#[test]
fn svc_block_renders_short_native_note_only() {
    let src = include_str!("pages_services/view.rs");
    let body = fn_body(src, "fn svc_block(");
    assert!(
        body.contains("Label::new(theme::weak(t, NATIVE_SHORT))"),
        "Codex 原生状态应只画 NATIVE_SHORT 短句"
    );
    for line in body.lines().filter(|l| l.contains("Label::new(")) {
        assert!(
            !line.contains("note"),
            "行内 Label 不得渲染长 note（NC6）：{line}"
        );
    }
    assert!(
        body.contains("theme::tip(resp, t, &ntip)"),
        "长 note 应挂在悬停 tip"
    );
}
