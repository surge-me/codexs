//! Skydive 后端配置（`data/fake_services.json` 的 `skydive` 块）。
//!
//! 两种模式（`mode`）：
//! - `native`（默认）：Codexs 本地终结 skydive-v1（信令 + WebRTC 数据通道/媒体 + 模型代理循环），
//!   主控、ASR、Guardian 走标准 OpenAI 兼容接口（`base_url`/`api_key`/`model` 即主控模型）；
//! - `proxy`：`/realtime/sd` 原样转发到外部 skydive-v1 服务（`base_url`/`api_key`/`model`）。
//!
//! 协议依据见 `docs/specs/skydive-protocol.md`；本模块只做配置读写与校验，不发网络请求。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[path = "skydive_planner_config.rs"]
mod planner_config;
pub use crate::skydive_provider::local_codex_provider_base_url;
pub use planner_config::{
    PLANNER_DEFAULT_EFFORT, PLANNER_DEFAULT_MODEL, PLANNER_DEFAULT_TOOLS, PLANNER_INTERVAL_MAX,
    PLANNER_INTERVAL_MIN, PLANNER_MODES, PLANNER_OFF, PLANNER_ON, PLANNER_TOOLS, PlannerConfig,
};

pub const MODE_PROXY: &str = "proxy";
pub const MODE_NATIVE: &str = "native";

pub const AUDIO_ASR: &str = "asr";
pub const AUDIO_NATIVE: &str = "native";
pub const AUDIO_NONE: &str = "none";
pub const AUDIO_MODES: [&str; 3] = [AUDIO_ASR, AUDIO_NATIVE, AUDIO_NONE];

pub const GUARDIAN_MAIN: &str = "main";
pub const GUARDIAN_SEPARATE: &str = "separate";
/// 关闭安全审查：不调 Guardian 模型，动作直接放行（仍按协议发 safety.started → finished(allowed)）。
pub const GUARDIAN_OFF: &str = "off";
pub const GUARDIAN_MODES: [&str; 3] = [GUARDIAN_MAIN, GUARDIAN_SEPARATE, GUARDIAN_OFF];

/// `skydive.reasoning` 的 9 档（协议规格 §1）。
pub const REASONING_EFFORTS: [&str; 9] = [
    "none", "xlow", "low", "medium", "high", "xhigh", "2xhigh", "3xhigh", "max",
];
/// 速度档（协议规格 §6.2）。
pub const SPEEDS: [&str; 3] = ["deliberate", "balanced", "fast"];

pub const FRAME_INTERVAL_MS_MIN: u64 = 200;
pub const FRAME_INTERVAL_MS_MAX: u64 = 10_000;
pub const MAX_FRAMES_MAX: usize = 32;

/// OpenAI 兼容端点（地址 / 密钥 / 模型）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Endpoint {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

/// Guardian 安全审查模型：`main` 复用主控；`separate` 用独立端点；`off` 关闭（不调模型直接放行，默认）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardianConfig {
    pub mode: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for GuardianConfig {
    fn default() -> Self {
        Self {
            mode: GUARDIAN_OFF.to_string(),
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
        }
    }
}

/// `skydive` 配置块。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkydiveConfig {
    pub mode: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub vision: bool,
    pub audio: String,
    pub asr: Endpoint,
    pub guardian: GuardianConfig,
    pub planner: PlannerConfig,
    pub reasoning_effort: String,
    pub speed: String,
    pub frame_interval_ms: u64,
    pub max_frames: usize,
}

impl Default for SkydiveConfig {
    fn default() -> Self {
        Self {
            mode: MODE_NATIVE.to_string(),
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            vision: true,
            audio: AUDIO_ASR.to_string(),
            asr: Endpoint::default(),
            guardian: GuardianConfig::default(),
            planner: PlannerConfig::default(),
            reasoning_effort: "low".to_string(),
            speed: "balanced".to_string(),
            frame_interval_ms: 200,
            max_frames: 1,
        }
    }
}

fn str_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

