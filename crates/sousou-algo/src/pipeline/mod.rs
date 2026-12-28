//! 搜索管线（7 阶段）：阶段顺序、计时与 fail-open 编排。
//!
//! 阶段实现各自成文件（§3.5 一个阶段一个文件）：`coordinator` / `feature` / `filter` /
//! `scoring` / `slot` / `effects`；阶段 1 查询水合在 `crate::query::QueryHydrator`。
//! 本文件只写「阶段顺序 + 计时 + 降级」，不写阶段内部逻辑；阶段之间只通过本模块
//! 转出的类型传递数据（`pub use` 下面列出）。

mod coordinator;
mod effects;
mod feature;
mod filter;
mod scoring;
mod slot;

pub use coordinator::{
    CandidateProvider, LeafSearcher, PinnedLeafSearcher, PinnedSearchCoordinator, SearchCoordinator,
};
pub use effects::SideEffectSink;
pub use feature::{DefaultFeatureHydrator, FeatureBundle, FeatureHydrator, FeatureProvider};
pub use filter::FilterPolicy;
pub use scoring::{RescoreContext, Rescorer, ScoringOutcome, ScoringPolicy, ScoringRequest};
pub use slot::{DefaultDiversityPolicy, DiversityPolicy, SlotPlan, SlotPolicy, SlotRequest};

use crate::ads::AdAuctionEngine;
use crate::query::QueryHydrator;
use crate::resource_pool::ResourcePool;
use crate::search_snapshot::{SearchSnapshotPack, SearchSnapshotStore};
use sousou_core::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};


/// B05: dedicated pool for remote leaf calls (separate from query embeddings and never a search gate).
static REMOTE_LEAF_POOL: LazyLock<ResourcePool> =
    LazyLock::new(|| ResourcePool::from_env("SEARCH_REMOTE_LEAF_CONCURRENCY", 16));

/// B05: snapshot of the remote-leaf resource pool.
pub fn remote_leaf_pool_metrics() -> ResourcePoolMetrics {
    REMOTE_LEAF_POOL.snapshot()
}

/// 管线阶段指标（本地日志/诊断使用；不改动 SearchResponse 对外契约）。
#[derive(Debug, Clone, Default)]
pub struct PipelineMetrics {
    pub candidates: usize,
    pub visible: usize,
    pub selected: usize,
    pub hits: usize,
    pub safe_ios_filtered: usize,
    pub source_count: usize,
    pub hydrate_us: u64,
    pub candidates_us: u64,
    pub features_us: u64,
    pub filter_us: u64,
    pub score_us: u64,
    pub slot_us: u64,
    pub effects_us: u64,
    pub side_effect_timed_out: bool,
    pub side_effect_sync_failures: usize,
    pub side_effect_deferred_queued: bool,
    pub side_effect_deferred_failures: usize,
    /// E01：统一产品面阶段报告（surface / degradation / stages）。
    pub report: ProductPipelineReport,
    /// B05: simplified per-query cost estimate.
    pub query_cost: QueryCost,
    /// B05: current adaptive quality factor (1.0 means full recall width).
    pub quality_factor: f64,
    /// B05: whether this query ran under an active shrink factor.
    pub overloaded: bool,
}

/// 一次响应页的可变部分（§5.3 T4：`response_from_pack` 的 9 个位置参数收 struct）。
struct ResponsePage {
    page_number: usize,
    hits: Vec<RankedHit>,
    ranked_ads: Vec<RankedAdSlot>,
    top_ad: Option<SponsoredSlot>,
    button_sponsor: Option<SponsoredSlot>,
    next_cursor: Option<String>,
    previous_cursor: Option<String>,
    latency_ms: u64,
}

