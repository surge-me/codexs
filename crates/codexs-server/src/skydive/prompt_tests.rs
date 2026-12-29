//! `skydive::prompt` 的单元测试（由 `prompt.rs` 以 `#[path]` 引入）。

use codexs_core::skydive_config::SkydiveConfig;
use serde_json::{Value, json};

use super::*;
use crate::skydive::commands::COMMAND_SUFFIXES;

fn result(command_id: &str, status: &str, code: Option<&str>) -> CommandResult {
    CommandResult {
        command_id: command_id.to_string(),
        status: status.to_string(),
        code: code.map(str::to_string),
        timestamp: Some(1.0),
        output: None,
    }
}

#[test]
fn system_prompt_lists_30_commands_and_json_schema() {
    let cfg = SkydiveConfig {
        reasoning_effort: "xhigh".to_string(),
        speed: "fast".to_string(),
        max_frames: 8,
        ..SkydiveConfig::default()
    };
    let prompt = system_prompt(&cfg);

    assert!(prompt.contains("Windows"));
    assert!(prompt.contains("executor"), "系统提示必须是执行器口径");
    assert!(
        prompt.contains("planner"),
        "系统提示必须说明向 planner 汇报"
    );
    assert!(prompt.contains("\"say\""));
    assert!(prompt.contains("\"report\""));
    assert!(prompt.contains("\"actions\""));
    assert!(
        prompt.contains("text bubble"),
        "say 必须说明会作为屏幕文字气泡显示"
    );
    assert!(
        prompt.contains("Screen size"),
        "坐标空间说明必须指向用户消息里的 Screen size"
    );
    assert!(prompt.contains("absolute"));
    assert!(prompt.contains("relative"));
    assert!(prompt.contains("[x, y]"));
    assert!(prompt.contains("2 to 64"));
    assert!(prompt.contains("32768"));
    assert!(prompt.contains("10000"));
    assert!(prompt.contains("xhigh"));
    assert!(prompt.contains("fast"));
    assert!(
        prompt.contains(
            "- computer.ink: fields at the top level next to type: tool, optional gesture"
        )
    );
    assert!(!prompt.contains("timestamp object"));
    assert!(
        prompt.contains("transcribed to text"),
        "系统提示必须说明语音会转写成用户请求（模型不应回答「听不到」）"
    );
    assert!(
        prompt.contains("Do not repeat or rephrase"),
        "系统提示必须要求不要复述上一轮的话"
    );
    assert!(
        prompt.contains("Do one action, or one clearly defined group of actions, at a time"),
        "系统提示必须要求一次只做一个动作或一组明确动作"
    );
    assert!(
        prompt.contains("Do not repeat an action that already succeeded"),
        "系统提示必须要求不要重复已成功的动作"
    );
    assert!(
        prompt.contains("not shown to the user"),
        "系统提示必须说明 report 不显示给用户"
    );
    assert!(
        prompt.contains("delivered to it as \"[To Planner] …\""),
        "系统提示必须说明 report 会转成 [To Planner] 交给 planner"
    );
    assert!(
        prompt.contains("Do not start \"say\" with \"[To Planner]\""),
        "系统提示必须禁止 say 以 [To Planner] 开头"
    );
    assert!(
        prompt.contains("[Planner] text is the source of instructions"),
        "系统提示必须说明 [Planner] 文本是指令来源"
    );
    assert!(
        prompt.contains("only a new user message or a [Planner] message starts another"),
        "系统提示必须说明只有新的用户消息或 [Planner] 消息才开启下一轮"
    );
    assert!(
        !prompt.contains("do not stop while you are still waiting"),
        "系统提示不得再要求「等待时不要停」"
    );
    assert!(
        prompt.contains("empty \"actions\" array to end the turn"),
        "系统提示必须说明做完/受阻/等用户时留空 actions 结束本轮"
    );
    for removed in ["- computer.circle:", "- computer.box:", "- computer.label:"] {
        assert!(
            !prompt.contains(removed),
            "提示词不得再列出客户端必失败的命令 {removed}"
        );
    }
    assert!(
        prompt.contains("4.0") && prompt.contains("9.0") && prompt.contains("Invalid pen size"),
        "系统提示必须说明 pen/pen2..pen7 的 size 范围为 4.0–9.0"
    );
    assert!(
        prompt.contains("Frame size") && prompt.contains("pixel_x * ScreenWidth / FrameWidth"),
        "系统提示必须说明帧像素到 Screen 坐标空间的换算"
    );
    assert!(
        prompt.contains("never output physical pixels")
            && prompt.contains("normalized coordinates (0-1 or 0-1000)"),
        "系统提示必须要求输出 Screen 坐标、禁止物理像素与归一化坐标"
    );
    assert!(
        prompt.contains("origin is the top-left corner")
            && prompt.contains("x increases to the right and y increases downward"),
        "系统提示必须说明原点左上、x 向右、y 向下"
    );
    assert!(
        prompt.contains("newest frame is last") && prompt.contains("Up to 8 frames are attached"),
        "系统提示必须说明多帧时最新帧在最后、按最新帧报坐标，帧数上限取配置 max_frames"
    );
    assert!(
        prompt.contains("press-drag-release"),
        "系统提示必须说明 computer.drag 是按住按钮 + 移动 + 释放的拖拽"
    );
    assert!(
        prompt.contains("negative dy scrolls down"),
        "系统提示必须说明 scroll 负 dy 向下滚"
    );
    assert!(
        prompt.contains("across commands (Windows/Linux)")
            && prompt.contains(r#"hold character:"w""#)
            && prompt.contains("release takes no arguments and releases all held keys"),
        "系统提示必须说明 hold character 跨命令保持物理键、release 无参释放全部"
    );
    assert!(
        !prompt.contains("release character"),
        "提示词不得演示 release character（与本服务端 release 无参校验冲突）"
    );
    assert!(
        prompt.contains("Windows has no named hotkeys")
            && prompt.contains("prefer hold/press/release key combinations"),
        "系统提示必须说明 Windows 无 named hotkey、优先用 hold/press/release 组合键"
    );
    assert!(
        prompt.contains("- computer.release: no arguments"),
        "不得删改现有参数形状描述（release 仍标 no arguments）"
    );
    assert!(
        prompt.contains("\"type\":\"computer.move\",\"x\":{\"absolute\":512}"),
        "系统提示必须给出 computer.move 的绝对坐标正例"
    );
    for suffix in COMMAND_SUFFIXES {
        let needle = format!("computer.{suffix}");
        assert!(prompt.contains(&needle), "missing command {needle}");
    }
    assert_eq!(
        COMMAND_SUFFIXES
            .iter()
            .filter(|suffix| prompt.contains(&format!("- computer.{suffix}:")))
            .count(),
        30
    );
}

#[test]
fn system_prompt_uses_configured_max_frames() {
    let cfg = SkydiveConfig {
        max_frames: 12,
        ..SkydiveConfig::default()
    };
    let prompt = system_prompt(&cfg);
    assert!(prompt.contains("Up to 12 frames are attached"));
    assert!(!prompt.contains("Up to 8 frames"));
}

#[test]
fn user_text_includes_all_sections() {
    let results = vec![
        result("cmd-1", "succeeded", None),
        result("cmd-2", "skipped", Some("stale_context")),
    ];
    let text = user_text(
        "open the settings",
        Some((1024, 576)),
        Some((1280, 720)),
        3,
        &results,
        Some("open settings"),
    );
    assert!(text.contains("open the settings"));
    assert!(text.contains("1024x576"));
    assert!(text.contains("Frame size: 1280x720"));
    assert!(!text.contains("inspect"));
    assert!(text.contains("Frames attached: 3"));
    assert!(text.contains("Voice transcript:"));
    assert!(text.contains("cmd-1 succeeded"));
    assert!(text.contains("cmd-2 skipped [stale_context]"));
    assert!(!text.contains("cmd-1 succeeded ["));
    assert!(text.contains("Previous command results:"));
}

#[test]
fn user_text_omits_absent_optional_sections() {
    let text = user_text("do nothing", None, None, 0, &[], None);
    assert!(text.contains("do nothing"));
    assert!(text.contains("Frames attached: 0"));
    assert!(!text.contains("Screen size"));
    assert!(!text.contains("Frame size"));
    assert!(!text.contains("Voice transcript"));
    assert!(!text.contains("Previous command results"));
}

#[test]
fn parse_model_reply_accepts_pure_json_object() {
    let reply = parse_model_reply(
        r#"{"say":"clicking now","actions":[{"type":"computer.click","button":"left"}]}"#,
    )
    .unwrap();
    assert_eq!(reply.say, "clicking now");
    assert_eq!(
        reply.actions,
        vec![json!({"type": "computer.click", "button": "left"})]
    );
}

#[test]
fn parse_model_reply_tolerates_code_fence_and_surrounding_text() {
    let text = "Sure, here you go:
```json
{\"say\":\"ok\",\"actions\":[{\"type\":\"computer.stop\"}]}
```
Thanks!";
    let reply = parse_model_reply(text).unwrap();
    assert_eq!(reply.say, "ok");
    assert_eq!(reply.actions, vec![json!({"type": "computer.stop"})]);

    let text = "prefix {\"say\":\"plain\",\"actions\":[]} suffix";
    let reply = parse_model_reply(text).unwrap();
    assert_eq!(reply.say, "plain");
    assert!(reply.actions.is_empty());
}

#[test]
fn parse_model_reply_treats_whole_array_as_actions() {
    let reply =
        parse_model_reply(r#"[{"type":"computer.stop"},{"type":"computer.hangup"}]"#).unwrap();
    assert_eq!(reply.say, "");
    assert_eq!(
        reply.actions,
        vec![
            json!({"type": "computer.stop"}),
            json!({"type": "computer.hangup"}),
        ]
    );

    let fenced = "```json\n[{\"type\":\"computer.stop\"}]\n```";
    let reply = parse_model_reply(fenced).unwrap();
    assert_eq!(reply.actions, vec![json!({"type": "computer.stop"})]);
}

#[test]
fn parse_model_reply_defaults_missing_say_and_actions() {
    let reply = parse_model_reply(r#"{"say":"just talking"}"#).unwrap();
    assert_eq!(reply.say, "just talking");
    assert!(reply.actions.is_empty());

    let reply = parse_model_reply("{}").unwrap();
    assert_eq!(reply.say, "");
    assert!(reply.actions.is_empty());

    let reply = parse_model_reply(r#"{"say":null,"actions":null}"#).unwrap();
    assert_eq!(reply.say, "");
    assert!(reply.actions.is_empty());

    let reply = parse_model_reply(r#"{"actions":[],"extra":1}"#).unwrap();
    assert_eq!(reply.say, "");
    assert!(reply.actions.is_empty());
}

#[test]
fn parse_model_reply_rejects_bad_json_and_wrong_shapes() {
    for text in [
        "",
        "   ",
        "not json at all",
        "```json\n{broken\n```",
        "\"just a string\"",
        "123",
        r#"{"say":"x","actions":{}}"#,
        r#"{"say":"x","actions":"stop"}"#,
        r#"{"say":"x","actions":[1]}"#,
        r#"{"say":"x","actions":[{"type":"computer.stop"},"bad"]}"#,
        r#"[{"type":"computer.stop"}, 5]"#,
        r#"{"say":5}"#,
        r#"{"say":"x","report":5}"#,
        r#"{"say":"x","report":["blocked"]}"#,
    ] {
        assert!(parse_model_reply(text).is_err(), "text={text:?}");
    }
}

#[test]
fn parse_model_reply_parses_report_field() {
    let reply = parse_model_reply(
        r#"{"say":"","report":"blocked by a dialog","actions":[{"type":"computer.click","button":"left"}]}"#,
    )
    .unwrap();
    assert_eq!(reply.report, "blocked by a dialog");
    assert_eq!(reply.say, "");
    assert_eq!(
        reply.actions,
        vec![json!({"type": "computer.click", "button": "left"})]
    );

    let fenced = "```json\n{\"report\":\"step finished\",\"actions\":[]}\n```";
    let reply = parse_model_reply(fenced).unwrap();
    assert_eq!(reply.report, "step finished");
    assert_eq!(reply.say, "");
    assert!(reply.actions.is_empty());
}

#[test]
fn parse_model_reply_defaults_missing_or_null_report_to_empty() {
    for text in [
        r#"{"say":"ok"}"#,
        r#"{"say":"ok","report":null}"#,
        r#"{"say":"ok","actions":[]}"#,
        "{}",
        r#"[{"type":"computer.stop"}]"#,
    ] {
        let reply = parse_model_reply(text).unwrap();
        assert_eq!(reply.report, "", "text={text:?}");
    }
}

#[test]
fn history_keeps_most_recent_entries_and_renders() {
    let mut history = History::new(2);
    history.push_user("u1");
    history.push_assistant("a1");
    history.push_result("r1");
    let entries = history.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].role, HistoryRole::Assistant);
    assert_eq!(entries[0].text, "a1");
    assert_eq!(entries[1].role, HistoryRole::Result);
    assert_eq!(entries[1].text, "r1");
    assert_eq!(history.render(), "[assistant] a1\n[result] r1");
}

#[test]
fn history_accepts_owned_strings_and_exposes_roles() {
    let mut history = History::new(5);
    history.push_user(String::from("typed"));
    history.push_assistant(String::from("clicked"));
    history.push_result(String::from("cmd-1 succeeded"));
    assert_eq!(history.entries().len(), 3);
    assert_eq!(history.entries()[0].role.as_str(), "user");
    assert_eq!(history.entries()[1].role.as_str(), "assistant");
    assert_eq!(history.entries()[2].role.as_str(), "result");
    assert_eq!(
        history.render(),
        "[user] typed\n[assistant] clicked\n[result] cmd-1 succeeded"
    );
}

#[test]
fn history_default_max_is_40() {
    assert_eq!(DEFAULT_HISTORY_MAX, 40);
    let mut history = History::default();
    for i in 0..50 {
        history.push_user(format!("u{i}"));
    }
    let entries = history.entries();
    assert_eq!(entries.len(), 40);
    assert_eq!(entries.first().unwrap().text, "u10");
    assert_eq!(entries.last().unwrap().text, "u49");
}

#[test]
fn history_with_zero_max_keeps_nothing() {
    let mut history = History::new(0);
    history.push_user("u1");
    history.push_assistant("a1");
    history.push_result("r1");
    assert!(history.entries().is_empty());
    assert_eq!(history.render(), "");
}

#[test]
fn history_render_empty_is_empty_string() {
    let history = History::new(10);
    assert!(history.entries().is_empty());
    assert_eq!(history.render(), "");
}

#[test]
fn command_summary_includes_type_and_compact_params() {
    assert_eq!(
        command_summary(&json!({"type": "computer.click", "button": "left"})),
        r#"computer.click {"button":"left"}"#
    );
    assert_eq!(
        command_summary(&json!({"type": "computer.stop"})),
        "computer.stop"
    );
    assert_eq!(
        queued_line(
            "cmd-3",
            &json!({"type": "computer.click", "button": "left"})
        ),
        r#"queued cmd-3 computer.click {"button":"left"}"#
    );
}

#[test]
fn command_summary_truncates_to_120_chars_with_ellipsis() {
    let short = command_summary(&json!({"type": "computer.text", "text": "a".repeat(80)}));
    assert!(short.chars().count() <= COMMAND_SUMMARY_MAX_CHARS);
    assert!(!short.ends_with('…'));
    let long = command_summary(&json!({"type": "computer.text", "text": "b".repeat(300)}));
    assert_eq!(long.chars().count(), COMMAND_SUMMARY_MAX_CHARS);
    assert!(long.ends_with('…'));
    assert!(long.starts_with("computer.text {"));
}

#[test]
fn seen_actions_dedupes_same_action_in_one_turn() {
    let mut seen = SeenActions::default();
    let click = json!({"type": "computer.click", "button": "left"});
    let other = json!({"type": "computer.click", "button": "right"});
    assert!(seen.first_time(&click));
    assert!(!seen.first_time(&click));
    assert!(seen.first_time(&other));
    assert!(!seen.first_time(&click));
}

#[test]
fn parsed_actions_validate_as_commands() {
    let reply = parse_model_reply(
        r#"{"say":"go","actions":[
            {"type":"computer.move","x":{"absolute":10},"y":{"relative":-5}},
            {"type":"computer.click","button":"left"},
            {"type":"computer.label","at":[1,2],"text":"done"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(reply.actions.len(), 3);
    for action in &reply.actions {
        assert!(action.is_object());
        crate::skydive::commands::validate_command(action).unwrap();
    }
    let _: Value = json!({"ok": true});
}
