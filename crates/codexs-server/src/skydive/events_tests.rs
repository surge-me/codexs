//! `skydive::events` 的单元测试（由 `events.rs` 以 `#[path]` 引入）。

use serde_json::{Value, json};

use super::*;

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("invalid JSON {text:?}: {e}"))
}

fn command_result_full() -> CommandResult {
    CommandResult {
        command_id: "cmd-1".to_string(),
        status: "succeeded".to_string(),
        code: None,
        timestamp: Some(12.5),
        output: None,
    }
}

#[test]
fn parses_input_text_append_with_and_without_optional_fields() {
    let event = parse_client_event(
        r#"{"type":"input.text.append","event_id":"evt-1","text":"hello","source":"keyboard"}"#,
    )
    .unwrap();
    assert_eq!(
        event,
        ClientEvent::InputTextAppend {
            event_id: Some("evt-1".to_string()),
            text: "hello".to_string(),
            source: Some("keyboard".to_string()),
        }
    );
    let event = parse_client_event(r#"{"type":"input.text.append","text":""}"#).unwrap();
    assert_eq!(
        event,
        ClientEvent::InputTextAppend {
            event_id: None,
            text: String::new(),
            source: None,
        }
    );
}

#[test]
fn input_text_append_rejects_missing_text_and_bad_field_types() {
    for text in [
        r#"{"type":"input.text.append"}"#,
        r#"{"type":"input.text.append","text":1}"#,
        r#"{"type":"input.text.append","text":"ok","event_id":5}"#,
        r#"{"type":"input.text.append","text":"ok","source":false}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn parses_input_append_and_rejects_missing_input() {
    let event =
        parse_client_event(r#"{"type":"input.append","event_id":"evt-2","input":{"text":"hi"}}"#)
            .unwrap();
    assert_eq!(
        event,
        ClientEvent::InputAppend {
            event_id: Some("evt-2".to_string()),
            input: json!({"text": "hi"}),
        }
    );
    for text in [
        r#"{"type":"input.append"}"#,
        r#"{"type":"input.append","input":null}"#,
        r#"{"type":"input.append","input":{},"event_id":9}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn parses_command_results_with_optional_fields() {
    let event = parse_client_event(
        r#"{"type":"computer.command.results","event_id":"evt-3","results":[
            {"command_id":"cmd-1","status":"succeeded","timestamp":12.5,"output":{"canvases":[]}},
            {"command_id":"cmd-2","status":"skipped","code":"stale_context"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(
        event,
        ClientEvent::CommandResults {
            event_id: Some("evt-3".to_string()),
            results: vec![
                CommandResult {
                    command_id: "cmd-1".to_string(),
                    status: "succeeded".to_string(),
                    code: None,
                    timestamp: Some(12.5),
                    output: Some(json!({"canvases": []})),
                },
                CommandResult {
                    command_id: "cmd-2".to_string(),
                    status: "skipped".to_string(),
                    code: Some("stale_context".to_string()),
                    timestamp: None,
                    output: None,
                },
            ],
        }
    );
    let event = parse_client_event(r#"{"type":"computer.command.results","results":[]}"#).unwrap();
    assert_eq!(
        event,
        ClientEvent::CommandResults {
            event_id: None,
            results: Vec::new(),
        }
    );
}

#[test]
fn command_results_reject_structural_mismatches() {
    for text in [
        r#"{"type":"computer.command.results"}"#,
        r#"{"type":"computer.command.results","results":{}}"#,
        r#"{"type":"computer.command.results","results":[1]}"#,
        r#"{"type":"computer.command.results","results":[{"status":"succeeded"}]}"#,
        r#"{"type":"computer.command.results","results":[{"command_id":"c"}]}"#,
        r#"{"type":"computer.command.results","results":[{"command_id":1,"status":"succeeded"}]}"#,
        r#"{"type":"computer.command.results","results":[{"command_id":"c","status":"succeeded","code":5}]}"#,
        r#"{"type":"computer.command.results","results":[{"command_id":"c","status":"succeeded","timestamp":"now"}]}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn parses_session_close_and_audio_clear() {
    assert_eq!(
        parse_client_event(r#"{"type":"session.close","event_id":"evt-4"}"#).unwrap(),
        ClientEvent::SessionClose {
            event_id: Some("evt-4".to_string()),
        }
    );
    assert_eq!(
        parse_client_event(r#"{"type":"session.close"}"#).unwrap(),
        ClientEvent::SessionClose { event_id: None }
    );
    assert_eq!(
        parse_client_event(r#"{"type":"audio_clear"}"#).unwrap(),
        ClientEvent::AudioClear
    );
    assert!(matches!(
        parse_client_event(r#"{"type":"session.close","event_id":7}"#),
        Err(ParseError::InvalidEvent(_))
    ));
}

#[test]
fn parses_tool_result_submit_and_rejects_bad_fields() {
    let event = parse_client_event(
        r#"{"type":"tool.result.submit","event_id":"evt-5","call_id":"call-1","status":"failed","output":"Tool not declared by Skydive."}"#,
    )
    .unwrap();
    assert_eq!(
        event,
        ClientEvent::ToolResultSubmit {
            call_id: "call-1".to_string(),
            status: "failed".to_string(),
            output: Some("Tool not declared by Skydive.".to_string()),
        }
    );
    let event = parse_client_event(
        r#"{"type":"tool.result.submit","call_id":"call-2","status":"succeeded"}"#,
    )
    .unwrap();
    assert_eq!(
        event,
        ClientEvent::ToolResultSubmit {
            call_id: "call-2".to_string(),
            status: "succeeded".to_string(),
            output: None,
        }
    );
    for text in [
        r#"{"type":"tool.result.submit","status":"failed"}"#,
        r#"{"type":"tool.result.submit","call_id":"c"}"#,
        r#"{"type":"tool.result.submit","call_id":"c","status":"failed","output":5}"#,
        r#"{"type":"tool.result.submit","call_id":"c","status":"failed","event_id":1}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn parses_telemetry_report_and_rejects_bad_records() {
    let event = parse_client_event(
        r#"{"type":"telemetry.report","event_id":"evt-6","records":[{"frame_id":"f1","n":1}]}"#,
    )
    .unwrap();
    assert_eq!(
        event,
        ClientEvent::TelemetryReport {
            records: vec![json!({"frame_id": "f1", "n": 1})],
        }
    );
    let event = parse_client_event(r#"{"type":"telemetry.report","records":[]}"#).unwrap();
    assert_eq!(
        event,
        ClientEvent::TelemetryReport {
            records: Vec::new(),
        }
    );
    for text in [
        r#"{"type":"telemetry.report"}"#,
        r#"{"type":"telemetry.report","records":{}}"#,
        r#"{"type":"telemetry.report","records":[1]}"#,
        r#"{"type":"telemetry.report","records":[],"event_id":2}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn unknown_valid_types_become_other_without_error() {
    for kind in [
        "computer.input.nack",
        "memory.update",
        "task.activate",
        "future.event-1_a",
    ] {
        let text = format!(r#"{{"type":"{kind}","anything":1}}"#);
        assert_eq!(
            parse_client_event(&text).unwrap(),
            ClientEvent::Other {
                kind: kind.to_string(),
            }
        );
    }
}

#[test]
fn client_error_carries_code_command_id_and_message() {
    let text = r#"{"type":"client.error","event_id":"e1","code":"execution_failed","command_id":"cmd-2","message":"label window unavailable"}"#;
    assert_eq!(
        parse_client_event(text).unwrap(),
        ClientEvent::ClientError {
            code: Some("execution_failed".to_string()),
            command_id: Some("cmd-2".to_string()),
            message: Some("label window unavailable".to_string()),
        }
    );
    // 字段缺失或非字符串时按缺省处理，不丢弃事件。
    assert_eq!(
        parse_client_event(r#"{"type":"client.error","code":7}"#).unwrap(),
        ClientEvent::ClientError {
            code: None,
            command_id: None,
            message: None,
        }
    );
}

#[test]
fn event_type_identifier_rules_are_enforced() {
    let max_kind = "a".repeat(80);
    assert_eq!(
        parse_client_event(&format!(r#"{{"type":"{max_kind}"}}"#)).unwrap(),
        ClientEvent::Other { kind: max_kind }
    );
    let too_long = "a".repeat(81);
    for text in [
        r#"{"type":""}"#.to_string(),
        r#"{"type":"bad type"}"#.to_string(),
        r#"{"type":"电脑"}"#.to_string(),
        r#"{"type":"a/b"}"#.to_string(),
        format!(r#"{{"type":"{too_long}"}}"#),
    ] {
        assert!(
            matches!(parse_client_event(&text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn invalid_json_and_non_object_envelopes_are_rejected() {
    assert_eq!(parse_client_event("not json"), Err(ParseError::InvalidJson));
    assert_eq!(
        parse_client_event(r#"{"type":"#),
        Err(ParseError::InvalidJson)
    );
    assert_eq!(parse_client_event(""), Err(ParseError::InvalidJson));
    for text in [
        "[]",
        "\"text\"",
        "null",
        "{}",
        r#"{"type":1}"#,
        r#"{"type":null}"#,
        r#"{"type":["input.text.append"]}"#,
    ] {
        assert!(
            matches!(parse_client_event(text), Err(ParseError::InvalidEvent(_))),
            "text={text}"
        );
    }
}

#[test]
fn size_limit_accepts_exact_max_and_rejects_one_byte_over() {
    let overhead = r#"{"type":"input.text.append","text":""}"#.len();
    let payload = "a".repeat(MAX_EVENT_BYTES - overhead);
    let exact = format!(r#"{{"type":"input.text.append","text":"{payload}"}}"#);
    assert_eq!(exact.len(), MAX_EVENT_BYTES);
    match parse_client_event(&exact).unwrap() {
        ClientEvent::InputTextAppend { text, .. } => {
            assert_eq!(text.len(), MAX_EVENT_BYTES - overhead);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    let over_payload = "a".repeat(MAX_EVENT_BYTES - overhead + 1);
    let over = format!(r#"{{"type":"input.text.append","text":"{over_payload}"}}"#);
    assert_eq!(over.len(), MAX_EVENT_BYTES + 1);
    assert_eq!(parse_client_event(&over), Err(ParseError::TooLarge));
    // 长度判定先于 JSON 合法性。
    let invalid_over = "x".repeat(MAX_EVENT_BYTES + 1);
    assert_eq!(parse_client_event(&invalid_over), Err(ParseError::TooLarge));
    // 字符数少于 65,536 但 UTF-8 字节数超限时仍按字节判 TooLarge。
    let multibyte = format!(
        r#"{{"type":"input.text.append","text":"{}"}}"#,
        "危".repeat(22_000)
    );
    assert!(multibyte.chars().count() < MAX_EVENT_BYTES);
    assert!(multibyte.len() > MAX_EVENT_BYTES);
    assert_eq!(parse_client_event(&multibyte), Err(ParseError::TooLarge));
}

#[test]
fn session_constructors_emit_single_line_json() {
    let text = session_created("sess-1", &SessionRestore::default());
    assert!(!text.contains('\n'));
    let value = parsed(&text);
    assert_eq!(value["type"], json!("session.created"));
    assert_eq!(value["session"]["id"], json!("sess-1"));
    assert_eq!(
        value["session"]["window_index"],
        json!(SESSION_WINDOW_INDEX)
    );

    let text = session_closed("client_closed");
    assert!(!text.contains('\n'));
    let value = parsed(&text);
    assert_eq!(value["type"], json!("session.closed"));
    assert_eq!(value["reason"], json!("client_closed"));
}

#[test]
fn session_created_echoes_requested_restore_fields() {
    // 客户端 sub_14087DD30 逐项比对 state_revision / history，并要求 window_index 存在且 ≥0；
    // 缺任一项都会被拒（2026-12-28 frida 实测）。
    let history = json!({
        "id": "418F5DFA-E6B3-40BD-9A4D-7913931E38DC",
        "number": 16,
        "resume": false,
        "remaining_items": 0,
        "retention_days": 30,
    });
    let restore = SessionRestore {
        history: Some(history.clone()),
        state_revision: Some(0),
    };
    let value = parsed(&session_created("sess-1", &restore));
    assert_eq!(value["session"]["state_revision"], json!(0));
    assert_eq!(value["session"]["history"], history);
    assert_eq!(value["session"]["window_index"], json!(0));

    // 非零 revision 原样回显。
    let restore = SessionRestore {
        history: None,
        state_revision: Some(7),
    };
    let value = parsed(&session_created("sess-1", &restore));
    assert_eq!(value["session"]["state_revision"], json!(7));
    assert!(value["session"].get("history").is_none());
    assert_eq!(value["session"]["window_index"], json!(0));

    // 负 revision 原样回显；两项都缺时不回对应键（只留 id 与 window_index）。
    let restore = SessionRestore {
        history: None,
        state_revision: Some(-1),
    };
    let value = parsed(&session_created("sess-1", &restore));
    assert_eq!(value["session"]["state_revision"], json!(-1));
    let value = parsed(&session_created("sess-1", &SessionRestore::default()));
    assert!(value["session"].get("state_revision").is_none());
    assert!(value["session"].get("history").is_none());
    assert_eq!(value["session"]["id"], json!("sess-1"));
    assert_eq!(value["session"]["window_index"], json!(0));
}

#[test]
fn session_created_drops_oversized_history_and_keeps_id() {
    // 多键结构化的大 history 超过 MAX_HISTORY_ECHO_BYTES 时整键不回：事件仍 ≤ 上限、id/type 不被截短。
    let mut big = serde_json::Map::new();
    for index in 0..6_000 {
        big.insert(format!("k{index}"), json!(index));
    }
    let history = Value::Object(big);
    assert!(serde_json::to_string(&history).unwrap().len() > MAX_HISTORY_ECHO_BYTES);
    let restore = SessionRestore {
        history: Some(history),
        state_revision: Some(3),
    };
    let text = session_created("sd-0123456789abcdef0123456789abcdef", &restore);
    assert!(text.len() <= MAX_EVENT_BYTES, "len={}", text.len());
    let value = parsed(&text);
    assert_eq!(value["type"], json!("session.created"));
    assert_eq!(
        value["session"]["id"],
        json!("sd-0123456789abcdef0123456789abcdef")
    );
    assert_eq!(value["session"]["state_revision"], json!(3));
    assert_eq!(value["session"]["window_index"], json!(0));
    assert!(value["session"].get("history").is_none());
}

#[test]
fn input_accepted_always_uses_inference_transport_delivery() {
    let value = parsed(&input_accepted("evt-1", Some("sub-1")));
    assert_eq!(value["type"], json!("input.accepted"));
    assert_eq!(value["delivery"], json!("inference_transport"));
    assert_eq!(value["client_event_id"], json!("evt-1"));
    assert_eq!(value["submission_id"], json!("sub-1"));

    let value = parsed(&input_accepted("evt-2", None));
    assert_eq!(value["delivery"], json!("inference_transport"));
    assert_eq!(value["client_event_id"], json!("evt-2"));
    assert!(value.get("submission_id").is_none());
}

#[test]
fn safety_constructors_match_spec_and_clip_explanation() {
    let value = parsed(&safety_started("chk-1"));
    assert_eq!(value["type"], json!("computer.safety.started"));
    assert_eq!(value["check_id"], json!("chk-1"));

    let value = parsed(&safety_finished("chk-1", "allowed", Some("ignored")));
    assert_eq!(value["type"], json!("computer.safety.finished"));
    assert_eq!(value["check_id"], json!("chk-1"));
    assert_eq!(value["outcome"], json!("allowed"));
    assert!(value.get("explanation").is_none());

    let value = parsed(&safety_finished("chk-2", "blocked", Some("too risky")));
    assert_eq!(value["explanation"], json!("too risky"));

    let value = parsed(&safety_finished("chk-3", "blocked", None));
    assert!(value.get("explanation").is_none());

    let long = "x".repeat(600);
    let value = parsed(&safety_finished("chk-4", "blocked", Some(&long)));
    let explanation = value["explanation"].as_str().unwrap();
    assert_eq!(explanation.chars().count(), MAX_EXPLANATION_CHARS);
}

#[test]
fn error_event_constructor_shape() {
    let text = error_event("forbidden", "not allowed");
    assert!(!text.contains('\n'));
    let value = parsed(&text);
    assert_eq!(value["type"], json!("error"));
    assert_eq!(value["error"]["code"], json!("forbidden"));
    assert_eq!(value["error"]["message"], json!("not allowed"));
}

#[test]
fn commands_builder_emits_envelope() {
    let updates = vec![
        begin_update_for_test(),
        json!({"op": "ready", "command_id": "cmd-1"}),
    ];
    let text = commands(7, &updates);
    assert!(!text.contains('\n'));
    let value = parsed(&text);
    assert_eq!(value["type"], json!("computer.commands"));
    assert_eq!(value["batch_seq"], json!(7));
    assert_eq!(value["updates"], json!(updates));
}

fn begin_update_for_test() -> Value {
    json!({
        "op": "begin",
        "command": {"type": "computer.stop"},
        "command_id": "cmd-1",
    })
}

#[test]
fn commands_builder_drops_trailing_updates_when_oversized() {
    let updates: Vec<Value> = (0..2000)
        .map(
            |i| json!({"op": "ready", "command_id": format!("cmd-{i:05}-padding-padding-padding")}),
        )
        .collect();
    let text = commands(9, &updates);
    assert!(text.len() <= MAX_EVENT_BYTES, "len={}", text.len());
    assert!(!text.contains('\n'));
    let value = parsed(&text);
    assert_eq!(value["type"], json!("computer.commands"));
    assert_eq!(value["batch_seq"], json!(9));
    let kept = value["updates"].as_array().unwrap();
    assert!(!kept.is_empty());
    assert!(kept.len() < updates.len());
    assert_eq!(kept[0], updates[0]);
    assert_eq!(kept.last().unwrap(), &updates[kept.len() - 1]);
}

#[test]
fn commands_builder_drops_single_oversized_update() {
    let huge = vec![json!({
        "op": "begin",
        "command": {"type": "computer.text", "text": "x".repeat(70_000)},
        "command_id": "cmd-1",
    })];
    let text = commands(10, &huge);
    assert!(text.len() <= MAX_EVENT_BYTES);
    let value = parsed(&text);
    assert_eq!(value["batch_seq"], json!(10));
    assert_eq!(value["updates"], json!([]));
}

#[test]
fn inspect_label_and_frame_constructors() {
    let value = parsed(&inspect_started(9876.5));
    assert_eq!(value["type"], json!("computer.inspect.started"));
    assert_eq!(value["input_video_capture_ntp_ms"], json!(9876.5));

    let value = parsed(&label_updated("lbl-1", Some("Send")));
    assert_eq!(value["type"], json!("computer.label.updated"));
    assert_eq!(value["label_id"], json!("lbl-1"));
    assert_eq!(value["title"], json!("Send"));
    let value = parsed(&label_updated("lbl-2", None));
    assert_eq!(value["label_id"], json!("lbl-2"));
    assert!(value.get("title").is_none());

    let value = parsed(&frame_telemetry("frame-7", 1234.5));
    assert_eq!(value["type"], json!("telemetry.frame"));
    assert_eq!(value["frame_id"], json!("frame-7"));
    assert_eq!(value["observed_at_ntp_ms"], json!(1234.5));
}

#[test]
fn every_constructor_stays_within_event_limit_for_huge_strings() {
    let huge = "z".repeat(70_000);
    let outputs = [
        session_created(&huge, &SessionRestore::default()),
        session_created(
            &huge,
            &SessionRestore {
                history: Some(json!({"id": huge})),
                state_revision: Some(0),
            },
        ),
        session_closed(&huge),
        input_accepted(&huge, Some(&huge)),
        safety_started(&huge),
        safety_finished(&huge, "blocked", Some(&huge)),
        error_event(&huge, &huge),
        inspect_started(1.0),
        label_updated(&huge, Some(&huge)),
        frame_telemetry(&huge, 1.0),
    ];
    for text in outputs {
        assert!(text.len() <= MAX_EVENT_BYTES, "len={}", text.len());
        assert!(!text.contains('\n'));
        assert!(parsed(&text).is_object());
    }
    let value = parsed(&session_created(&huge, &SessionRestore::default()));
    assert_eq!(value["type"], json!("session.created"));
    let value = parsed(&error_event(&huge, &huge));
    assert_eq!(value["type"], json!("error"));
}

#[test]
fn command_result_helper_matches_event_shape() {
    let result = command_result_full();
    let text = format!(
        r#"{{"type":"computer.command.results","results":[{{"command_id":"{}","status":"{}","timestamp":12.5}}]}}"#,
        result.command_id, result.status
    );
    match parse_client_event(&text).unwrap() {
        ClientEvent::CommandResults { results, .. } => assert_eq!(results, vec![result]),
        other => panic!("unexpected event: {other:?}"),
    }
}
