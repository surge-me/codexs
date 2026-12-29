//! 桌面集成：系统托盘、配置选择与指针、单实例锁与唤起信号、代码生成图标。
//!
//! 托盘事件在 `App::logic`（eframe 0.38 的 `update` 等价物）里轮询 `TrayIconEvent::receiver()`
//! 与 `MenuEvent::receiver()`；非 Windows 平台 `cfg` 降级为无托盘（不创建图标与菜单）。
//! `--smoke-render` 路径不创建托盘、不走单实例锁、不弹配置选择框。

use std::path::{Path, PathBuf};
use std::time::Duration;

use codexs_core::config::{self, CodexsConfig};
use eframe::egui;

use crate::app::App;

const MENU_SHOW_MAIN: &str = "codexs.show-main";
const MENU_MINI: &str = "codexs.mini";
const MENU_START: &str = "codexs.start";
const MENU_STOP: &str = "codexs.stop";
const MENU_RELOAD: &str = "codexs.reload";
const MENU_QUIT: &str = "codexs.quit";

/// 托盘/窗口图标边长（像素）。
pub const ICON_SIZE: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowMain,
    ToggleMini,
    Start,
    Stop,
    Reload,
    Quit,
}

/// 托盘图标与菜单的持有者：`TrayIcon` 释放时移除托盘图标，菜单项需与菜单同寿命。
pub struct TrayHandle {
    #[cfg(target_os = "windows")]
    _tray: tray_icon::TrayIcon,
    #[cfg(target_os = "windows")]
    _menu: tray_icon::menu::Menu,
    #[cfg(target_os = "windows")]
    _items: Vec<tray_icon::menu::MenuItem>,
    #[cfg(target_os = "windows")]
    _separators: Vec<tray_icon::menu::PredefinedMenuItem>,
}

/// 生成 32×32 RGBA 图标：中心深色底 `#1D1F26` + canopy 暖色「C」形环 `#FF7246`（不依赖外部资源文件）。
pub fn icon_rgba() -> Vec<u8> {
    let size = ICON_SIZE as i32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    let center = (ICON_SIZE as f32 - 1.0) / 2.0;
    let (br, bg, bb) = (0x1du8, 0x1fu8, 0x26u8);
    let (fr, fg, fb) = (0xffu8, 0x72u8, 0x46u8);
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 - center;
            let fy = y as f32 - center;
            let qx = (fx.abs() - 8.0).max(0.0);
            let qy = (fy.abs() - 8.0).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() + fx.abs().max(fy.abs()).min(8.0) - 15.0;
            let alpha = (0.5 - dist).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let radius = (fx * fx + fy * fy).sqrt();
            let ring = (radius - 8.5).abs() <= 1.7 && !(fx > 1.0 && fy.abs() < 3.2);
            let (r, g, b) = if ring { (fr, fg, fb) } else { (br, bg, bb) };
            let idx = ((y * size + x) * 4) as usize;
            out[idx] = r;
            out[idx + 1] = g;
            out[idx + 2] = b;
            out[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

/// 主窗口图标（与托盘同一份 RGBA）。
pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: icon_rgba(),
        width: ICON_SIZE,
        height: ICON_SIZE,
    }
}

/// 菜单 id → 动作；未知 id 返回 `None`。
pub fn action_for_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        MENU_SHOW_MAIN => Some(TrayAction::ShowMain),
        MENU_MINI => Some(TrayAction::ToggleMini),
        MENU_START => Some(TrayAction::Start),
        MENU_STOP => Some(TrayAction::Stop),
        MENU_RELOAD => Some(TrayAction::Reload),
        MENU_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
