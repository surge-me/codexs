use super::*;
use codexs_core::skydive_config::{GUARDIAN_MAIN, GUARDIAN_SEPARATE, GuardianConfig};
fn candidate_result(command_id: &str, status: &str, code: Option<&str>) -> CommandResult {
    CommandResult {
        command_id: command_id.to_string(),
        status: status.to_string(),
        code: code.map(str::to_string),
        timestamp: None,
        output: None,
    }
}
#[test]
fn capture_candidates_cover_base_and_next_ms() {
    assert_eq!(
        capture_candidates(4_007_403_493_755),
        vec![4_007_403_493_755, 4_007_403_493_756]
    );
    assert_eq!(capture_candidates(1), vec![1, 2]);
    assert_eq!(capture_candidates(0), vec![0]);
    assert_eq!(capture_candidates(-5), vec![0]);
}
#[test]
fn candidate_groups_report_hit_or_single_all_skipped() {
    let skip = |id: &str| candidate_result(id, "skipped", Some("stale_context"));
    let hit = |id: &str| candidate_result(id, "succeeded", None);
    let pair = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
    let mut groups = CandidateGroups::default();
    // 非候选命令原样交给普通流程。
    assert_eq!(groups.on_result(&hit("cmd-99")), None);
    // skip + hit：skip 忽略，命中条唤醒一次；收齐后组移除。
    groups.register(1, &pair("cmd-1", "cmd-2"));
    assert_eq!(
        groups.on_result(&skip("cmd-1")),
        Some(CandidateOutcome::Pending)
    );
    assert_eq!(groups.on_result(&hit("cmd-2")), Some(CandidateOutcome::Hit));
    assert_eq!(groups.on_result(&hit("cmd-2")), None);
    assert_eq!(groups.open_groups(), 0);
    // hit + skip：命中后另一条的 skip 不再上报（不会二次唤醒）。
    groups.register(2, &pair("cmd-3", "cmd-4"));
    assert_eq!(groups.on_result(&hit("cmd-3")), Some(CandidateOutcome::Hit));
    assert_eq!(
        groups.on_result(&skip("cmd-4")),
        Some(CandidateOutcome::Pending)
    );
    assert_eq!(groups.open_groups(), 0);
    // 整组都跳过：只在最后一条回执时用第一条候选的 id 报一次。
    groups.register(3, &pair("cmd-5", "cmd-6"));
    assert_eq!(
        groups.on_result(&skip("cmd-5")),
        Some(CandidateOutcome::Pending)
    );
    assert_eq!(
        groups.on_result(&skip("cmd-6")),
        Some(CandidateOutcome::AllSkipped("cmd-5".to_string()))
    );
    assert_eq!(groups.open_groups(), 0);
    // 基准为 0 时只有一条候选：该条 skip 即整组未命中。
    groups.register(4, &["cmd-7".to_string()]);
    assert_eq!(
        groups.on_result(&skip("cmd-7")),
        Some(CandidateOutcome::AllSkipped("cmd-7".to_string()))
    );
    assert_eq!(groups.open_groups(), 0);
}
#[test]
fn guardian_disabled_only_for_off_mode() {
    let with_mode = |mode: &str| SkydiveConfig {
        guardian: GuardianConfig {
            mode: mode.to_string(),
            ..GuardianConfig::default()
        },
        ..SkydiveConfig::default()
    };
    assert!(guardian_disabled(&with_mode(GUARDIAN_OFF)));
    assert!(!guardian_disabled(&with_mode(GUARDIAN_MAIN)));
    assert!(!guardian_disabled(&with_mode(GUARDIAN_SEPARATE)));
}
#[test]
fn safety_blocked_semantics_use_planner_host_notice() {
    let src = include_str!("agent.rs");
    assert!(
        src.contains("let blocked = verdict.outcome == SafetyOutcome::Blocked;"),
        "blocked 只认 SafetyOutcome::Blocked"
    );
    assert!(
        src.contains("host.notice(\"Safety check blocked work. Type a new goal to continue.\")"),
        "blocked 应经 PlannerHost::notice 发通知"
    );
    assert!(
        src.contains("if verdict.outcome != SafetyOutcome::Allowed {"),
        "执行器循环对非 Allowed 仍 break"
    );
}
