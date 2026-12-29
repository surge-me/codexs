//! 输入框预测的模型提供方门槛提示。
//!
//! 客户端 26.1218.6710.0 的本地线程走 Electron 主进程 cumberbatch 原生预测：主进程
//! `runPrediction` 先取 `thread/resume` 的 `modelProvider`，`"openai" !== modelProvider`
//! 即判 `unsupported_provider` 并返回 null。提供方随线程持久化：改 `config.toml` 的
//! `model_provider` 只影响新建线程；旧线程保持原提供方（在桌面端打开/恢复不会改写），
//! 要让旧线程参与预测须迁移提供方（本页「迁移旧线程到 openai」按钮或 `codexs threads migrate-provider`）。

use egui::{Label, Ui};

use crate::theme;

/// 客户端 cumberbatch 预测要求的线程模型提供方。
pub(crate) const PREDICTION_PROVIDER: &str = "openai";

/// 预测区「模型提供方」提示行；`provider` 为 `config.toml` 的 `model_provider`
/// （`None` 表示表单未读取到）。
pub(crate) fn prediction_provider_line(provider: Option<&str>) -> String {
    match provider.map(str::trim) {
        None => {
            "模型提供方：未读取到（本地线程预测要求 openai；旧 magpie 线程可用 `codexs threads migrate-provider` 迁移）".to_string()
        }
        Some("") => {
            "模型提供方：未设置（默认 openai；本地线程可用输入框预测；旧 magpie 线程需用「迁移旧线程到 openai」按钮或 `codexs threads migrate-provider` 迁移）".to_string()
        }
        Some(PREDICTION_PROVIDER) => {
            "模型提供方：openai（本地线程可用输入框预测；旧 magpie 线程需用「迁移旧线程到 openai」按钮或 `codexs threads migrate-provider` 迁移）".to_string()
        }
        Some(other) => format!(
            "模型提供方：{other}（客户端只对 openai 提供方的线程预测；当前配置下新建线程仍为 {other}，不会预测；先把默认提供方改成 openai 才会出现「迁移旧线程到 openai」按钮，旧 {other} 线程保持原提供方，可用该按钮或 `codexs threads migrate-provider` 迁移为 openai）"
        ),
    }
}

/// 在预测三开关下方渲染「模型提供方」提示行（带悬停说明）。
pub(crate) fn provider_note(ui: &mut Ui, t: &theme::Theme, ready: bool, provider: Option<&str>) {
    let note = ui.add(Label::new(theme::weak(
        t,
        prediction_provider_line(provider),
    )));
    let tip = if ready {
        "三处开关都已打开；要关闭任意一处，直接切换上面的开关；若预测仍未出现，可重启 Codex 桌面端"
    } else {
        "三处开关还缺上面的开关；模型提供方门槛见本行文字；若预测仍未出现，可重启 Codex 桌面端"
    };
    theme::tip(note, t, tip);
}

#[cfg(test)]
#[path = "prediction_hint_tests.rs"]
mod tests;
