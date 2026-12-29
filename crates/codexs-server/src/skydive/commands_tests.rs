//! `skydive::commands` 的单元测试（由 `commands.rs` 以 `#[path]` 引入）。

use serde_json::{Value, json};

use super::*;

fn assert_ok(value: Value) {
    assert_eq!(validate_command(&value), Ok(()), "expected ok: {value}");
}

fn assert_err(value: Value) {
    assert!(validate_command(&value).is_err(), "expected err: {value}");
}

#[test]
fn suffix_table_has_33_unique_entries_in_spec_order() {
    assert_eq!(COMMAND_SUFFIXES.len(), 33);
    let mut sorted = COMMAND_SUFFIXES.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 33);
    assert_eq!(COMMAND_SUFFIXES[0], "move");
    assert_eq!(COMMAND_SUFFIXES[13], "inspect");
    assert_eq!(COMMAND_SUFFIXES[27], "confirm.cancel");
    assert_eq!(COMMAND_SUFFIXES[32], "task.finish");
}

#[test]
fn move_accepts_absolute_and_relative_and_rejects_bad_coords() {
    assert_ok(json!({"type": "computer.move", "x": {"absolute": 100}, "y": {"relative": -20}}));
    assert_ok(json!({"type": "computer.move", "x": {"relative": 5}, "y": {"absolute": 0}}));
    assert_err(json!({"type": "computer.move", "x": {"absolute": -1}, "y": {"absolute": 0}}));
    assert_err(json!({"type": "computer.move", "x": {"absolute": 1.5}, "y": {"absolute": 0}}));
    assert_err(json!({"type": "computer.move", "x": {"relative": 1.5}, "y": {"absolute": 0}}));
    assert_err(json!({"type": "computer.move", "x": {"absolute": 1}}));
    assert_err(json!({"type": "computer.move", "x": 10, "y": 20}));
    assert_err(json!({"type": "computer.move", "x": {}, "y": {"absolute": 0}}));
}

#[test]
fn click_accepts_button_and_rejects_blank_or_missing() {
    assert_ok(json!({"type": "computer.click", "button": "left"}));
    assert_err(json!({"type": "computer.click"}));
    assert_err(json!({"type": "computer.click", "button": ""}));
    assert_err(json!({"type": "computer.click", "button": "left button"}));
    assert_err(json!({"type": "computer.click", "button": 1}));
}

#[test]
fn drag_accepts_button_and_rejects_blank_or_missing() {
    assert_ok(json!({"type": "computer.drag", "button": "right"}));
    assert_err(json!({"type": "computer.drag"}));
    assert_err(json!({"type": "computer.drag", "button": " "}));
    assert_err(json!({"type": "computer.drag", "button": true}));
}

#[test]
fn scroll_accepts_integer_dy_dx_and_rejects_non_integers() {
    assert_ok(json!({"type": "computer.scroll", "dy": -120, "dx": 0}));
    assert_err(json!({"type": "computer.scroll", "dy": 1.5, "dx": 0}));
    assert_err(json!({"type": "computer.scroll", "dy": 10}));
    assert_err(json!({"type": "computer.scroll", "dy": "10", "dx": 0}));
}

#[test]
fn press_accepts_key_or_character_and_rejects_blank() {
    assert_ok(json!({"type": "computer.press", "key": "Enter"}));
    assert_ok(json!({"type": "computer.press", "character": "a"}));
    assert_err(json!({"type": "computer.press"}));
    assert_err(json!({"type": "computer.press", "key": ""}));
    assert_err(json!({"type": "computer.press", "key": "Enter key"}));
    assert_err(json!({"type": "computer.press", "character": " "}));
    assert_err(json!({"type": "computer.press", "character": 7}));
}

#[test]
fn hold_accepts_key_or_character_and_rejects_blank() {
    assert_ok(json!({"type": "computer.hold", "key": "Shift"}));
    assert_ok(json!({"type": "computer.hold", "character": "q"}));
    assert_err(json!({"type": "computer.hold"}));
    assert_err(json!({"type": "computer.hold", "key": "Shift\t"}));
    assert_err(json!({"type": "computer.hold", "character": ""}));
}