fn read_endpoint(value: Option<&Value>) -> Endpoint {
    let Some(map) = value.and_then(Value::as_object) else {
        return Endpoint::default();
    };
    Endpoint {
        base_url: str_field(map, "base_url").unwrap_or_default(),
        api_key: str_field(map, "api_key").unwrap_or_default(),
        model: str_field(map, "model").unwrap_or_default(),
    }
}

impl SkydiveConfig {
    /// 从 `fake_services.json` 整体值读取 `skydive` 块；缺块或类型不符的字段回落默认值。
    pub fn from_services(services: &Value) -> Self {
        services
            .get("skydive")
            .map(Self::from_value)
            .unwrap_or_default()
    }

    /// 宽松读取一个 `skydive` 块（逐字段取，类型不符回落默认值，未知键忽略）。
    pub fn from_value(value: &Value) -> Self {
        let defaults = Self::default();
        let Some(map) = value.as_object() else {
            return defaults;
        };
        let mut cfg = Self {
            // 已有 skydive 块缺 mode 或类型不符回落 proxy（兼容旧转发配置）；整块缺失/空文件走 default()（native）。
            mode: str_field(map, "mode").unwrap_or_else(|| MODE_PROXY.to_string()),
            base_url: str_field(map, "base_url").unwrap_or_default(),
            api_key: str_field(map, "api_key").unwrap_or_default(),
            model: str_field(map, "model").unwrap_or_default(),
            vision: map
                .get("vision")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.vision),
            audio: str_field(map, "audio").unwrap_or(defaults.audio),
            asr: read_endpoint(map.get("asr")),
            guardian: match map.get("guardian").and_then(Value::as_object) {
                Some(g) => GuardianConfig {
                    mode: str_field(g, "mode").unwrap_or(defaults.guardian.mode),
                    base_url: str_field(g, "base_url").unwrap_or_default(),
                    api_key: str_field(g, "api_key").unwrap_or_default(),
                    model: str_field(g, "model").unwrap_or_default(),
                },
                None => GuardianConfig::default(),
            },
            planner: match map.get("planner").and_then(Value::as_object) {
                Some(p) => PlannerConfig::from_map(p),
                None => PlannerConfig::default(),
            },
            reasoning_effort: str_field(map, "reasoning_effort")
                .unwrap_or(defaults.reasoning_effort),
            speed: str_field(map, "speed").unwrap_or(defaults.speed),
            frame_interval_ms: map
                .get("frame_interval_ms")
                .and_then(Value::as_u64)
                .unwrap_or(defaults.frame_interval_ms),
            max_frames: map
                .get("max_frames")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(defaults.max_frames),
        };
        cfg.mode = cfg.mode.trim().to_ascii_lowercase();
        cfg
    }

    /// 是否原生后端模式（`mode == "native"`，忽略大小写与首尾空白）。
    pub fn is_native(&self) -> bool {
        self.mode.trim().eq_ignore_ascii_case(MODE_NATIVE)
    }

    /// 去掉字符串首尾空白（枚举值转小写）；空枚举值回落默认。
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
        out.mode = pick(&self.mode, &[MODE_PROXY, MODE_NATIVE], MODE_PROXY);
        out.base_url = self.base_url.trim().trim_end_matches('/').to_string();
        out.api_key = self.api_key.trim().to_string();
        out.model = self.model.trim().to_string();
        out.audio = pick(&self.audio, &AUDIO_MODES, &defaults.audio);
        out.asr = Endpoint {
            base_url: self.asr.base_url.trim().trim_end_matches('/').to_string(),
            api_key: self.asr.api_key.trim().to_string(),
            model: self.asr.model.trim().to_string(),
        };
        out.guardian = GuardianConfig {
            mode: pick(
                &self.guardian.mode,
                &GUARDIAN_MODES,
                &defaults.guardian.mode,
            ),
            base_url: self
                .guardian
                .base_url
                .trim()
                .trim_end_matches('/')
                .to_string(),
            api_key: self.guardian.api_key.trim().to_string(),
            model: self.guardian.model.trim().to_string(),
        };
        out.planner = self.planner.trimmed();
        out.reasoning_effort = pick(
            &self.reasoning_effort,
            &REASONING_EFFORTS,
            &defaults.reasoning_effort,
        );
        out.speed = pick(&self.speed, &SPEEDS, &defaults.speed);
        out
    }

    /// 配置问题清单（空 = 通过）。`proxy` 模式不校验（转发由 `skydive_proxy` 处理 503 提示）。
    pub fn problems(&self) -> Vec<String> {
        if !self.is_native() {
            return Vec::new();
        }
        let cfg = self.trimmed();
        let mut out = Vec::new();
        if cfg.base_url.is_empty() {
            out.push("「Codexs 自己处理」模式：主控模型接口地址（base_url）未填".to_string());
        }
        if cfg.model.is_empty() {
            out.push("「Codexs 自己处理」模式：主控模型（model）未填".to_string());
        }
        if !AUDIO_MODES.contains(&cfg.audio.as_str()) {
            out.push(format!("音频处理方式（audio）无效：{}", cfg.audio));
        }
        if cfg.audio == AUDIO_ASR && (cfg.asr.base_url.is_empty() || cfg.asr.model.is_empty()) {
            out.push("音频走语音识别（asr）时：ASR 接口地址或模型未填".to_string());
        }
        if !GUARDIAN_MODES.contains(&cfg.guardian.mode.as_str()) {
            out.push(format!(
                "Guardian 模式（guardian.mode）无效：{}",
                cfg.guardian.mode
            ));
        }
        if cfg.guardian.mode == GUARDIAN_SEPARATE
            && (cfg.guardian.base_url.is_empty() || cfg.guardian.model.is_empty())
        {
            out.push("Guardian 独立模型时：接口地址或模型未填".to_string());
        }
        out.extend(cfg.planner.problems());
        if !REASONING_EFFORTS.contains(&cfg.reasoning_effort.as_str()) {
            out.push(format!(
                "默认思考强度（reasoning_effort）无效：{}",
                cfg.reasoning_effort
            ));
        }
        if !SPEEDS.contains(&cfg.speed.as_str()) {
            out.push(format!("默认速度（speed）无效：{}", cfg.speed));
        }
        if !(FRAME_INTERVAL_MS_MIN..=FRAME_INTERVAL_MS_MAX).contains(&cfg.frame_interval_ms) {
            out.push(format!(
                "抽帧间隔（frame_interval_ms）须在 {FRAME_INTERVAL_MS_MIN}..={FRAME_INTERVAL_MS_MAX} 之间"
            ));
        }
        if cfg.max_frames == 0 || cfg.max_frames > MAX_FRAMES_MAX {
            out.push(format!(
                "每轮最多帧数（max_frames）须在 1..={MAX_FRAMES_MAX} 之间"
            ));
        }
        out
    }

    /// 把已知键写进现有 `skydive` 块（保留块内未知键与未知的嵌套键）。
    pub fn apply_to_map(&self, block: &mut Map<String, Value>) {
        block.insert("mode".into(), json!(self.mode));
        block.insert("base_url".into(), json!(self.base_url));
        block.insert("api_key".into(), json!(self.api_key));
        block.insert("model".into(), json!(self.model));
        block.insert("vision".into(), json!(self.vision));
        block.insert("audio".into(), json!(self.audio));
        let asr = block.entry("asr".to_string()).or_insert_with(|| json!({}));
        if let Some(map) = asr.as_object_mut() {
            map.insert("base_url".into(), json!(self.asr.base_url));
            map.insert("api_key".into(), json!(self.asr.api_key));
            map.insert("model".into(), json!(self.asr.model));
        } else {
            *asr = json!({
                "base_url": self.asr.base_url,
                "api_key": self.asr.api_key,
                "model": self.asr.model,
            });
        }
        let guardian = block
            .entry("guardian".to_string())
            .or_insert_with(|| json!({}));
        if let Some(map) = guardian.as_object_mut() {
            map.insert("mode".into(), json!(self.guardian.mode));
            map.insert("base_url".into(), json!(self.guardian.base_url));
            map.insert("api_key".into(), json!(self.guardian.api_key));
            map.insert("model".into(), json!(self.guardian.model));
        } else {
            *guardian = json!({
                "mode": self.guardian.mode,
                "base_url": self.guardian.base_url,
                "api_key": self.guardian.api_key,
                "model": self.guardian.model,
            });
        }
        let planner = block
            .entry("planner".to_string())
            .or_insert_with(|| json!({}));
        if let Some(map) = planner.as_object_mut() {
            self.planner.apply_to_map(map);
        } else {
            let mut map = Map::new();
            self.planner.apply_to_map(&mut map);
            *planner = Value::Object(map);
        }
        block.insert("reasoning_effort".into(), json!(self.reasoning_effort));
        block.insert("speed".into(), json!(self.speed));
        block.insert("frame_interval_ms".into(), json!(self.frame_interval_ms));
        block.insert("max_frames".into(), json!(self.max_frames));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skydive_provider::{provider_base_url_from_toml, read_provider_base_url};

    #[test]
    fn defaults_are_native_mode_with_low_effort() {
        let cfg = SkydiveConfig::from_services(&json!({}));
        assert_eq!(cfg.mode, MODE_NATIVE);
        assert!(cfg.is_native());
        assert!(cfg.vision);
        assert_eq!(cfg.audio, AUDIO_ASR);
        assert_eq!(cfg.guardian.mode, GUARDIAN_OFF);
        assert!(!cfg.planner.enabled);
        assert_eq!(cfg.planner.mode, "step");
        assert_eq!(cfg.planner.tools, "full");
        assert!(cfg.planner.model.is_empty());
        assert_eq!(cfg.planner.interval_seconds, 15);
        assert!(cfg.planner.review_on_report);
        assert_eq!(cfg.planner.reasoning_effort, PLANNER_DEFAULT_EFFORT);
        assert!(cfg.planner.service_tier.is_empty());
        assert!(cfg.planner.instructions.is_empty());
        assert!(cfg.planner.brief.is_empty());
        assert_eq!(cfg.reasoning_effort, "low");
        assert_eq!(cfg.speed, "balanced");
        assert_eq!(cfg.frame_interval_ms, 200);
        assert_eq!(cfg.max_frames, 1);
        let problems = cfg.problems();
        assert!(problems.iter().any(|p| p.contains("base_url")));
        assert!(problems.iter().any(|p| p.contains("model")));
    }

    #[test]
    fn from_value_reads_known_fields_and_ignores_unknown() {
        let value = json!({
            "mode": " Native ",
            "base_url": "https://api.example.test/v1",
            "api_key": "k",
            "model": "m",
            "vision": false,
            "audio": "native",
            "asr": {"base_url": "https://asr.example.test/v1", "model": "whisper-1", "extra": 1},
            "guardian": {"mode": "separate", "base_url": "https://g.example.test/v1", "model": "g"},
            "planner": {
                "enabled": true, "mode": "continuous", "tools": "full", "model": "pm",
                "interval_seconds": 30, "review_on_report": false, "reasoning_effort": "high",
                "service_tier": "fast", "instructions": "inst", "brief": "br",
                "base_url": "https://p.example.test/v1", "api_key": "pk", "extra": 1
            },
            "reasoning_effort": "high",
            "speed": "fast",
            "frame_interval_ms": 500,
            "max_frames": 4,
            "extra": true
        });
        let cfg = SkydiveConfig::from_value(&value);
        assert!(cfg.is_native());
        assert_eq!(cfg.base_url, "https://api.example.test/v1");
        assert!(!cfg.vision);
        assert_eq!(cfg.audio, "native");
        assert_eq!(cfg.asr.model, "whisper-1");
        assert_eq!(cfg.guardian.mode, "separate");
        assert!(cfg.planner.enabled);
        assert_eq!(cfg.planner.mode, "continuous");
        assert_eq!(cfg.planner.tools, "full");
        assert_eq!(cfg.planner.model, "pm");
        assert_eq!(cfg.planner.interval_seconds, 30);
        assert!(!cfg.planner.review_on_report);
        assert_eq!(cfg.planner.reasoning_effort, "high");
        assert_eq!(cfg.planner.service_tier, "fast");
        assert_eq!(cfg.planner.instructions, "inst");
        assert_eq!(cfg.planner.brief, "br");
        assert_eq!(cfg.reasoning_effort, "high");
        assert_eq!(cfg.speed, "fast");
        assert_eq!(cfg.frame_interval_ms, 500);
        assert_eq!(cfg.max_frames, 4);
    }

    #[test]
    fn wrong_typed_fields_fall_back_to_defaults() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": 7, "vision": "yes", "frame_interval_ms": "1000", "max_frames": -1, "asr": 3,
            "planner": {"mode": 7, "base_url": 5, "interval_seconds": "15", "review_on_report": "yes"}
        }));
        assert_eq!(cfg.mode, MODE_PROXY);
        assert!(cfg.vision);
        assert_eq!(cfg.frame_interval_ms, 200);
        assert_eq!(cfg.max_frames, 1);
        assert_eq!(cfg.asr, Endpoint::default());
        assert_eq!(cfg.planner, PlannerConfig::default());
    }

    #[test]
    fn planner_object_missing_or_wrong_type_falls_back_to_defaults() {
        let missing = SkydiveConfig::from_value(&json!({"mode": "native"}));
        assert_eq!(missing.planner, PlannerConfig::default());
        let wrong = SkydiveConfig::from_value(&json!({"planner": 3}));
        assert_eq!(wrong.planner, PlannerConfig::default());
        let partial = SkydiveConfig::from_value(&json!({"planner": {"interval_seconds": 60}}));
        assert_eq!(partial.planner.mode, "step");
        assert_eq!(partial.planner.interval_seconds, 60);
        assert!(partial.planner.review_on_report);
        let empty_mode = SkydiveConfig::from_value(&json!({"planner": {"mode": ""}})).trimmed();
        assert_eq!(empty_mode.planner.mode, "step");
    }

    #[test]
    fn problems_reports_missing_native_fields() {
        let cfg = SkydiveConfig::from_value(&json!({"mode": "native"}));
        let problems = cfg.problems();
        assert!(problems.iter().any(|p| p.contains("base_url")));
        assert!(problems.iter().any(|p| p.contains("model")));
        assert!(problems.iter().any(|p| p.contains("ASR")));
    }

    #[test]
    fn problems_accepts_complete_native_config() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "asr",
            "asr": {"base_url": "https://asr.example.test/v1", "model": "whisper-1"},
            "guardian": {"mode": "main"},
            "reasoning_effort": "xhigh",
            "speed": "deliberate",
            "frame_interval_ms": 1000,
            "max_frames": 8
        }));
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
    }

    #[test]
    fn problems_flags_bad_enums_and_ranges() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "bogus",
            "guardian": {"mode": "separate"},
            "planner": {"mode": "auto", "interval_seconds": 4},
            "reasoning_effort": "turbo",
            "speed": "warp",
            "frame_interval_ms": 10,
            "max_frames": 0
        }));
        let problems = cfg.problems();
        assert!(problems.iter().any(|p| p.contains("audio")));
        assert!(problems.iter().any(|p| p.contains("Guardian 独立模型")));
        assert!(problems.iter().any(|p| p.contains("planner.mode")));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("planner.interval_seconds"))
        );
        assert!(problems.iter().any(|p| p.contains("reasoning_effort")));
        assert!(problems.iter().any(|p| p.contains("speed")));
        assert!(problems.iter().any(|p| p.contains("frame_interval_ms")));
        assert!(problems.iter().any(|p| p.contains("max_frames")));
    }

    #[test]
    fn planner_mode_and_interval_ranges_are_validated() {
        let base = json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "none"
        });
        let with_planner = |planner: Value| {
            let mut value = base.clone();
            value["planner"] = planner;
            SkydiveConfig::from_value(&value).problems()
        };
        // 旧 on/off 兼容（enabled 缺失）后 mode 取默认 step；边界值 5/3600 合法。
        assert!(with_planner(json!({"mode": "on"})).is_empty());
        assert!(with_planner(json!({"mode": "on", "interval_seconds": 5})).is_empty());
        assert!(with_planner(json!({"mode": "off", "interval_seconds": 3600})).is_empty());
        assert!(with_planner(json!({"mode": "continuous", "tools": "full"})).is_empty());
        let bad_mode = with_planner(json!({"mode": "auto"}));
        assert!(bad_mode.iter().any(|p| p.contains("planner.mode")));
        let too_small = with_planner(json!({"interval_seconds": 4}));
        assert!(
            too_small
                .iter()
                .any(|p| p.contains("planner.interval_seconds"))
        );
        let too_large = with_planner(json!({"interval_seconds": 3601}));
        assert!(
            too_large
                .iter()
                .any(|p| p.contains("planner.interval_seconds"))
        );
    }

    #[test]
    fn guardian_off_mode_is_valid_and_trimmed() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": "native",
            "base_url": "https://api.example.test/v1",
            "model": "m",
            "audio": "none",
            "guardian": {"mode": " OFF "}
        }))
        .trimmed();
        assert_eq!(cfg.guardian.mode, GUARDIAN_OFF);
        assert!(cfg.problems().is_empty(), "{:?}", cfg.problems());
    }

    #[test]
    fn proxy_mode_has_no_problems_even_when_empty() {
        let cfg = SkydiveConfig::from_value(&json!({"mode": "proxy"}));
        assert!(cfg.problems().is_empty());
    }

    #[test]
    fn apply_to_map_preserves_unknown_keys() {
        let mut block = json!({
            "extra": 1,
            "asr": {"nested_extra": 2},
            "guardian": {"x": 3},
            "planner": {
                "p_extra": 4,
                "nested": {"a": 1},
                "custom": {"x": 1}
            }
        })
        .as_object()
        .unwrap()
        .clone();
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": "native", "base_url": "https://a.test/v1", "model": "m",
            "asr": {"base_url": "https://b.test/v1", "model": "w"},
            "guardian": {"mode": "separate", "base_url": "https://c.test/v1", "model": "g"},
            "planner": {
                "enabled": true, "mode": "continuous", "tools": "full", "model": "pm",
                "interval_seconds": 45, "review_on_report": false, "reasoning_effort": "high",
                "service_tier": "fast", "instructions": "inst", "brief": "br"
            }
        }));
        cfg.apply_to_map(&mut block);
        assert_eq!(block["extra"], json!(1));
        assert_eq!(block["asr"]["nested_extra"], json!(2));
        assert_eq!(block["guardian"]["x"], json!(3));
        assert_eq!(block["planner"]["p_extra"], json!(4));
        assert_eq!(block["planner"]["nested"], json!({"a": 1}));
        assert_eq!(block["mode"], json!("native"));
        assert_eq!(block["asr"]["model"], json!("w"));
        assert_eq!(block["guardian"]["mode"], json!("separate"));
        assert_eq!(block["planner"]["enabled"], json!(true));
        assert_eq!(block["planner"]["mode"], json!("continuous"));
        assert_eq!(block["planner"]["tools"], json!("full"));
        assert_eq!(block["planner"]["model"], json!("pm"));
        assert_eq!(block["planner"]["interval_seconds"], json!(45));
        assert_eq!(block["planner"]["review_on_report"], json!(false));
        assert_eq!(block["planner"]["reasoning_effort"], json!("high"));
        assert_eq!(block["planner"]["service_tier"], json!("fast"));
        assert_eq!(block["planner"]["instructions"], json!("inst"));
        assert_eq!(block["planner"]["brief"], json!("br"));
        // 未知嵌套键原样保留，不覆盖。
        assert_eq!(block["planner"]["custom"], json!({"x": 1}));
        let back = SkydiveConfig::from_value(&Value::Object(block));
        assert_eq!(back.mode, "native");
        assert_eq!(back.asr.base_url, "https://b.test/v1");
        assert_eq!(back.guardian.model, "g");
        assert_eq!(back.planner, cfg.planner);
        assert_eq!(back.vision, cfg.vision);
    }

    #[test]
    fn trimmed_normalizes_whitespace_and_enums() {
        let cfg = SkydiveConfig::from_value(&json!({
            "mode": " Native ", "base_url": " https://a.test/v1/ ", "model": " m ",
            "audio": " NATIVE ", "reasoning_effort": " High ", "speed": " FAST ",
            "guardian": {"mode": " Separate ", "base_url": " https://g.test/v1/ ", "model": " g "},
            "planner": {
                "enabled": true, "mode": " CONTINUOUS ", "tools": " FULL ", "model": " pm ",
                "reasoning_effort": " high ", "service_tier": " fast ",
                "instructions": " inst ", "brief": " br "
            }
        }))
        .trimmed();
        assert_eq!(cfg.mode, "native");
        assert_eq!(cfg.base_url, "https://a.test/v1");
        assert_eq!(cfg.model, "m");
        assert_eq!(cfg.audio, "native");
        assert_eq!(cfg.reasoning_effort, "high");
        assert_eq!(cfg.speed, "fast");
        assert_eq!(cfg.guardian.mode, "separate");
        assert_eq!(cfg.guardian.base_url, "https://g.test/v1");
        assert_eq!(cfg.guardian.model, "g");
        assert!(cfg.planner.enabled);
        assert_eq!(cfg.planner.mode, "continuous");
        assert_eq!(cfg.planner.tools, "full");
        assert_eq!(cfg.planner.model, "pm");
        assert_eq!(cfg.planner.reasoning_effort, "high");
        assert_eq!(cfg.planner.service_tier, "fast");
        assert_eq!(cfg.planner.instructions, "inst");
        assert_eq!(cfg.planner.brief, "br");
    }

    #[test]
    fn trimmed_empty_enum_falls_back_to_default() {
        let cfg =
            SkydiveConfig::from_value(&json!({"audio": "", "reasoning_effort": "", "speed": ""}))
                .trimmed();
        assert_eq!(cfg.audio, AUDIO_ASR);
        assert_eq!(cfg.reasoning_effort, "low");
        assert_eq!(cfg.speed, "balanced");
    }

    #[test]
    fn trimmed_mode_empty_falls_back_to_proxy() {
        let empty = SkydiveConfig::from_value(&json!({"mode": ""})).trimmed();
        assert_eq!(empty.mode, MODE_PROXY);
        assert!(!empty.is_native());
        let upper = SkydiveConfig::from_value(&json!({"mode": "NATIVE"})).trimmed();
        assert_eq!(upper.mode, MODE_NATIVE);
        assert!(upper.is_native());
    }

    #[test]
    fn missing_mode_in_existing_block_falls_back_to_proxy() {
        let cfg = SkydiveConfig::from_value(&json!({"base_url": "https://a.test/v1"}));
        assert_eq!(cfg.mode, MODE_PROXY);
        assert!(!cfg.is_native());
    }

    #[test]
    fn from_services_empty_skydive_block_falls_back_to_proxy() {
        let cfg = SkydiveConfig::from_services(&json!({"skydive": {}}));
        assert_eq!(cfg.mode, MODE_PROXY);
        assert!(!cfg.is_native());
    }

    #[test]
    fn local_codex_provider_base_url_prefers_model_provider_then_fallbacks() {
        let parse = |text: &str| {
            let doc: toml::Value = toml::from_str(text).expect("测试 TOML 应合法");
            provider_base_url_from_toml(&doc)
        };
        assert_eq!(
            parse("model_provider = \"magpie\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\n").as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        assert_eq!(
            parse("[model_providers.magpie]\nbase_url = \" http://127.0.0.1:3425/v1 \"\nopenai_base_url = \"http://127.0.0.1:3425/backend-api/codex\"\n").as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        assert_eq!(
            parse("openai_base_url = \"https://gateway.example.test/v1\"\n").as_deref(),
            Some("https://gateway.example.test/v1")
        );
        assert_eq!(
            parse("model_provider = \"openai\"\nopenai_base_url = \"https://api.example.test/v1\"\n[model_providers.magpie]\nbase_url = \"http://127.0.0.1:3425/v1\"\n").as_deref(),
            Some("https://api.example.test/v1")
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
