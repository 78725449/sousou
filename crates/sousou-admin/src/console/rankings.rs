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

/// C-4（TD-005）：Bot 群管 `group_events` 里的「今日真实群消息数」。
///
/// 返回 `(peer_id → 真实 chat_id, chat_id → 今日消息数)`：只有接了 Bot 群管、
/// 且看得到 `msg:*` 事件的群才有计数；调用方缺键时回退旧的 3 天 `indexed_documents`
/// 日均代理（不把「未接入」误当成 0 条消息）。
async fn today_group_message_counts(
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

fn ranking_weights_from_value(v: &Value) -> rank_algo::BoardWeights {
    let channel = v.get("channel").cloned().unwrap_or(Value::Null);
    let group = v.get("group").cloned().unwrap_or(Value::Null);
    let video = v.get("video").cloned().unwrap_or(Value::Null);
    let newcomer = v.get("newcomer").cloned().unwrap_or(Value::Null);
    rank_algo::BoardWeights {
        channel: rank_algo::ChannelBoardWeights {
            quality: weight(&channel, "quality", 0.60),
            freshness: weight(&channel, "freshness", 0.40),
            tgcred_share: weight(&channel, "tgcred_share", 0.20),
            freshness_half_life_hours: weight(&channel, "freshness_half_life_hours", 72.0),
        },
        group: rank_algo::GroupBoardWeights {
            online: weight(&group, "online", 0.50),
            activity: weight(&group, "activity", 0.35),
            freshness: weight(&group, "freshness", 0.15),
            freshness_half_life_hours: weight(&group, "freshness_half_life_hours", 168.0),
        },
        video: rank_algo::VideoBoardWeights {
            quality: weight(&video, "quality", 0.60),
            engagement: weight(&video, "engagement", 0.40),
        },
        newcomer: rank_algo::NewcomerBoardWeights {
            recency: weight(&newcomer, "recency", 0.40),
            quality: weight(&newcomer, "quality", 0.60),
            tgcred_share: weight(&newcomer, "tgcred_share", 0.30),
            window_days: weight(&newcomer, "window_days", 30.0),
        },
        thresholds: rank_algo::BoardThresholds {
            group_min_members: threshold(v, "group_min_members", 50),
            channel_min_members: threshold(v, "channel_min_members", 100),
            newcomer_min_members: threshold(v, "newcomer_min_members", 50),
        },
    }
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

const RANKING_WEIGHTS_KEY: &str = "ranking_weights";

fn default_algorithm_weights() -> Value {
    json!({
        "version": 1,
        "channel": { "quality": 0.60, "freshness": 0.40, "tgcred_share": 0.20, "freshness_half_life_hours": 72.0 },
        "group": { "online": 0.50, "activity": 0.35, "freshness": 0.15, "freshness_half_life_hours": 168.0 },
        "video": { "quality": 0.60, "engagement": 0.40 },
        "newcomer": { "recency": 0.40, "quality": 0.60, "tgcred_share": 0.30, "window_days": 30.0 },
        "thresholds": {
            "group_min_members": 50,
            "channel_min_members": 100,
            "newcomer_min_members": 50
        }
    })
}

fn deep_merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                deep_merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

async fn load_algorithm_weights(st: &AdminState) -> Value {
    let mut out = default_algorithm_weights();
    if let Ok(Some(stored)) = st.engine.storage.get_setting(RANKING_WEIGHTS_KEY).await {
        deep_merge(&mut out, &stored);
    }
    out
}

fn weight(section: &Value, key: &str, fallback: f64) -> f64 {
    section
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn threshold(weights: &Value, key: &str, fallback: i32) -> i32 {
    weights
        .get("thresholds")
        .and_then(|v| v.get(key))
        .and_then(Value::as_i64)
        .unwrap_or(fallback as i64) as i32
}

fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn freshness_hours(peer: Option<&TgPeer>, fallback_hours: f64) -> f64 {
    let Some(peer) = peer else { return 1.0 };
    let at = peer.last_message_at.unwrap_or(peer.updated_at);
    let hours = (Utc::now() - at).num_minutes().max(0) as f64 / 60.0;
    let half_life = fallback_hours.max(1.0);
    (-std::f64::consts::LN_2 * hours / half_life).exp()
}

fn peer_rating(peer: Option<&TgPeer>, members: i32, tgcred_share: f64) -> (f64, f64) {
    let members = members.max(1) as f64;
    let audience = ((members + 1.0).log10() - 2.0).clamp(0.0, 1.0) / 4.0;
    let quality = peer.map(|p| clamp01(p.quality_score)).unwrap_or(audience.max(0.35));
    let cred = peer.map(|p| clamp01(p.tgcred_score)).unwrap_or(0.5);
    let rating = clamp01((1.0 - tgcred_share) * quality + tgcred_share * cred);
    (quality, rating)
}

fn score_for_submission(
    kind: &str,
    peer: Option<&TgPeer>,
    members: i32,
    weights: &Value,
) -> f64 {
    let channel = weights.get("channel").cloned().unwrap_or(Value::Null);
    let group = weights.get("group").cloned().unwrap_or(Value::Null);
    let newcomer = weights.get("newcomer").cloned().unwrap_or(Value::Null);
    match kind {
        "channel" => {
            let (_, rating) = peer_rating(peer, members, weight(&channel, "tgcred_share", 0.2));
            let fresh = freshness_hours(peer, weight(&channel, "freshness_half_life_hours", 72.0));
            clamp01(weight(&channel, "quality", 0.6) * rating + weight(&channel, "freshness", 0.4) * fresh)
        }
        "group" => {
            let members_n = members.max(1) as f64;
            let online_ratio = peer
                .map(|p| p.online_count.max(0) as f64 / members_n)
                .unwrap_or(0.0)
                .max(1e-4);
            let online = ((online_ratio.log10() + 2.5) / 1.5).clamp(0.0, 1.0);
            let active = peer.map(|p| clamp01(p.active_posters_ratio)).unwrap_or(0.5);
            let activity = (0.6 * active + 0.4 * 0.5).clamp(0.0, 1.0);
            let fresh = freshness_hours(peer, weight(&group, "freshness_half_life_hours", 168.0));
            clamp01(
                weight(&group, "online", 0.5) * online
                    + weight(&group, "activity", 0.35) * activity
                    + weight(&group, "freshness", 0.15) * fresh,
            )
        }
        "video" => {
            let (quality, _) = peer_rating(peer, members, 0.2);
            let video = weights.get("video").cloned().unwrap_or(Value::Null);
            clamp01(weight(&video, "quality", 0.6) * quality + weight(&video, "engagement", 0.4) * 0.5)
        }
        _ => {
            let (_, rating) = peer_rating(peer, members, weight(&newcomer, "tgcred_share", 0.3));
            let recency = 1.0;
            clamp01(weight(&newcomer, "recency", 0.4) * recency + weight(&newcomer, "quality", 0.6) * rating)
        }
    }
}

fn validate_algorithm_weights(v: &Value) -> std::result::Result<(), String> {
    if !v.is_object() {
        return Err("weights must be a JSON object".to_string());
    }
    for (section, keys) in [
        ("channel", &["quality", "freshness"][..]),
        ("group", &["online", "activity", "freshness"][..]),
        ("video", &["quality", "engagement"][..]),
        ("newcomer", &["recency", "quality"][..]),
    ] {
        let obj = v
            .get(section)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("missing section: {section}"))?;
        let mut sum = 0.0;
        for key in keys {
            let n = obj
                .get(*key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{section}.{key} must be a number"))?;
            if !(0.0..=1.0).contains(&n) {
                return Err(format!("{section}.{key} must be within 0..1"));
            }
            sum += n;
        }
        if (sum - 1.0).abs() > 0.051 {
            return Err(format!("{section} weights must sum to 1.0 (got {sum:.2})"));
        }
    }
    Ok(())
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

// ---------------------------------------------------------------------------
// 四榜算法重算（频道 / 群组 / 视频 / 新秀）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct RankingRecomputeSummary {
    pub recomputed: usize,
    pub entries_upserted: usize,
    pub entries_pruned: usize,
}

#[derive(Debug, Clone)]
struct RankCandidate {
    target: String,
    title: String,
    kind: String,
    score: f64,
    tie: (f64, f64, i64),
    snapshot: Value,
    meta: Value,
}

/// 四榜识别：先看显式 metric，再看四个种子 key（种子 metric 仍是 manual，但语义就是四榜算法）。
fn ranking_board_kind(def: &RankingDef) -> Option<&'static str> {
    match def.metric.as_str() {
        "channel" | "channel_score" => return Some("channel"),
        "group" | "group_score" => return Some("group"),
        "video" | "video_score" => return Some("video"),
        "newcomer" | "newcomer_score" => return Some("newcomer"),
        _ => {}
    }
    match def.key.as_str() {
        "channel" => Some("channel"),
        "group" => Some("group"),
        "video" => Some("video"),
        "newcomer" => Some("newcomer"),
        _ => None,
    }
}

fn peer_ranking_target(p: &TgPeer) -> String {
    p.username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| format!("@{}", u.trim_start_matches('@')))
        .unwrap_or_else(|| p.id.to_string())
}

fn peer_snapshot_value(
    p: &TgPeer,
    kind: &str,
    score: f64,
    first_indexed: Option<DateTime<Utc>>,
    activity_at: Option<DateTime<Utc>>,
) -> Value {
    let mut v = json!({
        "peer_id": p.id,
        "username": p.username,
        "title": p.title,
        "peer_type": p.peer_type,
        "kind": kind,
        "member_count": p.member_count,
        "online_count": p.online_count,
        "avg_views": p.avg_views,
        "quality_score": p.quality_score,
        "tgcred_score": p.tgcred_score,
        "score": score,
        "tier": p.tier,
        "grade": p.tier,
        "is_nsfw": p.is_nsfw,
    });
    if let Some(t) = first_indexed {
        v["first_indexed_at"] = json!(t.to_rfc3339());
    }
    if let Some(t) = activity_at {
        v["activity_at"] = json!(t.to_rfc3339());
    }
    v
}

fn video_snapshot_value(doc: &IndexedDocument, source: Option<&TgPeer>, score: f64) -> Value {
    let title = if doc.title.trim().is_empty() {
        doc.url.clone()
    } else {
        doc.title.clone()
    };
    json!({
        "doc_id": doc.doc_id,
        "peer_id": doc.peer_id,
        "source_peer_id": doc.peer_id,
        "username": source.and_then(|p| p.username.clone()),
        "title": title,
        "peer_type": "video",
        "member_count": source.map(|p| p.member_count).unwrap_or(0),
        "avg_views": doc.views,
        "views": doc.views,
        "forwards": doc.forwards,
        "quality_score": score,
        "score": score,
        "is_nsfw": doc.is_nsfw,
        "url": doc.url,
        "published_at": doc.published_at.to_rfc3339(),
        "source_peer_title": source.map(|p| p.title.clone()),
        "source_peer_username": source.and_then(|p| p.username.clone()),
    })
}

fn sort_rank_candidates(rows: &mut [RankCandidate]) {
    rows.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.tie.0.total_cmp(&a.tie.0))
            .then(b.tie.1.total_cmp(&a.tie.1))
            .then(b.tie.2.cmp(&a.tie.2))
            .then(a.target.cmp(&b.target))
    });
}

