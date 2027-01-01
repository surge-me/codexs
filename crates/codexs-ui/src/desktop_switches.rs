//! `config.toml` `[desktop]` 段布尔开关目录与渲染。
//!
//! 来源：`docs/specs/feature-switch-inventory.md` §7.3（60 个布尔开关）与 §7.4（相关键）。

use egui::Ui;

use crate::actions::CodexForm;
use crate::codex_switch_save::{CodexSwitchChange, CodexSwitchSection};
use crate::ff_ui;
use crate::theme::{self, Theme};

pub(crate) struct DesktopSwitch {
    pub key: &'static str,
    pub default: bool,
    pub label: &'static str,
    pub desc: &'static str,
    pub related: bool,
}

/// §7.3 的 60 个布尔开关：§7.4 相关键排在前（`composer-predictions-enabled` 排第一），其余按原表顺序。
///
/// §7.3 的模板键 `browser-family-enabled:${t}` 在 config.toml 里实际写作 `browser-family-enabled:edge`
/// （见盘点 §7.5），目录用具体键以便读取现有值并写回；含 `:` 的键经 `files::set_toml_path` 会由
/// toml_edit 自动加引号，往返测试见 `actions.rs::codex_form_desktop_colon_key_roundtrips`。
pub(crate) const DESKTOP_SWITCHES: &[DesktopSwitch] = &[
    DesktopSwitch {
        key: "composer-predictions-enabled",
        default: true,
        label: "输入框预测",
        desc: "预测用户下一条消息（默认开）",
        related: true,
    },
    DesktopSwitch {
        key: "composer-spell-check",
        default: true,
        label: "输入框拼写检查",
        desc: "桌面输入框检查拼写",
        related: true,
    },
    DesktopSwitch {
        key: "composerPlainTextMode",
        default: false,
        label: "输入框纯文本模式",
        desc: "输入框与已发消息按纯文本显示 Markdown/链接",
        related: true,
    },
    DesktopSwitch {
        key: "show-context-window-usage",
        default: false,
        label: "显示上下文用量",
        desc: "在输入框显示上下文窗口用量",
        related: true,
    },
    DesktopSwitch {
        key: "show-educational-tips",
        default: true,
        label: "显示教学提示",
        desc: "在输入框上方显示教学提示",
        related: true,
    },
    DesktopSwitch {
        key: "browser-family-enabled:edge",
        default: true,
        label: "浏览器引用（按浏览器族）",
        desc: "在输入框显示对应浏览器的引用（如 edge）",
        related: true,
    },
    DesktopSwitch {
        key: "dictationAlwaysShowLiveTranscription",
        default: false,
        label: "听写实时转写",
        desc: "听写开始时始终显示实时转写",
        related: true,
    },
    DesktopSwitch {
        key: "dictationPlaybackDuckingEnabled",
        default: true,
        label: "听写压低其他音量",
        desc: "听写时降低其他应用音量",
        related: true,
    },
    DesktopSwitch {
        key: "dictationSoundsEnabled",
        default: true,
        label: "听写提示音",
        desc: "听写开始/结束时播放提示音",
        related: true,
    },
    DesktopSwitch {
        key: "realtimeVoiceScreenContextEnabled",
        default: true,
        label: "实时语音屏幕上下文",
        desc: "实时语音在用户提到屏幕内容时查看前台应用",
        related: true,
    },
    DesktopSwitch {
        key: "ambient-suggestions-enabled",
        default: true,
        label: "环境建议",
        desc: "首页显示环境感知的建议",
        related: true,
    },
    DesktopSwitch {
        key: "computerUseAlwaysHidePictureInPicture",
        default: false,
        label: "电脑操控隐藏小窗",
        desc: "电脑操控时总是隐藏画中画",
        related: true,
    },
    DesktopSwitch {
        key: "toys-audio-visualizer-enabled",
        default: false,
        label: "音频可视化",
        desc: "会话导航栏响应系统播放音频",
        related: true,
    },
    DesktopSwitch {
        key: "agent-usage-reset-enabled",
        default: false,
        label: "用量重置",
        desc: "允许在用户明确授权后使用用量重置",
        related: false,
    },
    DesktopSwitch {
        key: "appshotAlwaysSendToMini",
        default: false,
        label: "截图优先发给 Mini",
        desc: "全局快捷键截图时优先发给 Mini",
        related: false,
    },
    DesktopSwitch {
        key: "appshotSoundEnabled",
        default: true,
        label: "截图音效",
        desc: "截图时播放提示音",
        related: false,
    },
    DesktopSwitch {
        key: "autoInstallUpdatesWhenIdle",
        default: false,
        label: "空闲自动更新",
        desc: "电脑空闲时自动重启安装更新",
        related: false,
    },
    DesktopSwitch {
        key: "avatar-overlay-pet-visible",
        default: true,
        label: "显示桌宠",
        desc: "在悬浮控件上方显示 Codex 宠物",
        related: false,
    },
    DesktopSwitch {
        key: "browser-annotation-markers-visible",
        default: true,
        label: "网页批注标记",
        desc: "在浏览器页面显示已保存批注标记",
        related: false,
    },
    DesktopSwitch {
        key: "browser-download-prompt-enabled",
        default: false,
        label: "下载询问路径",
        desc: "手动下载时询问保存位置",
        related: false,
    },
    DesktopSwitch {
        key: "browser-extensions-toolbar-visible",
        default: true,
        label: "扩展工具栏按钮",
        desc: "在浏览器工具栏固定扩展按钮",
        related: false,
    },
    DesktopSwitch {
        key: "browser-show-device-toolbar-in-new-tabs",
        default: false,
        label: "新标签设备工具栏",
        desc: "新标签页显示设备模拟工具栏",
        related: false,
    },
    DesktopSwitch {
        key: "browser-show-full-url",
        default: false,
        label: "显示完整网址",
        desc: "内置浏览器地址栏显示完整 URL",
        related: false,
    },
    DesktopSwitch {
        key: "chronicle-menu-bar-indicator-enabled",
        default: true,
        label: "菜单栏录制指示",
        desc: "macOS 菜单栏显示 Computer History 录制指示",
        related: false,
    },
    DesktopSwitch {
        key: "code-navigation-enabled",
        default: true,
        label: "代码导航",
        desc: "允许代码导航启动语言服务器",
        related: false,
    },
    DesktopSwitch {
        key: "codex-micro-lights-off-when-locked",
        default: false,
        label: "锁屏关闭 Micro 灯",
        desc: "电脑锁定时关闭 Micro 灯光",
        related: false,
    },
    DesktopSwitch {
        key: "codex-micro-single-tap-agent-keys",
        default: false,
        label: "Micro 单击代理键",
        desc: "单击 Micro 代理键直接打开会话",
        related: false,
    },
    DesktopSwitch {
        key: "debug-chrome-pages-enabled",
        default: false,
        label: "调试页",
        desc: "允许 Browser Use 打开受信任的 chrome:// 诊断页",
        related: false,
    },
    DesktopSwitch {
        key: "default-mode-request-user-input-enabled",
        default: true,
        label: "默认模式可提问",
        desc: "非 Plan 模式下 Codex 可向用户提问",
        related: false,
    },
    DesktopSwitch {
        key: "default-workspace-full-view",
        default: false,
        label: "默认全宽工作区",
        desc: "新任务默认以全宽工作区打开",
        related: false,
    },
    DesktopSwitch {
        key: "external-agent-import-sync-enabled",
        default: false,
        label: "外部代理导入同步",
        desc: "自动保持已导入内容同步",
        related: false,
    },
    DesktopSwitch {
        key: "focus-completed-responses",
        default: false,
        label: "聚焦完成回复",
        desc: "回复完成后焦点移到回复开头",
        related: false,
    },
    DesktopSwitch {
        key: "gateway_auto_reauth",
        default: true,
        label: "网关自动重新登录",
        desc: "网关需要重认证时自动打开浏览器登录",
        related: false,
    },
    DesktopSwitch {
        key: "git-always-force-push",
        default: false,
        label: "总是强制推送",
        desc: "Codex 总是强制推送分支",
        related: false,
    },
    DesktopSwitch {
        key: "git-create-pull-request-as-draft",
        default: true,
        label: "默认草稿 PR",
        desc: "创建 Pull Request 时默认草稿",
        related: false,
    },
    DesktopSwitch {
        key: "keepRemoteControlAwakeWhilePluggedIn",
        default: false,
        label: "远程控制保持唤醒",
        desc: "插电时远程控制保持电脑唤醒",
        related: false,
    },
    DesktopSwitch {
        key: "latex-auto-compile",
        default: true,
        label: "LaTeX 自动编译",
        desc: "编辑 LaTeX 时自动编译",
        related: false,
    },
    DesktopSwitch {
        key: "learningModeEnabled",
        default: false,
        label: "学习模式",
        desc: "回复使用学习模式阅读辅助",
        related: false,
    },
    DesktopSwitch {
        key: "learningModePlainLanguageReplies",
        default: false,
        label: "学习模式通俗语言",
        desc: "新回复使用通俗语言",
        related: false,
    },
    DesktopSwitch {
        key: "learningModeReadingGuide",
        default: false,
        label: "学习模式阅读引导",
        desc: "回复显示段落阅读引导",
        related: false,
    },
    DesktopSwitch {
        key: "learningModeSpeakReplies",
        default: false,
        label: "学习模式朗读",
        desc: "输入后朗读回复",
        related: false,
    },
    DesktopSwitch {
        key: "mac-menu-bar-enabled",
        default: true,
        label: "macOS 菜单栏",
        desc: "显示 macOS 菜单栏图标",
        related: false,
    },
    DesktopSwitch {
        key: "mcp_startup_authentication",
        default: false,
        label: "MCP 启动认证",
        desc: "启动时提示 MCP 认证",
        related: false,
    },
    DesktopSwitch {
        key: "notifications-dot-enabled",
        default: true,
        label: "Dot 消息通知",
        desc: "显示 Dot 消息通知",
        related: false,
    },
    DesktopSwitch {
        key: "notifications-permissions-enabled",
        default: true,
        label: "权限通知",
        desc: "显示权限请求通知",
        related: false,
    },
    DesktopSwitch {
        key: "notifications-questions-enabled",
        default: true,
        label: "提问通知",
        desc: "显示提问通知",
        related: false,
    },
    DesktopSwitch {
        key: "pagesFullWidth",
        default: false,
        label: "Pages 全宽",
        desc: "Pages 查看器使用全宽",
        related: false,
    },
    DesktopSwitch {
        key: "pagesSmartPunctuationEnabled",
        default: true,
        label: "Pages 智能标点",
        desc: "在 Pages 输入时自动转换引号/破折号/箭头等",
        related: false,
    },
    DesktopSwitch {
        key: "preventSleepWhileRunning",
        default: false,
        label: "运行时防止休眠",
        desc: "Codex 运行线程时保持电脑唤醒",
        related: false,
    },
    DesktopSwitch {
        key: "runCodexInWindowsSubsystemForLinux",
        default: false,
        label: "WSL 运行",
        desc: "在 Windows 上于 WSL 内运行 Codex",
        related: false,
    },
    DesktopSwitch {
        key: "show-ultra-in-model-picker-slider",
        default: false,
        label: "模型滑块显示 Ultra",
        desc: "模型选择滑块显示 Ultra",
        related: false,
    },
    DesktopSwitch {
        key: "sidebar-show-projects-in-recents",
        default: true,
        label: "最近列表显示项目会话",
        desc: "按项目分组时项目会话也出现在最近",
        related: false,
    },
    DesktopSwitch {
        key: "sidebarAutoOrganizeChats",
        default: false,
        label: "自动整理会话",
        desc: "新会话自动移入匹配的侧栏分组",
        related: false,
    },
    DesktopSwitch {
        key: "sidebarShowYourDotInRecents",
        default: true,
        label: "最近列表显示 Dot 会话",
        desc: "Priority 包含自己 Dot 创建的会话",
        related: false,
    },
    DesktopSwitch {
        key: "toys-confetti-enabled",
        default: false,
        label: "彩带庆祝",
        desc: "在应用窗口显示彩带庆祝",
        related: false,
    },
    DesktopSwitch {
        key: "useFontSmoothing",
        default: true,
        label: "字体平滑",
        desc: "启用字体平滑",
        related: false,
    },
    DesktopSwitch {
        key: "useOpenAISans",
        default: true,
        label: "使用 OpenAI Sans",
        desc: "已登记 ChatGPT Web 账号使用 OpenAI Sans",
        related: false,
    },
    DesktopSwitch {
        key: "usePointerCursors",
        default: false,
        label: "指针光标",
        desc: "可交互控件使用手型光标",
        related: false,
    },
    DesktopSwitch {
        key: "worktree-auto-cleanup-enabled",
        default: true,
        label: "自动清理 worktree",
        desc: "自动清理旧 worktree",
        related: false,
    },
    DesktopSwitch {
        key: "worktree-confirm-before-delete",
        default: true,
        label: "删除 worktree 前确认",
        desc: "手动删除 worktree 前询问",
        related: false,
    },
];