/// Twitter `Home-Mixer` inspired search pipeline（7 阶段）：
/// QueryHydrator → CandidateProvider（多路并行召回）→ FeatureProvider（特征水合）
/// → FilterPolicy（可见性/安全/垂类过滤）→ ScoringPolicy（白盒排序）
/// → SlotPolicy（多样性/分层配额/分页）→ SideEffectSink（副作用）。
pub struct HomeMixerPipeline {
    hydrator: QueryHydrator,
    candidates: CandidateProvider,
    storage: Arc<dyn StorageRepository>,
    ads: AdAuctionEngine,
    weights: SharedWeights,
    config: ProductPipelineConfig,
    quality: Arc<QualityFactor>,
    snapshots: SearchSnapshotStore,
    /// E02：副作用端口；默认 SideEffectSink，测试/部署可注入替代实现。
    side_effects: Arc<dyn SideEffectPort>,
    /// B13：特征水合 / 多样性 / 重排端口；默认实现保持原 golden。
    feature_hydrator: Arc<dyn FeatureHydrator>,
    diversity: Arc<dyn DiversityPolicy>,
    rescorers: Vec<Arc<dyn Rescorer>>,
    /// B03：远程 leaf 适配器（Node 0 为 None；多节点/测试可注入）。
    remote_leaf: Option<Arc<dyn RemoteLeafClient>>,
    /// 本节点身份；用于区分共享 catalog 里的本地 split 与远程 split。
    queries_total: AtomicU64,
    degraded_queries: AtomicU64,
    last_query_cost: parking_lot::Mutex<Option<QueryCost>>,
    local_node_id: String,
}

impl HomeMixerPipeline {
    pub fn new(
        storage: Arc<dyn StorageRepository>,
        embedder: Option<Arc<dyn Embedder>>,
        sources: Vec<Arc<dyn CandidateSource>>,
        weights: SharedWeights,
    ) -> Self {
        Self::with_config(
            storage,
            embedder,
            sources,
            weights,
            ProductPipelineConfig::default(),
        )
    }

    pub fn with_config(
        storage: Arc<dyn StorageRepository>,
        embedder: Option<Arc<dyn Embedder>>,
        sources: Vec<Arc<dyn CandidateSource>>,
        weights: SharedWeights,
        config: ProductPipelineConfig,
    ) -> Self {
        let hydrator = QueryHydrator::new(storage.clone(), embedder);
        let ads = AdAuctionEngine::new(storage.clone());
        let candidates = CandidateProvider::new(sources, config.source_timeout_ms);
        let snapshots = SearchSnapshotStore::new(config.cursor_ttl(), config.max_cursor_packs);
        Self {
            hydrator,
            candidates,
            storage,
            ads,
            weights,
            config,
            quality: Arc::new(QualityFactor::from_env()),
            snapshots,
            side_effects: Arc::new(SideEffectSink),
            feature_hydrator: Arc::new(DefaultFeatureHydrator),
            diversity: Arc::new(DefaultDiversityPolicy),
            rescorers: Vec::new(),
            remote_leaf: None,
            queries_total: AtomicU64::new(0),
            degraded_queries: AtomicU64::new(0),
            last_query_cost: parking_lot::Mutex::new(None),
            local_node_id: sousou_core::collector_node_id(),
        }
    }

    pub fn config(&self) -> &ProductPipelineConfig {
        &self.config
    }

    /// B03：注入远程 leaf 适配器；不注入时远程 split fail-open，本地 split 照常服务。
    pub fn with_remote_leaf(mut self, client: Arc<dyn RemoteLeafClient>) -> Self {
        self.remote_leaf = Some(client);
        self
    }

    pub fn set_remote_leaf(&mut self, client: Option<Arc<dyn RemoteLeafClient>>) {
        self.remote_leaf = client;
    }

    /// E02：注入副作用端口（默认 `SideEffectSink`；测试可替换为慢/失败实现验证超时降级）。
    pub fn with_side_effects(mut self, side_effects: Arc<dyn SideEffectPort>) -> Self {
        self.side_effects = side_effects;
        self
    }

    pub fn set_side_effects(&mut self, side_effects: Arc<dyn SideEffectPort>) {
        self.side_effects = side_effects;
    }

