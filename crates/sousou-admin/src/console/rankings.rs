//! 榜单管理与算法权重模块：人工条目 CRUD、权重配置、四榜重算。
//! 从 console.rs 按榜单用例纵切，路由仍由 console::console_routes 统一挂载。

use super::{
    audit, default_true, group_settings_for_peer, parse_takedown_target,
    submission_capabilities, ApiError, ApiResult, TakedownTarget,
};
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_algo::rankings as rank_algo;
use sousou_core::*;
use crate::AdminState;

// 打分/权重参数与四榜重算各拆到独立模块（本文件只留后台条目 CRUD 与权重端点）。
use super::ranking_weights::{
    clamp01, load_algorithm_weights, ranking_weights_from_value, score_for_submission,
    validate_algorithm_weights, RANKING_WEIGHTS_KEY,
};
pub use super::ranking_recompute::{
    expire_newcomer_tiers, recompute_rankings, RankingRecomputeSummary,
};
pub(super) use super::ranking_recompute::recompute_rankings_admin;

/// C-4（TD-005）：Bot 群管 `group_events` 里的「今日真实群消息数」。
///
/// 返回 `(peer_id → 真实 chat_id, chat_id → 今日消息数)`：只有接了 Bot 群管、
/// 且看得到 `msg:*` 事件的群才有计数；调用方缺键时回退旧的 3 天 `indexed_documents`
/// 日均代理（不把「未接入」误当成 0 条消息）。
pub(super) async fn today_group_message_counts(
    st: &AdminState,
    peers: &[&TgPeer],
    now: DateTime<Utc>,
) -> (HashMap<i64, i64>, HashMap<i64, i64>) {
    let settings = st.engine.storage.list_group_settings().await.unwrap_or_default();
    let mut by_username: HashMap<String, i64> = HashMap::new();
    let mut known_chats: HashSet<i64> = HashSet::new();
    for gs in &settings {
        known_chats.insert(gs.chat_id);
        if let Some(u) = gs.chat_username.as_deref() {
            let key = sousou_core::peer_identity::normalize_public_username(u);
            if !key.is_empty() {
                by_username.entry(key).or_insert(gs.chat_id);
            }
        }
    }
    let mut peer_chat: HashMap<i64, i64> = HashMap::new();
    for p in peers {
        let by_name = p
            .username
            .as_deref()
            .map(sousou_core::peer_identity::normalize_public_username)
            .and_then(|k| by_username.get(&k).copied());
        // 兼容历史行：`chat_id == peer_id`（group_settings_for_peer 的同款兜底）。
        let chat_id = by_name.or_else(|| known_chats.contains(&p.id).then_some(p.id));
        if let Some(cid) = chat_id {
            peer_chat.insert(p.id, cid);
        }
    }
    if peer_chat.is_empty() {
        return (peer_chat, HashMap::new());
    }
    let chat_ids: Vec<i64> = peer_chat.values().copied().collect::<HashSet<_>>().into_iter().collect();
    let (day_start, _) = sousou_core::beijing_day_bounds(sousou_core::beijing_day(now));
    let counts = st
        .engine
        .storage
        .count_group_messages_since(&chat_ids, day_start)
        .await
        .unwrap_or_default();
    (peer_chat, counts)
}

// ---------------------------------------------------------------------------
// 榜单管理（后台）：四个榜单的人工条目 / 排序 / 删除（算法后置写 score）
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct RankingEntriesQuery {
    pub key: String,
    #[serde(default)]
    pub q: Option<String>,
}

async fn resolve_ranking_entry_peer(st: &AdminState, target: &str) -> Option<TgPeer> {
    if let Some(parsed) = parse_takedown_target(target) {
        let found = match parsed {
            TakedownTarget::PeerId(id) => st.engine.storage.get_peer(id).await.ok().flatten(),
            TakedownTarget::Username(u) => st.engine.storage.find_peer_by_username(&u).await.ok().flatten(),
            TakedownTarget::Message { username, .. } => {
                st.engine.storage.find_peer_by_username(&username).await.ok().flatten()
            }
        };
        if found.is_some() {
            return found;
        }
    }
    let name = target.trim().trim_start_matches('@');
    if !name.is_empty() {
        return st.engine.storage.find_peer_by_username(name).await.ok().flatten();
    }
    None
}

