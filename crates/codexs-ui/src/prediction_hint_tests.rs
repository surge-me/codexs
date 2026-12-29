//! prediction_hint 的单元测试：模型提供方门槛提示行文案。

use super::{PREDICTION_PROVIDER, prediction_provider_line};

#[test]
fn provider_constant_is_openai() {
    assert_eq!(PREDICTION_PROVIDER, "openai");
}

#[test]
fn openai_provider_is_usable() {
    let line = prediction_provider_line(Some("openai"));
    assert!(line.contains("openai"), "line={line}");
    assert!(line.contains("可用输入框预测"), "line={line}");
    assert!(line.contains("迁移旧线程到 openai"), "line={line}");
    assert!(
        line.contains("codexs threads migrate-provider"),
        "line={line}"
    );
    assert!(!line.contains("scripts/"), "line={line}");
    // 前后空白按同一提供方处理。
    assert_eq!(prediction_provider_line(Some("  openai ")), line);
}

#[test]
fn empty_provider_means_default_openai() {
    let line = prediction_provider_line(Some(""));
    assert!(line.contains("未设置"), "line={line}");
    assert!(line.contains("默认 openai"), "line={line}");
    assert_eq!(prediction_provider_line(Some("   ")), line);
}

#[test]
fn missing_provider_form_reports_unread() {
    let line = prediction_provider_line(None);
    assert!(line.contains("未读取到"), "line={line}");
    assert!(line.contains("openai"), "line={line}");
    assert!(
        line.contains("codexs threads migrate-provider"),
        "line={line}"
    );
    assert!(
        !line.contains("按钮"),
        "未读取到配置时不指向页面按钮：line={line}"
    );
    assert!(!line.contains("可用输入框预测"), "line={line}");
}

#[test]
fn other_provider_explains_thread_gate() {
    let line = prediction_provider_line(Some("magpie"));
    assert!(line.contains("magpie"), "line={line}");
    assert!(line.contains("不会预测"), "line={line}");
    assert!(
        line.contains("先把默认提供方改成 openai 才会出现「迁移旧线程到 openai」按钮"),
        "line={line}"
    );
    assert!(line.contains("旧 magpie 线程保持原提供方"), "line={line}");
    assert!(
        line.contains("codexs threads migrate-provider"),
        "line={line}"
    );
    assert!(!line.contains("scripts/"), "line={line}");
    assert!(!line.contains("可用输入框预测"), "line={line}");
}
