//! Stage 2 多路召回：`SearchCoordinator` / `LeafSearcher` 与钉住快照的
//! `PinnedSearchCoordinator`（本地 fan-out 与远程 leaf 合并）。
//!
//! 从 `pipeline.rs` 按阶段拆出（§3.5 一个阶段一个文件）；类型经 `pipeline::` 转出。

use async_trait::async_trait;
use chrono::Utc;
use futures::future::{join_all, BoxFuture};
use sousou_core::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::{REMOTE_LEAF_POOL};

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
