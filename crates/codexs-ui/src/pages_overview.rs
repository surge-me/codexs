//! 概览页：本地服务、当前账号与文件位置三张卡片；客户端配置页渲染迁至 `pages_overview/codex.rs`。

mod codex;

use egui::{Label, RichText, Ui};

use crate::actions;
use crate::app::{App, Page};
use crate::ff_ui;
use crate::theme;

const STATUS_TIP: &str = "本地服务当前是否在运行。运行中表示 Codexs 伪后端（伪装的后端）已启动，会接管 Codex 的请求；已停止时 Codex 无法连接。每 1 秒自动检测一次";

impl App {
    pub(crate) fn show_overview(&mut self, ui: &mut Ui) {
        let theme = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let busy_note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let running = self.health.is_some();
        let checking = self.last_poll == f64::NEG_INFINITY;
        let health = self.health.clone();
        let status_text = match &health {
            Some(h) => format!("运行中 · {}", h.version),
            None if checking => "正在检测…".to_string(),
            None => "已停止".to_string(),
        };
        let dot_color = if running {
            theme.success
        } else if checking {
            theme.accent
        } else {
            theme.text_weak
        };
        let status_color = if running {
            theme.ink
        } else {
            theme.text_secondary
        };
        let (status_badge, status_badge_color) = if running {
            ("运行中", theme::ff::LANDED)
        } else if checking {
            ("正在检测…", theme::ff::SKY)
        } else {
            ("已停止", theme.text_weak)
        };
        let uptime = health
            .as_ref()
            .map_or_else(|| "—".to_string(), |h| format_uptime(h.uptime_ms));
        let routes = health
            .as_ref()
            .and_then(|h| h.routes)
            .or_else(|| self.routes_count.as_ref().ok().map(|n| *n as u64));
        let routes_text = routes.map_or_else(|| "—".to_string(), |n| format!("{n} 条"));
        let unmodeled_text = health
            .as_ref()
            .and_then(|h| h.unmodeled_count)
            .map_or_else(|| "—".to_string(), |n| format!("{n} 次"));
        let server = self.cfg.server.clone();
        let busy_text = self.busy.as_ref().map_or_else(
            || "启动、停止或重载本地服务".to_string(),
            |b| format!("正在执行：{b}…"),
        );
        let account_path = actions::display_path(&self.cfg.data.account);
        let account_rows: Result<(String, String, String), String> = match self.account.clone() {
            Ok(acct) => {
                let display = self
                    .catalog
                    .as_ref()
                    .ok()
                    .and_then(|catalog| catalog.lookup(&acct.plan_type).ok())
                    .map(|spec| spec.display_name.clone())
                    .unwrap_or_else(|| acct.plan_type.clone());
                Ok((acct.name, acct.email, display))
            }
            Err(e) => Err(e),
        };
        let config_text = actions::display_path(&self.config_path);
        let data_text = actions::display_path(&self.cfg.data.dir);
        let codex_home = codexs_ctl::files::expand_client_path(&self.cfg.client.codex_home);
        let codex_text = actions::display_path(&codex_home);

        let mut cmd: Option<codexs_ctl::ServerCmd> = None;
        let mut go_models = false;
        ff_ui::card(
            ui,
            &theme,
            theme::Icon::Home,
            "本地服务",
            Some((status_badge, status_badge_color)),
            |ui| {
                theme::row_tip(ui, &theme, "状态", "", None, STATUS_TIP, 200.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let text = RichText::new(&status_text).size(13.0).color(status_color);
                    let resp = ui.add(Label::new(text));
                    theme::tip(resp, &theme, STATUS_TIP);
                    let dot = theme::status_dot(ui, dot_color, 8.0);
                    theme::tip(dot, &theme, STATUS_TIP);
                });
                let text_rows: [(&str, &str, &str, &str); 3] = [
                    (
                        "运行时长",
                        "服务本次启动后已运行的时间",
                        &uptime,
                        "本地服务本次启动后已经运行了多久；服务停止时显示 —",
                    ),
                    (
                        "已识别的接口",
                        "Codexs 能模拟的请求种类",
                        &routes_text,
                        "Codexs 能模拟的接口数量（来自路由清单）；数量越多，Codex 的请求越少报错",
                    ),
                    (
                        "未识别的请求",
                        "找不到对应模拟接口的请求，可在“服务与诊断”里查看",
                        &unmodeled_text,
                        "找不到对应模拟接口的请求次数；可到「服务与诊断」查看详情并补充路由",
                    ),
                ];
                for (label, desc, text, tip_text) in text_rows {
                    theme::row_tip(ui, &theme, label, desc, None, tip_text, 200.0, |ui| {
                        let resp = ui.add(Label::new(theme::value(&theme, text)));
                        theme::tip(resp, &theme, tip_text);
                    });
                }
                let listener_rows: [(&str, &str, &str, &str); 3] = [
                    (
                        "chatgpt / auth 地址",
                        "Codex 客户端连接这些地址",
                        &server.chatgpt_listen,
                        "Codex 把 chatgpt.com、auth.openai.com 等请求发到这个本地 HTTPS 地址（来自配置 [server]）",
                    ),
                    (
                        "ab 地址",
                        "",
                        &server.ab_listen,
                        "Codex 把 ab.chatgpt.com 的请求发到这个本地 HTTPS 地址（来自配置 [server]）",
                    ),
                    (
                        "管理地址",
                        "",
                        &server.admin_listen,
                        "Codexs 管理接口，仅本机可访问；用于健康检查、查看未识别请求和远程控制服务",
                    ),
                ];
                for (label, desc, addr, tip_text) in listener_rows {
                    theme::row_tip(ui, &theme, label, desc, None, tip_text, 220.0, |ui| {
                        let resp = ui.add(Label::new(theme::mono_value(&theme, addr)));
                        theme::tip(resp, &theme, tip_text);
                    });
                }
                let op_tip = "启动、停止、重启或重载本地服务；操作在后台执行，期间按钮会暂时禁用";
                theme::row_tip(
                    ui,
                    &theme,
                    "服务操作",
                    &busy_text,
                    None,
                    op_tip,
                    300.0,
                    |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            let with_busy = |normal: &str| match &busy_note {
                                Some(note) => format!("{normal}（{note}）"),
                                None => normal.to_string(),
                            };
                            let reload = theme::secondary_button(ui, "重载配置", &theme);
                            let reload = theme::tip(
                                reload,
                                &theme,
                                with_busy(
                                    "重新读取 config/codexs.toml 并热加载，不中断正在处理的请求",
                                ),
                            );
                            if reload.clicked() {
                                cmd = Some(codexs_ctl::ServerCmd::Reload);
                            }
                            let restart = theme::secondary_button(ui, "重启", &theme);
                            let restart = theme::tip(
                                restart,
                                &theme,
                                with_busy("停止后重新启动本地服务；改了监听端口或证书后用它生效"),
                            );
                            if restart.clicked() {
                                cmd = Some(codexs_ctl::ServerCmd::Restart);
                            }
                            let stop = if running {
                                theme::danger_button(ui, "停止", &theme)
                            } else {
                                theme::secondary_button(ui, "停止", &theme)
                            };
                            let stop = theme::tip(
                                stop,
                                &theme,
                                with_busy(
                                    "停止本地服务；停止后 Codex 将无法连接 Codexs（不会删除任何文件）",
                                ),
                            );
                            if stop.clicked() {
                                cmd = Some(codexs_ctl::ServerCmd::Stop);
                            }
                            let start = if running {
                                theme::secondary_button(ui, "启动", &theme)
                            } else {
                                theme::primary_button(ui, "启动", &theme)
                            };
                            let start = theme::tip(
                                start,
                                &theme,
                                with_busy("启动本地服务，让 Codex 的请求走 Codexs；启动后自动开始健康检查"),
                            );
                            if start.clicked() {
                                cmd = Some(codexs_ctl::ServerCmd::Start);
                            }
                        });
                    },
                );
                let models_tip = "前往「模型与接口」页管理 Codex 的默认模型、多套模型提供方、模型目录，以及 Codexs 本地服务转发的语音转写、图像、搜索等模型接口";
                theme::row_tip(
                    ui,
                    &theme,
                    "模型与接口",
                    "管理 Codex 用的各种模型接口：对话、代码审查、语音转写、图像、搜索等",
                    None,
                    models_tip,
                    150.0,
                    |ui| {
                        let resp = theme::secondary_button(ui, "去配置 →", &theme);
                        if theme::tip(resp, &theme, models_tip).clicked() {
                            go_models = true;
                        }
                    },
                );
            },
        );
        if let Some(cmd) = cmd {
            self.spawn_server_action(&ctx, cmd);
        }
        if go_models {
            self.set_page(&ctx, Page::Models);
        }

        let go_tip = "前往「账号与套餐」页修改名字、邮箱和套餐";
        let go_account = ff_ui::card_with(
            ui,
            &theme,
            theme::Icon::User,
            "当前账号",
            |ui| {
                let resp = theme::secondary_button(ui, "去修改 →", &theme);
                theme::tip(resp, &theme, go_tip).clicked()
            },
            |ui| match &account_rows {
                Ok((name, email, display)) => {
                    let name_tip = format!(
                        "Codex 界面里显示的名字；来自 {account_path}，修改请点「去修改 →」"
                    );
                    theme::row_tip(ui, &theme, "名字", "", None, &name_tip, 320.0, |ui| {
                        let resp = ui.add(Label::new(theme::value(&theme, name)));
                        theme::tip(resp, &theme, &name_tip);
                    });
                    let email_tip =
                        format!("Codex 账号的邮箱地址；来自 {account_path}，修改请点「去修改 →」");
                    theme::row_tip(ui, &theme, "邮箱", "", None, &email_tip, 320.0, |ui| {
                        let resp = ui.add(Label::new(theme::value(&theme, email)));
                        theme::tip(resp, &theme, &email_tip);
                    });
                    let plan_tip =
                        "当前套餐档位，决定 Codex 里显示的用量额度；修改请点「去修改 →」";
                    theme::row_tip(ui, &theme, "套餐", "", None, plan_tip, 320.0, |ui| {
                        let resp = theme::badge(ui, &theme, display, theme.accent);
                        theme::tip(resp, &theme, plan_tip);
                    });
                }
                Err(e) => {
                    let desc = format!("账号档案读取失败：{e}");
                    let tip_text = format!(
                        "读取账号档案失败：{e}；可到「账号与套餐」页重新填写并保存（会先自动备份原文件）"
                    );
                    theme::row_tip(ui, &theme, "读取失败", &desc, None, &tip_text, 0.0, |_| ());
                }
            },
        );
        if go_account {
            self.set_page(&ctx, Page::Account);
        }

        ff_ui::card(ui, &theme, theme::Icon::List, "文件位置", None, |ui| {
            let mut path_row = |label: &str, desc: &str, path: &str, tip_text: String| {
                theme::row_tip(ui, &theme, label, desc, None, &tip_text, 400.0, |ui| {
                    let text = theme::mono_value(&theme, path);
                    let resp = ui.add(Label::new(text).wrap());
                    theme::tip(resp, &theme, &tip_text);
                });
            };
            path_row(
                "配置文件",
                "Codexs 自己的配置文件",
                &config_text,
                format!("Codexs 的配置文件完整路径：{config_text}"),
            );
            path_row(
                "数据目录",
                "账号、设置与模拟数据",
                &data_text,
                format!("账号档案、用户设置和功能开关快照所在目录：{data_text}"),
            );
            path_row(
                "Codex 配置目录",
                "Codex 客户端读取配置和登录文件的位置",
                &codex_text,
                format!("Codex 客户端读取 config.toml 和 auth.json 的位置：{codex_text}"),
            );
        });
    }
}

pub(crate) fn format_uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 60 {
        format!("{seconds} 秒")
    } else if seconds < 3600 {
        format!("{} 分 {} 秒", seconds / 60, seconds % 60)
    } else if seconds < 86_400 {
        format!("{} 小时 {} 分", seconds / 3600, (seconds % 3600) / 60)
    } else {
        format!("{} 天 {} 小时", seconds / 86_400, (seconds % 86_400) / 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::format_uptime;

    #[test]
    fn uptime_formatting_covers_units() {
        assert_eq!(format_uptime(0), "0 秒");
        assert_eq!(format_uptime(12_300), "12 秒");
        assert_eq!(format_uptime(125_000), "2 分 5 秒");
        assert_eq!(format_uptime(3_725_000), "1 小时 2 分");
        assert_eq!(format_uptime(90_000_000), "1 天 1 小时");
    }
}