pub fn create_tray() -> Option<TrayHandle> {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};

    let show = MenuItem::with_id(MENU_SHOW_MAIN, "显示主窗口", true, None);
    let mini = MenuItem::with_id(MENU_MINI, "小窗", true, None);
    let start = MenuItem::with_id(MENU_START, "启动后端", true, None);
    let stop = MenuItem::with_id(MENU_STOP, "停止后端", true, None);
    let reload = MenuItem::with_id(MENU_RELOAD, "重载配置", true, None);
    let quit = MenuItem::with_id(MENU_QUIT, "退出", true, None);
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let menu = Menu::new();
    if let Err(e) = menu.append_items(&[&show, &mini, &sep1, &start, &stop, &reload, &sep2, &quit])
    {
        eprintln!("codexs-ui: 创建托盘菜单失败：{e}");
        return None;
    }
    let icon = match Icon::from_rgba(icon_rgba(), ICON_SIZE, ICON_SIZE) {
        Ok(icon) => icon,
        Err(e) => {
            eprintln!("codexs-ui: 生成托盘图标失败：{e}");
            return None;
        }
    };
    let built = TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_tooltip("Codexs")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .with_menu_on_right_click(true)
        .build();
    match built {
        Ok(tray) => Some(TrayHandle {
            _tray: tray,
            _menu: menu,
            _items: vec![show, mini, start, stop, reload, quit],
            _separators: vec![sep1, sep2],
        }),
        Err(e) => {
            eprintln!("codexs-ui: 创建托盘图标失败：{e}");
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn create_tray() -> Option<TrayHandle> {
    None
}

/// 取出托盘点击与菜单事件（左键单击托盘 = 显示主窗口）。
pub fn poll_events() -> Vec<TrayAction> {
    let mut actions = Vec::new();
    #[cfg(target_os = "windows")]
    {
        use tray_icon::menu::MenuEvent;
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                actions.push(TrayAction::ShowMain);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some(action) = action_for_menu_id(&event.id.0) {
                actions.push(action);
            }
        }
    }
    actions
}

/// 主循环每帧调用：关窗隐藏到托盘、处理托盘动作、轮询单实例唤起信号、安排唤醒节拍。
pub fn desktop_logic(app: &mut App, ctx: &egui::Context) {
    if app.smoke.is_some() {
        return;
    }
    // 关闭窗口按钮 = 隐藏到托盘；仅托盘「退出」真正退出。无托盘时按系统默认关闭。
    if !app.quitting && app.tray.is_some() && ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
    for action in poll_events() {
        match action {
            TrayAction::ShowMain => crate::mini::show_main(app, ctx),
            TrayAction::ToggleMini => crate::mini::toggle_mini(app, ctx),
            TrayAction::Start => app.spawn_server_action(ctx, codexs_ctl::ServerCmd::Start),
            TrayAction::Stop => app.spawn_server_action(ctx, codexs_ctl::ServerCmd::Stop),
            TrayAction::Reload => app.spawn_server_action(ctx, codexs_ctl::ServerCmd::Reload),
            TrayAction::Quit => {
                app.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx.request_repaint();
            }
        }
    }
    if app.instance.is_some() && app.last_show_poll.elapsed() >= Duration::from_millis(500) {
        app.last_show_poll = std::time::Instant::now();
        if take_show_signal() {
            crate::mini::show_main(app, ctx);
        }
    }
    if app.tray.is_some() {
        let hidden = !ctx.input(|i| i.viewport().visible().unwrap_or(true));
        let delay = if hidden || app.mini { 250 } else { 500 };
        ctx.request_repaint_after(Duration::from_millis(delay));
    }
}

// ---- 首次启动：配置选择与指针 ----

fn write_pointer(pointer: &Path, path: &Path) -> Result<(), String> {
    if let Some(parent) = pointer.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 {} 失败：{e}", parent.display()))?;
    }
    let mut text = path.display().to_string();
    text.push('\n');
    std::fs::write(pointer, text).map_err(|e| format!("写入 {} 失败：{e}", pointer.display()))
}

/// 把用户选中的配置路径写入 `%APPDATA%\Codexs\config-path.txt`。
pub fn remember_config_path(path: &Path) -> Result<(), String> {
    let pointer = config::config_pointer_path()
        .ok_or_else(|| "未设置 APPDATA 环境变量，无法写入配置指针".to_string())?;
    write_pointer(&pointer, path)
}

