//! 本机 Codex provider 接口地址解析（`CODEX_HOME` 或 `~/.codex/config.toml`）。
//!
//! 规则：
//! - `model_provider` 非空时只认对应 `[model_providers.<name>].base_url`，失败只回落
//!   `openai_base_url`，不再落到其它 provider；
//! - 未指定或空时取 `[model_providers]` 首个可用 `base_url`，再回落 `openai_base_url`；
//! - 候选地址统一过滤：trim 后非空且不含 `/backend-api`（不区分大小写），否则视为无可用地址；
//! - 文件缺失、解析失败或无可用地址返回 `None`。

use std::path::{Path, PathBuf};

/// 本机 Codex provider 的接口地址（`CODEX_HOME` 或 `~/.codex/config.toml`）。
///
/// 读不到或候选地址被过滤时返回 `None`（UI 回落官方地址）。
pub fn local_codex_provider_base_url() -> Option<String> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(|| crate::paths::home_dir().map(|home| home.join(".codex")))?;
    read_provider_base_url(&home.join("config.toml"))
}

pub(crate) fn read_provider_base_url(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let doc: toml::Value = toml::from_str(&text).ok()?;
    provider_base_url_from_toml(&doc)
}

/// 候选地址过滤：trim 后非空且不含 `/backend-api`（不区分大小写）。
fn candidate_base_url(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.to_ascii_lowercase().contains("/backend-api") {
        return None;
    }
    Some(url.to_string())
}

pub(crate) fn provider_base_url_from_toml(doc: &toml::Value) -> Option<String> {
    let providers = doc.get("model_providers").and_then(toml::Value::as_table);
    let base_of = |name: &str| -> Option<String> {
        let url = providers?.get(name)?.get("base_url")?.as_str()?;
        candidate_base_url(url)
    };
    let openai_base =
        || -> Option<String> { candidate_base_url(doc.get("openai_base_url")?.as_str()?) };
    let named = doc
        .get("model_provider")
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    if let Some(name) = named {
        return base_of(name).or_else(openai_base);
    }
    let from_providers = providers.and_then(|table| {
        table
            .values()
            .filter_map(|entry| entry.get("base_url").and_then(toml::Value::as_str))
            .find_map(candidate_base_url)
    });
    from_providers.or_else(openai_base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_base_url_from_toml_rules() {
        let parse = |text: &str| {
            let doc: toml::Value = toml::from_str(text).expect("测试 TOML 应合法");
            provider_base_url_from_toml(&doc)
        };
        // 指定 model_provider：取对应 provider 的 base_url。
        assert_eq!(
            parse("model_provider = \"magpie\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\n").as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        // 指定 provider 缺失且无 openai_base_url → None（不落到其它 provider）。
        assert_eq!(
            parse(
                "model_provider = \"openai\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\n"
            ),
            None
        );
        // 指定 provider 缺失 + 兼容 openai_base_url → 该值。
        assert_eq!(
            parse("model_provider = \"openai\"\nopenai_base_url = \"https://api.example.test/v1\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\n").as_deref(),
            Some("https://api.example.test/v1")
        );
        // openai_base_url 含 /backend-api（不区分大小写）→ None。
        assert_eq!(
            parse("openai_base_url = \"http://127.0.0.1:3425/backend-api/codex\"\n"),
            None
        );
        assert_eq!(
            parse(
                "model_provider = \"openai\"\nopenai_base_url = \"http://127.0.0.1:3425/BACKEND-API/codex\"\n"
            ),
            None
        );
        // provider base_url 含 /backend-api → None。
        assert_eq!(
            parse(
                "model_provider = \"magpie\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/backend-api/codex\"\n"
            ),
            None
        );
        // 未指定 model_provider：取首个 provider，再回落 openai_base_url。
        assert_eq!(
            parse("[model_providers.magpie]\nbase_url = \" http://127.0.0.1:3425/v1 \"\nopenai_base_url = \"http://127.0.0.1:3425/backend-api/codex\"\n").as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        assert_eq!(
            parse("openai_base_url = \"https://gateway.example.test/v1\"\n").as_deref(),
            Some("https://gateway.example.test/v1")
        );
        assert_eq!(parse("model = \"m\"\n"), None);
        assert_eq!(
            parse("[model_providers.magpie]\nbase_url = \"   \"\n"),
            None
        );
    }

    #[test]
    fn read_provider_base_url_handles_files() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "codexs-provider-url-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        let path = dir.join("config.toml");
        std::fs::write(&path, "openai_base_url = \"http://127.0.0.1:3425/v1\"\n")
            .expect("应能写临时配置");
        assert_eq!(
            read_provider_base_url(&path).as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        std::fs::write(&path, "not = [toml").expect("应能写坏配置");
        assert_eq!(read_provider_base_url(&path), None);
        assert_eq!(read_provider_base_url(&dir.join("missing.toml")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
