//! 「模型与接口」页的服务区：Codex 各服务的模型接口（OpenAI 兼容地址、将请求预览、预测三开关状态）。
//!
//! 渲染函数在 `pages_services/view.rs`（`mod view;`）；本文件保留文案常量、纯函数与单测。
//! 接口地址规则与服务器 `openai_url.rs` 保持一致：填根地址、带 `/v1` 的地址或完整接口地址都能拼出最终请求 URL。

mod view;

use std::collections::HashSet;

use crate::actions::{self, ServiceEndpoint};
use crate::feature_switches;

pub(crate) use view::services_section;

/// 区块顶部「说明」。
pub(crate) const INTRO: &str = "Codex 有些服务直接调用 OpenAI 自家的模型接口。每个服务都能单独选：Codex 原生（由 Codexs 本地处理）或改用其他家的接口（填标准 OpenAI 兼容地址即可，Codexs 自动补全路径并转换协议）。各服务互不影响，与上面主模型是否用原生模型无关";
/// 接口地址字段的可见说明。
pub(crate) const BASE_DESC: &str = "OpenAI 兼容接口地址，例如 https://api.openai.com/v1 或 http://127.0.0.1:3425（填根地址、带 /v1 的地址或完整接口地址都行，Codexs 会自动补全）";
/// 密钥字段的可见说明。
pub(crate) const KEY_DESC: &str = "API Key，作为 Authorization: Bearer 发送；留空表示不带";
/// 服务接口来源开关的可见说明。
pub(crate) const SOURCE_DESC: &str =
    "开 = 把这类请求交给下面填写的 OpenAI 兼容接口；关 = 用 Codex 原生（Codexs 本地处理）";
/// 保存后生效提示（行尾悬停）。
pub(crate) const SAVE_TIP: &str =
    "改完点右上角『保存全部改动』，保存后自动通知本地服务重载，立即生效";
/// cua 的专有通道说明。
pub(crate) const PROPRIETARY_NOTE: &str = "OpenAI 专有通道：只有 OpenAI 官方服务支持，普通 OpenAI 兼容 key 一般用不了，建议保持关闭或留空";
/// 听写流式的额外说明。
pub(crate) const DICTATION_NOTE: &str = "需要接口支持 OpenAI Realtime 转写（gpt-4o-transcribe / gpt-4o-mini-transcribe 这类模型）；不支持时会自动改用普通转写接口（/v1/audio/transcriptions），松手后整段出字";
/// 预测相关桌面端开关键名。
pub(crate) const PREDICTION_DESKTOP_KEY: &str = "composer-predictions-enabled";
/// 服务端预测开关对应的响应文件名。
const PREDICTION_SERVER_FILE: &str = "wham_predictions_config.json";
/// 模型行通用提示（预测以外服务）。
pub(crate) const MODEL_NOTE: &str = "模型留空则不指定模型名称";
/// 预测服务的模型行提示：模型必填。
pub(crate) const PREDICTION_MODEL_NOTE: &str = "模型必填：留空保存后预测接口会返回 503（未填模型）";
/// 预测三行的可见文案（标题、说明、键名提示、补充说明），供渲染与文案扫描共用。
#[rustfmt::skip]
pub(crate) const PREDICTION_ROWS_COPY: [[&str; 4]; 3] = [
    ["桌面端「输入框预测」", "写入 Codex 配置的桌面端开关；重启 Codex 后生效", "[desktop] · composer-predictions-enabled", "保存时先自动备份；写入 Codex 配置，重启 Codex 后生效"],
    ["服务端开关「输入框预测」", "Codexs 本地返回预测配置的开关", "wham_predictions_config.json · is_enabled", "保存时先自动备份，保存后自动通知本地服务重载，立即生效"],
    ["功能开关「输入框预测」", "Codex 客户端判断是否预测的总开关", "Statsig gate · 4290031608", "保存时先自动备份，保存后自动通知本地服务重载，立即生效"],
];
/// 模型列表上游（magpie）折叠块的可见文案，供渲染与文案扫描共用。
pub(crate) const MAGPIE_TITLE: &str = "模型列表上游";
pub(crate) const MAGPIE_DESC: &str = "模型列表上游地址，如 https://example.com";
pub(crate) const MAGPIE_PH: &str = "https://example.com";
pub(crate) const MAGPIE_TOKEN_DESC: &str = "访问令牌，留空表示不使用";