pub(super) async fn admin_list_ranking_entries(
    State(st): State<AdminState>,
    Query(q): Query<RankingEntriesQuery>,
) -> ApiResult {
    let key = q.key.trim();
    if key.is_empty() {
        return Err(ApiError::bad_request("key is required"));
    }
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let def = defs.iter().find(|d| d.key == key).cloned();
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let mut entries = st.engine.storage.list_ranking_entries(key).await?;
    // 已下架的条目（hidden）不回到后台列表。
    entries.retain(|e| !e.hidden);
    let reviews = st
        .engine
        .storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: HashMap<i64, AdmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    if let Some(n) = &needle {
        entries.retain(|e| e.title.to_lowercase().contains(n) || e.target.to_lowercase().contains(n));
    }
    let now = Utc::now();
    let weights_json = load_algorithm_weights(&st).await;
    let weights = ranking_weights_from_value(&weights_json);
    let stats = st.engine.storage.peer_content_stats().await.unwrap_or_default();

    struct ResolvedEntry {
        entry: RankingEntry,
        doc: Option<IndexedDocument>,
        peer: Option<TgPeer>,
    }
    let mut resolved: Vec<ResolvedEntry> = Vec::with_capacity(entries.len());
    for e in entries {
        let mut doc: Option<IndexedDocument> = None;
        let mut peer: Option<TgPeer> = None;
        if key == "video" {
            // 算法视频条目以视频文档 doc_id 为 target；人工视频条目仍按 peer 目标兼容解析。
            if let Ok(Some(d)) = st.engine.storage.get_document(&e.target).await {
                if let Ok(Some(p)) = st.engine.storage.get_peer(d.peer_id).await {
                    peer = Some(p);
                } else if let Some(u) = d.peer_username.as_deref() {
                    peer = st.engine.storage.find_peer_by_username(u).await.ok().flatten();
                }
                doc = Some(d);
            }
        }
        if peer.is_none() {
            peer = resolve_ranking_entry_peer(&st, &e.target).await;
        }
        resolved.push(ResolvedEntry { entry: e, doc, peer });
    }
    let peer_ids: Vec<i64> = resolved.iter().filter_map(|r| r.peer.as_ref().map(|p| p.id)).collect();
    let window = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_window_stats(&peer_ids, 3).await.unwrap_or_default()
    };
    let group_peers: Vec<&TgPeer> = resolved.iter().filter_map(|r| r.peer.as_ref()).collect();
    let (group_chat_ids, today_group_messages) =
        today_group_message_counts(&st, &group_peers, now).await;
    let peer_categories = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_hot_categories(&peer_ids).await.unwrap_or_default()
    };
    let hot_categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let category_by_id: HashMap<i64, HotCategory> =
        hot_categories.into_iter().map(|c| (c.id, c)).collect();
    let mut enriched: Vec<Value> = Vec::with_capacity(resolved.len());
    for r in resolved {
        let ResolvedEntry { entry: e, doc, peer } = r;
        let settings = match &peer {
            Some(p) => group_settings_for_peer(st.engine.storage.as_ref(), p.id).await,
            None => None,
        };
        let channel = peer
            .as_ref()
            .and_then(|p| reviews_by_chat.get(&p.id))
            .map(|r| r.source_bot_username.trim().trim_start_matches('@').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        let capabilities = submission_capabilities(settings.as_ref());
        let doc_count = peer
            .as_ref()
            .and_then(|p| stats.get(&p.id))
            .map(|s| s.posts)
            .unwrap_or(0);
        // 收益功能：当前从机器人能力字典中临时筛选变现相关项（TD-001 待统一能力字典）。
        let revenue_features: Vec<Value> = capabilities
            .iter()
            .filter(|c| {
                matches!(
                    c.get("key").and_then(Value::as_str),
                    Some("self_promo" | "timed_ads" | "ad_top" | "cross_promo" | "boost")
                )
            })
            .cloned()
            .collect();
        let resource_type = match (&peer, &doc) {
            (_, Some(_)) => "video",
            (Some(p), None) if p.peer_type == "channel" => "channel",
            (Some(_), None) => "group",
            (None, None) if e.kind == "channel" || e.kind == "group" => e.kind.as_str(),
            (None, None) if key == "channel" => "channel",
            _ => "group",
        };
        let metric_input: Option<(&str, f64)> = match key {
            "channel" => peer.as_ref().map(|p| {
                let ev = rank_algo::evaluate_channel(p, stats.get(&p.id), now, &weights);
                ("质量", ev.score)
            }),
            "group" => peer.as_ref().map(|p| {
                // C-4：优先 Bot 群管记录的真实今日消息数；没有记录才回退 3 天文档日均代理。
                let real_today = group_chat_ids
                    .get(&p.id)
                    .and_then(|cid| today_group_messages.get(cid))
                    .copied();
                let daily = real_today
                    .map(|c| c as f64)
                    .or_else(|| window.get(&p.id).map(|w| w.posts as f64 / 3.0));
                let ev = rank_algo::evaluate_group(p, stats.get(&p.id), daily, now, &weights);
                ("活跃", ev.score)
            }),
            "video" => match (&doc, &peer) {
                (Some(d), Some(p)) => {
                    let src_q = Some(clamp01(sousou_algo::content_quality(p, stats.get(&p.id), now)));
                    let ev = rank_algo::evaluate_video(d, Some(p), src_q, &weights);
                    Some(("质量", ev.score))
                }
                (None, Some(p)) => Some((
                    "质量",
                    score_for_submission("video", Some(p), p.member_count.max(1), &weights_json),
                )),
                _ => None,
            },
            "newcomer" => peer.as_ref().map(|p| {
                let label = if resource_type == "channel" { "质量" } else { "活跃" };
                let ev = rank_algo::evaluate_newcomer(p, stats.get(&p.id), now, &weights);
                (label, ev.score)
            }),
            _ => None,
        };
        // 资源等级 = 生命周期档位（D/E 已收录；F/G 线索），不再是 A-E 质量评级；视频不评级。
        let metric = metric_input.map(|(label, value)| {
            let mut obj = json!({ "label": label, "value": value });
            if key != "video" {
                if let Some(p) = &peer {
                    obj["grade"] = json!(p.tier);
                }
            }
            obj
        });
        let beneficiary_uid = settings.as_ref().map(|g| g.owner_tg_uid).filter(|uid| *uid > 0);
        let is_nsfw = match (&doc, &peer) {
            (Some(d), _) => d.is_nsfw,
            (None, Some(p)) => p.is_nsfw,
            _ => false,
        };
        let title = if e.title.trim().is_empty() {
            doc.as_ref()
                .map(|d| d.title.clone())
                .filter(|t| !t.trim().is_empty())
                .or_else(|| peer.as_ref().map(|p| p.title.clone()))
                .unwrap_or_else(|| e.target.clone())
        } else {
            e.title.clone()
        };
        let review = peer.as_ref().and_then(|p| reviews_by_chat.get(&p.id));
        let lifecycle_status = content_lifecycle_status(peer.as_ref(), review);
        let mut categories: Vec<Value> = Vec::new();
        let peer_category = peer
            .as_ref()
            .and_then(|p| peer_categories.get(&p.id).and_then(|v| *v));
        if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if is_nsfw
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
        enriched.push(json!({
            "id": e.id,
            "def_key": e.def_key,
            "target": e.target,
            "title": title,
            "kind": e.kind,
            "sort": e.sort,
            "pinned": e.pinned,
            "hidden": e.hidden,
            "score": e.score,
            "meta": e.meta,
            "resource_type": resource_type,
            "peer": peer.as_ref().map(|p| json!({
                "id": p.id,
                "title": p.title,
                "username": p.username,
                "peer_type": p.peer_type,
                "member_count": p.member_count,
                "online_count": p.online_count,
                "quality_score": p.quality_score,
                "active_posters_ratio": p.active_posters_ratio,
                "avg_views": p.avg_views,
                "is_nsfw": p.is_nsfw,
            })),
            "is_nsfw": is_nsfw,
            "tier": peer.as_ref().map(|p| p.tier.clone()),
            "tier_since": peer.as_ref().and_then(|p| p.tier_since.map(|t| t.to_rfc3339())),
            "source_peer": if key == "video" {
                peer.as_ref().map(|p| json!({
                    "id": p.id,
                    "title": p.title,
                    "username": p.username,
                }))
            } else {
                None
            },
            "doc": doc.as_ref().map(|d| json!({
                "doc_id": d.doc_id,
                "url": d.url,
                "views": d.views,
                "forwards": d.forwards,
                "replies": d.replies,
                "clicks": d.clicks,
            })),
            "channel": channel,
            "doc_count": doc_count,
            "lifecycle_status": lifecycle_status,
            "categories": categories,
            "bot_is_admin": settings.as_ref().map(|g| g.bot_is_admin),
            "capabilities": capabilities,
            "revenue_features": revenue_features,
            "beneficiary_uid": beneficiary_uid,
            "metric": metric,
        }));
    }
    Ok(Json(json!({ "key": key, "def": def, "entries": enriched })))
}
#[derive(Deserialize)]
pub(super) struct RankingEntryReq {
    pub def_key: String,
    pub target: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub sort: Option<i32>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub meta: Option<serde_json::Value>,
}

