//! prediction_adapter 的单元测试（纯函数 + 临时目录里的 rollout 尾部读取）。

use super::*;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-prediction-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn message_line(role: &str, text: &str) -> String {
    let kind = if role == "user" {
        "input_text"
    } else {
        "output_text"
    };
    json!({
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": role,
            "content": [{"type": kind, "text": text}],
        }
    })
    .to_string()
}

fn lines_to_bytes(lines: &[String]) -> Vec<u8> {
    let mut out = String::new();
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out.into_bytes()
}

#[test]
fn parse_rollout_tail_filters_injected_messages_and_keeps_order() {
    let lines = vec![
        json!({"type": "session_meta", "payload": {"id": "t"}}).to_string(),
        message_line("user", "# AGENTS.md instructions for repo"),
        message_line("user", "<environment_context>cwd</environment_context>"),
        message_line(
            "user",
            "  <codex_internal_context mode=\"x\">hidden</codex_internal_context>",
        ),
        message_line("user", "Side conversation boundary: ..."),
        message_line("user", "# Response annotations\nfoo"),
        json!({"type": "response_item", "payload": {"type": "function_call", "name": "x"}})
            .to_string(),
        message_line("system", "系统消息"),
        message_line("user", "第一句"),
        message_line("assistant", "第一句回复"),
        json!({
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "看这张图"},
                    {"type": "input_image", "image_url": "data:image/png;base64,AAA"},
                ],
            }
        })
        .to_string(),
        json!({
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "assistant",
                "content": [
                    {"type": "output_text", "text": "第一行"},
                    {"type": "output_text", "text": "第二行"},
                ],
            }
        })
        .to_string(),
        message_line("user", "最后一句"),
    ];
    let parsed = parse_rollout_tail(&lines_to_bytes(&lines), false);
    let got: Vec<(String, String)> = parsed
        .into_iter()
        .map(|message| (message.role, message.content))
        .collect();
    assert_eq!(
        got,
        vec![
            ("user".to_string(), "第一句".to_string()),
            ("assistant".to_string(), "第一句回复".to_string()),
            ("user".to_string(), "看这张图".to_string()),
            ("assistant".to_string(), "第一行\n第二行".to_string()),
            ("user".to_string(), "最后一句".to_string()),
        ]
    );
}

#[test]
fn parse_rollout_tail_drops_first_line_only_when_head_is_truncated() {
    let first = message_line("user", "应被丢弃");
    let second = message_line("user", "保留");
    let window = format!("{first}\n{second}\n");
    let dropped = parse_rollout_tail(window.as_bytes(), true);
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].content, "保留");
    let kept = parse_rollout_tail(window.as_bytes(), false);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].content, "应被丢弃");
}

#[test]
fn parse_rollout_tail_truncates_and_caps_total_chars() {
    let lines: Vec<String> = (0..7)
        .map(|i| {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            message_line(role, &format!("m{i}-{}", "字".repeat(2500)))
        })
        .collect();
    let parsed = parse_rollout_tail(&lines_to_bytes(&lines), false);
    // 7 条只取最后 6 条；每条截到 2000 字后总长 12000 → 从最旧丢 2 条 → 4×2000=8000。
    assert_eq!(parsed.len(), 4);
    let starts: Vec<&str> = parsed.iter().map(|message| &message.content[..3]).collect();
    assert_eq!(starts, vec!["m3-", "m4-", "m5-", "m6-"]);
    assert_eq!(parsed[0].role, "assistant");
    assert_eq!(parsed[1].role, "user");
    for message in &parsed {
        assert_eq!(message.content.chars().count(), 2000);
    }

    let small = lines_to_bytes(&[
        message_line("user", &"a".repeat(1000)),
        message_line("assistant", &"b".repeat(1000)),
    ]);
    let parsed = parse_rollout_tail(&small, false);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].content.chars().count(), 1000);
}

