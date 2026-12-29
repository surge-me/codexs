//! 「模型与接口」页服务区的渲染函数（自 `pages_services.rs` 拆出，守住单文件 800 行）。

use std::collections::HashSet;

use egui::{Label, RichText, Ui};

use super::{
    BASE_DESC, CUA, DICTATION, DICTATION_NOTE, IMAGES, INTRO, KEY_DESC, NATIVE_SHORT, PREDICTION,
    PREDICTION_DESKTOP_KEY, PREDICTION_ROWS_COPY, PREDICTION_SERVER_FILE, PROPRIETARY_NOTE,
    SAVE_TIP, SKYDIVE_GOTO_LABEL, SKYDIVE_GOTO_TIP, SKYDIVE_HANDOFF_DESC, SKYDIVE_HANDOFF_TITLE,
    SOURCE_DESC, SvcSpec, TRANSCRIBE, VOICE, configured_service_count, model_note,
    prediction_ready, prediction_server_index, prediction_toggle_lines, preview_for, svc_is_custom,
    svc_native_note, svc_title,
};
use crate::actions::ServiceEndpoint;
use crate::app::{App, Page};
use crate::feature_switches;
use crate::ff_ui;
use crate::pages_codex::tr;
use crate::pages_features::PREDICTION_GATE_ID;
use crate::theme;
use crate::{prediction_hint, prediction_migrate};

/// 三行字段（接口地址、密钥、模型）+ 下方一行「将请求」预览。
#[allow(clippy::too_many_arguments)]
fn service_fields(
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    title: &str,
    key: &str,
    mdesc: &str,
    mph: &str,
    ep: &mut ServiceEndpoint,
) {
    let rows = [
        (
            "接口地址",
            BASE_DESC,
            "base_url",
            "https://api.openai.com/v1",
            "留空 = 不转发这类请求，由 Codexs 本地处理",
            &mut ep.base_url,
        ),
        (
            "密钥",
            KEY_DESC,
            "api_key",
            "sk-…",
            "留空表示不带 Authorization",
            &mut ep.api_key,
        ),
        ("模型", mdesc, "model", mph, model_note(key), &mut ep.model),
    ];
    for (label, desc, field, ph, note, v) in rows {
        let hint = format!("{key}.{field}");
        let tip = wb(format!(
            "{title} · {label}（{hint}）：{desc}；{note}；保存时先自动备份原文件；{SAVE_TIP}"
        ));
        tr(ui, t, label, desc, &hint, &tip, v, ph, true);
    }
}

/// 只读的「将请求」预览行：左列短标签，右列等宽预览值；行尾悬停提示保存后立即生效。
fn preview_row(
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    key: &str,
    ep: &ServiceEndpoint,
) {
    let text = preview_for(key, ep);
    let tip = wb(format!("{key} · 将请求：{text}；{SAVE_TIP}"));
    theme::row_tip(ui, t, "将请求", &text, None, &tip, 520.0, |ui| {
        let resp = ui.add(Label::new(theme::mono_value(t, &text)).wrap());
        theme::tip(resp, t, &tip);
    });
}

/// 转发类服务（voice/cua/prediction/dictation/images）的三行字段 + 将请求预览。
#[allow(clippy::too_many_arguments)]
fn proxy_rows(
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    title: &str,
    key: &str,
    mdesc: &str,
    mph: &str,
    ep: &mut ServiceEndpoint,
) {
    service_fields(ui, t, wb, title, key, mdesc, mph, ep);
    preview_row(ui, t, wb, key, ep);
}