/// 单个服务的文案规格（标题、模型说明与占位符）。
struct SvcSpec {
    key: &'static str,
    title: &'static str,
    model_desc: &'static str,
    model_ph: &'static str,
}

const TRANSCRIBE: SvcSpec = SvcSpec {
    key: "transcribe",
    title: "听写转写（语音转文字）",
    model_desc: "转写模型，例如 whisper-1、gpt-4o-transcribe",
    model_ph: "whisper-1",
};
const VOICE: SvcSpec = SvcSpec {
    key: "voice",
    title: "实时语音（通话）",
    model_desc: "实时语音模型，例如 gpt-realtime；留空则用客户端请求的模型",
    model_ph: "gpt-realtime",
};
const CUA: SvcSpec = SvcSpec {
    key: "cua",
    title: "电脑操控实时通道",
    model_desc: "模型名；一般留空",
    model_ph: "一般留空",
};
/// Skydive 已迁到独立页面：本页只保留一行说明与跳转按钮。
pub(crate) const SKYDIVE_HANDOFF_TITLE: &str = "Skydive（电脑操控助手）";
pub(crate) const SKYDIVE_HANDOFF_DESC: &str = "已移至「Skydive」页配置";
pub(crate) const SKYDIVE_GOTO_LABEL: &str = "去 Skydive 页";
pub(crate) const SKYDIVE_GOTO_TIP: &str = "打开「Skydive」页，配置运行模式、主控模型、语音识别（ASR）、安全审查 Guardian、默认思考强度与速度";
const PREDICTION: SvcSpec = SvcSpec {
    key: "prediction",
    title: "输入框预测",
    model_desc: "预测用的对话模型，例如 gpt-4o-mini；必填",
    model_ph: "gpt-4o-mini",
};
const DICTATION: SvcSpec = SvcSpec {
    key: "dictation",
    title: "听写流式（边说边出字）",
    model_desc: "转写模型，例如 gpt-4o-mini-transcribe；留空默认 gpt-4o-mini-transcribe",
    model_ph: "gpt-4o-mini-transcribe",
};
const IMAGES: SvcSpec = SvcSpec {
    key: "images",
    title: "图像生成 / 编辑",
    model_desc: "图像模型，例如 gpt-image-1；留空则用请求里的模型",
    model_ph: "gpt-image-1",
};

