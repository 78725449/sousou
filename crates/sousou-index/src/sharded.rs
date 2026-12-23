//! B12：本地物理分片 adapter。
//!
//! 每个 shard 是独立的 Tantivy 目录 + 独立 `LocalIndexCatalog`，发布独立的 `IndexSplit`；
//! 节点级 catalog 通过 `IndexCatalog.active_splits` 聚合多个物理 split，SearchPlan 可按 split_id
//! 路由到单个 shard，也可以整源 fan-out 合并。

use crate::lexical::TantivyLexicalIndex;
use crate::ports::LexicalIndex;
use async_trait::async_trait;
use chrono::Utc;
use sousou_core::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub struct ShardedLexicalIndex {
    shards: Vec<TantivyLexicalIndex>,
    shard_names: Vec<String>,
}

impl ShardedLexicalIndex {
    /// 打开 N 个物理 shard；dir_path = Some(root) 时为 `<root>/shard-i`，各 shard 拥有独立 catalog.json。
    pub fn open(dir_path: Option<&str>, shard_count: usize) -> Result<Self> {
        Self::open_with_profile(dir_path, shard_count, active_analyzer_profile())
    }

    pub fn open_with_profile(
        dir_path: Option<&str>,
        shard_count: usize,
        profile: AnalyzerProfileSpec,
    ) -> Result<Self> {
        let effective_root = dir_path.map(|root| profile.effective_index_dir(root));
        Self::open_at_with_profile(effective_root.as_deref(), shard_count, profile)
    }

    /// 打开已经解析好 profile 物理根目录的分片索引。
    pub(crate) fn open_at_with_profile(
        root: Option<&str>,
        shard_count: usize,
        profile: AnalyzerProfileSpec,
    ) -> Result<Self> {
        let shard_count = shard_count.max(1);
        let mut shards = Vec::with_capacity(shard_count);
        let mut shard_names = Vec::with_capacity(shard_count);
        for index in 0..shard_count {
            let name = format!("shard-{index}");
            let shard_dir = root.map(|root| format!("{}/{}", root.trim_end_matches('/'), name));
            let shard = TantivyLexicalIndex::open_at_with_profile(
                shard_dir.as_deref(),
                sousou_core::index_delete_grace(),
                Some(&name),
                profile.clone(),
            )?;
            shards.push(shard);
            shard_names.push(name);
        }
        Ok(Self {
            shards,
            shard_names,
        })
    }

    pub fn shard_count(&self) -> usize {
        self.shards.len()
    }

    fn shard_for_doc(&self, doc_id: &str) -> usize {
        (fnv1a64(doc_id) as usize) % self.shards.len()
    }

    fn active_catalog(&self) -> Option<IndexCatalog> {
        let mut active_splits = Vec::new();
        let mut pending_deletes = Vec::new();
        for shard in &self.shards {
            let catalog = shard.catalog_snapshot();
            if let Some(active) = catalog.active_split {
                active_splits.push(active);
            }
            pending_deletes.extend(catalog.pending_deletes);
        }
        if active_splits.is_empty() {
            return None;
        }
        let active_split = active_splits.first().cloned();
        Some(IndexCatalog {
            index_name: LEXICAL_INDEX_NAME.to_string(),
            doc_mapping_version: active_splits.first().map(|s| s.doc_mapping_version).unwrap_or(LEXICAL_MAPPING_VERSION),
            active_split,
            active_splits,
            history: Vec::new(),
            updated_at: Utc::now(),
            pending_deletes,
        })
    }

    fn aggregate_receipt(&self, batch_docs: usize) -> Option<PublishReceipt> {
        let catalog = self.active_catalog()?;
        let generation = catalog
            .active_splits
            .iter()
            .map(|split| split.generation)
            .max()
            .unwrap_or(0);
        let doc_count = catalog.active_splits.iter().map(|split| split.doc_count).sum();
        let node_id = catalog
            .active_splits
            .iter()
            .find_map(|split| split.node_id.clone())
            .unwrap_or_else(sousou_core::collector_node_id);
        Some(PublishReceipt {
            index_name: catalog.index_name,
            generation,
            doc_count,
            batch_docs,
            committed_at: Utc::now(),
            node_id,
        })
    }

