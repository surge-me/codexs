//! 路由清单（`config/routes.toml`）：把「哪个请求由哪个 handler 应答」变成数据。
//!
//! 模式语法：
//! - 精确路径：`/backend-api/models`
//! - `{name}` 占位符：匹配恰好一个路径段（不含 `/`），如 `/backend-api/accounts/{account_id}/settings`
//! - 末尾 `*`：前缀匹配，如 `/backend-api/wham/analytics/*`
//!
//! `handler` 字段：`static` 表示直接回 `body` 指向的 JSON 文件；其它值为 Rust 侧注册的动态 handler 名。
//! 清单按文件顺序匹配，先到先得；因此更具体的模式必须写在更宽的模式前面。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CodexsError, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RouteManifest {
    #[serde(rename = "route", default)]
    pub routes: Vec<RouteDef>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteDef {
    /// 唯一路由 ID（日志、admin API、测试都用它）。
    pub id: String,
    /// 主机约束：`chatgpt.com` / `auth.openai.com` / `ab.chatgpt.com`；缺省 = 任意主机。
    #[serde(default)]
    pub host: Option<String>,
    /// HTTP 方法；`*` 表示任意方法。
    #[serde(default = "default_method")]
    pub method: String,
    /// 路径模式（见模块注释）。
    pub path: String,
    /// `static` 或动态 handler 名。
    pub handler: String,
    /// `static` handler 的响应体文件（相对 responses_dir）。
    #[serde(default)]
    pub body: Option<String>,
    /// 覆盖响应状态码（缺省 200）。
    #[serde(default)]
    pub status: Option<u16>,
    /// 说明（给人看）。
    #[serde(default)]
    pub description: Option<String>,
}

fn default_method() -> String {
    "GET".to_string()
}

#[derive(Debug, Clone)]
pub struct RouteMatch<'a> {
    pub route: &'a RouteDef,
    pub params: Vec<(String, String)>,
}

impl RouteManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let manifest: RouteManifest =
            toml::from_str(&text).map_err(|source| CodexsError::Toml {
                path: path.to_path_buf(),
                source,
            })?;
        manifest.validate(path)?;
        Ok(manifest)
    }

    pub fn validate(&self, path: &Path) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for (i, r) in self.routes.iter().enumerate() {
            if r.id.trim().is_empty() {
                return Err(CodexsError::Config(format!(
                    "路由清单 {} 第 {i} 条缺 id",
                    path.display()
                )));
            }
            if !seen.insert(r.id.clone()) {
                return Err(CodexsError::Config(format!(
                    "路由清单 {} 存在重复 id：{}",
                    path.display(),
                    r.id
                )));
            }
            if !r.path.starts_with('/') {
                return Err(CodexsError::Config(format!(
                    "路由 {} 的 path 必须以 / 开头：{}",
                    r.id, r.path
                )));
            }
            if r.handler == "static" && r.body.is_none() {
                return Err(CodexsError::Config(format!(
                    "路由 {} 是 static handler 但缺 body",
                    r.id
                )));
            }
        }
        Ok(())
    }
}

/// 在清单里找第一条匹配 `(host, method, path)` 的路由。
pub fn match_route<'a>(
    routes: &'a [RouteDef],
    host: &str,
    method: &str,
    path: &str,
) -> Option<RouteMatch<'a>> {
    for route in routes {
        if let Some(h) = &route.host
            && !h.eq_ignore_ascii_case(host)
        {
            continue;
        }
        if route.method != "*" && !route.method.eq_ignore_ascii_case(method) {
            continue;
        }
        if let Some(params) = pattern_matches(&route.path, path) {
            return Some(RouteMatch { route, params });
        }
    }
    None
}

