//! 内容索引后台列表模块：索引内容查询、筛选与展示投影。
//! 从 console.rs 按内容用例纵切，路由继续由 console::console_routes 挂载。

use super::{channel_names_map, profile_json, user_profiles_map, ApiResult};
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

// ---------------------------------------------------------------------------
// 收录管理：算法权重 / 收录列表 / 审核队列 / 用户提交
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct CollectionItemsQuery {
    pub kind: Option<String>,
    pub status: Option<String>,
    pub resource: Option<String>,
    pub source: Option<String>,
    pub source_kind: Option<String>,
    pub channel: Option<String>,
    pub category: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

pub(super) fn doc_kinds_for_collection(kind: &str) -> Vec<DocKind> {
    match kind {
        "video" => vec![DocKind::Video],
        "photo" => vec![DocKind::Photo],
        "music" => vec![DocKind::Audio],
        "message" => vec![DocKind::Post, DocKind::Article],
        "file" => vec![DocKind::File],
        "all" => vec![
            DocKind::Video,
            DocKind::Photo,
            DocKind::Audio,
            DocKind::Post,
            DocKind::Article,
            DocKind::File,
        ],
        _ => vec![],
    }
}

pub async fn admin_collection_items(
    State(st): State<AdminState>,
    Query(q): Query<CollectionItemsQuery>,
) -> ApiResult {
    let kind = q.kind.as_deref().unwrap_or("all").trim().to_ascii_lowercase();
    let status = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .map(|s| if s == "active" { "indexed".to_string() } else { s })
        .filter(|s| !s.is_empty() && s != "all");
    let source_kind = q
        .source_kind
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_ascii_lowercase();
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
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let limit = q.limit.unwrap_or(200).min(500);
    let raw_q = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());

    // 资源定位：?resource=<id/@username/t.me链接> 精确跳到某个频道/群组；
    // 搜索框 q 走全字段（内容、资源、受益人、机器人、ID）模糊匹配。
    let resource_raw = q
        .resource
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut resource_peer_id: Option<i64> = None;
    if let Some(raw) = resource_raw {
        let cleaned = raw
            .trim_start_matches("https://t.me/")
            .trim_start_matches("http://t.me/")
            .trim_start_matches("t.me/")
            .trim_start_matches('@')
            .trim_end_matches('/');
        if let Ok(id) = raw.trim().parse::<i64>() {
            resource_peer_id = Some(id);
        } else if !cleaned.is_empty() && !cleaned.contains('/') && !cleaned.contains(' ') {
            if let Ok(Some(peer)) = st.engine.storage.find_peer_by_username(cleaned).await {
                resource_peer_id = Some(peer.id);
            }
        }
    }
    let text_needle = raw_q.map(|s| s.trim_start_matches('@').to_ascii_lowercase());

    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_by_id: std::collections::HashMap<i64, HotCategory> =
        hot_categories.iter().cloned().map(|c| (c.id, c)).collect();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let channel_names = channel_names_map(&st).await;
    let mut rows: Vec<(chrono::DateTime<Utc>, Value)> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
        let doc_kinds = doc_kinds_for_collection(&kind);
    if !doc_kinds.is_empty() {
        let docs = st
            .engine
            .storage
            .list_documents_admin(&doc_kinds, 2000, 0)
            .await?;
        let doc_ids: Vec<String> = docs.iter().map(|d| d.doc_id.clone()).collect();
        let doc_annotations = st
            .engine
            .storage
            .list_annotations_for_subjects("content", &doc_ids)
            .await
            .unwrap_or_default();
        let peer_ids: Vec<i64> = docs.iter().map(|d| d.peer_id).collect();
        let peers = st
            .engine
            .storage
            .get_peers_batch(&peer_ids)
            .await
            .unwrap_or_default();
        let peer_categories = st
            .engine
            .storage
            .peer_hot_categories(&peer_ids)
            .await
            .unwrap_or_default();
        let reviews = st
            .engine
            .storage
            .list_admission_reviews(None, None, 5000, 0)
            .await
            .unwrap_or_default();
        let reviews_by_chat: std::collections::HashMap<i64, AdmissionReview> =
            reviews.into_iter().map(|r| (r.chat_id, r)).collect();
        let settings_by_username: std::collections::HashMap<String, GroupSettings> = st
            .engine
            .storage
            .list_group_settings()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|g| {
                let key = g
                    .chat_username
                    .as_deref()
                    .map(|u| u.trim().trim_start_matches('@').to_ascii_lowercase())?;
                Some((key, g))
            })
            .collect();
        for d in docs {
            if let Some(target) = resource_peer_id {
                if d.peer_id != target {
                    continue;
                }
            }
            let peer = peers.get(&d.peer_id);
            let resource_kind = peer.map(|p| p.peer_type.clone()).unwrap_or_default();
            if (source_kind == "channel" || source_kind == "group")
                && resource_kind != source_kind
            {
                continue;
            }
            let review = reviews_by_chat.get(&d.peer_id);
            let channel = review
                .map(|r| r.source_bot_username.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_default();
            let submitted_by = review
                .map(|r| r.submitted_by)
                .filter(|uid| *uid > 0)
                .or_else(|| {
                    peer.and_then(|p| p.username.as_deref())
                        .or(d.peer_username.as_deref())
                        .and_then(|u| {
                            settings_by_username
                                .get(&u.trim().trim_start_matches('@').to_ascii_lowercase())
                        })
                        .map(|g| g.owner_tg_uid)
                        .filter(|uid| *uid > 0)
                });
            if !channel.is_empty() {
                channels_set.insert(channel.clone());
            }
            if let Some(uid) = submitted_by {
                sources_set.insert(uid);
            }
            let lifecycle = if d.status == PEER_STATUS_HIDDEN { "hidden" } else { "indexed" };
            if let Some(stf) = status.as_deref() {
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

            let resource_title = peer
                .map(|p| p.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| d.peer_title.clone());
            let resource_username = peer
                .and_then(|p| p.username.clone())
                .or_else(|| d.peer_username.clone());

            let mut categories: Vec<Value> = Vec::new();
            let peer_category = peer_categories.get(&d.peer_id).and_then(|v| *v);
            if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
                categories.push(json!({
                    "id": cat.id,
                    "name": cat.name,
                    "emoji": cat.emoji,
                }));
            }
            if d.is_nsfw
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
            if let Some(cat) = category_filter.as_deref() {
                let selected_name = cat
                    .parse::<i64>()
                    .ok()
                    .and_then(|id| category_names.get(&id))
                    .map(String::as_str);
                let ok = if cat == "none" {
                    peer_category.is_none() && !d.is_nsfw
                } else {
                    peer_category
                        .map(|id| id.to_string() == cat)
                        .unwrap_or(false)
                        || (d.is_nsfw && selected_name == Some("成人内容"))
                };
                if !ok {
                    continue;
                }
            }

            if let Some(needle) = text_needle.as_deref() {
                let hay = format!(
                    "{} {} {} {} {} {} {} {} {} {}",
                    d.doc_id,
                    d.title,
                    d.body,
                    d.url,
                    d.peer_id,
                    d.peer_title,
                    d.peer_username.clone().unwrap_or_default(),
                    resource_title,
                    resource_username.clone().unwrap_or_default(),
                    format!(
                        "{} {}",
                        channel,
                        submitted_by.map(|u| u.to_string()).unwrap_or_default()
                    ),
                )
                .to_ascii_lowercase();
                if !hay.contains(needle) {
                    continue;
                }
            }

            let content_kind = match d.doc_kind {
                DocKind::Audio => "music",
                DocKind::Post | DocKind::Article => "message",
                other => other.as_str(),
            };
            rows.push((
                d.indexed_at,
                json!({
                    "id": d.doc_id,
                    "kind": content_kind,
                    "title": if d.title.is_empty() { d.peer_title.clone() } else { d.title.clone() },
                    "target": d.url,
                    "detail": d.body.chars().take(160).collect::<String>(),
                    "metric": d.views,
                    "forwards": d.forwards,
                    "replies": d.replies,
                    "reactions": null,
                    "is_nsfw": d.is_nsfw,
                    "marks": sousou_algo::badges_from_annotations(
                        doc_annotations.get(&d.doc_id).map(Vec::as_slice).unwrap_or(&[])
                    ),
                    "source_id": d.peer_id,
                    "source_kind": resource_kind.clone(),
                    "source_title": resource_title.clone(),
                    "source_username": resource_username.clone(),
                    "source_status": peer.map(|p| p.status.clone()).unwrap_or_default(),
                    "content_status": lifecycle,
                    "lifecycle_status": lifecycle,
                    "channel": channel,
                    "submitted_by": submitted_by,
                    "categories": categories,
                    "resource_id": d.peer_id,
                    "resource_kind": resource_kind,
                    "resource_title": resource_title,
                    "resource_username": resource_username,
                    "updated_at": d.indexed_at,
                }),
            ));
        }
    }

    let user_profiles = user_profiles_map(&st, &sources_set.iter().copied().collect::<Vec<_>>()).await;
    for (_, v) in rows.iter_mut() {
        let channel = v.get("channel").and_then(Value::as_str).unwrap_or("").to_string();
        let uid = v.get("submitted_by").and_then(Value::as_i64).filter(|u| *u > 0);
        if let Some(obj) = v.as_object_mut() {
            obj.insert(
                "channel_name".into(),
                json!(channel_names
                    .get(&channel.trim().trim_start_matches('@').to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default()),
            );
            obj.insert(
                "source_profile".into(),
                json!(uid.and_then(|u| user_profiles.get(&u)).map(profile_json)),
            );
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.truncate(limit);
    let resource_info = match resource_peer_id {
        Some(id) => st
            .engine
            .storage
            .get_peer(id)
            .await
            .ok()
            .flatten()
            .map(|p| {
                json!({
                    "id": p.id,
                    "title": p.title,
                    "username": p.username,
                    "kind": p.peer_type,
                    "status": p.status,
                })
            }),
        None => None,
    };
    Ok(Json(json!({
        "kind": kind,
        "status": status.unwrap_or_else(|| "all".to_string()),
        "source_kind": source_kind,
        "resource": resource_peer_id,
        "resource_info": resource_info,
        "items": rows.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().map(|u| u.to_string()).collect::<Vec<_>>(),
        "categories": hot_categories.iter().map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji })).collect::<Vec<_>>(),
    })))
}