    fn facet_counts_local(&self, field: &str) -> Result<Vec<(String, usize)>> {
        let mut merged: HashMap<String, usize> = HashMap::new();
        for shard in &self.shards {
            for (key, count) in shard.facet_counts(field)? {
                *merged.entry(key).or_default() += count;
            }
        }
        let mut pairs: Vec<(String, usize)> = merged.into_iter().collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(pairs)
    }

    fn run_janitor_local(&self, policy: &RetentionPolicy) -> Result<IndexJanitorReport> {
        let mut report = IndexJanitorReport {
            executed_at: Some(Utc::now()),
            ..Default::default()
        };
        for shard in &self.shards {
            let one = shard.run_janitor(policy)?;
            report.purged_deletes += one.purged_deletes;
            report.pruned_history += one.pruned_history;
            report.remaining_pending_deletes += one.remaining_pending_deletes;
            report.remaining_history += one.remaining_history;
        }
        Ok(report)
    }

    fn pin_sharded_snapshot(&self) -> Arc<dyn CandidateSnapshot> {
        let mut shards = Vec::with_capacity(self.shards.len());
        let mut generation = 0u64;
        for (name, shard) in self.shard_names.iter().zip(self.shards.iter()) {
            let snapshot = shard.pin_current_snapshot();
            generation = generation.max(snapshot.snapshot_generation().unwrap_or(0));
            shards.push((name.clone(), snapshot));
        }
        Arc::new(ShardedLexicalSnapshot { shards, generation })
    }
}
fn fnv1a64(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn shard_name_from_split_id(split_id: &str) -> Option<&str> {
    split_id.split(':').nth(1).filter(|s| !s.is_empty())
}

struct ShardedLexicalSnapshot {
    shards: Vec<(String, Arc<dyn CandidateSnapshot>)>,
    generation: u64,
}

#[async_trait]
impl CandidateSnapshot for ShardedLexicalSnapshot {
    fn source_name(&self) -> &'static str {
        "tantivy_sharded_lexical"
    }

    fn snapshot_generation(&self) -> Option<u64> {
        Some(self.generation)
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let mut merged: HashMap<String, RecalledCandidate> = HashMap::new();
        for (_, shard) in &self.shards {
            if let Ok(batch) = shard.retrieve(query, request, limit).await {
                for cand in batch {
                    merged
                        .entry(cand.document.doc_id.clone())
                        .and_modify(|existing| {
                            if cand.lexical_score > existing.lexical_score {
                                *existing = cand.clone();
                            } else {
                                existing.vector_rank = existing.vector_rank.or(cand.vector_rank);
                                existing.vector_score = existing.vector_score.max(cand.vector_score);
                            }
                        })
                        .or_insert(cand);
                }
            }
        }
        let mut hits: Vec<RecalledCandidate> = merged.into_values().collect();
        hits.sort_by(|a, b| {
            b.lexical_score
                .partial_cmp(&a.lexical_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.document.doc_id.cmp(&b.document.doc_id))
        });
        for (rank, hit) in hits.iter_mut().enumerate() {
            hit.lexical_rank = Some(rank);
        }
        Ok(hits)
    }

    async fn retrieve_split(
        &self,
        split_id: &str,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let Some(name) = shard_name_from_split_id(split_id) else {
            return Ok(Vec::new());
        };
        let Some((_, shard)) = self.shards.iter().find(|(shard_name, _)| shard_name == name) else {
            return Ok(Vec::new());
        };
        shard.retrieve(query, request, limit).await
    }
}
#[async_trait]
impl crate::ports::IndexStatsPort for ShardedLexicalIndex {
    async fn peer_index_stats(&self, peer_ids: Option<&[i64]>) -> Result<Vec<PeerIndexStats>> {
        let mut merged: BTreeMap<i64, PeerIndexStats> = BTreeMap::new();
        for shard in &self.shards {
            for stats in shard.collect_peer_index_stats(peer_ids)? {
                merge_peer_index_stats(&mut merged, stats);
            }
        }
        if let Some(ids) = peer_ids {
            for peer_id in ids {
                merged.entry(*peer_id).or_insert_with(|| PeerIndexStats {
                    peer_id: *peer_id,
                    ..Default::default()
                });
            }
        }
        Ok(merged.into_values().collect())
    }
}