#[test]
fn hotkey_accepts_non_blank_name_and_rejects_blank() {
    assert_ok(json!({"type": "computer.hotkey", "name": "copy"}));
    assert_err(json!({"type": "computer.hotkey"}));
    assert_err(json!({"type": "computer.hotkey", "name": "cmd c"}));
    assert_err(json!({"type": "computer.hotkey", "name": ""}));
    assert_err(json!({"type": "computer.hotkey", "name": 3}));
}

#[test]
fn text_accepts_string_and_rejects_non_string() {
    assert_ok(json!({"type": "computer.text", "text": "Hello, world!"}));
    assert_ok(json!({"type": "computer.text", "text": ""}));
    assert_err(json!({"type": "computer.text"}));
    assert_err(json!({"type": "computer.text", "text": 42}));
}

#[test]
fn sleep_accepts_number_and_rejects_non_number() {
    assert_ok(json!({"type": "computer.sleep", "ms": 250.5}));
    assert_ok(json!({"type": "computer.sleep", "ms": 0}));
    assert_err(json!({"type": "computer.sleep"}));
    assert_err(json!({"type": "computer.sleep", "ms": "250"}));
}

#[test]
fn wait_accepts_finite_timestamp_and_rejects_bad_values() {
    assert_ok(json!({"type": "computer.wait", "timestamp": 1700000000.5}));
    assert_err(json!({"type": "computer.wait"}));
    assert_err(json!({"type": "computer.wait", "timestamp": "soon"}));
    assert_err(json!({"type": "computer.wait", "timestamp": null}));
    assert_err(json!({"type": "computer.wait", "timestamp": [1]}));
}

#[test]
fn stop_hangup_release_take_no_arguments() {
    assert_ok(json!({"type": "computer.stop"}));
    assert_ok(json!({"type": "computer.hangup"}));
    assert_ok(json!({"type": "computer.release"}));
    assert_err(json!({"type": "computer.stop", "ms": 1}));
    assert_err(json!({"type": "computer.hangup", "button": "left"}));
    assert_err(json!({"type": "computer.release", "drawing_id": "d1"}));
}

#[test]
fn inspect_takes_no_arguments() {
    assert_ok(json!({"type": "computer.inspect"}));
    assert_err(json!({"type": "computer.inspect", "x": 1}));
    assert_err(json!({"type": "computer.inspect", "drawing_id": "d1"}));
}

#[test]
fn box_fill_rect_line_platter_accept_from_to_and_optional_radius() {
    for suffix in ["box", "fill", "rect", "line", "platter"] {
        let kind = format!("computer.{suffix}");
        assert_ok(json!({"type": kind, "from": [0, 0], "to": [100, 50]}));
        assert_ok(json!({"type": kind, "from": [-5, 10], "to": [0, 0], "radius": 2.5}));
        assert_err(json!({"type": kind, "from": [0, 0]}));
        assert_err(json!({"type": kind, "from": [0], "to": [1, 2]}));
        assert_err(json!({"type": kind, "from": [0, 0], "to": ["1", 2]}));
        assert_err(json!({"type": kind, "from": [0, 0], "to": [1, 2], "radius": "big"}));
    }
}

#[test]
fn circle_requires_center_point_and_radius() {
    assert_ok(json!({"type": "computer.circle", "center": [10, 20], "radius": 5.5}));
    assert_err(json!({"type": "computer.circle", "center": [10, 20]}));
    assert_err(json!({"type": "computer.circle", "center": [10, 20, 30], "radius": 5}));
    assert_err(json!({"type": "computer.circle", "center": [10, 20], "radius": "5"}));
}

