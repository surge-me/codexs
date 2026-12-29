//! `config.toml` `[features]` 功能开关的中文名与已知键清单。
//!
//! 来源：`docs/specs/feature-switch-inventory.md` §5.1 Experimental（4 条）、§5.2 Stable（86 条）、
//! §5.3 UnderDevelopment（108 条）；不含 deprecated / removed 键。
//!
//! 另承载官方功能开关页的 33 条具名 gate 名与标签（268 由 `pages_features.rs` 迁入，
//! 经 `pages_features.rs` 的 `pub(crate) use` 保持 `super::*` 可见性）。

use codexs_core::statsig::gate_id_for_name;

/// `docs/specs/feature-switch-inventory.md` §2.2 的 33 条具名 gate（名字 → ID 用 Java hashCode）。
pub(crate) const CODEX_GATE_NAMES: [&str; 33] = [
    "codex-app-background-paginated-rollout-migration",
    "codex-app-bounded-cloud-history",
    "codex-app-cross-host-handoff",
    "codex-app-cumberbatch-interrupt-on-cancel",
    "codex-app-daybreak-access",
    "codex-app-daybreak-from-model-catalog",
    "codex-app-defer-thread-images",
    "codex-app-local-thread-store-compression",
    "codex-app-openai-curated-remote-marketplace",
    "codex-app-permission-refresh",
    "codex-app-server-queued-follow-ups",
    "codex-app-skydive",
    "codex-app-thread-timeline-history",
    "codex-app-work-thread-skills",
    "codex-auto-top-up",
    "codex-share-thread",
    "codex-unified-custom-instructions",
    "codex_aeon_executors_testing_allowlist",
    "codex_app_daily_mac_push_registration",
    "codex_app_enable_new_app_lifecycle",
    "codex_desktop_cloud_previews",
    "codex_desktop_quic_ssh",
    "codex_rollout_api_key_model_discovery",
    "codex_rollout_desktop_global_state_sqlite",
    "codex_rollout_multi_agent_mode",
    "codex_unified_projects",
    "compaction_image_budget",
    "chatgpt_project_local_thread_links",
    "dots_backup_meeting_audio",
    "chatgpt-spaces-sheets-desktop-cloud-tools",
    "fast_dot_spot",
    "codex_daybreak_program_propagation",
    "dots_listen_accepted_window",
];
/// 33 条具名 gate 的白话名与“对你有什么用”说明，与 [`CODEX_GATE_NAMES`] 顺序一一对应。
pub(crate) const GATE_LABELS: [(&str, &str); 33] = [
    (
        "后台分页迁移",
        "在后台慢慢整理旧数据，平时感觉不到；关掉不影响使用",
    ),
    (
        "云历史记录上限",
        "限制从云端一次拉取的历史记录条数；关掉会一次加载更多",
    ),
    ("跨设备接力", "把没聊完的会话在另一台设备上接着聊"),
    (
        "取消即中断",
        "点“停止”时立刻中断正在进行的操作，而不是等它自己结束",
    ),
    ("Daybreak 体验资格", "开启 Daybreak 功能的入口"),
    (
        "Daybreak 随模型目录下发",
        "Daybreak 入口跟着模型列表走，不单独控制",
    ),
    ("延迟加载会话图片", "聊天里的图片滚到了再加载，省流量"),
    ("本地会话存储压缩", "压缩本机保存的聊天记录，占更少磁盘"),
    (
        "官方精选远程市场",
        "在插件/应用市场里显示 OpenAI 官方精选的内容",
    ),
    ("权限刷新", "自动刷新工具的使用授权状态"),
    (
        "服务端排队追问",
        "上一轮还没跑完时，你补充的消息先排队，跑完自动继续",
    ),
    ("Skydive 模式", "开启 Skydive（跳伞）相关入口"),
    ("会话时间线历史", "在会话里显示时间线形式的历史记录"),
    ("工作线程技能", "让工作线程也能使用技能（Skills）"),
    ("自动充值", "额度用完时自动充值（需要绑定支付方式）"),
    ("分享会话", "允许把会话生成分享链接发给别人"),
    ("统一自定义指令", "用新版统一入口设置自定义指令"),
    ("测试执行器白名单", "测试用，普通使用不用开"),
    ("每日推送注册", "每天向系统注册推送通知（macOS）"),
    ("新版应用生命周期", "启用新版的应用启动/退出流程"),
    ("桌面端云端预览", "在桌面端直接预览云端内容"),
    ("QUIC SSH 连接", "连接远程主机时使用 QUIC 协议"),
    ("API Key 模型发现", "用 API Key 自动发现可用的模型"),
    (
        "全局状态改用 SQLite",
        "把桌面端的全局状态改存到 SQLite 数据库",
    ),
    ("多智能体模式", "允许同时运行多个智能体（多任务并行）"),
    ("统一项目视图", "把项目列表换成新版统一视图"),
    ("压缩时图片预算", "上下文压缩时按预算保留图片，控制占用量"),
    (
        "项目内本地会话链接",
        "把 ChatGPT 项目里的本地会话关联起来，方便在项目里找到",
    ),
    ("会议录音备份", "会议录音自动备份，防止丢失"),
    (
        "Spaces 表格桌面云工具",
        "在桌面端 Spaces 里使用云端表格工具",
    ),
    ("快速唤出 Dot", "用快捷方式更快打开 Dot 搜索 / 助手"),
    ("Daybreak 计划下发", "把 Daybreak 计划设置下发到客户端"),
    ("Dot 聆听已接受窗口", "允许 Dot 在已接受的窗口内持续聆听"),
];
/// statsig 里 name 就是编号本身的额外具名 gate。
pub(crate) struct ExtraNamedGate {
    pub id: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
}
/// 预测相关 Statsig gate 编号（在「官方功能开关」页「Codex 专属功能」里按「输入框预测」具名列出）。
pub(crate) const PREDICTION_GATE_ID: &str = "4290031608";
/// 不在 33 条具名 gate 里、但值得在「Codex 专属功能」里按名字列出的 gate。
pub(crate) const EXTRA_NAMED_GATES: &[ExtraNamedGate] = &[ExtraNamedGate {
    id: PREDICTION_GATE_ID,
    label: "输入框预测",
    desc: "在输入框里预测你接下来想输入的话（总开关：还需打开桌面端「输入框预测」，并在「模型与接口」页配好「输入框预测」接口）",
}];
/// 具名 gate 的 id 列表：额外具名 gate 在前，随后 33 条具名 gate。
pub(crate) fn named_gate_ids() -> Vec<String> {
    let mut ids: Vec<String> = EXTRA_NAMED_GATES
        .iter()
        .map(|gate| gate.id.to_string())
        .collect();
    ids.extend(CODEX_GATE_NAMES.iter().map(|name| gate_id_for_name(name)));
    ids
}
/// gate 编号 → 中文名；未知编号原样返回。
pub(crate) fn gate_label_for_id(id: &str) -> String {
    if let Some(gate) = EXTRA_NAMED_GATES.iter().find(|gate| gate.id == id) {
        return gate.label.to_string();
    }
    CODEX_GATE_NAMES
        .iter()
        .position(|name| gate_id_for_name(name) == id)
        .map(|idx| GATE_LABELS[idx].0.to_string())
        .unwrap_or_else(|| id.to_string())
}

