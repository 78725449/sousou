//! 后台菜单编排模块：菜单树、预览、根节点与条目 CRUD。
//! 从 console.rs 按菜单用例纵切，公开菜单读取仍由父模块导出。

use super::{audit, default_true, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// P3: menu orchestration + rankings
// ----------------------------------------------------------------------------

pub(super) async fn list_menu_items_admin(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "menu_items": st.engine.storage.list_menu_items().await? })))
}

pub(super) async fn preview_menu_admin(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_else(|| "sousou_bot".to_string());
    let public_base_url = st.config.public_base_url.clone();
    // 可选：预览真实用户上下文（默认 uid=0 的匿名管理员）。
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let display_name = q
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".to_string());
    if let Some(cap) = q.get("capability").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let args = q.get("args").map(String::as_str).unwrap_or("");
        return match sousou_bot::handlers::preview_capability(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
            cap,
            args,
        )
        .await
        {
            Some(page) => Ok(Json(json!(page))),
            None => Err(ApiError::not_found(format!("capability {cap}"))),
        };
    }
    if let Some(node_id) = q.get("node_id").and_then(|v| v.parse::<i64>().ok()) {
        match sousou_bot::handlers::preview_menu_node(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
            node_id,
        )
        .await
        {
            Some(page) => Ok(Json(json!(page))),
            None => Err(ApiError::not_found(format!("menu node {node_id}"))),
        }
    } else {
        let root = sousou_bot::handlers::preview_menu_root(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
        )
        .await;
        Ok(Json(json!(root)))
    }
}

pub(super) async fn get_menu_root_admin(State(st): State<AdminState>) -> ApiResult {
    let text = st
        .engine
        .storage
        .get_setting("bot_menu_root_text")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let hint = st
        .engine
        .storage
        .get_setting("bot_menu_start_hint")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    Ok(Json(json!({ "text": text, "hint": hint })))
}

#[derive(Deserialize)]
pub(super) struct MenuRootReq {
    #[serde(default)]
    text: String,
    #[serde(default)]
    hint: Option<String>,
}

pub(super) async fn set_menu_root_admin(State(st): State<AdminState>, Json(body): Json<MenuRootReq>) -> ApiResult {
    let text = body.text.trim().to_string();
    if !text.is_empty() {
        sousou_bot::body_vars::validate_template(&text, "root")
            .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
    }
    st.engine
        .storage
        .put_setting("bot_menu_root_text", &json!(text))
        .await?;
    let hint = body.hint.map(|s| s.trim().to_string());
    if let Some(h) = &hint {
        if !h.is_empty() {
            sousou_bot::body_vars::validate_template(h, "start_hint")
                .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
        }
        st.engine
            .storage
            .put_setting("bot_menu_start_hint", &json!(h))
            .await?;
    }
    let saved_hint = st
        .engine
        .storage
        .get_setting("bot_menu_start_hint")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    audit(&st, "menu.root.update", "menu_root", json!({})).await;
    Ok(Json(json!({ "text": text, "hint": saved_hint })))
}

fn menu_template_key<'a>(kind: &str, payload: &'a serde_json::Value) -> Option<&'a str> {
    match kind {
        "submenu" => Some("submenu"),
        "builtin" => {
            let page = payload.get("page").and_then(|v| v.as_str())?;
            Some(if page == "earn_invite" { "me_invite" } else { page })
        }
        "hot_keywords" => Some("hot_keywords"),
        "category_list" => Some("category_list"),
        "ranking_index" => Some("ranking_index"),
        "ranking_board" => Some("ranking_board"),
        "page" => Some("help"),
        "action" => match payload.get("action").and_then(|v| v.as_str()) {
            Some("me") => Some("me_overview"),
            Some("earn") => Some("earn"),
            Some("group_manage") => Some("me_assets_group"),
            Some("channel_manage") => Some("me_assets_channel"),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Deserialize)]
