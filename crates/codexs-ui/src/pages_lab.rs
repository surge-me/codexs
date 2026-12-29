//! 实验性功能页：Codexs 自带的实验性增强（非官方）开关、状态与持续模式守护。

use std::time::{Duration, Instant};

use codexs_ctl::experimental::{self, LabFeature, LabStatus};
use egui::{Label, RichText, Ui};

use crate::app::{App, Page, TaskMessage};
use crate::ff_ui;
use crate::theme;

/// 持续模式守护的检查间隔。
const GUARD_INTERVAL: Duration = Duration::from_secs(10);
/// 守护错误横幅节流间隔（避免每 10 秒刷屏）。
const GUARD_ERROR_INTERVAL: Duration = Duration::from_secs(60);

/// 顶部说明条口径：非官方增强、自动备份、可随时还原。
pub(crate) const INFO_BAR: &str = "这些是 Codexs 自带的实验性增强（非官方），与 Codex 官方功能开关无关；改动前会自动备份，可随时关闭还原";
/// 页内常驻短句（≤30 字；完整口径 `INFO_BAR` 进卡片标题 tip 与折叠区）。
pub(crate) const SHORT_NOTE: &str = "非官方增强；改动前自动备份，可随时还原";

/// 实验性功能作用范围说明：只写模型目录、不回溯旧线程、目录外无效、需重启、开关意图记在状态文件、守护仅 UI 存活时。
pub(crate) const EXPERIMENTAL_SCOPE_NOTE: &str = "作用范围：持续模式/全档位/关闭自动压缩只写入模型目录（model_catalog_json），不回溯旧线程已保存的思考档位；目录外模型无效，需重启 Codex/app-server 才加载；开关状态记在状态文件 experimental_state.json（不随目录被重写而变）；本界面运行时每 10 秒守护会把已开启的全档位解锁、关闭自动压缩、persistent（持续模式）和强制显示档位补回（界面关闭期间不守护，下次打开后 10 秒内补回）";

/// 开关悬停说明统一口径。
const SWITCH_TIP: &str =
    "打开 / 关闭这个实验性增强。改动前自动备份，可随时关闭还原；重启 Codex 后生效";

/// 实验性功能页的加载与提交状态。
#[derive(Default)]
pub(crate) struct LabState {
    pub status: Option<Result<LabStatus, String>>,
    pub pending: Option<LabFeature>,
    pub guard_inflight: bool,
    pub last_guard: Option<Instant>,
    /// 待显示的守护错误（后台任务写入，`lab_tick` 节流弹出）。
    pub guard_error: Option<String>,
    /// 上次弹出守护错误横幅的时间。
    pub last_guard_error: Option<Instant>,
}

impl LabState {
    /// 状态是否已真正返回（`Some(Err(""))` 是加载中占位，不算）。
    pub(crate) fn loaded(&self) -> bool {
        match &self.status {
            Some(Ok(_)) => true,
            Some(Err(e)) => !e.is_empty(),
            None => false,
        }
    }
}

/// 是否应派发一次守护检查：待保存开关存在、守护在途或忙时都不派发。
pub(crate) fn guard_due(
    last_guard: Option<Instant>,
    now: Instant,
    guard_inflight: bool,
    pending: bool,
    busy: bool,
) -> bool {
    !guard_inflight
        && !pending
        && !busy
        && last_guard.is_none_or(|at| now.saturating_duration_since(at) >= GUARD_INTERVAL)
}

/// 开关操作是否可发起：保存中或守护在途时不执行，避免与守护互相覆盖。
pub(crate) fn can_start_apply(pending: bool, guard_inflight: bool) -> bool {
    !pending && !guard_inflight
}

/// 开关是否可点击：开启持续模式守护时禁用「全模型持续模式」，避免守护反复补回。
pub(crate) fn switch_editable(feature: &LabFeature, status: &LabStatus, pending_any: bool) -> bool {
    let locked = matches!(feature, LabFeature::AllModelPersistent) && status.persistent_guard;
    !pending_any && !locked
}

