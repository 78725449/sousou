//! 主体设置面：群组设置改写、认领与快速处置。
//! 从 peers.rs 拆出，仅在本模块内可见（`pub(super)`），
//! 对外路径仍由 `console::peers` 与 `console::*` 转出。

use super::peers::group_settings_for_peer;
use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

#[derive(Deserialize)]
pub(super) struct PeerSettingsReq {
    pub allow_public_index: Option<bool>,
    pub safe_mode: Option<bool>,
    pub trigger_mode: Option<String>,
    pub auto_delete_secs: Option<u32>,
    pub search_enabled: Option<bool>,
    pub search_max_units: Option<u32>,
    pub search_rate_per_user_min: Option<u32>,
    pub search_rate_per_chat_min: Option<u32>,
    pub admin_exempt: Option<bool>,
}

pub(super) async fn admin_update_peer_settings(
    State(st): State<AdminState>,
    Path(chat_id): Path<i64>,
    Json(body): Json<PeerSettingsReq>,
) -> ApiResult {
    let Some(mut gs) = group_settings_for_peer(st.engine.storage.as_ref(), chat_id).await else {
        return Err(ApiError::bad_request(
            "该频道/群组尚未由机器人接管，无法修改设置",
        ));
    };
    let before = json!({
        "allow_public_index": gs.allow_public_index,
        "safe_mode": gs.safe_mode,
        "trigger_mode": gs.trigger_mode,
        "auto_delete_secs": gs.auto_delete_secs,
        "search_enabled": gs.search_enabled,
        "search_max_units": gs.search_max_units,
        "search_rate_per_user_min": gs.search_rate_per_user_min,
        "search_rate_per_chat_min": gs.search_rate_per_chat_min,
        "admin_exempt": gs.admin_exempt,
    });
    if let Some(v) = body.allow_public_index {
        gs.allow_public_index = v;
    }
    if let Some(v) = body.safe_mode {
        gs.safe_mode = v;
    }
    if let Some(mode) = body.trigger_mode {
        let mode = mode.trim().to_ascii_lowercase();
        if mode != "all" && mode != "prefix" && mode != "off" {
            return Err(ApiError::bad_request("trigger_mode 只能是 all/prefix/off"));
        }
        gs.trigger_mode = mode;
    }
    if let Some(secs) = body.auto_delete_secs {
        if secs > 86_400 {
            return Err(ApiError::bad_request("自动删除时长不能超过 24 小时"));
        }
        gs.auto_delete_secs = secs;
    }
    if let Some(v) = body.search_enabled {
        gs.search_enabled = v;
    }
    if let Some(units) = body.search_max_units {
        if units > 200 {
            return Err(ApiError::bad_request("关键词长度上限不能超过 200 单位"));
        }
        gs.search_max_units = units;
    }
    if let Some(n) = body.search_rate_per_user_min {
        if n > 10_000 {
            return Err(ApiError::bad_request("每人搜索限速超出允许范围"));
        }
        gs.search_rate_per_user_min = n;
    }
    if let Some(n) = body.search_rate_per_chat_min {
        if n > 10_000 {
            return Err(ApiError::bad_request("每群搜索限速超出允许范围"));
        }
        gs.search_rate_per_chat_min = n;
    }
    if let Some(v) = body.admin_exempt {
        gs.admin_exempt = v;
    }
    st.engine.storage.upsert_group_settings(&gs).await?;
    audit(
        &st,
        "peer.settings.update",
        &format!("peer:{chat_id}"),
        json!({ "before": before, "after": {
            "allow_public_index": gs.allow_public_index,
            "safe_mode": gs.safe_mode,
            "trigger_mode": gs.trigger_mode,
            "auto_delete_secs": gs.auto_delete_secs,
            "search_enabled": gs.search_enabled,
            "search_max_units": gs.search_max_units,
            "search_rate_per_user_min": gs.search_rate_per_user_min,
            "search_rate_per_chat_min": gs.search_rate_per_chat_min,
            "admin_exempt": gs.admin_exempt,
        }}),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn admin_claim_peer(State(st): State<AdminState>, Path(chat_id): Path<i64>) -> ApiResult {
    if group_settings_for_peer(st.engine.storage.as_ref(), chat_id).await.is_some() {
        return Err(ApiError::bad_request("该频道/群组已被接管"));
    }
    let Some(peer) = st.engine.storage.get_peer(chat_id).await? else {
        return Err(ApiError::not_found("频道/群组不存在"));
    };
    // 认领：F（已采集待认领）/G → E，开始 30 天新秀扶持；E/D 保持原档。
    if matches!(peer.tier.as_str(), "F" | "G") {
        let _ = st
            .engine
            .storage
            .set_peer_tier(peer.id, "E", Some(Utc::now()))
            .await;
    }
    let settings = GroupSettings {
        chat_id,
        chat_title: peer.title.clone(),
        chat_username: peer.username.clone(),
        owner_tg_uid: 0,
        chat_type: peer.peer_type.clone(),
        trigger_mode: "off".to_string(),
        auto_delete_secs: 0,
        allow_public_index: false,
        safe_mode: false,
        search_enabled: true,
        search_max_units: 20,
        search_rate_per_user_min: 30,
        search_rate_per_chat_min: 20,
        admin_exempt: true,
        welcome_config: None,
        captcha_enabled: false,
        shield_words: Vec::new(),
        timed_ads: None,
        menu_config: None,
        capabilities: serde_json::json!({}),
        bot_is_admin: false,
        bot_permissions: serde_json::json!({}),
        collector_state: "inactive".to_string(),
        collector_verified_at: None,
        self_promo_enabled: false,
        created_at: None,
        updated_at: None,
    };
    st.engine.storage.upsert_group_settings(&settings).await?;
    audit(
        &st,
        "peer.claim",
        &format!("peer:{chat_id}"),
        json!({ "title": peer.title, "username": peer.username }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}


pub(super) async fn admin_quick_peer(
    State(st): State<AdminState>,
    Path(peer_id): Path<i64>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut changed: Vec<String> = Vec::new();
    if let Some(status) = body.get("status").and_then(Value::as_str) {
        let status = status.trim();
        let status = match status {
            "active" | "indexed" => PEER_STATUS_INDEXED,
            "pending" | "dead" | "blacklisted" | "hidden" => PEER_STATUS_HIDDEN,
            _ => return Err(ApiError::bad_request("status 只能是 indexed 或 hidden")),
        };
        // 主体索引开关与单条索引开关分离：只切换主体曝光与检索面，不改写单条 status。
        st.engine.set_peer_visibility(peer_id, status).await?;
        changed.push(format!("status={status}"));
    }
    if let Some(doc_id) = body.get("doc_id").and_then(Value::as_str) {
        let doc_id = doc_id.trim();
        let status = body.get("doc_status").and_then(Value::as_str).unwrap_or("");
        let status = match status {
            "indexed" | "active" => PEER_STATUS_INDEXED,
            "hidden" => PEER_STATUS_HIDDEN,
            _ => return Err(ApiError::bad_request("doc_status 只能是 indexed 或 hidden")),
        };
        st.engine.storage.set_document_status(doc_id, status).await?;
        // 索引开关 = 是否进全文/向量索引：关 → 从索引移除；开 → 按 DB 行重建索引。
        match status {
            PEER_STATUS_HIDDEN => {
                let ids = vec![doc_id.to_string()];
                let _ = st.engine.lexical.remove_documents(&ids).await;
                let _ = st.engine.vector.remove_documents(&ids).await;
            }
            PEER_STATUS_INDEXED => {
                if let Some(doc) = st.engine.storage.get_document(doc_id).await? {
                    let policy = IndexPolicy::for_document(&doc);
                    if policy.lexical {
                        let _ = st.engine.lexical.upsert_document(&doc).await;
                    }
                    if policy.vector {
                        let _ = st.engine.embed_and_upsert_public(&[doc]).await;
                    }
                }
            }
            _ => {}
        }
        changed.push(format!("doc={doc_id}:{status}"));
    }
    if let Some(v) = body.get("category_id") {
        let category = if v.is_null() { None } else { v.as_i64() };
        st.engine.storage.set_peer_category(peer_id, category).await?;
        changed.push(format!("category={category:?}"));
    }
    if let Some(is_nsfw) = body.get("is_nsfw").and_then(Value::as_bool) {
        st.engine.storage.set_peer_nsfw(peer_id, is_nsfw).await?;
        changed.push(format!("nsfw={is_nsfw}"));
    }
    if let Some(peer_type) = body.get("peer_type").and_then(Value::as_str) {
        let peer_type = peer_type.trim();
        if peer_type != "channel" && peer_type != "group" {
            return Err(ApiError::bad_request("peer_type 只能是 channel 或 group"));
        }
        st.engine.storage.set_peer_type(peer_id, peer_type).await?;
        changed.push(format!("type={peer_type}"));
    }
    if let Some(v) = body.get("hot_category_id") {
        let category = if v.is_null() { None } else { v.as_i64() };
        st.engine
            .storage
            .set_peer_hot_category(peer_id, category)
            .await?;
        changed.push(format!("hot_category={category:?}"));
    }
    if let Some(promo) = body.get("self_promo").and_then(Value::as_bool) {
        let gs = group_settings_for_peer(st.engine.storage.as_ref(), peer_id).await;
        let mut gs = match gs {
            Some(g) => g,
            None => {
                let Some(peer) = st.engine.storage.get_peer(peer_id).await? else {
                    return Err(ApiError::not_found("频道/群组不存在"));
                };
                GroupSettings {
                    chat_id: peer_id,
                    chat_title: peer.title.clone(),
                    chat_username: peer.username.clone(),
                    owner_tg_uid: 0,
                    chat_type: peer.peer_type.clone(),
                    trigger_mode: "off".to_string(),
                    auto_delete_secs: 0,
                    allow_public_index: false,
                    safe_mode: false,
                    search_enabled: true,
                    search_max_units: 20,
                    search_rate_per_user_min: 30,
                    search_rate_per_chat_min: 20,
                    admin_exempt: true,
                    welcome_config: None,
                    captcha_enabled: false,
                    shield_words: Vec::new(),
                    timed_ads: None,
                    menu_config: None,
                    capabilities: serde_json::json!({}),
                    bot_is_admin: false,
                    bot_permissions: serde_json::json!({}),
                    collector_state: "inactive".to_string(),
                    collector_verified_at: None,
                    self_promo_enabled: false,
                    created_at: None,
                    updated_at: None,
                }
            }
        };
        gs.self_promo_enabled = promo;
        st.engine.storage.upsert_group_settings(&gs).await?;
        changed.push(format!("self_promo={promo}"));
    }
    audit(
        &st,
        "peer.quick",
        &format!("peer:{peer_id}"),
        json!({ "changes": changed }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "changes": changed })))
}
