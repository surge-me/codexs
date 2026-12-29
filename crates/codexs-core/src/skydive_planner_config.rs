//! Skydive 策略规划（planner）配置：`skydive.planner` 块（照 freefall `config.rs:68-160`）。
//!
//! 字段对齐 freefall，默认值按本机环境适配：`enabled`（默认 false）、`mode`（`step`|`continuous`，默认 `step`）、
//! `tools`（`limited`|`full`，默认 `full`）、`model`（默认空 = 跟随本机 Codex 配置；Limited 空回落 `gpt-6.3-astra`）、
//! `interval_seconds`（默认 15，5..=3600）、`review_on_report`（默认 true）、
//! `reasoning_effort`（默认 `low`）、`service_tier`（默认空）、`instructions`（默认空）、`brief`（默认空）。
//!
//! 兼容旧自创配置：`enabled` 缺失且 `mode` 为 `on`/`off` 时 `enabled = (mode == "on")`、`mode` 取默认 `step`；
//! 旧 `base_url`/`api_key` 不读（写回时也不覆盖，作为未知嵌套键保留）。

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// planner 运行模式：`step`（逐步，默认）| `continuous`（连续）。
pub const PLANNER_MODES: [&str; 2] = ["step", "continuous"];
/// planner 工具集：`limited` | `full`（默认 `full`）。
pub const PLANNER_TOOLS: [&str; 2] = ["limited", "full"];
/// planner 默认工具集：本机 app-server（走 Codex 配置与网关）。
pub const PLANNER_DEFAULT_TOOLS: &str = "full";
/// planner 周期 review 间隔（秒）下限。
pub const PLANNER_INTERVAL_MIN: u64 = 5;
/// planner 周期 review 间隔（秒）上限。
pub const PLANNER_INTERVAL_MAX: u64 = 3600;
/// planner 默认模型（仅 Limited 且模型留空时回落；Full 留空跟随本机 Codex 配置）。
pub const PLANNER_DEFAULT_MODEL: &str = "gpt-6.3-astra";
/// planner 默认思考强度。
pub const PLANNER_DEFAULT_EFFORT: &str = "low";
/// 旧自创配置的开启值（仅作旧值兼容，不参与新配置枚举）。
pub const PLANNER_ON: &str = "on";
/// 旧自创配置的关闭值（仅作旧值兼容，不参与新配置枚举）。
pub const PLANNER_OFF: &str = "off";

/// planner 指令与简报的最大字符数。
const PLANNER_TEXT_MAX_CHARS: usize = 2000;
/// planner 模型名最大字节数（同 freefall `model.len() <= 128`）。
const PLANNER_MODEL_MAX_LEN: usize = 128;
/// 标识符（`reasoning_effort`/`service_tier`）最大长度。
const PLANNER_IDENTIFIER_MAX_LEN: usize = 32;

/// 策略规划（planner）配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlannerConfig {
    pub enabled: bool,
    pub mode: String,
    pub tools: String,
    pub model: String,
    pub interval_seconds: u64,
    pub review_on_report: bool,
    pub reasoning_effort: String,
    /// `fast`（请求时发 `priority`）或其它 Codex service tier；空 = 默认。
    pub service_tier: String,
    pub instructions: String,
    pub brief: String,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: PLANNER_MODES[0].to_string(),
            tools: PLANNER_DEFAULT_TOOLS.to_string(),
            model: String::new(),
            interval_seconds: 15,
            review_on_report: true,
            reasoning_effort: PLANNER_DEFAULT_EFFORT.to_string(),
            service_tier: String::new(),
            instructions: String::new(),
            brief: String::new(),
        }
    }
}

fn str_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

fn is_legacy_mode(mode: &str) -> bool {
    let mode = mode.trim();
    mode.eq_ignore_ascii_case(PLANNER_ON) || mode.eq_ignore_ascii_case(PLANNER_OFF)
}