/// 守护错误是否已过展示冷却期（首次或距上次弹出 ≥60 秒）。
pub(crate) fn guard_error_due(last_shown: Option<Instant>, now: Instant) -> bool {
    last_shown.is_none_or(|at| now.saturating_duration_since(at) >= GUARD_ERROR_INTERVAL)
}

/// 取出待显示守护错误；冷却期内则丢弃，避免每 10 秒刷屏。
pub(crate) fn take_guard_error(
    pending: &mut Option<String>,
    last_shown: &mut Option<Instant>,
    now: Instant,
) -> Option<String> {
    let message = pending.take()?;
    if !guard_error_due(*last_shown, now) {
        return None;
    }
    *last_shown = Some(now);
    Some(message)
}

/// 实验性功能的分类（顺序即页面展示顺序；每个功能必须恰好出现一次）。
pub(crate) const LAB_CATEGORIES: [(&str, &[LabFeature]); 3] = [
    (
        "模型与档位",
        &[
            LabFeature::AllReasoningLevels,
            LabFeature::ForceEffortVisibility,
        ],
    ),
    (
        "持续模式与压缩",
        &[
            LabFeature::AllModelPersistent,
            LabFeature::DisableAutoCompact,
        ],
    ),
    ("守护", &[LabFeature::PersistentGuard]),
];

/// 每个实验性增强的人话说明。
pub(crate) fn describe(feature: &LabFeature) -> &'static str {
    match feature {
        LabFeature::AllModelPersistent => "给模型目录里的所有模型套用持续模式增强",
        LabFeature::AllReasoningLevels => "给模型目录里的所有模型解锁全部思考档位（推理强度）",
        LabFeature::DisableAutoCompact => "关闭模型目录里所有模型的自动压缩，不自动裁剪上下文",
        LabFeature::PersistentGuard => {
            "每 10 秒检查模型目录与本地用户设置，已开启的持续模式、全档位解锁、关闭自动压缩、强制显示档位被覆盖时自动补回"
        }
        LabFeature::ForceEffortVisibility => "强制在本地用户设置里显示全部可用的思考档位",
    }
}

/// 有状态开关的提示：开启态由状态文件意图决定；目录计数只说明当前实际生效了几个模型。
fn intent_hint(on: bool, count: usize, total: usize, off_text: &str) -> String {
    if !on {
        return off_text.to_string();
    }
    if total > 0 && count == total {
        format!("已开启（{count}/{total} 个模型当前生效）")
    } else {
        format!("已开启（目录被覆盖，当前 {count}/{total} 生效，守护会自动补回）")
    }
}

/// 开关行下方的状态提示文案。
pub(crate) fn state_hint(feature: &LabFeature, status: &LabStatus) -> String {
    match feature {
        LabFeature::AllModelPersistent => {
            let guard = if status.persistent_guard {
                "；先关闭持续模式守护再切换"
            } else {
                ""
            };
            let off = format!(
                "已启用 {}/{} 个模型",
                status.persistent_count, status.model_count
            );
            let body = intent_hint(
                status.all_model_persistent_on,
                status.persistent_count,
                status.model_count,
                &off,
            );
            format!("{body}{guard}")
        }
        LabFeature::AllReasoningLevels => {
            let off = format!(
                "{}/{} 个模型已解锁",
                status.all_levels_count, status.model_count
            );
            intent_hint(
                status.all_levels_on,
                status.all_levels_count,
                status.model_count,
                &off,
            )
        }
        LabFeature::DisableAutoCompact => {
            let off = format!(
                "{}/{} 个模型已关闭",
                status.auto_compact_count, status.model_count
            );
            intent_hint(
                status.auto_compact_on,
                status.auto_compact_count,
                status.model_count,
                &off,
            )
        }
        LabFeature::PersistentGuard => {
            "开启后每 10 秒检查模型目录，已开启的持续模式、全档位解锁、关闭自动压缩、强制显示档位被覆盖会自动补回"
                .to_string()
        }
        LabFeature::ForceEffortVisibility => {
            if !status.effort_visibility {
                "本地用户设置里的可用档位：未全开".to_string()
            } else if status.effort_visibility_applied {
                "已开启（本地用户设置里的可用档位：已全开）".to_string()
            } else {
                "已开启（本地用户设置被覆盖，守护会自动补回）".to_string()
            }
        }
    }
}