/// 把算法候选同步进 `ranking_entries`：升级已有算法条目、创建缺失条目、清理过期的非 hidden 算法条目。
/// 人工条目（meta.source 不是 algorithm）保持原样，人工优先。
async fn sync_algorithm_entries(
    st: &AdminState,
    def_key: &str,
    top: &[&RankCandidate],
    now: DateTime<Utc>,
) -> Result<(usize, usize)> {
    let existing = st.engine.storage.list_ranking_entries(def_key).await.unwrap_or_default();
    let top_targets: HashSet<&str> = top.iter().map(|c| c.target.as_str()).collect();
    let mut upserted = 0usize;
    for c in top {
        let current = existing.iter().find(|e| e.target == c.target);
        if let Some(e) = current {
            let source = e.meta.get("source").and_then(Value::as_str).unwrap_or("manual");
            if source != "algorithm" {
                continue;
            }
            let mut meta = c.meta.clone();
            if let (Some(dst), Some(src)) = (meta.as_object_mut(), e.meta.as_object()) {
                for (k, v) in src {
                    if !matches!(k.as_str(), "score" | "computed_at" | "dismissed" | "dismissed_at") {
                        dst.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
                dst.insert("source".to_string(), json!("algorithm"));
                dst.insert("score".to_string(), json!(c.score));
                dst.insert("computed_at".to_string(), json!(now.to_rfc3339()));
            }
            st.engine
                .storage
                .upsert_ranking_entry(&RankingEntry {
                    id: 0,
                    def_key: def_key.to_string(),
                    target: c.target.clone(),
                    title: c.title.clone(),
                    kind: c.kind.clone(),
                    sort: e.sort,
                    pinned: e.pinned,
                    hidden: e.hidden,
                    score: c.score,
                    meta,
                })
                .await?;
            upserted += 1;
        } else {
            let mut meta = c.meta.clone();
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("source".to_string(), json!("algorithm"));
                obj.insert("score".to_string(), json!(c.score));
                obj.insert("computed_at".to_string(), json!(now.to_rfc3339()));
            }
            st.engine
                .storage
                .upsert_ranking_entry(&RankingEntry {
                    id: 0,
                    def_key: def_key.to_string(),
                    target: c.target.clone(),
                    title: c.title.clone(),
                    kind: c.kind.clone(),
                    sort: 0,
                    pinned: false,
                    hidden: false,
                    score: c.score,
                    meta,
                })
                .await?;
            upserted += 1;
        }
    }
    let mut pruned = 0usize;
    for e in &existing {
        let source = e.meta.get("source").and_then(Value::as_str).unwrap_or("manual");
        if source == "algorithm" && !e.hidden && !top_targets.contains(e.target.as_str()) {
            if st.engine.storage.delete_ranking_entry(e.id).await.unwrap_or(false) {
                pruned += 1;
            }
        }
    }
    Ok((upserted, pruned))
}

/// 公开快照按最终条目序列（pinned → 人工 sort → 算法 score）生成，保证三个端点看到同一顺序。
fn snapshot_from_entries(
    entries: &[RankingEntry],
    limit: usize,
    candidate_snapshots: &HashMap<String, Value>,
    peers_by_id: &HashMap<i64, &TgPeer>,
    peers_by_name: &HashMap<String, &TgPeer>,
) -> Value {
    let mut items: Vec<Value> = Vec::new();
    for e in entries.iter().filter(|e| !e.hidden).take(limit.max(1)) {
        let mut item = if let Some(s) = candidate_snapshots.get(&e.target) {
            s.clone()
        } else {
            let peer = e
                .meta
                .get("peer_id")
                .and_then(Value::as_i64)
                .and_then(|id| peers_by_id.get(&id).copied())
                .or_else(|| {
                    let name = e.target.trim().trim_start_matches('@').to_ascii_lowercase();
                    peers_by_name.get(&name).copied()
                });
            json!({
                "title": if e.title.trim().is_empty() { e.target.clone() } else { e.title.clone() },
                "username": peer.and_then(|p| p.username.clone()),
                "peer_type": e.kind,
                "member_count": peer.map(|p| p.member_count).unwrap_or(0),
                "online_count": peer.map(|p| p.online_count).unwrap_or(0),
                "avg_views": peer.map(|p| p.avg_views).unwrap_or(0.0),
                "quality_score": peer.map(|p| p.quality_score).unwrap_or(0.0),
                "tgcred_score": peer.map(|p| p.tgcred_score).unwrap_or(0.0),
                "score": e.score,
                "tier": peer.map(|p| p.tier.clone()).unwrap_or_default(),
                "grade": peer.map(|p| p.tier.clone()).unwrap_or_default(),
                "target": e.target,
                "peer_id": peer.map(|p| p.id),
                "is_nsfw": peer.map(|p| p.is_nsfw).unwrap_or(false),
                "activity_at": peer.and_then(|p| p.last_message_at).map(|t| t.to_rfc3339()),
            })
        };
        item["rank"] = json!(items.len() + 1);
        items.push(item);
    }
    Value::Array(items)
}

/// F 档新秀扶持期满（默认 30 天，读取 `ranking_weights.newcomer.window_days`）自动升级为 E。
/// 与四榜重算共用定时任务；返回本次升级数量。
pub async fn expire_newcomer_tiers(st: &AdminState) -> Result<usize> {
    let weights = load_algorithm_weights(st).await;
    let days = weights
        .get("newcomer")
        .and_then(|v| v.get("window_days"))
        .and_then(Value::as_f64)
        .unwrap_or(30.0)
        .max(1.0);
    let cutoff = Utc::now() - chrono::Duration::seconds((days * 86400.0).round() as i64);
    let n = st.engine.storage.graduate_expired_newcomers(cutoff).await?;
    if n > 0 {
        audit(
            st,
            "peer.tier.graduate",
            "peers",
            json!({ "count": n, "window_days": days }),
        )
        .await;
    }
    Ok(n)
}

/// 计算四榜并写 `ranking_snapshots` 与 `ranking_entries`；自定义榜单 def 仍按 metric 做确定性排序。
/// HTTP 手动重算与后台定时任务共用该入口（重算前先执行 E→D 新秀期满流转）。
pub async fn recompute_rankings(st: &AdminState) -> Result<RankingRecomputeSummary> {
    let _ = expire_newcomer_tiers(st).await;
    let now = Utc::now();
    let peers_all = st.engine.storage.list_all_peers().await?;
    let defs = st.engine.storage.list_ranking_defs().await?;
    let weights_json = load_algorithm_weights(st).await;
    let weights = ranking_weights_from_value(&weights_json);
    let stats = st.engine.storage.peer_content_stats().await.unwrap_or_default();
    let peer_ids: Vec<i64> = peers_all.iter().map(|p| p.id).collect();
    let window = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_window_stats(&peer_ids, 3).await.unwrap_or_default()
    };
    let all_peer_refs: Vec<&TgPeer> = peers_all.iter().collect();
    let (group_chat_ids, today_group_messages) =
        today_group_message_counts(st, &all_peer_refs, now).await;
    let peers_by_id: HashMap<i64, &TgPeer> = peers_all.iter().map(|p| (p.id, p)).collect();
    let mut peers_by_name: HashMap<String, &TgPeer> = HashMap::new();
    for p in &peers_all {
        if let Some(u) = p.username.as_deref() {
            let key = u.trim().trim_start_matches('@').to_ascii_lowercase();
            if !key.is_empty() {
                peers_by_name.entry(key).or_insert(p);
            }
        }
    }

    let mut channel_cands: Vec<RankCandidate> = Vec::new();
    let mut group_cands: Vec<RankCandidate> = Vec::new();
    let mut newcomer_cands: Vec<RankCandidate> = Vec::new();
    for p in &peers_all {
        let ps = stats.get(&p.id);
        let activity_at = ps.and_then(|s| s.last_post).or(p.last_message_at).unwrap_or(p.updated_at);
        let ch = rank_algo::evaluate_channel(p, ps, now, &weights);
        if ch.qualified {
            channel_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: "channel".to_string(),
                score: ch.score,
                tie: (p.tgcred_score, p.quality_score, p.member_count as i64),
                snapshot: peer_snapshot_value(p, "channel", ch.score, None, Some(activity_at)),
                meta: json!({ "peer_id": p.id }),
            });
        }
        // C-4：群组榜用 Bot 群管的真实今日消息数；没有记录回退 3 天文档日均代理。
        let real_today = group_chat_ids
            .get(&p.id)
            .and_then(|cid| today_group_messages.get(cid))
            .copied();
        let daily = real_today
            .map(|c| c as f64)
            .or_else(|| window.get(&p.id).map(|w| w.posts as f64 / 3.0));
        let gr = rank_algo::evaluate_group(p, ps, daily, now, &weights);
        if gr.qualified {
            group_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: "group".to_string(),
                score: gr.score,
                tie: (p.online_count as f64, p.active_posters_ratio, p.member_count as i64),
                snapshot: peer_snapshot_value(p, "group", gr.score, None, Some(activity_at)),
                meta: json!({ "peer_id": p.id }),
            });
        }
        let e_since = p.tier_since;
        let nw = rank_algo::evaluate_newcomer(p, ps, now, &weights);
        if nw.qualified {
            let kind = if p.peer_type == "channel" { "channel" } else { "group" };
            newcomer_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: kind.to_string(),
                score: nw.score,
                tie: (
                    e_since.map(|t| t.timestamp() as f64).unwrap_or(0.0),
                    p.quality_score,
                    p.member_count as i64,
                ),
                snapshot: peer_snapshot_value(p, kind, nw.score, e_since, Some(activity_at)),
                meta: json!({ "peer_id": p.id, "tier_since": e_since.map(|t| t.to_rfc3339()) }),
            });
        }
    }
    sort_rank_candidates(&mut channel_cands);
    sort_rank_candidates(&mut group_cands);
    sort_rank_candidates(&mut newcomer_cands);

    // 视频候选：取最近 2000 条视频文档作为有界候选窗口（后续可换为 SQL 聚合）。
    const VIDEO_CANDIDATE_WINDOW: usize = 2000;
    let videos = st
        .engine
        .storage
        .list_documents_admin(&[DocKind::Video], VIDEO_CANDIDATE_WINDOW, 0)
        .await
        .unwrap_or_default();
    let mut video_cands: Vec<RankCandidate> = Vec::new();
    for d in &videos {
        let src = peers_by_id.get(&d.peer_id).copied();
        let src_q = src.map(|p| clamp01(sousou_algo::content_quality(p, stats.get(&p.id), now)));
        let ev = rank_algo::evaluate_video(d, src, src_q, &weights);
        if ev.qualified {
            let title = if d.title.trim().is_empty() {
                d.url.clone()
            } else {
                d.title.clone()
            };
            video_cands.push(RankCandidate {
                target: d.doc_id.clone(),
                title,
                kind: "video".to_string(),
                score: ev.score,
                tie: (d.views as f64, d.forwards as f64, d.clicks as i64),
                snapshot: video_snapshot_value(d, src, ev.score),
                meta: json!({ "doc_id": d.doc_id, "peer_id": d.peer_id, "url": d.url }),
            });
        }
    }
    sort_rank_candidates(&mut video_cands);

    let mut summary = RankingRecomputeSummary::default();
    for def in defs.iter().filter(|d| d.enabled) {
        let limit = def.limit_n.clamp(1, 200) as usize;
        let board = ranking_board_kind(def);
        let candidates: Option<&Vec<RankCandidate>> = match board {
            Some("channel") => Some(&channel_cands),
            Some("group") => Some(&group_cands),
            Some("video") => Some(&video_cands),
            Some("newcomer") => Some(&newcomer_cands),
            _ => None,
        };
        if let Some(cands) = candidates {
            let existing = st.engine.storage.list_ranking_entries(&def.key).await.unwrap_or_default();
            let dismissed: HashSet<String> = existing
                .iter()
                .filter(|e| e.hidden)
                .map(|e| e.target.clone())
                .collect();
            let eligible: Vec<&RankCandidate> = cands
                .iter()
                .filter(|c| !dismissed.contains(&c.target))
                .take(limit)
                .collect();
            let (upserted, pruned) = sync_algorithm_entries(st, &def.key, &eligible, now).await?;
            summary.entries_upserted += upserted;
            summary.entries_pruned += pruned;
            let candidate_snapshots: HashMap<String, Value> = eligible
                .iter()
                .map(|c| (c.target.clone(), c.snapshot.clone()))
                .collect();
            let entries = st.engine.storage.list_ranking_entries(&def.key).await.unwrap_or_default();
            let snapshot = snapshot_from_entries(
                &entries,
                limit,
                &candidate_snapshots,
                &peers_by_id,
                &peers_by_name,
            );
            st.engine.storage.save_ranking_snapshot(&def.key, &snapshot).await?;
            summary.recomputed += 1;
            continue;
        }

        // 自定义榜单 def：按 metric 做确定性排序（most_active / hot_updating / 默认质量+TGCred）。
        let branch = def.filter.get("branch").and_then(|v| v.as_str()).unwrap_or("all");
        let branch_of = |p: &TgPeer| -> &'static str {
            match p.peer_type.as_str() {
                "group" | "forum" => "group",
                "bot" => "bot",
                _ => "channel",
            }
        };
        let mut rows: Vec<&TgPeer> = peers_all
            .iter()
            .filter(|p| branch == "all" || branch_of(p) == branch)
            .filter(|p| p.is_indexed())
            .collect();
        match def.metric.as_str() {
            "most_active" => rows.sort_by(|a, b| {
                (b.online_count, b.avg_views.round() as i64, b.member_count)
                    .cmp(&(a.online_count, a.avg_views.round() as i64, a.member_count))
            }),
            "hot_updating" => rows.sort_by(|a, b| {
                (b.avg_views.round() as i64, b.member_count)
                    .cmp(&(a.avg_views.round() as i64, a.member_count))
            }),
            _ => rows.sort_by(|a, b| {
                let sa = a.quality_score * 0.5 + a.tgcred_score * 0.5;
                let sb = b.quality_score * 0.5 + b.tgcred_score * 0.5;
                sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
            }),
        }
        rows.truncate(limit);
        let items: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "rank": i + 1,
                    "peer_id": p.id,
                    "username": p.username,
                    "title": p.title,
                    "peer_type": p.peer_type,
                    "member_count": p.member_count,
                    "online_count": p.online_count,
                    "avg_views": p.avg_views,
                    "quality_score": p.quality_score,
                    "tgcred_score": p.tgcred_score,
                })
            })
            .collect();
        st.engine.storage.save_ranking_snapshot(&def.key, &Value::Array(items)).await?;
        summary.recomputed += 1;
    }
    Ok(summary)
}

pub(super) async fn recompute_rankings_admin(State(st): State<AdminState>) -> ApiResult {
    let summary = recompute_rankings(&st).await?;
    audit(
        &st,
        "ranking.recompute",
        "rankings",
        json!({
            "recomputed": summary.recomputed,
            "entries_upserted": summary.entries_upserted,
            "entries_pruned": summary.entries_pruned,
        }),
    )
    .await;
    Ok(Json(json!({
        "recomputed": summary.recomputed,
        "entries_upserted": summary.entries_upserted,
        "entries_pruned": summary.entries_pruned,
    })))
}

#[cfg(test)]
mod admission_weight_tests {
    use super::*;

    #[test]
    fn default_weights_are_valid_and_normalized() {
        let weights = default_algorithm_weights();
        validate_algorithm_weights(&weights).unwrap();
        assert!((weight(&weights["channel"], "quality", 0.0) + weight(&weights["channel"], "freshness", 0.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn invalid_weight_sum_is_rejected() {
        let mut weights = default_algorithm_weights();
        weights["channel"]["quality"] = json!(0.9);
        assert!(validate_algorithm_weights(&weights).is_err());
    }
}