/// 预测块里的三开关（直接可切）+「全部打开（3 项）」与两个跳转按钮。
fn prediction_switches(
    app: &mut App,
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    goto: &mut Option<Page>,
) {
    let ctx = ui.ctx().clone();
    let desktop = match &app.codex_form {
        Ok(form) => Ok(form
            .desktop
            .iter()
            .find(|(key, _)| key == PREDICTION_DESKTOP_KEY)
            .map(|(_, value)| *value)),
        Err(e) => Err(e.clone()),
    };
    let server_idx = prediction_server_index();
    let server = match &app.server_switches {
        None => None,
        Some(Err(e)) => Some(Err(e.clone())),
        Some(Ok(values)) => Some(match server_idx {
            Some(idx) => values
                .get(idx)
                .copied()
                .ok_or_else(|| "服务端开关列表里缺少「输入框预测」".to_string()),
            None => Err("找不到「输入框预测」服务端开关".to_string()),
        }),
    };
    let gate = match &app.snapshot {
        None => None,
        Some(Ok(snap)) => Some(
            snap.gate(PREDICTION_GATE_ID)
                .map(|gate| gate.value)
                .map_err(|e| e.to_string()),
        ),
        Some(Err(e)) => Some(Err(e.clone())),
    };
    let lines = prediction_toggle_lines(desktop.clone(), server.clone(), gate.clone());
    let server_ready = server
        .clone()
        .unwrap_or_else(|| Err("服务端开关还在加载".to_string()));
    let ready = prediction_ready(desktop.clone(), server_ready, gate.clone());
    let pending_gate = app.pending_gate.clone();
    let pending_switch = app.pending_switch.clone();
    let switch_pending = pending_gate.is_some() || pending_switch.is_some();
    let pending_any = switch_pending || app.busy.is_some();
    let busy_tip = if switch_pending {
        "正在保存上一个开关的改动，完成后再操作"
    } else {
        "正在执行其他保存，完成后再操作"
    };
    let server_key = server_idx
        .and_then(|idx| feature_switches::SERVER_SWITCHES.get(idx))
        .map(feature_switches::server_switch_key);
    let pending_desktop =
        pending_switch.as_deref() == Some(feature_switches::PREDICTION_PENDING_DESKTOP);
    let pending_server = pending_switch.is_some() && pending_switch == server_key;
    let pending_gate = pending_gate.as_deref() == Some(PREDICTION_GATE_ID);
    let pending_all = pending_switch.as_deref() == Some(feature_switches::PREDICTION_PENDING_ALL);
    let desktop = match desktop {
        Ok(Some(flag)) => (Some(flag), ""),
        Ok(None) => (Some(true), ""),
        Err(_) => (None, "读取失败"),
    };
    let server = match server {
        Some(Ok(flag)) => (Some(flag), ""),
        Some(Err(_)) => (None, "读取失败"),
        None => (None, "未加载"),
    };
    let gate = match gate {
        Some(Ok(flag)) => (Some(flag), ""),
        Some(Err(_)) => (None, "读取失败"),
        None => (None, "未加载"),
    };
    let states = [
        (desktop, "pred-desktop", pending_desktop),
        (server, "pred-server", pending_server),
        (gate, "pred-gate", pending_gate),
    ];
    for (idx, (copy, (state, salt, pending))) in PREDICTION_ROWS_COPY.iter().zip(states).enumerate()
    {
        let [label, desc, hint, extra] = *copy;
        let (value, unavailable) = state;
        let tip = if pending {
            format!("正在保存“{label}”的改动，完成后会自动更新，请不要重复点击")
        } else if pending_any {
            busy_tip.to_string()
        } else {
            wb(format!("{label}：{desc}；{extra}"))
        };
        let mut changed_to = None;
        theme::row_tip(
            ui,
            t,
            label,
            desc,
            Some(hint),
            &tip,
            110.0,
            |ui| match value {
                Some(flag) => {
                    let mut on = flag;
                    let mut changed = false;
                    let resp = ui
                        .add_enabled_ui(!pending_any, |ui| {
                            let resp = theme::toggle_switch_salted(ui, &mut on, t, salt);
                            changed = resp.changed();
                            resp
                        })
                        .inner;
                    theme::tip(resp, t, &tip);
                    if changed {
                        changed_to = Some(on);
                    }
                    if pending {
                        let note = ui.add(Label::new(
                            RichText::new("保存中…").size(12.0).color(t.text_weak),
                        ));
                        theme::tip(note, t, &tip);
                    }
                }
                None => {
                    let resp = ui.add(Label::new(theme::weak(t, unavailable)));
                    theme::tip(resp, t, &tip);
                }
            },
        );
        if let Some(on) = changed_to {
            match idx {
                0 => feature_switches::toggle_prediction_desktop(app, &ctx, on),
                1 => feature_switches::toggle_server_switch_for_file(
                    app,
                    &ctx,
                    PREDICTION_SERVER_FILE,
                    on,
                ),
                _ => app.toggle_gate(&ctx, PREDICTION_GATE_ID, on),
            }
        }
    }
    let mut clicked_all = false;
    ui.horizontal(|ui| {
        let btn = ui
            .add_enabled_ui(!ready && !pending_any, |ui| {
                theme::primary_button(ui, "全部打开（3 项）", t)
            })
            .inner;
        let btn_tip = if pending_all {
            "正在打开三处开关，稍等片刻".to_string()
        } else if pending_any {
            busy_tip.to_string()
        } else if ready {
            "三处开关都已打开，无需再操作".to_string()
        } else {
            wb(format!(
                "按顺序打开还缺的开关；每步保存时先自动备份，保存后自动通知本地服务重载；重启 Codex 后生效。当前：{}",
                lines.join("；")
            ))
        };
        if theme::tip(btn, t, &btn_tip).clicked() {
            clicked_all = true;
        }
        let ctip = "打开「客户端配置」页，设置桌面端「输入框预测」开关";
        if theme::tip(theme::secondary_button(ui, "去客户端配置", t), t, ctip).clicked() {
            *goto = Some(Page::Codex);
        }
        let ftip = "打开「官方功能开关」页 →「Codex 专属功能」，设置「输入框预测」功能开关";
        if theme::tip(theme::secondary_button(ui, "去官方功能开关", t), t, ftip).clicked() {
            *goto = Some(Page::Features);
        }
    });
    if clicked_all {
        feature_switches::enable_all_prediction_switches(app, &ctx);
    }
    let provider = app
        .codex_form
        .as_ref()
        .ok()
        .map(|f| f.model_provider.clone());
    theme::collapsing(ui, t, "pred-provider-note", "模型提供方提示", |ui| {
        prediction_hint::provider_note(ui, t, ready, provider.as_deref());
    });
    prediction_migrate::migrate_row(ui, t, app, provider.as_deref());
}

