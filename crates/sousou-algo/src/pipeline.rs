use crate::ads::AdAuctionEngine;
use crate::query::QueryHydrator;
use crate::resource_pool::ResourcePool;
use crate::search_snapshot::{SearchSnapshotPack, SearchSnapshotStore};
use async_trait::async_trait;
use crate::simhash::hamming_distance;
use chrono::Utc;
use futures::future::{join_all, BoxFuture};
use sousou_core::*;
use std::collections::{HashMap, HashSet};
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

/// 自然结果层级配额：10 个自然位默认 4D/3E/2F/1G，其他页大小按比例分配；
/// 广告从低到高扣减（G → F → E → D），占满整页时自然位为 0。
fn tier_quotas(page_size: usize, ad_count: usize, base: [usize; 4]) -> [usize; 4] {
    let size = page_size.max(1);
    let mut quotas = [0usize; 4];
    if size == 10 {
        quotas = base;
    } else {
        let mut used = 0usize;
        let mut rem: Vec<(usize, usize)> = Vec::new();
        for (i, b) in base.iter().enumerate() {
            let exact = (*b * size) as f64 / 10.0;
            let floor = exact.floor() as usize;
            quotas[i] = floor;
            used += floor;
            rem.push((((exact - floor as f64) * 1000.0) as usize, i));
        }
        rem.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut k = 0;
        while used < size {
            quotas[rem[k % 4].1] += 1;
            used += 1;
            k += 1;
        }
    }
    let mut ads = ad_count.min(size);
    for i in (0..4).rev() {
        let take = ads.min(quotas[i]);
        quotas[i] -= take;
        ads -= take;
        if ads == 0 {
            break;
        }
    }
    quotas
}

/// 无原生快照能力的候选源（当前向量 adapter）用实时包装器接入统一快照契约；
/// 整次查询的稳定分页由上层快照包兜底。
struct LiveCandidateSnapshot {
    source: Arc<dyn CandidateSource>,
}

#[async_trait]
impl CandidateSnapshot for LiveCandidateSnapshot {
    fn source_name(&self) -> &'static str {
        self.source.source_name()
    }

    fn snapshot_generation(&self) -> Option<u64> {
        self.source.snapshot_generation()
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.source.retrieve(query, request, limit).await
    }
}

/// 一次查询钉住的 leaf 集合（本地 Tantivy Searcher 或未来远程 leaf 的快照句柄）。
#[derive(Clone)]
pub struct PinnedLeafSearcher {
    pub name: &'static str,
    pub source: Arc<dyn CandidateSnapshot>,
}

/// 已钉住快照的协调器。`build_plan` 与召回都读取同一批 pinned leaf。
#[derive(Clone)]
pub struct PinnedSearchCoordinator {
    leaves: Vec<PinnedLeafSearcher>,
    timeout: Duration,
    snapshot_generation: u64,
}