#[test]
fn find_session_file_matches_suffix_newest_and_depth() {
    let dir = TempDir::new("find");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions");
    let archived = home.join("archived_sessions");

    // 深度 6（根为 0）的目录命中；深度 7 不命中。
    let deep6 = sessions.join("a/b/c/d/e/f");
    std::fs::create_dir_all(&deep6).unwrap();
    let deep6_file = deep6.join("rollout-2026-12-26T00-00-00-thread-1.jsonl");
    std::fs::write(&deep6_file, format!("{}\n", message_line("user", "旧"))).unwrap();
    let deep7 = sessions.join("a/b/c/d/e/f/g");
    std::fs::create_dir_all(&deep7).unwrap();
    std::fs::write(
        deep7.join("rollout-2026-12-26T00-00-00-thread-2.jsonl"),
        format!("{}\n", message_line("user", "太深")),
    )
    .unwrap();
    // 不以 `-{threadId}.jsonl` 结尾的文件不命中。
    std::fs::write(
        sessions.join("thread-3.jsonl"),
        format!("{}\n", message_line("user", "无连字符")),
    )
    .unwrap();

    assert_eq!(
        find_session_file(&home, "thread-1"),
        Some(deep6_file.clone())
    );
    assert_eq!(find_session_file(&home, "thread-2"), None);
    assert_eq!(find_session_file(&home, "thread-3"), None);
    assert_eq!(find_session_file(&home, "missing"), None);
    // 目录不存在时静默返回 None。
    assert_eq!(
        find_session_file(&dir.path().join("nope"), "thread-1"),
        None
    );

    // 多个命中取 mtime 最新（archived_sessions 晚写 → 更新）。
    std::thread::sleep(std::time::Duration::from_millis(30));
    let archived_dir = archived.join("2026");
    std::fs::create_dir_all(&archived_dir).unwrap();
    let archived_file = archived_dir.join("rollout-2026-12-26T00-00-00-thread-1.jsonl");
    std::fs::write(&archived_file, format!("{}\n", message_line("user", "新"))).unwrap();
    assert_eq!(find_session_file(&home, "thread-1"), Some(archived_file));
    // 只存在于 archived_sessions 的会话也能找到。
    let only_archived = archived_dir.join("rollout-2026-12-26T00-00-00-thread-4.jsonl");
    std::fs::write(
        &only_archived,
        format!("{}\n", message_line("user", "归档")),
    )
    .unwrap();
    assert_eq!(find_session_file(&home, "thread-4"), Some(only_archived));
}

#[test]
fn load_session_messages_reads_past_long_leading_line() {
    let dir = TempDir::new("long-line");
    let home = dir.path().join("codex-home");
    let session_dir = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&session_dir).unwrap();
    let path = session_dir.join("rollout-2026-12-26T00-00-00-thread-abc.jsonl");

    let mut content = String::new();
    content.push_str(&"x".repeat(70 * 1024));
    content.push('\n');
    for i in 1..=6 {
        content.push_str(&message_line("user", &format!("第{i}条")));
        content.push('\n');
    }
    std::fs::write(&path, content).unwrap();

    let found = find_session_file(&home, "thread-abc").unwrap();
    assert_eq!(found, path);
    let messages = load_session_messages(&found).unwrap();
    let got: Vec<&str> = messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(
        got,
        vec!["第1条", "第2条", "第3条", "第4条", "第5条", "第6条"]
    );
}

#[test]
fn load_session_messages_scans_tail_within_four_megabytes() {
    let dir = TempDir::new("tail-cap");
    let path = dir.path().join("rollout-big-thread.jsonl");
    let mut content = String::new();
    // 4MB 窗口之外的旧消息：若整文件读入会被带回，只扫尾部时不应出现。
    content.push_str(&message_line("user", "窗口外旧消息1"));
    content.push('\n');
    content.push_str(&message_line("user", "窗口外旧消息2"));
    content.push('\n');
    content.push_str(&"z".repeat(4_500_000));
    content.push('\n');
    for i in 1..=3 {
        content.push_str(&message_line("user", &format!("尾部{i}")));
        content.push('\n');
    }
    std::fs::write(&path, content).unwrap();

    let messages = load_session_messages(&path).unwrap();
    let got: Vec<&str> = messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(got, vec!["尾部1", "尾部2", "尾部3"]);
}

#[test]
fn extract_suggestion_strips_quotes_takes_first_line_and_truncates() {
    assert_eq!(extract_suggestion("\"继续\""), "继续");
    assert_eq!(extract_suggestion("  'ok'  "), "ok");
    assert_eq!(extract_suggestion("“好的”"), "好的");
    assert_eq!(extract_suggestion("\"\"双层\"\""), "双层");
    assert_eq!(extract_suggestion("\n\n  第一行  \n第二行"), "第一行");
    assert_eq!(extract_suggestion("\"继续\"\n第二行"), "继续");
    assert_eq!(extract_suggestion(""), "");
    assert_eq!(extract_suggestion("   \n\t "), "");
    assert_eq!(extract_suggestion("\"\""), "");
    assert_eq!(extract_suggestion("\"继续"), "\"继续");
    assert_eq!(extract_suggestion("继续\""), "继续\"");

    let long = "长".repeat(250);
    let cut = extract_suggestion(&long);
    assert_eq!(cut.chars().count(), 200);
    assert_eq!(cut, "长".repeat(200));
}