/// 单个服务折叠块：接口来源开关（Codex 原生 / 其他家）+ 三行字段或本地短句。
#[allow(clippy::too_many_arguments)]
fn svc_block(
    ui: &mut Ui,
    t: &theme::Theme,
    wb: &dyn Fn(String) -> String,
    title: &str,
    key: &str,
    ep: &mut ServiceEndpoint,
    custom: &mut HashSet<String>,
    note: Option<&'static str>,
    always: impl FnOnce(&mut Ui),
    rows: impl FnOnce(&mut Ui, &mut ServiceEndpoint),
) {
    let was = svc_is_custom(&ep.base_url, custom.contains(key));
    let head = svc_title(title, was);
    theme::collapsing(ui, t, &format!("svc-{key}"), &head, |ui| {
        let mut on = was;
        let note_part = note.map(|n| format!("；{n}")).unwrap_or_default();
        let tip = wb(format!(
            "{key} · 接口来源：{SOURCE_DESC}{note_part}；保存时先自动备份原文件；{SAVE_TIP}"
        ));
        theme::row_tip(
            ui,
            t,
            "改用其他家的接口",
            SOURCE_DESC,
            Some(&format!("{key} · 接口来源")),
            &tip,
            330.0,
            |ui| {
                let switch =
                    theme::toggle_switch_salted(ui, &mut on, t, format!("svc-{key}-custom"));
                theme::tip(switch, t, &tip);
            },
        );
        always(ui);
        if on && !was {
            custom.insert(key.to_string());
        } else if !on && was {
            custom.remove(key);
            ep.base_url.clear();
        }
        if on {
            rows(ui, ep);
        } else {
            let note = svc_native_note(key);
            let ntip = wb(format!(
                "{key} · 当前：Codex 原生：{note}；要改用其他家的接口，打开上方「改用其他家的接口」"
            ));
            ui.add_space(6.0);
            let resp = ui.add(Label::new(theme::weak(t, NATIVE_SHORT)));
            theme::tip(resp, t, &ntip);
            ui.add_space(4.0);
        }
    });
}

