//! Statsig 快照（`data/ab_initialize.json`）的读写。
//!
//! 快照顶层含 `feature_gates` / `dynamic_configs` / `layer_configs` / `param_stores` 等；
//! `feature_gates` 是以十进制字符串 ID 为键的对象，单条 gate 形如
//! `{"name":"1240807495","rule_id":"default","value":true,"version":68,...}`。
//!
//! 名字 → ID 的映射是 Java `String.hashCode`（`h = 31*h + c`，32 位截断）：
//! `hashCode("codex-app-skydive") = 1240807495`（实测核对，见 `docs/specs/statsig-snapshot-inventory.md`）。

use std::path::Path;

use serde_json::Value;

use crate::error::{CodexsError, Result};

/// Java `String.hashCode`：`h = h.wrapping_mul(31).wrapping_add(c)`（按 UTF-16 码元）。
pub fn gate_id_for_name(name: &str) -> String {
    let mut h: i32 = 0;
    for unit in name.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    (h as u32).to_string()
}

/// 具名配置（`dynamic_configs` / `layer_configs`）所在的顶层容器。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigContainer {
    Dynamic,
    Layer,
}

impl ConfigContainer {
    /// 容器在快照顶层的键名。
    pub fn key(self) -> &'static str {
        match self {
            ConfigContainer::Dynamic => "dynamic_configs",
            ConfigContainer::Layer => "layer_configs",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateInfo {
    pub id: String,
    pub value: bool,
}

#[derive(Debug, Clone)]
pub struct StatsigSnapshot {
    doc: Value,
}

impl StatsigSnapshot {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let doc: Value = serde_json::from_str(&text).map_err(|source| CodexsError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        let snap = StatsigSnapshot { doc };
        snap.check_shape(path)?;
        Ok(snap)
    }

    fn check_shape(&self, path: &Path) -> Result<()> {
        let gates = self.doc.get("feature_gates").ok_or_else(|| {
            CodexsError::SnapshotShape(format!("{} 缺 feature_gates", path.display()))
        })?;
        if !gates.is_object() {
            return Err(CodexsError::SnapshotShape(format!(
                "{} 的 feature_gates 不是对象",
                path.display()
            )));
        }
        Ok(())
    }

    pub fn gate_count(&self) -> usize {
        self.doc
            .get("feature_gates")
            .and_then(Value::as_object)
            .map_or(0, serde_json::Map::len)
    }

    /// 把用户给的键（数字 ID 或 gate 名）解析为 ID。
    pub fn resolve_id(&self, key: &str) -> String {
        let k = key.trim();
        let gates = self.doc.get("feature_gates").and_then(Value::as_object);
        if let Some(g) = gates {
            if g.contains_key(k) {
                return k.to_string();
            }
        }
        gate_id_for_name(k)
    }

    pub fn gate(&self, key: &str) -> Result<GateInfo> {
        let id = self.resolve_id(key);
        let g = self
            .doc
            .get("feature_gates")
            .and_then(Value::as_object)
            .and_then(|m| m.get(&id))
            .ok_or_else(|| CodexsError::GateNotFound(key.to_string()))?;
        let value = g
            .get("value")
            .and_then(Value::as_bool)
            .ok_or_else(|| CodexsError::SnapshotShape(format!("gate {id} 的 value 不是 bool")))?;
        Ok(GateInfo { id, value })
    }

    /// 改一条 gate 的 `value`（只允许 bool）；返回改后的信息。
    pub fn set_gate(&mut self, key: &str, value: bool) -> Result<GateInfo> {
        let id = self.resolve_id(key);
        let gates = self
            .doc
            .get_mut("feature_gates")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| CodexsError::SnapshotShape("缺 feature_gates".into()))?;
        let g = gates
            .get_mut(&id)
            .ok_or_else(|| CodexsError::GateNotFound(key.to_string()))?;
        let slot = g
            .get_mut("value")
            .ok_or_else(|| CodexsError::SnapshotShape(format!("gate {id} 缺 value")))?;
        if !slot.is_boolean() {
            return Err(CodexsError::SnapshotShape(format!(
                "gate {id} 的 value 不是 bool"
            )));
        }
        *slot = Value::Bool(value);
        Ok(GateInfo { id, value })
    }

    /// 把具名配置的键（数字 ID 或名称）解析为 ID：先查容器键，未命中再按名称哈希。
    fn resolve_config_id(&self, container: ConfigContainer, key: &str) -> String {
        let k = key.trim();
        let hit = self
            .doc
            .get(container.key())
            .and_then(Value::as_object)
            .is_some_and(|entries| entries.contains_key(k));
        if hit {
            return k.to_string();
        }
        gate_id_for_name(k)
    }

    /// 读具名配置 `value.<param>` 的布尔值。
    pub fn config_bool(&self, container: ConfigContainer, key: &str, param: &str) -> Result<bool> {
        let id = self.resolve_config_id(container, key);
        let entries = self
            .doc
            .get(container.key())
            .and_then(Value::as_object)
            .ok_or_else(|| CodexsError::SnapshotShape(format!("缺 {}", container.key())))?;
        let entry = entries
            .get(&id)
            .ok_or_else(|| CodexsError::GateNotFound(key.to_string()))?;
        let value = entry.get("value").ok_or_else(|| {
            CodexsError::SnapshotShape(format!("{} {id} 缺 value（参数 {param}）", container.key()))
        })?;
        let params = value.as_object().ok_or_else(|| {
            CodexsError::SnapshotShape(format!(
                "{} {id} 的 value 不是对象（参数 {param}）",
                container.key()
            ))
        })?;
        let slot = params.get(param).ok_or_else(|| {
            CodexsError::SnapshotShape(format!("{} {id} 缺参数 {param}", container.key()))
        })?;
        slot.as_bool().ok_or_else(|| {
            CodexsError::SnapshotShape(format!("{} {id} 的参数 {param} 不是 bool", container.key()))
        })
    }

    /// 改具名配置 `value.<param>` 的布尔值（只改已存在的布尔参数，不新建键）。
    pub fn set_config_bool(
        &mut self,
        container: ConfigContainer,
        key: &str,
        param: &str,
        value: bool,
    ) -> Result<()> {
        let id = self.resolve_config_id(container, key);
        let entries = self
            .doc
            .get_mut(container.key())
            .and_then(Value::as_object_mut)
            .ok_or_else(|| CodexsError::SnapshotShape(format!("缺 {}", container.key())))?;
        let entry = entries
            .get_mut(&id)
            .ok_or_else(|| CodexsError::GateNotFound(key.to_string()))?;
        let params = entry
            .get_mut("value")
            .ok_or_else(|| {
                CodexsError::SnapshotShape(format!(
                    "{} {id} 缺 value（参数 {param}）",
                    container.key()
                ))
            })?
            .as_object_mut()
            .ok_or_else(|| {
                CodexsError::SnapshotShape(format!(
                    "{} {id} 的 value 不是对象（参数 {param}）",
                    container.key()
                ))
            })?;
        let slot = params.get_mut(param).ok_or_else(|| {
            CodexsError::SnapshotShape(format!("{} {id} 缺参数 {param}", container.key()))
        })?;
        if !slot.is_boolean() {
            return Err(CodexsError::SnapshotShape(format!(
                "{} {id} 的参数 {param} 不是 bool",
                container.key()
            )));
        }
        *slot = Value::Bool(value);
        Ok(())
    }

    /// 按子串检索 gate ID（不区分大小写），最多返回 `limit` 条。
    pub fn search(&self, needle: &str, limit: usize) -> Vec<GateInfo> {
        let needle = needle.to_ascii_lowercase();
        let mut out = Vec::new();
        if let Some(gates) = self.doc.get("feature_gates").and_then(Value::as_object) {
            for (id, g) in gates {
                if !needle.is_empty() && !id.to_ascii_lowercase().contains(&needle) {
                    continue;
                }
                if let Some(v) = g.get("value").and_then(Value::as_bool) {
                    out.push(GateInfo {
                        id: id.clone(),
                        value: v,
                    });
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    }

    /// 全量 gate（按 ID 排序）。
    pub fn all_gates(&self) -> Vec<GateInfo> {
        let mut out = self.search("", usize::MAX);
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = serde_json::to_string(&self.doc)
            .map_err(|e| CodexsError::Message(format!("序列化快照失败：{e}")))?;
        CodexsError::write_atomic(path, &text)
    }

    pub fn raw(&self) -> &Value {
        &self.doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
            let dir = std::env::temp_dir().join(format!("codexs-core-statsig-{tag}-{pid}-{nanos}"));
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

    const SAMPLE: &str = r#"{
  "feature_gates": {
    "1240807495": {"name": "1240807495", "rule_id": "default", "version": 68, "value": true},
    "2161857173": {"name": "2161857173", "rule_id": "disabled", "version": 3, "value": false},
    "999": {"name": "999", "value": true},
    "CodexFlag": {"name": "CodexFlag", "value": false},
    "111": {"name": "111"},
    "222": {"name": "222", "value": "yes"}
  },
  "dynamic_configs": {"config_a": {"value": {}}}
}"#;

    fn write_snapshot(dir: &TempDir, text: &str) -> PathBuf {
        let path = dir.path().join("ab_initialize.json");
        fs::write(&path, text).unwrap();
        path
    }

    fn load_sample(tag: &str) -> (TempDir, StatsigSnapshot) {
        let dir = TempDir::new(tag);
        let path = write_snapshot(&dir, SAMPLE);
        let snap = StatsigSnapshot::load(&path).unwrap();
        (dir, snap)
    }

    #[test]
    fn gate_id_for_name_matches_java_hash_code() {
        assert_eq!(gate_id_for_name("codex-app-skydive"), "1240807495");
        assert_eq!(gate_id_for_name("skydive"), "2161857173");
        assert_eq!(gate_id_for_name("hello"), "99162322");
        assert_eq!(gate_id_for_name(""), "0");
        // 负数哈希按 u32 输出：Java Integer.MIN_VALUE 打印为 2147483648。
        assert_eq!(gate_id_for_name("polygenelubricants"), "2147483648");
        // 对照 docs/specs/statsig-snapshot-inventory.md §3.2 的实测向量。
        assert_eq!(
            gate_id_for_name("codex_rollout_multi_agent_mode"),
            "1186680773"
        );
        assert_eq!(gate_id_for_name("codex-app-daybreak-access"), "2334492480");
        assert_eq!(
            gate_id_for_name("codex-app-thread-timeline-history"),
            "1079089693"
        );
        assert_eq!(
            gate_id_for_name("codex-app-permission-refresh"),
            "4226282475"
        );
        assert_eq!(gate_id_for_name("codex_unified_projects"), "2880010779");
        assert_eq!(
            gate_id_for_name("codex_rollout_desktop_global_state_sqlite"),
            "3852262993"
        );
    }

    #[test]
    fn load_and_gate_lookup() {
        let (_dir, snap) = load_sample("lookup");
        assert_eq!(snap.gate_count(), 6);
        assert_eq!(
            snap.gate("codex-app-skydive").unwrap(),
            GateInfo {
                id: "1240807495".to_string(),
                value: true,
            }
        );
        let by_name = snap.gate("skydive").unwrap();
        assert_eq!(by_name.id, "2161857173");
        assert!(!by_name.value);
        assert_eq!(
            snap.gate(" 999 ").unwrap(),
            GateInfo {
                id: "999".to_string(),
                value: true,
            }
        );
        assert_eq!(
            snap.raw()["dynamic_configs"]["config_a"]["value"],
            json!({})
        );
    }

    #[test]
    fn resolve_id_prefers_existing_id() {
        let (_dir, snap) = load_sample("resolve");
        assert_eq!(gate_id_for_name("999"), "56601");
        assert_eq!(snap.resolve_id("999"), "999");
        assert_eq!(snap.resolve_id(" 999 "), "999");
        assert_eq!(snap.resolve_id("1240807495"), "1240807495");
        assert_eq!(snap.resolve_id("codex-app-skydive"), "1240807495");
        assert_eq!(snap.resolve_id("skydive"), "2161857173");
        assert_eq!(snap.resolve_id("nope"), gate_id_for_name("nope"));
    }

    #[test]
    fn gate_errors_for_missing_and_bad_shape() {
        let (_dir, snap) = load_sample("gate-errors");
        let err = snap.gate("does-not-exist").unwrap_err();
        assert!(
            matches!(err, CodexsError::GateNotFound(ref key) if key == "does-not-exist"),
            "unexpected error: {err}"
        );

        for key in ["111", "222"] {
            let err = snap.gate(key).unwrap_err();
            let msg = err.to_string();
            assert!(
                matches!(err, CodexsError::SnapshotShape(_)),
                "unexpected error: {msg}"
            );
            assert!(msg.contains(key), "unexpected message: {msg}");
            assert!(msg.contains("不是 bool"), "unexpected message: {msg}");
        }
    }

    #[test]
    fn set_gate_updates_value_and_validates() {
        let (_dir, mut snap) = load_sample("set");
        let info = snap.set_gate("skydive", true).unwrap();
        assert_eq!(
            info,
            GateInfo {
                id: "2161857173".to_string(),
                value: true,
            }
        );
        assert!(snap.gate("skydive").unwrap().value);
        assert_eq!(
            snap.raw()["feature_gates"]["2161857173"]["value"],
            json!(true)
        );

        let info = snap.set_gate("1240807495", false).unwrap();
        assert_eq!(
            info,
            GateInfo {
                id: "1240807495".to_string(),
                value: false,
            }
        );
        assert!(!snap.gate("codex-app-skydive").unwrap().value);

        let err = snap.set_gate("does-not-exist", true).unwrap_err();
        assert!(
            matches!(err, CodexsError::GateNotFound(ref key) if key == "does-not-exist"),
            "unexpected error: {err}"
        );

        let err = snap.set_gate("222", true).unwrap_err();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {err}"
        );

        let err = snap.set_gate("111", true).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("缺 value"), "unexpected message: {msg}");
    }

    #[test]
    fn search_and_all_gates() {
        let (_dir, snap) = load_sample("search");
        assert_eq!(
            snap.search("1240", 10),
            vec![GateInfo {
                id: "1240807495".to_string(),
                value: true,
            }]
        );
        assert_eq!(
            snap.search("codexflag", 10),
            vec![GateInfo {
                id: "CodexFlag".to_string(),
                value: false,
            }]
        );
        assert!(snap.search("zzz", 10).is_empty());

        let all = snap.all_gates();
        assert_eq!(
            all,
            vec![
                GateInfo {
                    id: "1240807495".to_string(),
                    value: true,
                },
                GateInfo {
                    id: "2161857173".to_string(),
                    value: false,
                },
                GateInfo {
                    id: "999".to_string(),
                    value: true,
                },
                GateInfo {
                    id: "CodexFlag".to_string(),
                    value: false,
                },
            ]
        );
        assert_eq!(snap.search("", 2), vec![all[0].clone(), all[1].clone()]);
    }

    #[test]
    fn save_roundtrip_preserves_document() {
        let dir = TempDir::new("save");
        let path = write_snapshot(&dir, SAMPLE);
        let mut snap = StatsigSnapshot::load(&path).unwrap();
        snap.set_gate("skydive", true).unwrap();

        let out = dir.path().join("out").join("ab_initialize.json");
        snap.save(&out).unwrap();
        let reloaded = StatsigSnapshot::load(&out).unwrap();
        assert_eq!(reloaded.gate_count(), 6);
        assert_eq!(reloaded.raw(), snap.raw());
        assert!(reloaded.gate("skydive").unwrap().value);
        assert_eq!(
            reloaded.gate("codex-app-skydive").unwrap(),
            GateInfo {
                id: "1240807495".to_string(),
                value: true,
            }
        );
        assert_eq!(
            reloaded.raw()["dynamic_configs"]["config_a"]["value"],
            json!({})
        );
    }

    #[test]
    fn load_rejects_bad_shape_and_json() {
        let dir = TempDir::new("shape");
        let missing = write_snapshot(&dir, r#"{"dynamic_configs": {}}"#);
        let err = StatsigSnapshot::load(&missing).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("feature_gates"), "unexpected message: {msg}");

        let not_object = write_snapshot(&dir, r#"{"feature_gates": []}"#);
        let err = StatsigSnapshot::load(&not_object).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("不是对象"), "unexpected message: {msg}");

        let bad_json = write_snapshot(&dir, "{");
        let err = StatsigSnapshot::load(&bad_json).unwrap_err();
        assert!(
            matches!(err, CodexsError::Json { .. }),
            "unexpected error: {err}"
        );

        let odd = write_snapshot(&dir, r#"{"feature_gates": {"1": true}}"#);
        let snap = StatsigSnapshot::load(&odd).unwrap();
        let err = snap.gate("1").unwrap_err();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {err}"
        );
    }

    fn config_sample() -> String {
        let dc_id = gate_id_for_name("codex-app-realtime-conversation-prompt");
        let lc_id = gate_id_for_name("codex_feature_overrides_exp_layer");
        format!(
            r#"{{
  "feature_gates": {{}},
  "dynamic_configs": {{
    "{dc_id}": {{
      "name": "{dc_id}",
      "rule_id": "default",
      "version": 1,
      "value": {{
        "memory_enabled": false,
        "aeon_voice_enabled": true,
        "prompt": "hello",
        "nested": {{"x": 1}}
      }}
    }}
  }},
  "layer_configs": {{
    "{lc_id}": {{
      "name": "{lc_id}",
      "rule_id": "default",
      "version": 1,
      "value": {{
        "memories": true,
        "codex_dream_memory": false,
        "feature_overrides": ["a"],
        "count": 3
      }}
    }}
  }}
}}"#
        )
    }