/// 路径模式匹配；命中返回 `{name}` 参数表，未命中返回 `None`。
pub fn pattern_matches(pattern: &str, path: &str) -> Option<Vec<(String, String)>> {
    if let Some(prefix) = pattern.strip_suffix('*') {
        return path.starts_with(prefix).then(Vec::new);
    }
    let pat_segs: Vec<&str> = pattern.trim_start_matches('/').split('/').collect();
    let path_segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if pat_segs.len() != path_segs.len() {
        return None;
    }
    let mut params = Vec::new();
    for (p, s) in pat_segs.iter().zip(path_segs.iter()) {
        if let Some(name) = p.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
            if s.is_empty() {
                return None;
            }
            params.push((name.to_string(), (*s).to_string()));
        } else if p != s {
            return None;
        }
    }
    Some(params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("codexs-core-routes-{tag}-{pid}-{nanos}"));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn route(
        id: &str,
        host: Option<&str>,
        method: &str,
        path: &str,
        handler: &str,
        body: Option<&str>,
    ) -> RouteDef {
        RouteDef {
            id: id.to_string(),
            host: host.map(str::to_string),
            method: method.to_string(),
            path: path.to_string(),
            handler: handler.to_string(),
            body: body.map(str::to_string),
            status: None,
            description: None,
        }
    }

    fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn pattern_matches_exact_param_and_wildcard() {
        assert_eq!(
            pattern_matches("/backend-api/models", "/backend-api/models"),
            Some(vec![])
        );
        assert_eq!(
            pattern_matches("/backend-api/models", "/backend-api/other"),
            None
        );
        assert_eq!(
            pattern_matches(
                "/backend-api/accounts/{account_id}/settings",
                "/backend-api/accounts/acc-1/settings"
            ),
            Some(params(&[("account_id", "acc-1")]))
        );
        assert_eq!(
            pattern_matches("/a/{x}/b/{y}", "/a/1/b/2"),
            Some(params(&[("x", "1"), ("y", "2")]))
        );
        assert_eq!(
            pattern_matches(
                "/backend-api/wham/analytics/*",
                "/backend-api/wham/analytics/foo/bar"
            ),
            Some(vec![])
        );
        assert_eq!(
            pattern_matches(
                "/backend-api/wham/analytics/*",
                "/backend-api/wham/analytics/"
            ),
            Some(vec![])
        );
        assert_eq!(pattern_matches("/api/*", "/v2/x"), None);
        assert_eq!(pattern_matches("/api/*", "/api"), None);
    }

    #[test]
    fn pattern_matches_rejects_segment_mismatch_and_empty_segment() {
        assert_eq!(pattern_matches("/a/b", "/a/b/c"), None);
        assert_eq!(pattern_matches("/a/b/c", "/a/b"), None);
        assert_eq!(pattern_matches("/a/{x}", "/a"), None);
        assert_eq!(pattern_matches("/a/{x}", "/a/"), None);
        assert_eq!(pattern_matches("/a/{x}/b", "/a//b"), None);
        assert_eq!(pattern_matches("/a/{x}", "/a/x/"), None);
        assert_eq!(pattern_matches("/a/{x}", "/a/x/y"), None);
    }

    #[test]
    fn match_route_respects_host_and_method() {
        let routes = [
            route(
                "host-chatgpt",
                Some("chatgpt.com"),
                "GET",
                "/backend-api/models",
                "static",
                Some("models.json"),
            ),
            route("host-any", None, "POST", "/any", "static", Some("any.json")),
            route(
                "method-any",
                Some("ab.chatgpt.com"),
                "*",
                "/v1/initialize",
                "statsig_bootstrap",
                None,
            ),
        ];
        let m = match_route(&routes, "chatgpt.com", "GET", "/backend-api/models").unwrap();
        assert_eq!(m.route.id, "host-chatgpt");
        assert!(m.params.is_empty());
        assert!(match_route(&routes, "CHATGPT.COM", "get", "/backend-api/models").is_some());
        assert!(match_route(&routes, "ab.chatgpt.com", "GET", "/backend-api/models").is_none());
        assert!(match_route(&routes, "chatgpt.com", "POST", "/backend-api/models").is_none());

        let m = match_route(&routes, "auth.openai.com", "POST", "/any").unwrap();
        assert_eq!(m.route.id, "host-any");
        assert!(match_route(&routes, "auth.openai.com", "GET", "/any").is_none());

        let m = match_route(&routes, "ab.chatgpt.com", "DELETE", "/v1/initialize").unwrap();
        assert_eq!(m.route.id, "method-any");
        assert!(match_route(&routes, "ab.chatgpt.com", "GET", "/v1/other").is_none());
    }

    #[test]
    fn match_route_returns_first_match_in_order() {
        let specific_first = [
            route("param", None, "GET", "/api/{id}", "static", Some("a.json")),
            route("wild", None, "GET", "/api/*", "static", Some("b.json")),
        ];
        let m = match_route(&specific_first, "chatgpt.com", "GET", "/api/123").unwrap();
        assert_eq!(m.route.id, "param");
        assert_eq!(m.params, params(&[("id", "123")]));

        let wild_first = [
            route("wild", None, "GET", "/api/*", "static", Some("b.json")),
            route("param", None, "GET", "/api/{id}", "static", Some("a.json")),
        ];
        let m = match_route(&wild_first, "chatgpt.com", "GET", "/api/123").unwrap();
        assert_eq!(m.route.id, "wild");
        assert!(m.params.is_empty());
    }

    #[test]
    fn validate_rejects_duplicate_id_and_static_without_body() {
        let duplicate = RouteManifest {
            routes: vec![
                route("dup", None, "GET", "/a", "static", Some("a.json")),
                route("dup", None, "GET", "/b", "static", Some("b.json")),
            ],
        };
        let err = duplicate
            .validate(Path::new("config/routes.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("重复 id"), "unexpected message: {msg}");
        assert!(msg.contains("dup"), "unexpected message: {msg}");

        let no_body = RouteManifest {
            routes: vec![route("static-no-body", None, "GET", "/a", "static", None)],
        };
        let err = no_body
            .validate(Path::new("config/routes.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("static-no-body"), "unexpected message: {msg}");
        assert!(msg.contains("缺 body"), "unexpected message: {msg}");
    }

    #[test]
    fn validate_rejects_missing_id_and_bad_path() {
        let missing_id = RouteManifest {
            routes: vec![route("  ", None, "GET", "/a", "oauth_token", None)],
        };
        let err = missing_id
            .validate(Path::new("config/routes.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("缺 id"), "unexpected message: {msg}");

        let bad_path = RouteManifest {
            routes: vec![route(
                "bad-path",
                None,
                "GET",
                "no-slash",
                "oauth_token",
                None,
            )],
        };
        let err = bad_path
            .validate(Path::new("config/routes.toml"))
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Config(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("必须以 / 开头"), "unexpected message: {msg}");
    }

    #[test]
    fn load_manifest_from_toml() {
        let dir = TempDir::new("load");
        let file = dir.path().join("routes.toml");
        fs::write(
            &file,
            r#"
[[route]]
id = "models"
host = "chatgpt.com"
path = "/backend-api/models"
handler = "static"
body = "models.json"

[[route]]
id = "token"
method = "POST"
path = "/oauth/token"
handler = "oauth_token"
"#,
        )
        .unwrap();
        let manifest = RouteManifest::load(&file).unwrap();
        assert_eq!(manifest.routes.len(), 2);
        let models = &manifest.routes[0];
        assert_eq!(models.method, "GET");
        assert_eq!(models.host.as_deref(), Some("chatgpt.com"));
        assert_eq!(models.body.as_deref(), Some("models.json"));
        assert_eq!(models.status, None);
        let token = &manifest.routes[1];
        assert_eq!(token.method, "POST");
        assert_eq!(token.host, None);
        assert_eq!(token.body, None);
        let m = match_route(
            &manifest.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/models",
        )
        .unwrap();
        assert_eq!(m.route.id, "models");
    }

    #[test]
    fn tbo_by_thread_matches_before_tbo_param_routes() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
        let manifest = RouteManifest::load(&path).expect("config/routes.toml 应可加载");

        let m = match_route(
            &manifest.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/tbo/by-thread/abc",
        )
        .expect("tbo_by_thread 应匹配");
        assert_eq!(m.route.id, "tbo_by_thread");
        assert_ne!(m.route.id, "tbo_computers");
        assert_ne!(m.route.id, "tbo_onboarding_connections");
        assert_eq!(m.params, params(&[("thread_id", "abc")]));
        assert_eq!(m.route.handler, "static");
        assert_eq!(m.route.body.as_deref(), Some("tbo_by_thread.json"));
        assert_eq!(m.route.status, Some(404));

        let m = match_route(
            &manifest.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/tbo/x1/computers",
        )
        .expect("tbo_computers 应匹配");
        assert_eq!(m.route.id, "tbo_computers");
        assert_eq!(m.params, params(&[("tbo_id", "x1")]));

        let m = match_route(
            &manifest.routes,
            "chatgpt.com",
            "GET",
            "/backend-api/tbo/onboarding/connections",
        )
        .expect("tbo_onboarding_connections 应匹配");
        assert_eq!(m.route.id, "tbo_onboarding_connections");
    }

    #[test]
    fn favicon_ico_is_modeled_static_404_on_chatgpt_host() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/routes.toml");
        let manifest = RouteManifest::load(&path).expect("config/routes.toml 应可加载");

        let m = match_route(&manifest.routes, "chatgpt.com", "GET", "/favicon.ico")
            .expect("favicon_ico 应匹配");
        assert_eq!(m.route.id, "favicon_ico");
        assert_eq!(m.route.handler, "static");
        assert_eq!(m.route.body.as_deref(), Some("favicon_ico.json"));
        assert_eq!(m.route.status, Some(404));

        assert!(
            match_route(&manifest.routes, "ab.chatgpt.com", "GET", "/favicon.ico").is_none(),
            "favicon_ico 只匹配 chatgpt.com host"
        );
    }
}