/// 渲染「Codex 各服务的模型接口」卡片（服务折叠块、magpie、预测三开关）。
pub(crate) fn services_section(app: &mut App, ui: &mut Ui, wb: &dyn Fn(String) -> String) {
    let t = app.theme.clone();
    let configured = match &app.services_form {
        Ok(form) => configured_service_count(form, &app.svc_custom),
        Err(_) => 0,
    };
    let badge = format!("已配置 {configured} 项");
    let tip_text = wb(format!(
        "{INTRO}\n{DICTATION_NOTE}\n{PROPRIETARY_NOTE}\n保存时先自动备份原文件；{SAVE_TIP}"
    ));
    ff_ui::card_tip(
        ui,
        &t,
        theme::Icon::Plug,
        "Codex 各服务的模型接口",
        &tip_text,
        Some((badge.as_str(), theme::ff::CANOPY)),
        |ui| {
            let mut svc_custom = std::mem::take(&mut app.svc_custom);
            let mut services_form = std::mem::replace(&mut app.services_form, Err(String::new()));
            let mut goto: Option<Page> = None;
            match &mut services_form {
                Err(e) => {
                    let desc = format!("读取服务接口配置失败：{e}");
                    let tip =
                        format!("读取服务接口配置失败：{e}；请检查服务配置文件是否为合法 JSON");
                    theme::row_tip(ui, &t, "读取失败", &desc, None, &tip, 0.0, |_| ());
                }
                Ok(form) => {
                    let mut svc =
                        |ui: &mut Ui,
                         spec: &SvcSpec,
                         ep: &mut ServiceEndpoint,
                         note: Option<&'static str>,
                         always: &mut dyn FnMut(&mut Ui)| {
                            svc_block(
                                ui,
                                &t,
                                wb,
                                spec.title,
                                spec.key,
                                ep,
                                &mut svc_custom,
                                note,
                                |ui| always(ui),
                                |ui, ep| {
                                    proxy_rows(
                                        ui,
                                        &t,
                                        wb,
                                        spec.title,
                                        spec.key,
                                        spec.model_desc,
                                        spec.model_ph,
                                        ep,
                                    )
                                },
                            );
                        };
                    theme::subsection_header(ui, &t, "语音与听写");
                    svc(ui, &TRANSCRIBE, &mut form.transcribe, None, &mut |_| ());
                    svc(ui, &VOICE, &mut form.voice, None, &mut |_| ());
                    svc(
                        ui,
                        &DICTATION,
                        &mut form.dictation,
                        Some(DICTATION_NOTE),
                        &mut |_| (),
                    );
                    theme::subsection_header(ui, &t, "输入框预测");
                    svc(ui, &PREDICTION, &mut form.prediction, None, &mut |ui| {
                        prediction_switches(app, ui, &t, wb, &mut goto);
                    });
                    theme::subsection_header(ui, &t, "图像生成");
                    svc(ui, &IMAGES, &mut form.images, None, &mut |_| ());
                    theme::subsection_header(ui, &t, "电脑操控");
                    svc(ui, &CUA, &mut form.cua, Some(PROPRIETARY_NOTE), &mut |_| ());
                    let handoff_tip = wb(format!(
                        "{SKYDIVE_HANDOFF_TITLE}：{SKYDIVE_HANDOFF_DESC}；{SKYDIVE_GOTO_TIP}"
                    ));
                    theme::row_tip(
                        ui,
                        &t,
                        SKYDIVE_HANDOFF_TITLE,
                        SKYDIVE_HANDOFF_DESC,
                        None,
                        &handoff_tip,
                        150.0,
                        |ui| {
                            let btn = theme::secondary_button(ui, SKYDIVE_GOTO_LABEL, &t);
                            if theme::tip(btn, &t, &handoff_tip).clicked() {
                                goto = Some(Page::Skydive);
                            }
                        },
                    );
                    theme::subsection_header(ui, &t, "模型列表");
                    crate::services_magpie::magpie_block(ui, &t, wb, form);
                }
            }
            app.services_form = services_form;
            app.svc_custom = svc_custom;
            let ctx = ui.ctx().clone();
            if let Some(page) = goto {
                app.set_page(&ctx, page);
            }
        },
    );
}