#[test]
fn arc_requires_center_radius_and_angles() {
    assert_ok(json!({
        "type": "computer.arc",
        "center": [10, 20],
        "radius": 5,
        "start_degrees": 0,
        "end_degrees": 90.5,
    }));
    assert_err(
        json!({"type": "computer.arc", "center": [10, 20], "radius": 5, "start_degrees": 0}),
    );
    assert_err(
        json!({"type": "computer.arc", "center": [10], "radius": 5, "start_degrees": 0, "end_degrees": 90}),
    );
    assert_err(
        json!({"type": "computer.arc", "center": [0, 0], "radius": 5, "start_degrees": "0", "end_degrees": 90}),
    );
}

#[test]
fn polyline_accepts_2_to_64_points_and_rejects_other_counts() {
    assert_ok(json!({"type": "computer.polyline", "points": [[0, 0], [10, 10]]}));
    let max_points: Vec<[i64; 2]> = (0..64).map(|i| [i, i]).collect();
    assert_ok(json!({"type": "computer.polyline", "points": max_points}));
    let too_many: Vec<[i64; 2]> = (0..65).map(|i| [i, i]).collect();
    assert_err(json!({"type": "computer.polyline", "points": too_many}));
    assert_err(json!({"type": "computer.polyline", "points": [[0, 0]]}));
    assert_err(json!({"type": "computer.polyline", "points": []}));
    assert_err(json!({"type": "computer.polyline", "points": "none"}));
    assert_err(json!({"type": "computer.polyline", "points": [[0, 0], [1]]}));
}

#[test]
fn label_requires_at_and_text_without_line_breaks() {
    assert_ok(json!({"type": "computer.label", "at": [10, 20], "text": "Step 1"}));
    assert_ok(json!({"type": "computer.label", "at": [10, 20], "text": ""}));
    assert_err(json!({"type": "computer.label", "at": [10, 20], "text": "a\nb"}));
    assert_err(json!({"type": "computer.label", "at": [10, 20], "text": "a\rb"}));
    assert_err(json!({"type": "computer.label", "text": "no position"}));
    assert_err(json!({"type": "computer.label", "at": [10, 20]}));
    assert_err(json!({"type": "computer.label", "at": [10, 20], "text": 5}));
}

#[test]
fn canvas_requires_canvas_id_origin_size_and_optional_title() {
    assert_ok(json!({
        "type": "computer.canvas",
        "canvas_id": "c1",
        "origin": [0, 0],
        "size": [800, 600],
    }));
    assert_ok(json!({
        "type": "computer.canvas",
        "canvas_id": "c1",
        "title": "Notes",
        "origin": [0, 0],
        "size": [800, 600],
    }));
    assert_err(
        json!({"type": "computer.canvas", "canvas_id": "", "origin": [0, 0], "size": [1, 1]}),
    );
    assert_err(
        json!({"type": "computer.canvas", "canvas_id": "c 1", "origin": [0, 0], "size": [1, 1]}),
    );
    assert_err(json!({"type": "computer.canvas", "canvas_id": "c1", "origin": [0, 0]}));
    assert_err(
        json!({"type": "computer.canvas", "canvas_id": "c1", "title": 1, "origin": [0, 0], "size": [1, 1]}),
    );
}

