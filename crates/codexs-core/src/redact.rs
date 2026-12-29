//! 日志/错误文本脱敏（规格 `docs/specs/dual-mode-routing.md` §8.2）。
//!
//! 四类清单：敏感头名、JSON 字段名、query 参数名、文本模式（JWT、`Bearer <非空>`、`sk-…`、`sk-proj-…`、
//! URL userinfo）。命中统一替换为 `<redacted>`，不保留前后缀与长度。键值形态保留键名（例如
//! `"access_token": "<redacted>"`、`Authorization: <redacted>`、`?code=<redacted>`），只替换值；
//! 文本模式整段替换。本模块不依赖正则库，按字节扫描，非 ASCII 文本原样保留。

/// 统一替换值。
pub const REDACTED: &str = "<redacted>";

/// 敏感头名（小写；匹配时不区分大小写）。
pub const SENSITIVE_HEADERS: [&str; 9] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
    "openai-api-key",
    "x-openai-api-key",
    "chatgpt-account-id",
];

/// 敏感 JSON 字段名（匹配时不区分大小写）。
pub const SENSITIVE_FIELDS: [&str; 11] = [
    "access_token",
    "id_token",
    "refresh_token",
    "OPENAI_API_KEY",
    "api_key",
    "token",
    "secret",
    "password",
    "client_secret",
    "code_verifier",
    "authorization",
];

/// 敏感 query 参数名（匹配时不区分大小写）。
pub const SENSITIVE_QUERY_KEYS: [&str; 7] = [
    "code",
    "access_token",
    "token",
    "api_key",
    "key",
    "sig",
    "signature",
];

/// 头名是否敏感（不区分大小写，忽略首尾空白）。
pub fn is_sensitive_header(name: &str) -> bool {
    let name = name.trim();
    SENSITIVE_HEADERS
        .iter()
        .any(|header| name.eq_ignore_ascii_case(header))
}

/// JSON 字段名是否敏感（不区分大小写）。
pub fn is_sensitive_field(name: &str) -> bool {
    SENSITIVE_FIELDS
        .iter()
        .any(|field| name.eq_ignore_ascii_case(field))
}

/// query 参数名是否敏感（不区分大小写）。
pub fn is_sensitive_query_key(name: &str) -> bool {
    SENSITIVE_QUERY_KEYS
        .iter()
        .any(|key| name.eq_ignore_ascii_case(key))
}