/// `[features]` 已知键 → (中文名, 一句话说明)。
///
/// 覆盖 §5.1 与 §5.2 全部键，并保留旧 UI 已给出的 `wake_on_agent_messages` 中文名
/// （该键在 §5.3 UnderDevelopment 中，旧测试仍断言其中文名）。
pub(crate) fn feature_label(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "login_shell_package_path" => Some((
            "登录 Shell 内置工具",
            "保持 ripgrep 等内置工具在登录 shell 重置 PATH 后仍可用",
        )),
        "network_proxy" => Some(("网络代理", "对已有网络权限的沙箱会话应用代理限制")),
        "prevent_idle_sleep" => Some(("运行时防止休眠", "Codex 运行线程时保持电脑唤醒")),
        "respect_system_proxy" => Some(("系统代理", "使用 macOS/Windows 系统代理设置发请求")),
        "api_key_cyber_access_programs" => Some((
            "API Key 网络安全访问计划",
            "用 API Key 访问网络安全相关项目",
        )),
        "api_key_model_discovery" => Some(("API Key 模型发现", "用 API Key 自动发现可用模型")),
        "apps" => Some(("应用", "启用 Codex 应用（Apps）能力")),
        "auth_elicitation" => Some(("登录信息询问", "需要登录时向用户发起授权询问")),
        "bedrock_setup_wizard" => Some(("Bedrock 配置向导", "引导配置 AWS Bedrock 提供方")),
        "browser_annotation_api" => Some(("浏览器批注 API", "允许网页批注与标记")),
        "browser_use" => Some(("浏览器操作", "允许 Codex 操作内置浏览器")),
        "browser_use_external" => Some(("外部浏览器操作", "允许操作外部浏览器")),
        "browser_use_full_cdp_access" => {
            Some(("浏览器完整 CDP 权限", "允许通过 CDP 完全控制浏览器"))
        }
        "cli_daybreak" => Some(("命令行 Daybreak", "在 CLI 中启用 Daybreak 功能")),
        "code_mode_host" => Some(("Code Mode 宿主", "启用 Code Mode 宿主执行")),
        "code_mode_host_output_truncation" => {
            Some(("Code Mode 输出截断", "截断 Code Mode 宿主输出"))
        }
        "code_mode_interrupt" => Some(("Code Mode 中断", "允许中断 Code Mode 执行")),
        "command_sessions_world_state" => Some(("命令会话全局状态", "在命令会话间共享世界状态")),
        "compaction_image_budget" => Some(("压缩图片预算", "控制上下文压缩时的图片预算")),
        "computer_use" => Some(("电脑操控", "允许 Codex 操控电脑（CUA）")),
        "concurrent_reasoning_summaries" => Some(("并发生成推理摘要", "并行生成推理摘要")),
        "content_item_kinds" => Some(("内容项类型", "启用新的内容项类型")),
        "daemon_auto_start" => Some(("守护进程自动启动", "自动启动 Codex 后台守护进程")),
        "daemon_updates" => Some(("守护进程更新", "允许后台守护进程自动更新")),
        "defer_async_user_messaging" => Some(("延迟异步用户消息", "延后处理异步用户消息")),
        "defer_goal_tools" => Some(("延迟目标工具", "延后加载目标相关工具")),
        "deferred_tool_world_state" => Some(("延迟工具世界状态", "延迟工具加载时保留世界状态")),
        "enable_request_compression" => Some(("启用请求压缩", "压缩发往模型的请求")),
        "external_agent_memory_import" => Some(("外部代理记忆导入", "导入外部代理的记忆")),
        "fast_mode" => Some(("快速模式", "启用快速模式")),
        "gateway_setup_wizard" => Some(("网关配置向导", "引导配置自定义网关")),
        "gcp_setup_wizard" => Some(("GCP 配置向导", "引导配置 Google Cloud 提供方")),
        "goals" => Some(("目标", "启用目标（Goals）功能")),
        "guardian_approval" => Some(("Guardian 审批", "启用 Guardian 审批流程")),
        "guardian_include_additional_context" => {
            Some(("Guardian 附加上下文", "给 Guardian 审查附带更多上下文"))
        }
        "guardian_reuse_parent_compaction" => {
            Some(("Guardian 复用父级压缩", "Guardian 复用父会话的压缩结果"))
        }
        "hide_model_catalog_in_context" => Some(("隐藏模型目录上下文", "不在上下文中注入模型目录")),
        "hooks" => Some(("钩子", "启用生命周期钩子")),
        "image_generation" => Some(("图像生成", "启用图像生成与编辑")),
        "in_app_browser" => Some(("内置浏览器", "启用 Codex 内置浏览器")),
        "in_app_chat" => Some(("内置聊天", "启用内置聊天界面")),
        "in_app_dictation" => Some(("内置听写", "启用应用内语音听写")),
        "in_app_local_automation" => Some(("内置本地自动化", "启用本地自动化操作")),
        "in_app_updates" => Some(("内置更新", "在应用内检查和安装更新")),
        "in_app_voice" => Some(("内置语音", "启用应用内语音对话")),
        "incremental_exec_tools" => Some(("增量执行工具", "增量下发执行工具")),
        "incremental_tools" => Some(("增量工具", "增量更新工具列表")),
        "incremental_tools_legacy" => Some(("旧版增量工具", "兼容旧版增量工具协议")),
        "mcp_connection_sharing" => Some(("MCP 连接共享", "在会话间共享 MCP 连接")),
        "mcp_lazy_stdio_startup" => Some(("MCP 延迟启动", "延迟启动 stdio MCP 服务器")),
        "mcp_oauth_refresh_coordination" => {
            Some(("MCP OAuth 刷新协调", "协调多个 MCP 的 OAuth 刷新"))
        }
        "mcp_shared_repl_cwd" => Some(("MCP 共享 REPL 工作目录", "共享 MCP REPL 的工作目录")),
        "memories" => Some(("记忆", "跨会话记住关于你的信息")),
        "mentions_v2" => Some(("提及 v2", "使用新版 @ 提及")),
        "model_catalog_in_context" => Some(("模型目录注入上下文", "在上下文中提供模型目录")),
        "model_catalog_lookup" => Some(("模型目录查询", "允许查询模型目录")),
        "multi_agent_v2" => Some(("多智能体（v2）", "允许同时运行多个智能体")),
        "omit_skill_descriptions" => Some(("省略技能描述", "不向模型发送技能描述")),
        "pets" => Some(("宠物", "启用桌面宠物")),
        "pets_creation" => Some(("宠物创建", "允许创建自定义宠物")),
        "plugin_sharing" => Some(("插件分享", "允许分享插件")),
        "plugins" => Some(("插件", "启用插件系统")),
        "prediction_preserve_parent_tools" => {
            Some(("预测保留父工具", "输入框预测时保留父会话工具"))
        }
        "reasoning_effort_override" => Some(("推理强度覆盖", "允许覆盖默认推理强度")),
        "recommended_plugins" => Some(("推荐插件", "显示推荐插件")),
        "remote_plugin" => Some(("远程插件", "启用远程插件")),
        "retain_client_tool_outputs" => Some(("保留客户端工具输出", "保留客户端工具输出结果")),
        "secret_auth_storage" => Some(("加密登录存储", "使用系统安全存储保存登录信息")),
        "shell_snapshot" => Some(("Shell 快照", "复用登录 shell 环境快照")),
        "shell_tool" => Some(("Shell 工具", "允许执行 shell 命令")),
        "skill_mcp_dependency_install" => Some(("技能 MCP 依赖安装", "自动安装技能依赖的 MCP")),
        "sleep_tool" => Some(("休眠工具", "允许工具让代理短暂等待")),
        "statsig_gates" => Some(("Statsig 开关", "启用 Statsig 功能开关评估")),
        "suppress_model_change_announcements" => Some(("隐藏模型切换提示", "切换模型时不显示提示")),
        "system_proxy_fallback" => Some(("系统代理回退", "无法直连时回退到系统代理")),
        "tool_call_mcp_elicitation" => Some(("工具调用 MCP 询问", "工具调用时向 MCP 请求补充信息")),
        "tool_suggest" => Some(("工具建议", "向模型推荐可用工具")),
        "tui_extensions_statusline" => Some(("TUI 扩展状态栏", "在 TUI 状态栏显示扩展信息")),
        "tui_multi_backend" => Some(("TUI 多后端", "允许 TUI 连接多个后端")),
        "tui_workspace" => Some(("TUI 工作区", "启用 TUI 工作区视图")),
        "ultrafast_mode" => Some(("超快模式", "启用超快模式")),
        "unbounded_connection_retries" => Some(("无限连接重试", "连接失败时持续重试")),
        "unified_exec" => Some(("统一执行", "使用统一命令执行器")),
        "unified_exec_tty" => Some(("统一执行 TTY", "统一执行器支持交互终端")),
        "unified_image_budget" => Some(("统一图片预算", "统一管理图片上下文预算")),
        "untrusted_as_tool_output" => {
            Some(("不可信内容作为工具输出", "将不可信内容按工具输出处理"))
        }
        "view_image" => Some(("查看图片", "允许模型查看图片")),
        "web_search_indexed_default" => Some(("默认索引式联网搜索", "默认使用索引式联网搜索")),
        "workspace_dependencies" => Some(("工作区依赖", "启用工作区依赖管理")),
        "write_stdin_approval" => Some(("写入 stdin 需审批", "向运行中进程写输入前请求批准")),
        "wake_on_agent_messages" => Some(("新消息唤醒", "有新消息时自动唤醒代理")),
        _ => None,
    }
}