    /// B13：注入特征水合端口（默认 `DefaultFeatureHydrator` = 现有 `FeatureProvider`）。
    pub fn with_feature_hydrator(mut self, feature_hydrator: Arc<dyn FeatureHydrator>) -> Self {
        self.feature_hydrator = feature_hydrator;
        self
    }

    pub fn set_feature_hydrator(&mut self, feature_hydrator: Arc<dyn FeatureHydrator>) {
        self.feature_hydrator = feature_hydrator;
    }

    /// B13：注入多样性 / 去重 / debunch 策略（默认 `DefaultDiversityPolicy`）。
    pub fn with_diversity_policy(mut self, diversity: Arc<dyn DiversityPolicy>) -> Self {
        self.diversity = diversity;
        self
    }

    pub fn set_diversity_policy(&mut self, diversity: Arc<dyn DiversityPolicy>) {
        self.diversity = diversity;
    }

    /// B13：追加重排适配器；默认空，不改变既有打分。
    pub fn with_rescorer(mut self, rescorer: Arc<dyn Rescorer>) -> Self {
        self.rescorers.push(rescorer);
        self
    }

    pub fn set_rescorers(&mut self, rescorers: Vec<Arc<dyn Rescorer>>) {
        self.rescorers = rescorers;
    }
    /// B05: process-local overload / resource-pool snapshot for /api/metrics and admin overview.
    pub fn runtime_metrics(&self) -> SearchRuntimeMetrics {
        SearchRuntimeMetrics {
            embedding_pool: crate::query::embedding_pool_metrics(),
            remote_leaf_pool: REMOTE_LEAF_POOL.snapshot(),
            queries_total: self.queries_total.load(Ordering::Relaxed),
            degraded_queries: self.degraded_queries.load(Ordering::Relaxed),
            quality_factor: self.quality.multiplier(),
            quality_factor_enabled: self.quality.enabled(),
            quality_target_ms: self.quality.target_latency_ms(),
            quality_observed_latency_ms: self.quality.observed_latency_ms(),
            quality_observations: self.quality.observations(),
            overloaded_observations: self.quality.overload_observations(),
            degraded_observations: self.quality.degraded_observations(),
            last_query_cost: self.last_query_cost.lock().clone(),
        }
    }

    async fn run_side_effects(&self, input: &SideEffectRequest<'_>) -> (SideEffectOutcome, bool) {
        let timeout = Duration::from_millis(self.config.side_effect_timeout_ms.max(1));
        match tokio::time::timeout(timeout, self.side_effects.emit(input)).await
        {
            Ok(outcome) => (outcome, false),
            Err(_) => {
                tracing::warn!(
                    target: "search_pipeline",
                    timeout_ms = timeout.as_millis() as u64,
                    "side effects timed out; serving response without side effects"
                );
                (SideEffectOutcome::default(), true)
            }
        }
    }

    /// B03：优先读取共享 catalog 生成可剪枝的 SearchPlan；catalog 为空或读取失败时回退本地 leaf 计划。
    async fn gather_candidates(
        &self,
        pinned: &PinnedSearchCoordinator,
        hydrated: &HydratedQuery,
        req: &SearchRequest,
        recall_limit: usize,
        include_auxiliary: bool,
    ) -> (SearchPlan, HashMap<String, RecalledCandidate>, usize) {
        let splits = match self.storage.list_shared_index_splits(LEXICAL_INDEX_NAME).await {
            Ok(splits) => splits,
            Err(e) => {
                tracing::warn!(
                    target: "search_pipeline",
                    error = %e,
                    "shared index catalog read failed; falling back to local SearchPlan"
                );
                Vec::new()
            }
        };
        if !splits.is_empty() {
            let filter = SplitPruneFilter::from_search_request(req);
            let plan = pinned.build_catalog_plan(&splits, &filter, recall_limit);
            let (merged, source_count) = pinned
                .gather_catalog_with_plan(
                    hydrated,
                    req,
                    &plan,
                    &self.local_node_id,
                    self.remote_leaf.as_deref(),
                    include_auxiliary,
                )
                .await;
            (plan, merged, source_count)
        } else {
            let plan = pinned.build_plan(recall_limit);
            let (merged, source_count) = pinned.gather_with_plan(hydrated, req, &plan).await;
            (plan, merged, source_count)
        }
    }

