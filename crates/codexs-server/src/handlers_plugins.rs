//! 写作风格插件流程（188 契约 §9）：canonical-app / installed / detail / enable / install / uninstall。
//!
//! 状态持久化在 `data/fake_plugins.json`（`state_store` 写前备份后原子写），默认未安装；
//! 其它 `plugin_id` / `app_id` 保持既有占位响应。

use std::path::Path;

use chrono::{SecondsFormat, Utc};
use codexs_core::config::CodexsConfig;
use serde_json::{Value, json};

use crate::handlers::{is_write_method, percent_decode, py_truthy};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};
use crate::state_store::{self, LoadIssue};

/// 写作风格插件对应的 canonical app。
pub const PLUGIN_APP: &str = "connector_openai_write_like_me";
/// 写作风格插件 id。
pub const PLUGIN_ID: &str = "plugin_connector_1p_write_like_me";
/// 写作风格插件名。
pub const PLUGIN_NAME: &str = "write_like_me";
/// 远端市场名（客户端常量；响应里不出现，保留供契约对齐）。
#[allow(dead_code)]
pub const PLUGIN_MARKETPLACE: &str = "openai-curated-remote";
/// 插件状态文件名（位于 `data.dir` 下）。
pub const PLUGINS_FILE: &str = "fake_plugins.json";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct PluginState {
    installed: bool,
    enabled: bool,
    installed_at: Option<String>,
}

fn load_state(path: &Path) -> (PluginState, Option<LoadIssue>) {
    let (stored, issue) = state_store::load_json_object(path);
    let Some(stored) = stored else {
        return (PluginState::default(), issue);
    };
    let mut issue = issue;
    state_store::flag_unknown_keys(
        &mut issue,
        &stored,
        &["installed", "enabled", "installed_at"],
        "顶层",
    );
    state_store::flag_wrong_type(
        &mut issue,
        &stored,
        "installed_at",
        |value: &Value| value.is_string() || value.is_null(),
        "字符串或 null",
    );
    let flag = |key: &str| stored.get(key).map(py_truthy).unwrap_or(false);
    let installed_at = stored
        .get("installed_at")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let state = PluginState {
        installed: flag("installed"),
        enabled: flag("enabled"),
        installed_at,
    };
    (state, issue)
}