/// 相关键（§7.4 与 §7.3 交集的 13 个）的二级分类；顺序即展示顺序，每个相关键必须恰好出现一次。
const RELATED_CATEGORIES: [(&str, &[&str]); 3] = [
    (
        "输入与预测",
        &[
            "composer-predictions-enabled",
            "composer-spell-check",
            "composerPlainTextMode",
            "ambient-suggestions-enabled",
        ],
    ),
    (
        "语音与听写",
        &[
            "dictationAlwaysShowLiveTranscription",
            "dictationPlaybackDuckingEnabled",
            "dictationSoundsEnabled",
            "realtimeVoiceScreenContextEnabled",
        ],
    ),
    (
        "界面与显示",
        &[
            "show-context-window-usage",
            "show-educational-tips",
            "browser-family-enabled:edge",
            "computerUseAlwaysHidePictureInPicture",
            "toys-audio-visualizer-enabled",
        ],
    ),
];

/// 渲染「桌面端设置开关（[desktop]）」卡片：相关键按主题分组展示，其余收进折叠区。
pub(crate) fn show_desktop_switches(
    ui: &mut Ui,
    theme: &Theme,
    form: &mut CodexForm,
    busy: bool,
) -> Option<CodexSwitchChange> {
    let badge = format!("{} 项", DESKTOP_SWITCHES.len());
    let card_tip = "这些开关写在 config.toml 的 [desktop] 段；切换后立即写入文件，重启 Codex 生效";
    let mut change = None;
    ff_ui::card_tip(
        ui,
        theme,
        theme::Icon::Sliders,
        "桌面端设置开关（[desktop]）",
        card_tip,
        Some((badge.as_str(), theme::ff::CANOPY)),
        |ui| {
            for (category, keys) in RELATED_CATEGORIES {
                theme::subsection_header(ui, theme, category);
                for key in keys {
                    let Some(sw) = DESKTOP_SWITCHES.iter().find(|sw| sw.key == *key) else {
                        continue;
                    };
                    if let Some(changed) = desktop_switch_row(ui, theme, form, sw, busy) {
                        change = Some(changed);
                    }
                }
            }
            let others: Vec<&DesktopSwitch> =
                DESKTOP_SWITCHES.iter().filter(|sw| !sw.related).collect();
            let title = format!("全部桌面开关（{} 项）", others.len());
            theme::collapsing(ui, theme, "desktop-others", &title, |ui| {
                for sw in others {
                    if let Some(changed) = desktop_switch_row(ui, theme, form, sw, busy) {
                        change = Some(changed);
                    }
                }
            });
        },
    );
    change
}