    /// B08/B12：被 root 作为远程 leaf 调用时只查本地词法快照；支持按 split_id 路由到物理 shard。
    pub async fn retrieve_local_lexical_for_split(
        &self,
        split_id: Option<&str>,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let coordinator = self.candidates.lexical_only();
        let pinned = coordinator.pin();
        let mut merged: HashMap<String, RecalledCandidate> = HashMap::new();
        for leaf in pinned.leaves() {
            let batch = match split_id {
                Some(id) => leaf.source.retrieve_split(id, hydrated, request, limit).await,
                None => leaf.source.retrieve(hydrated, request, limit).await,
            };
            if let Ok(batch) = batch {
                for cand in batch {
                    merged
                        .entry(cand.document.doc_id.clone())
                        .and_modify(|existing| {
                            if cand.lexical_score > existing.lexical_score {
                                *existing = cand.clone();
                            }
                        })
                        .or_insert(cand);
                }
            }
        }
        let mut hits: Vec<RecalledCandidate> = merged.into_values().collect();
        hits.sort_by(|a, b| {
            a.lexical_rank
                .cmp(&b.lexical_rank)
                .then_with(|| a.document.doc_id.cmp(&b.document.doc_id))
        });
        Ok(hits)
    }

    /// B08：不限定 split 的本地词法召回（兼容既有调用方）。
    pub async fn retrieve_local_lexical(
        &self,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.retrieve_local_lexical_for_split(None, hydrated, request, limit)
            .await
    }

    /// 启动时从 `app_settings` 载入统一配额（搜索与发现页共用），未配置时保持默认。
    pub fn set_tier_quotas(&mut self, quotas: [usize; 4]) {
        self.config.tier_quotas = quotas;
    }

    fn page_size_for(&self, req: &SearchRequest) -> usize {
        req.page_size.clamp(1, self.config.max_page_size)
    }

    fn response_from_pack(&self, pack: &SearchSnapshotPack, page: ResponsePage) -> SearchResponse {
        let ResponsePage {
            page_number,
            hits,
            ranked_ads,
            top_ad,
            button_sponsor,
            next_cursor,
            previous_cursor,
            latency_ms,
        } = page;
        SearchResponse {
            query: pack.query.clone(),
            normalized_query: pack.normalized_query.clone(),
            extracted_codes: pack.extracted_codes.clone(),
            total_candidates: pack.total_candidates,
            page_number,
            total_pages: pack.total_pages(),
            page_size: pack.page_size,
            has_next_page: next_cursor.is_some(),
            next_cursor,
            previous_cursor,
            safe_ios_filtered_count: pack.safe_ios_filtered_count,
            latency_ms,
            top_ad,
            button_sponsor,
            ranked_ads,
            hits,
            degraded: pack.degraded,
            degraded_reason: pack.degraded_reason.clone(),
        }
    }

    fn store_pack_and_issue_next(&self, pack: Arc<SearchSnapshotPack>) -> Option<String> {
        if pack.total_pages() <= 1 {
            return None;
        }
        self.snapshots.put_pack(pack.clone());
        self.snapshots.issue_page(&pack.snapshot_id, 2)
    }