#[test]
fn valid_thread_id_enforces_charset_and_length() {
    assert!(valid_thread_id("thread-1"));
    assert!(valid_thread_id("  abc_DEF-123  "));
    assert!(valid_thread_id(&"a".repeat(128)));
    assert!(!valid_thread_id(""));
    assert!(!valid_thread_id("   "));
    assert!(!valid_thread_id(&"a".repeat(129)));
    for bad in ["a/b", "a b", "a.b", "线程", "../x", "a:b", "a\nb"] {
        assert!(!valid_thread_id(bad), "应拒绝：{bad:?}");
    }
}

#[test]
fn build_chat_request_sends_only_model_and_messages() {
    assert_eq!(
        SYSTEM_PROMPT,
        "You predict the next message the user will type in a coding-assistant conversation. \
Read the conversation and reply with ONLY the text of the most likely next user message — one short line, \
in the same language the user writes in, no quotes, no explanation, no prefix."
    );
    let empty = build_chat_request("m", &[]);
    assert_eq!(empty.as_object().unwrap().len(), 2);
    assert_eq!(empty["model"], "m");
    let messages = empty["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], SYSTEM_PROMPT);
    assert!(empty.get("max_tokens").is_none());
    assert!(empty.get("temperature").is_none());

    let history = vec![
        ChatMessage {
            role: "user".to_string(),
            content: "u1".to_string(),
        },
        ChatMessage {
            role: "assistant".to_string(),
            content: "a1".to_string(),
        },
    ];
    let body = build_chat_request("m2", &history);
    assert_eq!(body["model"], "m2");
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1], json!({"role": "user", "content": "u1"}));
    assert_eq!(messages[2], json!({"role": "assistant", "content": "a1"}));
}

fn compress_lines(lines: &[String], level: CompressionLevel) -> Vec<u8> {
    compress_to_vec(lines_to_bytes(lines).as_slice(), level)
}

fn create_state_db(home: &Path, rows: &[(&str, &str)]) {
    std::fs::create_dir_all(home).unwrap();
    let conn = rusqlite::Connection::open(home.join("state_5.sqlite")).unwrap();
    conn.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT)")
        .unwrap();
    for (id, path) in rows {
        conn.execute(
            "INSERT INTO threads (id, rollout_path) VALUES (?1, ?2)",
            rusqlite::params![id, path],
        )
        .unwrap();
    }
}

#[test]
fn zst_rollout_tail_reads_multi_frame_and_scan_fallback() {
    let dir = TempDir::new("zst");
    let home = dir.path().join("codex-home");
    let session_dir = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&session_dir).unwrap();
    let path = session_dir.join("rollout-2026-12-26T00-00-00-thread-zst.jsonl.zst");
    let mut compressed =
        compress_lines(&[message_line("user", "第一句")], CompressionLevel::Fastest);
    compressed.extend_from_slice(&compress_lines(
        &[
            message_line("assistant", "第一句回复"),
            message_line("user", "第二句"),
        ],
        CompressionLevel::Fastest,
    ));
    std::fs::write(&path, compressed).unwrap();

    assert_eq!(find_session_file(&home, "thread-zst"), Some(path.clone()));
    let messages = load_session_messages(&path).unwrap();
    let got: Vec<(&str, &str)> = messages
        .iter()
        .map(|m| (m.role.as_str(), m.content.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("user", "第一句"),
            ("assistant", "第一句回复"),
            ("user", "第二句"),
        ]
    );
}

#[test]
fn find_session_file_scan_prefers_newest_between_plain_and_zst() {
    let dir = TempDir::new("zst-newest");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions).unwrap();
    let plain = sessions.join("rollout-2026-12-26T00-00-00-thread-both.jsonl");
    std::fs::write(&plain, format!("{}\n", message_line("user", "明文"))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    let zst = sessions.join("rollout-2026-12-26T00-00-00-thread-both.jsonl.zst");
    let zst_bytes = compress_lines(&[message_line("user", "压缩")], CompressionLevel::Fastest);
    std::fs::write(&zst, zst_bytes).unwrap();
    assert_eq!(find_session_file(&home, "thread-both"), Some(zst));
    assert_eq!(find_session_file(&home, "thread-absent"), None);
}

