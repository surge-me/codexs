//! 功能开关页的二级分类：把 Codex 专属功能、具名配置开关与服务端功能开关按主题分组。
//!
//! 只放分类表与查表/展开函数；开关目录本身仍在 `pages_features.rs` 与 `feature_switches.rs`。

use codexs_core::statsig::gate_id_for_name;

use crate::pages_features::{CODEX_GATE_NAMES, EXTRA_NAMED_GATES, GATE_LABELS, PREDICTION_GATE_ID};

/// 专属功能目录里的一条（按分类顺序展开后供页面渲染）。
pub(crate) struct GateEntry {
    pub category: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub hint: String,
    pub id: String,
}

/// 专属功能的引用：额外具名 gate 用 `Extra(id)`，33 条具名 gate 用 `Named(名字)`。
#[derive(Clone, Copy)]
pub(crate) enum GateRef {
    Extra(&'static str),
    Named(&'static str),
}

/// Codex 专属功能（34 项）的分类；顺序即页面展示顺序，每个 gate 必须恰好出现一次。
pub(crate) const GATE_CATEGORIES: [(&str, &[GateRef]); 7] = [
    (
        "输入与对话",
        &[
            GateRef::Extra(PREDICTION_GATE_ID),
            GateRef::Named("codex-app-server-queued-follow-ups"),
            GateRef::Named("codex-app-cumberbatch-interrupt-on-cancel"),
            GateRef::Named("codex_rollout_multi_agent_mode"),
            GateRef::Named("codex-app-work-thread-skills"),
        ],
    ),
    (
        "会话与历史",
        &[
            GateRef::Named("codex-app-background-paginated-rollout-migration"),
            GateRef::Named("codex-app-bounded-cloud-history"),
            GateRef::Named("codex-app-cross-host-handoff"),
            GateRef::Named("codex-app-defer-thread-images"),
            GateRef::Named("codex-app-thread-timeline-history"),
            GateRef::Named("codex-share-thread"),
        ],
    ),
    (
        "界面与项目",
        &[
            GateRef::Named("codex_unified_projects"),
            GateRef::Named("chatgpt_project_local_thread_links"),
            GateRef::Named("codex-unified-custom-instructions"),
            GateRef::Named("codex_desktop_cloud_previews"),
        ],
    ),
    (
        "存储与性能",
        &[
            GateRef::Named("codex_rollout_desktop_global_state_sqlite"),
            GateRef::Named("codex-app-local-thread-store-compression"),
            GateRef::Named("compaction_image_budget"),
            GateRef::Named("codex_app_enable_new_app_lifecycle"),
        ],
    ),
    (
        "Daybreak 与 Dot",
        &[
            GateRef::Named("codex-app-daybreak-access"),
            GateRef::Named("codex-app-daybreak-from-model-catalog"),
            GateRef::Named("codex_daybreak_program_propagation"),
            GateRef::Named("fast_dot_spot"),
            GateRef::Named("dots_listen_accepted_window"),
        ],
    ),
    (
        "工具与网络",
        &[
            GateRef::Named("codex-app-openai-curated-remote-marketplace"),
            GateRef::Named("codex-app-skydive"),
            GateRef::Named("chatgpt-spaces-sheets-desktop-cloud-tools"),
            GateRef::Named("codex-app-permission-refresh"),
            GateRef::Named("codex_desktop_quic_ssh"),
        ],
    ),
    (
        "模型、账户与其它",
        &[
            GateRef::Named("codex_rollout_api_key_model_discovery"),
            GateRef::Named("codex-auto-top-up"),
            GateRef::Named("codex_app_daily_mac_push_registration"),
            GateRef::Named("dots_backup_meeting_audio"),
            GateRef::Named("codex_aeon_executors_testing_allowlist"),
        ],
    ),
];

/// 按分类顺序展开 34 条专属功能；目录缺项时跳过（由单测保证分类表与目录一一对应）。
pub(crate) fn gate_entries() -> Vec<GateEntry> {
    let mut out = Vec::new();
    for (category, refs) in GATE_CATEGORIES {
        for gate_ref in refs {
            match gate_ref {
                GateRef::Extra(id) => {
                    if let Some(gate) = EXTRA_NAMED_GATES.iter().find(|g| g.id == *id) {
                        out.push(GateEntry {
                            category,
                            label: gate.label,
                            desc: gate.desc,
                            hint: format!("{} · {}", gate.label, gate.id),
                            id: gate.id.to_string(),
                        });
                    }
                }
                GateRef::Named(name) => {
                    if let Some(idx) = CODEX_GATE_NAMES.iter().position(|n| n == name) {
                        let (label, desc) = GATE_LABELS[idx];
                        let id = gate_id_for_name(name);
                        out.push(GateEntry {
                            category,
                            label,
                            desc,
                            hint: format!("{name} · {id}"),
                            id,
                        });
                    }
                }
            }
        }
    }
    out
}

/// 具名配置开关的分类（按 config_key）；顺序即页面展示顺序。
pub(crate) const CONFIG_CATEGORIES: [(&str, &[&str]); 6] = [
    (
        "实时语音（Aeon）",
        &["codex-app-realtime-conversation-prompt"],
    ),
    ("工作树指令", &["codex_apps_instruction_overrides"]),
    ("Spaces 空间与页面", &["spaces"]),
    ("记忆与 Dream", &["codex_feature_overrides_exp_layer"]),
    ("Skydive 活动", &["skydive_holiday_promo"]),
    ("ChatGPT 客户端会话", &["chatgpt_client_sessions"]),
];

/// 具名配置开关未登记分类时的兜底组名。
pub(crate) const CONFIG_OTHER_CATEGORY: &str = "其它配置开关";

/// 具名配置开关所属分类；未登记的归入 [`CONFIG_OTHER_CATEGORY`]。
pub(crate) fn config_category(config_key: &str) -> &'static str {
    CONFIG_CATEGORIES
        .iter()
        .find(|(_, keys)| keys.contains(&config_key))
        .map(|(category, _)| *category)
        .unwrap_or(CONFIG_OTHER_CATEGORY)
}

/// 服务端功能开关的分类（按 `SERVER_SWITCHES` 下标）；顺序即页面展示顺序。
pub(crate) const SERVER_CATEGORIES: [(&str, &[usize]); 2] = [
    ("输入与额度", &[0, 1, 2, 4]),
    ("账号安全与 Flora 浏览器", &[3, 5, 6, 7, 8, 9]),
];

/// 服务端开关未登记分类时的兜底组名。
pub(crate) const SERVER_OTHER_CATEGORY: &str = "其它服务端开关";

/// 服务端开关下标所属分类；未登记的归入 [`SERVER_OTHER_CATEGORY`]。
pub(crate) fn server_category(idx: usize) -> &'static str {
    SERVER_CATEGORIES
        .iter()
        .find(|(_, idxs)| idxs.contains(&idx))
        .map(|(category, _)| *category)
        .unwrap_or(SERVER_OTHER_CATEGORY)
}