fn merge_recalled_batch(merged: &mut HashMap<String, RecalledCandidate>, batch: Vec<RecalledCandidate>) {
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

impl PinnedSearchCoordinator {
    pub fn leaves(&self) -> &[PinnedLeafSearcher] {
        &self.leaves
    }

    pub fn snapshot_generation(&self) -> u64 {
        self.snapshot_generation
    }

    pub fn build_plan(&self, limit: usize) -> SearchPlan {
        SearchPlan {
            plan_id: format!(
                "{}:g{}:l{}",
                LEXICAL_INDEX_NAME,
                self.snapshot_generation,
                self.leaves.len()
            ),
            index_name: LEXICAL_INDEX_NAME.to_string(),
            snapshot_generation: self.snapshot_generation,
            candidate_leaves: self.leaves.iter().map(|l| l.name.to_string()).collect(),
            per_leaf_limit: limit.max(1),
            created_at: Utc::now(),
            candidate_splits: Vec::new(),
            pruned_splits: 0,
        }
    }

    /// B03：按共享 catalog 的 SplitMetadata 剪枝生成 SearchPlan（候选 split、每 leaf 预算、快照世代）。
    pub fn build_catalog_plan(
        &self,
        splits: &[IndexSplit],
        filter: &SplitPruneFilter,
        limit: usize,
    ) -> SearchPlan {
        SearchPlan::from_catalog(
            LEXICAL_INDEX_NAME,
            splits,
            filter,
            limit,
            self.snapshot_generation,
        )
    }

    pub async fn gather_with_plan(
        &self,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        plan: &SearchPlan,
    ) -> (HashMap<String, RecalledCandidate>, usize) {
        let futs = self
            .leaves
            .iter()
            .filter(|leaf| plan.candidate_leaves.iter().any(|name| name == leaf.name))
            .map(|leaf| {
                let src = leaf.source.clone();
                let timeout = self.timeout;
                let limit = plan.per_leaf_limit;
                async move {
                    let name = src.source_name();
                    match tokio::time::timeout(timeout, src.retrieve(hydrated, request, limit)).await {
                        Ok(Ok(batch)) => Some((name, batch)),
                        Ok(Err(e)) => {
                            tracing::warn!(target: "search_pipeline", source = name, error = %e, "candidate source failed (fail-open)");
                            None
                        }
                        Err(_) => {
                            tracing::warn!(target: "search_pipeline", source = name, timeout_ms = timeout.as_millis() as u64, "candidate source timed out (fail-open)");
                            None
                        }
                    }
                }
            });
        let batches = join_all(futs).await;
        let mut merged: HashMap<String, RecalledCandidate> = HashMap::new();
        let mut ok_sources = 0usize;
        for (_, batch) in batches.into_iter().flatten() {
            ok_sources += 1;
            merge_recalled_batch(&mut merged, batch);
        }
        (merged, ok_sources)
    }

    /// B03：按 SearchPlan 路由本地 lexical split 与远程 leaf，root 合并 partial top-K。
    /// 本地 split 走已钉住的本地 lexical 快照；远程 split 走 RemoteLeafClient（未配置/失败/超时 fail-open）。
    /// 主链可附带本地非 catalog 召回源（当前为向量）；备份链只走词法。
    pub async fn gather_catalog_with_plan(
        &self,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        plan: &SearchPlan,
        local_node_id: &str,
        remote: Option<&dyn RemoteLeafClient>,
        include_auxiliary: bool,
    ) -> (HashMap<String, RecalledCandidate>, usize) {
        let local_lexical = self
            .leaves
            .iter()
            .find(|leaf| leaf.name.to_ascii_lowercase().contains("lexical"));
        let mut tasks: Vec<BoxFuture<'_, Option<(&'static str, Vec<RecalledCandidate>)>>> =
            Vec::new();

        for split in &plan.candidate_splits {
            let is_local = split
                .node_id
                .as_deref()
                .map(|node| node.eq_ignore_ascii_case(local_node_id))
                .unwrap_or(true);
            if is_local {
                let Some(leaf) = local_lexical else {
                    tracing::warn!(target: "search_pipeline", split_id = %split.split_id, "local lexical leaf unavailable; split skipped");
                    continue;
                };
                let src = leaf.source.clone();
                let timeout = self.timeout;
                let limit = plan.per_leaf_limit;
                let split_generation = split.generation;
                let split_id = split.split_id.clone();
                tasks.push(Box::pin(async move {
                    let name = src.source_name();
                    if let Some(actual) = src.snapshot_generation() {
                        if actual != split_generation {
                            tracing::warn!(
                                target: "search_pipeline",
                                split_id = %split_id,
                                expected_generation = split_generation,
                                actual_generation = actual,
                                "local split generation mismatch; serving pinned local snapshot"
                            );
                        }
                    }
                    match tokio::time::timeout(timeout, src.retrieve_split(&split_id, hydrated, request, limit)).await {
                        Ok(Ok(batch)) => Some((name, batch)),
                        Ok(Err(e)) => {
                            tracing::warn!(target: "search_pipeline", source = name, split_id = %split_id, error = %e, "local leaf failed (fail-open)");
                            None
                        }
                        Err(_) => {
                            tracing::warn!(target: "search_pipeline", source = name, split_id = %split_id, timeout_ms = timeout.as_millis() as u64, "local leaf timed out (fail-open)");
                            None
                        }
                    }
                }));
            } else if let Some(client) = remote {
                let leaf_request = RemoteLeafRequest {
                    split_id: split.split_id.clone(),
                    index_name: split.index_name.clone(),
                    node_id: split.node_id.clone().unwrap_or_default(),
                    uri: split.uri.clone(),
                    generation: split.generation,
                    snapshot_generation: plan.snapshot_generation,
                };
                let timeout = self.timeout;
                let limit = plan.per_leaf_limit;
                tasks.push(Box::pin(async move {
                    let name = "remote_leaf";
                    let node_id = leaf_request.node_id.clone();
                    let split_id = leaf_request.split_id.clone();
                    let remote_call = REMOTE_LEAF_POOL.run(
                        client.retrieve(&leaf_request, hydrated, request, limit),
                    );
                    match tokio::time::timeout(timeout, remote_call).await {
                        Ok(Ok(batch)) => Some((name, batch)),
                        Ok(Err(e)) => {
                            tracing::warn!(target: "search_pipeline", source = name, node_id = %node_id, split_id = %split_id, error = %e, "remote leaf failed (fail-open)");
                            None
                        }
                        Err(_) => {
                            tracing::warn!(target: "search_pipeline", source = name, node_id = %node_id, split_id = %split_id, timeout_ms = timeout.as_millis() as u64, "remote leaf timed out (fail-open)");
                            None
                        }
                    }
                }));
            } else {
                tracing::warn!(
                    target: "search_pipeline",
                    split_id = %split.split_id,
                    node_id = ?split.node_id,
                    "remote leaf skipped: no RemoteLeafClient configured (fail-open)"
                );
            }
        }

        if include_auxiliary {
            for leaf in self
                .leaves
                .iter()
                .filter(|leaf| !leaf.name.to_ascii_lowercase().contains("lexical"))
            {
                let src = leaf.source.clone();
                let timeout = self.timeout;
                let limit = plan.per_leaf_limit;
                tasks.push(Box::pin(async move {
                    let name = src.source_name();
                    match tokio::time::timeout(timeout, src.retrieve(hydrated, request, limit)).await {
                        Ok(Ok(batch)) => Some((name, batch)),
                        Ok(Err(e)) => {
                            tracing::warn!(target: "search_pipeline", source = name, error = %e, "auxiliary source failed (fail-open)");
                            None
                        }
                        Err(_) => {
                            tracing::warn!(target: "search_pipeline", source = name, timeout_ms = timeout.as_millis() as u64, "auxiliary source timed out (fail-open)");
                            None
                        }
                    }
                }));
            }
        }

        let batches = join_all(tasks).await;
        let mut merged: HashMap<String, RecalledCandidate> = HashMap::new();
        let mut ok_sources = 0usize;
        for (_, batch) in batches.into_iter().flatten() {
            ok_sources += 1;
            merge_recalled_batch(&mut merged, batch);
        }
        (merged, ok_sources)
    }
}

/// P0-2 LeafSearcher：本地叶子检索器（Node 0 直接包 CandidateSource；远程 searcher 未来只换 adapter）。
#[derive(Clone)]
pub struct LeafSearcher {
    pub name: &'static str,
    pub source: Arc<dyn CandidateSource>,
}

/// P0-2 SearchCoordinator：生成 SearchPlan（候选 leaf、每 leaf 预算、快照世代）并对本地 leaf fan-out 合并。
pub struct SearchCoordinator {
    leaves: Vec<LeafSearcher>,
    timeout: std::time::Duration,
}

impl SearchCoordinator {
    pub fn new(sources: Vec<Arc<dyn CandidateSource>>, timeout_ms: u64) -> Self {
        let leaves = sources
            .into_iter()
            .map(|source| LeafSearcher {
                name: source.source_name(),
                source,
            })
            .collect();
        Self {
            leaves,
            timeout: std::time::Duration::from_millis(timeout_ms.max(1)),
        }
    }
    pub fn leaves(&self) -> &[LeafSearcher] {
        &self.leaves
    }

    /// 钉住全部候选源当前快照。Tantivy adapter 返回固定 Searcher；其它源包一层实时适配器。
    pub fn pin(&self) -> PinnedSearchCoordinator {
        let leaves: Vec<PinnedLeafSearcher> = self
            .leaves
            .iter()
            .map(|leaf| {
                let snapshot = leaf.source.pin_snapshot().unwrap_or_else(|| {
                    Arc::new(LiveCandidateSnapshot {
                        source: leaf.source.clone(),
                    })
                });
                PinnedLeafSearcher {
                    name: leaf.name,
                    source: snapshot,
                }
            })
            .collect();
        let snapshot_generation = leaves
            .iter()
            .filter_map(|leaf| leaf.source.snapshot_generation())
            .max()
            .unwrap_or(0);
        PinnedSearchCoordinator {
            leaves,
            timeout: self.timeout,
            snapshot_generation,
        }
    }

    pub fn build_plan(&self, limit: usize) -> SearchPlan {
        self.pin().build_plan(limit)
    }