#[test]
fn ink_accepts_tools_gestures_and_rejects_bad_payloads() {
    // Ink 字段与 `type` 同层（客户端把同一个 Decoder 交给 Ink 解码器）。
    assert_ok(json!({"type": "computer.ink", "tool": "pen", "points": ["1,2"]}));
    assert_ok(json!({
        "type": "computer.ink",
        "tool": "text1",
        "gesture": "paste",
        "size": 10.7,
        "color": "#ff0000",
        "text": "hello",
        "points": ["10,20"],
    }));
    assert_ok(json!({
        "type": "computer.ink",
        "tool": "pen",
        "points": ["1,2", "3,4"],
        "speed": 0.5,
    }));
    assert_err(json!({"type": "computer.ink", "tool": "marker", "points": ["1,2"]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "gesture": "fly", "points": ["1,2"]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "gesture": 3, "points": ["1,2"]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": []}));
    assert_err(json!({"type": "computer.ink", "tool": "pen"}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": ["1"]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": ["1;2"]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": [[1, 2]]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": [1]}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": ["1,2"], "size": "big"}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": ["1,2"], "text": 5}));
    assert_err(json!({"type": "computer.ink"}));
    assert_err(json!({"type": "computer.ink", "tool": "pen", "points": "1,2"}));
    // 嵌套在 `ink` / `timestamp` 下的旧形态不再接受（客户端同层解码，嵌套会抛 keyNotFound）。
    assert_err(json!({"type": "computer.ink", "ink": {"tool": "pen", "points": ["1,2"]}}));
    assert_err(json!({"type": "computer.ink", "timestamp": {"tool": "pen", "points": ["1,2"]}}));
    // text1 的 DSL 约束：points 恰 1 个、无 speed、text 非空且无 LF/CR。
    assert_err(
        json!({"type": "computer.ink", "tool": "text1", "points": ["1,2", "3,4"], "text": "hi"}),
    );
    assert_err(
        json!({"type": "computer.ink", "tool": "text1", "points": ["1,2"], "text": "hi", "speed": 0.5}),
    );
    assert_err(json!({"type": "computer.ink", "tool": "text1", "points": ["1,2"]}));
    assert_err(json!({"type": "computer.ink", "tool": "text1", "points": ["1,2"], "text": ""}));
    assert_err(json!({"type": "computer.ink", "tool": "text1", "points": ["1,2"], "text": "a\nb"}));
    assert_err(json!({"type": "computer.ink", "tool": "text1", "points": ["1,2"], "text": "a\rb"}));
}

#[test]
fn angle_requires_number_degrees() {
    assert_ok(json!({"type": "computer.angle", "degrees": 45.5}));
    assert_err(json!({"type": "computer.angle"}));
    assert_err(json!({"type": "computer.angle", "degrees": "45"}));
}

#[test]
fn confirm_checks_at_ms_action_boundaries() {
    assert_ok(
        json!({"type": "computer.confirm", "at": [100.0, 200.0], "ms": 5000.0, "action": "click"}),
    );
    assert_ok(json!({"type": "computer.confirm", "at": [0, 32768], "ms": 0.5, "action": "ok"}));
    assert_ok(
        json!({"type": "computer.confirm", "at": [0, 0], "ms": 10000.0, "action": "a".repeat(32)}),
    );
    assert_err(json!({"type": "computer.confirm", "at": [32768.1, 0], "ms": 100, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [-0.1, 0], "ms": 100, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0, 0], "ms": 100, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0], "ms": 100, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 0, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": -1, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 10000.1, "action": "ok"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 100, "action": ""}));
    assert_err(
        json!({"type": "computer.confirm", "at": [0, 0], "ms": 100, "action": "a".repeat(33)}),
    );
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 100, "action": "a\nb"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 100, "action": "a\rb"}));
    assert_err(json!({"type": "computer.confirm", "at": [0, 0], "ms": 100}));
    assert_err(json!({"type": "computer.confirm", "at": ["a", 0], "ms": 100, "action": "ok"}));
}

#[test]
fn confirm_cancel_canvas_list_and_annotations_clear_take_no_arguments() {
    assert_ok(json!({"type": "computer.confirm.cancel"}));
    assert_ok(json!({"type": "computer.canvas.list"}));
    assert_ok(json!({"type": "computer.annotations.clear"}));
    assert_err(json!({"type": "computer.confirm.cancel", "action": "x"}));
    assert_err(json!({"type": "computer.canvas.list", "canvas_id": "c1"}));
    assert_err(json!({"type": "computer.annotations.clear", "drawing_id": "d1"}));
}