/// `[features]` 可添加的已知键：§5.1 Experimental + §5.2 Stable + §5.3 UnderDevelopment（共 198 条）。
pub(crate) const KNOWN_FEATURE_KEYS: &[&str] = &[
    // §5.1 Experimental（4）
    "login_shell_package_path",
    "network_proxy",
    "prevent_idle_sleep",
    "respect_system_proxy",
    // §5.2 Stable（86）
    "api_key_cyber_access_programs",
    "api_key_model_discovery",
    "apps",
    "auth_elicitation",
    "bedrock_setup_wizard",
    "browser_annotation_api",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "cli_daybreak",
    "code_mode_host",
    "code_mode_host_output_truncation",
    "code_mode_interrupt",
    "command_sessions_world_state",
    "compaction_image_budget",
    "computer_use",
    "concurrent_reasoning_summaries",
    "content_item_kinds",
    "daemon_auto_start",
    "daemon_updates",
    "defer_async_user_messaging",
    "defer_goal_tools",
    "deferred_tool_world_state",
    "enable_request_compression",
    "external_agent_memory_import",
    "fast_mode",
    "gateway_setup_wizard",
    "gcp_setup_wizard",
    "goals",
    "guardian_approval",
    "guardian_include_additional_context",
    "guardian_reuse_parent_compaction",
    "hide_model_catalog_in_context",
    "hooks",
    "image_generation",
    "in_app_browser",
    "in_app_chat",
    "in_app_dictation",
    "in_app_local_automation",
    "in_app_updates",
    "in_app_voice",
    "incremental_exec_tools",
    "incremental_tools",
    "incremental_tools_legacy",
    "mcp_connection_sharing",
    "mcp_lazy_stdio_startup",
    "mcp_oauth_refresh_coordination",
    "mcp_shared_repl_cwd",
    "memories",
    "mentions_v2",
    "model_catalog_in_context",
    "model_catalog_lookup",
    "multi_agent_v2",
    "omit_skill_descriptions",
    "pets",
    "pets_creation",
    "plugin_sharing",
    "plugins",
    "prediction_preserve_parent_tools",
    "reasoning_effort_override",
    "recommended_plugins",
    "remote_plugin",
    "retain_client_tool_outputs",
    "secret_auth_storage",
    "shell_snapshot",
    "shell_tool",
    "skill_mcp_dependency_install",
    "sleep_tool",
    "statsig_gates",
    "suppress_model_change_announcements",
    "system_proxy_fallback",
    "tool_call_mcp_elicitation",
    "tool_suggest",
    "tui_extensions_statusline",
    "tui_multi_backend",
    "tui_workspace",
    "ultrafast_mode",
    "unbounded_connection_retries",
    "unified_exec",
    "unified_exec_tty",
    "unified_image_budget",
    "untrusted_as_tool_output",
    "view_image",
    "web_search_indexed_default",
    "workspace_dependencies",
    "write_stdin_approval",
    // §5.3 UnderDevelopment（108）
    "agent_message_board",
    "agent_message_board_mcp",
    "app_server_websocket_compression",
    "apply_patch_streaming_events",
    "apps_early_resource_discovery",
    "artifact",
    "async_compaction",
    "async_compaction_root_only",
    "background_paginated_rollout_migration",
    "catalog_apps_instructions",
    "chatgpt_account_switching",
    "chronicle",
    "cli_resume_account_check",
    "code_mode",
    "code_mode_all_tools_schema",
    "code_mode_mcp_result_dedup",
    "code_mode_only",
    "code_mode_only_strict_3p_tools",
    "code_mode_prewarm",
    "code_mode_schema_composition",
    "code_mode_tool_search",
    "codex_apps_mcp_2026_07_28",
    "compact_filesystem_context",
    "compress_skill_paths",
    "config_tools",
    "connector_tool_result_passthrough",
    "context_management",
    "credential_masking",
    "critical_path_timing",
    "current_time_reminder",
    "cwd_relative_turn_diffs",
    "daybreak_program_propagation",
    "default_mode_request_user_input",
    "defer_current_time_tool",
    "defer_image_generation",
    "defer_mailbox_preemption",
    "deferred_executor",
    "enable_mcp_apps",
    "exec_permission_approvals",
    "executed_tool_call_metadata",
    "executor_capability_discovery",
    "executor_capability_discovery_v2",
    "file_backed_tool_audio",
    "guardian_audio_transcription",
    "guardian_conversation_history_tools",
    "guardian_denial_reconsideration",
    "guardian_enhanced_node_repl_transcripts",
    "guardian_native_multi_agent_history",
    "guardian_nested_approval_context",
    "guardian_node_repl_transcript_images",
    "guardian_recorded_items",
    "guardian_root_handoff_context",
    "guardian_trust_orchestrator_connectors",
    "guardianv2",
    "guardianv2_decisions_comparison",
    "guardianv3",
    "guardianv3.shadow_enabled",
    "host_skills_read",
    "image_generation_animation",
    "image_resize_notice",
    "instant_interrupt",
    "interrupt_on_cancel",
    "local_thread_store_compression",
    "mcp_2026_07_28",
    "mcp_direct_call_mixed_output",
    "mcp_refresh_reason_telemetry",
    "mcp_tool_list_changed",
    "multi_agent_v2_dynamic_tools",
    "multi_env_copy_file",
    "multi_environment_mcp",
    "non_prefixed_mcp_tool_names",
    "nonfatal_clock_read_errors",
    "omit_app_server_notification_media",
    "omit_tool_namespace_descriptions",
    "output_token_replay",
    "pathless_host_skills",
    "per_environment_context",
    "powershell_shell_version",
    "prefer_mxc",
    "prefer_search_mcp",
    "psp",
    "realtime_frames_local",
    "request_permissions_tool",
    "restored_history_prewarm",
    "retain_client_developer_messages",
    "reuse_executor_config_for_mcp",
    "rollout_budget",
    "rollout_image_blobs",
    "runtime_agent_instances",
    "runtime_metrics",
    "safe_image_decoder",
    "send_message_to_user_async",
    "shell_snapshot_v2",
    "simplified_selection_hints",
    "skill_catalog_deltas",
    "skip_host_skill_discovery",
    "standalone_web_search",
    "step_model_switching",
    "subagent_default_context_limits",
    "subagent_thread_environments",
    "terminal_visualization_instructions",
    "token_budget",
    "tui_dots",
    "use_agent_identity",
    "use_xaa",
    "utc_environment_date",
    "wake_on_agent_messages",
    "windows_sandbox_service",
];

