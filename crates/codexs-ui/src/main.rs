//! codexs-ui：Codex 风格桌面设置界面（eframe/egui）。
//!
//! 入口：`codexs-ui [--config PATH] [--smoke-render <PNG>] [--smoke-page <NAME>]`。
//! 普通启动：配置自动发现（无配置时弹文件选择并记住）、系统托盘、关窗最小化到托盘、小窗模式、单实例唤起。
//! `--smoke-render` 渲染若干帧后把窗口内容存成 PNG 并退出 0；20 秒看门狗超时退出 1（不弹窗、不创建托盘）。

// release 版按 Windows GUI 子系统链接：双击不再附带控制台黑窗；debug 版保留控制台便于看日志。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod codex_switch_save;
mod desktop_switches;
mod feature_categories;
mod feature_labels;
mod feature_switches;
mod ff_ui;
mod health;
mod lifecycle;
mod merge;
mod mini;
mod native_models;
mod nav;
mod pages;
mod pages_codex;
mod pages_diag;
mod pages_enhance;
mod pages_enhance_continuity;
mod pages_features;
mod pages_lab;
mod pages_logs;
mod pages_mode;
mod pages_overview;
mod pages_services;
mod pages_settings;
mod pages_skydive;
mod prediction_hint;
mod prediction_migrate;
mod reload_notice;
mod scroll_tuning;
mod services_form;
mod services_magpie;
mod setting_switch_save;
mod shell;
mod sidebar_nav;
mod theme;
mod tray;
mod widgets;

#[cfg(test)]
mod copy_rules_tests;

#[cfg(test)]
mod pages_enhance_tests;

#[cfg(test)]
mod theme_tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use app::{App, Page};
use theme::Theme;

const USAGE: &str = "用法：codexs-ui [--config PATH] [--smoke-render <PNG>] [--smoke-page <overview|account|features|settings|codex|models|skydive|diagnostics|logs|lab|personalization|continuity>]";

pub(crate) type SmokeSlot = Arc<Mutex<Option<Result<(), String>>>>;

/// `--smoke-render` 自检状态：渲染若干帧后把窗口内容存成 PNG。
pub struct Smoke {
    pub output: PathBuf,
    pub frames: u32,
    pub requested: bool,
    pub result: SmokeSlot,
}

impl Smoke {
    pub fn new(output: PathBuf) -> Self {
        Self {
            output,
            frames: 0,
            requested: false,
            result: Arc::new(Mutex::new(None)),
        }
    }

    /// 推进一帧；截图完成时返回结果，由调用方退出进程。
    pub fn tick(&mut self, ctx: &egui::Context) -> Option<Result<(), String>> {
        if let Some(result) = self.result.lock().ok().and_then(|guard| guard.clone()) {
            return Some(result);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        self.frames += 1;
        if self.frames >= 3 && !self.requested {
            self.requested = true;
            let output = self.output.clone();
            let slot = self.result.clone();
            let ctx_cb = ctx.clone();
            ctx.request_screenshot(move |image| {
                let [width, height] = image.resolution();
                let result = encode_png_rgba(image.as_raw(), width as u32, height as u32).and_then(
                    |bytes| {
                        std::fs::write(&output, &bytes)
                            .map_err(|e| format!("写入 {} 失败：{e}", output.display()))
                    },
                );
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some(result);
                }
                ctx_cb.request_repaint();
            });
        }
        ctx.request_repaint();
        None
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    config: Option<PathBuf>,
    smoke_render: Option<PathBuf>,
    smoke_page: Option<String>,
}

fn parse_args<I>(raw: I) -> Result<Args, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = Args::default();
    let mut iter = raw.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--config" => {
                let value = iter.next().ok_or("--config 缺少路径参数")?;
                args.config = Some(PathBuf::from(value));
            }
            "--smoke-render" => {
                let value = iter.next().ok_or("--smoke-render 缺少输出路径")?;
                args.smoke_render = Some(PathBuf::from(value));
            }
            "--smoke-page" => {
                let value = iter.next().ok_or("--smoke-page 缺少页面名")?;
                args.smoke_page = Some(value);
            }
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(args)
}

/// RGBA 像素 → PNG 字节（8 位 RGBA）。
pub(crate) fn encode_png_rgba(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(format!(
            "像素字节数不符：期望 {expected}，实际 {}",
            rgba.len()
        ));
    }
    let mut buffer = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buffer, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG 写头失败：{e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG 写数据失败：{e}"))?;
    }
    Ok(buffer)
}

/// `CODEXS_UI_DIAG` 探针：统计帧耗时、按 `cycle` 轮换页面并在第 125 帧退出。
#[allow(clippy::manual_range_contains)]
pub(crate) fn run_diag(app: &mut App, ctx: &egui::Context, frame: &mut eframe::Frame) {
    let Some(frames) = app.diag.as_ref().map(|d| d.frames + 1) else {
        return;
    };
    if let Some(diag) = &mut app.diag {
        diag.frames = frames;
    }
    ctx.request_repaint();
    let cycle = std::env::var("CODEXS_UI_DIAG")
        .map(|v| v == "cycle")
        .unwrap_or(false);
    if cycle && frames >= 10 && frames < 10 + 8 * 8 && (frames - 10) % 8 == 0 {
        let idx = ((frames - 10) / 8) as usize;
        const PAGES: [Page; 8] = [
            Page::Overview,
            Page::Account,
            Page::Features,
            Page::Settings,
            Page::Codex,
            Page::Models,
            Page::Diagnostics,
            Page::Logs,
        ];
        let page = PAGES[idx % PAGES.len()];
        app.set_page(ctx, page);
    }
    if frames == 5 {
        if let Some(rs) = frame.wgpu_render_state() {
            let i = rs.adapter.get_info();
            eprintln!(
                "DIAG adapter: name={:?} type={:?} backend={:?} driver={:?}",
                i.name, i.device_type, i.backend, i.driver
            );
        }
        if let Some(sc) = frame.wgpu_surface_config() {
            eprintln!(
                "DIAG surface: present_mode={:?} latency={:?}",
                sc.present_mode, sc.desired_maximum_frame_latency
            );
        }
        if let Some(diag) = &mut app.diag {
            diag.start = Some(Instant::now());
        }
    }
    if frames == 125 {
        if let Some(diag) = &app.diag {
            let ms = diag
                .start
                .map(|s| s.elapsed().as_secs_f64() * 1000.0 / 120.0)
                .unwrap_or(-1.0);
            let ui_ms = diag.ui_total_ms / 120.0;
            let poll_ms = if diag.poll_count > 0 {
                diag.poll_ms / f64::from(diag.poll_count)
            } else {
                0.0
            };
            eprintln!(
                "DIAG avg frame ms (120 continuous frames): {ms:.2}; avg ui() ms: {ui_ms:.2}; health poll avg ms: {poll_ms:.2} (n={})",
                diag.poll_count
            );
        }
        std::process::exit(0);
    }
}

