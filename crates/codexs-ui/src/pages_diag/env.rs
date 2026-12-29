//! 「服务与诊断」页的环境渲染：域名指向、证书与未识别请求三张卡片。

use codexs_ctl::files;
use egui::{Label, RichText, Ui};

use super::{FixAction, plain_row};
use crate::actions;
use crate::app::App;
use crate::ff_ui;
use crate::pages_logs::{aggregate_unmodeled, format_unmodeled_group};
use crate::theme::{self, Theme};

/// 域名指向卡片常驻短句（≤30 字；完整说明 `hosts_note_tip` 进悬停 tip）。
pub(super) const HOSTS_NOTE_SHORT: &str = "让 Codex 的请求走到 Codexs";
/// 未识别请求卡片常驻短句（≤30 字；完整说明进悬停 tip）。
pub(super) const UNMODELED_NOTE_SHORT: &str = "Codex 发出、Codexs 未模拟的请求，重启后清零";

impl App {
    /// 「域名指向」卡片：hosts 行（域名 + 正常/缺失徽章）与卡头右侧「自动补齐」主按钮。
    pub(super) fn show_hosts_card(&mut self, ui: &mut Ui, theme: &Theme, ctx: &egui::Context) {
        let missing = self.hosts.present.iter().filter(|p| !**p).count();
        let hosts_path = actions::display_path(&self.hosts.path);
        let busy = self.busy.clone();
        let hosts_inflight = self.hosts_inflight;
        let hosts_busy = busy.as_deref() == Some(FixAction::EnsureHosts.label());
        let fill_tip = if hosts_busy || hosts_inflight {
            "正在补齐域名指向，请稍候…".to_string()
        } else if busy.is_some() {
            format!("正在{}，请稍候…", busy.as_deref().unwrap_or("处理"))
        } else {
            format!(
                "把缺少的域名指向追加写入 {hosts_path}（先自动备份）；写入 hosts 需要管理员权限，补齐后会自动重新体检"
            )
        };
        let hosts_note_tip = format!(
            "hosts 文件完整路径：{hosts_path}。每一行是 Codex 需要的域名指向；「正常」表示文件里已有，「缺失」表示没有，可点「自动补齐」修复"
        );
        let fill_hosts = ff_ui::card_with(
            ui,
            theme,
            theme::Icon::Plug,
            "域名指向",
            |ui| {
                if missing > 0 {
                    let kind = theme::ButtonKind::Primary;
                    let text = if hosts_busy {
                        "修复中…"
                    } else {
                        "自动补齐"
                    };
                    let enabled = busy.is_none() && !hosts_inflight;
                    theme::header_button(ui, theme, text, kind, enabled, &fill_tip)
                } else {
                    false
                }
            },
            |ui| {
                let note = ui.add(Label::new(theme::weak(theme, HOSTS_NOTE_SHORT)));
                theme::tip(note, theme, &hosts_note_tip);
                if let Some(error) = self.hosts.error.clone() {
                    theme::row(ui, theme, "读取失败", &error, None, 0.0, |_| ());
                }
                for (entry, present) in files::REQUIRED_HOSTS.iter().zip(self.hosts.present.iter())
                {
                    let mapping = format!("{} {}", entry.ip, entry.host);
                    let (label, color, desc, tip_text) = if *present {
                        (
                            "正常",
                            theme::ff::LANDED,
                            "已指向 Codexs，Codex 的请求会被接管",
                            format!(
                                "{mapping} 已在 hosts 文件里，Codex 的请求会指向本机 Codexs\n文件：{hosts_path}"
                            ),
                        )
                    } else {
                        (
                            "缺失",
                            theme::ff::CUTAWAY,
                            "未指向 Codexs，Codex 会连到官方或连不上（点「自动补齐」修复）",
                            format!(
                                "hosts 文件缺少 {mapping}，Codex 可能连不上 Codexs；点「自动补齐」写入\n文件：{hosts_path}"
                            ),
                        )
                    };
                    theme::row_tip(ui, theme, entry.host, desc, None, &tip_text, 72.0, |ui| {
                        let resp = theme::badge(ui, theme, label, color);
                        theme::tip(resp, theme, &tip_text);
                    });
                }
            },
        );
        if fill_hosts {
            self.run_fix(ctx, FixAction::EnsureHosts);
        }
    }