pub(super) struct MenuItemReq {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    slot: i32,
    #[serde(default)]
    sort: i32,
    label: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    body_text: String,
    kind: String,
    #[serde(default)]
    payload: Option<serde_json::Value>,
    #[serde(default)]
    visibility: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_menu_item_admin(State(st): State<AdminState>, Json(body): Json<MenuItemReq>) -> ApiResult {
    if body.label.trim().is_empty() || body.kind.trim().is_empty() {
        return Err(ApiError::bad_request("label and kind are required"));
    }
    let kind = body.kind.trim();
    match kind {
        "hot_keywords"
        | "category_list"
        | "ranking_index"
        | "ranking_board"
        | "page"
        | "action"
        | "submenu"
        | "builtin"
        | "url"
        | "webapp"
        | "capability" => {}
        other => return Err(ApiError::bad_request(format!("unsupported menu kind: {other}"))),
    }
    let payload = body.payload.unwrap_or_else(|| json!({}));
    if let Some(mode) = payload.get("mode").and_then(|v| v.as_str()) {
        if !matches!(mode, "inline" | "new_message") {
            return Err(ApiError::bad_request("payload.mode must be inline or new_message"));
        }
    }
    match kind {
        "ranking_board" => {
            let board = payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            if !matches!(board, "newcomer" | "channel" | "group" | "video") {
                return Err(ApiError::bad_request(
                    "ranking_board payload.board must be newcomer|channel|group|video",
                ));
            }
        }
        "action" => {
            let action = payload.get("action").and_then(|v| v.as_str()).unwrap_or("");
            if !matches!(
                action,
                "me" | "earn" | "group_manage" | "channel_manage" | "add_to_group" | "add_to_channel"
            ) {
                return Err(ApiError::bad_request(
                    "action payload.action must be me|earn|group_manage|channel_manage|add_to_group|add_to_channel",
                ));
            }
        }
        "builtin" => {
            let page = payload.get("page").and_then(|v| v.as_str()).unwrap_or("");
            if sousou_bot::pages::builtin_page_spec(page).is_none() {
                return Err(ApiError::bad_request(format!("unsupported builtin page: {page}")));
            }
        }
        "url" | "webapp" => {
            let url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if !url.starts_with("https://") {
                return Err(ApiError::bad_request("url/webapp payload.url must start with https://"));
            }
        }
        "capability" => {
            let cap_id = payload.get("capability").and_then(|v| v.as_str()).unwrap_or("");
            // 已登记能力均可挂载：Ready 走真实实现，Planned 由统一 planned_page 渲染“筹备中”。
            if sousou_bot::capabilities::find(cap_id).is_none() {
                return Err(ApiError::bad_request(format!("unknown capability: {cap_id}")));
            }
            if let Some(args) = payload.get("args").and_then(|v| v.as_str()) {
                if args.len() > 32 || args.chars().any(|c| c.is_control() || c == ':') {
                    return Err(ApiError::bad_request(
                        "capability payload.args must be <= 32 chars without control chars or ':'",
                    ));
                }
            }
        }
        _ => {}
    }
    let body_text_trimmed = body.body_text.trim();
    if !body_text_trimmed.is_empty() {
        let tpl_key = menu_template_key(kind, &payload).unwrap_or("");
        sousou_bot::body_vars::validate_template(body_text_trimmed, tpl_key)
            .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
    }

    let visibility = match body.visibility.trim() {
        "" | "all" => "all".to_string(),
        "private" => "private".to_string(),
        other => return Err(ApiError::bad_request(format!("unsupported visibility: {other}"))),
    };

    // Validate parent link & prevent cycles.
    let all_items = st.engine.storage.list_menu_items().await?;
    if let Some(pid) = body.parent_id {
        if body.id > 0 && pid == body.id {
            return Err(ApiError::bad_request("menu item cannot be its own parent"));
        }
        if !all_items.iter().any(|m| m.id == pid) {
            return Err(ApiError::bad_request(format!("parent menu item {pid} not found")));
        }
        if body.id > 0 {
            let mut cursor = Some(pid);
            let mut guard = 0;
            while let Some(cid) = cursor {
                if cid == body.id {
                    return Err(ApiError::bad_request("menu parent cycle detected"));
                }
                cursor = all_items.iter().find(|m| m.id == cid).and_then(|m| m.parent_id);
                guard += 1;
                if guard > 64 {
                    return Err(ApiError::bad_request("menu tree is too deep"));
                }
            }
        }
    }

    // 菜单契约：同一父节点下同一 slot 最多 5 个按钮（与后台编排器一致）。
    if body.slot >= 0 {
        let row_count = all_items
            .iter()
            .filter(|m| m.parent_id == body.parent_id && m.slot == body.slot && m.id != body.id)
            .count();
        if row_count >= 5 {
            return Err(ApiError::bad_request("menu row already has 5 buttons (max 5 per row)"));
        }
    }

    let saved = st
        .engine
        .storage
        .upsert_menu_item(&MenuItem {
            id: body.id,
            parent_id: body.parent_id,
            slot: body.slot,
            sort: body.sort,
            label: body.label.trim().to_string(),
            icon: body.icon.trim().to_string(),
            body_text: body.body_text.trim().to_string(),
            kind: kind.to_string(),
            payload,
            visibility,
            enabled: body.enabled,
        })
        .await?;
    audit(&st, "menu.item.upsert", &format!("menu_item:{}", saved.id), json!({ "label": saved.label })).await;
    Ok(Json(json!({ "menu_item": saved })))
}

pub(super) async fn delete_menu_item_admin(State(st): State<AdminState>, Path(id): Path<i64>) -> ApiResult {
    if !st.engine.storage.delete_menu_item(id).await? {
        return Err(ApiError::not_found(format!("menu item {id}")));
    }
    audit(&st, "menu.item.delete", &format!("menu_item:{id}"), json!({})).await;
    Ok(Json(json!({ "deleted": true })))
}
