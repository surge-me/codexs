//! 设置面 P0 批次镜像（对应 TASK-199）：记忆、连接器、可信联系人与小端点。
//!
//! 固定形状端点走 `config/responses/*.json` 静态响应；带 `{id}` 或读 body 的端点由本模块动态处理，
//! 形状与旧 `local_backend.py` 对应分支一致（见 `TASK-2026-12-25-200`）。

use serde_json::{Map, Value, json};

use crate::handlers::{is_put_post_patch, method_is, parse_json_body_checked, percent_decode};
use crate::state::{HandlerCtx, HandlerError, HandlerResponse};

fn path_only(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn last_segment(path: &str) -> String {
    percent_decode(path_only(path).rsplit('/').next().unwrap_or(""))
}

fn parse_object_body(body: &[u8]) -> Result<Map<String, Value>, HandlerError> {
    match parse_json_body_checked(body)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

fn trusted_contact_id(path: &str) -> Option<String> {
    let path = path_only(path);
    let rest = path
        .strip_prefix("/backend-api/trusted_contact/")
        .or_else(|| path.strip_prefix("/trusted_contact/"))?;
    let id = rest.split('/').next().unwrap_or("");
    if id.is_empty() {
        None
    } else {
        Some(percent_decode(id))
    }
}

/// `GET/DELETE /backend-api/memories/{memory_id}` 与 `/memories/{memory_id}/status`。
pub fn memories_item(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let rest = path
        .strip_prefix("/backend-api/memories/")
        .or_else(|| path.strip_prefix("/memories/"))
        .unwrap_or("");
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() == 2 && parts[1] == "status" {
        // 旧 local_backend.py L1618-1619 对 `/status` 不判方法，任意方法回 `{"success":true}`（TASK-212 低-4）。
        return HandlerResponse::json(&json!({"success": true}));
    }
    if parts.len() > 1 {
        return HandlerResponse::json(&json!({}));
    }
    let memory_id = if let Some(part) = parts.first() {
        percent_decode(part)
    } else {
        last_segment(path)
    };
    if method_is(ctx.method, "DELETE") {
        return HandlerResponse::json(&json!({"success": true}));
    }
    HandlerResponse::json(&json!({
        "id": memory_id,
        "content": "",
        "status": "saved",
        "created_at": "",
        "updated_at": "",
    }))
}

/// `GET/POST/PUT/PATCH/DELETE /backend-api/trusted_contact[/{id}]`：读 body 生成待确认联系人对象。
pub fn trusted_contact(ctx: &HandlerCtx<'_>) -> Result<HandlerResponse, HandlerError> {
    let contact_id = trusted_contact_id(ctx.path);
    if contact_id.is_some() && method_is(ctx.method, "DELETE") {
        return Ok(HandlerResponse::json(&json!({"success": true})));
    }
    if !is_put_post_patch(ctx.method) {
        return Ok(HandlerResponse::json(&json!({"contacts": []})));
    }
    let parsed = parse_object_body(ctx.body)?;
    let name = parsed.get("name").and_then(Value::as_str).unwrap_or("");
    let email = parsed.get("email").and_then(Value::as_str).unwrap_or("");
    let trusted_contact_id = contact_id.unwrap_or_else(|| "tc_local_1".to_string());
    Ok(HandlerResponse::json(&json!({
        "trusted_contact_id": trusted_contact_id,
        "status": "pending",
        "name": name,
        "email": email,
        "phone_number": parsed.get("phone_number").cloned().unwrap_or(Value::Null),
        "relationship": parsed.get("relationship").cloned().unwrap_or(Value::Null),
    })))
}

/// `GET /backend-api/ps/v2/connectors/{connector_id}/auth_methods`。
pub fn ps_v2_connector_auth_methods() -> HandlerResponse {
    HandlerResponse::json(&json!({"auth_methods": []}))
}

/// `GET /backend-api/aip/connectors/{connector_id}`：返回连接器对象；`links` 由具体路由处理。
pub fn aip_connector_detail(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let connector_id = last_segment(ctx.path);
    if connector_id == "links" {
        return HandlerResponse::json(&json!({}));
    }
    HandlerResponse::json(&json!({
        "id": connector_id,
        "name": connector_id,
        "description": "",
        "connector_type": "SERVICE",
        "service": "",
        "status": "ACTIVE",
        "base_url": null,
        "logo_url": null,
        "owners": [],
        "actions": [],
        "supported_auth": [],
        "mcp_events": [],
        "is_enabled": true,
        "visibility": "LISTED",
    }))
}

/// `GET /backend-api/aip/connectors/{connector_id}/link` 与 `/aip/connectors/links/{id}`。
pub fn aip_connector_link(ctx: &HandlerCtx<'_>) -> HandlerResponse {
    let path = path_only(ctx.path);
    let is_links_item = path.starts_with("/backend-api/aip/connectors/links/")
        || path.starts_with("/aip/connectors/links/");
    if is_links_item
        && !path.ends_with("/link")
        && !path.ends_with("/tos")
        && ["PATCH", "POST", "DELETE"]
            .iter()
            .any(|method| method_is(ctx.method, method))
    {
        return HandlerResponse::json(&json!({"success": true}));
    }
    HandlerResponse::json(&json!({"link": null}))
}

/// `GET /backend-api/aip/connectors/{connector_id}/tos`。
pub fn aip_connector_tos() -> HandlerResponse {
    HandlerResponse::json(&json!({}))
}
