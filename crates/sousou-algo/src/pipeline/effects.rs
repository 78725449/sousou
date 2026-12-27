//! Stage 7 副作用：`SideEffectSink`（关键词广告解析 + 曝光计数，带超时，`SideEffectPort` 实现）。

use async_trait::async_trait;
use chrono::Utc;
use sousou_core::*;
use std::time::Duration;

fn side_effect_sync_timeout() -> Duration {
    let ms = std::env::var("SIDE_EFFECT_SYNC_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .unwrap_or(50);
    Duration::from_millis(ms)
}

fn side_effect_enqueue_timeout() -> Duration {
    let ms = std::env::var("SIDE_EFFECT_ENQUEUE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .unwrap_or(50);
    Duration::from_millis(ms)
}

/// SideEffectSink 默认实现：响应关键的关键词广告解析 + 轻量曝光计数同步（带超时）；
/// 重型流量事件 / 搜索日志 / 热词分类投票写入共享持久化队列，由独立 worker 延后执行。
pub struct SideEffectSink;

impl Default for SideEffectSink {
    fn default() -> Self {
        Self
    }
}

impl SideEffectSink {
    pub async fn emit(
        storage: &dyn StorageRepository,
        req: &SearchRequest,
        page: usize,
        page_hits: &[RankedHit],
        top_ad: Option<&SponsoredSlot>,
        button_sponsor: Option<&SponsoredSlot>,
        total_candidates: usize,
        latency_ms: u64,
    ) -> SideEffectOutcome {
        Self::emit_with_ranked_ads(
            storage,
            req,
            page,
            page_hits,
            top_ad,
            button_sponsor,
            None,
            total_candidates,
            latency_ms,
        )
        .await
    }

    /// 游标翻页使用首页快照里固化的关键词排名广告，不再现查广告表，保持快照一致。
    #[allow(clippy::too_many_arguments)]
    pub async fn emit_with_ranked_ads(
        storage: &dyn StorageRepository,
        req: &SearchRequest,
        page: usize,
        page_hits: &[RankedHit],
        top_ad: Option<&SponsoredSlot>,
        button_sponsor: Option<&SponsoredSlot>,
        precomputed_ranked_ads: Option<&[RankedAdSlot]>,
        total_candidates: usize,
        latency_ms: u64,
    ) -> SideEffectOutcome {
        let keyword_norm = normalize_keyword(&req.raw_query);

        let hot_keyword = if req.record_search_log
            && page == 1
            && !req.raw_query.trim().is_empty()
            && !page_hits.is_empty()
        {
            let peer_ids: Vec<i64> = page_hits
                .iter()
                .map(|h| h.document.peer_id)
                .filter(|id| *id != 0)
                .collect();
            let nsfw_peer_ids: Vec<i64> = page_hits
                .iter()
                .filter(|h| h.document.is_nsfw)
                .map(|h| h.document.peer_id)
                .filter(|id| *id != 0)
                .collect();
            Some(HotKeywordVote {
                keyword: req.raw_query.trim().to_string(),
                peer_ids,
                nsfw_peer_ids,
            })
        } else {
            None
        };

        let shown_ids: Vec<String> = page_hits.iter().map(|h| h.document.doc_id.clone()).collect();
        let mut outcome = SideEffectOutcome::default();
        if page == 1 && !shown_ids.is_empty() {
            let timeout = side_effect_sync_timeout();
            match tokio::time::timeout(timeout, storage.record_impressions(&shown_ids)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    tracing::warn!(target: "search_pipeline", error = %e, "record_impressions failed (response continues)");
                    outcome.sync_failures += 1;
                }
                Err(_) => {
                    tracing::warn!(
                        target: "search_pipeline",
                        timeout_ms = timeout.as_millis() as u64,
                        "record_impressions timed out (response continues)"
                    );
                    outcome.sync_failures += 1;
                }
            }
        }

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
        // Served 层（P0-6）：每次实际发出的结果先记 served（与 impression / click 分离；按任务或用户+日去重）。
        let today = Utc::now().date_naive();
        for hit in page_hits {
            let doc = &hit.document;
            let mut event = TrafficEvent {
                event_type: TRAFFIC_EVENT_SERVED.to_string(),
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
                event = event.with_dedupe(format!("served:doc:{task_id}:{}:{}", doc.doc_id, page));
            } else if let Some(uid) = req.tg_user_id {
                event = event.with_dedupe(format!("served:uid:{uid}:{}:{today}", doc.doc_id));
            }
            events.push(event);
        }
        if page == 1 {
            for hit in page_hits {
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
                } else if let Some(uid) = req.tg_user_id {
                    event = event.with_dedupe(format!("imp:uid:{uid}:{}:{today}", doc.doc_id));
                }
                events.push(event);
            }
        }

        let mut ranked_ads: Vec<RankedAdSlot> = Vec::new();
        if page == 1 {
            if let Some(precomputed) = precomputed_ranked_ads {
                for ad in precomputed {
                    let matched_keyword = if ad.keyword_norm.is_empty() {
                        keyword_norm.clone()
                    } else {
                        ad.keyword_norm.clone()
                    };
                    let mut event = TrafficEvent {
                        event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
                        occurred_at: Some(Utc::now()),
                        received_at: Some(Utc::now()),
                        tg_user_id: req.tg_user_id,
                        identity_source: event_identity.clone(),
                        traffic_token: req.traffic_token.clone(),
                        search_task_id: req.search_task_id,
                        order_id: Some(ad.order_id),
                        entry_kind: event_entry_kind.clone(),
                        surface: "search".to_string(),
                        bot_username: event_bot.to_string(),
                        source_chat_id: req.source_group_id,
                        source_group_id: req.source_group_id,
                        target_kind: "ad_order".to_string(),
                        target_ref: ad.order_id.to_string(),
                        target_url: ad.target_url.clone(),
                        placement: AD_KIND_KEYWORD_RANK.to_string(),
                        rank_position: Some(ad.rank),
                        query_norm: keyword_norm.clone(),
                        matched_keyword_norm: matched_keyword.clone(),
                        attribution_level: event_attribution.clone(),
                        ..TrafficEvent::default()
                    };
                    if let Some(task_id) = req.search_task_id {
                        event = event
                            .with_dedupe(format!("imp:ad:{task_id}:{}:{}", ad.order_id, ad.rank));
                    }
                    events.push(event);
                    ranked_ads.push(ad.clone());
                }
            } else if !keyword_norm.is_empty() {
                let now = Utc::now();
                let candidates = storage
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
                    let Some(rank) = order.rank_position else {
                        continue;
                    };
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
        }
        for (placement, ad) in [("search_top", top_ad), ("button_sponsor", button_sponsor)] {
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
                matched_keyword_norm: String::new(),
                attribution_level: event_attribution.clone(),
                ..TrafficEvent::default()
            };
            if let Some(task_id) = req.search_task_id {
                event = event.with_dedupe(format!("imp:campaign:{task_id}:{placement}:{}", ad.campaign_id));
            }
            events.push(event);
        }

        if req.record_search_log {
            let cat_label = req.category_filter.map(|c| c.as_str()).unwrap_or("all");
            let branch_label = req.branch().unwrap_or("all");
            let bot_profile_label = if req.bot_profile == BotProfileMode::SafeIos {
                "safe_ios"
            } else {
                "full_access"
            };
            let telemetry_bot = req.bot_username.trim();
            let telemetry_bot = if telemetry_bot.is_empty() {
                "unknown"
            } else {
                telemetry_bot
            };
            let timeout = side_effect_sync_timeout();
            let write = storage.record_search_log_ext(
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
            );
            match tokio::time::timeout(timeout, write).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    tracing::warn!(target: "search_pipeline", error = %e, "record_search_log failed (response continues)");
                    outcome.sync_failures += 1;
                }
                Err(_) => {
                    tracing::warn!(
                        target: "search_pipeline",
                        timeout_ms = timeout.as_millis() as u64,
                        "record_search_log timed out (response continues)"
                    );
                    outcome.sync_failures += 1;
                }
            }
        }

        let batch = SearchSideEffectBatch {
            hot_keyword,
            events,
        };
        if !batch.is_empty() {
            let timeout = side_effect_enqueue_timeout();
            match tokio::time::timeout(timeout, enqueue_side_effect_batch(storage, &batch)).await {
                Ok(Ok(_)) => outcome.deferred_queued = true,
                Ok(Err(e)) => {
                    tracing::warn!(target: "search_pipeline", error = %e, "enqueue side effect batch failed (response continues)");
                    outcome.deferred_failures += 1;
                }
                Err(_) => {
                    tracing::warn!(
                        target: "search_pipeline",
                        timeout_ms = timeout.as_millis() as u64,
                        "enqueue side effect batch timed out (response continues)"
                    );
                    outcome.deferred_failures += 1;
                }
            }
        }
        outcome.ranked_ads = ranked_ads;
        outcome
    }
}

#[async_trait]
impl SideEffectPort for SideEffectSink {
    #[allow(clippy::too_many_arguments)]
    async fn emit(
        &self,
        storage: &dyn StorageRepository,
        req: &SearchRequest,
        page: usize,
        page_hits: &[RankedHit],
        top_ad: Option<&SponsoredSlot>,
        button_sponsor: Option<&SponsoredSlot>,
        precomputed_ranked_ads: Option<&[RankedAdSlot]>,
        total_candidates: usize,
        latency_ms: u64,
    ) -> SideEffectOutcome {
        Self::emit_with_ranked_ads(
            storage,
            req,
            page,
            page_hits,
            top_ad,
            button_sponsor,
            precomputed_ranked_ads,
            total_candidates,
            latency_ms,
        )
        .await
    }
}
