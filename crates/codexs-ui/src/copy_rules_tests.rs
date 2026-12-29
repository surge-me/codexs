//! 低认知负担 A 文案门禁（265 报告 §3 R1–R2、§5）：行内只画标签，desc/hint 只进悬停 tip。

use egui::{Context, RawInput, Rect, pos2, vec2};

use crate::theme::Theme;
use crate::widgets::{compose_row_tip, left_text_tip};

fn headless_input() -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
        ..Default::default()
    }
}

fn rendered_texts(output: &egui::FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|cs| match &cs.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

/// 源码结构扫描用：把字符串字面量内容与 `//` 行注释替换为空格（保持字节长度与换行），
/// 避免注释或文案里的关键词误伤；字符串/注释内的非 ASCII 字节逐字节替换后仍是合法 UTF-8。
fn code_only(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
                out.push(b' ');
            } else if b == b'\\' {
                escaped = true;
                out.push(b' ');
            } else if b == b'"' {
                in_str = false;
                out.push(b'"');
            } else if b == b'\n' {
                out.push(b'\n');
            } else {
                out.push(b' ');
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push(b'"');
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8(out).expect("code_only 输出应保持合法 UTF-8")
}

/// 取 `signature`（如 `fn left_text_tip(`）对应函数体的内部片段（按花括号配对；调用前先 `code_only`）。
fn fn_body<'a>(code: &'a str, signature: &str) -> &'a str {
    let start = code
        .find(signature)
        .unwrap_or_else(|| panic!("源码应有 {signature}"));
    let open = start + code[start..].find('{').expect("函数应有函数体");
    brace_block(&code[open..])
}

/// 给定从 `{` 开始的片段，返回花括号内层片段。
fn brace_block(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[1..i];
                }
            }
            _ => {}
        }
    }
    panic!("花括号未闭合");
}

/// 从 `code`（长度与 `raw` 一致的 `code_only` 结果）中找出所有 `marker(` 调用，返回对应的 `raw` 参数原文。
fn call_args(raw: &str, code: &str, marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = code[from..].find(marker) {
        let start = from + rel + marker.len();
        let bytes = code.as_bytes();
        let mut depth = 1usize;
        let mut i = start;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        out.push(raw[start..i.saturating_sub(1)].to_string());
        from = i;
    }
    out
}

#[test]
fn left_text_tip_renders_only_label_inline() {
    let theme = Theme::default();
    let ctx = Context::default();
    let desc = "很长的说明文字只应出现在悬停提示里";
    let hint = "key_name";
    let output = ctx.run_ui(headless_input(), |ui| {
        left_text_tip(ui, &theme, "标签", desc, Some(hint), "补充提示");
    });
    let texts = rendered_texts(&output);
    output.drop_without_applying_deltas();
    assert!(
        texts.iter().any(|text| text == "标签"),
        "行内应出现标签：{texts:?}"
    );
    assert!(
        texts.iter().all(|text| !text.contains("很长的说明文字")),
        "行内不应出现 desc：{texts:?}"
    );
    assert!(
        texts.iter().all(|text| !text.contains("key_name")),
        "行内不应出现 hint：{texts:?}"
    );
    assert!(
        texts.iter().all(|text| !text.contains("补充提示")),
        "行内不应出现 tip：{texts:?}"
    );
}

#[test]
fn compose_row_tip_orders_segments_and_falls_back_to_desc() {
    assert_eq!(
        compose_row_tip("说明", Some("键名"), "补充"),
        "说明\n补充\n键名"
    );
    assert_eq!(compose_row_tip("说明", None, "补充"), "说明\n补充");
    assert_eq!(compose_row_tip("说明", Some("键名"), ""), "说明\n键名");
    assert_eq!(compose_row_tip("说明", None, ""), "说明");
    assert_eq!(compose_row_tip("", Some("键名"), "补充"), "补充\n键名");
    assert_eq!(compose_row_tip("", Some(""), ""), "");
    assert_eq!(compose_row_tip("", None, ""), "");
}

#[test]
fn compose_row_tip_dedupes_desc_and_hint_already_in_text() {
    assert_eq!(
        compose_row_tip("说明", None, "标题：说明；保存"),
        "标题：说明；保存"
    );
    assert_eq!(compose_row_tip(" 说明 ", None, "说明文字"), "说明文字");
    assert_eq!(compose_row_tip("说明", Some("key"), "说明 key"), "说明 key");
    assert_eq!(
        compose_row_tip("说明 key", Some("key"), "补充"),
        "说明 key\n补充"
    );
    assert_eq!(
        compose_row_tip("说明", Some("key"), "补充 key"),
        "说明\n补充 key"
    );
    assert_eq!(
        compose_row_tip("说明", Some("键名"), "补充键名"),
        "说明\n补充键名"
    );
}

