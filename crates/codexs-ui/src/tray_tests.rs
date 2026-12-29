use super::*;
use std::fs;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("codexs-ui-tray-{tag}-{pid}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn icon_rgba_has_rounded_transparent_corners_and_accent_ring() {
    let rgba = icon_rgba();
    assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
    let px = |x: u32, y: u32| {
        let idx = ((y * ICON_SIZE + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    };
    assert_eq!(px(0, 0)[3], 0, "左上角应透明");
    let center = px(16, 16);
    assert_eq!(center, [0x1D, 0x1F, 0x26, 255], "中心应为深色底 #1D1F26");
    let ring = px(16, 7);
    assert!(ring[3] > 200, "环应不透明");
    assert_eq!(
        ring[..3],
        [0xFF, 0x72, 0x46],
        "环应为 canopy 暖色 #FF7246（精确 RGB）"
    );
    let icon = window_icon();
    assert_eq!((icon.width, icon.height), (ICON_SIZE, ICON_SIZE));
    assert_eq!(icon.rgba.len(), rgba.len());
}

#[test]
fn menu_ids_map_to_tray_actions() {
    assert_eq!(
        action_for_menu_id(MENU_SHOW_MAIN),
        Some(TrayAction::ShowMain)
    );
    assert_eq!(action_for_menu_id(MENU_MINI), Some(TrayAction::ToggleMini));
    assert_eq!(action_for_menu_id(MENU_START), Some(TrayAction::Start));
    assert_eq!(action_for_menu_id(MENU_STOP), Some(TrayAction::Stop));
    assert_eq!(action_for_menu_id(MENU_RELOAD), Some(TrayAction::Reload));
    assert_eq!(action_for_menu_id(MENU_QUIT), Some(TrayAction::Quit));
    assert_eq!(action_for_menu_id("codexs.unknown"), None);
}

#[test]
fn write_pointer_creates_parent_and_writes_single_line_path() {
    let dir = TempDir::new("pointer");
    let pointer = dir.path().join("Codexs").join("config-path.txt");
    let target = dir.path().join("cfg").join("codexs.toml");
    write_pointer(&pointer, &target).unwrap();
    let text = fs::read_to_string(&pointer).unwrap();
    assert_eq!(text.trim(), target.display().to_string());
    assert_eq!(text.lines().count(), 1);
}

#[test]
fn single_instance_marks_second_process_as_secondary_and_releases_lock() {
    let dir = TempDir::new("instance");
    let first = acquire_single_instance_in(dir.path());
    assert!(matches!(first, InstanceRole::Primary(_)));
    assert!(dir.path().join("ui.lock").is_file());
    assert!(matches!(
        acquire_single_instance_in(dir.path()),
        InstanceRole::Secondary
    ));
    drop(first);
    assert!(!dir.path().join("ui.lock").exists(), "主实例退出应删除锁");
}

#[test]
fn stale_lock_with_dead_pid_is_reclaimed() {
    let dir = TempDir::new("stale");
    fs::write(dir.path().join("ui.lock"), "999999999\n").unwrap();
    let guard = acquire_single_instance_in(dir.path());
    assert!(matches!(guard, InstanceRole::Primary(_)));
    assert!(dir.path().join("ui.lock").is_file());
    drop(guard);
    assert!(!dir.path().join("ui.lock").exists());
}

#[test]
fn show_signal_roundtrip_removes_signal_file() {
    let dir = TempDir::new("signal");
    assert!(!take_show_signal_in(dir.path()));
    assert!(signal_show_in(dir.path()));
    assert!(dir.path().join("ui.show").is_file());
    assert!(take_show_signal_in(dir.path()));
    assert!(!dir.path().join("ui.show").exists());
    assert!(!take_show_signal_in(dir.path()));
}

#[test]
fn process_alive_detects_current_process_and_missing_pid() {
    assert!(process_alive(std::process::id()));
    assert!(!process_alive(0));
    assert!(!process_alive(999_999_999));
}

#[test]
fn lock_with_recycled_pid_and_different_image_is_reclaimed() {
    let dir = TempDir::new("recycled");
    let lock = dir.path().join("ui.lock");
    fs::write(
        &lock,
        format!("{}\nsome-other-app.exe\n", std::process::id()),
    )
    .unwrap();
    let guard = acquire_single_instance_in(dir.path());
    assert!(
        matches!(guard, InstanceRole::Primary(_)),
        "pid 存活但映像名不符（pid 被复用）时应回收陈旧锁"
    );
    drop(guard);
    assert!(!lock.exists());
}

#[test]
fn lock_with_live_pid_and_matching_image_stays_secondary() {
    let dir = TempDir::new("live-image");
    let image = std::env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    fs::write(
        dir.path().join("ui.lock"),
        format!("{}\n{image}\n", std::process::id()),
    )
    .unwrap();
    assert!(matches!(
        acquire_single_instance_in(dir.path()),
        InstanceRole::Secondary
    ));
    assert!(
        dir.path().join("ui.lock").exists(),
        "第二实例不应删除主实例的锁"
    );
}

#[test]
fn legacy_lock_with_live_pid_keeps_previous_behavior() {
    let dir = TempDir::new("legacy-live");
    fs::write(
        dir.path().join("ui.lock"),
        format!("{}\n", std::process::id()),
    )
    .unwrap();
    assert!(matches!(
        acquire_single_instance_in(dir.path()),
        InstanceRole::Secondary
    ));
}

#[test]
fn parse_lock_handles_legacy_image_and_garbage_content() {
    assert_eq!(parse_lock("123\n"), Some((123, None)));
    assert_eq!(
        parse_lock(" 123 \ncodexs-ui.exe\n"),
        Some((123, Some("codexs-ui.exe".to_string())))
    );
    assert_eq!(parse_lock("not-a-pid\n"), None);
    assert_eq!(parse_lock(""), None);
    assert!(!lock_holder_alive("not-a-pid\n"));
    assert!(!lock_holder_alive("0\n"));
}
