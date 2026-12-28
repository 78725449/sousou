//! Stage 5 白盒排序：`ScoringPolicy`（相关性门禁 + HeavyRanker + 分层排序）、
//! `Rescorer` 端口与 `ScoringOutcome`。

use async_trait::async_trait;
use chrono::Utc;
use sousou_core::*;
use std::collections::HashMap;
use std::sync::Arc;

use super::FeatureBundle;

pub struct ScoringOutcome {
    pub scored_hits: Vec<RankedHit>,
    pub tier_by_doc: HashMap<String, u8>,
}

/// B13：重排上下文与 `Rescorer` 端口。默认不注入任何 rescorer，保持原打分 golden。
pub struct RescoreContext<'a> {
    pub req: &'a SearchRequest,
    pub hydrated: &'a HydratedQuery,
    pub features: &'a FeatureBundle,
    pub weights: &'a RankingWeights,
    pub config: &'a ProductPipelineConfig,
}

#[async_trait]
pub trait Rescorer: Send + Sync {
    async fn rescore(&self, ctx: &RescoreContext<'_>, hit: &mut RankedHit);
}
/// `ScoringPolicy::rank` 的输入（§5.3 T4：8 个位置参数收 struct）。
pub struct ScoringRequest<'a> {
    pub storage: &'a dyn StorageRepository,
    pub weights: &'a RankingWeights,
    pub req: &'a SearchRequest,
    pub hydrated: &'a HydratedQuery,
    pub features: &'a FeatureBundle,
    pub visible_candidates: Vec<RecalledCandidate>,
    pub config: &'a ProductPipelineConfig,
    pub rescorers: &'a [Arc<dyn Rescorer>],
}

/// ScoringPolicy：相关性门禁 + 白盒 HeavyRanker（RRF / BM25 / 向量 / TGCred / 质量 /
/// 互动 / 新鲜度 / 贝叶斯 CTR / 亲和 / 关键词目标 / 惩罚）+ 分层排序。
pub struct ScoringPolicy;

impl ScoringPolicy {
    pub async fn rank(args: ScoringRequest<'_>) -> ScoringOutcome {
        let ScoringRequest {
            storage,
            weights,
            req,
            hydrated,
            features,
            visible_candidates,
            config,
            rescorers,
        } = args;
        let mut visible_candidates = visible_candidates;
        let max_bm25 = visible_candidates
            .iter()
            .map(|c| c.lexical_score)
            .fold(0.0f64, f64::max)
            .max(1e-6);
        let w = weights;

        // Relevance gate: quality signals only order results that actually match.
        let code_hit = |doc: &IndexedDocument| {
            !hydrated.extracted_codes.is_empty()
                && hydrated
                    .extracted_codes
                    .iter()
                    .any(|qc| doc.media_codes.iter().any(|dc| dc.eq_ignore_ascii_case(qc)))
        };
        visible_candidates.retain(|c| {
            let lexical_ok = c.lexical_rank.is_some() && c.lexical_score / max_bm25 >= w.min_relative_bm25;
            let vector_ok = c.vector_score >= w.min_vector_similarity;
            lexical_ok || vector_ok || code_hit(&c.document)
        });

        // R-21: exact-keyword targets (paid placement + manual sort) boost matching peers.
        let keyword_targets: HashMap<i64, (bool, i32)> = match storage.find_keyword(req.raw_query.trim()).await {
            Ok(Some(kw)) => {
                let _ = storage.bump_keyword_search(&kw.title).await;
                storage
                    .list_keyword_targets(&kw.title)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| (t.peer_id, (t.paid_until.is_some_and(|u| u > Utc::now()), t.sort)))
                    .collect()
            }
            _ => HashMap::new(),
        };

        let now = Utc::now();
        let rescore_ctx = RescoreContext {
            req,
            hydrated,
            features,
            weights: w,
            config,
        };
        let mut scored_hits: Vec<RankedHit> = Vec::with_capacity(visible_candidates.len());
        let mut tier_by_doc: HashMap<String, u8> = HashMap::with_capacity(visible_candidates.len());