#[async_trait]
impl LexicalIndex for ShardedLexicalIndex {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>> {
        self.upsert_documents(std::slice::from_ref(doc)).await
    }

    async fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<Option<PublishReceipt>> {
        if docs.is_empty() {
            return Ok(None);
        }
        let mut groups: Vec<Vec<IndexedDocument>> = vec![Vec::new(); self.shards.len()];
        for doc in docs {
            groups[self.shard_for_doc(&doc.doc_id)].push(doc.clone());
        }
        for (index, group) in groups.iter().enumerate() {
            if !group.is_empty() {
                self.shards[index].upsert_documents(group)?;
            }
        }
        Ok(self.aggregate_receipt(docs.len()))
    }

    async fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &DocumentProjection,
    ) -> Result<Option<PublishReceipt>> {
        self.upsert_documents_projected(&[(doc, projection)]).await
    }

    async fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &DocumentProjection)],
    ) -> Result<Option<PublishReceipt>> {
        if docs.is_empty() {
            return Ok(None);
        }
        let mut groups: Vec<Vec<(&IndexedDocument, &DocumentProjection)>> =
            vec![Vec::new(); self.shards.len()];
        for (doc, projection) in docs {
            groups[self.shard_for_doc(&doc.doc_id)].push((*doc, *projection));
        }
        for (index, group) in groups.iter().enumerate() {
            if !group.is_empty() {
                self.shards[index].upsert_documents_projected(group)?;
            }
        }
        Ok(self.aggregate_receipt(docs.len()))
    }

    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        for shard in &self.shards {
            shard.remove_documents(doc_ids)?;
        }
        Ok(())
    }

    async fn facet_counts(&self, field: &str) -> Result<Vec<(String, usize)>> {
        self.facet_counts_local(field)
    }

    async fn run_janitor(&self, policy: &RetentionPolicy) -> Result<IndexJanitorReport> {
        self.run_janitor_local(policy)
    }

    async fn catalog_snapshot(&self) -> Option<IndexCatalog> {
        self.active_catalog()
    }

    async fn catalog_persist_stats(&self) -> Option<CatalogPersistStats> {
        let mut failures = 0u64;
        let mut last_error = None;
        for shard in &self.shards {
            if let Some(stats) = shard.catalog_persist_stats().await {
                failures += stats.failures;
                if last_error.is_none() {
                    last_error = stats.last_error;
                }
            }
        }
        Some(CatalogPersistStats {
            failures,
            last_error,
        })
    }
}

#[async_trait]
impl CandidateSource for ShardedLexicalIndex {
    fn source_name(&self) -> &'static str {
        "tantivy_sharded_lexical"
    }

    fn snapshot_generation(&self) -> Option<u64> {
        self.active_catalog().map(|catalog| {
            catalog
                .active_splits
                .iter()
                .map(|split| split.generation)
                .max()
                .unwrap_or(0)
        })
    }

    fn pin_snapshot(&self) -> Option<Arc<dyn CandidateSnapshot>> {
        Some(self.pin_sharded_snapshot())
    }

    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.pin_sharded_snapshot().retrieve(query, request, limit).await
    }

    async fn retrieve_split(
        &self,
        split_id: &str,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.pin_sharded_snapshot()
            .retrieve_split(split_id, query, request, limit)
            .await
    }
}
