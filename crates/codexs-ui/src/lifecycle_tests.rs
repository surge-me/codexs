//! lifecycle 的单元测试（由 lifecycle.rs 以 `#[cfg(test)] #[path]` 引入）。

use super::*;

#[test]
fn smoke_render_never_takes_over_backend() {
    assert!(!enabled(true));
    assert!(initial_busy(true).is_none());
}

#[test]
fn startup_message_reports_cleanup_and_plain_start() {
    assert_eq!(startup_message(&CleanupReport::default()), "后端已启动");
    let graceful = CleanupReport {
        graceful: true,
        killed: vec![],
        removed_pid_file: true,
    };
    assert_eq!(
        startup_message(&graceful),
        "已清理残留（已停止上次的后端）并启动后端"
    );
    let killed = CleanupReport {
        graceful: false,
        killed: vec![10, 20],
        removed_pid_file: false,
    };
    assert_eq!(
        startup_message(&killed),
        "已清理残留（强制终止残留进程 2 个）并启动后端"
    );
    let both = CleanupReport {
        graceful: true,
        killed: vec![30],
        removed_pid_file: true,
    };
    assert_eq!(
        startup_message(&both),
        "已清理残留（已停止上次的后端，强制终止残留进程 1 个）并启动后端"
    );
    let pid_only = CleanupReport {
        graceful: false,
        killed: vec![],
        removed_pid_file: true,
    };
    assert_eq!(
        startup_message(&pid_only),
        "已清理残留（已删除残留的 pid 文件）并启动后端"
    );
}
