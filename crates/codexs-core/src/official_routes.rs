//! 官方模式拦截开关（`<data.dir>/official_routes.json`）。
//!
//! 口径见 `docs/specs/dual-mode-routing.md` §4.1/§4.3：文件缺失 = 默认（`master = false`、
//! `unmodeled_passthrough = true`、12 项拦截全 `false`）；JSON 非法保留最近有效快照并报原因；
//! 未知键忽略；类型错误按该键默认值处理并报原因；`master` 是总闸。读取是纯函数、不缓存；
//! 需要「保留最近有效」的调用方把上一次有效快照传给 [`OfficialRoutes::load_with_last_valid`]。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 开关文件的固定 schema 值。
pub const OFFICIAL_ROUTES_SCHEMA: &str = "codexs.official_routes.v1";
/// 开关文件名（位于 `data.dir` 下）。
pub const OFFICIAL_ROUTES_FILE: &str = "official_routes.json";

/// 规格 §4.3 的 12 个拦截 id（顺序与表格一致，逐字一致）。
pub const INTERCEPT_IDS: [&str; 12] = [
    "skydive_realtime",
    "voice_realtime_connections",
    "voice_realtime_calls",
    "cua_realtime",
    "prediction",
    "dictation_stream",
    "dictation_stream_v2",
    "images_generations",
    "images_edits",
    "transcribe",
    "dictation_stream_connect_info",
    "skydive_feedback_complete",
];

/// `<data_dir>/official_routes.json`。
pub fn official_routes_path(data_dir: &Path) -> PathBuf {
    data_dir.join(OFFICIAL_ROUTES_FILE)
}

/// 拦截 id 是否在 §4.3 白名单内。
pub fn is_whitelisted_intercept(id: &str) -> bool {
    INTERCEPT_IDS.contains(&id)
}

/// 校验拦截 id：不在白名单返回带原因的 `Err`，供 server 记 `official_intercept_rejected`。
pub fn validate_intercept_id(id: &str) -> std::result::Result<(), String> {
    if is_whitelisted_intercept(id) {
        Ok(())
    } else {
        Err(format!("unknown_intercept_id: {id:?}"))
    }
}

/// `official_routes.json` 的有效快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficialRoutes {
    pub schema: String,
    /// 总闸：`false` 时所有 `intercepts[*]` 一律视为 `false`。
    pub master: bool,
    /// 未建模路由是否透传；`false` 时返回 404 `codexs.unmodeled_route`。
    pub unmodeled_passthrough: bool,
    /// 12 个拦截 id 的开关（默认全 `false`）。
    pub intercepts: BTreeMap<String, bool>,
}

impl Default for OfficialRoutes {
    fn default() -> Self {
        Self {
            schema: OFFICIAL_ROUTES_SCHEMA.to_string(),
            master: false,
            unmodeled_passthrough: true,
            intercepts: INTERCEPT_IDS
                .iter()
                .map(|id| ((*id).to_string(), false))
                .collect(),
        }
    }
}

/// 加载结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficialRoutesStatus {
    /// 文件缺失：`routes` 为默认值。
    Missing,
    /// 解析成功：`routes` 为本次快照；`reasons` 非空表示有类型错误按键默认值处理（应记
    /// `official_routes_invalid` 但仍应用该快照）。
    Loaded,
    /// JSON / schema / I/O 非法：`routes` 为传入的最近有效快照（无则默认值），`reasons` 非空。
    Invalid,
}

/// [`OfficialRoutes::load`] 的返回值：生效快照 + 状态 + 原因列表。
#[derive(Debug, Clone)]
pub struct OfficialRoutesLoad {
    pub routes: OfficialRoutes,
    pub status: OfficialRoutesStatus,
    pub reasons: Vec<String>,
}

impl OfficialRoutes {
    /// 从 `path` 加载；JSON 非法时 `routes` 回落默认值并在 `reasons` 报原因。
    pub fn load(path: &Path) -> OfficialRoutesLoad {
        Self::load_with_last_valid(path, None)
    }