/// 去掉末尾 `/` 后按 `/v1` 规则拼出最终上游 URL（保留原 query）。
/// 与 `crates/codexs-server/src/openai_url.rs::openai_url` 语义一致。
pub(crate) fn openai_url(base: &str, suffix: &str) -> String {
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
/// 与 `openai_url.rs::append_query` 语义一致。
pub(crate) fn append_query(url: &str, pair: &str) -> String {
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

/// 图像接口的最终 URL：生成 → `/images/generations`，编辑 → `/images/edits`；
/// 地址若以另一个图像端点结尾（用户粘了生成地址却要编辑），替换尾段而不是再叠一层 `/v1`。
pub(crate) fn openai_images_url(base: &str, edits: bool) -> String {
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

/// 预览里把 `http://` / `https://` 显示为 `ws://` / `wss://`；已是 ws/wss 或其它 scheme 原样保留。
pub(crate) fn http_to_ws(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" => format!("ws://{rest}"),
        "https" => format!("wss://{rest}"),
        _ => url.to_string(),
    }
}

/// 服务折叠标题：已填接口地址（magpie 为地址或令牌）时追加「 · 已配置」。
pub(crate) fn svc_title(name: &str, configured: bool) -> String {
    if configured {
        format!("{name} · 已配置")
    } else {
        name.to_string()
    }
}

/// 服务是否走「其他家的接口」：填了接口地址，或本次会话里已切到其他家。
pub(crate) fn svc_is_custom(base_url: &str, flagged: bool) -> bool {
    !base_url.trim().is_empty() || flagged
}

/// 「当前：Codex 原生」时各服务的本地行为说明。
pub(crate) fn svc_native_note(key: &str) -> &'static str {
    match key {
        "transcribe" => "不转发：Codexs 本地返回空文字（等于不转写）",
        "voice" => "不转发：Codexs 本地返回 503",
        "cua" => "不转发：Codexs 本地返回 503（OpenAI 专有通道，第三方一般没有）",
        "prediction" => "不转发：Codexs 本地返回 503（客户端当作没有预测）",
        "dictation" => "不转发：Codexs 本地直接结束听写连接",
        "images" => "不转发：Codexs 本地返回 503",
        _ => "",
    }
}

/// 模型行提示：预测服务必填（留空保存后接口返回 503），其它服务留空不指定模型。
pub(crate) fn model_note(key: &str) -> &'static str {
    if key == "prediction" {
        PREDICTION_MODEL_NOTE
    } else {
        MODEL_NOTE
    }
}

/// 「将请求」预览文本：与服务器实际拼出的上游 URL 一致；`base` 为空时提示未填写。
pub(crate) fn preview_for(key: &str, ep: &ServiceEndpoint) -> String {
    let base = ep.base_url.trim();
    if base.is_empty() {
        return "未填写接口地址".to_string();
    }
    match key {
        "transcribe" => format!("POST {}", openai_url(base, "/audio/transcriptions")),
        "prediction" => {
            let url = openai_url(base, "/chat/completions");
            if ep.model.trim().is_empty() {
                format!("POST {url}（未填模型）")
            } else {
                format!("POST {url}")
            }
        }
        "images" => format!(
            "POST {} 与 POST {}",
            openai_images_url(base, false),
            openai_images_url(base, true)
        ),
        "voice" => format!(
            "POST {}（WebRTC 语音通话，SDP 协商）",
            openai_url(base, "/realtime/calls")
        ),
        "dictation" => {
            let ws = http_to_ws(&openai_url(base, "/realtime"));
            format!("WebSocket {}", append_query(&ws, "intent=transcription"))
        }
        "cua" => format!(
            "POST {}/realtime/cua（原样转发）",
            base.trim_end_matches('/')
        ),
        _ => String::new(),
    }
}

/// magpie（模型列表上游）的「将请求」预览文本。
pub(crate) fn magpie_preview(base: &str) -> String {
    let base = base.trim();
    if base.is_empty() {
        return "未填写接口地址".to_string();
    }
    format!(
        "GET {}/backend-api/codex/models?client_version=0.180.0",
        base.trim_end_matches('/')
    )
}