    /// 游标翻页：只解析并读取首页钉住的快照包，不再重跑召回/排序/槽位。
    async fn execute_cursor_page(
        &self,
        req: SearchRequest,
        started: Instant,
        page_size: usize,
    ) -> Result<(SearchResponse, PipelineMetrics)> {
        let token = req.cursor.as_deref().unwrap_or_default();
        let fingerprint = cursor_query_fingerprint(&req, page_size);
        let resolved = self.snapshots.resolve(token, &fingerprint)?;
        let pack = resolved.pack;
        let page_number = resolved.record.page_number;
        let hits = pack.page_hits(page_number).to_vec();
        let is_first = page_number == 1;
        let top_ad = if is_first { pack.top_ad.clone() } else { None };
        let button_sponsor = if is_first {
            pack.button_sponsor.clone()
        } else {
            None
        };
        let precomputed_ads = if is_first {
            Some(pack.ranked_ads.as_slice())
        } else {
            None
        };

        let t_effects = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let (effects, side_effect_timed_out) = self
            .run_side_effects(&SideEffectRequest {
                storage: self.storage.as_ref(),
                req: &req,
                page: page_number,
                page_hits: &hits,
                top_ad: top_ad.as_ref(),
                button_sponsor: button_sponsor.as_ref(),
                precomputed_ranked_ads: precomputed_ads,
                total_candidates: pack.total_candidates,
                latency_ms: elapsed_ms,
            })
            .await;
        let effects_us = t_effects.elapsed().as_micros() as u64;

        let next_cursor = if page_number < pack.total_pages() {
            self.snapshots
                .issue_page(&pack.snapshot_id, page_number + 1)
        } else {
            None
        };
        let previous_cursor = if page_number > 1 {
            self.snapshots
                .issue_page(&pack.snapshot_id, page_number - 1)
        } else {
            None
        };
        let latency_ms = started.elapsed().as_millis() as u64;
        let response = self.response_from_pack(
            &pack,
            ResponsePage {
                page_number,
                hits,
                ranked_ads: if is_first {
                    effects.ranked_ads
                } else {
                    Vec::new()
                },
                top_ad,
                button_sponsor,
                next_cursor,
                previous_cursor,
                latency_ms,
            },
        );
        let metrics = PipelineMetrics {
            candidates: 0,
            visible: 0,
            selected: pack.total_candidates,
            hits: response.hits.len(),
            safe_ios_filtered: pack.safe_ios_filtered_count,
            source_count: 0,
            effects_us,
            side_effect_timed_out,
            side_effect_sync_failures: effects.sync_failures,
            side_effect_deferred_queued: effects.deferred_queued,
            side_effect_deferred_failures: effects.deferred_failures,
            report: ProductPipelineReport::healthy(ProductSurface::Search)
                .with_stage("cursor", 0, response.hits.len(), effects_us),
            ..Default::default()
        };
        tracing::debug!(
            target: "search_pipeline",
            query = %pack.query,
            page = page_number,
            page_size,
            snapshot_generation = pack.snapshot_generation,
            hits = response.hits.len(),
            effects_us,
            "search cursor page served from pinned snapshot"
        );
        Ok((response, metrics))
    }

    /// 对外搜索入口：主链路失败且失败类别允许 fail-open 时，走备份词法管线（P0-4）。
    pub async fn execute(&self, req: SearchRequest) -> Result<SearchResponse> {
        let started = Instant::now();
        match self.execute_with_metrics(req.clone()).await {
            Ok((resp, _)) => {
                let degraded = resp.degraded;
                self.quality
                    .observe(started.elapsed().as_millis() as u64, degraded);
                self.queries_total.fetch_add(1, Ordering::Relaxed);
                if degraded {
                    self.degraded_queries.fetch_add(1, Ordering::Relaxed);
                }
                Ok(resp)
            }
            Err(primary_err) => {
                self.queries_total.fetch_add(1, Ordering::Relaxed);
                self.degraded_queries.fetch_add(1, Ordering::Relaxed);
                self.quality
                    .observe(started.elapsed().as_millis() as u64, true);
                let kind = classify_search_error(&primary_err);
                if !fail_open_policy(kind) {
                    tracing::warn!(target: "search_pipeline", failure = kind.as_str(), error = %primary_err, "search failed (fail-loud)");
                    return Err(primary_err);
                }
                tracing::warn!(target: "search_pipeline", failure = kind.as_str(), error = %primary_err, "primary search pipeline failed; falling back to backup lexical pipeline");
                match self.execute_backup(req).await {
                    Ok(resp) => Ok(resp),
                    Err(backup_err) => {
                        tracing::warn!(target: "search_pipeline", error = %backup_err, "backup search pipeline failed too");
                        Err(primary_err)
                    }
                }
            }
        }
    }

