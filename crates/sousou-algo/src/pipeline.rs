use crate::ads::AdAuctionEngine;
use crate::query::QueryHydrator;
use crate::simhash::hamming_distance;
use chrono::Utc;
use futures::future::join_all;
use sousou_core::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

/// Twitter `Home-Mixer` inspired 7-stage asynchronous retrieval & ranking pipeline:
/// 1. QueryHydrator -> 2. CandidateSources (Tantivy + Qdrant) -> 3. FeatureHydrator
/// -> 4. VisibilityFilter -> 5. HeavyRanker (White-box) -> 6. DiversitySelector -> 7. SideEffects
pub struct HomeMixerPipeline {
    hydrator: QueryHydrator,
    sources: Vec<Arc<dyn CandidateSource>>,
    storage: Arc<dyn StorageRepository>,
    ads: AdAuctionEngine,
    weights: SharedWeights,
}

impl HomeMixerPipeline {
    pub fn new(
        storage: Arc<dyn StorageRepository>,
        embedder: Option<Arc<dyn Embedder>>,
        sources: Vec<Arc<dyn CandidateSource>>,
        weights: SharedWeights,
    ) -> Self {
        let hydrator = QueryHydrator::new(storage.clone(), embedder);
        let ads = AdAuctionEngine::new(storage.clone());
        Self {
            hydrator,
            sources,
            storage,
            ads,
            weights,
        }
    }