fn on_off(value: bool) -> &'static str {
    if value { "开" } else { "关" }
}

/// 可见说明：在 `desc` 后追加表单里的设置状态（未设置时注明用默认值）。
fn desktop_switch_desc(sw: &DesktopSwitch, configured: Option<bool>) -> String {
    match configured {
        None => format!(
            "{} · 当前：config.toml 未设置，用默认值（{}）",
            sw.desc,
            on_off(sw.default)
        ),
        Some(value) => format!("{} · 当前：已设置（{}）", sw.desc, on_off(value)),
    }
}

fn desktop_switch_row(
    ui: &mut Ui,
    theme: &Theme,
    form: &mut CodexForm,
    sw: &DesktopSwitch,
    busy: bool,
) -> Option<CodexSwitchChange> {
    let configured = form
        .desktop
        .iter()
        .find(|(name, _)| name == sw.key)
        .map(|(_, enabled)| *enabled);
    let current = configured.unwrap_or(sw.default);
    let desc = desktop_switch_desc(sw, configured);
    let hint = format!("[desktop] · {}", sw.key);
    let tip_text = format!(
        "{}：{}；切换后立即写入文件，重启 Codex 生效",
        sw.label, desc
    );
    let mut value = current;
    let _ = theme::row_tip(
        ui,
        theme,
        sw.label,
        &desc,
        Some(&hint),
        &tip_text,
        64.0,
        |ui| {
            let resp = ui
                .add_enabled_ui(!busy, |ui| {
                    theme::toggle_switch_salted(
                        ui,
                        &mut value,
                        theme,
                        format!("desktop-{}", sw.key),
                    )
                })
                .inner;
            theme::tip(resp, theme, &tip_text)
        },
    );
    if value != current {
        match form.desktop.iter_mut().find(|(name, _)| name == sw.key) {
            Some((_, enabled)) => *enabled = value,
            None => form.desktop.push((sw.key.to_string(), value)),
        }
        return Some(CodexSwitchChange {
            section: CodexSwitchSection::Desktop,
            key: sw.key.to_string(),
            value,
            label: sw.label.to_string(),
            previous: configured,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{DESKTOP_SWITCHES, DesktopSwitch, RELATED_CATEGORIES, desktop_switch_desc};
    use std::collections::HashSet;

    fn fn_body<'a>(src: &'a str, signature: &str) -> &'a str {
        let start = src
            .find(signature)
            .unwrap_or_else(|| panic!("源码应有 {signature}"));
        let open = start + src[start..].find('{').expect("函数应有函数体");
        let mut depth = 0usize;
        for (i, b) in src.bytes().enumerate().skip(open) {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &src[open..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("{signature} 花括号未闭合");
    }

    #[test]
    fn desktop_card_has_no_inline_description_row() {
        let src = include_str!("desktop_switches.rs");
        let card = fn_body(src, "fn show_desktop_switches(");
        assert!(
            card.contains("ff_ui::card_tip("),
            "桌面开关应为 card_tip 卡片"
        );
        assert!(
            !card.contains("\"说明\""),
            "卡内不得恢复常驻「说明」行（NC5）"
        );
        assert!(
            card.contains("desktop_switch_row("),
            "相关行应走 desktop_switch_row"
        );
        let row = fn_body(src, "fn desktop_switch_row(");
        assert!(row.contains("theme::row_tip("), "桌面开关行应走 row_tip");
        assert!(
            row.contains("&tip_text"),
            "行悬停 tip 应带 tip_text（desc 进 tip）"
        );
    }

    #[test]
    fn related_categories_cover_related_switches_exactly_once() {
        let listed: Vec<&str> = RELATED_CATEGORIES
            .iter()
            .flat_map(|(_, keys)| keys.iter().copied())
            .collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), listed.len(), "相关键分类里不应有重复");
        let mut related: Vec<&str> = DESKTOP_SWITCHES
            .iter()
            .filter(|sw| sw.related)
            .map(|sw| sw.key)
            .collect();
        related.sort_unstable();
        assert_eq!(sorted, related, "相关键分类应恰好覆盖 13 个相关开关");
    }

    #[test]
    fn desktop_switches_cover_60_unique_keys_with_related_first() {
        assert_eq!(DESKTOP_SWITCHES.len(), 60);
        let unique: HashSet<&str> = DESKTOP_SWITCHES.iter().map(|sw| sw.key).collect();
        assert_eq!(unique.len(), DESKTOP_SWITCHES.len());
        assert_eq!(
            DESKTOP_SWITCHES[0].key, "composer-predictions-enabled",
            "用户点名的输入框预测排第一"
        );
        assert!(DESKTOP_SWITCHES[0].related);
        let related: Vec<&DesktopSwitch> =
            DESKTOP_SWITCHES.iter().filter(|sw| sw.related).collect();
        assert_eq!(related.len(), 13, "§7.4 与 §7.3 交集的布尔开关数");
        assert_eq!(related[0].key, "composer-predictions-enabled");
        // 含 `:` 的键已实测可往返（见 actions.rs::codex_form_desktop_colon_key_roundtrips），保留在目录里。
        assert!(unique.contains("browser-family-enabled:edge"));
    }

    #[test]
    fn prediction_switch_desc_drops_stale_uncovered_wording() {
        let sw = &DESKTOP_SWITCHES[0];
        assert_eq!(sw.desc, "预测用户下一条消息（默认开）");
        assert!(!sw.desc.contains("未覆盖"));
    }

    #[test]
    fn desktop_switch_desc_reflects_configured_state() {
        let sw = &DESKTOP_SWITCHES[0];
        assert_eq!(
            desktop_switch_desc(sw, None),
            "预测用户下一条消息（默认开） · 当前：config.toml 未设置，用默认值（开）"
        );
        assert_eq!(
            desktop_switch_desc(sw, Some(true)),
            "预测用户下一条消息（默认开） · 当前：已设置（开）"
        );
        assert_eq!(
            desktop_switch_desc(sw, Some(false)),
            "预测用户下一条消息（默认开） · 当前：已设置（关）"
        );
        let default_off = DESKTOP_SWITCHES
            .iter()
            .find(|sw| !sw.default)
            .expect("应有默认关的开关");
        assert!(desktop_switch_desc(default_off, None).contains("用默认值（关）"));
    }
}