    /// 备份检索管线（P0-4）：不依赖存储画像/扩展/广告/副作用；词法召回 → 过滤 → 白盒排序 → 槽位。
    /// 同样生成请求级快照包与游标，降级结果也能稳定翻页。
    pub async fn execute_backup(&self, req: SearchRequest) -> Result<SearchResponse> {
        if req.cursor.is_some() {
            return Err(SousouError::InvalidCursor(
                "backup pipeline only serves fresh searches; continue with the pinned snapshot cursor".into(),
            ));
        }
        let started = Instant::now();
        let page_size = self.page_size_for(&req);
        let normalized = crate::query::normalize_cjk(&req.raw_query);
        let extracted_codes = crate::video_vertical::extract_media_codes(&normalized);
        let hydrated = HydratedQuery {
            raw_query: req.raw_query.clone(),
            normalized_text: normalized,
            expanded_terms: Vec::new(),
            extracted_codes,
            query_vector: None,
            inferred_nsfw_intent: false,
            user_category_affinity: HashMap::new(),
            forced_peer_username: None,
            forced_peer_id: None,
            adult_affinity: None,
        };
        let query_terms = hydrated.expanded_terms.len()
            + hydrated.normalized_text.split_whitespace().count();
        let query_cost = QueryCost::estimate(
            query_terms,
            hydrated.extracted_codes.len(),
            page_size,
            self.config.snapshot_recall_limit(page_size),
            hydrated.query_vector.is_some(),
            self.quality.multiplier(),
        );
        let recall_limit = query_cost.effective_recall;
        let provider = self.candidates.lexical_only();
        let pinned = provider.pin();
        if pinned.leaves().is_empty() {
            return Err(SousouError::Internal(
                "backup pipeline: no lexical source available".into(),
            ));
        }
        let (plan, merged, source_count) = self
            .gather_candidates(&pinned, &hydrated, &req, recall_limit, false)
            .await;
        if source_count == 0 && plan.pruned_splits == 0 {
            return Err(SousouError::Internal(
                "backup pipeline: no lexical source available".into(),
            ));
        }
        let features = self.feature_hydrator.hydrate(self.storage.as_ref(), &merged, req.tg_user_id).await;
        let (visible, safe_ios_filtered_count) =
            FilterPolicy::filter(&req, &hydrated, &features, merged);
        let w = self.weights.read().clone();
        let scored = ScoringPolicy::rank(ScoringRequest {
            storage: self.storage.as_ref(),
            weights: &w,
            req: &req,
            hydrated: &hydrated,
            features: &features,
            visible_candidates: visible,
            config: &self.config,
            rescorers: &self.rescorers,
        })
        .await;
        let slot = SlotPolicy::materialize_with_diversity(SlotRequest {
            storage: self.storage.as_ref(),
            weights: &w,
            page_size,
            hydrated: &hydrated,
            req: &req,
            scored_hits: scored.scored_hits,
            tier_by_doc: &scored.tier_by_doc,
            tier_quotas_base: self.config.tier_quotas,
            has_top_ad: false,
            diversity: self.diversity.as_ref(),
        })
        .await;

        let pack = Arc::new(SearchSnapshotPack {
            snapshot_id: format!("snap-{}", uuid::Uuid::new_v4().simple()),
            snapshot_generation: plan.snapshot_generation,
            query_fingerprint: cursor_query_fingerprint(&req, page_size),
            query: req.raw_query.clone(),
            normalized_query: hydrated.normalized_text.clone(),
            extracted_codes: hydrated.extracted_codes.clone(),
            page_size,
            total_candidates: slot.total_candidates,
            pages: slot.pages,
            top_ad: None,
            button_sponsor: None,
            ranked_ads: Vec::new(),
            safe_ios_filtered_count,
            degraded: true,
            degraded_reason: Some("backup:lexical_only".to_string()),
        });
        let next_cursor = self.store_pack_and_issue_next(pack.clone());
        let hits = pack.page_hits(1).to_vec();
        Ok(self.response_from_pack(
            &pack,
            ResponsePage {
                page_number: 1,
                hits,
                ranked_ads: Vec::new(),
                top_ad: None,
                button_sponsor: None,
                next_cursor,
                previous_cursor: None,
                latency_ms: started.elapsed().as_millis() as u64,
            },
        ))
    }