    pub async fn gather(
        &self,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> (HashMap<String, RecalledCandidate>, usize) {
        let pinned = self.pin();
        let plan = pinned.build_plan(limit);
        pinned.gather_with_plan(hydrated, request, &plan).await
    }

    pub async fn gather_with_plan(
        &self,
        hydrated: &HydratedQuery,
        request: &SearchRequest,
        plan: &SearchPlan,
    ) -> (HashMap<String, RecalledCandidate>, usize) {
        self.pin().gather_with_plan(hydrated, request, plan).await
    }

    pub fn lexical_only(&self) -> SearchCoordinator {
        let sources: Vec<Arc<dyn CandidateSource>> = self
            .leaves
            .iter()
            .filter(|leaf| leaf.name.to_ascii_lowercase().contains("lexical"))
            .map(|leaf| leaf.source.clone())
            .collect();
        SearchCoordinator::new(sources, self.timeout.as_millis() as u64)
    }
}
/// 管线术语：CandidateProvider 是 SearchCoordinator 的类型别名（保持既有导出名）。
pub type CandidateProvider = SearchCoordinator;

/// FeatureBundle：候选与主体特征水合结果（主体档案、黑名单、单条隐藏集合）。
#[derive(Default)]
pub struct FeatureBundle {
    pub peers: HashMap<i64, TgPeer>,
    pub blacklisted: HashSet<i64>,
    pub hidden_docs: HashSet<String>,
    pub seen_doc_ids: HashSet<String>,
    pub seen_peer_ids: HashSet<i64>,
}

/// FeatureProvider：成批读取主体与可见性特征；读失败 fail-open 为空特征。
pub struct FeatureProvider;

impl FeatureProvider {
    pub async fn hydrate(
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle {
        let peer_ids: Vec<i64> = merged
            .values()
            .map(|c| c.document.peer_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let peers = storage.get_peers_batch(&peer_ids).await.unwrap_or_default();
        let mut peer_keys: Vec<(i64, Option<String>)> = Vec::new();
        let mut seen_peers = HashSet::new();
        for cand in merged.values() {
            if seen_peers.insert(cand.document.peer_id) {
                peer_keys.push((cand.document.peer_id, cand.document.peer_username.clone()));
            }
        }
        let blacklisted = storage.blacklisted_peers(&peer_keys).await.unwrap_or_default();
        let candidate_doc_ids: Vec<String> = merged.keys().cloned().collect();
        let hidden_docs = storage
            .hidden_document_ids(&candidate_doc_ids)
            .await
            .unwrap_or_default();
        let seen = match tg_user_id {
            Some(uid) => sousou_core::load_user_seen_state(storage, uid, 30).await,
            None => sousou_core::UserSeenState::default(),
        };
        FeatureBundle {
            peers,
            blacklisted,
            hidden_docs,
            seen_doc_ids: seen.seen_doc_ids.into_iter().collect(),
            seen_peer_ids: seen.seen_peer_ids.into_iter().collect(),
        }
    }
}

/// B13：特征水合端口。默认实现就是现有 `FeatureProvider::hydrate`；测试/部署可注入替代实现。
#[async_trait]
pub trait FeatureHydrator: Send + Sync {
    async fn hydrate(
        &self,
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle;
}

pub struct DefaultFeatureHydrator;

#[async_trait]
impl FeatureHydrator for DefaultFeatureHydrator {
    async fn hydrate(
        &self,
        storage: &dyn StorageRepository,
        merged: &HashMap<String, RecalledCandidate>,
        tg_user_id: Option<i64>,
    ) -> FeatureBundle {
        FeatureProvider::hydrate(storage, merged, tg_user_id).await
    }
}
/// `VisibilityPolicy::evaluate` 里 `safety_gate` 的判定口径（同一份规则，
/// 见 `sousou_core::index_contract::VisibilityPolicy::evaluate`）；这里抽出来
/// 只为了在 FilterPolicy 里能提前短路，避免为必然被 Hide 的候选做文本归一化。
fn is_safety_gate_reason(gate_reason: &str) -> bool {
    let gate = gate_reason.trim().to_ascii_lowercase();
    gate.starts_with("safety_redline") || gate.starts_with("csam")
}

/// FilterPolicy：可见性、安全模式、分类/分支/类型与垂类过滤。
pub struct FilterPolicy;

impl FilterPolicy {
    pub fn filter(
        req: &SearchRequest,
        hydrated: &HydratedQuery,
        features: &FeatureBundle,
        merged: HashMap<String, RecalledCandidate>,
    ) -> (Vec<RecalledCandidate>, usize) {
        let mut visible_candidates = Vec::with_capacity(merged.len());
        let mut safe_ios_filtered_count = 0usize;
        for (_, cand) in merged {
            let doc = &cand.document;
            let peer = features.peers.get(&doc.peer_id);
            // P-8 前置快路径：`minor_age_signal` 只有在「本来会放行」的候选上才影响判决
            // （`VisibilityPolicy::evaluate_flags` 里 hidden / blacklisted /
            // not_indexed / safety_gate 都无条件 Hide，`minor_age_signal` 不改变结论）。
            // 先把这些候选跳过，省掉每次 3 次堆分配（`format!` + `to_lowercase` +
            // `collect`）的文本归一化；未被跳过的候选仍走完整判定与计数口径。
            if features.hidden_docs.contains(&doc.doc_id)
                || features.blacklisted.contains(&doc.peer_id)
                || peer.map(|p| !p.is_indexed()).unwrap_or(false)
                || is_safety_gate_reason(&doc.gate_reason)
            {
                continue;
            }
            let age_text = format!("{} {}", doc.title, doc.body);
            let compact: String = age_text
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let minor_age_signal =
                crate::video_vertical::explicit_minor_age(&compact).is_some()
                    || crate::video_vertical::SafetySentinel::needs_age_review(&age_text).is_some();
            let decision = VisibilityPolicy::evaluate(&VisibilityInput {
                surface: "search",
                doc,
                peer,
                hidden_doc: features.hidden_docs.contains(&doc.doc_id),
                blacklisted: features.blacklisted.contains(&doc.peer_id),
                bot_profile: req.bot_profile,
                minor_filter: req.minor_filter,
                minor_age_signal,
            });
            if matches!(decision.action, VisibilityAction::Hide | VisibilityAction::AgeGate) {
                if decision.reason_codes.iter().any(|r| r == "safe_ios_adult") {
                    safe_ios_filtered_count += 1;
                }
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
            if let Some(branch) = req.branch() {
                if doc.doc_kind.branch() != branch {
                    continue;
                }
            }
            if let Some(kind) = req.kind_filter() {
                if doc.doc_kind != kind {
                    continue;
                }
            }
            if let Some(code) = req.facet_code("video") {
                if !crate::vertical::current().matches_filter(doc, code) {
                    continue;
                }
            }
            visible_candidates.push(cand);
        }
        (visible_candidates, safe_ios_filtered_count)
    }
}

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
/// ScoringPolicy：相关性门禁 + 白盒 HeavyRanker（RRF / BM25 / 向量 / TGCred / 质量 /
/// 互动 / 新鲜度 / 贝叶斯 CTR / 亲和 / 关键词目标 / 惩罚）+ 分层排序。
pub struct ScoringPolicy;

impl ScoringPolicy {
    pub async fn rank(
        storage: &dyn StorageRepository,
        weights: &RankingWeights,
        req: &SearchRequest,
        hydrated: &HydratedQuery,
        features: &FeatureBundle,
        mut visible_candidates: Vec<RecalledCandidate>,
        config: &ProductPipelineConfig,
        rescorers: &[Arc<dyn Rescorer>],
    ) -> ScoringOutcome {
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

fn exploration_unit(uid: i64, doc_id: &str) -> f64 {
    let mut h = (uid as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ 0x517cc1b727220a95;
    for byte in doc_id.as_bytes() {
        h ^= *byte as u64;
        h = h.wrapping_mul(0x100000001b3).rotate_left(7);
    }
    (h % 10_000) as f64 / 10_000.0
}

fn debunch_page(page: &mut Vec<RankedHit>) {
    if page.len() < 3 {
        return;
    }
    let mut remaining = std::mem::take(page);
    let mut arranged: Vec<RankedHit> = Vec::with_capacity(remaining.len());
    while !remaining.is_empty() {
        let avoid = arranged.last().map(|hit| hit.document.peer_id);
        let pos = remaining
            .iter()
            .position(|hit| Some(hit.document.peer_id) != avoid)
            .unwrap_or(0);
        arranged.push(remaining.remove(pos));
    }
    *page = arranged;
}

pub struct SlotPlan {
    /// 所有自然结果页（首页可能因广告少于 page_size；末页可不满）。
    pub pages: Vec<Vec<RankedHit>>,
    pub total_candidates: usize,
    pub ad_count_for_page: usize,
    pub keyword_rank_ad_count: usize,
}

/// B13：多样性/去重策略端口。默认实现等价于现有 SimHash/视频指纹折叠 + debunch。
pub trait DiversityPolicy: Send + Sync {
    /// 返回 candidate 与 selected 中第一个重复项的下标；None 表示保留。
    fn duplicate_of(
        &self,
        candidate: &RankedHit,
        selected: &[RankedHit],
        weights: &RankingWeights,
    ) -> Option<usize>;
    /// 页面级重排（默认实现执行 debunch）。
    fn reorder_page(&self, page: &mut Vec<RankedHit>);
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultDiversityPolicy;

impl DiversityPolicy for DefaultDiversityPolicy {
    fn duplicate_of(
        &self,
        candidate: &RankedHit,
        selected: &[RankedHit],
        weights: &RankingWeights,
    ) -> Option<usize> {
        selected.iter().position(|primary| {
            let text_clone = candidate.document.simhash != 0
                && primary.document.simhash != 0
                && hamming_distance(candidate.document.simhash, primary.document.simhash)
                    <= weights.simhash_hamming_threshold;
            let same_video_source = candidate.document.media_fingerprint != 0
                && candidate.document.media_fingerprint == primary.document.media_fingerprint;
            text_clone || same_video_source
        })
    }

    fn reorder_page(&self, page: &mut Vec<RankedHit>) {
        debunch_page(page);
    }
}
/// SlotPolicy：DiversitySelector（SimHash / 视频指纹折叠 + 同主体每页上限）
/// + 广告位扣减 + D/E/F/G 分层配额。一次性物化完整分页快照，之后翻页只读快照。
pub struct SlotPolicy;

impl SlotPolicy {
    pub async fn materialize(
        storage: &dyn StorageRepository,
        weights: &RankingWeights,
        page_size: usize,
        hydrated: &HydratedQuery,
        req: &SearchRequest,
        scored_hits: Vec<RankedHit>,
        tier_by_doc: &HashMap<String, u8>,
        tier_quotas_base: [usize; 4],
        has_top_ad: bool,
    ) -> SlotPlan {
        Self::materialize_with_diversity(
            storage,
            weights,
            page_size,
            hydrated,
            req,
            scored_hits,
            tier_by_doc,
            tier_quotas_base,
            has_top_ad,
            &DefaultDiversityPolicy,
        )
        .await
    }

    pub async fn materialize_with_diversity(
        storage: &dyn StorageRepository,
        weights: &RankingWeights,
        page_size: usize,
        hydrated: &HydratedQuery,
        req: &SearchRequest,
        scored_hits: Vec<RankedHit>,
        tier_by_doc: &HashMap<String, u8>,
        tier_quotas_base: [usize; 4],
        has_top_ad: bool,
        diversity: &dyn DiversityPolicy,
    ) -> SlotPlan {
        let w = weights;
        let page_size = page_size.max(1);
        let mut selected: Vec<RankedHit> = Vec::new();
        let mut peer_page_counts: HashMap<i64, usize> = HashMap::new();

        'cand_loop: for hit in scored_hits {
            // 6a. DiversityPolicy：默认实现为 SimHash/视频指纹折叠。
            if let Some(idx) = diversity.duplicate_of(&hit, &selected, w) {
                selected[idx].folded_similar_count += 1;
                continue 'cand_loop;
            }

            // 6b. Per-peer diversity cap within each page bucket
            if hydrated.forced_peer_username.is_none() {
                let page_bucket = selected.len() / page_size;
                let key = (page_bucket as i64) * 1_000_000_000_000 + hit.document.peer_id.abs();
                let count = peer_page_counts.entry(key).or_insert(0);
                if *count >= w.max_per_peer_per_page {
                    continue;
                }
                *count += 1;
            }

            selected.push(hit);
        }

        let keyword_norm = normalize_keyword(&req.raw_query);
        let mut keyword_rank_ad_count = 0usize;
        if !keyword_norm.is_empty() {
            let now = Utc::now();
            let candidates = storage
                .list_active_keyword_rank_candidates(&keyword_norm, now, 200)
                .await
                .unwrap_or_default();
            let best_keyword = candidates.first().map(|o| normalize_keyword(&o.keyword));
            keyword_rank_ad_count = candidates
                .into_iter()
                .filter(|o| Some(normalize_keyword(&o.keyword)) == best_keyword)
                .take(AD_KEYWORD_RANK_COUNT as usize)
                .filter(|o| o.rank_position.is_some() && !o.target_url.trim().is_empty())
                .count();
        }
        let ad_count_for_page = usize::from(has_top_ad) + keyword_rank_ad_count;

        let total_candidates = selected.len();
        let mut buckets: [std::collections::VecDeque<RankedHit>; 4] = Default::default();
        let mut unranked: std::collections::VecDeque<RankedHit> = std::collections::VecDeque::new();
        for hit in selected {
            let rank = tier_by_doc.get(&hit.document.doc_id).copied().unwrap_or(0);
            match rank {
                4 => buckets[0].push_back(hit),
                3 => buckets[1].push_back(hit),
                2 => buckets[2].push_back(hit),
                1 => buckets[3].push_back(hit),
                _ => unranked.push_back(hit),
            }
        }

        let mut pages: Vec<Vec<RankedHit>> = Vec::new();
        let mut page_no = 1usize;
        loop {
            let ad_n = if page_no == 1 { ad_count_for_page } else { 0 };
            let q = tier_quotas(page_size, ad_n, tier_quotas_base);
            let mut current: Vec<RankedHit> = Vec::new();
            for i in 0..4 {
                for _ in 0..q[i] {
                    if let Some(hit) = buckets[i].pop_front() {
                        current.push(hit);
                    }
                }
            }
            let want = page_size.saturating_sub(ad_n);
            while current.len() < want {
                let mut filled = false;
                for i in 0..4 {
                    if let Some(hit) = buckets[i].pop_front() {
                        current.push(hit);
                        filled = true;
                        break;
                    }
                }
                if !filled {
                    if let Some(hit) = unranked.pop_front() {
                        current.push(hit);
                        filled = true;
                    }
                }
                if !filled {
                    break;
                }
            }
            let has_more = buckets.iter().any(|b| !b.is_empty()) || !unranked.is_empty();
            if current.is_empty() && !has_more {
                break;
            }
            diversity.reorder_page(&mut current);
            pages.push(current);
            if !has_more {
                break;
            }
            page_no += 1;
            if page_no > 10_000 {
                break;
            }
        }

        SlotPlan {
            pages,
            total_candidates,
            ad_count_for_page,
            keyword_rank_ad_count,
        }
    }
}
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

    #[allow(clippy::too_many_arguments)]
    async fn run_side_effects(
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
    ) -> (SideEffectOutcome, bool) {
        let timeout = Duration::from_millis(self.config.side_effect_timeout_ms.max(1));
        match tokio::time::timeout(
            timeout,
            self.side_effects.emit(
                storage,
                req,
                page,
                page_hits,
                top_ad,
                button_sponsor,
                precomputed_ranked_ads,
                total_candidates,
                latency_ms,
            ),
        )
        .await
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

    fn response_from_pack(
        &self,
        pack: &SearchSnapshotPack,
        page_number: usize,
        hits: Vec<RankedHit>,
        ranked_ads: Vec<RankedAdSlot>,
        top_ad: Option<SponsoredSlot>,
        button_sponsor: Option<SponsoredSlot>,
        next_cursor: Option<String>,
        previous_cursor: Option<String>,
        latency_ms: u64,
    ) -> SearchResponse {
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
            .run_side_effects(
                self.storage.as_ref(),
                &req,
                page_number,
                &hits,
                top_ad.as_ref(),
                button_sponsor.as_ref(),
                precomputed_ads,
                pack.total_candidates,
                elapsed_ms,
            )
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
            page_number,
            hits,
            if is_first {
                effects.ranked_ads
            } else {
                Vec::new()
            },
            top_ad,
            button_sponsor,
            next_cursor,
            previous_cursor,
            latency_ms,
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
        let scored = ScoringPolicy::rank(
            self.storage.as_ref(),
            &w,
            &req,
            &hydrated,
            &features,
            visible,
            &self.config,
            &self.rescorers,
        )
        .await;
        let slot = SlotPolicy::materialize_with_diversity(
            self.storage.as_ref(),
            &w,
            page_size,
            &hydrated,
            &req,
            scored.scored_hits,
            &scored.tier_by_doc,
            self.config.tier_quotas,
            false,
            self.diversity.as_ref(),
        )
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
            1,
            hits,
            Vec::new(),
            None,
            None,
            next_cursor,
            None,
            started.elapsed().as_millis() as u64,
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
        let scored = ScoringPolicy::rank(
            self.storage.as_ref(),
            &w,
            &req,
            &hydrated,
            &features,
            visible_candidates,
            &self.config,
            &self.rescorers,
        )
        .await;
        let score_us = t4.elapsed().as_micros() as u64;

        let (top_ad, button_sponsor) = self.ads.select_ads(&hydrated, req.bot_profile).await;

        // Stage 6: Diversity / quota / complete snapshot pagination
        let t5 = Instant::now();
        let slot = SlotPolicy::materialize_with_diversity(
            self.storage.as_ref(),
            &w,
            page_size,
            &hydrated,
            &req,
            scored.scored_hits,
            &scored.tier_by_doc,
            self.config.tier_quotas,
            top_ad.is_some(),
            self.diversity.as_ref(),
        )
        .await;
        let slot_us = t5.elapsed().as_micros() as u64;
        let first_page_hits = slot.pages.first().cloned().unwrap_or_default();

        // Stage 7: Side effects for the first page (never block response on write failures)
        let t6 = Instant::now();
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let (effects, side_effect_timed_out) = self
            .run_side_effects(
                self.storage.as_ref(),
                &req,
                1,
                &first_page_hits,
                top_ad.as_ref(),
                button_sponsor.as_ref(),
                None,
                slot.total_candidates,
                elapsed_ms,
            )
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
            1,
            first_page_hits,
            effects.ranked_ads,
            top_ad,
            button_sponsor,
            next_cursor,
            None,
            latency_ms,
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
    fn tier_quotas_follow_the_configured_base_and_ads_deduct_from_g_up() {
        assert_eq!(tier_quotas(10, 0, [4, 3, 2, 1]), [4, 3, 2, 1]);
        // 自定义配额不写死：整页按配置顺序取 D/E/F/G。
        assert_eq!(tier_quotas(10, 0, [1, 2, 3, 4]), [1, 2, 3, 4]);
        // 广告从低到高扣减：5 个广告先扣 G(4)，再扣 F(3) 的 1 个。
        assert_eq!(tier_quotas(10, 5, [1, 2, 3, 4]), [1, 2, 2, 0]);
        // 广告占满整页时自然位为 0（首页全广告不计算配额）。
        assert_eq!(tier_quotas(10, 10, [4, 3, 2, 1]), [0, 0, 0, 0]);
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

    fn provider_test_doc(id: &str) -> IndexedDocument {
        IndexedDocument {
            doc_id: id.into(),
            doc_kind: DocKind::Post,
            peer_id: -1,
            peer_username: None,
            peer_title: String::new(),
            message_id: None,
            url: format!("https://t.me/test/{id}"),
            title: "test".into(),
            body: "test".into(),
            media_codes: vec![],
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            status: PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        }
    }

    struct StaticSource {
        name: &'static str,
        doc_id: &'static str,
        delay_ms: u64,
        fail: bool,
    }

    #[async_trait::async_trait]
    impl CandidateSource for StaticSource {
        fn source_name(&self) -> &'static str {
            self.name
        }
        async fn retrieve(
            &self,
            _query: &HydratedQuery,
            _request: &SearchRequest,
            _limit: usize,
        ) -> Result<Vec<RecalledCandidate>> {
            if self.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
            }
            if self.fail {
                return Err(SousouError::Internal("candidate source failed".into()));
            }
            Ok(vec![RecalledCandidate {
                document: provider_test_doc(self.doc_id),
                lexical_rank: Some(1),
                lexical_score: 1.0,
                vector_rank: None,
                vector_score: 0.0,
            }])
        }
    }

    fn test_split(
        split_id: &str,
        node: &str,
        generation: u64,
        state: &str,
        tags: &[&str],
        time_range: Option<(u64, u64)>,
    ) -> IndexSplit {
        IndexSplit {
            split_id: split_id.into(),
            index_name: LEXICAL_INDEX_NAME.into(),
            doc_mapping_version: LEXICAL_MAPPING_VERSION,
            uri: format!("ram://{node}/{split_id}"),
            state: state.into(),
            generation,
            doc_count: 1,
            created_at: Utc::now(),
            time_range,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            maturity: "published".into(),
            source_id: None,
            node_id: Some(node.into()),
            shard_id: None,
            delete_opstamp: Some(generation),
            num_merge_ops: 0,
            doc_mapping_uid: format!("sousou_lexical:v{LEXICAL_MAPPING_VERSION}"),
        }
    }

    struct RemoteStub {
        doc_id: &'static str,
        fail: bool,
        calls: std::sync::Mutex<Vec<(String, String, u64, u64, usize)>>,
    }

    #[async_trait::async_trait]
    impl RemoteLeafClient for RemoteStub {
        async fn retrieve(
            &self,
            leaf: &RemoteLeafRequest,
            _query: &HydratedQuery,
            _request: &SearchRequest,
            limit: usize,
        ) -> Result<Vec<RecalledCandidate>> {
            self.calls.lock().unwrap().push((
                leaf.split_id.clone(),
                leaf.node_id.clone(),
                leaf.generation,
                leaf.snapshot_generation,
                limit,
            ));
            if self.fail {
                return Err(SousouError::Internal("remote leaf failed".into()));
            }
            Ok(vec![RecalledCandidate {
                document: provider_test_doc(self.doc_id),
                lexical_rank: Some(1),
                lexical_score: 2.0,
                vector_rank: None,
                vector_score: 0.0,
            }])
        }
    }

    #[test]
    fn catalog_plan_prunes_metadata_and_splits_budget_across_leaves() {
        let splits = vec![
            test_split(
                "sousou_lexical:00000003",
                "node-0",
                3,
                "published",
                &["post"],
                Some((10, 40)),
            ),
            test_split(
                "sousou_lexical:00000005",
                "node-1",
                5,
                "published",
                &["post"],
                Some((30, 50)),
            ),
            test_split(
                "sousou_lexical:00000004",
                "node-2",
                4,
                "published",
                &["channel"],
                Some((30, 50)),
            ),
            test_split(
                "sousou_lexical:00000009",
                "node-3",
                9,
                "retired",
                &["post"],
                Some((30, 50)),
            ),
        ];
        let filter = SplitPruneFilter {
            time_from: Some(25),
            time_to: Some(35),
            required_tags: vec!["post".into()],
            source_id: None,
            node_id: None,
            doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
        };
        let provider = CandidateProvider::new(Vec::new(), 100);
        let pinned = provider.pin();
        let plan = pinned.build_catalog_plan(&splits, &filter, 11);
        assert_eq!(plan.candidate_splits.len(), 2, "only matching published splits survive");
        assert_eq!(plan.pruned_splits, 2);
        assert_eq!(plan.per_leaf_limit, 6, "ceil(11 / 2) budget per leaf");
        assert_eq!(plan.snapshot_generation, 5);
        assert!(plan
            .candidate_leaves
            .contains(&"node-0/sousou_lexical:00000003".to_string()));
        assert!(plan
            .candidate_leaves
            .contains(&"node-1/sousou_lexical:00000005".to_string()));

        let all_pruned = pinned.build_catalog_plan(
            &splits,
            &SplitPruneFilter {
                required_tags: vec!["audio".into()],
                doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
                ..Default::default()
            },
            10,
        );
        assert!(all_pruned.candidate_splits.is_empty());
        assert!(all_pruned.candidate_leaves.is_empty());
        assert_eq!(all_pruned.pruned_splits, 4);
        assert_eq!(all_pruned.per_leaf_limit, 10);

        // 缺失元数据的老 split 必须保守保留，不能误剪造成漏召回。
        let legacy = test_split(
            "legacy",
            "node-9",
            1,
            "published",
            &[],
            None,
        );
        assert!(legacy.matches_prune(&filter));
    }

    #[test]
    fn split_prune_filter_reads_existing_search_facets_only() {
        let mut req = SearchRequest::default();
        req.category_filter = Some(DocKind::Video);
        let f = SplitPruneFilter::from_search_request(&req);
        assert_eq!(f.required_tags, vec!["video".to_string()]);
        assert_eq!(f.doc_mapping_version, Some(LEXICAL_MAPPING_VERSION));

        req.category_filter = None;
        req.facets.insert("kind".into(), "audio".into());
        let f = SplitPruneFilter::from_search_request(&req);
        assert_eq!(f.required_tags, vec!["audio".to_string()]);

        req.facets.clear();
        req.branch_filter = Some("bot".into());
        let f = SplitPruneFilter::from_search_request(&req);
        assert_eq!(f.required_tags, vec!["bot".to_string()]);

        req.branch_filter = Some("content".into());
        let f = SplitPruneFilter::from_search_request(&req);
        assert!(f.required_tags.is_empty(), "content covers multiple doc kinds");
    }

    #[tokio::test]
    async fn remote_leaf_stub_merges_partial_top_k_with_local_leaf_and_auxiliary() {
        let provider = CandidateProvider::new(
            vec![
                Arc::new(StaticSource {
                    name: "tantivy_earlybird_lexical",
                    doc_id: "d1",
                    delay_ms: 0,
                    fail: false,
                }),
                Arc::new(StaticSource {
                    name: "qdrant_twhin_semantic",
                    doc_id: "d3",
                    delay_ms: 0,
                    fail: false,
                }),
            ],
            1000,
        );
        let pinned = provider.pin();
        let splits = vec![
            test_split(
                "sousou_lexical:00000001",
                "node-0",
                1,
                "published",
                &["post"],
                Some((1, 2)),
            ),
            test_split(
                "sousou_lexical:00000002",
                "node-1",
                2,
                "published",
                &["post"],
                Some((1, 2)),
            ),
        ];
        let plan = pinned.build_catalog_plan(
            &splits,
            &SplitPruneFilter {
                required_tags: vec!["post".into()],
                doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
                ..Default::default()
            },
            10,
        );
        assert_eq!(plan.per_leaf_limit, 5);
        let stub = RemoteStub {
            doc_id: "d2",
            fail: false,
            calls: std::sync::Mutex::new(Vec::new()),
        };
        let hydrated = HydratedQuery::default();
        let request = SearchRequest::default();
        let pool_before = remote_leaf_pool_metrics().acquired_total;
        let (merged, ok_sources) = pinned
            .gather_catalog_with_plan(&hydrated, &request, &plan, "node-0", Some(&stub), true)
            .await;
        let pool_after = remote_leaf_pool_metrics().acquired_total;
        assert!(pool_after > pool_before, "remote leaf call must use its resource pool");
        assert_eq!(ok_sources, 3, "local lexical + remote leaf + local auxiliary");
        assert!(merged.contains_key("d1"));
        assert!(merged.contains_key("d2"));
        assert!(merged.contains_key("d3"));
        let calls = stub.calls.lock().unwrap();
        assert_eq!(
            calls.as_slice(),
            &[(
                "sousou_lexical:00000002".to_string(),
                "node-1".to_string(),
                2,
                2,
                5
            )]
        );
    }

    #[tokio::test]
    async fn remote_leaf_failure_is_fail_open() {
        let provider = CandidateProvider::new(
            vec![Arc::new(StaticSource {
                name: "tantivy_earlybird_lexical",
                doc_id: "d1",
                delay_ms: 0,
                fail: false,
            })],
            1000,
        );
        let pinned = provider.pin();
        let splits = vec![
            test_split(
                "sousou_lexical:00000001",
                "node-0",
                1,
                "published",
                &["post"],
                Some((1, 2)),
            ),
            test_split(
                "sousou_lexical:00000002",
                "node-1",
                2,
                "published",
                &["post"],
                Some((1, 2)),
            ),
        ];
        let plan = pinned.build_catalog_plan(
            &splits,
            &SplitPruneFilter {
                required_tags: vec!["post".into()],
                doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
                ..Default::default()
            },
            10,
        );
        let stub = RemoteStub {
            doc_id: "d2",
            fail: true,
            calls: std::sync::Mutex::new(Vec::new()),
        };
        let (merged, ok_sources) = pinned
            .gather_catalog_with_plan(
                &HydratedQuery::default(),
                &SearchRequest::default(),
                &plan,
                "node-0",
                Some(&stub),
                false,
            )
            .await;
        assert_eq!(ok_sources, 1, "remote failure must not drop local leaf");
        assert!(merged.contains_key("d1"));
        assert!(!merged.contains_key("d2"));
    }

    #[tokio::test]
    async fn candidate_provider_fails_open_on_error_and_timeout() {
        let provider = CandidateProvider::new(
            vec![
                Arc::new(StaticSource { name: "ok", doc_id: "d1", delay_ms: 0, fail: false }),
                Arc::new(StaticSource { name: "err", doc_id: "d2", delay_ms: 0, fail: true }),
                Arc::new(StaticSource { name: "slow", doc_id: "d3", delay_ms: 300, fail: false }),
            ],
            20,
        );
        let hydrated = HydratedQuery::default();
        let request = SearchRequest::default();
        let (merged, ok_sources) = provider.gather(&hydrated, &request, 10).await;
        assert_eq!(ok_sources, 1, "error + timeout sources fail open");
        assert_eq!(merged.len(), 1);
        assert!(merged.contains_key("d1"));
        assert!(!merged.contains_key("d2") && !merged.contains_key("d3"));
    }

    struct SlowSideEffect;

    #[async_trait::async_trait]
    impl SideEffectPort for SlowSideEffect {
        #[allow(clippy::too_many_arguments)]
        async fn emit(
            &self,
            _storage: &dyn StorageRepository,
            _req: &SearchRequest,
            _page: usize,
            _page_hits: &[RankedHit],
            _top_ad: Option<&SponsoredSlot>,
            _button_sponsor: Option<&SponsoredSlot>,
            _precomputed_ranked_ads: Option<&[RankedAdSlot]>,
            _total_candidates: usize,
            _latency_ms: u64,
        ) -> SideEffectOutcome {
            tokio::time::sleep(Duration::from_millis(200)).await;
            SideEffectOutcome::default()
        }
    }

    #[tokio::test]
    async fn side_effect_timeout_does_not_block_search_response() {
        let storage: Arc<dyn StorageRepository> =
            Arc::new(sousou_storage::MemoryStorage::new());
        let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
        let config = ProductPipelineConfig {
            side_effect_timeout_ms: 20,
            ..Default::default()
        };
        let pipeline = HomeMixerPipeline::with_config(
            storage,
            None,
            Vec::new(),
            weights,
            config,
        )
        .with_side_effects(Arc::new(SlowSideEffect));
        let started = Instant::now();
        let (resp, metrics) = pipeline
            .execute_with_metrics(SearchRequest {
                raw_query: "timeout".into(),
                page_size: 10,
                record_search_log: false,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(metrics.side_effect_timed_out);
        assert_eq!(metrics.report.surface, ProductSurface::Search);
        assert!(metrics.report.stages.iter().any(|s| s.stage == "slot"));
        assert!(
            started.elapsed() < Duration::from_millis(150),
            "side effect timeout must not block response: {:?}",
            started.elapsed()
        );
        assert!(resp.hits.is_empty());
    }

    #[tokio::test]
    async fn runtime_metrics_expose_query_cost_and_resource_pools() {
        let storage: Arc<dyn StorageRepository> =
            Arc::new(sousou_storage::MemoryStorage::new());
        let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
        let pipeline = HomeMixerPipeline::new(storage, None, Vec::new(), weights);
        let resp = pipeline
            .execute(SearchRequest {
                raw_query: "resource pool".into(),
                page_size: 10,
                record_search_log: false,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(resp.hits.is_empty());
        let runtime = pipeline.runtime_metrics();
        assert_eq!(runtime.queries_total, 1);
        assert!(runtime.quality_factor > 0.0);
        assert!(runtime.embedding_pool.limit > 0);
        assert!(runtime.remote_leaf_pool.limit > 0);
        let cost = runtime.last_query_cost.expect("query cost is recorded");
        assert_eq!(cost.page_size, 10);
        assert!(cost.estimated_units > 0);
        assert!(cost.effective_recall <= cost.base_recall);
    }
    #[test]
    fn debunch_spreads_adjacent_same_peer_hits_inside_a_page() {
        let mk = |id: &str| RankedHit {
            document: provider_test_doc(id),
            peer_tgcred: 0.5,
            peer_member_count: 100,
            impersonation_warning: false,
            is_short_preview_clip: false,
            folded_similar_count: 0,
            score: 1.0,
            breakdown: None,
        };
        let mut page = vec![mk("a"), mk("b"), mk("c"), mk("d"), mk("e")];
        for (i, item) in page.iter_mut().enumerate() {
            item.document.peer_id = [1, 1, 2, 2, 3][i];
        }
        debunch_page(&mut page);
        for pair in page.windows(2) {
            assert_ne!(
                pair[0].document.peer_id, pair[1].document.peer_id,
                "same-peer results must not stay adjacent after debunch"
            );
        }
    }

    #[test]
    fn exploration_unit_is_deterministic_and_bounded() {
        let a = exploration_unit(42, "doc-a");
        assert_eq!(a, exploration_unit(42, "doc-a"));
        assert!((0.0..1.0).contains(&a));
        assert_ne!(a, exploration_unit(43, "doc-a"));
    }

    #[tokio::test]
    async fn scoring_applies_seen_fatigue_penalty() {
        let storage: Arc<dyn StorageRepository> =
            Arc::new(sousou_storage::MemoryStorage::new());
        let weights = RankingWeights::default();
        let config = ProductPipelineConfig {
            exploration_ratio: 0.0,
            ..Default::default()
        };
        let hydrated = HydratedQuery {
            raw_query: "seen".into(),
            normalized_text: "seen".into(),
            ..Default::default()
        };
        let req = SearchRequest {
            raw_query: "seen".into(),
            tg_user_id: Some(42),
            record_search_log: false,
            ..Default::default()
        };
        let candidate = |id: &str| RecalledCandidate {
            document: provider_test_doc(id),
            lexical_rank: Some(0),
            lexical_score: 1.0,
            vector_rank: None,
            vector_score: 0.0,
        };
        let mut features = FeatureBundle {
            peers: HashMap::new(),
            blacklisted: HashSet::new(),
            hidden_docs: HashSet::new(),
            seen_doc_ids: HashSet::new(),
            seen_peer_ids: HashSet::new(),
        };
        features.seen_doc_ids.insert("seen-doc".into());
        let scored = ScoringPolicy::rank(
            storage.as_ref(),
            &weights,
            &req,
            &hydrated,
            &features,
            vec![candidate("seen-doc"), candidate("fresh-doc")],
            &config,
            &[],
        )
        .await;
        let score = |id: &str| {
            scored
                .scored_hits
                .iter()
                .find(|h| h.document.doc_id == id)
                .map(|h| h.score)
                .unwrap()
        };
        assert!(
            score("seen-doc") < score("fresh-doc"),
            "seen content should be demoted: seen={} fresh={}",
            score("seen-doc"),
            score("fresh-doc")
        );
    }
    struct FixedCandidates(Vec<RecalledCandidate>);

    #[async_trait::async_trait]
    impl CandidateSource for FixedCandidates {
        fn source_name(&self) -> &'static str {
            "fixed_test_source"
        }
        async fn retrieve(
            &self,
            _query: &HydratedQuery,
            _request: &SearchRequest,
            _limit: usize,
        ) -> Result<Vec<RecalledCandidate>> {
            Ok(self.0.clone())
        }
    }

    struct BoostBRescorer;

    #[async_trait::async_trait]
    impl Rescorer for BoostBRescorer {
        async fn rescore(&self, _ctx: &RescoreContext<'_>, hit: &mut RankedHit) {
            if hit.document.doc_id == "b" {
                hit.score += 100.0;
            }
        }
    }

    struct DropSimilarlyNamed;

    impl DiversityPolicy for DropSimilarlyNamed {
        fn duplicate_of(
            &self,
            _candidate: &RankedHit,
            selected: &[RankedHit],
            _weights: &RankingWeights,
        ) -> Option<usize> {
            if selected.is_empty() { None } else { Some(0) }
        }
        fn reorder_page(&self, _page: &mut Vec<RankedHit>) {}
    }

    struct MarkBSeenHydrator;

    #[async_trait::async_trait]
    impl FeatureHydrator for MarkBSeenHydrator {
        async fn hydrate(
            &self,
            _storage: &dyn StorageRepository,
            _merged: &HashMap<String, RecalledCandidate>,
            _tg_user_id: Option<i64>,
        ) -> FeatureBundle {
            let mut features = FeatureBundle::default();
            features.seen_doc_ids.insert("b".into());
            features
        }
    }

    fn pipeline_candidate(id: &str, peer_id: i64, score: f64) -> RecalledCandidate {
        let mut document = provider_test_doc(id);
        document.peer_id = peer_id;
        document.title = format!("title {id}");
        document.body = format!("body {id}");
        RecalledCandidate {
            document,
            lexical_rank: Some(0),
            lexical_score: score,
            vector_rank: None,
            vector_score: 0.0,
        }
    }

    #[tokio::test]
    async fn pluggable_rescorer_diversity_and_feature_hydrator_keep_default_golden() {
        let storage: Arc<dyn StorageRepository> =
            Arc::new(sousou_storage::MemoryStorage::new());
        let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
        let req = SearchRequest {
            raw_query: "pluggable".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        };
        let cands = || {
            vec![
                pipeline_candidate("a", -1, 1.0),
                pipeline_candidate("b", -2, 1.0),
            ]
        };

        // 默认：无 rescorer / 默认 diversity -> doc_id tie-break 为 a,b。
        let base = HomeMixerPipeline::new(
            storage.clone(),
            None,
            vec![Arc::new(FixedCandidates(cands()))],
            weights.clone(),
        );
        let base_ids: Vec<String> = base
            .execute(req.clone())
            .await
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.document.doc_id)
            .collect();
        assert_eq!(base_ids, vec!["a".to_string(), "b".to_string()]);

        // Rescorer 端口：boosting b 后顺序变为 b,a。
        let rescored = HomeMixerPipeline::new(
            storage.clone(),
            None,
            vec![Arc::new(FixedCandidates(cands()))],
            weights.clone(),
        )
        .with_rescorer(Arc::new(BoostBRescorer));
        let rescored_ids: Vec<String> = rescored
            .execute(req.clone())
            .await
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.document.doc_id)
            .collect();
        assert_eq!(rescored_ids, vec!["b".to_string(), "a".to_string()]);

        // DiversityPolicy 端口：自定义策略把第二条折叠到第一条。
        let deduped = HomeMixerPipeline::new(
            storage.clone(),
            None,
            vec![Arc::new(FixedCandidates(cands()))],
            weights.clone(),
        )
        .with_diversity_policy(Arc::new(DropSimilarlyNamed));
        let dedup_resp = deduped.execute(req.clone()).await.unwrap();
        assert_eq!(dedup_resp.hits.len(), 1);
        assert_eq!(dedup_resp.hits[0].folded_similar_count, 1);

        // FeatureHydrator 端口：把 b 标为已看后，b 的分数下降，a 反超。
        let scored_cands = vec![
            pipeline_candidate("a", -1, 1.0),
            pipeline_candidate("b", -2, 1.5),
        ];
        let base_scored = HomeMixerPipeline::new(
            storage.clone(),
            None,
            vec![Arc::new(FixedCandidates(scored_cands.clone()))],
            weights.clone(),
        );
        let base_order: Vec<String> = base_scored
            .execute(req.clone())
            .await
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.document.doc_id)
            .collect();
        assert_eq!(base_order, vec!["b".to_string(), "a".to_string()]);

        let hydrated = HomeMixerPipeline::new(
            storage,
            None,
            vec![Arc::new(FixedCandidates(scored_cands))],
            weights,
        )
        .with_feature_hydrator(Arc::new(MarkBSeenHydrator));
        let hydrated_order: Vec<String> = hydrated
            .execute(req)
            .await
            .unwrap()
            .hits
            .into_iter()
            .map(|h| h.document.doc_id)
            .collect();
        assert_eq!(
            hydrated_order,
            vec!["a".to_string(), "b".to_string()],
            "custom feature hydrator must feed into scoring"
        );
    }
}