/// 预测三开关状态文本（纯函数，便于单测）：
/// 桌面端 `composer-predictions-enabled`、服务端 `wham_predictions_config.json`、Statsig gate `4290031608`。
pub(crate) fn prediction_toggle_lines(
    desktop: Result<Option<bool>, String>,
    server: Option<Result<bool, String>>,
    gate: Option<Result<bool, String>>,
) -> [String; 3] {
    let desktop_line = match desktop {
        Ok(Some(true)) => "桌面端设置「输入框预测」：已设置：开".to_string(),
        Ok(Some(false)) => {
            "桌面端设置「输入框预测」：已设置：关（到「客户端配置」页打开）".to_string()
        }
        Ok(None) => "桌面端设置「输入框预测」：未设置（默认开）".to_string(),
        Err(_) => "桌面端设置「输入框预测」：读取失败".to_string(),
    };
    let server_line = match server {
        None => "服务端开关「输入框预测」：未加载（到「官方功能开关」页刷新）".to_string(),
        Some(Ok(true)) => "服务端开关「输入框预测」：开".to_string(),
        Some(Ok(false)) => "服务端开关「输入框预测」：关（到「官方功能开关」页打开）".to_string(),
        Some(Err(e)) => format!("服务端开关「输入框预测」：读取失败：{e}"),
    };
    let gate_line = match gate {
        None => "Statsig 开关 4290031608：未加载（到「官方功能开关」页刷新）".to_string(),
        Some(Ok(true)) => "Statsig 开关 4290031608：开".to_string(),
        Some(Ok(false)) => {
            "Statsig 开关 4290031608：关（到「官方功能开关」页 →「Codex 专属功能」→「输入框预测」打开）"
                .to_string()
        }
        Some(Err(_)) => "Statsig 开关 4290031608：读取失败".to_string(),
    };
    [desktop_line, server_line, gate_line]
}

/// 服务端预测开关在 [`feature_switches::SERVER_SWITCHES`] 里的下标。
pub(crate) fn prediction_server_index() -> Option<usize> {
    feature_switches::SERVER_SWITCHES
        .iter()
        .position(|sw| sw.files.contains(&PREDICTION_SERVER_FILE))
}

/// 还缺哪几处预测开关：桌面端未设置（`None`）视为默认开、不算缺；读取失败与未加载快照都算缺。
pub(crate) fn missing_prediction_switches(
    desktop: Result<Option<bool>, String>,
    server: Result<bool, String>,
    gate: Option<Result<bool, String>>,
) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if !matches!(desktop, Ok(Some(true)) | Ok(None)) {
        missing.push(feature_switches::PREDICTION_PART_DESKTOP);
    }
    if !matches!(server, Ok(true)) {
        missing.push(feature_switches::PREDICTION_PART_SERVER);
    }
    if !matches!(gate, Some(Ok(true))) {
        missing.push(feature_switches::PREDICTION_PART_GATE);
    }
    missing
}

/// 三处预测开关是否都已确认打开。
pub(crate) fn prediction_ready(
    desktop: Result<Option<bool>, String>,
    server: Result<bool, String>,
    gate: Option<Result<bool, String>>,
) -> bool {
    missing_prediction_switches(desktop, server, gate).is_empty()
}

/// 在 `CodexForm.desktop` 里新增或覆盖 `composer-predictions-enabled`。
pub(crate) fn set_desktop_switch(form: &mut actions::CodexForm, value: bool) {
    match form
        .desktop
        .iter_mut()
        .find(|(key, _)| key == PREDICTION_DESKTOP_KEY)
    {
        Some(slot) => slot.1 = value,
        None => form
            .desktop
            .push((PREDICTION_DESKTOP_KEY.to_string(), value)),
    }
}

/// 「当前：Codex 原生」短句（各服务折叠块内常驻；完整本地行为说明进悬停 tip）。
pub(crate) const NATIVE_SHORT: &str = "当前：Codex 原生（不转发）";

/// 已配置的服务数（6 个服务填了接口地址或本次会话切到其他家，加上 magpie 填了地址或令牌）。
pub(crate) fn configured_service_count(
    form: &actions::ServicesForm,
    custom: &HashSet<String>,
) -> usize {
    let services = [
        ("transcribe", &form.transcribe),
        ("voice", &form.voice),
        ("dictation", &form.dictation),
        ("prediction", &form.prediction),
        ("images", &form.images),
        ("cua", &form.cua),
    ];
    let mut count = services
        .iter()
        .filter(|(key, ep)| svc_is_custom(&ep.base_url, custom.contains(*key)))
        .count();
    if !form.magpie.base_url.trim().is_empty() || !form.magpie.token.trim().is_empty() {
        count += 1;
    }
    count
}

#[cfg(test)]
#[path = "pages_services_tests.rs"]
mod tests;