/// 把搜索命中的服务端开关下标按分类重排（分类顺序同 [`SERVER_CATEGORIES`]，未登记的排最后），
/// 保证同一分类的下标连续、分类标题只出现一次。
pub(crate) fn order_server_matched(matched: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(matched.len());
    let mut categories: Vec<&'static str> = SERVER_CATEGORIES.iter().map(|(c, _)| *c).collect();
    categories.push(SERVER_OTHER_CATEGORY);
    for category in categories {
        for idx in matched {
            if server_category(*idx) == category {
                out.push(*idx);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::feature_switches::{CONFIG_SWITCHES, SERVER_SWITCHES};

    #[test]
    fn gate_categories_cover_every_named_gate_once() {
        let entries = gate_entries();
        assert_eq!(entries.len(), 34, "额外 1 + 具名 33");
        let ids: HashSet<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), 34, "分类展开后 gate 不应重复");
        let mut listed_named: Vec<&str> = GATE_CATEGORIES
            .iter()
            .flat_map(|(_, refs)| refs.iter())
            .filter_map(|r| match r {
                GateRef::Named(name) => Some(*name),
                GateRef::Extra(_) => None,
            })
            .collect();
        listed_named.sort_unstable();
        let mut all_named: Vec<&str> = CODEX_GATE_NAMES.to_vec();
        all_named.sort_unstable();
        assert_eq!(listed_named, all_named, "分类应恰好覆盖 33 条具名 gate");
        let extras = GATE_CATEGORIES
            .iter()
            .flat_map(|(_, refs)| refs.iter())
            .filter(|r| matches!(r, GateRef::Extra(_)))
            .count();
        assert_eq!(
            extras,
            EXTRA_NAMED_GATES.len(),
            "额外具名 gate 应全部入分类"
        );
        assert!(entries.iter().all(|e| !e.category.is_empty()));
        assert_eq!(
            entries[0].label, "输入框预测",
            "输入框预测应排在第一组第一位"
        );
        assert_eq!(entries[0].category, "输入与对话");
    }

    #[test]
    fn config_and_server_categories_cover_catalogs_once() {
        let mut config_keys: Vec<&str> = CONFIG_CATEGORIES
            .iter()
            .flat_map(|(_, keys)| keys.iter().copied())
            .collect();
        let total = config_keys.len();
        config_keys.sort_unstable();
        config_keys.dedup();
        assert_eq!(config_keys.len(), total, "配置分类里不应有重复键");
        let mut want: Vec<&str> = CONFIG_SWITCHES.iter().map(|sw| sw.config_key).collect();
        want.sort_unstable();
        want.dedup();
        assert_eq!(config_keys, want, "配置分类应恰好覆盖全部配置键");
        for sw in CONFIG_SWITCHES {
            assert_ne!(
                config_category(sw.config_key),
                CONFIG_OTHER_CATEGORY,
                "{} 未入分类",
                sw.config_key
            );
        }
        assert_eq!(config_category("no_such_key"), CONFIG_OTHER_CATEGORY);

        let mut server_idx: Vec<usize> = SERVER_CATEGORIES
            .iter()
            .flat_map(|(_, idxs)| idxs.iter().copied())
            .collect();
        let total = server_idx.len();
        server_idx.sort_unstable();
        server_idx.dedup();
        assert_eq!(server_idx.len(), total, "服务端分类里不应有重复下标");
        assert_eq!(server_idx, (0..SERVER_SWITCHES.len()).collect::<Vec<_>>());
        for idx in 0..SERVER_SWITCHES.len() {
            assert_ne!(server_category(idx), SERVER_OTHER_CATEGORY);
        }
        assert_eq!(server_category(999), SERVER_OTHER_CATEGORY);
    }

    #[test]
    fn server_matched_are_ordered_by_category_with_contiguous_titles() {
        let all: Vec<usize> = (0..SERVER_SWITCHES.len()).collect();
        assert_eq!(
            order_server_matched(&all),
            vec![0, 1, 2, 4, 3, 5, 6, 7, 8, 9],
            "输入与额度（0/1/2/4）应连续排在账号安全与 Flora 浏览器（3/5–9）之前"
        );
        assert_eq!(
            order_server_matched(&[3, 4]),
            vec![4, 3],
            "搜索命中 3 与 4 时也应先输入与额度、再账号安全"
        );
        assert_eq!(order_server_matched(&[999, 5, 0]), vec![0, 5, 999]);
        assert!(order_server_matched(&[]).is_empty());
        let ordered = order_server_matched(&all);
        let titles: Vec<&str> = ordered.iter().map(|idx| server_category(*idx)).collect();
        let transitions = titles.windows(2).filter(|pair| pair[0] != pair[1]).count();
        assert_eq!(transitions, 1, "整页分类标题只应切换一次：{titles:?}");
    }
}