#[test]
fn find_session_file_uses_state_db_rollout_path_relative_and_absolute() {
    let dir = TempDir::new("state-db");
    let home = dir.path().join("codex-home");
    let session_dir = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&session_dir).unwrap();
    // 文件名故意不含 `-{threadId}` 后缀，证明命中来自 state_5 而非扫描。
    let relative = session_dir.join("rollout-renamed-relative.jsonl.zst");
    std::fs::write(
        &relative,
        compress_lines(&[message_line("user", "相对")], CompressionLevel::Fastest),
    )
    .unwrap();
    let abs_dir = dir.path().join("elsewhere");
    std::fs::create_dir_all(&abs_dir).unwrap();
    let absolute = abs_dir.join("rollout-renamed-absolute.jsonl");
    std::fs::write(&absolute, format!("{}\n", message_line("user", "绝对"))).unwrap();
    let fallback = session_dir.join("rollout-2026-12-26T00-00-00-thread-fallback.jsonl");
    std::fs::write(&fallback, format!("{}\n", message_line("user", "扫描"))).unwrap();
    let missing = session_dir.join("missing.jsonl");
    create_state_db(
        &home,
        &[
            (
                "thread-rel",
                "sessions/2026/12/26/rollout-renamed-relative.jsonl.zst",
            ),
            ("thread-abs", absolute.to_str().unwrap()),
            ("thread-fallback", missing.to_str().unwrap()),
            ("thread-empty", "  "),
        ],
    );

    assert_eq!(
        find_session_file(&home, "thread-rel"),
        Some(relative.clone())
    );
    assert_eq!(load_session_messages(&relative).unwrap()[0].content, "相对");
    assert_eq!(
        find_session_file(&home, "thread-abs"),
        Some(absolute.clone())
    );
    assert_eq!(load_session_messages(&absolute).unwrap()[0].content, "绝对");
    assert_eq!(find_session_file(&home, "thread-fallback"), Some(fallback));
    assert_eq!(find_session_file(&home, "thread-empty"), None);
    assert_eq!(find_session_file(&home, "missing"), None);
}

#[test]
fn find_session_file_ignores_broken_state_db_and_falls_back_to_scan() {
    let dir = TempDir::new("state-broken");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions).unwrap();
    let scanned = sessions.join("rollout-2026-12-26T00-00-00-thread-broken.jsonl");
    std::fs::write(&scanned, format!("{}\n", message_line("user", "扫描"))).unwrap();
    std::fs::write(home.join("state_5.sqlite"), b"not a sqlite database").unwrap();
    assert_eq!(find_session_file(&home, "thread-broken"), Some(scanned));

    let home2 = dir.path().join("codex-home-notable");
    let sessions2 = home2.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions2).unwrap();
    let scanned2 = sessions2.join("rollout-2026-12-26T00-00-00-thread-notable.jsonl.zst");
    std::fs::write(
        &scanned2,
        compress_lines(&[message_line("user", "无表")], CompressionLevel::Fastest),
    )
    .unwrap();
    let conn = rusqlite::Connection::open(home2.join("state_5.sqlite")).unwrap();
    conn.execute_batch("CREATE TABLE other (id TEXT PRIMARY KEY)")
        .unwrap();
    drop(conn);
    assert_eq!(find_session_file(&home2, "thread-notable"), Some(scanned2));
}

#[test]
fn zst_tail_window_caps_at_four_megabytes_and_flags_mid_line_cut() {
    let dir = TempDir::new("zst-tail");
    let path = dir.path().join("rollout-big-thread.jsonl.zst");
    let mut content = String::new();
    content.push_str(&message_line("user", "窗口外旧消息"));
    content.push('\n');
    content.push_str(&"z".repeat(TAIL_SCAN_BYTES as usize + 16));
    content.push('\n');
    for i in 1..=3 {
        content.push_str(&message_line("user", &format!("尾部{i}")));
        content.push('\n');
    }
    let compressed = compress_to_vec(content.as_bytes(), CompressionLevel::Uncompressed);
    std::fs::write(&path, compressed).unwrap();

    let (window, drop_first) = read_zst_tail_window(&path).unwrap();
    assert_eq!(window.len(), TAIL_SCAN_BYTES as usize);
    let content_bytes = content.as_bytes();
    assert_eq!(
        window.as_slice(),
        &content_bytes[content_bytes.len() - TAIL_SCAN_BYTES as usize..]
    );
    assert!(drop_first, "窗口应切在长行中间");
    let messages = parse_rollout_tail(&window, drop_first);
    let got: Vec<&str> = messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(got, vec!["尾部1", "尾部2", "尾部3"]);

    let small = dir.path().join("rollout-small-thread.jsonl.zst");
    let small_bytes = compress_lines(&[message_line("user", "完整")], CompressionLevel::Fastest);
    std::fs::write(&small, small_bytes).unwrap();
    let (window, drop_first) = read_zst_tail_window(&small).unwrap();
    assert!(!drop_first);
    assert_eq!(parse_rollout_tail(&window, drop_first)[0].content, "完整");
}