pub(super) async fn admin_upsert_ranking_entry(
    State(st): State<AdminState>,
    Json(body): Json<RankingEntryReq>,
) -> ApiResult {
    let def_key = body.def_key.trim();
    let target = body.target.trim();
    if def_key.is_empty() || target.is_empty() {
        return Err(ApiError::bad_request("def_key and target are required"));
    }
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    if !defs.iter().any(|d| d.key == def_key) {
        return Err(ApiError::bad_request(format!("unknown ranking: {def_key}")));
    }
    let existing = st.engine.storage.list_ranking_entries(def_key).await.unwrap_or_default();
    let current = existing.iter().find(|e| e.target == target);
    let sort = body.sort.unwrap_or_else(|| {
        current
            .map(|e| e.sort)
            .filter(|s| *s > 0)
            .unwrap_or_else(|| existing.iter().map(|e| e.sort).max().unwrap_or(0) + 10)
    });
    // 后台未提交的字段（pinned / hidden / score / meta / kind）保留数据库当前值，避免编辑时被清空。
    let kind = body
        .kind
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .or_else(|| current.map(|e| e.kind.clone()))
        .unwrap_or_else(|| "channel".to_string());
    let title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| current.map(|e| e.title.clone()))
        .unwrap_or_else(|| target.to_string());
    let saved = st
        .engine
        .storage
        .upsert_ranking_entry(&sousou_core::RankingEntry {
            id: 0,
            def_key: def_key.to_string(),
            target: target.to_string(),
            title,
            kind,
            sort,
            pinned: body.pinned.unwrap_or_else(|| current.map(|e| e.pinned).unwrap_or(false)),
            hidden: body.hidden.unwrap_or(false),
            score: body.score.unwrap_or_else(|| current.map(|e| e.score).unwrap_or(0.0)),
            meta: body
                .meta
                .unwrap_or_else(|| current.map(|e| e.meta.clone()).unwrap_or_else(|| json!({}))),
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("ranking_entry.upsert", &format!("{def_key}:{target}"), &json!({ "id": saved.id }))
        .await;
    Ok(Json(json!({ "ok": true, "entry": saved })))
}

#[derive(Deserialize)]
pub(super) struct ReorderRankingEntriesReq {
    pub def_key: String,
    pub ids: Vec<i64>,
}

pub(super) async fn admin_reorder_ranking_entries(
    State(st): State<AdminState>,
    Json(body): Json<ReorderRankingEntriesReq>,
) -> ApiResult {
    let def_key = body.def_key.trim();
    if def_key.is_empty() {
        return Err(ApiError::bad_request("def_key is required"));
    }
    let updated = st.engine.storage.reorder_ranking_entries(def_key, &body.ids).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("ranking_entry.reorder", def_key, &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}

pub(super) async fn admin_delete_ranking_entry(
    State(st): State<AdminState>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> ApiResult {
    // 找到条目，算法条目「下架」写 hidden=true 以在后续重算后仍保持下架；人工条目直接删除。
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let mut found: Option<RankingEntry> = None;
    for d in &defs {
        if let Ok(rows) = st.engine.storage.list_ranking_entries(&d.key).await {
            if let Some(e) = rows.into_iter().find(|e| e.id == id) {
                found = Some(e);
                break;
            }
        }
    }
    let Some(entry) = found else {
        return Err(ApiError::not_found(format!("ranking entry {id}")));
    };
    let source = entry
        .meta
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("manual");
    if source == "algorithm" {
        let mut meta = entry.meta.clone();
        if let Some(obj) = meta.as_object_mut() {
            obj.insert("dismissed".to_string(), json!(true));
            obj.insert("dismissed_at".to_string(), json!(Utc::now().to_rfc3339()));
        }
        st.engine
            .storage
            .upsert_ranking_entry(&RankingEntry {
                id: 0,
                def_key: entry.def_key.clone(),
                target: entry.target.clone(),
                title: entry.title.clone(),
                kind: entry.kind.clone(),
                sort: entry.sort,
                pinned: entry.pinned,
                hidden: true,
                score: entry.score,
                meta,
            })
            .await?;
        let _ = st
            .engine
            .storage
            .append_audit_log("ranking_entry.dismiss", &format!("{}:{}", entry.def_key, entry.target), &json!({ "id": id }))
            .await;
    } else {
        let deleted = st.engine.storage.delete_ranking_entry(id).await?;
        if !deleted {
            return Err(ApiError::not_found(format!("ranking entry {id}")));
        }
        let _ = st
            .engine
            .storage
            .append_audit_log("ranking_entry.delete", &id.to_string(), &json!({}))
            .await;
    }
    Ok(Json(json!({ "ok": true, "id": id })))
}

pub(super) async fn admin_get_algorithm_weights(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "weights": load_algorithm_weights(&st).await })))
}