#[test]
fn task_commands_require_positive_integer_task_id() {
    for suffix in ["task.activate", "task.dismiss", "task.finish"] {
        let kind = format!("computer.{suffix}");
        assert_ok(json!({"type": kind, "task_id": 1}));
        assert_ok(json!({"type": kind, "task_id": 42}));
        assert_err(json!({"type": kind, "task_id": 0}));
        assert_err(json!({"type": kind, "task_id": -5}));
        assert_err(json!({"type": kind, "task_id": 1.5}));
        assert_err(json!({"type": kind, "task_id": "1"}));
        assert_err(json!({"type": kind}));
    }
}

#[test]
fn common_optional_drawing_id_and_style_are_type_checked() {
    assert_ok(json!({
        "type": "computer.click",
        "button": "left",
        "drawing_id": "d1",
        "style": {"fill": "red", "width": 2},
    }));
    assert_err(json!({"type": "computer.click", "button": "left", "drawing_id": 5}));
    assert_err(json!({"type": "computer.click", "button": "left", "drawing_id": ""}));
    assert_err(json!({"type": "computer.click", "button": "left", "drawing_id": "d 1"}));
    assert_err(json!({"type": "computer.click", "button": "left", "style": "red"}));
    assert_err(json!({"type": "computer.click", "button": "left", "style": []}));
}

#[test]
fn unknown_extra_keys_on_argument_commands_are_ignored() {
    assert_ok(json!({"type": "computer.click", "button": "left", "future_field": true}));
    assert_ok(json!({"type": "computer.text", "text": "hi", "meta": {"a": 1}}));
}

#[test]
fn unsupported_or_malformed_commands_are_rejected() {
    assert_err(json!({"type": "computer.bogus"}));
    assert_err(json!({"type": "computer."}));
    assert_err(json!({"type": "move", "x": {"absolute": 1}, "y": {"absolute": 1}}));
    assert_err(json!({"type": "Computer.move", "x": {"absolute": 1}, "y": {"absolute": 1}}));
    assert_err(json!({"type": 5}));
    assert_err(json!({}));
    assert_err(json!([]));
    assert_err(json!("computer.stop"));
    assert_err(json!(null));
}

#[test]
fn update_builders_match_spec() {
    let command = json!({"type": "computer.stop"});
    assert_eq!(
        begin_update(&command, "cmd-1", 0),
        json!({
            "op": "begin",
            "command": {"type": "computer.stop"},
            "command_id": "cmd-1",
            "input_video_capture_ntp_ms": 0
        })
    );
    assert_eq!(
        ready_update(&command, "cmd-1", 4_007_383_575_769i64),
        json!({
            "op": "ready",
            "command": {"type": "computer.stop"},
            "command_id": "cmd-1",
            "input_video_capture_ntp_ms": 4_007_383_575_769i64
        })
    );
    assert_eq!(
        cancelled_update(&command, "cmd-1", 42),
        json!({
            "op": "cancelled",
            "command": {"type": "computer.stop"},
            "command_id": "cmd-1",
            "input_video_capture_ntp_ms": 42
        })
    );
}

#[test]
fn sanitize_bubble_text_collapses_whitespace_and_truncates() {
    assert_eq!(sanitize_bubble_text("hello world"), "hello world");
    assert_eq!(
        sanitize_bubble_text("  hello\nworld\r\n\tagain  "),
        "hello world again"
    );
    assert_eq!(sanitize_bubble_text("a\n\n\nb"), "a b");
    assert_eq!(sanitize_bubble_text("line1\rline2"), "line1 line2");
    assert_eq!(sanitize_bubble_text(" \n\r\t "), "");
    assert_eq!(sanitize_bubble_text(""), "");

    let exact = "x".repeat(REPLY_BUBBLE_MAX_CHARS);
    assert_eq!(sanitize_bubble_text(&exact), exact);

    let long = "y".repeat(REPLY_BUBBLE_MAX_CHARS + 50);
    let cut = sanitize_bubble_text(&long);
    assert_eq!(cut.chars().count(), REPLY_BUBBLE_MAX_CHARS);
    assert!(cut.ends_with('…'));
    assert!(!cut.contains('\n') && !cut.contains('\r'));

    // 多字节字符按字符数截断，不按字节切坏 UTF-8。
    let cjk = "你".repeat(REPLY_BUBBLE_MAX_CHARS + 10);
    let cut_cjk = sanitize_bubble_text(&cjk);
    assert_eq!(cut_cjk.chars().count(), REPLY_BUBBLE_MAX_CHARS);
    assert!(cut_cjk.ends_with('…'));
}

