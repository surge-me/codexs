//! 「接口地址」规范化：用户填根地址、`/v1` 地址或完整端点地址，都能拼出最终要请求的上游 URL。
//!
//! 规则（[`openai_url`]）：
//! - 地址已以端点后缀结尾（如 `…/v1/chat/completions`、`…/realtime`）→ 原样使用，不重复拼接；
//! - 地址以 `/v1` 结尾（如 `https://api.openai.com/v1`）→ 追加端点后缀；
//! - 其他（根地址，如 `https://api.openai.com`、`http://127.0.0.1:3425`）→ 追加 `/v1` + 端点后缀；
//! - 地址自带的 query 保留；[`append_query`] 追加的键已存在时不重复添加。

/// 去掉末尾 `/` 后按 `/v1` 规则拼出最终上游 URL（保留原 query）。
pub fn openai_url(base: &str, suffix: &str) -> String {
    let base = base.trim();
    let (path_part, query_part) = match base.split_once('?') {
        Some((p, q)) => (p.trim_end_matches('/'), Some(q)),
        None => (base.trim_end_matches('/'), None),
    };
    let suffix = suffix.trim().trim_end_matches('/');
    let path_lower = path_part.to_ascii_lowercase();
    let suffix_lower = suffix.to_ascii_lowercase();
    let full = if suffix_lower.is_empty() || path_lower.ends_with(&suffix_lower) {
        path_part.to_string()
    } else if path_lower.ends_with("/v1") {
        format!("{path_part}{suffix}")
    } else {
        format!("{path_part}/v1{suffix}")
    };
    match query_part {
        Some(q) if !q.is_empty() => format!("{full}?{q}"),
        _ => full,
    }
}

/// 给 URL 追加一个 `key=value` 查询参数；已有同名参数时原样返回。
pub fn append_query(url: &str, pair: &str) -> String {
    let key = pair.split('=').next().unwrap_or(pair);
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (url, ""),
    };
    if query.split('&').any(|kv| kv.split('=').next() == Some(key)) {
        return url.to_string();
    }
    if query.is_empty() {
        format!("{path}?{pair}")
    } else {
        format!("{path}?{query}&{pair}")
    }
}

/// `ws://`/`wss://` 转成 `http://`/`https://`（给 `upstream::parse_url` 用）；其余 scheme 原样返回。
pub fn ws_scheme_to_http(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    match scheme.to_ascii_lowercase().as_str() {
        "ws" => format!("http://{rest}"),
        "wss" => format!("https://{rest}"),
        _ => url.to_string(),
    }
}

/// 图像接口的最终 URL：生成 → `/images/generations`，编辑 → `/images/edits`；
/// 地址若以另一个图像端点结尾（用户粘了生成地址却要编辑），替换尾段而不是再叠一层 `/v1`。
pub fn openai_images_url(base: &str, edits: bool) -> String {
    let (want, other) = if edits {
        ("/images/edits", "/images/generations")
    } else {
        ("/images/generations", "/images/edits")
    };
    let trimmed = base.trim();
    let (path_part, query_part) = match trimmed.split_once('?') {
        Some((p, q)) => (p.trim_end_matches('/'), Some(q)),
        None => (trimmed.trim_end_matches('/'), None),
    };
    let lower = path_part.to_ascii_lowercase();
    if lower.ends_with(other) {
        let stem = &path_part[..path_part.len() - other.len()];
        let stem_with_query = match query_part {
            Some(q) if !q.is_empty() => format!("{stem}?{q}"),
            _ => stem.to_string(),
        };
        return openai_url(&stem_with_query, want);
    }
    openai_url(base, want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_and_v1_and_full_endpoint_all_resolve_to_same_url() {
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
        // 已含端点时大小写不敏感地识别，原样保留用户写的路径。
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
    }

    #[test]
    fn base_with_prefix_path_keeps_prefix_and_query() {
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
    fn ws_scheme_converts_only_ws_variants() {
        assert_eq!(
            ws_scheme_to_http("wss://api.openai.com/v1/realtime"),
            "https://api.openai.com/v1/realtime"
        );
        assert_eq!(
            ws_scheme_to_http("WS://127.0.0.1:9000/x"),
            "http://127.0.0.1:9000/x"
        );
        assert_eq!(ws_scheme_to_http("https://x.test"), "https://x.test");
        assert_eq!(ws_scheme_to_http("no-scheme"), "no-scheme");
    }

    #[test]
    fn images_url_maps_generations_and_edits_including_swapped_tail() {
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
}