#[cfg(test)]
mod tests {
    use super::{KNOWN_FEATURE_KEYS, feature_label};
    use std::collections::HashSet;

    #[test]
    fn known_feature_keys_are_unique_and_exclude_deprecated_or_removed() {
        assert_eq!(KNOWN_FEATURE_KEYS.len(), 198);
        let unique: HashSet<&str> = KNOWN_FEATURE_KEYS.iter().copied().collect();
        assert_eq!(unique.len(), KNOWN_FEATURE_KEYS.len());
        assert!(KNOWN_FEATURE_KEYS.contains(&"wake_on_agent_messages"));
        for removed in ["multi_agent", "sqlite", "web_search_cached", "js_repl"] {
            assert!(!unique.contains(removed), "不应包含 {removed}");
        }
    }

    #[test]
    fn feature_label_covers_experimental_and_stable_keys() {
        // §5.1（4 条）与 §5.2（86 条）全部有中文名；§5.3 的 wake_on_agent_messages 保留旧名。
        let labeled = KNOWN_FEATURE_KEYS
            .iter()
            .filter(|key| feature_label(key).is_some())
            .count();
        assert_eq!(labeled, 91);
        for key in [
            "login_shell_package_path",
            "network_proxy",
            "respect_system_proxy",
            "memories",
            "multi_agent_v2",
            "write_stdin_approval",
            "wake_on_agent_messages",
        ] {
            assert!(feature_label(key).is_some(), "key={key}");
        }
        assert_eq!(feature_label("other"), None);
    }
}