/// 模型提供方、模型目录与顶层模型设置的纯逻辑（重导出到 `actions`，避免 actions.rs 超 800 行）。
mod model_api;

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{USAGE}");
        return;
    }
    let args = match parse_args(raw) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("codexs-ui: {e}\n{USAGE}");
            std::process::exit(2);
        }
    };
    let page = match args.smoke_page.as_deref() {
        None => Page::Overview,
        Some(name) => match Page::from_name(name) {
            Some(page) => page,
            None => {
                eprintln!("codexs-ui: 未知 --smoke-page {name:?}\n{USAGE}");
                std::process::exit(2);
            }
        },
    };
    let instance = tray::instance_guard(args.smoke_render.is_some());
    let (config_path, cfg) =
        match tray::resolve_config(args.config.as_deref(), args.smoke_render.is_some()) {
            Ok(found) => found,
            Err(e) => {
                eprintln!("codexs-ui: {e}");
                drop(instance);
                std::process::exit(2);
            }
        };
    let codex_config =
        codexs_ctl::files::expand_client_path(&cfg.client.codex_home).join("config.toml");
    let theme = Theme::load(&codex_config);
    let smoke_bundle = args.smoke_render.map(|output| {
        let spawned = std::thread::Builder::new()
            .name("smoke-watchdog".to_string())
            .spawn(|| {
                std::thread::sleep(Duration::from_secs(20));
                eprintln!("codexs-ui: --smoke-render 超时（20 秒）未完成");
                std::process::exit(1);
            });
        if let Err(e) = spawned {
            eprintln!("codexs-ui: 启动看门狗线程失败：{e}");
            std::process::exit(1);
        }
        let smoke = Smoke::new(output.clone());
        (output, smoke.result.clone(), smoke)
    });
    let (smoke_path, smoke_slot, smoke) = match smoke_bundle {
        Some((path, slot, smoke)) => (Some(path), Some(slot), Some(smoke)),
        None => (None, None, None),
    };
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([980.0, 640.0])
            .with_title("Codexs")
            .with_icon(tray::window_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Codexs",
        native_options,
        Box::new(move |cc| {
            scroll_tuning::install(&cc.egui_ctx);
            Ok(Box::new(App::new(
                cc,
                config_path,
                cfg,
                theme,
                page,
                smoke,
                instance,
            )))
        }),
    );
    if let Err(e) = result {
        eprintln!("codexs-ui: 启动界面失败：{e}");
        std::process::exit(1);
    }
    if let Some(slot) = smoke_slot {
        let captured = slot
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .is_some_and(|result| result.is_ok());
        let written = smoke_path.as_ref().is_some_and(|path| path.is_file());
        if !captured || !written {
            eprintln!("codexs-ui: 窗口在截图完成前关闭");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parse_args_accepts_documented_flags() {
        let args = parse_args(strings(&[
            "--config",
            "config/codexs.toml",
            "--smoke-render",
            "out.png",
            "--smoke-page",
            "logs",
        ]))
        .expect("参数应合法");
        assert_eq!(args.config, Some(PathBuf::from("config/codexs.toml")));
        assert_eq!(args.smoke_render, Some(PathBuf::from("out.png")));
        assert_eq!(args.smoke_page.as_deref(), Some("logs"));
        assert_eq!(
            parse_args(Vec::new()).expect("空参数应合法"),
            Args::default()
        );
    }

    #[test]
    fn parse_args_rejects_unknown_and_missing_values() {
        assert!(parse_args(strings(&["--bogus"])).is_err());
        assert!(parse_args(strings(&["--config"])).is_err());
        assert!(parse_args(strings(&["--smoke-render"])).is_err());
        assert!(parse_args(strings(&["--smoke-page"])).is_err());
    }

    #[test]
    fn encode_png_rgba_writes_valid_signature_and_rejects_bad_length() {
        let rgba = [0x2du8, 0x2d, 0x2b, 0xff];
        let png = encode_png_rgba(&rgba, 1, 1).expect("应能编码 1x1 PNG");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 8);
        assert!(encode_png_rgba(&rgba, 2, 2).is_err());
    }

    #[test]
    fn display_path_collapses_parent_segments() {
        let p = |raw: &str| crate::actions::display_path(std::path::Path::new(raw));
        let joined = std::path::Path::new("data").join("fake_account.json");
        assert_eq!(
            p("config/../data/fake_account.json"),
            joined.display().to_string()
        );
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(p("/a/b/../c"), format!("{sep}a{sep}c"));
        assert_eq!(p("plain.toml"), "plain.toml");
    }
}
