//! 频道 / 群组主体管理：运营列表、设置、认领与快速处置。
//! 从 console.rs 按主体管理用例纵切，路由继续由 console::console_routes 挂载。

use super::{
    audit, channel_names_map, doc_kinds_for_collection, peer_lifecycle_status, profile_json,
    user_profiles_map, ApiError, ApiResult,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// Peers (频道/群组 运营列表 + 设置)
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct PeersQuery {
    kind: Option<String>,
    status: Option<String>,
    q: Option<String>,
    channel: Option<String>,
    source: Option<String>,
    content: Option<String>,
    tier: Option<String>,
    category: Option<String>,
    nsfw: Option<String>,
    blacklist: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

pub(super) async fn admin_list_peers(
    State(st): State<AdminState>,
    Query(q): Query<PeersQuery>,
) -> ApiResult {
    let kind = q.kind.as_deref().unwrap_or("all").trim().to_ascii_lowercase();
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let content_filter = q
        .content
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let tier_filter = q
        .tier
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_uppercase)
        .filter(|v| !v.is_empty() && v != "ALL");
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0);
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let needle_norm = needle.map(|n| n.trim_start_matches('@').to_ascii_lowercase());
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);
    let nsfw_filter = q
        .nsfw
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_string();
    let blacklist_filter = q
        .blacklist
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_string();

    // P0：一次取足再在内存里按生命周期/关键字过滤/分页；数据量上来后下推到 SQL。
    let peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await?;
    let settings: std::collections::HashMap<i64, GroupSettings> = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|g| (g.chat_id, g))
        .collect();

    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();
    let category_map: std::collections::HashMap<i64, &HotCategory> =
        hot_categories.iter().map(|c| (c.id, c)).collect();
    let reviews = st
        .engine
        .storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, AdmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    let doc_kinds_by_peer: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
        if content_filter.is_some() {
            let mut map: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
                std::collections::HashMap::new();
            let all_kinds = doc_kinds_for_collection("all");
            if let Ok(docs) = st
                .engine
                .storage
                .list_documents_admin(&all_kinds, 2000, 0)
                .await
            {
                for d in docs {
                    let ck = match d.doc_kind {
                        DocKind::Audio => "music".to_string(),
                        DocKind::Post | DocKind::Article => "message".to_string(),
                        other => other.as_str().to_string(),
                    };
                    map.entry(d.peer_id).or_default().insert(ck);
                }
            }
            map
        } else {
            std::collections::HashMap::new()
        };

    let channel_names = channel_names_map(&st).await;
        let peer_subject_ids: Vec<String> = peers.iter().map(|view| view.peer.id.to_string()).collect();
    let peer_annotations = st
        .engine
        .storage
        .list_annotations_for_subjects("peer", &peer_subject_ids)
        .await
        .unwrap_or_default();
    let mut rows: Vec<Value> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
    let mut total = 0usize;
    let mut channels = 0usize;
    let mut groups = 0usize;
    let mut managed = 0usize;
    let mut pending = 0usize;
    for view in peers {
        let hot_category_id = view.hot_category_id;
        let p = view.peer;
        total += 1;
        if p.peer_type == "channel" {
            channels += 1;
        } else if p.peer_type == "group" {
            groups += 1;
        }
        if !p.is_indexed() {
            pending += 1;
        }
        let gs = settings.get(&p.id);
        if gs.is_some() {
            managed += 1;
        }
        let review = reviews_by_chat.get(&p.id);
        let submitted_by = review
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| gs.map(|g| g.owner_tg_uid).filter(|uid| *uid > 0));
        let channel = review
            .map(|r| r.source_bot_username.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        if !channel.is_empty() {
            channels_set.insert(channel.clone());
        }
        if let Some(uid) = submitted_by {
            sources_set.insert(uid);
        }
        let lifecycle = peer_lifecycle_status(&p, review);
        if let Some(nd) = needle_norm.as_deref() {
            let hay = format!(
                "{} {} {} {} {}",
                p.title,
                p.username.clone().unwrap_or_default(),
                p.id,
                channel,
                submitted_by.map(|u| u.to_string()).unwrap_or_default(),
            )
            .to_ascii_lowercase();
            if !hay.contains(nd) {
                continue;
            }
        }
        if kind != "all" && p.peer_type != kind {
            continue;
        }
        if let Some(tf) = tier_filter.as_deref() {
            if p.tier.trim().to_ascii_uppercase() != tf {
                continue;
            }
        }
        if let Some(stf) = status_filter.as_deref() {
            if lifecycle != stf {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if channel.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if submitted_by != Some(uid) {
                continue;
            }
        }
        if let Some(cf) = content_filter.as_deref() {
            if !doc_kinds_by_peer
                .get(&p.id)
                .map(|kinds| kinds.contains(cf))
                .unwrap_or(false)
            {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let selected_name = cat
                .parse::<i64>()
                .ok()
                .and_then(|id| category_names.get(&id))
                .map(String::as_str);
            let ok = if cat == "none" {
                hot_category_id.is_none() && !p.is_nsfw
            } else {
                hot_category_id.map(|id| id.to_string() == cat).unwrap_or(false)
                    || (p.is_nsfw && selected_name == Some("成人内容"))
            };
            if !ok {
                continue;
            }
        }
        match nsfw_filter.as_str() {
            "normal" if p.is_nsfw => continue,
            "restricted" if !p.is_nsfw => continue,
            _ => {}
        }
        match blacklist_filter.as_str() {
            "yes" if p.is_indexed() => continue,
            "no" if !p.is_indexed() => continue,
            _ => {}
        }
        let mut categories: Vec<Value> = Vec::new();
        if let Some(cat) = hot_category_id.and_then(|id| category_map.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if p.is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }
        let marks = sousou_algo::badges_from_annotations(
            peer_annotations.get(&p.id.to_string()).map(Vec::as_slice).unwrap_or(&[])
        );
        let settings_json = match gs {
            Some(g) => json!({
                "managed": true,
                "owner_tg_uid": g.owner_tg_uid,
                "bot_is_admin": g.bot_is_admin,
                "allow_public_index": g.allow_public_index,
                "safe_mode": g.safe_mode,
                "trigger_mode": g.trigger_mode,
                "auto_delete_secs": g.auto_delete_secs,
                "search_enabled": g.search_enabled,
                "search_max_units": g.search_max_units,
                "search_rate_per_user_min": g.search_rate_per_user_min,
                "search_rate_per_chat_min": g.search_rate_per_chat_min,
                "admin_exempt": g.admin_exempt,
                "shield_words": g.shield_words.len(),
                "has_welcome": g.welcome_config.is_some(),
                "has_timed_ads": g.timed_ads.is_some(),
                "self_promo_enabled": g.self_promo_enabled,
            }),
            None => json!({ "managed": false }),
        };
        let channel_name = channel_names
            .get(&channel.trim().trim_start_matches('@').to_ascii_lowercase())
            .cloned()
            .unwrap_or_default();
        rows.push(json!({
            "id": p.id,
            "username": p.username,
            "title": p.title,
            "kind": p.peer_type,
            "status": p.status,
            "lifecycle_status": lifecycle,
            "member_count": p.member_count,
            "online_count": p.online_count,
            "quality_score": p.quality_score,
            "tgcred_score": p.tgcred_score,
            "tier": p.tier,
            "is_nsfw": p.is_nsfw,
            "impersonation_risk": p.impersonation_risk,
            "marks": marks,
            "doc_count": view.doc_count,
            "avg_views": p.avg_views,
            "hot_category_id": hot_category_id,
            "hot_category_name": hot_category_id.and_then(|id| category_names.get(&id).cloned()),
            "categories": categories,
            "channel": channel,
            "channel_name": channel_name,
            "submitted_by": submitted_by,
            "last_message_at": p.last_message_at,
            "updated_at": p.updated_at,
            "settings": settings_json,
        }));
    }

    // 来源用户展示资料（昵称 / @username）批量补齐。
    let profile_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.get("submitted_by").and_then(Value::as_i64))
        .filter(|u| *u > 0)
        .collect();
    let user_profiles = user_profiles_map(&st, &profile_ids).await;
    for r in rows.iter_mut() {
        let uid = r.get("submitted_by").and_then(Value::as_i64).filter(|u| *u > 0);
        let profile = uid.and_then(|u| user_profiles.get(&u)).map(profile_json);
        if let Some(obj) = r.as_object_mut() {
            obj.insert("source_profile".into(), profile.unwrap_or(Value::Null));
        }
    }
    let total_filtered = rows.len();
    let page: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();
    Ok(Json(json!({
        "rows": page,
        "total": total_filtered,
        "offset": offset,
        "limit": limit,
        "summary": {
            "total": total,
            "channel": channels,
            "group": groups,
            "managed": managed,
            "pending": pending,
        },
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji }))
            .collect::<Vec<_>>(),
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().map(|u| u.to_string()).collect::<Vec<_>>(),
    })))
}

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