/// 开关当前是否处于开启态：读状态文件里的用户意图，不看目录内容是否被重写。
pub(crate) fn is_enabled(feature: &LabFeature, status: &LabStatus) -> bool {
    match feature {
        LabFeature::AllModelPersistent => status.all_model_persistent_on,
        LabFeature::AllReasoningLevels => status.all_levels_on,
        LabFeature::DisableAutoCompact => status.auto_compact_on,
        LabFeature::PersistentGuard => status.persistent_guard,
        LabFeature::ForceEffortVisibility => status.effort_visibility,
    }
}

/// 已开启的实验性增强项数（按状态文件里的意图计）。
pub(crate) fn enabled_count(status: &LabStatus) -> usize {
    LabFeature::ALL
        .iter()
        .filter(|feature| is_enabled(feature, status))
        .count()
}

/// 开关行内短计数（≤20 字）；完整说明 `state_hint` 仍作悬停 tip。
pub(crate) fn short_state(feature: &LabFeature, status: &LabStatus) -> String {
    match feature {
        LabFeature::AllModelPersistent => format!(
            "已启用 {}/{} 个模型",
            status.persistent_count, status.model_count
        ),
        LabFeature::AllReasoningLevels => format!(
            "已解锁 {}/{} 个模型",
            status.all_levels_count, status.model_count
        ),
        LabFeature::DisableAutoCompact => format!(
            "已关闭 {}/{} 个模型",
            status.auto_compact_count, status.model_count
        ),
        LabFeature::PersistentGuard => if status.persistent_guard {
            "守护中"
        } else {
            "未开启"
        }
        .to_string(),
        LabFeature::ForceEffortVisibility => if !status.effort_visibility {
            "未全开"
        } else if status.effort_visibility_applied {
            "已全开"
        } else {
            "被覆盖"
        }
        .to_string(),
    }
}

/// 底部小字：模型目录路径与 codex.exe 路径（或错误）。
pub(crate) fn footer_lines(status: &LabStatus) -> (String, String) {
    let catalog = match (&status.catalog_path, &status.catalog_error) {
        (_, Some(err)) => format!("模型目录：读取失败（{err}）"),
        (Some(path), None) => format!("模型目录：{path}"),
        (None, None) => "模型目录：未配置".to_string(),
    };
    let exe = match (&status.codex_exe, &status.codex_exe_error) {
        (_, Some(err)) => format!("codex.exe：{err}"),
        (Some(path), None) => format!("codex.exe：{path}"),
        (None, None) => "codex.exe：未找到".to_string(),
    };
    (catalog, exe)
}

