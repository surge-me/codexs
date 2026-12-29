//! 模型与接口页：多套模型提供方、默认/审查模型、模型目录与 Codexs 服务转发的各类模型接口。

use egui::{Align, ComboBox, Frame, Label, Layout, Margin, RichText, Stroke, TextEdit, Ui, Vec2};

use crate::actions;
use crate::app::{App, TaskMessage};
use crate::ff_ui;
use crate::native_models::{
    NATIVE_MODE_WARNING, is_native_model, native_model_options, switch_to_native,
};
use crate::pages_diag::backup_text;
use crate::theme;

/// 插件 id → 中文名（去掉 `@openai-bundled` 后缀后映射；其余用去后缀的名字）。
pub(crate) fn plugin_label(id: &str) -> String {
    let base = id.strip_suffix("@openai-bundled").unwrap_or(id);
    match base {
        "codex-app-tools" => "应用工具".to_string(),
        "browser" => "浏览器".to_string(),
        "unified-computer-use" => "电脑操控".to_string(),
        "visualize" => "可视化图表".to_string(),
        other => other.to_string(),
    }
}

/// `[features]` 已知键 → (中文名, 一句话说明)。
pub(crate) use crate::feature_labels::feature_label;

/// 页头「保存全部改动」后台任务标签：同时保存默认模型与转发接口两部分。
const ALL_BUSY: &str = "保存全部改动";
/// 客户端配置页「保存配置」后台任务标签（保存函数在 `pages_overview/codex.rs`）。
pub(crate) const CODEX_SAVE_BUSY: &str = "保存配置";
const PROVIDER_BUSY: &str = "保存提供方";
const DELETE_BUSY: &str = "删除提供方";

/// 「ChatGPT 后端地址（openai_base_url）」留空后果的补充说明。
pub(crate) const BASE_URL_EMPTY_NOTE: &str = "注意：本机 hosts 把 chatgpt.com 指到 Codexs，留空后请求会回到 chatgpt.com，Codexs 未建模 /backend-api/codex/responses → 404（除非你已改用官方后端）";

/// 鉴权方式分段选项（2 项互斥，R5 分段）：值编码 `token` / `env_key`，显示「固定令牌」「环境变量名」。
pub(crate) const AUTH_SEGMENTS: [(&str, &str); 2] =
    [("token", "固定令牌"), ("env_key", "环境变量名")];

/// 表单鉴权方式 → 分段值。
pub(crate) fn auth_segment_value(auth: actions::ProviderAuth) -> &'static str {
    match auth {
        actions::ProviderAuth::Token => AUTH_SEGMENTS[0].0,
        actions::ProviderAuth::EnvKey => AUTH_SEGMENTS[1].0,
    }
}

/// 分段值 → 表单鉴权方式（未知值回落固定令牌）。
pub(crate) fn auth_from_segment(value: &str) -> actions::ProviderAuth {
    if value == AUTH_SEGMENTS[1].0 {
        actions::ProviderAuth::EnvKey
    } else {
        actions::ProviderAuth::Token
    }
}

/// 提供方行短徽章（原 desc 里的密钥状态）：密钥已设置 / 需要 OpenAI 登录 / 无需密钥。
pub(crate) fn provider_auth_badges(
    secret: &str,
    requires_openai_auth: bool,
) -> Vec<(&'static str, egui::Color32)> {
    let mut out = Vec::new();
    if !secret.trim().is_empty() {
        out.push(("密钥已设置", theme::ff::LANDED));
    }
    if requires_openai_auth {
        out.push(("需要 OpenAI 登录", theme::ff::HOLD));
    }
    if out.is_empty() {
        out.push(("无需密钥", theme::ff::NEUTRAL));
    }
    out
}

fn model_label(m: &actions::ModelOption) -> String {
    let n = m.display_name.trim();
    if n.is_empty() || n == m.slug {
        m.slug.clone()
    } else {
        format!("{n}（{}）", m.slug)
    }
}

fn catalog_options(c: &[actions::ModelOption], with_default: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if with_default {
        out.push((String::new(), "跟默认模型一样（不单独设置）".into()));
    }
    for m in c {
        out.push((m.slug.clone(), model_label(m)));
    }
    out
}