pub(super) async fn admin_set_algorithm_weights(
    State(st): State<AdminState>,
    Json(body): Json<Value>,
) -> ApiResult {
    let weights = match body.get("weights") {
        Some(v) => v.clone(),
        None => body.clone(),
    };
    validate_algorithm_weights(&weights).map_err(ApiError::bad_request)?;
    st.engine
        .storage
        .put_setting(RANKING_WEIGHTS_KEY, &weights)
        .await?;
    audit(&st, "ranking_weights.update", RANKING_WEIGHTS_KEY, weights.clone()).await;
    Ok(Json(json!({ "ok": true, "weights": weights })))
}

pub(super) async fn list_rankings_admin(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let mut out = Vec::new();
    for d in defs {
        let snapshot = st.engine.storage.get_ranking_snapshot(&d.key).await?;
        out.push(json!({ "def": d, "snapshot": snapshot }));
    }
    Ok(Json(json!({ "rankings": out })))
}

#[derive(Deserialize)]
pub(super) struct RankingDefReq {
    key: String,
    title: String,
    metric: String,
    #[serde(default)]
    filter: Option<serde_json::Value>,
    #[serde(default)]
    limit_n: Option<i32>,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_ranking_def_admin(State(st): State<AdminState>, Json(body): Json<RankingDefReq>) -> ApiResult {
    let key = body.key.trim();
    if key.is_empty() || body.title.trim().is_empty() || body.metric.trim().is_empty() {
        return Err(ApiError::bad_request("key, title and metric are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_ranking_def(&RankingDef {
            key: key.to_string(),
            title: body.title.trim().to_string(),
            metric: body.metric.trim().to_string(),
            filter: body.filter.unwrap_or_else(|| json!({})),
            limit_n: body.limit_n.unwrap_or(20).clamp(1, 200),
            enabled: body.enabled,
        })
        .await?;
    audit(&st, "ranking.def.upsert", &format!("ranking:{}", saved.key), json!({ "metric": saved.metric })).await;
    Ok(Json(json!({ "def": saved })))
}