    pub async fn execute(&self, req: SearchRequest) -> Result<SearchResponse> {
        let started = Instant::now();
        let page = req.page.max(1);
        let page_size = req.page_size.clamp(1, 30);

        // Stage 1: Query Hydration (CJK normalization, MediaCode extraction, synonym expansion, vector)
        let hydrated = self.hydrator.hydrate(&req).await?;

        // Stage 2: Parallel Multi-Source Candidate Retrieval (Earlybird Tantivy + TwHIN Qdrant)
        let recall_limit = (page * page_size * 8).clamp(80, 400);
        let futs = self
            .sources
            .iter()
            .map(|src| src.retrieve(&hydrated, &req, recall_limit));
        let source_batches = join_all(futs).await;

        let mut merged: HashMap<String, RecalledCandidate> = HashMap::new();
        for batch in source_batches.into_iter().flatten() {
            for cand in batch {
                merged
                    .entry(cand.document.doc_id.clone())
                    .and_modify(|existing| {
                        if cand.lexical_rank.is_some() {
                            existing.lexical_rank = cand.lexical_rank;
                            existing.lexical_score = existing.lexical_score.max(cand.lexical_score);
                        }
                        if cand.vector_rank.is_some() {
                            existing.vector_rank = cand.vector_rank;
                            existing.vector_score = existing.vector_score.max(cand.vector_score);
                        }
                    })
                    .or_insert(cand);
            }
        }

        // Stage 3: Feature Hydration (Peer TGCred, subscriber count, scam impersonation flag)
        let peer_ids: Vec<i64> = merged
            .values()
            .map(|c| c.document.peer_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let peers_map = self.storage.get_peers_batch(&peer_ids).await?;
        // One blacklist lookup for all candidate peers, not one per candidate.
        let mut peer_keys: Vec<(i64, Option<String>)> = Vec::new();
        let mut seen_peers = std::collections::HashSet::new();
        for cand in merged.values() {
            if seen_peers.insert(cand.document.peer_id) {
                peer_keys.push((cand.document.peer_id, cand.document.peer_username.clone()));
            }
        }
        let blacklisted = self.storage.blacklisted_peers(&peer_keys).await.unwrap_or_default();

        // Stage 4: Visibility & Vertical Sub-Filter (Blacklist + Safe-iOS + Video [>15m / 4K / Sub])
        let mut visible_candidates = Vec::with_capacity(merged.len());
        let mut safe_ios_filtered_count = 0usize;

        for (_, cand) in merged {
            let doc = &cand.document;
            if let Some(peer) = peers_map.get(&doc.peer_id) {
                // Only `active` peers are searchable: blacklisted (taken down), pending
                // (held by curation for review) and dead (retired) peers stay hidden.
                if matches!(peer.status.as_str(), "blacklisted" | "pending" | "dead") {
                    continue;
                }
            }
            if blacklisted.contains(&doc.peer_id) {
                continue;
            }

            if let Some(forced_uname) = &hydrated.forced_peer_username {
                let matches_uname = doc
                    .peer_username
                    .as_ref()
                    .map(|u| u.eq_ignore_ascii_case(forced_uname))
                    .unwrap_or(false);
                if !matches_uname {
                    continue;
                }
            }

            if let Some(cat) = req.category_filter {
                if doc.doc_kind != cat {
                    continue;
                }
            }

            // Normalized result branches: channel / group / content
            if let Some(branch) = req.branch() {
                if doc.doc_kind.branch() != branch {
                    continue;
                }
            }

            // Content sub-type facet: facets["kind"] = video|photo|audio|file|article|post|sticker|bot
            if let Some(kind) = req.kind_filter() {
                if doc.doc_kind != kind {
                    continue;
                }
            }

            // 🔞/🔄 过滤 toggle: hide documents that carry minor-age signals.
            if req.minor_filter {
                let text = format!("{} {}", doc.title, doc.body);
                let compact: String = text
                    .to_lowercase()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if crate::video_vertical::explicit_minor_age(&compact).is_some()
                    || crate::video_vertical::SafetySentinel::needs_age_review(&text).is_some()
                {
                    continue;
                }
            }

            // Safe-iOS bot protection: shield main bot from explicit NSFW items
            let adult_peer = peers_map.get(&doc.peer_id).is_some_and(|p| p.is_nsfw);
            if req.bot_profile == BotProfileMode::SafeIos && (doc.is_nsfw || adult_peer) {
                safe_ios_filtered_count += 1;
                continue;
            }

            // Targeted vertical sub-filters (generic facets; legacy `video_filter` fallback)
            if let Some(code) = req.facet_code("video") {
                if !crate::vertical::current().matches_filter(doc, code) {
                    continue;
                }
            }

            visible_candidates.push(cand);
        }

        // Stage 5: Light RRF + White-box Heavy Ranker
        let max_bm25 = visible_candidates
            .iter()
            .map(|c| c.lexical_score)
            .fold(0.0f64, f64::max)
            .max(1e-6);

        let w = self.weights.read().clone();

        // Relevance gate: quality signals (TGCred, engagement, freshness...) only order
        // results that actually match. A candidate must match the query lexically with
        // reasonable strength, hit a media code exactly, or be a strong semantic neighbour;
        // weak partial matches and noise from the vector recall are dropped rather than
        // padded into the page.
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
        let keyword_targets: HashMap<i64, (bool, i32)> = match self.storage.find_keyword(req.raw_query.trim()).await {
            Ok(Some(kw)) => {
                let _ = self.storage.bump_keyword_search(&kw.title).await;
                self.storage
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
        let mut scored_hits: Vec<RankedHit> = Vec::with_capacity(visible_candidates.len());
        let mut tier_by_doc: HashMap<String, u8> = HashMap::with_capacity(visible_candidates.len());

        for cand in visible_candidates {
            let doc = cand.document;
            let peer = peers_map.get(&doc.peer_id);
            // G/F 未收录档位仍然可被搜到，但永远排在已收录（D/E，同权）之后。
            tier_by_doc.insert(doc.doc_id.clone(), peer.map(|p| p.search_tier_rank()).unwrap_or(2));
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
            // Adult content is never a penalty by itself, and an adult search wants it.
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

            let relevance_score = (rrf_base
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
                .max(0.001);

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

            scored_hits.push(RankedHit {
                document: doc,
                peer_tgcred,
                peer_member_count: peer_members,
                impersonation_warning,
                is_short_preview_clip: vid_eval.is_short_preview,
                folded_similar_count: 0,
                score: final_score,
                breakdown,
            });
        }

        scored_hits.sort_by(|a, b| {
            let ta = tier_by_doc.get(&a.document.doc_id).copied().unwrap_or(2);
            let tb = tier_by_doc.get(&b.document.doc_id).copied().unwrap_or(2);
            tb.cmp(&ta).then_with(|| b.score.total_cmp(&a.score))
        });

        // Stage 6: DiversitySelector (Text SimHash folding + MediaContentHash folding + per-peer cap)
        let mut selected: Vec<RankedHit> = Vec::new();
        let mut peer_page_counts: HashMap<i64, usize> = HashMap::new();

        'cand_loop: for hit in scored_hits {
            // 6a. Cross-channel clone folding (SimHash Hamming <= threshold OR identical video fingerprint)
            for primary in &mut selected {
                let text_clone = hit.document.simhash != 0
                    && primary.document.simhash != 0
                    && hamming_distance(hit.document.simhash, primary.document.simhash)
                        <= w.simhash_hamming_threshold;

                let same_video_source = hit.document.media_fingerprint != 0
                    && hit.document.media_fingerprint == primary.document.media_fingerprint;

                if text_clone || same_video_source {
                    primary.folded_similar_count += 1;
                    continue 'cand_loop;
                }
            }

            // 6b. Per-peer diversity cap within each page bucket
            if hydrated.forced_peer_username.is_none() {
                let page_bucket = selected.len() / page_size;
                // Key by (page_bucket, peer_id) conceptually; reset map per page boundary
                let key = (page_bucket as i64) * 1_000_000_000_000 + hit.document.peer_id.abs();
                let count = peer_page_counts.entry(key).or_insert(0);
                if *count >= w.max_per_peer_per_page {
                    continue;
                }
                *count += 1;
            }

            selected.push(hit);
        }

        // ---- P3: aggregate ("federated") results, appended AFTER own results ----
        // Underlying order: ads (top_ad slot) -> own hits -> deduped snapshot items.
        // The merged list is ONE flat stream (no visible section): pagination slices it as a whole.
        if sousou_core::federation_enabled() {
            if let Ok(Some((snap, items))) = self.storage.latest_keyword_snapshot(&req.raw_query).await {
                let own_usernames: HashSet<String> = selected
                    .iter()
                    .filter_map(|h| h.document.peer_username.as_ref())
                    .map(|u| u.trim_start_matches('@').to_ascii_lowercase())
                    .collect();
                // Aggregate items are channel/group cards: never part of the `content` branch,
                // and excluded whenever a content-kind facet is selected.
                let excludes_aggregate = req.branch() == Some("content") || req.kind_filter().is_some();
                if !excludes_aggregate {
                    let branch_filter = req.branch();
                    let mut seen: HashSet<String> = HashSet::new();
                    for item in items {
                        let uname = item.username.trim().trim_start_matches('@').to_ascii_lowercase();
                        if uname.is_empty() || !seen.insert(uname.clone()) {
                            continue;
                        }
                        if own_usernames.contains(&uname) {
                            continue;
                        }
                        let kind_l = item.kind.to_ascii_lowercase();
                        let item_branch = if kind_l == "group" || kind_l == "forum" { "group" } else { "channel" };
                        if let Some(b) = branch_filter {
                            if item_branch != b {
                                continue;
                            }
                        }
                        // Already-collected peers never show up as federated.
                        if self
                            .storage
                            .find_peer_by_username(&uname)
                            .await
                            .ok()
                            .flatten()
                            .is_some()
                        {
                            continue;
                        }
                        let now = Utc::now();
                        let doc_kind = if item_branch == "group" { DocKind::Group } else { DocKind::Channel };
                        let doc = IndexedDocument {
                            doc_id: format!("fed:{}:{}", snap.id, item.position),
                            doc_kind,
                            peer_id: 0,
                            peer_username: Some(uname.clone()),
                            peer_title: item.title.clone(),
                            message_id: None,
                            url: format!("https://t.me/{uname}"),
                            title: item.title.clone(),
                            body: String::new(),
                            media_codes: Vec::new(),
                            media_meta: MediaMeta::default(),
                            media_fingerprint: 0,
                            is_nsfw: false,
                            has_vector: false,
                            views: 0,
                            forwards: 0,
                            replies: 0,
                            impressions: 0,
                            clicks: 0,
                            simhash: 0,
                            published_at: now,
                            indexed_at: now,
                        };
                        selected.push(RankedHit {
                            document: doc,
                            peer_tgcred: 0.0,
                            peer_member_count: item.member_count,
                            impersonation_warning: false,
                            is_short_preview_clip: false,
                            folded_similar_count: 0,
                            score: 0.0,
                            breakdown: None,
                        });
                    }
                }
            }
        }

        let total_candidates = selected.len();
        let start_idx = (page - 1) * page_size;
        let has_next_page = total_candidates > start_idx + page_size;
        let page_hits: Vec<RankedHit> = selected
            .into_iter()
            .skip(start_idx)
            .take(page_size)
            .collect();

        // Stage 7: SideEffects (Ad Auction, Keyword Rank Ads, Impressions, Search Log)
        let keyword_norm = normalize_keyword(&req.raw_query);
        let (top_ad, button_sponsor) = if page == 1 {
            self.ads.select_ads(&hydrated, req.bot_profile).await
        } else {
            (None, None)
        };

        // 用户搜索后：以命中的首条内容所属分类决定该关键词的内容分类（hot_keyword_meta.category_id）。
        if req.record_search_log && page == 1 {
            let keyword = req.raw_query.trim();
            if !keyword.is_empty() {
                if let Some(hit) = page_hits.first() {
                    let peer_id = hit.document.peer_id;
                    let mut category_id = self
                        .storage
                        .peer_hot_categories(&[peer_id])
                        .await
                        .ok()
                        .and_then(|mut map| map.remove(&peer_id).flatten());
                    if category_id.is_none() && hit.document.is_nsfw {
                        if let Ok(cats) = self.storage.list_hot_categories().await {
                            category_id = cats
                                .into_iter()
                                .find(|c| c.name == "成人内容")
                                .map(|c| c.id);
                        }
                    }
                    let existing = self
                        .storage
                        .list_hot_keyword_meta(5000)
                        .await
                        .unwrap_or_default();
                    let lower = normalize_keyword(keyword);
                    if let Some(current) = existing
                        .iter()
                        .find(|m| normalize_keyword(&m.keyword) == lower)
                    {
                        if current.category_id != category_id {
                            let mut meta = current.clone();
                            meta.category_id = category_id;
                            let _ = self.storage.upsert_hot_keyword_meta(&meta).await;
                        }
                    } else if let Some(cat_id) = category_id {
                        let _ = self
                            .storage
                            .upsert_hot_keyword_meta(&HotKeywordMeta {
                                keyword: keyword.to_string(),
                                category_id: Some(cat_id),
                                enabled: true,
                                sort: 0,
                            })
                            .await;
                    }
                }
            }
        }

        let shown_ids: Vec<String> = page_hits.iter().map(|h| h.document.doc_id.clone()).collect();
        let _ = self.storage.record_impressions(&shown_ids).await;

        let event_entry_kind = if req.entry_kind.trim().is_empty() {
            EntryKind::Legacy.as_str().to_string()
        } else {
            req.entry_kind.trim().to_string()
        };
        let event_identity = if req.identity_source.trim().is_empty() {
            IdentitySource::Unknown.as_str().to_string()
        } else {
            req.identity_source.trim().to_string()
        };
        let event_bot = req.bot_username.trim();
        let event_bot = if event_bot.is_empty() { "unknown" } else { event_bot };
        let event_attribution = if req.tg_user_id.is_some()
            && (req.search_task_id.is_some() || req.traffic_token.is_some())
        {
            AttributionLevel::Direct.as_str().to_string()
        } else {
            AttributionLevel::Unknown.as_str().to_string()
        };
        let mut events: Vec<TrafficEvent> = Vec::new();
        // 自然结果曝光也进入统一事件流；同一 search_task 重跑聚合时由 dedupe_key 幂等。
        if page == 1 {
            for hit in &page_hits {
                let doc = &hit.document;
                let mut event = TrafficEvent {
                    event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
                    occurred_at: Some(Utc::now()),
                    received_at: Some(Utc::now()),
                    tg_user_id: req.tg_user_id,
                    identity_source: event_identity.clone(),
                    traffic_token: req.traffic_token.clone(),
                    search_task_id: req.search_task_id,
                    entry_kind: event_entry_kind.clone(),
                    surface: "search_results".to_string(),
                    bot_username: event_bot.to_string(),
                    source_chat_id: req.source_group_id,
                    source_group_id: req.source_group_id,
                    target_kind: "doc".to_string(),
                    target_ref: doc.doc_id.clone(),
                    target_url: doc.url.clone(),
                    query_norm: keyword_norm.clone(),
                    attribution_level: event_attribution.clone(),
                    ..TrafficEvent::default()
                };
                if let Some(task_id) = req.search_task_id {
                    event = event.with_dedupe(format!("imp:doc:{task_id}:{}", doc.doc_id));
                }
                events.push(event);
            }
        }

        // 关键词排名首屏：只维护一套关键词广告候选匹配；精确匹配自然优先于包含匹配，
        // 同匹配组内按购买名次升序输出（渲染层紧凑编号，实现空缺递补）。
        let mut ranked_ads: Vec<RankedAdSlot> = Vec::new();
        if page == 1 && !keyword_norm.is_empty() {
            let now = Utc::now();
            let candidates = self
                .storage
                .list_active_keyword_rank_candidates(&keyword_norm, now, 200)
                .await
                .unwrap_or_default();
            let best_keyword = candidates.first().map(|o| normalize_keyword(&o.keyword));
            let orders: Vec<AdOrder> = candidates
                .into_iter()
                .filter(|o| Some(normalize_keyword(&o.keyword)) == best_keyword)
                .take(AD_KEYWORD_RANK_COUNT as usize)
                .collect();
            for order in orders {
                let Some(rank) = order.rank_position else { continue };
                if order.target_url.trim().is_empty() {
                    continue;
                }
                let matched_keyword = normalize_keyword(&order.keyword);
                let mut event = TrafficEvent {
                    event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
                    occurred_at: Some(Utc::now()),
                    received_at: Some(Utc::now()),
                    tg_user_id: req.tg_user_id,
                    identity_source: event_identity.clone(),
                    traffic_token: req.traffic_token.clone(),
                    search_task_id: req.search_task_id,
                    order_id: Some(order.id),
                    entry_kind: event_entry_kind.clone(),
                    surface: "search".to_string(),
                    bot_username: event_bot.to_string(),
                    source_chat_id: req.source_group_id,
                    source_group_id: req.source_group_id,
                    target_kind: "ad_order".to_string(),
                    target_ref: order.id.to_string(),
                    target_url: order.target_url.clone(),
                    placement: AD_KIND_KEYWORD_RANK.to_string(),
                    rank_position: Some(rank),
                    query_norm: keyword_norm.clone(),
                    matched_keyword_norm: matched_keyword.clone(),
                    attribution_level: event_attribution.clone(),
                    ..TrafficEvent::default()
                };
                if let Some(task_id) = req.search_task_id {
                    event = event.with_dedupe(format!("imp:ad:{task_id}:{}:{rank}", order.id));
                }
                events.push(event);
                ranked_ads.push(RankedAdSlot {
                    order_id: order.id,
                    rank,
                    title: order.title.clone(),
                    target_url: order.target_url.clone(),
                    advertiser: format!("UID:{}", order.owner_tg_uid),
                    keyword_norm: matched_keyword.clone(),
                });
            }
        }

        // 其他搜索广告（顶部轮播/底部按钮）同样进入统一事件主干。
        for (placement, ad) in [("search_top", top_ad.as_ref()), ("button_sponsor", button_sponsor.as_ref())] {
            let Some(ad) = ad else { continue };
            let mut event = TrafficEvent {
                event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
                occurred_at: Some(Utc::now()),
                received_at: Some(Utc::now()),
                tg_user_id: req.tg_user_id,
                identity_source: event_identity.clone(),
                traffic_token: req.traffic_token.clone(),
                search_task_id: req.search_task_id,
                campaign_id: Some(ad.campaign_id),
                entry_kind: event_entry_kind.clone(),
                surface: "search".to_string(),
                bot_username: event_bot.to_string(),
                source_chat_id: req.source_group_id,
                source_group_id: req.source_group_id,
                target_kind: "ad_campaign".to_string(),
                target_ref: ad.campaign_id.to_string(),
                target_url: ad.target_url.clone(),
                placement: placement.to_string(),
                query_norm: keyword_norm.clone(),
                // 通用竞价广告不归属关键词排名特征统计；保留 query_norm/placement 供整体分析。
                matched_keyword_norm: String::new(),
                attribution_level: event_attribution.clone(),
                ..TrafficEvent::default()
            };
            if let Some(task_id) = req.search_task_id {
                event = event.with_dedupe(format!("imp:campaign:{task_id}:{placement}:{}", ad.campaign_id));
            }
            events.push(event);
        }

        if !events.is_empty() {
            let _ = self.storage.record_traffic_events(&events).await;
        }

        let latency_ms = started.elapsed().as_millis() as u64;
        let cat_label = req
            .category_filter
            .map(|c| c.as_str())
            .unwrap_or("all");
        let branch_label = req.branch().unwrap_or("all");
        let bot_profile_label = if req.bot_profile == BotProfileMode::SafeIos {
            "safe_ios"
        } else {
            "full_access"
        };
        // 渠道归因写真实 Bot 用户名（此前误写 profile mode，TD-015）。
        let telemetry_bot = req.bot_username.trim();
        let telemetry_bot = if telemetry_bot.is_empty() { "unknown" } else { telemetry_bot };
        if req.record_search_log {
            let _ = self
                .storage
                .record_search_log_ext(
                    req.tg_user_id,
                    req.source_group_id,
                    telemetry_bot,
                    &req.raw_query,
                    cat_label,
                    total_candidates,
                    latency_ms,
                    if req.source_group_id.is_some() {
                        "group"
                    } else {
                        "private"
                    },
                    branch_label,
                    bot_profile_label,
                    "own",
                    "own",
                    req.search_task_id,
                )
                .await;
        }

        Ok(SearchResponse {
            query: req.raw_query,
            normalized_query: hydrated.normalized_text,
            extracted_codes: hydrated.extracted_codes,
            total_candidates,
            page,
            page_size,
            has_next_page,
            safe_ios_filtered_count,
            latency_ms,
            top_ad,
            button_sponsor,
            ranked_ads,
            hits: page_hits,
        })
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::simhash::compute_simhash;
    use crate::tgcred::compute_tgcred_and_scam_risk;
    use crate::video_vertical::{compute_media_fingerprint, extract_media_codes, SafetySentinel};

    #[test]
    fn test_media_code_bidirectional_extraction() {
        let codes = extract_media_codes("高清中字 ssni888 与 FC2 PPV 3192841 合集");
        assert!(codes.contains(&"SSNI-888".to_string()));
        assert!(codes.contains(&"SSNI888".to_string()));
        assert!(codes.contains(&"FC2-PPV-3192841".to_string()));
        assert!(codes.contains(&"FC23192841".to_string()));
    }

    #[test]
    fn test_safety_sentinel_blocks_csam_redlines() {
        assert!(SafetySentinel::check_text("正常成人高清无码中字合集").is_ok());
        assert!(SafetySentinel::check_text("出售儿童色情资源链接").is_err());
        assert!(SafetySentinel::check_text("反差少女萝莉白虎学生").is_err(), "minor term + sexual context");
        assert!(SafetySentinel::check_text("萝莉塔洋装穿搭分享").is_ok(), "minor-coded word alone is not blocked in content");
        assert!(SafetySentinel::check_query("萝莉").is_err(), "but it is refused as a search query");
        assert!(SafetySentinel::check_query("ssni888").is_ok());
        // Ordinary text must not trip the minor + sexual co-occurrence rule.
        assert!(SafetySentinel::check_text("儿童色彩画启蒙教程").is_ok());
        assert!(SafetySentinel::check_text("小学生黄冈数学试卷合集").is_ok());
        assert!(SafetySentinel::check_text("child travel tips for Essex").is_ok());
        assert!(SafetySentinel::needs_age_review("学生福利 食堂优惠").is_none());
    }

    #[test]
    fn test_tgcred_demotes_and_flags_zombie_scam_impersonator() {
        let now = Utc::now();
        let peers = vec![
            TgPeer {
                id: 1,
                username: Some("alpha_lab".into()),
                invite_hash: None,
                peer_type: "channel".into(),
                title: "Web3 链上阿尔法研究院".into(),
                about: "".into(),
                member_count: 42_000,
                online_count: 0,
                avg_views: 15_000.0,
                active_posters_ratio: 0.0,
                tgcred_score: 0.15,
                impersonation_risk: false,
                is_nsfw: false,
                simhash: 0,
                status: "active".into(),
                tier: "E".to_string(),
                tier_since: Some(chrono::Utc::now()),
                quality_score: 0.5,
                resident_account_id: None,
                last_crawled_msg_id: 0,
                last_message_at: Some(now),
                updated_at: now,
            },
            TgPeer {
                id: 2,
                username: Some("rust_news".into()),
                invite_hash: None,
                peer_type: "channel".into(),
                title: "Rust 中文日报".into(),
                about: "".into(),
                member_count: 18_000,
                online_count: 0,
                avg_views: 6_000.0,
                active_posters_ratio: 0.0,
                tgcred_score: 0.15,
                impersonation_risk: false,
                is_nsfw: false,
                simhash: 0,
                status: "active".into(),
                tier: "E".to_string(),
                tier_since: Some(chrono::Utc::now()),
                quality_score: 0.5,
                resident_account_id: None,
                last_crawled_msg_id: 0,
                last_message_at: Some(now),
                updated_at: now,
            },
            // Fake scam clone with 85,000 zombie subscribers, 30 views, 0 inbound references!
            TgPeer {
                id: 999,
                username: Some("alpha_lab_vip88".into()),
                invite_hash: None,
                peer_type: "channel".into(),
                title: "Web3 链上阿尔法研究院【官方客服VIP】".into(),
                about: "".into(),
                member_count: 85_000,
                online_count: 0,
                avg_views: 30.0,
                active_posters_ratio: 0.0,
                tgcred_score: 0.15,
                impersonation_risk: false,
                is_nsfw: false,
                simhash: 0,
                status: "active".into(),
                tier: "E".to_string(),
                tier_since: Some(chrono::Utc::now()),
                quality_score: 0.5,
                resident_account_id: None,
                last_crawled_msg_id: 0,
                last_message_at: Some(now),
                updated_at: now,
            },
        ];

        // Peer 2 forwards Peer 1 (genuine endorsement)
        let edges = vec![GraphEdge {
            src_peer_id: 2,
            dst_peer_id: 1,
            edge_kind: EdgeKind::Forward,
            weight: 3.0,
        }];

        let out = compute_tgcred_and_scam_risk(&peers, &edges, 25, 0.85);
        let real = out.iter().find(|o| o.peer_id == 1).unwrap();
        let scam = out.iter().find(|o| o.peer_id == 999).unwrap();

        assert!(real.tgcred_score > 0.60);
        assert!(!real.impersonation_risk);
        assert!(scam.impersonation_risk, "zombie impersonator must be flagged");
        assert!(scam.tgcred_score < 0.10, "zombie impersonator must be heavily damped");
    }

    #[test]
    fn test_media_fingerprint_catches_renamed_repost_videos() {
        let m1 = MediaMeta {
            duration_secs: Some(3612),
            file_size_bytes: Some(1_850_000_000),
            width: Some(1920),
            height: Some(1080),
            has_direct_media: true,
            ..Default::default()
        };
        let m2 = MediaMeta {
            duration_secs: Some(3613), // 1s encoding variance within bucket
            file_size_bytes: Some(1_852_000_000),
            width: Some(1920),
            height: Some(1080),
            has_direct_media: true,
            ..Default::default()
        };
        let fp1 = compute_media_fingerprint(DocKind::Video, &m1);
        let fp2 = compute_media_fingerprint(DocKind::Video, &m2);
        assert_ne!(fp1, 0);
        assert_eq!(fp1, fp2);

        let s1 = compute_simhash("今日重磅更新全网首发独家4K蓝光无码高清中文字幕正片合集第一弹直出秒播欢迎订阅频道 @matrix_01");
        let s2 = compute_simhash("今日重磅更新全网首发独家4K蓝光无码高清中文字幕正片合集第一弹直出秒播欢迎订阅频道 @matrix_02");
        assert!(hamming_distance(s1, s2) <= 3);
    }
}