/// 以主体（TgPeer.id）解析对应的 Bot 群设置：公开用户名是规范 join key，
/// 找不到时再退回按会话 ID 直查（兼容尚无用户名的历史行）。
pub(super) async fn group_settings_for_peer(
    storage: &dyn sousou_core::StorageRepository,
    peer_id: i64,
) -> Option<GroupSettings> {
    if let Some(peer) = storage.get_peer(peer_id).await.ok().flatten() {
        if let Some(uname) = peer.username.as_deref() {
            if let Some(gs) = storage
                .find_group_settings_by_username(uname)
                .await
                .ok()
                .flatten()
            {
                return Some(gs);
            }
        }
    }
    storage.get_group_settings(peer_id).await.ok().flatten()
}

pub(super) fn submission_capabilities(gs: Option<&GroupSettings>) -> Vec<Value> {
    let flag = |key: &str, label: &str, on: bool| json!({ "key": key, "label": label, "on": on });
    match gs {
        Some(g) => {
            let cap = |key: &str| g.capabilities.get(key).and_then(Value::as_bool);
            vec![
                flag("group_search", "群内搜索", cap("group_search").unwrap_or(g.search_enabled && g.trigger_mode != "off")),
                flag("self_promo", "自荐", cap("self_promo").unwrap_or(g.self_promo_enabled)),
                flag("timed_ads", "定时广告", g.timed_ads.is_some()),
                flag("welcome", "欢迎语", g.welcome_config.is_some()),
                flag("captcha", "入群验证", g.captcha_enabled),
                flag("ad_top", "置顶广告", cap("ad_top").unwrap_or(false)),
                flag("cross_promo", "互推", cap("cross_promo").unwrap_or(false)),
                flag("boost", "助力", cap("boost").unwrap_or(false)),
            ]
        }
        None => Vec::new(),
    }
}

pub(super) fn merge_submission_snapshot(existing: &Value, fallback: Value) -> Value {
    let mut out = match existing {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    if let Value::Object(fb) = fallback {
        for (k, v) in fb {
            out.entry(k).or_insert(v);
        }
    }
    Value::Object(out)
}
