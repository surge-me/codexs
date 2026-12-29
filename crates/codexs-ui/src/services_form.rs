//! Codexs 服务转发的模型接口（fake_services.json）表单读写。
//!
//! 从 `actions.rs` 拆出（守住单文件 800 行）；`actions` 里重导出，调用点保持不变。

use std::path::{Path, PathBuf};

use codexs_ctl::files::write_with_backup;
use serde_json::Value;

use crate::actions::{jstr, read_optional_text};

type Res<T> = Result<T, String>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceEndpoint {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MagpieEndpoint {
    pub base_url: String,
    pub token: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServicesForm {
    pub llm: ServiceEndpoint,
    pub transcribe: ServiceEndpoint,
    pub images: ServiceEndpoint,
    pub search: ServiceEndpoint,
    pub magpie: MagpieEndpoint,
    pub voice: ServiceEndpoint,
    pub cua: ServiceEndpoint,
    pub prediction: ServiceEndpoint,
    pub dictation: ServiceEndpoint,
}
fn read_endpoint(value: Option<&Value>) -> ServiceEndpoint {
    ServiceEndpoint {
        base_url: jstr(value, "base_url"),
        api_key: jstr(value, "api_key"),
        model: jstr(value, "model"),
    }
}
pub fn load_services_form(path: &Path) -> Res<ServicesForm> {
    let text = read_optional_text(path)?;
    load_services_form_from_text(&text)
}
/// 从 JSON 文本解析服务接口表单；空文本按默认空表单处理。
pub fn load_services_form_from_text(text: &str) -> Res<ServicesForm> {
    if text.trim().is_empty() {
        return Ok(ServicesForm::default());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("服务配置 JSON 解析失败：{e}"))?;
    if !value.is_object() {
        return Err("服务配置根节点必须是 JSON 对象".into());
    }
    let magpie = value.get("magpie");
    Ok(ServicesForm {
        llm: read_endpoint(value.get("llm")),
        transcribe: read_endpoint(value.get("transcribe")),
        images: read_endpoint(value.get("images")),
        search: read_endpoint(value.get("search")),
        magpie: MagpieEndpoint {
            base_url: jstr(magpie, "base_url"),
            token: jstr(magpie, "token"),
        },
        voice: read_endpoint(value.get("voice")),
        cua: read_endpoint(value.get("cua")),
        prediction: read_endpoint(value.get("prediction")),
        dictation: read_endpoint(value.get("dictation")),
    })
}

/// 把表单相对基线 `base` 的改动合并进原 JSON 文本；保留 `_readme`、未知顶层键与块内未知字段。
pub fn apply_services_form(
    doc_text: &str,
    base: &ServicesForm,
    form: &ServicesForm,
) -> Res<String> {
    crate::merge::apply_services_form_diff(doc_text, base, form)
}

/// 读最新 `fake_services.json`、按基线合并、备份并写回；返回（备份路径，写后全文）。
pub fn save_services_form(
    path: &Path,
    base: &ServicesForm,
    form: &ServicesForm,
) -> Res<(Option<PathBuf>, String)> {
    let text = read_optional_text(path)?;
    let output = apply_services_form(&text, base, form)?;
    let backup = write_with_backup(path, &output).map_err(|e| e.to_string())?;
    Ok((backup, output))
}

/// 已打开「改用其他家的接口」但 `base_url` 为空的服务键（保存前校验，避免存成「开着但重启变关」）。
pub fn custom_without_url(
    form: &ServicesForm,
    custom: &std::collections::HashSet<String>,
) -> Vec<String> {
    let eps = [
        ("llm", &form.llm),
        ("transcribe", &form.transcribe),
        ("images", &form.images),
        ("search", &form.search),
        ("voice", &form.voice),
        ("cua", &form.cua),
        ("prediction", &form.prediction),
        ("dictation", &form.dictation),
    ];
    let mut out: Vec<String> = eps
        .iter()
        .filter(|(key, ep)| custom.contains(*key) && ep.base_url.trim().is_empty())
        .map(|(key, _)| (*key).to_string())
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("codexs-ui-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }

    #[test]
    fn services_form_roundtrip_preserves_unknown_keys() {
        let dir = temp_dir("svc");
        let path = dir.join("fake_services.json");
        let src = r#"{"_readme":"keep","llm":{"base_url":"","api_key":"","model":"","extra":1},"custom":{"x":true},"magpie":{"base_url":"http://127.0.0.1:3425","token":"magpie"},"skydive":{"extra":1},"voice":{"extra":2},"cua":{"extra":3},"prediction":{"extra":4},"dictation":{"extra":5}}"#;
        std::fs::write(&path, src).expect("应能写临时文件");
        let bare = dir.join("bare.json");
        std::fs::write(&bare, r#"{"llm":{"base_url":""}}"#).expect("应能写临时文件");
        let empty =
            load_services_form(&bare).expect("应能读取无 voice/cua/prediction/dictation 的配置");
        assert_eq!(empty.voice, ServiceEndpoint::default());
        assert_eq!(empty.cua, ServiceEndpoint::default());
        assert_eq!(empty.prediction, ServiceEndpoint::default());
        assert_eq!(empty.dictation, ServiceEndpoint::default());
        let mut form = load_services_form(&path).expect("应能读取服务表单");
        let base = form.clone();
        assert_eq!(form.magpie.token, "magpie");
        assert_eq!(form.voice, ServiceEndpoint::default());
        assert_eq!(form.cua, ServiceEndpoint::default());
        assert_eq!(form.prediction, ServiceEndpoint::default());
        assert_eq!(form.dictation, ServiceEndpoint::default());
        form.llm.base_url = "https://api.example.test/v1".into();
        form.transcribe.model = "whisper-1".into();
        form.voice.base_url = "https://voice.example.test".into();
        form.voice.api_key = "voice-token".into();
        form.voice.model = "gpt-live-1.1-codex".into();
        form.cua.base_url = "https://cua.example.test".into();
        form.cua.api_key = "cua-token".into();
        form.cua.model = "gpt-realtime-1.5".into();
        form.prediction.base_url = "https://prediction.example.test".into();
        form.prediction.api_key = "pred-token".into();
        form.prediction.model = "gpt-5-mini".into();
        form.dictation.base_url = "https://dictation.example.test".into();
        form.dictation.api_key = "dict-token".into();
        form.dictation.model = "gpt-4o-transcribe".into();
        let (backup, _text) = save_services_form(&path, &base, &form).expect("应能保存");
        assert!(backup.is_some(), "应生成备份");
        let text = std::fs::read_to_string(&path).expect("应能读回");
        let saved: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        assert_eq!(saved["_readme"], "keep");
        assert_eq!(saved["custom"]["x"], true);
        assert_eq!(saved["llm"]["extra"], 1);
        assert_eq!(saved["llm"]["base_url"], "https://api.example.test/v1");
        assert_eq!(saved["transcribe"]["model"], "whisper-1");
        assert_eq!(
            saved["skydive"],
            serde_json::json!({"extra": 1}),
            "services_form 不再读写 skydive 块，原样保留给 Skydive 页管理"
        );
        assert_eq!(saved["voice"]["base_url"], "https://voice.example.test");
        assert_eq!(saved["voice"]["api_key"], "voice-token");
        assert_eq!(saved["voice"]["model"], "gpt-live-1.1-codex");
        assert_eq!(saved["voice"]["extra"], 2);
        assert_eq!(saved["cua"]["base_url"], "https://cua.example.test");
        assert_eq!(saved["cua"]["api_key"], "cua-token");
        assert_eq!(saved["cua"]["model"], "gpt-realtime-1.5");
        assert_eq!(saved["cua"]["extra"], 3);
        assert_eq!(
            saved["prediction"]["base_url"],
            "https://prediction.example.test"
        );
        assert_eq!(saved["prediction"]["api_key"], "pred-token");
        assert_eq!(saved["prediction"]["model"], "gpt-5-mini");
        assert_eq!(saved["prediction"]["extra"], 4);
        assert_eq!(
            saved["dictation"]["base_url"],
            "https://dictation.example.test"
        );
        assert_eq!(saved["dictation"]["api_key"], "dict-token");
        assert_eq!(saved["dictation"]["model"], "gpt-4o-transcribe");
        assert_eq!(saved["dictation"]["extra"], 5);
        let reloaded = load_services_form(&path).expect("应能再读");
        assert_eq!(reloaded.llm.base_url, "https://api.example.test/v1");
        assert_eq!(reloaded.voice, form.voice);
        assert_eq!(reloaded.cua, form.cua);
        assert_eq!(reloaded.prediction, form.prediction);
        assert_eq!(reloaded.dictation, form.dictation);
        let created =
            apply_services_form("{}", &ServicesForm::default(), &form).expect("空文档应能应用");
        let created: Value = serde_json::from_str(&created).expect("应为合法 JSON");
        assert!(
            created.get("skydive").is_none(),
            "services_form 不应创建或改写 skydive 块"
        );
        assert!(apply_services_form("not json", &base, &form).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn custom_without_url_flags_only_on_without_base_url() {
        let mut form = ServicesForm::default();
        let mut custom = std::collections::HashSet::new();
        custom.insert("prediction".to_string());
        assert_eq!(
            custom_without_url(&form, &custom),
            vec!["prediction".to_string()],
            "开了开关但没填地址应报出"
        );
        form.prediction.base_url = "http://127.0.0.1:1/v1".into();
        assert!(custom_without_url(&form, &custom).is_empty());
        form.prediction.base_url.clear();
        custom.remove("prediction");
        assert!(
            custom_without_url(&form, &custom).is_empty(),
            "关闭开关后清空地址不应误报"
        );
    }
}
