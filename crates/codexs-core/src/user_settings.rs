//! 用户设置（`data/fake_user_settings.json`）：扁平键值对象。

use std::path::Path;

use serde_json::{Map, Value};

use crate::error::{CodexsError, Result};

#[derive(Debug, Clone, Default)]
pub struct UserSettings {
    map: Map<String, Value>,
}

impl UserSettings {
    pub fn load(path: &Path) -> Result<Self> {
        let text = CodexsError::read_to_string(path)?;
        let value: Value = serde_json::from_str(&text).map_err(|source| CodexsError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        let map = value
            .as_object()
            .cloned()
            .ok_or_else(|| CodexsError::Config(format!("{} 顶层不是 JSON 对象", path.display())))?;
        Ok(UserSettings { map })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut text = serde_json::to_string_pretty(&Value::Object(self.map.clone()))
            .map_err(|e| CodexsError::Message(format!("序列化用户设置失败：{e}")))?;
        text.push('\n');
        CodexsError::write_atomic(path, &text)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(key)
    }

    pub fn set(&mut self, key: impl Into<String>, value: Value) {
        self.map.insert(key.into(), value);
    }

    pub fn unset(&mut self, key: &str) -> bool {
        self.map.remove(key).is_some()
    }

    pub fn keys(&self) -> Vec<&str> {
        self.map.keys().map(String::as_str).collect()
    }

    pub fn as_map(&self) -> &Map<String, Value> {
        &self.map
    }
}

/// 命令行字符串 → JSON 值：`true`/`false` → bool，整数/小数 → number，
/// `[`/`{` 开头按 JSON 解析，其余按字符串。
pub fn parse_setting_value(raw: &str) -> Value {
    match raw {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        _ => {
            if let Ok(i) = raw.parse::<i64>() {
                return Value::from(i);
            }
            if let Ok(f) = raw.parse::<f64>() {
                return Value::from(f);
            }
            if raw.starts_with('[') || raw.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<Value>(raw) {
                    return v;
                }
            }
            Value::String(raw.to_string())
        }
    }
}