impl App {
    pub(crate) fn show_lab(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let pending_key = self.lab.pending.as_ref().map(|feature| feature.key());
        let pending_any = pending_key.is_some();
        let mut chosen: Option<(LabFeature, bool)> = None;

        let status = &self.lab.status;
        let catalog_error = match status {
            Some(Ok(status)) => status.catalog_error.clone(),
            _ => None,
        };
        if let Some(err) = catalog_error {
            let msg = format!("模型目录读取失败：{err}");
            theme::banner_widget(ui, &theme, &msg, true);
            ui.add_space(12.0);
        }
        let badge = match status {
            Some(Ok(status)) => {
                let count = enabled_count(status);
                let color = if count > 0 {
                    theme::ff::LANDED
                } else {
                    theme::ff::NEUTRAL
                };
                Some((format!("已开启 {count} 项"), color))
            }
            _ => None,
        };
        let badge_ref = badge.as_ref().map(|(text, color)| (text.as_str(), *color));
        let footer = match status {
            Some(Ok(status)) => Some(footer_lines(status)),
            _ => None,
        };
        let card_tip = format!("{INFO_BAR}\n{EXPERIMENTAL_SCOPE_NOTE}");
        ff_ui::card_tip(
            ui,
            &theme,
            theme::Icon::Sliders,
            "实验性功能",
            &card_tip,
            badge_ref,
            |ui| {
                let short = ui.add(Label::new(theme::weak(&theme, SHORT_NOTE)));
                theme::tip(short, &theme, INFO_BAR);
                ui.add_space(8.0);
                match status {
                    Some(Ok(status)) => {
                        for (category, features) in LAB_CATEGORIES {
                            theme::subsection_header(ui, &theme, category);
                            for &feature in features {
                                let label = feature.label();
                                let desc = describe(&feature);
                                let hint = state_hint(&feature, status);
                                let short = short_state(&feature, status);
                                let enabled = is_enabled(&feature, status);
                                let is_pending = pending_key == Some(feature.key());
                                let editable = switch_editable(&feature, status, pending_any);
                                let switch_tip = if !editable && !pending_any {
                                    "先关闭持续模式守护，再切换「全模型持续模式」".to_string()
                                } else if is_pending {
                                    format!(
                                        "正在保存「{label}」的改动，完成后会自动更新，请不要重复点击"
                                    )
                                } else if pending_any {
                                    "正在保存上一个开关的改动，完成后再操作".to_string()
                                } else {
                                    SWITCH_TIP.to_string()
                                };
                                theme::row_tip(
                                    ui,
                                    &theme,
                                    label,
                                    desc,
                                    Some(&hint),
                                    desc,
                                    230.0,
                                    |ui| {
                                        let mut on = enabled;
                                        let mut changed = false;
                                        let resp = ui
                                            .add_enabled_ui(editable, |ui| {
                                                let resp = theme::toggle_switch_salted(
                                                    ui,
                                                    &mut on,
                                                    &theme,
                                                    feature.key(),
                                                );
                                                changed = resp.changed();
                                                resp
                                            })
                                            .inner;
                                        theme::tip(resp, &theme, &switch_tip);
                                        if changed {
                                            chosen = Some((feature, on));
                                        }
                                        ui.add_space(8.0);
                                        if is_pending {
                                            let note = ui.add(Label::new(
                                                RichText::new("保存中…")
                                                    .size(12.0)
                                                    .color(theme.text_weak),
                                            ));
                                            theme::tip(
                                                note,
                                                &theme,
                                                "正在写入改动（先自动备份），稍等片刻",
                                            );
                                        }
                                        ui.add_space(8.0);
                                        let count = ui.add(Label::new(
                                            RichText::new(short.as_str())
                                                .size(12.0)
                                                .color(theme.text_weak),
                                        ));
                                        theme::tip(count, &theme, &hint);
                                    },
                                );
                            }
                        }
                        ui.add_space(8.0);
                        theme::collapsing(ui, &theme, "lab-scope", "作用范围与守护", |ui| {
                            let info = ui.add(
                                Label::new(
                                    RichText::new(INFO_BAR)
                                        .size(12.5)
                                        .color(theme.text_secondary),
                                )
                                .wrap(),
                            );
                            theme::tip(info, &theme, INFO_BAR);
                            ui.add_space(6.0);
                            let scope = ui.add(
                                Label::new(
                                    RichText::new(EXPERIMENTAL_SCOPE_NOTE)
                                        .size(12.5)
                                        .color(theme.text_secondary),
                                )
                                .wrap(),
                            );
                            theme::tip(scope, &theme, EXPERIMENTAL_SCOPE_NOTE);
                        });
                    }
                    Some(Err(e)) if !e.is_empty() => {
                        let desc = format!("无法读取实验性功能状态：{e}");
                        theme::row(ui, &theme, "读取失败", &desc, None, 0.0, |_| ());
                    }
                    _ => {
                        theme::row(
                            ui,
                            &theme,
                            "正在加载…",
                            "正在读取模型目录与本地设置，稍等片刻",
                            None,
                            0.0,
                            |_| (),
                        );
                    }
                }
            },
        );
        if let Some((catalog_line, exe_line)) = footer {
            ui.add_space(12.0);
            ui.add(Label::new(theme::weak(&theme, catalog_line)));
            ui.add(Label::new(theme::weak(&theme, exe_line)));
        }
        if let Some((feature, on)) = chosen {
            self.apply_lab_feature(&ctx, feature, on);
        }
    }