#[test]
fn left_text_tip_source_has_no_inline_desc_or_hint_labels() {
    let source = include_str!("widgets/layout.rs");
    let start = source
        .find("pub fn left_text_tip(")
        .expect("layout.rs 应有 left_text_tip");
    let body = &source[start..];
    let body = &body[..body.find("\n}\n").expect("left_text_tip 应有函数体")];
    assert!(
        !body.contains("RichText::new(desc)"),
        "left_text_tip 函数体内不应绘制 desc"
    );
    assert!(
        !body.contains("RichText::new(hint)"),
        "left_text_tip 函数体内不应绘制 hint"
    );
    assert!(
        !source.contains("RichText::new(desc)"),
        "layout.rs 不应再行内绘制 desc"
    );
    assert!(
        !source.contains("RichText::new(hint)"),
        "layout.rs 不应再行内绘制 hint"
    );
}

#[test]
fn row_tip_wiring_is_locked_in_source() {
    let layout = code_only(include_str!("widgets/layout.rs"));
    let body = fn_body(&layout, "fn left_text_tip(");
    assert!(
        body.contains("compose_row_tip("),
        "left_text_tip 应调用 compose_row_tip 拼接 desc/hint"
    );
    assert!(
        body.contains("tip(title, theme, compose_row_tip("),
        "left_text_tip 应把拼接结果挂到标签 tip() 上"
    );
    let ff = code_only(include_str!("ff_ui.rs"));
    let body = fn_body(&ff, "fn card_with_tip");
    assert!(
        body.contains("tip(title_resp, theme, tip_text)"),
        "card_with_tip 应把卡头说明挂到标题 tip() 上"
    );
}

#[test]
fn skydive_source_drops_info_bar_callout_and_folds_capability_rows() {
    let source = include_str!("pages_skydive.rs");
    let code = code_only(source);
    let callouts = call_args(source, &code, "callout(");
    assert!(!callouts.is_empty(), "pages_skydive 应有 callout 调用");
    for args in &callouts {
        assert!(
            !args.contains("INFO_BAR"),
            "INFO_BAR 不得再传给 callout：{args}"
        );
    }
    let form = fn_body(&code, "fn show_skydive_form(");
    let coll = form
        .find("collapsing(")
        .expect("show_skydive_form 应有能力说明 collapsing");
    let open = coll + form[coll..].find('{').expect("collapsing 应有闭包体");
    let block = brace_block(&form[open..]);
    let total = form.matches("CAPABILITY_ROWS").count();
    let inside = block.matches("CAPABILITY_ROWS").count();
    assert!(
        inside > 0,
        "能力说明应在 collapsing 闭包内渲染 CAPABILITY_ROWS"
    );
    assert_eq!(
        total, inside,
        "CAPABILITY_ROWS 只应在 collapsing 闭包内出现"
    );
}

#[test]
fn skydive_guardian_readonly_state_uses_short_word_and_tip() {
    let source = include_str!("pages_skydive.rs");
    let start = source
        .find("let guardian_badge =")
        .expect("pages_skydive 应有 guardian_badge");
    let end = source[start..]
        .find("let speed_badge =")
        .map(|offset| start + offset)
        .expect("pages_skydive 应有 speed_badge");
    let guardian = &source[start..end];
    assert!(
        guardian.contains("card_tip(") && guardian.contains("&guardian_card_tip"),
        "Guardian 卡头应走 card_tip"
    );
    assert!(
        guardian.contains("GUARDIAN_SECTION_DESC") && guardian.contains("GUARDIAN_ORDER_NOTE"),
        "GUARDIAN_SECTION_DESC/GUARDIAN_ORDER_NOTE 应进 Guardian 卡头 tip"
    );
    assert!(
        guardian.contains("GUARDIAN_OFF_NOTE") && guardian.contains("GUARDIAN_MAIN_NOTE"),
        "Guardian 只读说明应保留在 tip 素材里"
    );
    assert!(
        guardian.contains("theme::tip(r, t, &tip)"),
        "Guardian 只读 callout 应挂悬停 tip"
    );
    let code = code_only(guardian);
    let callouts = call_args(guardian, &code, "callout(");
    assert!(!callouts.is_empty(), "Guardian 只读状态应有 callout");
    for args in &callouts {
        assert!(
            !args.contains("GUARDIAN_") && !args.contains("note"),
            "Guardian 只读 callout 只应显示短状态词：{args}"
        );
    }
}

#[test]
fn row_padding_y_is_ten() {
    assert_eq!(crate::theme::ROW_PAD_Y, 10.0);
}

#[test]
fn card_tip_renders_title_without_inline_tip_text() {
    let theme = Theme::default();
    let ctx = Context::default();
    let output = ctx.run_ui(headless_input(), |ui| {
        crate::ff_ui::card_tip(
            ui,
            &theme,
            crate::theme::Icon::List,
            "卡片标题",
            "卡片级说明只在悬停时出现",
            None,
            |ui| {
                ui.label("卡内正文");
            },
        );
    });
    let texts = rendered_texts(&output);
    output.drop_without_applying_deltas();
    assert!(texts.iter().any(|text| text == "卡片标题"));
    assert!(texts.iter().any(|text| text == "卡内正文"));
    assert!(
        texts.iter().all(|text| !text.contains("卡片级说明")),
        "卡片级说明不应常驻卡内：{texts:?}"
    );
}