    /// 「证书」卡片：三张证书（有效至 日期 / 已过期 / 不可用）与卡头右侧状态徽章。
    pub(super) fn show_certs_card(&self, ui: &mut Ui, theme: &Theme) {
        let now = chrono::Utc::now().timestamp();
        let all_ok = !self.certs.is_empty()
            && self
                .certs
                .iter()
                .all(|cert| matches!(&cert.info, Ok(info) if info.not_after > now));
        let (badge, color) = if all_ok {
            ("有效", theme::ff::LANDED)
        } else {
            ("过期·不可用", theme::ff::CUTAWAY)
        };
        ff_ui::card(
            ui,
            theme,
            theme::Icon::Shield,
            "证书",
            Some((badge, color)),
            |ui| {
                for cert in &self.certs {
                    let label = cert_label(cert.label);
                    let path_text = actions::display_path(&cert.path);
                    match &cert.info {
                        Ok(info) => {
                            let sans = if info.sans.is_empty() {
                                "-".to_string()
                            } else {
                                info.sans.join(", ")
                            };
                            let raw_detail = format!("{} · SAN：{}", info.subject, sans);
                            let expired = info.not_after <= now;
                            let until = chrono::DateTime::from_timestamp(info.not_after, 0)
                                .map(|dt| dt.format("%Y-%m-%d").to_string())
                                .unwrap_or_else(|| files::format_unix_ts(info.not_after));
                            let (desc, left_tip) = if expired {
                                (
                                    format!(
                                        "{label}证书：已过期（到期日 {until}），Codex 会报证书错误，可点上方「重新生成证书」修复"
                                    ),
                                    format!(
                                        "{label}证书已过期（到期日 {until}），Codex 可能不再信任 Codexs；需要重新生成证书\n技术细节：{raw_detail}\n文件：{path_text}"
                                    ),
                                )
                            } else {
                                (
                                    format!(
                                        "{label}证书：有效至 {until}，Codex 可以正常建立 HTTPS 连接"
                                    ),
                                    format!(
                                        "{label}证书有效至 {until}，到期前无需处理；到期后 Codex 会不信任本地 HTTPS 服务\n技术细节：{raw_detail}\n文件：{path_text}"
                                    ),
                                )
                            };
                            let value_tip = if expired {
                                format!(
                                    "证书已过期（到期日 {until}），Codex 可能不再信任 Codexs；需要重新生成证书\n文件：{path_text}"
                                )
                            } else {
                                format!(
                                    "证书有效至 {until}，到期前无需处理；到期后 Codex 会不信任本地 HTTPS 服务\n文件：{path_text}"
                                )
                            };
                            theme::row_tip(ui, theme, label, &desc, None, &left_tip, 150.0, |ui| {
                                let resp = if expired {
                                    let text = RichText::new("已过期")
                                        .size(13.0)
                                        .color(theme::ff::CUTAWAY);
                                    ui.add(Label::new(text))
                                } else {
                                    let text = theme::value(theme, format!("有效至 {until}"));
                                    ui.add(Label::new(text))
                                };
                                theme::tip(resp, theme, &value_tip);
                            });
                        }
                        Err(e) => {
                            let desc =
                                format!("{label}证书缺失或无法读取，可点上方「重新生成证书」修复");
                            let tip_text = format!(
                                "{label}证书无法读取或已损坏：{e}\n文件：{path_text}；请检查证书文件或重新生成"
                            );
                            theme::row_tip(ui, theme, label, &desc, None, &tip_text, 72.0, |ui| {
                                let text =
                                    RichText::new("不可用").size(13.0).color(theme::ff::CUTAWAY);
                                let resp = ui.add(Label::new(text));
                                theme::tip(resp, theme, &tip_text);
                            });
                        }
                    }
                }
            },
        );
    }

    /// 「未识别请求」卡片：未识别请求分组行与卡头右侧「刷新」次按钮。
    pub(super) fn show_unmodeled_card(&mut self, ui: &mut Ui, theme: &Theme, ctx: &egui::Context) {
        let count = self
            .unmodeled
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|d| d.count);
        let title = match count {
            Some(count) => format!("未识别请求（{count} 条）"),
            None => "未识别请求".to_string(),
        };
        let can_refresh = self.health.is_some();
        let refresh_tip = if can_refresh {
            "重新向本地服务获取未识别请求列表；只读，不会改动任何文件"
        } else {
            "本地服务未运行，启动后再刷新"
        };
        let routes_manifest = actions::display_path(&self.cfg.routes.manifest);
        let note_tip = format!(
            "这些请求是 Codex 发出来的，但 Codexs 没有对应的模拟接口，Codex 里可能显示报错。服务重启后计数清零\n未识别请求是 Codex 发了请求但 Codexs 没有对应模拟接口的请求；可在路由清单 {routes_manifest} 里补充对应接口"
        );
        let refresh = ff_ui::card_with(
            ui,
            theme,
            theme::Icon::List,
            &title,
            |ui| {
                let kind = theme::ButtonKind::Secondary;
                theme::header_button(ui, theme, "刷新", kind, can_refresh, refresh_tip)
            },
            |ui| {
                let note = ui.add(Label::new(theme::weak(theme, UNMODELED_NOTE_SHORT)));
                theme::tip(note, theme, &note_tip);
                if self.health.is_none() {
                    plain_row(
                        ui,
                        theme,
                        "服务未运行",
                        "启动本地服务后可以在这里查看未识别请求",
                    );
                } else {
                    match &self.unmodeled {
                        None => plain_row(
                            ui,
                            theme,
                            "正在获取…",
                            "正在从本地服务读取未识别请求，稍等片刻",
                        ),
                        Some(Err(e)) => {
                            let desc = format!("读取失败：{e}");
                            theme::row(ui, theme, "读取失败", &desc, None, 0.0, |_| ());
                        }
                        Some(Ok(data)) if data.items.is_empty() => {
                            plain_row(ui, theme, "没有未识别请求", "目前没有找不到对应接口的请求");
                        }
                        Some(Ok(data)) => {
                            for group in aggregate_unmodeled(&data.items) {
                                let text = format_unmodeled_group(&group);
                                let count = format!("{} 次", group.count);
                                let tip_text = format!(
                                    "未识别请求：{text}\n最近一次 {}，共出现 {} 次；Codex 可能因此报错。可在 {routes_manifest} 里补充对应的模拟接口",
                                    group.ts, group.count
                                );
                                theme::mono_pair_row(
                                    ui,
                                    theme,
                                    &text,
                                    12.5,
                                    &count,
                                    theme.text_secondary,
                                    72.0,
                                    &tip_text,
                                );
                            }
                        }
                    }
                }
            },
        );
        if refresh {
            self.unmodeled_dirty = true;
            self.last_poll = f64::NEG_INFINITY;
            ctx.request_repaint();
        }
    }
}

fn cert_label(label: &str) -> &str {
    match label {
        "chatgpt" => "chatgpt 服务",
        "ab" => "ab 服务",
        "CA" => "根证书",
        other => other,
    }
}