fn save_state(
    cfg: &CodexsConfig,
    path: &Path,
    state: &PluginState,
    issue: Option<&LoadIssue>,
) -> Result<(), HandlerError> {
    let doc = json!({
        "installed": state.installed,
        "enabled": state.enabled,
        "installed_at": state.installed_at,
    });
    state_store::write_json(cfg, path, &doc, issue).map(|_| ())
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 附录 §9.3/§9.4 的 raw 对象；仅已安装时带 `enabled` 与 `installed_at`。
fn plugin_raw(state: &PluginState) -> Value {
    let mut raw = json!({
        "id": PLUGIN_ID,
        "name": PLUGIN_NAME,
        "canonical_app_id": PLUGIN_APP,
        "status": "ENABLED",
        "disabled_reason": null,
        "installation_policy": "AVAILABLE",
        "disabled_skill_names": [],
        "release": {
            "display_name": "Reference my writing style",
            "description": "",
            "version": "1.0.0",
            "keywords": [],
            "app_ids": [],
            "app_templates": [],
            "skills": [],
            "mcp_servers": [],
            "requires_local_executor": false,
            "interface": {
                "display_name": "Reference my writing style",
                "short_description": "",
                "long_description": "",
                "developer_name": "OpenAI",
                "category": null,
                "capabilities": [],
                "logo_url": null,
                "logo_url_dark": null,
                "composer_icon_url": null,
                "composer_icon_dark_url": null,
                "privacy_policy_url": null,
                "terms_of_service_url": null,
                "website_url": null,
                "screenshot_urls": [],
            },
        },
    });
    if state.installed
        && let Some(obj) = raw.as_object_mut()
    {
        obj.insert("enabled".to_string(), Value::Bool(state.enabled));
        if let Some(installed_at) = &state.installed_at {
            obj.insert(
                "installed_at".to_string(),
                Value::String(installed_at.clone()),
            );
        }
    }
    raw
}

fn last_segment(path: &str) -> String {
    percent_decode(path.rsplit('/').next().unwrap_or(""))
}

fn plugin_id_before_action(path: &str) -> String {
    percent_decode(path.rsplit('/').nth(1).unwrap_or(""))
}

/// `GET /backend-api/ps/plugins/canonical-app/{app_id}`：写作风格 app 返回顶层 `plugin_id` + raw。
pub fn plugin_canonical_app(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let app_id = last_segment(ctx.path);
    if app_id == PLUGIN_APP {
        let (state, _issue) = load_state(&ctx.config.data.dir.join(PLUGINS_FILE));
        return HandlerResponse::json(&json!({
            "plugin_id": PLUGIN_ID,
            "plugin": plugin_raw(&state),
        }));
    }
    HandlerResponse::json(&json!({
        "plugin": {
            "id": "plugin_local",
            "canonical_app_id": app_id,
            "status": "ENABLED",
            "enabled": true,
            "disabled_reason": null,
            "installation_policy": "INSTALLED_BY_DEFAULT",
            "connector_id": null,
            "release": {"display_name": "Local Plugin", "requires_local_executor": false},
        },
    }))
}

/// `GET /backend-api/ps/plugins/installed`：已安装时返回 `[raw]`，否则空列表。
pub fn plugins_installed(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let (state, _issue) = load_state(&ctx.config.data.dir.join(PLUGINS_FILE));
    let plugins = if state.installed {
        vec![plugin_raw(&state)]
    } else {
        Vec::new()
    };
    HandlerResponse::json(&json!({
        "plugins": plugins,
        "pagination": {"next_page_token": null},
    }))
}

/// `GET /backend-api/ps/plugins/{plugin_id}`：写作风格插件返回顶层 raw；其它 id 保持旧占位。
pub fn plugin_detail(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let plugin_id = last_segment(ctx.path);
    if plugin_id == PLUGIN_ID {
        let (state, _issue) = load_state(&ctx.config.data.dir.join(PLUGINS_FILE));
        return HandlerResponse::json(&plugin_raw(&state));
    }
    let plugin_id = if plugin_id.is_empty() {
        "plugin_local".to_string()
    } else {
        plugin_id
    };
    HandlerResponse::json(&json!({
        "plugin": {
            "id": plugin_id,
            "canonical_app_id": null,
            "status": "ENABLED",
            "enabled": true,
            "disabled_reason": null,
            "installation_policy": "INSTALLED_BY_DEFAULT",
            "disabled_skill_names": [],
            "release": {
                "display_name": "Local Plugin",
                "keywords": [],
                "interface": {
                    "display_name": "Local Plugin",
                    "short_description": "",
                    "developer_name": "",
                    "category": null,
                    "capabilities": [],
                },
                "skills": [],
                "requires_local_executor": false,
                "app_templates": [],
            },
        },
    }))
}

/// `POST /backend-api/ps/plugins/{plugin_id}/enable`：置 `enabled=true`，返回 `{}`。
pub fn plugin_enable(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if plugin_id_before_action(ctx.path) == PLUGIN_ID && is_write_method(ctx.method) {
        let path = ctx.config.data.dir.join(PLUGINS_FILE);
        let (mut state, issue) = load_state(&path);
        state.enabled = true;
        save_state(ctx.config, &path, &state, issue.as_ref())?;
    }
    Ok(HandlerResponse::json(&json!({})))
}

/// `POST /backend-api/ps/plugins/{plugin_id}/install`：置已安装/启用并写 `installed_at`。
pub fn plugin_install(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if plugin_id_before_action(ctx.path) != PLUGIN_ID {
        return Ok(HandlerResponse::json(&json!({})));
    }
    if is_write_method(ctx.method) {
        let path = ctx.config.data.dir.join(PLUGINS_FILE);
        let (mut state, issue) = load_state(&path);
        state.installed = true;
        state.enabled = true;
        state.installed_at = Some(now_iso());
        save_state(ctx.config, &path, &state, issue.as_ref())?;
    }
    Ok(HandlerResponse::json(&json!({"app_ids_needing_auth": []})))
}

/// `POST /backend-api/ps/plugins/{plugin_id}/uninstall`：置未安装/停用并清空 `installed_at`。
pub fn plugin_uninstall(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    if plugin_id_before_action(ctx.path) == PLUGIN_ID && is_write_method(ctx.method) {
        let path = ctx.config.data.dir.join(PLUGINS_FILE);
        let (mut state, issue) = load_state(&path);
        state.installed = false;
        state.enabled = false;
        state.installed_at = None;
        save_state(ctx.config, &path, &state, issue.as_ref())?;
    }
    Ok(HandlerResponse::json(&json!({})))
}