    /// 与 `execute` 同路径，同时返回阶段指标（诊断/测试/后续观测面板使用）。
    pub async fn execute_with_metrics(
        &self,
        req: SearchRequest,
    ) -> Result<(SearchResponse, PipelineMetrics)> {
        let started = Instant::now();
        let page_size = self.page_size_for(&req);
        if req.cursor.is_some() {
            return self.execute_cursor_page(req, started, page_size).await;
        }

        // Stage 1: Query Hydration
        let t0 = Instant::now();
        let hydrated = self.hydrator.hydrate(&req).await?;
        let hydrate_us = t0.elapsed().as_micros() as u64;

        // Stage 2: Request-scoped pinned snapshot + multi-source retrieval (fail-open per source)
        let pinned = self.candidates.pin();
        let query_terms = hydrated.expanded_terms.len()
            + hydrated.normalized_text.split_whitespace().count();
        let query_cost = QueryCost::estimate(
            query_terms,
            hydrated.extracted_codes.len(),
            page_size,
            self.config.snapshot_recall_limit(page_size),
            hydrated.query_vector.is_some(),
            self.quality.multiplier(),
        );
        let recall_limit = query_cost.effective_recall;
        let t1 = Instant::now();
        let (plan, merged, source_count) = self
            .gather_candidates(&pinned, &hydrated, &req, recall_limit, true)
            .await;
        let candidates_us = t1.elapsed().as_micros() as u64;
        let candidate_count = merged.len();

        // Stage 3: Feature hydration
        let t2 = Instant::now();
        let features = self.feature_hydrator.hydrate(self.storage.as_ref(), &merged, req.tg_user_id).await;
        let features_us = t2.elapsed().as_micros() as u64;

        // Stage 4: Visibility & vertical filters
        let t3 = Instant::now();
        let (visible_candidates, safe_ios_filtered_count) =
            FilterPolicy::filter(&req, &hydrated, &features, merged);
        let visible_count = visible_candidates.len();
        let filter_us = t3.elapsed().as_micros() as u64;

        // Stage 5: White-box ranking
        let w = self.weights.read().clone();
        let t4 = Instant::now();
        let scored = ScoringPolicy::rank(ScoringRequest {
            storage: self.storage.as_ref(),
            weights: &w,
            req: &req,
            hydrated: &hydrated,
            features: &features,
            visible_candidates,
            config: &self.config,
            rescorers: &self.rescorers,
        })
        .await;
        let score_us = t4.elapsed().as_micros() as u64;

        let (top_ad, button_sponsor) = self.ads.select_ads(&hydrated, req.bot_profile).await;

        // Stage 6: Diversity / quota / complete snapshot pagination
        let t5 = Instant::now();
        let slot = SlotPolicy::materialize_with_diversity(SlotRequest {
            storage: self.storage.as_ref(),
            weights: &w,
            page_size,
            hydrated: &hydrated,
            req: &req,
            scored_hits: scored.scored_hits,
            tier_by_doc: &scored.tier_by_doc,
            tier_quotas_base: self.config.tier_quotas,
            has_top_ad: top_ad.is_some(),
            diversity: self.diversity.as_ref(),
        })
        .await;
        let slot_us = t5.elapsed().as_micros() as u64;
        let first_page_hits = slot.pages.first().cloned().unwrap_or_default();

        // Stage 7: Side effects for the first page (never block response on write failures)
        let t6 = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let (effects, side_effect_timed_out) = self
            .run_side_effects(&SideEffectRequest {
                storage: self.storage.as_ref(),
                req: &req,
                page: 1,
                page_hits: &first_page_hits,
                top_ad: top_ad.as_ref(),
                button_sponsor: button_sponsor.as_ref(),
                precomputed_ranked_ads: None,
                total_candidates: slot.total_candidates,
                latency_ms: elapsed_ms,
            })
            .await;
        let effects_us = t6.elapsed().as_micros() as u64;

        let pack = Arc::new(SearchSnapshotPack {
            snapshot_id: format!("snap-{}", uuid::Uuid::new_v4().simple()),
            snapshot_generation: plan.snapshot_generation,
            query_fingerprint: cursor_query_fingerprint(&req, page_size),
            query: req.raw_query.clone(),
            normalized_query: hydrated.normalized_text.clone(),
            extracted_codes: hydrated.extracted_codes.clone(),
            page_size,
            total_candidates: slot.total_candidates,
            pages: slot.pages,
            top_ad: top_ad.clone(),
            button_sponsor: button_sponsor.clone(),
            ranked_ads: effects.ranked_ads.clone(),
            safe_ios_filtered_count,
            degraded: false,
            degraded_reason: None,
        });
        let next_cursor = self.store_pack_and_issue_next(pack.clone());
        let latency_ms = started.elapsed().as_millis() as u64;
        let response = self.response_from_pack(
            &pack,
            ResponsePage {
                page_number: 1,
                hits: first_page_hits,
                ranked_ads: effects.ranked_ads,
                top_ad,
                button_sponsor,
                next_cursor,
                previous_cursor: None,
                latency_ms,
            },
        );

        let metrics = PipelineMetrics {
            candidates: candidate_count,
            visible: visible_count,
            selected: slot.total_candidates,
            hits: response.hits.len(),
            safe_ios_filtered: safe_ios_filtered_count,
            source_count,
            hydrate_us,
            candidates_us,
            features_us,
            filter_us,
            score_us,
            slot_us,
            effects_us,
            side_effect_timed_out,
            side_effect_sync_failures: effects.sync_failures,
            side_effect_deferred_queued: effects.deferred_queued,
            side_effect_deferred_failures: effects.deferred_failures,
            report: ProductPipelineReport::healthy(ProductSurface::Search)
                .with_stage("candidates", source_count, candidate_count, candidates_us)
                .with_stage("filter", candidate_count, visible_count, filter_us)
                .with_stage("slot", visible_count, slot.total_candidates, slot_us)
                .with_stage("effects", slot.total_candidates, response.hits.len(), effects_us),
            quality_factor: query_cost.quality_multiplier,
            overloaded: query_cost.quality_multiplier < 1.0,
            query_cost,
        };
        *self.last_query_cost.lock() = Some(metrics.query_cost.clone());
        tracing::debug!(
            target: "search_pipeline",
            query = %req.raw_query,
            page = 1usize,
            page_size,
            snapshot_generation = plan.snapshot_generation,
            candidates = metrics.candidates,
            visible = metrics.visible,
            selected = metrics.selected,
            hits = metrics.hits,
            safe_ios_filtered = metrics.safe_ios_filtered,
            sources = metrics.source_count,
            hydrate_us = metrics.hydrate_us,
            candidates_us = metrics.candidates_us,
            features_us = metrics.features_us,
            filter_us = metrics.filter_us,
            score_us = metrics.score_us,
            slot_us = metrics.slot_us,
            effects_us = metrics.effects_us,
            "search pipeline finished"
        );

        Ok((response, metrics))
    }
}

#[cfg(test)]
mod tests;