pub fn pick_config_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("选择 Codexs 配置文件（codexs.toml）")
        .add_filter("Codexs 配置", &["toml"])
        .pick_file()
}

fn message(title: &str, text: &str, level: rfd::MessageLevel) {
    let _ = rfd::MessageDialog::new()
        .set_level(level)
        .set_title(title)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub fn show_info(title: &str, text: &str) {
    message(title, text, rfd::MessageLevel::Info);
}

pub fn show_error(title: &str, text: &str) {
    message(title, text, rfd::MessageLevel::Error);
}

/// 加载配置：`--config` 与 `--smoke-render` 保持原有报错退出；普通启动无配置时弹文件选择。
pub fn resolve_config(
    explicit: Option<&Path>,
    smoke: bool,
) -> Result<(PathBuf, CodexsConfig), String> {
    match CodexsConfig::discover(explicit) {
        Ok(found) => Ok(found),
        Err(e) if explicit.is_none() && !smoke => {
            eprintln!("codexs-ui: 未找到配置，弹出文件选择：{e}");
            let Some(picked) = pick_config_file() else {
                show_info(
                    "Codexs",
                    "未选择配置文件，Codexs 无法启动。\n请重新运行 codexs-ui 并选择 codexs.toml。",
                );
                return Err("未选择配置文件".to_string());
            };
            if let Err(err) = remember_config_path(&picked) {
                eprintln!("codexs-ui: 记住配置路径失败：{err}");
                show_error(
                    "Codexs",
                    &format!("无法记住配置路径：{err}\n本次仍将使用所选配置。"),
                );
            }
            CodexsConfig::discover(Some(&picked)).map_err(|err| {
                let msg = format!("所选配置无法加载：{err}");
                eprintln!("codexs-ui: {msg}");
                show_error("Codexs", &msg);
                msg
            })
        }
        Err(e) => Err(format!("配置加载失败：{e}")),
    }
}

// ---- 单实例：%APPDATA%\Codexs\ui.lock + ui.show ----

/// 单实例锁的持有者：退出时删除 `ui.lock`（进程被强杀时由存活检测回收陈旧锁）。
pub struct InstanceGuard {
    lock_path: Option<PathBuf>,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.lock_path {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub enum InstanceRole {
    Primary(InstanceGuard),
    Secondary,
}

/// 普通启动入口：已是第二实例则写 `ui.show` 后退出 0，否则返回主实例锁守卫。
pub fn instance_guard(smoke: bool) -> Option<InstanceGuard> {
    if smoke {
        return None;
    }
    match acquire_single_instance() {
        InstanceRole::Primary(guard) => Some(guard),
        InstanceRole::Secondary => {
            if signal_show() {
                println!("codexs-ui: 已有实例在运行，已请求其显示主窗口");
            } else {
                eprintln!("codexs-ui: 已有实例在运行，但写入 ui.show 信号失败");
            }
            std::process::exit(0);
        }
    }
}

pub fn acquire_single_instance() -> InstanceRole {
    match config::appdata_codexs_dir() {
        Some(dir) => acquire_single_instance_in(&dir),
        None => InstanceRole::Primary(InstanceGuard { lock_path: None }),
    }
}

pub fn acquire_single_instance_in(dir: &Path) -> InstanceRole {
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!(
            "codexs-ui: 创建 {} 失败：{e}（跳过单实例检查）",
            dir.display()
        );
        return InstanceRole::Primary(InstanceGuard { lock_path: None });
    }
    let lock = dir.join("ui.lock");
    for _ in 0..3 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(mut file) => {
                use std::io::Write;
                let _ = writeln!(file, "{}", std::process::id());
                if let Some(image) = current_image_name() {
                    let _ = writeln!(file, "{image}");
                }
                return InstanceRole::Primary(InstanceGuard {
                    lock_path: Some(lock),
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let text = std::fs::read_to_string(&lock).unwrap_or_default();
                if lock_holder_alive(&text) {
                    return InstanceRole::Secondary;
                }
                let _ = std::fs::remove_file(&lock);
            }
            Err(e) => {
                eprintln!(
                    "codexs-ui: 写入 {} 失败：{e}（跳过单实例检查）",
                    lock.display()
                );
                return InstanceRole::Primary(InstanceGuard { lock_path: None });
            }
        }
    }
    InstanceRole::Secondary
}

/// 解析 `ui.lock`：第一行 pid，第二行可选映像名（旧锁文件只有 pid）。
fn parse_lock(text: &str) -> Option<(u32, Option<String>)> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let pid = lines.next()?.parse::<u32>().ok()?;
    let image = lines.next().map(str::to_string);
    Some((pid, image))
}

/// 锁持有者是否仍是存活的 codexs-ui 进程：pid 存活，且锁里记了映像名时当前映像名要与之一致
/// （防进程被强杀后 pid 被别的进程复用，把陈旧锁当成活锁，导致新启动的界面直接退出）。
/// Windows 下只查一次 tasklist；查询失败按存活处理（保守，避免瞬时失败把活锁当陈旧锁回收）。
fn lock_holder_alive(text: &str) -> bool {
    let Some((pid, image)) = parse_lock(text) else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        match query_image_name(pid) {
            Ok(None) => false,
            Ok(Some(actual)) => match image {
                Some(expected) => expected.eq_ignore_ascii_case(&actual),
                None => true,
            },
            Err(e) => {
                eprintln!("codexs-ui: 查询进程 {pid} 失败，按存活处理：{e}");
                true
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = image;
        process_alive(pid)
    }
}

fn current_image_name() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    exe.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
}

/// 查询 pid 的映像名：`Ok(Some(name))` 存活，`Ok(None)` 不存在，`Err` 查询失败。
#[cfg(target_os = "windows")]
fn query_image_name(pid: u32) -> Result<Option<String>, String> {
    if pid == 0 {
        // tasklist 的 `PID eq 0` 会返回 System Idle Process，不是可被杀/可持有的进程。
        return Ok(None);
    }
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let filter = format!("PID eq {pid}");
    let out = Command::new("tasklist")
        .args(["/FI", &filter, "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("执行 tasklist 失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tasklist 退出码 {:?}：{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let name = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with('"'))
        .and_then(|line| line.split("\",\"").next())
        .map(|name| name.trim_start_matches('"'))
        .filter(|name| !name.is_empty());
    Ok(name.map(str::to_string))
}

/// pid 是否存活（Windows 经 tasklist 映像名；查询失败按存活处理，保守）。
/// Windows 生产路径的 `lock_holder_alive` 直接用 `query_image_name`（只查一次），此函数留给测试与非 Windows。
#[cfg(any(test, not(target_os = "windows")))]
fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        match query_image_name(pid) {
            Ok(name) => name.is_some(),
            Err(e) => {
                eprintln!("codexs-ui: 查询进程 {pid} 失败，按存活处理：{e}");
                true
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Path::new("/proc").join(pid.to_string()).is_dir()
            || std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
    }
}

fn signal_show_in(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    std::fs::write(dir.join("ui.show"), format!("{}\n", std::process::id())).is_ok()
}

fn take_show_signal_in(dir: &Path) -> bool {
    let path = dir.join("ui.show");
    if !path.is_file() {
        return false;
    }
    let _ = std::fs::remove_file(&path);
    true
}

/// 第二实例写入 `%APPDATA%\Codexs\ui.show`。
pub fn signal_show() -> bool {
    config::appdata_codexs_dir().is_some_and(|dir| signal_show_in(&dir))
}

/// 主实例轮询：存在 `ui.show` 则删除并返回 `true`。
pub fn take_show_signal() -> bool {
    config::appdata_codexs_dir().is_some_and(|dir| take_show_signal_in(&dir))
}

#[cfg(test)]
#[path = "tray_tests.rs"]
mod tests;