fn is_identifier(value: &str) -> bool {
    (1..=PLANNER_IDENTIFIER_MAX_LEN).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn is_valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= PLANNER_MODEL_MAX_LEN
        && !model.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// 纯函数：由 `CODEX_HOME` 与家目录推导 Codex `config.toml` 路径（便于单测注入）。
fn codex_config_path_from(codex_home: Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    let home = codex_home
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(|| home.map(|home| home.join(".codex")))?;
    Some(home.join("config.toml"))
}

fn codex_config_path() -> Option<PathBuf> {
    codex_config_path_from(std::env::var_os("CODEX_HOME"), crate::paths::home_dir())
}

fn read_codex_model(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let doc: toml::Value = toml::from_str(&text).ok()?;
    let model = doc.get("model")?.as_str()?.trim();
    (!model.is_empty()).then(|| model.to_string())
}

impl PlannerConfig {
    /// 从 `planner` 对象宽松读取（类型不符回落默认值，未知键忽略，旧 `base_url`/`api_key` 不读）。
    pub fn from_map(map: &Map<String, Value>) -> Self {
        let defaults = Self::default();
        let enabled_present = map.contains_key("enabled");
        let mut enabled = map
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(defaults.enabled);
        let mut mode = str_field(map, "mode").unwrap_or_else(|| defaults.mode.clone());
        // 旧自创配置兼容：enabled 缺失且 mode 为 on/off → enabled=(mode=="on")，mode 取默认 step。
        if !enabled_present && is_legacy_mode(&mode) {
            enabled = mode.trim().eq_ignore_ascii_case(PLANNER_ON);
            mode = defaults.mode.clone();
        }
        Self {
            enabled,
            mode,
            tools: str_field(map, "tools").unwrap_or(defaults.tools),
            model: str_field(map, "model").unwrap_or(defaults.model),
            interval_seconds: map
                .get("interval_seconds")
                .and_then(Value::as_u64)
                .unwrap_or(defaults.interval_seconds),
            review_on_report: map
                .get("review_on_report")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.review_on_report),
            reasoning_effort: str_field(map, "reasoning_effort")
                .unwrap_or(defaults.reasoning_effort),
            service_tier: str_field(map, "service_tier").unwrap_or_default(),
            instructions: str_field(map, "instructions").unwrap_or_default(),
            brief: str_field(map, "brief").unwrap_or_default(),
        }
    }

    /// 去掉字符串首尾空白；`mode`/`tools` 枚举转小写，空值回落默认。
    pub fn trimmed(&self) -> Self {
        let defaults = Self::default();
        let pick = |value: &str, allowed: &[&str], fallback: &str| {
            let v = value.trim().to_ascii_lowercase();
            if allowed.contains(&v.as_str()) {
                v
            } else if v.is_empty() {
                fallback.to_string()
            } else {
                v
            }
        };
        let mut out = self.clone();
        out.mode = pick(&self.mode, &PLANNER_MODES, &defaults.mode);
        out.tools = pick(&self.tools, &PLANNER_TOOLS, &defaults.tools);
        out.model = self.model.trim().to_string();
        out.reasoning_effort = self.reasoning_effort.trim().to_string();
        out.service_tier = self.service_tier.trim().to_string();
        out.instructions = self.instructions.trim().to_string();
        out.brief = self.brief.trim().to_string();
        out
    }

    /// Codex 请求使用的 `service_tier`：`""`/`"default"` → None，`"fast"` → `"priority"`，其它原样。
    pub fn request_service_tier(&self) -> Option<&str> {
        match self.service_tier.as_str() {
            "" | "default" => None,
            "fast" => Some("priority"),
            tier => Some(tier),
        }
    }

    /// 读取本机 Codex 配置（`CODEX_HOME` 或 `~/.codex/config.toml`）的 `model` 字段；
    /// 文件缺失、解析失败或字段为空时返回空串。
    pub fn local_codex_model() -> String {
        codex_config_path()
            .and_then(|path| read_codex_model(&path))
            .unwrap_or_default()
    }

    /// planner 配置问题清单（空 = 通过）。
    pub fn problems(&self) -> Vec<String> {
        let cfg = self.trimmed();
        let mut out = Vec::new();
        if !PLANNER_MODES.contains(&cfg.mode.as_str()) {
            out.push(format!("策略规划模式（planner.mode）无效：{}", cfg.mode));
        }
        if !PLANNER_TOOLS.contains(&cfg.tools.as_str()) {
            out.push(format!("策略规划工具（planner.tools）无效：{}", cfg.tools));
        }
        if !(PLANNER_INTERVAL_MIN..=PLANNER_INTERVAL_MAX).contains(&cfg.interval_seconds) {
            out.push(format!(
                "策略规划间隔（planner.interval_seconds）须在 {PLANNER_INTERVAL_MIN}..={PLANNER_INTERVAL_MAX} 之间"
            ));
        }
        if !cfg.model.is_empty() && !is_valid_model(&cfg.model) {
            out.push(format!(
                "策略规划模型（planner.model）须为空或 ≤{PLANNER_MODEL_MAX_LEN} 且不含空白或控制字符"
            ));
        }
        if !is_identifier(&cfg.reasoning_effort) {
            out.push(format!(
                "策略规划思考强度（planner.reasoning_effort）须为小写标识符（1..={PLANNER_IDENTIFIER_MAX_LEN}，[a-z_]）"
            ));
        }
        if !cfg.service_tier.is_empty() && !is_identifier(&cfg.service_tier) {
            out.push(format!(
                "策略规划服务档（planner.service_tier）须为空或小写标识符（1..={PLANNER_IDENTIFIER_MAX_LEN}，[a-z_]）"
            ));
        }
        if cfg.instructions.chars().count() > PLANNER_TEXT_MAX_CHARS {
            out.push(format!(
                "策略规划指令（planner.instructions）不得超过 {PLANNER_TEXT_MAX_CHARS} 字"
            ));
        }
        if cfg.brief.chars().count() > PLANNER_TEXT_MAX_CHARS {
            out.push(format!(
                "策略规划简报（planner.brief）不得超过 {PLANNER_TEXT_MAX_CHARS} 字"
            ));
        }
        out
    }

    /// 把 10 个 freefall 字段写进现有 `planner` 对象（保留未知嵌套键，不写旧 `base_url`/`api_key`）。
    pub fn apply_to_map(&self, map: &mut Map<String, Value>) {
        map.insert("enabled".into(), json!(self.enabled));
        map.insert("mode".into(), json!(self.mode));
        map.insert("tools".into(), json!(self.tools));
        map.insert("model".into(), json!(self.model));
        map.insert("interval_seconds".into(), json!(self.interval_seconds));
        map.insert("review_on_report".into(), json!(self.review_on_report));
        map.insert("reasoning_effort".into(), json!(self.reasoning_effort));
        map.insert("service_tier".into(), json!(self.service_tier));
        map.insert("instructions".into(), json!(self.instructions));
        map.insert("brief".into(), json!(self.brief));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skydive_config::SkydiveConfig;
    use serde_json::json;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn defaults_adapt_local_environment() {
        let cfg = PlannerConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.mode, "step");
        assert_eq!(cfg.tools, "full");
        assert_eq!(cfg.tools, PLANNER_DEFAULT_TOOLS);
        assert!(cfg.model.is_empty());
        assert_eq!(cfg.interval_seconds, 15);
        assert!(cfg.review_on_report);
        assert_eq!(cfg.reasoning_effort, "low");
        assert!(cfg.service_tier.is_empty());
        assert!(cfg.instructions.is_empty());
        assert!(cfg.brief.is_empty());
        assert_eq!(cfg.request_service_tier(), None);
        assert_eq!(PLANNER_MODES, ["step", "continuous"]);
        assert_eq!(PLANNER_TOOLS, ["limited", "full"]);
        assert_eq!(PLANNER_DEFAULT_TOOLS, "full");
        assert_eq!(PLANNER_INTERVAL_MIN, 5);
        assert_eq!(PLANNER_INTERVAL_MAX, 3600);
        assert!(PLANNER_DEFAULT_MODEL.starts_with("gpt-6.3-"));
        assert_eq!(PLANNER_DEFAULT_MODEL.chars().count(), 13);
        assert_eq!(PLANNER_DEFAULT_EFFORT, "low");
        assert_eq!(PLANNER_ON, "on");
        assert_eq!(PLANNER_OFF, "off");
        assert!(cfg.problems().is_empty());
    }

    #[test]
    fn codex_config_path_from_resolves_codex_home_and_home() {
        let home = PathBuf::from("home-dir");
        assert_eq!(
            codex_config_path_from(Some(OsString::from("custom-codex")), Some(home.clone())),
            Some(PathBuf::from("custom-codex").join("config.toml"))
        );
        assert_eq!(
            codex_config_path_from(Some(OsString::new()), Some(home.clone())),
            Some(home.join(".codex").join("config.toml"))
        );
        assert_eq!(
            codex_config_path_from(None, Some(home.clone())),
            Some(home.join(".codex").join("config.toml"))
        );
        assert_eq!(codex_config_path_from(None, None), None);
        assert_eq!(codex_config_path_from(Some(OsString::new()), None), None);
    }

    #[test]
    fn read_codex_model_reads_local_config_toml() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-planner-model-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "model = \" local-model \"
[model_providers.magpie]
name = \"m\"
",
        )
        .unwrap();
        assert_eq!(read_codex_model(&path).as_deref(), Some("local-model"));
        std::fs::write(
            &path,
            "[model_providers.magpie]
name = \"m\"
",
        )
        .unwrap();
        assert_eq!(read_codex_model(&path), None);
        std::fs::write(
            &path,
            "model = \"   \"
",
        )
        .unwrap();
        assert_eq!(read_codex_model(&path), None);
        std::fs::write(&path, "not = [toml").unwrap();
        assert_eq!(read_codex_model(&path), None);
        assert_eq!(read_codex_model(&dir.join("missing.toml")), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn from_map_reads_freefall_fields_and_ignores_legacy_endpoint() {
        let cfg = PlannerConfig::from_map(&object(json!({
            "enabled": true,
            "mode": "continuous",
            "tools": "full",
            "model": "pm",
            "interval_seconds": 30,
            "review_on_report": false,
            "reasoning_effort": "high",
            "service_tier": "fast",
            "instructions": "inst",
            "brief": "br",
            "base_url": "https://p.example.test/v1",
            "api_key": "pk",
            "extra": 1
        })));
        assert!(cfg.enabled);
        assert_eq!(cfg.mode, "continuous");
        assert_eq!(cfg.tools, "full");
        assert_eq!(cfg.model, "pm");
        assert_eq!(cfg.interval_seconds, 30);
        assert!(!cfg.review_on_report);
        assert_eq!(cfg.reasoning_effort, "high");
        assert_eq!(cfg.service_tier, "fast");
        assert_eq!(cfg.instructions, "inst");
        assert_eq!(cfg.brief, "br");
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
    }

    #[test]
    fn legacy_mode_on_off_maps_to_enabled_and_default_step() {
        let on = PlannerConfig::from_map(&object(json!({
            "mode": "on",
            "base_url": "https://p.example.test/v1",
            "api_key": "pk",
            "interval_seconds": 30
        })));
        assert!(on.enabled);
        assert_eq!(on.mode, "step");
        assert_eq!(on.interval_seconds, 30);
        assert_eq!(on.tools, "full");
        assert!(on.model.is_empty());
        assert_eq!(on.reasoning_effort, PLANNER_DEFAULT_EFFORT);
        assert!(on.problems().is_empty(), "{:?}", on.problems());

        let off = PlannerConfig::from_map(&object(json!({"mode": " OFF "})));
        assert!(!off.enabled);
        assert_eq!(off.mode, "step");
        assert!(off.problems().is_empty());

        // 空 mode 回落默认 step；旧 on/off 只在 enabled 缺失时触发兼容。
        let empty = PlannerConfig::from_map(&object(json!({"mode": ""})));
        assert_eq!(empty.mode, "");
        assert_eq!(empty.trimmed().mode, "step");
        let explicit = PlannerConfig::from_map(&object(json!({"enabled": false, "mode": "on"})));
        assert!(!explicit.enabled);
        assert_eq!(explicit.mode, "on");
        assert!(
            explicit
                .problems()
                .iter()
                .any(|p| p.contains("planner.mode"))
        );
    }

    #[test]
    fn wrong_typed_planner_fields_fall_back_to_defaults() {
        let cfg = PlannerConfig::from_map(&object(json!({
            "enabled": "yes",
            "mode": 7,
            "tools": 5,
            "model": 5,
            "interval_seconds": "15",
            "review_on_report": "yes",
            "reasoning_effort": 3,
            "service_tier": false,
            "instructions": [],
            "brief": null
        })));
        assert_eq!(cfg, PlannerConfig::default());
        let cfg = PlannerConfig::from_map(&object(json!({"mode": "on", "enabled": "yes"})));
        assert!(!cfg.enabled);
        assert_eq!(cfg.mode, "on");
    }

    #[test]
    fn request_service_tier_maps_freefall_values() {
        let mut cfg = PlannerConfig::default();
        assert_eq!(cfg.request_service_tier(), None);
        cfg.service_tier = "default".to_string();
        assert_eq!(cfg.request_service_tier(), None);
        cfg.service_tier = "fast".to_string();
        assert_eq!(cfg.request_service_tier(), Some("priority"));
        cfg.service_tier = "priority".to_string();
        assert_eq!(cfg.request_service_tier(), Some("priority"));
        cfg.service_tier = "flex".to_string();
        assert_eq!(cfg.request_service_tier(), Some("flex"));
        cfg.service_tier = " batch ".to_string();
        assert_eq!(cfg.request_service_tier(), Some(" batch "));
    }

    #[test]
    fn trimmed_normalizes_enums_and_strings() {
        let cfg = PlannerConfig {
            enabled: true,
            mode: " CONTINUOUS ".to_string(),
            tools: " FULL ".to_string(),
            model: " pm ".to_string(),
            interval_seconds: 45,
            review_on_report: false,
            reasoning_effort: " high ".to_string(),
            service_tier: " fast ".to_string(),
            instructions: " inst ".to_string(),
            brief: " br ".to_string(),
        }
        .trimmed();
        assert!(cfg.enabled);
        assert_eq!(cfg.mode, "continuous");
        assert_eq!(cfg.tools, "full");
        assert_eq!(cfg.model, "pm");
        assert_eq!(cfg.interval_seconds, 45);
        assert!(!cfg.review_on_report);
        assert_eq!(cfg.reasoning_effort, "high");
        assert_eq!(cfg.service_tier, "fast");
        assert_eq!(cfg.instructions, "inst");
        assert_eq!(cfg.brief, "br");

        let empty = PlannerConfig {
            mode: " ".to_string(),
            tools: String::new(),
            ..PlannerConfig::default()
        }
        .trimmed();
        assert_eq!(empty.mode, "step");
        assert_eq!(empty.tools, "full");
        let bad = PlannerConfig {
            mode: " AUTO ".to_string(),
            tools: " BOGUS ".to_string(),
            ..PlannerConfig::default()
        }
        .trimmed();
        assert_eq!(bad.mode, "auto");
        assert_eq!(bad.tools, "bogus");
    }

    #[test]
    fn problems_validates_enums_and_interval_bounds() {
        let mut cfg = PlannerConfig::default();
        assert!(cfg.problems().is_empty());
        cfg.mode = "continuous".to_string();
        cfg.tools = "full".to_string();
        cfg.interval_seconds = 5;
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
        cfg.interval_seconds = 3600;
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());

        cfg.interval_seconds = 4;
        assert!(
            cfg.problems()
                .iter()
                .any(|p| p.contains("planner.interval_seconds"))
        );
        cfg.interval_seconds = 3601;
        assert!(
            cfg.problems()
                .iter()
                .any(|p| p.contains("planner.interval_seconds"))
        );
        cfg.interval_seconds = 15;
        cfg.mode = "auto".to_string();
        assert!(cfg.problems().iter().any(|p| p.contains("planner.mode")));
        cfg.mode = "step".to_string();
        cfg.tools = "bogus".to_string();
        assert!(cfg.problems().iter().any(|p| p.contains("planner.tools")));
    }

    #[test]
    fn problems_validates_model_effort_service_tier_and_text_lengths() {
        let valid_model_128 = "m".repeat(128);
        let mut cfg = PlannerConfig {
            model: valid_model_128.clone(),
            ..PlannerConfig::default()
        };
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());

        cfg.model = String::new();
        assert!(
            cfg.problems().is_empty(),
            "模型留空应合法：{:?}",
            cfg.problems()
        );
        for bad_model in [
            "m".repeat(129),
            "bad model".to_string(),
            "bad\nmodel".to_string(),
            "bad\tmodel".to_string(),
        ] {
            cfg.model = bad_model.clone();
            assert!(
                cfg.problems().iter().any(|p| p.contains("planner.model")),
                "应报模型无效：{bad_model:?}"
            );
        }
        cfg.model = PLANNER_DEFAULT_MODEL.to_string();

        for bad_effort in [
            String::new(),
            "LOW".to_string(),
            "low-high".to_string(),
            "x1".to_string(),
            "a".repeat(33),
        ] {
            cfg.reasoning_effort = bad_effort.clone();
            assert!(
                cfg.problems()
                    .iter()
                    .any(|p| p.contains("planner.reasoning_effort")),
                "应报思考强度无效：{bad_effort:?}"
            );
        }
        cfg.reasoning_effort = "x_y".to_string();
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
        cfg.reasoning_effort = "a".repeat(32);
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
        cfg.reasoning_effort = PLANNER_DEFAULT_EFFORT.to_string();

        for ok_tier in [String::new(), "fast".to_string(), "default".to_string()] {
            cfg.service_tier = ok_tier;
            assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
        }
        for bad_tier in ["FAST".to_string(), "bad-tier".to_string(), "a".repeat(33)] {
            cfg.service_tier = bad_tier.clone();
            assert!(
                cfg.problems()
                    .iter()
                    .any(|p| p.contains("planner.service_tier")),
                "应报服务档无效：{bad_tier:?}"
            );
        }
        cfg.service_tier.clear();

        cfg.instructions = "字".repeat(2000);
        cfg.brief = "简".repeat(2000);
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
        cfg.instructions = "字".repeat(2001);
        assert!(
            cfg.problems()
                .iter()
                .any(|p| p.contains("planner.instructions"))
        );
        cfg.instructions.clear();
        cfg.brief = "简".repeat(2001);
        assert!(cfg.problems().iter().any(|p| p.contains("planner.brief")));
    }

    #[test]
    fn apply_to_map_writes_fields_preserves_unknown_keys_and_roundtrips() {
        let mut map = object(json!({
            "p_extra": 4,
            "nested": {"a": 1},
            "custom": {"x": 1}
        }));
        let cfg = PlannerConfig::from_map(&object(json!({
            "enabled": true,
            "mode": "continuous",
            "tools": "full",
            "model": "pm",
            "interval_seconds": 45,
            "review_on_report": false,
            "reasoning_effort": "high",
            "service_tier": "fast",
            "instructions": "inst",
            "brief": "br"
        })));
        cfg.apply_to_map(&mut map);
        assert_eq!(map["p_extra"], json!(4));
        assert_eq!(map["nested"], json!({"a": 1}));
        assert_eq!(map["custom"], json!({"x": 1}));
        assert_eq!(map["enabled"], json!(true));
        assert_eq!(map["mode"], json!("continuous"));
        assert_eq!(map["tools"], json!("full"));
        assert_eq!(map["model"], json!("pm"));
        assert_eq!(map["interval_seconds"], json!(45));
        assert_eq!(map["review_on_report"], json!(false));
        assert_eq!(map["reasoning_effort"], json!("high"));
        assert_eq!(map["service_tier"], json!("fast"));
        assert_eq!(map["instructions"], json!("inst"));
        assert_eq!(map["brief"], json!("br"));

        let services = json!({"skydive": {"mode": "native", "planner": Value::Object(map)}});
        let back = SkydiveConfig::from_value(&services["skydive"]);
        assert_eq!(back.planner, cfg);
    }
}