    /// 从 `path` 加载；JSON / schema / I/O 非法时保留 `last_valid`（无则默认值）并在 `reasons` 报原因。
    pub fn load_with_last_valid(
        path: &Path,
        last_valid: Option<&OfficialRoutes>,
    ) -> OfficialRoutesLoad {
        let fallback = || last_valid.cloned().unwrap_or_default();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return OfficialRoutesLoad {
                    routes: OfficialRoutes::default(),
                    status: OfficialRoutesStatus::Missing,
                    reasons: Vec::new(),
                };
            }
            Err(error) => {
                return OfficialRoutesLoad {
                    routes: fallback(),
                    status: OfficialRoutesStatus::Invalid,
                    reasons: vec![format!("io: 读取 {} 失败：{error}", path.display())],
                };
            }
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(error) => {
                return OfficialRoutesLoad {
                    routes: fallback(),
                    status: OfficialRoutesStatus::Invalid,
                    reasons: vec![format!("parse: {error}")],
                };
            }
        };
        let Some(object) = value.as_object() else {
            return OfficialRoutesLoad {
                routes: fallback(),
                status: OfficialRoutesStatus::Invalid,
                reasons: vec!["parse: 顶层不是 JSON 对象".to_string()],
            };
        };
        let mut reasons: Vec<String> = Vec::new();
        let mut routes = OfficialRoutes::default();
        match object.get("schema") {
            None => {}
            Some(Value::String(schema)) if schema == OFFICIAL_ROUTES_SCHEMA => {}
            Some(Value::String(schema)) => {
                reasons.push(format!(
                    "schema: 期望 {OFFICIAL_ROUTES_SCHEMA}，实际 {schema:?}"
                ));
                return OfficialRoutesLoad {
                    routes: fallback(),
                    status: OfficialRoutesStatus::Invalid,
                    reasons,
                };
            }
            Some(other) => reasons.push(format!(
                "type: schema 期望 string，实际 {}",
                json_type(other)
            )),
        }
        match object.get("master") {
            None => {}
            Some(Value::Bool(value)) => routes.master = *value,
            Some(other) => {
                reasons.push(format!("type: master 期望 bool，实际 {}", json_type(other)))
            }
        }
        match object.get("unmodeled_passthrough") {
            None => {}
            Some(Value::Bool(value)) => routes.unmodeled_passthrough = *value,
            Some(other) => reasons.push(format!(
                "type: unmodeled_passthrough 期望 bool，实际 {}",
                json_type(other)
            )),
        }
        match object.get("intercepts") {
            None => {}
            Some(Value::Object(map)) => {
                for (key, value) in map {
                    if !is_whitelisted_intercept(key) {
                        reasons.push(format!("intercepts.{key}: unknown_id"));
                        continue;
                    }
                    match value {
                        Value::Bool(enabled) => {
                            routes.intercepts.insert(key.clone(), *enabled);
                        }
                        other => reasons.push(format!(
                            "type: intercepts.{key} 期望 bool，实际 {}",
                            json_type(other)
                        )),
                    }
                }
            }
            Some(other) => reasons.push(format!(
                "type: intercepts 期望 object，实际 {}",
                json_type(other)
            )),
        }
        OfficialRoutesLoad {
            routes,
            status: OfficialRoutesStatus::Loaded,
            reasons,
        }
    }

    /// 拦截是否生效：`master && intercepts[id]`（未列出的 id 为 `false`）。
    pub fn is_enabled(&self, id: &str) -> bool {
        self.master && self.intercepts.get(id).copied().unwrap_or(false)
    }

    /// 快照里出现的非白名单拦截 id（手工构造或未来文件扩展时用于校验/审计）。
    pub fn non_whitelisted_intercept_ids(&self) -> Vec<String> {
        self.intercepts
            .keys()
            .filter(|id| !is_whitelisted_intercept(id))
            .cloned()
            .collect()
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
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

    fn write_routes(dir: &TempDir, content: &str) -> PathBuf {
        let path = official_routes_path(dir.path());
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn intercept_ids_match_spec_order() {
        assert_eq!(
            INTERCEPT_IDS,
            [
                "skydive_realtime",
                "voice_realtime_connections",
                "voice_realtime_calls",
                "cua_realtime",
                "prediction",
                "dictation_stream",
                "dictation_stream_v2",
                "images_generations",
                "images_edits",
                "transcribe",
                "dictation_stream_connect_info",
                "skydive_feedback_complete",
            ]
        );
    }

    #[test]
    fn defaults_match_spec() {
        let routes = OfficialRoutes::default();
        assert_eq!(routes.schema, OFFICIAL_ROUTES_SCHEMA);
        assert!(!routes.master);
        assert!(routes.unmodeled_passthrough);
        assert_eq!(routes.intercepts.len(), INTERCEPT_IDS.len());
        for id in INTERCEPT_IDS {
            assert_eq!(routes.intercepts.get(id), Some(&false), "id={id}");
            assert!(!routes.is_enabled(id), "id={id}");
        }
    }

    #[test]
    fn missing_file_returns_defaults() {
        let dir = TempDir::new("missing");
        let loaded = OfficialRoutes::load(&official_routes_path(dir.path()));
        assert_eq!(loaded.status, OfficialRoutesStatus::Missing);
        assert!(loaded.reasons.is_empty());
        assert_eq!(loaded.routes, OfficialRoutes::default());
    }

    #[test]
    fn valid_file_loads_master_and_intercepts() {
        let dir = TempDir::new("valid");
        let path = write_routes(
            &dir,
            r#"{
                "schema": "codexs.official_routes.v1",
                "master": true,
                "unmodeled_passthrough": false,
                "intercepts": {
                    "skydive_realtime": true,
                    "prediction": false
                }
            }"#,
        );
        let loaded = OfficialRoutes::load(&path);
        assert_eq!(loaded.status, OfficialRoutesStatus::Loaded);
        assert!(loaded.reasons.is_empty(), "reasons={:?}", loaded.reasons);
        assert!(loaded.routes.master);
        assert!(!loaded.routes.unmodeled_passthrough);
        assert!(loaded.routes.is_enabled("skydive_realtime"));
        assert!(!loaded.routes.is_enabled("prediction"));
        assert!(!loaded.routes.is_enabled("dictation_stream"));
        assert!(!loaded.routes.is_enabled("not_a_real_id"));
    }

    #[test]
    fn master_is_a_global_gate() {
        let dir = TempDir::new("master");
        let path = write_routes(
            &dir,
            r#"{
                "schema": "codexs.official_routes.v1",
                "master": false,
                "unmodeled_passthrough": true,
                "intercepts": {
                    "skydive_realtime": true,
                    "prediction": true
                }
            }"#,
        );
        let loaded = OfficialRoutes::load(&path);
        assert!(!loaded.routes.is_enabled("skydive_realtime"));
        assert!(!loaded.routes.is_enabled("prediction"));
        assert!(!loaded.routes.is_enabled("images_generations"));

        let mut routes = loaded.routes.clone();
        routes.master = true;
        assert!(routes.is_enabled("skydive_realtime"));
        assert!(routes.is_enabled("prediction"));
        assert!(!routes.is_enabled("images_generations"));
    }

    #[test]
    fn unknown_top_keys_ignored_and_unknown_intercept_ids_reported() {
        let dir = TempDir::new("unknown");
        let path = write_routes(
            &dir,
            r#"{
                "schema": "codexs.official_routes.v1",
                "master": true,
                "unmodeled_passthrough": true,
                "bogus_top": 123,
                "intercepts": {
                    "prediction": true,
                    "bogus_id": true
                }
            }"#,
        );
        let loaded = OfficialRoutes::load(&path);
        assert_eq!(loaded.status, OfficialRoutesStatus::Loaded);
        let joined = loaded.reasons.join("\n");
        assert_eq!(loaded.reasons.len(), 1, "reasons={joined}");
        assert!(
            joined.contains("intercepts.bogus_id: unknown_id"),
            "reasons={joined}"
        );
        assert!(!joined.contains("bogus_top"), "顶层未知键应忽略：{joined}");
        assert!(loaded.routes.is_enabled("prediction"));
        assert!(!loaded.routes.intercepts.contains_key("bogus_id"));
        assert!(!loaded.routes.is_enabled("bogus_id"));
        assert!(loaded.routes.non_whitelisted_intercept_ids().is_empty());
    }

    #[test]
    fn multiple_unknown_intercept_ids_each_report_reason() {
        let dir = TempDir::new("unknown-multi");
        let path = write_routes(
            &dir,
            r#"{
                "schema": "codexs.official_routes.v1",
                "master": true,
                "intercepts": {
                    "bogus_a": true,
                    "cua_realtime": true,
                    "bogus_b": "yes"
                }
            }"#,
        );
        let loaded = OfficialRoutes::load(&path);
        assert_eq!(loaded.status, OfficialRoutesStatus::Loaded);
        assert!(loaded.routes.is_enabled("cua_realtime"));
        assert!(!loaded.routes.is_enabled("bogus_a"));
        let joined = loaded.reasons.join("\n");
        assert!(
            joined.contains("intercepts.bogus_a: unknown_id"),
            "{joined}"
        );
        assert!(
            joined.contains("intercepts.bogus_b: unknown_id"),
            "{joined}"
        );
        assert_eq!(loaded.reasons.len(), 2, "{joined}");
    }

    #[test]
    fn type_errors_fall_back_to_field_defaults_and_report_reasons() {
        let dir = TempDir::new("types");
        let path = write_routes(
            &dir,
            r#"{
                "schema": "codexs.official_routes.v1",
                "master": "yes",
                "unmodeled_passthrough": 1,
                "intercepts": {
                    "prediction": "true",
                    "cua_realtime": true
                }
            }"#,
        );
        let loaded = OfficialRoutes::load(&path);
        assert_eq!(loaded.status, OfficialRoutesStatus::Loaded);
        assert!(!loaded.routes.master, "master 类型错误应按默认 false");
        assert!(
            loaded.routes.unmodeled_passthrough,
            "unmodeled_passthrough 类型错误应按默认 true"
        );
        assert!(!loaded.routes.intercepts["prediction"]);
        assert!(loaded.routes.intercepts["cua_realtime"]);
        let joined = loaded.reasons.join("\n");
        assert!(joined.contains("master"), "reasons={joined}");
        assert!(joined.contains("unmodeled_passthrough"), "reasons={joined}");
        assert!(joined.contains("intercepts.prediction"), "reasons={joined}");
    }

    #[test]
    fn invalid_json_keeps_last_valid_snapshot() {
        let dir = TempDir::new("invalid-json");
        let path = write_routes(&dir, "{not json");
        let mut last = OfficialRoutes {
            master: true,
            unmodeled_passthrough: false,
            ..OfficialRoutes::default()
        };
        last.intercepts.insert("prediction".to_string(), true);

        let loaded = OfficialRoutes::load_with_last_valid(&path, Some(&last));
        assert_eq!(loaded.status, OfficialRoutesStatus::Invalid);
        assert_eq!(loaded.routes, last);
        assert!(loaded.reasons.iter().any(|r| r.contains("parse")));

        let no_last = OfficialRoutes::load(&path);
        assert_eq!(no_last.status, OfficialRoutesStatus::Invalid);
        assert_eq!(no_last.routes, OfficialRoutes::default());
        assert!(!no_last.reasons.is_empty());
    }

    #[test]
    fn schema_mismatch_is_invalid_and_keeps_last_valid() {
        let dir = TempDir::new("schema");
        let path = write_routes(
            &dir,
            r#"{"schema":"codexs.official_routes.v2","master":true}"#,
        );
        let last = OfficialRoutes {
            master: true,
            ..OfficialRoutes::default()
        };
        let loaded = OfficialRoutes::load_with_last_valid(&path, Some(&last));
        assert_eq!(loaded.status, OfficialRoutesStatus::Invalid);
        assert_eq!(loaded.routes, last);
        assert!(loaded.reasons.iter().any(|r| r.contains("schema")));
    }

    #[test]
    fn non_object_and_directory_paths_are_invalid() {
        let dir = TempDir::new("bad-shape");
        let path = write_routes(&dir, "[]");
        let loaded = OfficialRoutes::load(&path);
        assert_eq!(loaded.status, OfficialRoutesStatus::Invalid);
        assert_eq!(loaded.routes, OfficialRoutes::default());

        let as_dir = OfficialRoutes::load(dir.path());
        assert_eq!(as_dir.status, OfficialRoutesStatus::Invalid);
        assert!(as_dir.reasons.iter().any(|r| r.contains("io")));
    }

    #[test]
    fn whitelist_validation_and_helpers() {
        for id in INTERCEPT_IDS {
            assert!(is_whitelisted_intercept(id));
            assert!(validate_intercept_id(id).is_ok());
        }
        assert!(!is_whitelisted_intercept("bogus_id"));
        let err = validate_intercept_id("bogus_id").unwrap_err();
        assert!(err.contains("bogus_id"), "err={err}");

        let mut routes = OfficialRoutes::default();
        routes.intercepts.insert("bogus_id".to_string(), true);
        assert_eq!(
            routes.non_whitelisted_intercept_ids(),
            vec!["bogus_id".to_string()]
        );
    }
}
