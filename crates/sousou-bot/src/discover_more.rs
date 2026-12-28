//! 「发现更多」顶部智能推荐位：统一项模型、候选池与轮次选择。
//!
//! 第一阶段接入 DiscoveryEngine：
//! - Providers：榜单实体（频道/群组/内容，来自四榜快照）+ 今日热搜关键词（补位）；
//! - Scoring/SlotPolicy：D4E3F2G1 分层 + 动态补位（未评级/关键词不占分层配额）；
//! - SessionCursor：换一批用持久化 session（round + seen_keys）做已看疲劳，不使用纯 hash 重抽。

use crate::context::CapabilityContext;
use sousou_core::{
    cursor_from_session, next_cursor, select_slots, ActorContext, AttributionLevel, ChatKind,
    DiscoverySessionCursor, EntityTier, EntryKind, HotWindow, IdentitySource,
    PipelineDegradation, ProductPipelineConfig, ProductPipelineReport, ProductSurface,
    RecommendationCandidate, TrafficEvent, TrafficRef, TRAFFIC_EVENT_IMPRESSION,
    VisibilityAction, VisibilityFlags, VisibilityPolicy,
};
use std::collections::HashMap;

/// 顶部推荐位每轮展示的候选数。
pub const DISCOVER_MORE_PAGE_SIZE: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverAction {
    /// 复用现有搜索流程：由渲染层生成 /start q_<token> 深链。
    SearchKeyword(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverRecommendation {
    pub stable_key: String,
    pub source: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub subtitle: Option<String>,
    pub action: DiscoverAction,
    /// 实体推荐对应的主体 ID；仅实体项有值（用于曝光/「不感兴趣」反馈回写）。
    pub peer_id: Option<i64>,
}

/// Provider：榜单实体（频道 / 群组 / 内容）候选。
/// 快照结构：peer_snapshot_value = {peer_id, username, title, tier, score, kind}；
/// video_snapshot_value = {doc_id, peer_id, title, score, ...}（无 tier，按未评级处理）。
async fn entity_candidates(
    ctx: &dyn CapabilityContext,
) -> (Vec<(RecommendationCandidate, &'static str, String)>, bool) {
    let mut out = Vec::new();
    let defs = match ctx.engine().storage.list_ranking_defs().await {
        Ok(defs) => defs,
        Err(_) => return (out, true),
    };
    let mut failed = false;
    for def in defs.into_iter().filter(|d| d.enabled) {
        let snap = match ctx.engine().storage.get_ranking_snapshot(&def.key).await {
            Ok(Some(snap)) => snap,
            Ok(None) => continue,
            Err(_) => {
                failed = true;
                continue;
            }
        };
        let Some(items) = snap.items.as_array() else { continue };
        let (source, icon): (&'static str, &'static str) = match def.key.as_str() {
            "channel" => ("ranking_channel", "📚"),
            "group" => ("ranking_group", "👥"),
            "newcomer" => ("ranking_newcomer", "🌟"),
            _ => ("ranking_content", "🎬"),
        };
        for (idx, item) in items.iter().take(30).enumerate() {
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if title.is_empty() {
                continue;
            }
            let is_nsfw = item.get("is_nsfw").and_then(|v| v.as_bool()).unwrap_or(false);
            let visibility = VisibilityPolicy::evaluate_flags(
                "bot_discovery",
                &VisibilityFlags {
                    adult: is_nsfw,
                    bot_profile: ctx.profile_mode(),
                    ..Default::default()
                },
            );
            if matches!(
                visibility.action,
                VisibilityAction::Hide | VisibilityAction::AgeGate
            ) {
                continue;
            }
            let peer_id = item.get("peer_id").and_then(|v| v.as_i64());
            let username = item.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let tier = item
                .get("tier")
                .and_then(|v| v.as_str())
                .map(EntityTier::from_tier_str)
                .unwrap_or(EntityTier::Unranked);
            let score = item.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let stable = match peer_id {
                Some(pid) => format!("entity:{}:{}", def.key, pid),
                None => format!("entity:{}:{}", def.key, title.to_lowercase()),
            };
            // 榜单内顺序为主，分数做微调，保证同层按榜单顺序
            let base_score = (30 - idx) as f64 * 0.05 + score * 0.0001;
            let subtitle = format!(
                "{} · {}",
                def.title,
                if tier.label().is_empty() { "-" } else { tier.label() }
            );
            let keyword = if !username.is_empty() { username.clone() } else { title.clone() };
            let cand = RecommendationCandidate {
                stable_key: stable,
                source: source.to_string(),
                kind: "entity".to_string(),
                title: title.clone(),
                subtitle: Some(subtitle),
                tier: Some(tier),
                base_score,
                category: None,
                peer_id,
            };
            out.push((cand, icon, keyword));
        }
    }
    (out, failed)
}

/// Provider：今日热搜关键词候选（补位；不套 D/E/F/G）。
async fn hot_keyword_candidates(
    ctx: &dyn CapabilityContext,
) -> (Vec<(RecommendationCandidate, &'static str)>, bool) {
    let data = crate::queries::hot_keywords(ctx.engine(), HotWindow::Today, 24).await;
    let failed = data.degradation.degraded;
    let out: Vec<(RecommendationCandidate, &'static str)> = data.keywords.into_iter()
        .map(|row| {
            let keyword = row.keyword.trim().to_string();
            let normalized = keyword.to_lowercase();
            let cand = RecommendationCandidate {
                stable_key: format!("hot_keyword:{}", normalized),
                source: "hot_keyword".to_string(),
                kind: "keyword".to_string(),
                title: keyword.clone(),
                subtitle: Some(format!("今日热搜 · {} 次", row.count)),
                tier: None,
                base_score: (row.count as f64).ln().max(0.0) * 0.2,
                category: None,
                peer_id: None,
            };
            (cand, "🔥")
        })
        .filter(|(c, _)| !c.title.is_empty())
        .collect();
    (out, failed)
}

/// 一轮推荐：实体按 D4E3F2G1 分层 + 动态补位；关键词只补位。
const DISCOVERY_FIXED_FALLBACKS: &[(&str, &str)] = &[
    ("热门", "✨"),
    ("最新", "🆕"),
    ("推荐", "⭐"),
];

fn fixed_fallback_candidates() -> Vec<(RecommendationCandidate, &'static str)> {
    DISCOVERY_FIXED_FALLBACKS
        .iter()
        .map(|(keyword, icon)| {
            let normalized = keyword.to_lowercase();
            (
                RecommendationCandidate {
                    stable_key: format!("fixed_fallback:{}", normalized),
                    source: "fixed_fallback".to_string(),
                    kind: "keyword".to_string(),
                    title: (*keyword).to_string(),
                    subtitle: Some("固定兜底".to_string()),
                    tier: None,
                    base_score: 0.0,
                    category: None,
                    peer_id: None,
                },
                *icon,
            )
        })
        .collect()
}

fn discovery_degradation(
    rankings_failed: bool,
    rankings_empty: bool,
    used_keywords: bool,
    hot_failed: bool,
    fixed_fallback: bool,
) -> PipelineDegradation {
    if fixed_fallback {
        PipelineDegradation::degraded("discovery_unavailable")
    } else if rankings_failed || rankings_empty {
        if used_keywords {
            PipelineDegradation::degraded("rankings_unavailable_hot_fallback")
        } else if rankings_failed {
            PipelineDegradation::degraded("rankings_unavailable")
        } else {
            PipelineDegradation::healthy()
        }
    } else if hot_failed && used_keywords {
        PipelineDegradation::degraded("hot_keywords_unavailable")
    } else {
        PipelineDegradation::healthy()
    }
}

/// Current persisted discovery round for the Bot discovery entity region.
pub async fn current_discovery_round(ctx: &dyn CapabilityContext, uid: i64) -> usize {
    let surface = ProductSurface::BotDiscoveryEntity.as_str();
    ctx.engine()
        .storage
        .get_user_session(uid, surface)
        .await
        .ok()
        .flatten()
        .map(|s| s.round)
        .unwrap_or(0)
}

/// Advance the persisted discovery round without generating a page. The
/// MenuDoc renderer re-runs the 推荐位 region producer with the new round.
pub async fn advance_discovery_round(ctx: &dyn CapabilityContext, uid: i64) -> usize {
    let surface = ProductSurface::BotDiscoveryEntity.as_str();
    let saved = ctx.engine().storage.get_user_session(uid, surface).await.ok().flatten();
    let next_round = saved.as_ref().map(|s| s.round).unwrap_or(0).saturating_add(1);
    let seen_keys = saved.map(|s| s.seen_keys).unwrap_or_default();
    let _ = ctx
        .engine()
        .storage
        .upsert_user_session(&sousou_core::UserSession {
            tg_user_id: uid,
            surface: surface.to_string(),
            round: next_round,
            seen_keys,
            updated_at: None,
        })
        .await;
    next_round
}

pub async fn recommendations_round(
    ctx: &dyn CapabilityContext,
    uid: i64,
    round: usize,
) -> (Vec<DiscoverRecommendation>, ProductPipelineReport) {
    let started = std::time::Instant::now();
    let surface = ProductSurface::BotDiscoveryEntity;
    let surface_key = surface.as_str();
    let saved = ctx
        .engine()
        .storage
        .get_user_session(uid, surface_key)
        .await
        .ok()
        .flatten();
    let cursor = match &saved {
        Some(s) => cursor_from_session(surface, round, &s.seen_keys),
        None => DiscoverySessionCursor {
            surface: surface_key.to_string(),
            round,
            ..Default::default()
        },
    };
    let profile = sousou_core::load_discovery_profile(ctx.engine().storage.as_ref(), uid).await;

    // 实体候选（带搜索词）
    let (entity_rows, rankings_failed) = entity_candidates(ctx).await;
    let entity_count = entity_rows.len();
    let rankings_empty = entity_rows.is_empty();
    let mut entity_cands: Vec<RecommendationCandidate> = entity_rows.iter().map(|(c, _, _)| c.clone()).collect();
    let mut keyword_by_key: HashMap<String, String> = entity_rows
        .iter()
        .map(|(c, _, kw)| (c.stable_key.clone(), kw.clone()))
        .collect();
    let mut icon_by_key: HashMap<String, &'static str> = entity_rows
        .iter()
        .map(|(c, icon, _)| (c.stable_key.clone(), *icon))
        .collect();

    let slot_cfg = ProductPipelineConfig::bot_discovery(
        sousou_core::load_tier_quotas(ctx.engine().storage.as_ref()).await,
    );
    let picked_entities = select_slots(
        std::mem::take(&mut entity_cands),
        &profile,
        &cursor,
        &slot_cfg,
    );

    let mut picked: Vec<RecommendationCandidate> = picked_entities;
    let mut used_keywords = false;
    let mut hot_failed = false;
    if picked.len() < DISCOVER_MORE_PAGE_SIZE {
        let (keywords, failed) = hot_keyword_candidates(ctx).await;
        hot_failed = failed;
        used_keywords = !keywords.is_empty();
        let mut kw: Vec<RecommendationCandidate> = keywords.iter().map(|(c, _)| c.clone()).collect();
        kw.sort_by(|a, b| b.base_score.total_cmp(&a.base_score).then_with(|| a.stable_key.cmp(&b.stable_key)));
        for c in kw {
            if picked.len() >= DISCOVER_MORE_PAGE_SIZE {
                break;
            }
            if !picked.iter().any(|p| p.stable_key == c.stable_key) {
                picked.push(c);
            }
        }
        for (c, icon) in keywords {
            icon_by_key.entry(c.stable_key.clone()).or_insert(icon);
        }
    }
    let mut fixed_fallback = false;
    if picked.is_empty() {
        for (cand, icon) in fixed_fallback_candidates() {
            icon_by_key.insert(cand.stable_key.clone(), icon);
            picked.push(cand);
        }
        fixed_fallback = true;
    }
    picked.truncate(DISCOVER_MORE_PAGE_SIZE);

    // 曝光回写：本轮实际展示的实体逐条记 impression（统一 traffic_events，预览/无真实用户不写）。
    if !ctx.preview() && uid > 0 {
        let actor = ActorContext {
            tg_user_id: Some(uid),
            identity_source: IdentitySource::BotApi,
            bot_id: ctx.bot_id(),
            bot_username: ctx.bot_username().to_string(),
            chat_id: None,
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::BotPrivate,
            display_name: String::new(),
        };
        let mut rank = 0i32;
        let mut events = Vec::new();
        for c in picked.iter().filter(|c| c.kind == "entity") {
            let Some(peer_id) = c.peer_id else { continue };
            rank += 1;
            let mut event =
                TrafficEvent::new(TRAFFIC_EVENT_IMPRESSION, &actor, &TrafficRef::default())
                    .with_attribution(AttributionLevel::Direct)
                    .with_surface("bot_discovery")
                    .with_target("peer", peer_id.to_string(), "")
                    .with_placed("discovery_top", Some(rank));
            event.meta = serde_json::json!({ "stable_key": c.stable_key, "round": round });
            events.push(event);
        }
        if !events.is_empty() {
            let _ = ctx.engine().storage.record_traffic_events(&events).await;
        }
    }

    // 写回会话：记录已看 keys/主体（换一批的轮次由回调传入 round）
    let next = next_cursor(surface, &cursor, &picked);
    let _ = ctx
        .engine()
        .storage
        .upsert_user_session(&sousou_core::UserSession {
            tg_user_id: uid,
            surface: surface_key.to_string(),
            round,
            seen_keys: next.seen_keys.clone(),
            updated_at: None,
        })
        .await;

    let degradation = discovery_degradation(
        rankings_failed,
        rankings_empty,
        used_keywords,
        hot_failed,
        fixed_fallback,
    );
    sousou_core::record_discovery_observation(
        surface.as_str(),
        &degradation,
        rankings_failed,
        hot_failed,
        fixed_fallback,
    );
    let report = ProductPipelineReport::new(surface, degradation).with_stage(
        "candidates",
        entity_count,
        picked.len(),
        started.elapsed().as_micros() as u64,
    );
    let items = picked
        .into_iter()
        .map(|c| {
            let icon = icon_by_key.get(&c.stable_key).copied().unwrap_or("✨");
            let keyword = if c.kind == "entity" {
                keyword_by_key.remove(&c.stable_key).unwrap_or_else(|| c.title.clone())
            } else {
                c.title.clone()
            };
            DiscoverRecommendation {
                stable_key: c.stable_key.clone(),
                source: if c.kind == "entity" {
                    "ranking_entity"
                } else if c.source == "fixed_fallback" {
                    "fixed_fallback"
                } else {
                    "hot_keyword"
                },
                icon,
                title: c.title.clone(),
                subtitle: c.subtitle.clone(),
                action: DiscoverAction::SearchKeyword(keyword),
                peer_id: if c.kind == "entity" { c.peer_id } else { None },
            }
        })
        .collect();
    (items, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_and_keyword_candidates_share_one_model() {
        let c = RecommendationCandidate {
            stable_key: "entity:channel:-1".into(),
            source: "ranking_channel".into(),
            kind: "entity".into(),
            title: "频道A".into(),
            subtitle: None,
            tier: Some(EntityTier::D),
            base_score: 1.0,
            category: None,
            peer_id: Some(-1),
        };
        assert_eq!(c.kind, "entity");
        assert_eq!(EntityTier::from_tier_str("d"), EntityTier::D);
        assert_eq!(EntityTier::from_tier_str(""), EntityTier::Unranked);
    }
    #[test]
    fn fixed_fallback_candidates_are_always_available() {
        let items = fixed_fallback_candidates();
        assert!(!items.is_empty());
        let keys: std::collections::HashSet<&str> =
            items.iter().map(|(c, _)| c.stable_key.as_str()).collect();
        assert_eq!(keys.len(), items.len());
        assert!(items.iter().all(|(c, _)| c.source == "fixed_fallback"));
    }

    #[test]
    fn discovery_degradation_chain_is_explicit() {
        let rankings = discovery_degradation(true, true, true, false, false);
        assert!(rankings.degraded);
        assert_eq!(
            rankings.reason.as_deref(),
            Some("rankings_unavailable_hot_fallback")
        );

        let hot = discovery_degradation(false, false, true, true, false);
        assert!(hot.degraded);
        assert_eq!(hot.reason.as_deref(), Some("hot_keywords_unavailable"));

        let fixed = discovery_degradation(true, true, false, true, true);
        assert!(fixed.degraded);
        assert_eq!(fixed.reason.as_deref(), Some("discovery_unavailable"));

        let healthy = discovery_degradation(false, false, false, false, false);
        assert!(!healthy.degraded);
    }
}