fn selected_model(c: &[actions::ModelOption], v: &str, empty: &str) -> String {
    if v.trim().is_empty() {
        return empty.into();
    }
    let found = c.iter().find(|m| m.slug == v);
    found.map(model_label).unwrap_or_else(|| v.into())
}

fn provider_label(p: &actions::ProviderForm) -> String {
    let n = p.name.trim();
    if n.is_empty() {
        p.id.clone()
    } else {
        n.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn combo<T: PartialEq + Clone>(
    ui: &mut Ui,
    t: &theme::Theme,
    salt: &str,
    sel: &str,
    opts: &[(T, String)],
    v: &mut T,
    w: f32,
) -> egui::Response {
    let r = ComboBox::from_id_salt(salt)
        .width(w)
        .truncate()
        .selected_text(RichText::new(sel).size(13.0).color(t.ink))
        .icon(|ui, rect, vis, _| {
            let ir = egui::Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            theme::paint_icon(
                ui.painter(),
                ir,
                theme::Icon::ChevronDown,
                vis.fg_stroke.color,
            );
        })
        .show_ui(ui, |ui| {
            for (val, label) in opts {
                ui.selectable_value(v, val.clone(), label);
            }
        });
    r.response
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn tr(
    ui: &mut Ui,
    t: &theme::Theme,
    label: &str,
    desc: &str,
    hint: &str,
    tip: &str,
    v: &mut String,
    ph: &str,
    mono: bool,
) {
    theme::row_tip(ui, t, label, desc, Some(hint), tip, 330.0, |ui| {
        let r = theme::text_input(ui, t, v, 310.0, ph, mono, ("m", hint));
        theme::tip(r, t, tip);
    });
}

#[allow(clippy::too_many_arguments)]
fn mr(
    ui: &mut Ui,
    t: &theme::Theme,
    label: &str,
    desc: &str,
    hint: &str,
    tip: &str,
    cat: &[actions::ModelOption],
    def: bool,
    v: &mut String,
) {
    theme::row_tip(ui, t, label, desc, Some(hint), tip, 330.0, |ui| {
        if cat.is_empty() {
            let r = theme::text_input(ui, t, v, 310.0, "输入模型名称", false, ("m", hint));
            theme::tip(r, t, tip);
        } else {
            let empty = if def {
                "跟默认模型一样（不单独设置）"
            } else {
                "（未设置）"
            };
            let sel = selected_model(cat, v, empty);
            let opts = catalog_options(cat, def);
            let r = combo(ui, t, hint, &sel, &opts, v, 310.0);
            theme::tip(r, t, tip);
        }
    });
}

impl App {
    /// 从磁盘重读 `config.toml` 相关的表单并刷新基线（任一处保存后调用，两页互相同步）。
    /// 有未保存改动的表单默认保留内存值（不静默丢弃）；`force_codex` / `force_top` 用于「本次刚保存」或手动重载。
    pub(crate) fn reload_codex_forms(
        &mut self,
        cfg: &codexs_core::config::CodexsConfig,
        force_codex: bool,
        force_top: bool,
    ) {
        let codex_dirty = self
            .codex_form
            .as_ref()
            .is_ok_and(|form| *form != self.baselines.codex_form);
        if force_codex || !codex_dirty {
            self.codex_form = actions::load_codex_form(cfg);
            self.baselines.codex_form = self.codex_form.clone().unwrap_or_default();
        }
        let top_dirty = self
            .models_top
            .as_ref()
            .is_ok_and(|top| *top != self.baselines.models_top);
        if force_top || !top_dirty {
            self.models_top = actions::load_models_top(cfg);
            self.baselines.models_top = self.models_top.clone().unwrap_or_default();
        }
        self.providers =
            actions::read_codex_text(cfg).and_then(|text| actions::load_providers(&text));
        self.model_catalog = actions::load_model_catalog(cfg);
    }

    /// 从磁盘重读 `fake_services.json` 表单并刷新基线；会话内「改用其他家的接口」标记清零（持久状态由 `base_url` 表达）。
    pub(crate) fn reload_services_form(&mut self) {
        self.services_form = actions::load_services_form(&self.cfg.data.services);
        self.baselines.services_form = self.services_form.clone().unwrap_or_default();
        self.svc_custom.clear();
    }

    pub(crate) fn show_models(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let wb = |s: String| {
            note.as_ref()
                .map_or_else(|| s.clone(), |n| format!("{s}（{n}）"))
        };
        let path = actions::display_path(&actions::codex_config_path(&self.cfg));
        let providers = self.providers.clone().unwrap_or_default();
        let perr = self.providers.as_ref().err().cloned();
        let catalog = self.model_catalog.clone();
        let dprov = self
            .models_top
            .as_ref()
            .map(|x| x.model_provider.trim().to_string())
            .unwrap_or_default();
        let mut open_new = false;
        let (mut edit_id, mut del_click): (Option<String>, Option<String>) = (None, None);
        let (mut form_save, mut form_cancel) = (false, false);

        ui.add_enabled_ui(!busy, |ui| {
            let (native_badge, native_badge_color) = match &self.models_top {
                Ok(top) => {
                    if is_native_model(
                        &top.model_provider,
                        &top.openai_base_url,
                        &top.model_catalog_json,
                    ) {
                        ("原生", theme::ff::LANDED)
                    } else {
                        ("自定义", theme::ff::CANOPY)
                    }
                }
                Err(_) => ("读取失败", theme::ff::CUTAWAY),
            };
            ff_ui::card(
                ui,
                &t,
                theme::Icon::Plug,
                "默认模型",
                Some((native_badge, native_badge_color)),
                |ui| {
            match &mut self.models_top {
                Err(e) => {
                    let desc = format!("读取 Codex 配置失败：{e}");
                    let tip = format!("读取 config.toml 失败：{e}；请检查 {path} 是否可读且是合法 TOML");
                    theme::row_tip(ui, &t, "读取失败", &desc, None, &tip, 0.0, |_| ());
                }
                Ok(top) => {
                    let was_native = is_native_model(&top.model_provider, &top.openai_base_url, &top.model_catalog_json);
                    let mut native = was_native;
                    let ntip = wb(format!("主模型：Codex 原生模型（默认）：打开后保存会删除 model_provider / openai_base_url / model_catalog_json（非原生模型名的 model / review_model 一并清空）；关闭后请在「默认提供方」选提供方；改完点右上角「保存全部改动」写入 {path}（先自动备份），重启 Codex 生效；{NATIVE_MODE_WARNING}"));
                    theme::row_tip(ui, &t, "主模型：Codex 原生模型（默认）", "只影响主模型（对话 / 代码审查）：打开=使用 Codex 自带的官方模型（走 ChatGPT 登录与默认 chatgpt.com 后端）；关闭=使用下面的自定义提供方。输入预测、听写等各服务在下方单独选择『Codex 原生』或『其他家的接口』，与本开关互不影响", Some("主模型 · 原生模型"), &ntip, 330.0, |ui| {
                        let r = theme::toggle_switch_salted(ui, &mut native, &t, "m-native");
                        theme::tip(r, &t, &ntip);
                    });
                    if native && !was_native {
                        switch_to_native(&mut top.model_provider, &mut top.openai_base_url, &mut top.model_catalog_json, &mut top.model, &mut top.review_model);
                    }
                    let catalog = if native { native_model_options() } else { catalog };
                    let tip = wb(format!("对话模型（model）：Codex 对话默认用的模型；从模型目录选择，留空=不指定模型（删除该键，用 Codex 默认）；改完点右上角「保存全部改动」写入 {path}（先自动备份），重启 Codex 生效"));
                    mr(ui, &t, "对话模型", "Codex 对话默认用的模型；可选项来自模型目录", "model", &tip, &catalog, false, &mut top.model);
                    let tip = wb(format!("代码审查模型（review_model）：Codex 做代码审查时用的模型；选「跟默认模型一样」会删除该键，改完点右上角「保存全部改动」写入 {path}（先自动备份），重启 Codex 生效"));
                    mr(ui, &t, "代码审查模型", "Codex 做代码审查时用的模型", "review_model", &tip, &catalog, true, &mut top.review_model);
                    let tip = wb(format!("默认提供方（model_provider）：对话请求发给哪个接口；选 openai（官方）使用 OpenAI 官方接口，改完点右上角「保存全部改动」写入 {path}（先自动备份），重启 Codex 生效"));
                    let mut opts: Vec<(String, String)> = providers.iter().map(|p| (p.id.clone(), p.id.clone())).collect();
                    opts.push(("openai".into(), "openai（官方）".into()));
                    let sel = if top.model_provider.trim().is_empty() || top.model_provider == "openai" {
                        "openai（官方）".to_string()
                    } else {
                        top.model_provider.clone()
                    };
                    theme::row_tip(ui, &t, "默认提供方", "对话请求发给哪个接口", Some("model_provider"), &tip, 330.0, |ui| {
                        let r = combo(ui, &t, "m-prov", &sel, &opts, &mut top.model_provider, 310.0);
                        theme::tip(r, &t, &tip);
                    });
                    theme::collapsing(ui, &t, "models-advanced", "高级选项", |ui| {
                        let tip = wb(format!("模型目录（model_catalog_json）：告诉 Codex 有哪些可选模型的文件（相对 ~/.codex 或绝对路径）；留空=不读模型目录并删除该键；改完点右上角「保存全部改动」写入 {path}（先自动备份）"));
                        let d = "告诉 Codex 有哪些可选模型的文件（相对 ~/.codex 或绝对路径）";
                        tr(ui, &t, "模型目录", d, "model_catalog_json", &tip, &mut top.model_catalog_json, "如 models.json", true);
                        let tip = wb(format!("ChatGPT 后端地址（openai_base_url）：覆盖 Codex 访问 ChatGPT 后端（用量、账号等）的地址；留空=用默认地址并删除该键；{BASE_URL_EMPTY_NOTE}；改完点右上角「保存全部改动」写入 {path}（先自动备份）"));
                        let d = "覆盖 Codex 访问 ChatGPT 后端（用量、账号等）的地址；留空用默认";
                        tr(ui, &t, "ChatGPT 后端地址", d, "openai_base_url", &tip, &mut top.openai_base_url, "留空用默认", true);
                    });
                }
            }
                },
            );

            let add_tip = wb(format!("新增一个模型提供方：在 {path} 里写入 [model_providers.<id>]（保存时先自动备份原文件）；重启 Codex 生效"));
            let provider_badge = format!("{} 个", providers.len());
            ff_ui::card_with(
                ui,
                &t,
                theme::Icon::List,
                "模型接口（提供方）",
                |ui| {
                    if theme::tip(theme::primary_button(ui, "新增提供方", &t), &t, &add_tip).clicked() {
                        open_new = true;
                    }
                    if perr.is_none() {
                        let b = theme::badge(ui, &t, &provider_badge, theme::ff::CANOPY);
                        theme::tip(
                            b,
                            &t,
                            format!("config.toml 里已配置 {} 个模型提供方", providers.len()),
                        );
                    }
                },
                |ui| {
                    if let Some(e) = &perr {
                        let desc = format!("读取提供方失败：{e}");
                        theme::row_tip(ui, &t, "读取失败", &desc, None, &desc, 0.0, |_| ());
                    }
                    if providers.is_empty() && perr.is_none() {
                        let tip = format!("config.toml 里还没有 [model_providers.*] 配置；Codex 会使用 OpenAI 官方接口。点「模型接口（提供方）」卡片右上角的「新增提供方」添加自己的接口，保存时写入 {path}（先自动备份）");
                        theme::row_tip(ui, &t, "还没有配置任何提供方", "Codex 会使用 OpenAI 官方接口", None, &tip, 0.0, |_| ());
                    }
                    for p in &providers {
                        let label = provider_label(p);
                        let auth = match p.auth {
                            actions::ProviderAuth::Token => "固定令牌".to_string(),
                            actions::ProviderAuth::EnvKey => format!("环境变量 {}", p.secret),
                        };
                        let url = if p.base_url.trim().is_empty() {
                            "（未填接口地址）"
                        } else {
                            p.base_url.trim()
                        };
                        let mut desc = url.to_string();
                        if !p.secret.trim().is_empty() {
                            desc.push_str(" · 密钥已设置");
                        } else if !p.requires_openai_auth {
                            desc.push_str(" · 无需密钥");
                        }
                        if p.requires_openai_auth {
                            desc.push_str(" · 需要 OpenAI 登录");
                        }
                        let rtxt = |v: &str| if v.trim().is_empty() { "默认".to_string() } else { v.trim().to_string() };
                        let wire = if p.wire_api.trim().is_empty() { "responses" } else { p.wire_api.trim() };
                        let retries = format!("{}/{}", rtxt(&p.request_max_retries), rtxt(&p.stream_max_retries));
                        let is_def = !dprov.is_empty() && dprov == p.id;
                        let rtip = format!("提供方 {}：{desc}；鉴权：{auth}；wire_api={wire} · 重试 {retries}。编辑或删除会写入 {path}（先自动备份原文件），重启 Codex 生效", p.id);
                        let id = p.id.clone();
                        let confirming = self.provider_confirm_delete.as_deref() == Some(id.as_str());
                        let badges = provider_auth_badges(&p.secret, p.requires_openai_auth);
                        theme::row_custom(
                            ui,
                            &t,
                            250.0,
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let title =
                                        ui.add(Label::new(theme::bold(&label, 14.0, t.ink)).wrap());
                                    theme::tip(title, &t, &rtip);
                                    for (text, color) in &badges {
                                        let b = theme::badge(ui, &t, text, *color);
                                        theme::tip(b, &t, &rtip);
                                    }
                                });
                            },
                            |ui| {
                                let dtxt = if confirming { "确认删除" } else { "删除" };
                                let dtip = if confirming {
                                    format!("再点一次确认删除提供方 {id}：从 {path} 移除 [model_providers.{id}]（先自动备份）；若它是默认提供方，model_provider 会改为 openai")
                                } else {
                                    format!("删除提供方 {id}：需要再点一次「确认删除」；会从 {path} 移除 [model_providers.{id}]（先自动备份）；若它是默认提供方，model_provider 会改为 openai")
                                };
                                if theme::tip(theme::danger_button(ui, dtxt, &t), &t, &dtip).clicked() {
                                    del_click = Some(id.clone());
                                }
                                let etip = wb(format!("编辑提供方 {id}：在下方表单里修改显示名、接口地址、鉴权、请求头与重试；保存时写入 {path}（先自动备份）"));
                                if theme::tip(theme::secondary_button(ui, "编辑", &t), &t, &etip).clicked() {
                                    edit_id = Some(id.clone());
                                }
                                if is_def {
                                    let b = theme::badge(ui, &t, "默认", t.accent);
                                    let btip = format!("当前默认提供方：config.toml 里 model_provider = \"{id}\"；对话请求会发给它");
                                    theme::tip(b, &t, btip);
                                }
                            },
                        );
                    }
                },
            );

            if let Some(form) = &mut self.provider_form {
                let title = match &form.original_id {
                    Some(id) => format!("编辑提供方：{id}"),
                    None => "新增提供方".to_string(),
                };
                ff_ui::card(ui, &t, theme::Icon::Pencil, &title, None, |ui| {
                let tip = wb(format!("显示名 name：在列表里显示的名字；留空则用标识代替（标识 id 在「高级选项」里）；保存时写入 {path}（先自动备份）"));
                tr(ui, &t, "名称", "在列表里显示的名字；留空用标识代替（标识见「高级选项」）", "name", &tip, &mut form.name, "如 my-gateway", false);
                let tip = wb(format!("接口地址 base_url：请求发往的根地址（必填，例如 https://api.example.com/v1）；留空保存会报错；保存时写入 {path}（先自动备份），重启 Codex 生效"));
                tr(ui, &t, "接口地址", "请求发往的根地址（OpenAI 兼容的 /v1 地址）", "base_url", &tip, &mut form.base_url, "https://api.example.com/v1", true);
                let (sdesc, shint, stip) = match form.auth {
                    actions::ProviderAuth::Token => ("API Key / 访问令牌；留空时需打开「需要 OpenAI 登录」", "experimental_bearer_token", wb(format!("固定令牌：写入 experimental_bearer_token；留空且未打开「需要 OpenAI 登录」时保存会报错；保存时写入 {path}（先自动备份），重启 Codex 生效"))),
                    actions::ProviderAuth::EnvKey => ("存放密钥的环境变量名；留空时需打开「需要 OpenAI 登录」", "env_key", wb(format!("环境变量名：写入 env_key，Codex 从该环境变量读取密钥；留空且未打开「需要 OpenAI 登录」时保存会报错；保存时写入 {path}（先自动备份），重启 Codex 生效"))),
                };
                theme::row_tip(ui, &t, "密钥", sdesc, Some(shint), &stip, 330.0, |ui| {
                    let r = theme::text_input(ui, &t, &mut form.secret, 310.0, "", true, "p-secret");
                    theme::tip(r, &t, &stip);
                });
                theme::collapsing(ui, &t, "provider-advanced", "高级选项", |ui| {
                    let tip = wb(format!("提供方标识 id（必填）：写入 [model_providers.<id>]，只能包含字母、数字、- 和 _，不能含 . 或空格；改名时若它是默认提供方，model_provider 会一并更新；保存时写入 {path}（先自动备份）"));
                    tr(ui, &t, "标识 id", "用于 [model_providers.<id>]，字母数字和 -/_，不可含 . 或空格", "id", &tip, &mut form.id, "如 my-gateway", true);
                    let atip = wb("鉴权方式二选一：固定令牌写入 experimental_bearer_token；环境变量名写入 env_key；保存时写入 config.toml（先自动备份）".into());
                    theme::row_tip(ui, &t, "鉴权方式", "告诉 Codex 用哪种方式访问这个提供方", Some("鉴权方式"), &atip, 330.0, |ui| {
                        let mut value = auth_segment_value(form.auth).to_string();
                        let r = ui.scope(|ui| {
                            ff_ui::segmented(ui, &t, "p-auth", &AUTH_SEGMENTS, &mut value)
                        });
                        if r.inner {
                            form.auth = auth_from_segment(&value);
                        }
                        theme::tip(r.response, &t, &atip);
                    });
                    let otip = wb(format!("需要 OpenAI 登录（requires_openai_auth）：有些提供方在令牌之外还要求带 OpenAI 登录态；不确定就保持默认；打开后保存时写入 requires_openai_auth = true，关闭则删除该键；保存时写入 {path}（先自动备份）"));
                    theme::row_tip(ui, &t, "需要 OpenAI 登录", "有些提供方在令牌之外还要求带 OpenAI 登录态；不确定就保持默认", Some("requires_openai_auth"), &otip, 330.0, |ui| {
                        let r = theme::toggle_switch_salted(ui, &mut form.requires_openai_auth, &t, "p-openai-auth");
                        theme::tip(r, &t, &otip);
                    });
                    let htip = wb(format!("额外请求头：每行一条 Key: Value，写入 [model_providers.<id>.http_headers] 表；留空=不写 http_headers；保存时写入 {path}（先自动备份）"));
                    theme::row_tip(ui, &t, "额外请求头", "每行一条 Key: Value，例如 x-custom-header: value", Some("http_headers"), &htip, 330.0, |ui| {
                        let frame = Frame::new().fill(t.field).stroke(Stroke::new(1.0, t.line)).corner_radius(egui::CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 8));
                        let r = ui.add(TextEdit::multiline(&mut form.headers_text).id_salt("p-headers").frame(frame).desired_rows(3).desired_width(310.0).font(egui::FontId::monospace(t.code_size)).text_color(t.ink).hint_text(RichText::new("Key: Value").size(13.0).color(t.text_weak)));
                        theme::tip(r, &t, &htip);
                    });
                    let rows = [
                        ("请求重试", "单次请求失败后最多重试几次（留空=不写该键，用 Codex 默认）", "request_max_retries", "0", &mut form.request_max_retries),
                        ("流重试", "流式响应中断后最多重试几次（留空=不写该键，用 Codex 默认）", "stream_max_retries", "0", &mut form.stream_max_retries),
                        ("流空闲超时", "流式响应多久没有数据就断开，单位毫秒（留空=不写该键，用 Codex 默认）", "stream_idle_timeout_ms", "1000", &mut form.stream_idle_timeout_ms),
                    ];
                    for (label, desc, key, ph, v) in rows {
                        let tip = wb(format!("{label}（{key}）：{desc}；留空保存时会删除该键；写入 {path}（先自动备份）"));
                        tr(ui, &t, label, desc, key, &tip, v, ph, true);
                    }
                    let wtip = "接口协议固定为 responses：Codex 新版只支持 responses 接口，chat 已停用；保存时会写入 wire_api = \"responses\"";
                    theme::row_tip(ui, &t, "接口协议", "Codex 新版只支持 responses 接口，chat 已停用", Some("wire_api"), wtip, 0.0, |_| ());
                });
                let stip = wb(format!("把提供方 {} 写入 {path} 的 [model_providers.*]（先自动备份原文件）；成功后重启 Codex 生效", form.id.trim()));
                let ctip = "关闭表单，不写入任何文件；已修改的内容会丢弃".to_string();
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if theme::tip(theme::primary_button(ui, "保存", &t), &t, &stip).clicked() {
                            form_save = true;
                        }
                        if theme::tip(theme::secondary_button(ui, "取消", &t), &t, &ctip).clicked() {
                            form_cancel = true;
                        }
                    });
                });
                ui.add_space(4.0);
                });
            }

            crate::pages_services::services_section(self, ui, &wb);
        });

        if open_new {
            self.provider_form = Some(actions::ProviderForm::default());
            self.provider_confirm_delete = None;
        }
        if let Some(id) = edit_id {
            if let Some(p) = providers.iter().find(|p| p.id == id) {
                self.provider_form = Some(p.clone());
            }
            self.provider_confirm_delete = None;
        }
        if let Some(id) = del_click {
            if self.provider_confirm_delete.as_deref() == Some(id.as_str()) {
                self.provider_confirm_delete = None;
                self.delete_provider(&ctx, &id);
            } else {
                self.provider_confirm_delete = Some(id);
            }
        }
        if form_cancel {
            self.provider_form = None;
            self.provider_confirm_delete = None;
        }
        if form_save {
            self.save_provider_form(&ctx);
        }
    }

    /// 页头操作栏：主按钮「保存全部改动」。
    pub(crate) fn models_actions(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let wb = |s: String| match &note {
            Some(n) => format!("{s}（{n}）"),
            None => s,
        };
        let path = actions::display_path(&actions::codex_config_path(&self.cfg));
        let tip = wb(format!(
            "把默认模型、代码审查模型、默认提供方、模型目录、ChatGPT 后端地址写入 {path}，并把各服务的模型接口设置写入服务配置文件（两个文件都先自动备份原文件）；重启 Codex 生效；保存后自动通知本地服务重载，立即生效"
        ));
        let text = if self.busy.as_deref() == Some(ALL_BUSY) {
            "保存中…"
        } else {
            "保存全部改动"
        };
        let resp = ui
            .add_enabled_ui(!busy, |ui| theme::primary_button(ui, text, &t))
            .inner;
        if theme::tip(resp, &t, &tip).clicked() {
            self.save_all_models(&ctx);
        }
    }

    /// 页头操作栏：主按钮「保存配置」，次按钮「重新加载」。
    pub(crate) fn codex_actions(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();
        let note = self
            .busy
            .as_ref()
            .map(|b| format!("正在执行：{b}…，完成后可操作"));
        let with_busy = |normal: String| match &note {
            Some(n) => format!("{normal}（{n}）"),
            None => normal,
        };
        let path_text = actions::display_path(&actions::codex_config_path(&self.cfg));
        let reload_tip = with_busy("丢弃未保存改动，重新读取 config.toml".to_string());
        let reload = ui
            .add_enabled_ui(!busy, |ui| theme::secondary_button(ui, "重新加载", &t))
            .inner;
        if theme::tip(reload, &t, &reload_tip).clicked() {
            let cfg = self.cfg.clone();
            self.reload_codex_forms(&cfg, true, true);
        }
        let save_tip = with_busy(format!(
            "把改动写入 {path_text}（先自动备份原文件）；重启 Codex 生效"
        ));
        let save_text = if self.busy.as_deref() == Some(CODEX_SAVE_BUSY) {
            "保存中…"
        } else {
            "保存配置"
        };
        let save = ui
            .add_enabled_ui(!busy, |ui| theme::primary_button(ui, save_text, &t))
            .inner;
        if theme::tip(save, &t, &save_tip).clicked() {
            self.save_codex_from_form(&ctx);
        }
    }

    fn save_codex_edit(
        &mut self,
        ctx: &egui::Context,
        busy: &str,
        fail: String,
        ok: String,
        edit: impl FnOnce(&str) -> Result<String, String> + Send + 'static,
        after: impl FnOnce(&mut App) + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        let cfg = self.cfg.clone();
        let cfg_after = cfg.clone();
        self.busy = Some(busy.to_string());
        self.spawn_task(ctx, move || {
            let res = actions::read_codex_text(&cfg).and_then(|text| {
                let out = edit(&text)?;
                let backup = actions::save_codex_text(&cfg, &out)?;
                Ok(backup)
            });
            match res {
                Ok(backup) => TaskMessage {
                    message: format!(
                        "{ok}（备份：{}）；重启 Codex 生效",
                        backup_text(backup.as_ref())
                    ),
                    is_error: false,
                    clears_busy: true,
                    apply: Some(Box::new(move |app: &mut App| {
                        app.reload_codex_forms(&cfg_after, false, false);
                        after(app);
                    })),
                },
                Err(e) => TaskMessage {
                    message: format!("{fail}：{e}"),
                    is_error: true,
                    clears_busy: true,
                    apply: None,
                },
            }
        });
    }

    /// 一次后台任务同时保存 config.toml 的默认模型部分与服务配置文件的转发接口部分。
    fn save_all_models(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let top = match &self.models_top {
            Ok(top) => top.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存模型设置失败：{e}"), true);
                return;
            }
        };
        let services = match &self.services_form {
            Ok(form) => form.clone(),
            Err(e) => {
                self.set_banner(ctx, format!("保存接口设置失败：{e}"), true);
                return;
            }
        };
        let missing = actions::custom_without_url(&services, &self.svc_custom);
        if !missing.is_empty() {
            self.set_banner(
                ctx,
                format!(
                    "保存接口设置失败：已打开「改用其他家的接口」但没填接口地址：{}",
                    missing.join("、")
                ),
                true,
            );
            return;
        }
        let base_top = self.baselines.models_top.clone();
        let base_services = self.baselines.services_form.clone();
        let cfg = self.cfg.clone();
        let cfg_after = cfg.clone();
        self.busy = Some(ALL_BUSY.to_string());
        self.spawn_task(ctx, move || {
            let saved = actions::save_models_top(&cfg, &base_top, &top);
            let (backup, _text) = match saved {
                Ok(saved) => saved,
                Err(e) => {
                    return TaskMessage {
                        message: format!("保存模型设置失败：{e}"),
                        is_error: true,
                        clears_busy: true,
                        apply: None,
                    };
                }
            };
            let top_backup = backup_text(backup.as_ref());
            match actions::save_services_form(&cfg.data.services, &base_services, &services) {
                Ok((svc_backup, _)) => {
                    let base = format!(
                        "已保存模型设置（备份：{top_backup}）与接口设置（备份：{}）；重启 Codex 生效",
                        backup_text(svc_backup.as_ref())
                    );
                    let (message, is_error) = crate::reload_notice::with_reload_notice(
                        base,
                        actions::notify_server_reload(&cfg),
                    );
                    TaskMessage {
                        message,
                        is_error,
                        clears_busy: true,
                        apply: Some(Box::new(move |app: &mut App| {
                            app.reload_codex_forms(&cfg_after, false, true);
                            app.reload_services_form();
                        })),
                    }
                }
                Err(e) => TaskMessage {
                    message: format!(
                        "模型设置已保存（备份：{top_backup}），但保存接口设置失败：{e}"
                    ),
                    is_error: true,
                    clears_busy: true,
                    apply: Some(Box::new(move |app: &mut App| {
                        app.reload_codex_forms(&cfg_after, false, true);
                    })),
                },
            }
        });
    }

    fn save_provider_form(&mut self, ctx: &egui::Context) {
        let Some(form) = self.provider_form.clone() else {
            return;
        };
        let orig = form.original_id.clone();
        let id = form.id.trim().to_string();
        self.save_codex_edit(
            ctx,
            PROVIDER_BUSY,
            "保存提供方失败".into(),
            format!("已保存提供方 {id}"),
            move |text| actions::apply_provider(text, &form, orig.as_deref()),
            |app| {
                app.provider_form = None;
                app.provider_confirm_delete = None;
            },
        );
    }

    fn delete_provider(&mut self, ctx: &egui::Context, id: &str) {
        let id = id.to_string();
        let eid = id.clone();
        self.save_codex_edit(
            ctx,
            DELETE_BUSY,
            format!("删除提供方 {id} 失败"),
            format!("已删除提供方 {id}"),
            move |text| actions::remove_provider(text, &eid),
            |app| {
                app.provider_form = None;
                app.provider_confirm_delete = None;
            },
        );
    }
}
#[cfg(test)]
#[path = "pages_codex_tests.rs"]
mod tests;
