//! 四榜算法重算：候选生成、`ranking_entries` 同步、快照生成与写入。
//!
//! 从 `console::rankings` 抽出的「落库/批量重算」一半（打分纯函数在
//! `ranking_weights.rs`，后台 CRUD 端点仍在 `rankings.rs`）。
//! `recompute_rankings` / `expire_newcomer_tiers` / `RankingRecomputeSummary`
//! 仍由 `rankings::` re-export，对外路径不变。

use super::ranking_weights::{
    clamp01, load_algorithm_weights, ranking_weights_from_value,
};
use super::audit;
use super::{ApiResult};
use axum::extract::State;
use axum::Json;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use sousou_algo::rankings as rank_algo;
use sousou_core::*;
use crate::AdminState;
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