#[test]
fn load_session_messages_rejects_corrupt_zst() {
    let dir = TempDir::new("zst-bad");
    let path = dir.path().join("rollout-bad-thread.jsonl.zst");
    std::fs::write(&path, b"not zstd bytes").unwrap();
    let err = load_session_messages(&path).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("zstd"), "err={err}");
    std::fs::write(&path, [0x28u8, 0xB5]).unwrap();
    let err = load_session_messages(&path).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn zero_byte_zst_is_invalid_data() {
    let dir = TempDir::new("zst-empty");
    let path = dir.path().join("rollout-empty-thread.jsonl.zst");
    std::fs::write(&path, b"").unwrap();
    let err = load_session_messages(&path).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("0 字节"), "err={err}");
}

#[test]
fn find_session_file_scan_matches_uppercase_zst_suffix() {
    let dir = TempDir::new("zst-upper");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions).unwrap();
    let upper = sessions.join("rollout-2026-12-26T00-00-00-thread-upper.jsonl.ZST");
    std::fs::write(
        &upper,
        compress_lines(
            &[message_line("user", "大写后缀")],
            CompressionLevel::Fastest,
        ),
    )
    .unwrap();
    assert_eq!(
        find_session_file(&home, "thread-upper"),
        Some(upper.clone())
    );
    assert_eq!(
        load_session_messages(&upper).unwrap()[0].content,
        "大写后缀"
    );
    // threadId 大小写不同也能命中（扫描两侧都按小写比较）。
    assert_eq!(find_session_file(&home, "THREAD-UPPER"), Some(upper));
}

#[test]
fn find_session_file_state_row_falls_back_to_sibling_zst() {
    let dir = TempDir::new("state-sibling");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions).unwrap();
    let plain = sessions.join("rollout-renamed-sibling.jsonl");
    let zst = sessions.join("rollout-renamed-sibling.jsonl.zst");
    std::fs::write(
        &zst,
        compress_lines(
            &[message_line("user", "兄弟压缩")],
            CompressionLevel::Fastest,
        ),
    )
    .unwrap();
    create_state_db(&home, &[("thread-sib", plain.to_str().unwrap())]);
    assert_eq!(find_session_file(&home, "thread-sib"), Some(zst));
}

#[test]
fn state_db_busy_falls_back_to_scan_quickly() {
    let dir = TempDir::new("state-busy");
    let home = dir.path().join("codex-home");
    let sessions = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&sessions).unwrap();
    let fallback = sessions.join("rollout-2026-12-26T00-00-00-thread-busy.jsonl");
    std::fs::write(&fallback, format!("{}\n", message_line("user", "忙"))).unwrap();
    create_state_db(&home, &[("thread-busy", "sessions/2026/12/26/other.jsonl")]);
    let holder = rusqlite::Connection::open(home.join("state_5.sqlite")).unwrap();
    holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let started = std::time::Instant::now();
    let found = find_session_file(&home, "thread-busy");
    let elapsed = started.elapsed();
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(found, Some(fallback));
    assert!(
        elapsed < std::time::Duration::from_millis(1500),
        "遇锁应快速回退：{elapsed:?}"
    );
}

#[test]
fn tail_window_exact_cap_keeps_previous_dropped_byte() {
    let cap = TAIL_KEEP_BYTES;
    let mut w = TailWindow::new();
    w.push(&vec![b'a'; cap]);
    let (out, drop_first) = w.finish();
    assert_eq!(out.len(), cap);
    assert!(out.iter().all(|&b| b == b'a'));
    assert!(!drop_first, "没有更早字节时不算切断");

    let mut w = TailWindow::new();
    w.push(b"xy");
    w.push(&vec![b'z'; cap]);
    let (out, drop_first) = w.finish();
    assert_eq!(out.len(), cap);
    assert!(out.iter().all(|&b| b == b'z'));
    assert!(
        drop_first,
        "恰好 cap 时应取旧窗口末字节 y 作为被丢字节（非换行）"
    );

    let mut w = TailWindow::new();
    w.push(b"x\n");
    w.push(&vec![b'z'; cap]);
    let (out, drop_first) = w.finish();
    assert_eq!(out.len(), cap);
    assert!(!drop_first, "旧窗口末字节为换行时首行完整");
}