#[test]
fn reply_bubble_actions_clears_then_inks_centered_near_top() {
    assert_eq!(DEFAULT_SCREEN_SIZE, (1024, 576));
    assert!(reply_bubble_actions("", DEFAULT_SCREEN_SIZE).is_empty());
    assert!(reply_bubble_actions(" \n\t ", DEFAULT_SCREEN_SIZE).is_empty());

    let actions = reply_bubble_actions("hello\nworld", (1024, 576));
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0], json!({"type": "computer.annotations.clear"}));
    // "hello world" = 11 字符 → 宽 77 → 半宽 38 → x = 512 - 38 = 474；y = 576 / 9 = 64。
    // Ink 字段与 type 同层，points 是 "x,y" 点串，size 取 offer 声明的 text1 默认字号 10.7。
    assert_eq!(
        actions[1],
        json!({
            "type": "computer.ink",
            "tool": "text1",
            "size": 10.7,
            "points": ["474,64"],
            "text": "hello world"
        })
    );
    for action in &actions {
        assert_ok(action.clone());
    }

    // 超长文本水平方向被夹到屏幕内（左留白 = REPLY_BUBBLE_MARGIN），并仍能通过校验。
    let long = "a".repeat(REPLY_BUBBLE_MAX_CHARS + 20);
    let actions = reply_bubble_actions(&long, (1024, 576));
    let ink = &actions[1];
    assert_eq!(ink["points"], json!(["24,64"]));
    assert_eq!(
        ink["text"].as_str().unwrap().chars().count(),
        REPLY_BUBBLE_MAX_CHARS
    );
    assert_ok(ink.clone());

    // 小屏也不越界：x、y 均非负且在屏内。
    let tiny = reply_bubble_actions("a fairly long reply text", (320, 200));
    let point = tiny[1]["points"][0].as_str().unwrap();
    let (x, y) = point.split_once(',').unwrap();
    let (x, y): (i64, i64) = (x.parse().unwrap(), y.parse().unwrap());
    assert!((0..320).contains(&x), "x={x}");
    assert!((0..200).contains(&y), "y={y}");
    assert_ok(tiny[1].clone());

    // 病态小屏高（1 与 24）：y 仍须落在 [0, height) 内（复核 F2）。
    for height in [1u32, 24] {
        let actions = reply_bubble_actions("hi", (320, height));
        let point = actions[1]["points"][0].as_str().unwrap();
        let y: i64 = point.split_once(',').unwrap().1.parse().unwrap();
        assert!(y >= 0 && y < i64::from(height), "height={height} y={y}");
    }
}

#[test]
fn batch_seq_increments_peeks_and_resets() {
    assert_eq!(DEFAULT_FIRST_BATCH_SEQ, 1);
    let mut seq = BatchSeq::new(DEFAULT_FIRST_BATCH_SEQ);
    assert_eq!(seq.peek(), 1);
    assert_eq!(seq.next(), 1);
    assert_eq!(seq.peek(), 2);
    assert_eq!(seq.next(), 2);
    seq.reset(10);
    assert_eq!(seq.peek(), 10);
    assert_eq!(seq.next(), 10);
    assert_eq!(seq.next(), 11);

    let mut zero = BatchSeq::new(0);
    assert_eq!(zero.next(), 0);
    assert_eq!(zero.next(), 1);

    let mut default = BatchSeq::default();
    assert_eq!(default.next(), DEFAULT_FIRST_BATCH_SEQ);

    let mut max = BatchSeq::new(u64::MAX);
    assert_eq!(max.next(), u64::MAX);
    assert_eq!(max.next(), 0);
}