/// 按 §8.2 四类清单脱敏文本；命中替换为 [`REDACTED`]。
pub fn redact_text(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = try_quoted_kv(text, bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_header_kv(text, bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_query_param(text, bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_bare_field(text, bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_url_userinfo(bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_jwt(bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_sk(bytes, i, &mut out) {
            i = next;
            continue;
        }
        if let Some(next) = try_bearer(bytes, i, &mut out) {
            i = next;
            continue;
        }
        let ch = text[i..].chars().next().expect("i 落在字符边界");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_b64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn boundary_before(bytes: &[u8], index: usize) -> bool {
    index == 0 || !is_name_char(bytes[index - 1])
}

fn eq_ignore_ascii_case(slice: &[u8], expected: &str) -> bool {
    slice.len() == expected.len()
        && slice
            .iter()
            .zip(expected.as_bytes())
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
}

fn quoted_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    simple_quoted_end(bytes, start, b'"')
}

fn simple_quoted_end(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    if bytes.get(start) != Some(&quote) {
        return None;
    }
    let mut j = start + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            byte if byte == quote => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

fn is_json_value_delim(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(byte, b',' | b'}' | b']' | b'"' | b'\'' | b';' | b'{' | b'[')
}

fn is_bare_value_delim(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b',' | b';' | b'&' | b'"' | b'\'' | b')' | b']' | b'}' | b'{' | b'[' | b'<' | b'>'
        )
}

fn is_query_value_delim(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b'&' | b'#' | b';' | b'"' | b'\'' | b')' | b']' | b'}' | b'<' | b'>'
        )
}

fn is_bearer_token_delim(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b',' | b';' | b'"' | b'\'' | b')' | b']' | b'}' | b'<' | b'>'
        )
}

/// JSON 形态 `"field": "value"`（键为敏感字段名或头名）；保留键名，只替换值。
fn try_quoted_kv(text: &str, bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if bytes[i] != b'"' {
        return None;
    }
    let key_end = quoted_end(bytes, i)?;
    let key = &text[i + 1..key_end - 1];
    if !(is_sensitive_field(key) || is_sensitive_header(key)) {
        return None;
    }
    let mut j = key_end;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if bytes.get(j) != Some(&b':') {
        return None;
    }
    j += 1;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if j >= bytes.len() || matches!(bytes[j], b'{' | b'[') {
        return None;
    }
    if bytes[j] == b'"' {
        let value_end = quoted_end(bytes, j)?;
        out.push_str(&text[i..j]);
        out.push('"');
        out.push_str(REDACTED);
        out.push('"');
        return Some(value_end);
    }
    let value_start = j;
    while j < bytes.len() && !is_json_value_delim(bytes[j]) {
        j += 1;
    }
    if j == value_start {
        return None;
    }
    out.push_str(&text[i..value_start]);
    out.push_str(REDACTED);
    Some(j)
}

/// 头形态 `Name: value`（不区分大小写）；保留头名，值替换为 `<redacted>`（到行尾或引号）。
fn try_header_kv(text: &str, bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !boundary_before(bytes, i) {
        return None;
    }
    let mut matched_len = 0;
    for header in SENSITIVE_HEADERS {
        let len = header.len();
        if i + len > bytes.len() {
            continue;
        }
        if !eq_ignore_ascii_case(&bytes[i..i + len], header) {
            continue;
        }
        if i + len < bytes.len() && is_name_char(bytes[i + len]) {
            continue;
        }
        matched_len = len;
        break;
    }
    if matched_len == 0 {
        return None;
    }
    let mut j = i + matched_len;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if bytes.get(j) != Some(&b':') {
        return None;
    }
    j += 1;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    let value_start = j;
    if j < bytes.len() && bytes[j] == b'"' {
        let value_end = quoted_end(bytes, j)?;
        out.push_str(&text[i..j]);
        out.push('"');
        out.push_str(REDACTED);
        out.push('"');
        return Some(value_end);
    }
    while j < bytes.len() && !matches!(bytes[j], b'\r' | b'\n' | b'"') {
        j += 1;
    }
    out.push_str(&text[i..value_start]);
    out.push_str(REDACTED);
    Some(j)
}

/// query 形态 `?key=value` / `&key=value`；保留 `?key=` / `&key=`，只替换值。
fn try_query_param(text: &str, bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !matches!(bytes[i], b'?' | b'&') {
        return None;
    }
    let key_start = i + 1;
    let mut j = key_start;
    while j < bytes.len() && is_name_char(bytes[j]) {
        j += 1;
    }
    if j == key_start || bytes.get(j) != Some(&b'=') {
        return None;
    }
    let key = &text[key_start..j];
    if !is_sensitive_query_key(key) {
        return None;
    }
    let value_start = j + 1;
    let mut end = value_start;
    while end < bytes.len() && !is_query_value_delim(bytes[end]) {
        end += 1;
    }
    out.push_str(&text[i..value_start]);
    out.push_str(REDACTED);
    Some(end)
}

/// 裸键值形态 `field=value` / `field: value`（敏感 JSON 字段名或敏感头名）；保留键名与分隔符，只替换值。
fn try_bare_field(text: &str, bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !boundary_before(bytes, i) {
        return None;
    }
    let mut matched_len = 0;
    let names = SENSITIVE_FIELDS
        .iter()
        .chain(SENSITIVE_HEADERS.iter())
        .copied();
    for name in names {
        let len = name.len();
        if i + len > bytes.len() {
            continue;
        }
        if !eq_ignore_ascii_case(&bytes[i..i + len], name) {
            continue;
        }
        if i + len < bytes.len() && is_name_char(bytes[i + len]) {
            continue;
        }
        matched_len = len;
        break;
    }
    if matched_len == 0 {
        return None;
    }
    let mut j = i + matched_len;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    let &separator = bytes.get(j)?;
    if separator != b':' && separator != b'=' {
        return None;
    }
    j += 1;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if j >= bytes.len() {
        return None;
    }
    let value_start = j;
    if bytes[j] == b'"' || bytes[j] == b'\'' {
        let quote = bytes[j];
        let value_end = simple_quoted_end(bytes, j, quote)?;
        out.push_str(&text[i..value_start]);
        out.push(quote as char);
        out.push_str(REDACTED);
        out.push(quote as char);
        return Some(value_end);
    }
    while j < bytes.len() && !is_bare_value_delim(bytes[j]) {
        j += 1;
    }
    if j == value_start {
        return None;
    }
    out.push_str(&text[i..value_start]);
    out.push_str(REDACTED);
    Some(j)
}

/// 文本模式：URL userinfo `://[^/@\s]+:[^/@\s]+@`，整段替换为 `<redacted>`。
fn try_url_userinfo(bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !bytes[i..].starts_with(b"://") {
        return None;
    }
    let mut j = i + 3;
    let mut last_colon: Option<usize> = None;
    while j < bytes.len() {
        match bytes[j] {
            b'@' => {
                if let Some(colon) = last_colon
                    && colon > i + 3
                    && colon + 1 < j
                {
                    out.push_str(REDACTED);
                    return Some(j + 1);
                }
                return None;
            }
            b'/' => return None,
            byte if byte.is_ascii_whitespace() => return None,
            b':' => {
                last_colon = Some(j);
                j += 1;
            }
            _ => j += 1,
        }
    }
    None
}

/// 文本模式：JWT `eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+`。
fn try_jwt(bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !boundary_before(bytes, i) || !bytes[i..].starts_with(b"eyJ") {
        return None;
    }
    let j = scan_b64url(bytes, i + 3)?;
    if bytes.get(j) != Some(&b'.') {
        return None;
    }
    let j = scan_b64url(bytes, j + 1)?;
    if bytes.get(j) != Some(&b'.') {
        return None;
    }
    let j = scan_b64url(bytes, j + 1)?;
    out.push_str(REDACTED);
    Some(j)
}

fn scan_b64url(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start;
    while j < bytes.len() && is_b64url(bytes[j]) {
        j += 1;
    }
    (j > start).then_some(j)
}

/// 文本模式：`sk-proj-[A-Za-z0-9_-]+` 与 `sk-[A-Za-z0-9_-]{16,}`。
fn try_sk(bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !boundary_before(bytes, i) {
        return None;
    }
    if bytes[i..].starts_with(b"sk-proj-") {
        let start = i + 8;
        let mut j = start;
        while j < bytes.len() && is_b64url(bytes[j]) {
            j += 1;
        }
        if j > start {
            out.push_str(REDACTED);
            return Some(j);
        }
        return None;
    }
    if bytes[i..].starts_with(b"sk-") {
        let start = i + 3;
        let mut j = start;
        while j < bytes.len() && is_b64url(bytes[j]) {
            j += 1;
        }
        if j - start >= 16 {
            out.push_str(REDACTED);
            return Some(j);
        }
    }
    None
}

/// 文本模式：`Bearer <非空>`（大小写不敏感），整段替换为 `<redacted>`。
fn try_bearer(bytes: &[u8], i: usize, out: &mut String) -> Option<usize> {
    if !boundary_before(bytes, i)
        || i + 6 > bytes.len()
        || !eq_ignore_ascii_case(&bytes[i..i + 6], "Bearer")
    {
        return None;
    }
    let mut j = i + 6;
    if j >= bytes.len() || !bytes[j].is_ascii_whitespace() {
        return None;
    }
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    let token_start = j;
    while j < bytes.len() && !is_bearer_token_delim(bytes[j]) {
        j += 1;
    }
    if j == token_start {
        return None;
    }
    out.push_str(REDACTED);
    Some(j)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JWT_SAMPLE: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";

    #[test]
    fn constants_match_spec() {
        assert_eq!(
            SENSITIVE_HEADERS,
            [
                "authorization",
                "proxy-authorization",
                "cookie",
                "set-cookie",
                "x-api-key",
                "api-key",
                "openai-api-key",
                "x-openai-api-key",
                "chatgpt-account-id",
            ]
        );
        assert_eq!(
            SENSITIVE_FIELDS,
            [
                "access_token",
                "id_token",
                "refresh_token",
                "OPENAI_API_KEY",
                "api_key",
                "token",
                "secret",
                "password",
                "client_secret",
                "code_verifier",
                "authorization",
            ]
        );
        assert_eq!(
            SENSITIVE_QUERY_KEYS,
            [
                "code",
                "access_token",
                "token",
                "api_key",
                "key",
                "sig",
                "signature",
            ]
        );
    }

    #[test]
    fn sensitive_header_helper_is_case_insensitive() {
        assert!(is_sensitive_header("Authorization"));
        assert!(is_sensitive_header("  PROXY-AUTHORIZATION "));
        assert!(is_sensitive_header("X-OpenAI-API-Key"));
        assert!(!is_sensitive_header("x-custom-header"));
        assert!(!is_sensitive_header("authorization2"));
        assert!(is_sensitive_field("OPENAI_API_KEY"));
        assert!(is_sensitive_field("access_token"));
        assert!(!is_sensitive_field("user_name"));
        assert!(is_sensitive_query_key("code"));
        assert!(is_sensitive_query_key("SIGNATURE"));
        assert!(!is_sensitive_query_key("state"));
    }

    #[test]
    fn every_sensitive_header_value_is_redacted() {
        for (idx, header) in SENSITIVE_HEADERS.iter().enumerate() {
            let canary = format!("canary-header-{idx}");
            let input = format!("{header}: {canary}");
            let output = redact_text(&input);
            assert_eq!(output, format!("{header}: {REDACTED}"));
            assert!(!output.contains(&canary));
        }
        let upper = "AUTHORIZATION: canary-upper";
        assert_eq!(redact_text(upper), format!("AUTHORIZATION: {REDACTED}"));
    }

    #[test]
    fn every_sensitive_json_field_value_is_redacted() {
        for (idx, field) in SENSITIVE_FIELDS.iter().enumerate() {
            let canary = format!("canary-field-{idx}");
            let input = format!("{{\"{field}\": \"{canary}\", \"ok\": true}}");
            let output = redact_text(&input);
            assert_eq!(
                output,
                format!("{{\"{field}\": \"{REDACTED}\", \"ok\": true}}")
            );
            assert!(!output.contains(&canary), "field={field}");
        }
        let header_in_json = "{\"Cookie\": \"session=canary-cookie\"}";
        assert_eq!(
            redact_text(header_in_json),
            format!("{{\"Cookie\": \"{REDACTED}\"}}")
        );
    }

    #[test]
    fn every_sensitive_query_key_value_is_redacted() {
        for (idx, key) in SENSITIVE_QUERY_KEYS.iter().enumerate() {
            let canary = format!("canary-query-{idx}");
            let input = format!("https://example.test/cb?x=1&{key}={canary}&state=keep");
            let output = redact_text(&input);
            assert_eq!(
                output,
                format!("https://example.test/cb?x=1&{key}={REDACTED}&state=keep")
            );
            assert!(!output.contains(&canary), "key={key}");
        }
        assert_eq!(
            redact_text("https://example.test/cb?code=abc#frag"),
            format!("https://example.test/cb?code={REDACTED}#frag")
        );
    }

    #[test]
    fn jwt_pattern_is_redacted_as_a_whole() {
        let input = format!("jwt {JWT_SAMPLE} ok");
        let output = redact_text(&input);
        assert_eq!(output, format!("jwt {REDACTED} ok"));
        assert!(!output.contains("eyJ"));
        assert!(!output.contains("SflKxw"));
        assert_eq!(
            redact_text("{\"x\":\"eyJabc.def.ghi\"}"),
            format!("{{\"x\":\"{REDACTED}\"}}")
        );
        assert_eq!(redact_text("eyJ.a.b"), "eyJ.a.b");
        assert_eq!(redact_text("eyJabc.def"), "eyJabc.def");
    }

    #[test]
    fn bearer_pattern_is_redacted_without_prefix() {
        assert_eq!(
            redact_text("Bearer canary-bearer-123"),
            REDACTED.to_string()
        );
        assert_eq!(
            redact_text("header was Bearer canary-xyz, tail"),
            format!("header was {REDACTED}, tail")
        );
        assert_eq!(redact_text("Bearer"), "Bearer");
        assert_eq!(redact_text("Bearer "), "Bearer ");
        assert_eq!(redact_text("bearer canary"), REDACTED.to_string());
        assert_eq!(redact_text("BeArEr canary"), REDACTED.to_string());
        assert_eq!(
            redact_text("header was bearer canary-xyz, tail"),
            format!("header was {REDACTED}, tail")
        );
        assert_eq!(redact_text("BearerX canary"), "BearerX canary");
        assert_eq!(redact_text("bearers canary"), "bearers canary");
        assert_eq!(
            redact_text("Bearer of good news"),
            format!("{REDACTED} good news")
        );
    }

    #[test]
    fn bare_header_name_value_is_redacted() {
        for (idx, header) in SENSITIVE_HEADERS.iter().enumerate() {
            let canary = format!("canary-bare-header-{idx}");
            let input = format!("{header}={canary}; next=keep");
            let output = redact_text(&input);
            assert_eq!(
                output,
                format!("{header}={REDACTED}; next=keep"),
                "header={header}"
            );
            assert!(!output.contains(&canary), "header={header}");
        }
        assert_eq!(redact_text("cookie=canary"), format!("cookie={REDACTED}"));
        assert_eq!(
            redact_text("SET-COOKIE=\"a=b; c=d\" ok"),
            format!("SET-COOKIE=\"{REDACTED}\" ok")
        );
        assert_eq!(redact_text("x-custom=keep"), "x-custom=keep");
    }

    #[test]
    fn sk_patterns_are_redacted_without_prefix_or_length() {
        assert_eq!(
            redact_text("key sk-1234567890123456 end"),
            format!("key {REDACTED} end")
        );
        assert_eq!(redact_text("sk-123456789012345"), "sk-123456789012345");
        assert_eq!(redact_text("sk-proj-abc"), REDACTED);
        assert_eq!(redact_text("sk-proj-"), "sk-proj-");
        assert_eq!(redact_text("sk-short"), "sk-short");
        assert_eq!(
            redact_text("task-1234567890123456"),
            "task-1234567890123456"
        );
        let long = format!("sk-proj-{}", "A".repeat(40));
        let output = redact_text(&long);
        assert_eq!(output, REDACTED);
        assert!(!output.contains("sk-"));
    }

    #[test]
    fn url_userinfo_is_redacted_as_a_whole() {
        assert_eq!(
            redact_text("proxy http://user:pass@proxy.test:8080/path"),
            format!("proxy http{REDACTED}proxy.test:8080/path")
        );
        assert_eq!(
            redact_text("https://u:p@example.test/v1?x=1"),
            format!("https{REDACTED}example.test/v1?x=1")
        );
        assert_eq!(
            redact_text("http://proxy.test:8080/path"),
            "http://proxy.test:8080/path"
        );
        assert_eq!(redact_text("https://user@host"), "https://user@host");
    }

    #[test]
    fn bare_fields_and_quoted_values_are_redacted() {
        assert_eq!(
            redact_text("detail password=hunter2, next=1"),
            format!("detail password={REDACTED}, next=1")
        );
        assert_eq!(redact_text("token: abc123"), format!("token: {REDACTED}"));
        assert_eq!(
            redact_text("client_secret=\"s e c r e t\" ok"),
            format!("client_secret=\"{REDACTED}\" ok")
        );
        assert_eq!(
            redact_text("{\"access_token\":\"plain-token\"}"),
            format!("{{\"access_token\":\"{REDACTED}\"}}")
        );
        assert_eq!(redact_text("tokens=abc"), "tokens=abc");
    }

    #[test]
    fn plain_text_is_not_touched() {
        for input in [
            "GET /backend-api/models 200 12ms",
            "upstream=chatgpt.com status=502",
            "token refresh succeeded",
            "authorization is required",
            "{\"status\":200,\"ok\":true,\"note\":\"token refresh ok\"}",
            "eyJ.x.y",
            "http://example.test/path",
            "中文正常文本 200 OK",
        ] {
            assert_eq!(redact_text(input), input, "input={input}");
        }
    }

    #[test]
    fn multiple_categories_in_one_line() {
        let input = format!(
            "Authorization: Bearer canary-a; cookie=canary-b; \"refresh_token\": \"canary-c\"; url=https://u:p@host/?code=canary-d&sig=canary-e; key sk-proj-canary-f; jwt {JWT_SAMPLE}"
        );
        let output = redact_text(&input);
        for canary in [
            "canary-a", "canary-b", "canary-c", "canary-d", "canary-e", "canary-f", "SflKxw",
        ] {
            assert!(!output.contains(canary), "canary={canary} output={output}");
        }
        assert!(output.matches(REDACTED).count() >= 6, "output={output}");
    }

    #[test]
    fn unicode_text_is_preserved_around_redaction() {
        assert_eq!(
            redact_text("中文 Bearer canary-token 中文"),
            format!("中文 {REDACTED} 中文")
        );
        assert_eq!(
            redact_text("中文 \"password\": \"canary\" 中文"),
            format!("中文 \"password\": \"{REDACTED}\" 中文")
        );
    }
}