    fn load_config_sample(tag: &str) -> (TempDir, StatsigSnapshot) {
        let dir = TempDir::new(tag);
        let path = write_snapshot(&dir, &config_sample());
        let snap = StatsigSnapshot::load(&path).unwrap();
        (dir, snap)
    }

    #[test]
    fn config_container_key_maps_to_snapshot_field() {
        assert_eq!(ConfigContainer::Dynamic.key(), "dynamic_configs");
        assert_eq!(ConfigContainer::Layer.key(), "layer_configs");
    }

    fn assert_shape_contains(err: CodexsError, needles: &[&str]) {
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::SnapshotShape(_)),
            "unexpected error: {msg}"
        );
        for needle in needles {
            assert!(msg.contains(needle), "unexpected message: {msg}");
        }
    }

    #[test]
    fn config_bool_reads_by_name_and_numeric_id() {
        let (_dir, snap) = load_config_sample("config-read");
        let dc_id = gate_id_for_name("codex-app-realtime-conversation-prompt");
        let lc_id = gate_id_for_name("codex_feature_overrides_exp_layer");
        for key in ["codex-app-realtime-conversation-prompt", dc_id.as_str()] {
            let read = |p| snap.config_bool(ConfigContainer::Dynamic, key, p).unwrap();
            assert!(!read("memory_enabled"), "key={key}");
            assert!(read("aeon_voice_enabled"), "key={key}");
        }
        for key in ["codex_feature_overrides_exp_layer", lc_id.as_str()] {
            let read = |p| snap.config_bool(ConfigContainer::Layer, key, p).unwrap();
            assert!(read("memories"), "key={key}");
            assert!(!read("codex_dream_memory"), "key={key}");
        }
    }

    #[test]
    fn set_config_bool_updates_only_target_param() {
        let (_dir, mut snap) = load_config_sample("config-set");
        let dc_id = gate_id_for_name("codex-app-realtime-conversation-prompt");
        let lc_id = gate_id_for_name("codex_feature_overrides_exp_layer");
        let layer_before = snap.raw()["layer_configs"].clone();

        snap.set_config_bool(
            ConfigContainer::Dynamic,
            "codex-app-realtime-conversation-prompt",
            "memory_enabled",
            true,
        )
        .unwrap();
        assert!(
            snap.config_bool(ConfigContainer::Dynamic, &dc_id, "memory_enabled")
                .unwrap()
        );
        let value = &snap.raw()["dynamic_configs"][&dc_id]["value"];
        assert_eq!(value["memory_enabled"], json!(true));
        assert_eq!(value["aeon_voice_enabled"], json!(true));
        assert_eq!(value["prompt"], json!("hello"));
        assert_eq!(value["nested"], json!({"x": 1}));
        assert_eq!(snap.raw()["layer_configs"], layer_before);

        let dynamic_before = snap.raw()["dynamic_configs"].clone();
        snap.set_config_bool(ConfigContainer::Layer, &lc_id, "memories", false)
            .unwrap();
        assert!(
            !snap
                .config_bool(ConfigContainer::Layer, &lc_id, "memories")
                .unwrap()
        );
        let value = &snap.raw()["layer_configs"][&lc_id]["value"];
        assert_eq!(value["memories"], json!(false));
        assert_eq!(value["codex_dream_memory"], json!(false));
        assert_eq!(value["feature_overrides"], json!(["a"]));
        assert_eq!(value["count"], json!(3));
        assert_eq!(snap.raw()["dynamic_configs"], dynamic_before);

        // 只改已存在的布尔参数：未知参数报错且不新建键。
        let before = snap.raw().clone();
        let err = snap
            .set_config_bool(ConfigContainer::Dynamic, &dc_id, "no_such_param", true)
            .unwrap_err();
        assert_shape_contains(err, &[&dc_id, "no_such_param"]);
        assert_eq!(snap.raw(), &before);
    }

    #[test]
    fn config_errors_include_key_id_and_param() {
        let dc_id = gate_id_for_name("codex-app-realtime-conversation-prompt");
        let lc_id = gate_id_for_name("codex_feature_overrides_exp_layer");
        let (_dir, mut snap) = load_config_sample("config-errors");

        // 缺条目：GateNotFound 带原始键。
        for key in ["does-not-exist", "  does-not-exist  "] {
            let err = snap
                .config_bool(ConfigContainer::Dynamic, key, "memory_enabled")
                .unwrap_err();
            assert!(
                matches!(err, CodexsError::GateNotFound(ref k) if k == key),
                "unexpected error: {err}"
            );
            let err = snap
                .set_config_bool(ConfigContainer::Layer, key, "memories", true)
                .unwrap_err();
            assert!(
                matches!(err, CodexsError::GateNotFound(ref k) if k == key),
                "unexpected error: {err}"
            );
        }

        // 缺参数：文案含解析后的 id 与参数名。
        let err = snap
            .config_bool(
                ConfigContainer::Dynamic,
                "codex-app-realtime-conversation-prompt",
                "missing_param",
            )
            .unwrap_err();
        assert_shape_contains(err, &[&dc_id, "missing_param"]);
        let err = snap
            .set_config_bool(ConfigContainer::Layer, &lc_id, "missing_param", true)
            .unwrap_err();
        assert_shape_contains(err, &[&lc_id, "missing_param"]);

        // 非布尔参数：文案含 id、参数名与“不是 bool”；写接口不改动原值。
        let err = snap
            .config_bool(ConfigContainer::Dynamic, &dc_id, "prompt")
            .unwrap_err();
        assert_shape_contains(err, &[&dc_id, "prompt", "不是 bool"]);

        let before = snap.raw().clone();
        let err = snap
            .set_config_bool(ConfigContainer::Layer, &lc_id, "count", true)
            .unwrap_err();
        assert_shape_contains(err, &[&lc_id, "count", "不是 bool"]);
        assert_eq!(snap.raw(), &before);

        // 缺 value / value 非对象：文案含 id 与参数名。
        let dir = TempDir::new("config-bad-value");
        let no_value_id = gate_id_for_name("config-no-value");
        let bad_value_id = gate_id_for_name("config-bad-value");
        let text = format!(
            r#"{{"feature_gates":{{}},"dynamic_configs":{{"{no_value_id}":{{"name":"{no_value_id}"}},"{bad_value_id}":{{"name":"{bad_value_id}","value":"oops"}}}}}}"#
        );
        let path = write_snapshot(&dir, &text);
        let mut snap = StatsigSnapshot::load(&path).unwrap();
        for (key, id) in [
            ("config-no-value", no_value_id.as_str()),
            ("config-bad-value", bad_value_id.as_str()),
        ] {
            let err = snap
                .config_bool(ConfigContainer::Dynamic, key, "flag")
                .unwrap_err();
            assert_shape_contains(err, &[id, "flag"]);
            let err = snap
                .set_config_bool(ConfigContainer::Dynamic, key, "flag", true)
                .unwrap_err();
            assert_shape_contains(err, &[id, "flag"]);
        }
    }

    #[test]
    fn config_missing_container_returns_snapshot_shape() {
        let (_dir, mut snap) = load_sample("config-missing-container");
        let err = snap
            .config_bool(ConfigContainer::Layer, "anything", "enabled")
            .unwrap_err();
        assert_shape_contains(err, &["layer_configs"]);
        let err = snap
            .set_config_bool(ConfigContainer::Layer, "anything", "enabled", true)
            .unwrap_err();
        assert_shape_contains(err, &["layer_configs"]);
    }
}