    pub(crate) fn spawn_lab_load(&mut self, ctx: &egui::Context) {
        // 占位 `Some(Err(""))` 表示加载中，避免 `lab_tick` 每帧重复派发。
        self.lab.status = Some(Err(String::new()));
        let cfg = self.cfg.clone();
        self.spawn_task(ctx, move || {
            let result = experimental::status(&cfg);
            TaskMessage::silent(move |app: &mut App| app.lab.status = Some(result))
        });
    }

    pub(crate) fn lab_tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if let Some(message) = take_guard_error(
            &mut self.lab.guard_error,
            &mut self.lab.last_guard_error,
            now,
        ) {
            self.set_banner(ctx, message, true);
        }
        if self.page == Page::Lab && self.lab.status.is_none() && self.lab.pending.is_none() {
            self.spawn_lab_load(ctx);
        }
        if guard_due(
            self.lab.last_guard,
            now,
            self.lab.guard_inflight,
            self.lab.pending.is_some(),
            self.busy.is_some(),
        ) {
            self.lab.guard_inflight = true;
            self.lab.last_guard = Some(now);
            let cfg = self.cfg.clone();
            self.spawn_task(ctx, move || match experimental::guard_tick(&cfg) {
                Ok(Some(message)) => TaskMessage {
                    message,
                    is_error: false,
                    clears_busy: false,
                    apply: Some(Box::new(|app: &mut App| {
                        app.lab.guard_inflight = false;
                        if app.page == Page::Lab {
                            app.lab.status = None;
                        }
                    })),
                },
                Ok(None) => TaskMessage::silent(|app: &mut App| app.lab.guard_inflight = false),
                Err(e) => TaskMessage::silent(move |app: &mut App| {
                    app.lab.guard_inflight = false;
                    app.lab.guard_error = Some(format!("持续模式守护失败：{e}"));
                }),
            });
        }
    }

    fn apply_lab_feature(&mut self, ctx: &egui::Context, feature: LabFeature, enabled: bool) {
        if !can_start_apply(self.lab.pending.is_some(), self.lab.guard_inflight) {
            return;
        }
        let label = feature.label();
        let cfg = self.cfg.clone();
        self.lab.pending = Some(feature);
        self.spawn_task(ctx, move || {
            match experimental::apply(&cfg, feature, enabled) {
                Ok(message) => {
                    let message = if message.trim().is_empty() {
                        format!("「{label}」已{}", if enabled { "开启" } else { "关闭" })
                    } else {
                        message
                    };
                    TaskMessage {
                        message,
                        is_error: false,
                        clears_busy: false,
                        apply: Some(Box::new(|app: &mut App| {
                            app.lab.pending = None;
                            app.lab.status = None;
                        })),
                    }
                }
                Err(e) => TaskMessage {
                    message: format!("切换「{label}」失败：{e}"),
                    is_error: true,
                    clears_busy: false,
                    apply: Some(Box::new(|app: &mut App| {
                        app.lab.pending = None;
                        app.lab.status = None;
                    })),
                },
            }
        });
    }
}

#[cfg(test)]
#[path = "pages_lab_tests.rs"]
mod tests;