        for cand in visible_candidates {
            let doc = cand.document;
            let peer = features.peers.get(&doc.peer_id);
            tier_by_doc.insert(doc.doc_id.clone(), peer.map(|p| p.search_tier_rank()).unwrap_or(0));
            let peer_tgcred = peer.map(|p| p.tgcred_score).unwrap_or(0.18);
            let peer_members = peer.map(|p| p.member_count).unwrap_or(0);
            let impersonation_warning = peer.map(|p| p.impersonation_risk).unwrap_or(false);

            // R-21 keyword-target boost: paid placement adds the full weight; manual sort
            // contributes up to the same amount scaled by sort/100.
            let (kw_paid, kw_sort) = keyword_targets.get(&doc.peer_id).copied().unwrap_or((false, 0));
            let keyword_boost = if kw_paid || kw_sort > 0 {
                let mut b = 0.0;
                if kw_sort > 0 {
                    b += w.keyword_target_weight * (kw_sort.min(100) as f64 / 100.0);
                }
                if kw_paid {
                    b += w.keyword_target_weight;
                }
                b
            } else {
                0.0
            };

            // Reciprocal Rank Fusion baseline
            let rrf_lex = cand.lexical_rank.map(|r| 1.0 / (60.0 + r as f64)).unwrap_or(0.0);
            let rrf_vec = cand.vector_rank.map(|r| 1.0 / (60.0 + r as f64)).unwrap_or(0.0);
            let rrf_base = (rrf_lex + rrf_vec) * 15.0;

            // Exact MediaCode match boost (e.g. SSNI-888 / FC2-PPV-3192841)
            let has_exact_code_hit = code_hit(&doc);
            let media_code_exact_boost = if has_exact_code_hit {
                w.media_code_exact_boost
            } else {
                0.0
            };

            let norm_bm25 = (cand.lexical_score / max_bm25).clamp(0.0, 1.0);
            let bm25_component = norm_bm25 * w.bm25_weight;
            let vector_component = cand.vector_score.clamp(0.0, 1.0) * w.vector_weight;
            let tgcred_component = peer_tgcred.clamp(0.0, 1.0) * w.tgcred_weight;

            // Video full-feature quality vs 30s VIP bait penalty
            let vid_eval = crate::vertical::current().quality(doc.doc_kind, &doc.title, &doc.body, &doc.media_meta);
            let video_quality_component = vid_eval.quality_score * w.video_quality_weight;
            let bait_clip_penalty = if vid_eval.is_bait_clip {
                w.bait_clip_penalty
            } else {
                0.0
            };

            // Organic engagement (log-scaled views + forwards + subscribers)
            let eng_raw = ((doc.views.max(0) as f64 + 1.0).ln() / 12.0
                + (doc.forwards.max(0) as f64 + 1.0).ln() / 10.0
                + (peer_members.max(0) as f64 + 1.0).ln() / 14.0)
                / 3.0;
            let engagement_component = eng_raw.clamp(0.0, 1.0) * w.engagement_weight;
            let quality_component = peer.map(|p| p.quality_score).unwrap_or(0.4).clamp(0.0, 1.0) * w.quality_weight;

            // Personal taste: adult results shift with what this user has shown they want.
            let adult_result = doc.is_nsfw || peer.is_some_and(|p| p.is_nsfw);
            let interest_component = if adult_result {
                let taste = (hydrated.adult_affinity.unwrap_or(0.5) - 0.5) * 2.0 * w.adult_interest_weight;
                if hydrated.inferred_nsfw_intent { taste.max(0.0) } else { taste }
            } else {
                0.0
            };

            // Exponential half-life freshness decay
            let age_hours = (now - doc.published_at).num_minutes().max(0) as f64 / 60.0;
            let lambda = std::f64::consts::LN_2 / w.freshness_half_life_hours.max(1.0);
            let freshness_component = (-lambda * age_hours).exp() * w.freshness_weight;

            // Bayesian smoothed CTR: (clicks + alpha * prior) / (impressions + alpha)
            let bayesian_ctr = (doc.clicks as f64 + 20.0 * 0.04) / (doc.impressions as f64 + 20.0);
            let bayesian_ctr_component = (bayesian_ctr * 4.0).clamp(0.0, 1.0) * w.bayesian_ctr_weight;

            // Mild user category affinity boost
            let affinity = hydrated
                .user_category_affinity
                .get(&doc.doc_kind)
                .copied()
                .unwrap_or(0.0);
            let user_affinity_component = affinity * w.user_affinity_weight;

            let impersonation_penalty = if impersonation_warning {
                w.impersonation_scam_penalty
            } else {
                0.0
            };

            let seen_doc = features.seen_doc_ids.contains(&doc.doc_id);
            let seen_peer = features.seen_peer_ids.contains(&doc.peer_id);
            let seen_factor = if seen_doc {
                config.seen_penalty
            } else if seen_peer {
                config.seen_peer_penalty
            } else {
                1.0
            };
            let explore = req.tg_user_id.is_some()
                && !seen_doc
                && !seen_peer
                && exploration_unit(req.tg_user_id.unwrap_or(0), &doc.doc_id)
                    < config.exploration_ratio;
            let relevance_score = ((rrf_base
                + media_code_exact_boost
                + bm25_component
                + vector_component
                + tgcred_component
                + video_quality_component
                + engagement_component
                + quality_component
                + interest_component
                + freshness_component
                + bayesian_ctr_component
                + user_affinity_component
                + keyword_boost
                - impersonation_penalty
                - bait_clip_penalty)
                .max(0.001)
                * seen_factor)
                + if explore { config.exploration_boost } else { 0.0 };

            let final_score = match req.sort_mode {
                SortMode::Relevance => relevance_score,
                SortMode::Newest => {
                    doc.published_at.timestamp() as f64 / 1_000_000_000.0 + relevance_score * 0.01
                }
                SortMode::Popular => {
                    (doc.views as f64 + 1.0).ln() + peer_tgcred * 2.0 - bait_clip_penalty * 4.0
                }
            };

            let breakdown = if req.explain {
                Some(ScoreBreakdown {
                    rrf_base,
                    media_code_exact_boost,
                    bm25_component,
                    vector_component,
                    tgcred_component,
                    video_quality_component,
                    engagement_component,
                    quality_component,
                    interest_component,
                    freshness_component,
                    bayesian_ctr_component,
                    user_affinity_component,
                    impersonation_penalty,
                    bait_clip_penalty,
                    keyword_boost,
                    final_score,
                })
            } else {
                None
            };

            let mut hit = RankedHit {
                document: doc,
                peer_tgcred,
                peer_member_count: peer_members,
                impersonation_warning,
                is_short_preview_clip: vid_eval.is_short_preview,
                folded_similar_count: 0,
                score: final_score,
                breakdown,
            };
            for rescorer in rescorers {
                rescorer.rescore(&rescore_ctx, &mut hit).await;
            }
            if let Some(breakdown) = hit.breakdown.as_mut() {
                breakdown.final_score = hit.score;
            }
            scored_hits.push(hit);
        }

        scored_hits.sort_by(|a, b| {
            let ta = tier_by_doc.get(&a.document.doc_id).copied().unwrap_or(0);
            let tb = tier_by_doc.get(&b.document.doc_id).copied().unwrap_or(0);
            tb.cmp(&ta)
                .then_with(|| b.score.total_cmp(&a.score))
                .then_with(|| a.document.doc_id.cmp(&b.document.doc_id))
        });

        ScoringOutcome {
            scored_hits,
            tier_by_doc,
        }
    }
}

pub(super) fn exploration_unit(uid: i64, doc_id: &str) -> f64 {
    let mut h = (uid as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ 0x517cc1b727220a95;
    for byte in doc_id.as_bytes() {
        h ^= *byte as u64;
        h = h.wrapping_mul(0x100000001b3).rotate_left(7);
    }
    (h % 10_000) as f64 / 10_000.0
}
