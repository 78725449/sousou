//! 搜索引擎（`SearchEngine`）：文档索引、安全计数与管线装配。

use crate::doc_processor::{
    is_cross_post_candidate, DocProcessStats, DocProcessor, ProcessDecision, RuleDocProcessor,
    CROSS_POST_MIN_PEERS,
};
use crate::embedder::MultiBackendEmbedder;
use crate::gate::{GateReason, ValueGate};
use crate::lexical::TantivyLexicalIndex;
use crate::vector::HybridVectorStore;
use sousou_algo::{
    compute_simhash, compute_tgcred_and_scam_risk, vertical, HomeMixerPipeline,
};
use sousou_core::*;
use sousou_core::safety::{self, infer_nsfw_content, SafetySentinel};
use std::sync::Arc;
use tracing::{info, warn};

/// Posts removed by the safety rules before the whole channel is hidden for review
/// (`SAFETY_HOLD_AFTER_POST_HITS`, default 10). Below it only the posts themselves go.
static HOLD_AFTER_POST_HITS: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
    std::env::var("SAFETY_HOLD_AFTER_POST_HITS").ok().and_then(|v| v.trim().parse().ok()).filter(|&n| n >= 1).unwrap_or(10)
});
const SAFETY_HITS_KEY: &str = "safety_post_hits";

/// A-7：`SweepOutcome` / `PublishOutcome` 已搬到 `sousou-core::index_port`（IndexPort 的返回类型
/// 不能引用 index 侧类型），这里重导出以保持既有调用方（含 index 内部）不变。
pub use sousou_core::{PublishOutcome, SweepOutcome};

/// Result of preparing a document for storage/indexing.
/// Hidden rows are data-plane only; Lexical/Hybrid are ready for the lexical batch writer.
enum StoredDocument {
    /// Row is stored hidden; the caller removes any stale index entries in one batch.
    Hidden(String),
    /// Lexical-only document; `projection` is the single-rule-computed annotation projection.
    Lexical { doc: IndexedDocument, projection: sousou_core::DocumentProjection },
    /// Lexical + vector document; `projection` is the single-rule-computed annotation projection.
    Hybrid { doc: IndexedDocument, projection: sousou_core::DocumentProjection },
}

/// 一次采集发布结果（B07）：计数、索引世代与 time-to-search —— 定义见 `sousou_core::index_port`。
struct PreparedDocuments {
    stored: usize,
    hidden: usize,
    failed: usize,
    last_error: Option<String>,
    to_index: Vec<(IndexedDocument, sousou_core::DocumentProjection)>,
    to_remove: Vec<String>,
    to_embed: Vec<IndexedDocument>,
    /// D04 入库处理阶段事实计数（写入 PublishRunSummary → IngestMetrics）。
    processor: DocProcessMetrics,
}

/// 词法索引是派生数据：schema 版本不匹配时把旧目录改名备份，重建空目录后由 DB 回填。
fn relocate_incompatible_index_dir(dir: &str) -> std::io::Result<()> {
    let path = std::path::Path::new(dir);
    if path.exists() {
        let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
        let backup = format!("{dir}.incompatible-{stamp}");
        std::fs::rename(path, backup)?;
    }
    std::fs::create_dir_all(path)
}

/// Unified Search & Ingestion Service coordinating Storage, Tantivy, Embedder, Qdrant,
/// Twitter Home-Mixer Pipeline, and TGCred Graph Authority recalculation.
pub struct SearchEngine {
    pub storage: Arc<dyn StorageRepository>,
    /// 词法索引端口（本地 adapter = Tantivy；未来可换远程 indexer / searcher）。
    pub lexical: Arc<dyn crate::ports::LexicalIndex>,
    /// 向量索引端口（本地 adapter = Qdrant + fallback）。
    pub vector: Arc<dyn crate::ports::VectorIndex>,
    /// 入库文档处理器（D04 独立阶段：事实抽取 / 门禁 / 标注 / 索引决策）。
    pub processor: Arc<dyn DocProcessor>,
    pub embedder: Arc<MultiBackendEmbedder>,
    pub pipeline: HomeMixerPipeline,
    pub weights: SharedWeights,
}

impl SearchEngine {
    pub async fn initialize(config: &AppConfig, storage: Arc<dyn StorageRepository>) -> Result<Arc<Self>> {
        let remote_leaf: Option<Arc<dyn RemoteLeafClient>> = if config.remote_leaves.is_empty() {
            None
        } else {
            info!(
                peers = config.remote_leaves.len(),
                "Remote leaf routing enabled (SOUSOU_REMOTE_LEAVES)"
            );
            Some(Arc::new(crate::remote_leaf::HttpRemoteLeafClient::new(
                &config.remote_leaves,
                config.leaf_api_token.clone(),
            )))
        };
        if let Some(url) = config
            .remote_indexer_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            info!(url, "Remote lexical indexer write path enabled (SOUSOU_REMOTE_INDEXER_URL)");
            let embedder = MultiBackendEmbedder::from_config(config);
            let vector = Arc::new(
                HybridVectorStore::connect_or_fallback(
                    config.qdrant_url.as_deref(),
                    &config.qdrant_collection,
                    embedder.dimension(),
                )
                .await,
            );
            let lexical: Arc<dyn crate::ports::LexicalIndex> =
                Arc::new(crate::remote_indexer::HttpRemoteLexicalIndex::new(
                    url,
                    config.leaf_api_token.clone(),
                ));
            let vector_port: Arc<dyn crate::ports::VectorIndex> = vector.clone();
            let sources: Vec<Arc<dyn CandidateSource>> = vec![vector.clone()];
            return Self::from_ports(
                storage,
                embedder,
                lexical,
                vector_port,
                sources,
                config.weights.clone(),
                remote_leaf,
            )
            .await;
        }
        Self::initialize_with_remote_leaf(config, storage, remote_leaf).await
    }

    /// B02: construct SearchEngine through index ports. Local initialization and remote
    /// indexer / searcher adapters share this entry; `sources` are local candidate sources,
    /// while remote leaves can be injected through `remote_leaf`.
    pub async fn from_ports(
        storage: Arc<dyn StorageRepository>,
        embedder: Arc<MultiBackendEmbedder>,
        lexical: Arc<dyn crate::ports::LexicalIndex>,
        vector: Arc<dyn crate::ports::VectorIndex>,
        sources: Vec<Arc<dyn CandidateSource>>,
        weights: SharedWeights,
        remote_leaf: Option<Arc<dyn RemoteLeafClient>>,
    ) -> Result<Arc<Self>> {
        let mut pipeline = HomeMixerPipeline::new(
            storage.clone(),
            Some(embedder.clone()),
            sources,
            weights.clone(),
        );
        pipeline.set_remote_leaf(remote_leaf);
        pipeline.set_tier_quotas(sousou_core::load_tier_quotas(storage.as_ref()).await);
        Ok(Arc::new(Self {
            storage,
            lexical,
            vector,
            processor: Arc::new(RuleDocProcessor),
            embedder,
            pipeline,
            weights,
        }))
    }

    /// B03：启动时注入远程 leaf 适配器（Node 0 传 None；多节点 root 传实现 `RemoteLeafClient` 的 adapter）。
    pub async fn initialize_with_remote_leaf(
        config: &AppConfig,
        storage: Arc<dyn StorageRepository>,
        remote_leaf: Option<Arc<dyn RemoteLeafClient>>,
    ) -> Result<Arc<Self>> {
        let embedder = MultiBackendEmbedder::from_config(config);
        let profile = active_analyzer_profile();
        let effective_dir = profile.effective_index_dir(&config.tantivy_index_dir);
        let dir = &effective_dir;
        let shard_count = config.lexical_shards.max(1);
        let (local_source, lexical_port, rebuilt): (
            Arc<dyn CandidateSource>,
            Arc<dyn crate::ports::LexicalIndex>,
            bool,
        ) = if shard_count > 1 {
            info!(shards = shard_count, "Sharded lexical index enabled (SOUSOU_LEXICAL_SHARDS)");
            let (sharded, rebuilt) = match crate::sharded::ShardedLexicalIndex::open_at_with_profile(Some(dir), shard_count, profile.clone()) {
                Ok(index) => (Arc::new(index), false),
                Err(e) => {
                    warn!("Sharded lexical index at {dir} cannot be opened ({e}); rebuilding derived index from storage");
                    relocate_incompatible_index_dir(dir).map_err(|io| {
                        SousouError::Index(format!("relocate incompatible index dir {dir}: {io}"))
                    })?;
                    (
                        Arc::new(crate::sharded::ShardedLexicalIndex::open_at_with_profile(Some(dir), shard_count, profile.clone())?),
                        true,
                    )
                }
            };
            let source: Arc<dyn CandidateSource> = sharded.clone();
            let port: Arc<dyn crate::ports::LexicalIndex> = sharded;
            (source, port, rebuilt)
        } else {
            let (lexical, rebuilt) = match TantivyLexicalIndex::open_at_with_profile(Some(dir), sousou_core::index_delete_grace(), None, profile.clone()) {
                Ok(index) => (Arc::new(index), false),
                Err(e) => {
                    warn!("Lexical index at {dir} cannot be opened ({e}); rebuilding derived index from storage");
                    relocate_incompatible_index_dir(dir).map_err(|io| {
                        SousouError::Index(format!("relocate incompatible index dir {dir}: {io}"))
                    })?;
                    (Arc::new(TantivyLexicalIndex::open_at_with_profile(Some(dir), sousou_core::index_delete_grace(), None, profile.clone())?), true)
                }
            };
            let source: Arc<dyn CandidateSource> = lexical.clone();
            let port: Arc<dyn crate::ports::LexicalIndex> = lexical;
            (source, port, rebuilt)
        };
        let vector = Arc::new(
            HybridVectorStore::connect_or_fallback(
                config.qdrant_url.as_deref(),
                &config.qdrant_collection,
                embedder.dimension(),
            )
            .await,
        );

        let sources: Vec<Arc<dyn CandidateSource>> = vec![local_source, vector.clone()];
        let vector_port: Arc<dyn crate::ports::VectorIndex> = vector.clone();
        let engine = Self::from_ports(
            storage,
            embedder,
            lexical_port,
            vector_port,
            sources,
            config.weights.clone(),
            remote_leaf,
        )
        .await?;
        if rebuilt {
            match engine.rebuild_lexical_from_storage().await {
                Ok(n) => info!("Rebuilt lexical index from storage: {n} indexed documents"),
                Err(e) => warn!("Rebuilding lexical index after schema upgrade failed: {e}"),
            }
        }
        // B01：启动即把本地 catalog 发布到共享事实层（已有索引也可见；失败不阻塞启动，下一次发布重试）。
        if let Err(e) = engine
            .sync_shared_catalog(&sousou_core::collector_node_id())
            .await
        {
            warn!("Initial shared index catalog sync failed: {e}");
        }
        Ok(engine)
    }

    /// 按 DB 行重建词法索引（schema 升级 / 索引损坏恢复）；只重建单条 status=indexed 的文档。
    pub async fn rebuild_lexical_from_storage(&self) -> Result<usize> {
        let mut total = 0usize;
        let mut offset = 0usize;
        const PAGE: usize = 1000;
        loop {
            let batch = self.storage.list_documents_admin(&[], PAGE, offset).await?;
            if batch.is_empty() {
                break;
            }
            let n = batch.len();
            let to_index: Vec<IndexedDocument> =
                batch.into_iter().filter(|d| IndexPolicy::for_document(d).lexical).collect();
            if !to_index.is_empty() {
                self.lexical.upsert_documents(&to_index).await?;
                total += to_index.len();
            }
            if n < PAGE {
                break;
            }
            offset += n;
        }
        self.sync_shared_catalog(&sousou_core::collector_node_id()).await?;
        Ok(total)
    }

    /// 主体索引开关：只切换主体曝光与检索面，不改写任何单条内容的 status。
    /// 隐藏主体 → 文档移出检索面（DB 行保留）；恢复主体 → 只重建单条仍为 indexed 的文档。
    pub async fn set_peer_visibility(&self, peer_id: i64, status: &str) -> Result<usize> {
        let hidden = Visibility::from_status(status) == Visibility::Hidden;
        self.storage
            .set_peer_status(peer_id, if hidden { PEER_STATUS_HIDDEN } else { PEER_STATUS_INDEXED })
            .await?;
        let doc_ids = self.storage.list_peer_document_ids(peer_id).await.unwrap_or_default();
        if hidden {
            let _ = self.lexical.remove_documents(&doc_ids).await;
            let _ = self.vector.remove_documents(&doc_ids).await;
            if let Err(e) = self
                .sync_shared_catalog(&sousou_core::collector_node_id())
                .await
            {
                warn!("Shared catalog sync after hiding peer {peer_id} failed: {e}");
            }
            return Ok(doc_ids.len());
        }
        let mut restored = 0usize;
        let mut to_embed = Vec::new();
        for id in &doc_ids {
            if let Ok(Some(doc)) = self.storage.get_document(id).await {
                let policy = IndexPolicy::for_document(&doc);
                if policy.lexical {
                    if self.lexical.upsert_document(&doc).await.is_ok() {
                        restored += 1;
                    }
                    if policy.vector {
                        to_embed.push(doc);
                    }
                }
            }
        }
        if !to_embed.is_empty() {
            self.embed_and_upsert_public(&to_embed).await;
        }
        if let Err(e) = self
            .sync_shared_catalog(&sousou_core::collector_node_id())
            .await
        {
            warn!("Shared catalog sync after restoring peer {peer_id} failed: {e}");
        }
        Ok(restored)
    }

    pub async fn new_in_memory(storage: Arc<dyn StorageRepository>) -> Result<Arc<Self>> {
        Self::new_in_memory_with_remote_leaf(storage, None).await
    }

    pub async fn new_in_memory_with_remote_leaf(
        storage: Arc<dyn StorageRepository>,
        remote_leaf: Option<Arc<dyn RemoteLeafClient>>,
    ) -> Result<Arc<Self>> {
        let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
        let embedder = MultiBackendEmbedder::new_feature_hash(256);
        let lexical = Arc::new(TantivyLexicalIndex::open_or_in_ram(None)?);
        let vector = Arc::new(HybridVectorStore::connect_or_fallback(None, "mem", 256).await);
        let sources: Vec<Arc<dyn CandidateSource>> = vec![lexical.clone(), vector.clone()];
        let lexical_port: Arc<dyn crate::ports::LexicalIndex> = lexical.clone();
        let vector_port: Arc<dyn crate::ports::VectorIndex> = vector.clone();
        Self::from_ports(
            storage,
            embedder,
            lexical_port,
            vector_port,
            sources,
            weights,
            remote_leaf,
        )
        .await
    }

    /// Ingests a Telegram channel/group peer and automatically indexes its searchable Peer Card.
    pub async fn ingest_peer(&self, mut peer: TgPeer) -> Result<()> {
        if let Err(err) = SafetySentinel::check_text(&format!("{} {}", peer.title, peer.about)) {
            // The channel's own name/description is over the line: full takedown, so no
            // documents linger behind a blacklist rule.
            warn!("Blocked unsafe peer {} ({}): {}", peer.id, peer.title, err);
            let reason = format!("auto:csam {err}");
            if self.storage.get_peer(peer.id).await.ok().flatten().is_some() {
                let _ = self.takedown_peer(peer.id, &reason, true).await;
            } else {
                let _ = self.storage.add_blacklist_rule("peer_id", &peer.id.to_string(), &reason).await;
            }
            self.record_safety_review(peer.id, "reject", "csam", &err.to_string()).await;
            return Err(err);
        }

        let card_text = format!("{} {}", peer.title, peer.about);
        let codes = vertical::current().extract_entities(&card_text);
        let existing = self.storage.get_peer(peer.id).await.ok().flatten();
        // Sticky: the AI reviewer may have labelled it adult from posts a refresh no longer sees.
        let was_adult = existing.as_ref().is_some_and(|p| p.is_nsfw);
        peer.is_nsfw = peer.is_nsfw || was_adult || infer_nsfw_content(&card_text, &codes);
        peer.simhash = compute_simhash(&card_text);
        // 评级由审核流程显式写入：重采集不重置已有评级；新入库资源保持空评级。
        let now = chrono::Utc::now();
        if let Some(ex) = &existing {
            // 已有记录的评级以审核/人工写入为准，重采集不改变评级。
            peer.tier = ex.tier.clone();
            peer.tier_since = ex.tier_since;
        } else {
            peer.tier = peer.tier.trim().to_ascii_uppercase();
            if peer.tier.is_empty() {
                peer.tier_since = None;
            }
        }
        let _ = now;
        self.storage.upsert_peer(&peer).await?;
        self.index_peer_card(&peer, codes).await
    }

    async fn index_peer_card(&self, peer: &TgPeer, codes: Vec<String>) -> Result<()> {
        let url = if let Some(uname) = &peer.username {
            format!("https://t.me/{uname}")
        } else if let Some(hash) = &peer.invite_hash {
            format!("https://t.me/+{hash}")
        } else {
            format!("https://t.me/c/{}", peer.id.abs())
        };

        let kind = if peer.peer_type == "group" || peer.peer_type == "forum" {
            DocKind::Group
        } else if peer.peer_type == "bot" {
            DocKind::Bot
        } else {
            DocKind::Channel
        };

        let peer_doc = IndexedDocument {
            doc_id: format!("peer:{}", peer.id),
            doc_kind: kind,
            peer_id: peer.id,
            peer_username: peer.username.clone(),
            peer_title: peer.title.clone(),
            message_id: None,
            url,
            title: peer.title.clone(),
            // A description stuffed with search bait would make the card match every query.
            body: if sousou_algo::is_keyword_stuffed(&peer.about) { String::new() } else { peer.about.clone() },
            media_codes: codes,
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: peer.is_nsfw,
            has_vector: true,
            tier: peer.tier.clone(),
            status: PEER_STATUS_INDEXED.to_string(),
            gate_reason: String::new(),
            views: peer.avg_views as i32,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: peer.simhash,
            published_at: peer.updated_at,
            indexed_at: chrono::Utc::now(),
        };

        self.ingest_document(peer_doc).await
    }

    async fn prepare_documents(&self, docs: Vec<IndexedDocument>) -> PreparedDocuments {
        let mut prepared = PreparedDocuments {
            stored: 0,
            hidden: 0,
            failed: 0,
            last_error: None,
            to_index: Vec::new(),
            to_remove: Vec::new(),
            to_embed: Vec::new(),
            processor: DocProcessMetrics::default(),
        };
        for doc in docs {
            match self.store_document(doc).await {
                Ok((StoredDocument::Hidden(doc_id), stats)) => {
                    prepared.stored += 1;
                    prepared.hidden += 1;
                    prepared.to_remove.push(doc_id);
                    stats.merge_into(&mut prepared.processor);
                }
                Ok((StoredDocument::Lexical { doc, projection }, stats)) => {
                    prepared.stored += 1;
                    prepared.to_index.push((doc, projection));
                    stats.merge_into(&mut prepared.processor);
                }
                Ok((StoredDocument::Hybrid { doc, projection }, stats)) => {
                    prepared.stored += 1;
                    prepared.to_embed.push(doc.clone());
                    prepared.to_index.push((doc, projection));
                    stats.merge_into(&mut prepared.processor);
                }
                Err(e) => {
                    prepared.failed += 1;
                    prepared.last_error = Some(e.to_string());
                    warn!("document storage failed during ingest: {e}");
                }
            }
        }
        prepared
    }

    /// B01：本地 catalog 持久化健康度（失败次数 / 最近错误）；运维指标可读。
    pub async fn catalog_persist_stats(&self) -> Option<CatalogPersistStats> {
        self.lexical.catalog_persist_stats().await
    }

    /// B06: facet counts over a local fast field.
    pub async fn facet_counts(&self, field: &str) -> Result<Vec<(String, usize)>> {
        self.lexical.facet_counts(field).await
    }

    /// RI-05：按主体读取词法索引统计（本地 / 分片 / 远端 indexer 由 LexicalIndex 适配器代理）。
    pub async fn peer_index_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<Vec<PeerIndexStats>> {
        self.lexical.peer_index_stats(peer_ids).await
    }

    /// RI-05：DB 事实源与词法索引只读对账；不改变 DB、索引或 catalog。
    pub async fn reconcile_peer_index(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<IndexReconcileReport> {
        let db_stats = self.storage.peer_document_stats(peer_ids).await?;
        let index_stats = self.lexical.peer_index_stats(peer_ids).await?;
        let catalog = self.lexical.catalog_snapshot().await;
        let index_name = catalog
            .as_ref()
            .map(|c| c.index_name.clone())
            .unwrap_or_else(|| LEXICAL_INDEX_NAME.to_string());
        let mapping_version = catalog
            .as_ref()
            .map(|c| c.doc_mapping_version)
            .unwrap_or_else(|| active_analyzer_profile().mapping_version);
        Ok(build_index_reconcile_report(
            index_name,
            mapping_version,
            &db_stats,
            &index_stats,
            chrono::Utc::now(),
        ))
    }

    /// RI-06：按时间窗组装需求侧 / 供给侧趋势报告；只读，不改变热榜或排序。
    pub async fn trend_report(
        &self,
        window: HotWindow,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<TrendReport> {
        let trend_window = TrendWindow::from_hot_window(window, now);
        let registry = builtin_term_group_registry();
        let search_counts = self
            .storage
            .search_term_counts(trend_window.from, trend_window.to)
            .await?;
        let content_counts = self
            .storage
            .content_term_counts(
                trend_window.from,
                trend_window.to,
                &registry.content_group_queries(),
            )
            .await?;
        Ok(build_trend_report(
            trend_window,
            &registry,
            &search_counts,
            &content_counts,
            now,
        ))
    }

    /// B08：作为远端 leaf 被 root 调用时，只读本地词法快照并返回候选。
    pub async fn retrieve_local_leaf(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.pipeline.retrieve_local_lexical(query, request, limit).await
    }

    /// B12：按 catalog 的 split_id 路由本地物理 shard 召回。
    pub async fn retrieve_local_leaf_for_split(
        &self,
        split_id: &str,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.pipeline
            .retrieve_local_lexical_for_split(Some(split_id), query, request, limit)
            .await
    }

    /// B05: process-local search overload / resource-pool metrics.
    pub fn search_runtime_metrics(&self) -> SearchRuntimeMetrics {
        self.pipeline.runtime_metrics()
    }

    /// B08/B09：供远端 leaf / indexer 调用方在写入后立即把本地 catalog 发布到共享事实层。
    pub async fn sync_shared_catalog_now(&self) -> Result<()> {
        self.sync_shared_catalog(&sousou_core::collector_node_id()).await
    }
    /// B11：执行索引留存 janitor（到期物理删除 + catalog 历史裁剪），并同步共享 catalog。
    pub async fn run_index_janitor(&self, policy: &RetentionPolicy) -> Result<IndexJanitorReport> {
        let report = self.lexical.run_janitor(policy).await?;
        self.sync_shared_catalog_now().await?;
        Ok(report)
    }
    /// B01：把本地索引目录（active split 元数据）同步到共享 catalog 事实层。
    /// 共享写失败向上返回，由发布/删除调用方回滚或重试，不静默丢目录。
    async fn sync_shared_catalog(&self, owner_node: &str) -> Result<()> {
        let Some(catalog) = self.lexical.catalog_snapshot().await else {
            return Ok(());
        };
        // 共享目录的 node_id 必须与 split 元数据里的 node_id 一致（本地 catalog 以本节点身份记录）。
        let node = catalog
            .active_split
            .as_ref()
            .and_then(|s| s.node_id.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let owner = owner_node.trim();
                if owner.is_empty() {
                    sousou_core::collector_node_id()
                } else {
                    owner.to_string()
                }
            });
        self.storage
            .upsert_shared_index_catalog(&node, &catalog)
            .await
    }

    async fn acquire_publish_lock_wait(&self, owner_node: &str) -> Result<PublishLock> {
        let node = owner_node.trim();
        let node = if node.is_empty() { "node-0" } else { node };
        let owner = format!("{node}:{}", uuid::Uuid::new_v4().simple());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(lock) = self
                .storage
                .acquire_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &owner, 120)
                .await?
            {
                return Ok(lock);
            }
            if std::time::Instant::now() >= deadline {
                return Err(SousouError::Storage(
                    "publish lock is busy; retry the publish".into(),
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    /// 发布一批内容：入库 → 加发布锁 → 词法提交并拿到 catalog 世代 → 同一事务写 checkpoint 与阶段指标。
    /// 这是采集全链路唯一需要跨节点串行化的发布口；向量嵌入在 checkpoint 提交后尽力补齐。
    pub async fn publish_documents_with_checkpoint(
        &self,
        docs: Vec<IndexedDocument>,
        checkpoint: Option<&CrawlCheckpoint>,
        owner_node: &str,
        lease: Option<&TaskLease>,
    ) -> Result<PublishOutcome> {
        let prepared = self.prepare_documents(docs).await;
        if prepared.stored == 0 && prepared.failed == 0 && checkpoint.is_none() {
            return Ok(PublishOutcome::default());
        }
        let lock = self.acquire_publish_lock_wait(owner_node).await?;
        let publish_id = uuid::Uuid::new_v4().simple().to_string();
        let started_at = chrono::Utc::now();
        let mut run = PublishRunSummary {
            publish_id: publish_id.clone(),
            owner_node: owner_node.trim().to_string(),
            index_name: LEXICAL_INDEX_NAME.to_string(),
            status: "preparing".to_string(),
            generation: 0,
            doc_count: 0,
            batch_docs: prepared.stored + prepared.failed,
            stored_docs: prepared.stored,
            hidden_docs: prepared.hidden,
            searchable_docs: 0,
            failed_docs: prepared.failed,
            checkpoint_key: checkpoint.map(|c| c.subject_key.clone()),
            started_at: Some(started_at),
            finished_at: None,
            time_to_search_max_ms: None,
            error: None,
            processor: prepared.processor.clone(),
        };
        if let Err(e) = self.storage.begin_publish(&run).await {
            let _ = self
                .storage
                .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
                .await;
            return Err(e);
        }

        let arrivals: Vec<chrono::DateTime<chrono::Utc>> =
            prepared.to_index.iter().map(|(doc, _)| doc.indexed_at).collect();
        let projected: Vec<(&IndexedDocument, &sousou_core::DocumentProjection)> = prepared
            .to_index
            .iter()
            .map(|(doc, projection)| (doc, projection))
            .collect();
        let receipt = match if projected.is_empty() {
            Ok(None)
        } else {
            self.lexical.upsert_documents_projected(&projected).await
        } {
            Ok(receipt) => receipt,
            Err(e) => {
                let _ = self
                    .storage
                    .fail_publish(&publish_id, &e.to_string())
                    .await;
                let _ = self
                    .storage
                    .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
                    .await;
                return Err(e);
            }
        };
        if !prepared.to_remove.is_empty() {
            if let Err(e) = self.lexical.remove_documents(&prepared.to_remove).await {
                let _ = self
                    .storage
                    .fail_publish(&publish_id, &e.to_string())
                    .await;
                let _ = self
                    .storage
                    .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
                    .await;
                return Err(e);
            }
        }
        // B01：词法提交成功后、checkpoint/指标原子提交前，把新 split 写进共享 catalog。
        if let Err(e) = self.sync_shared_catalog(owner_node).await {
            let _ = self
                .storage
                .fail_publish(&publish_id, &e.to_string())
                .await;
            let _ = self
                .storage
                .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
                .await;
            return Err(e);
        }
        let finished_at = receipt
            .as_ref()
            .map(|r| r.committed_at)
            .unwrap_or_else(chrono::Utc::now);
        let generation = receipt.as_ref().map(|r| r.generation).unwrap_or(0);
        let doc_count = receipt.as_ref().map(|r| r.doc_count).unwrap_or(0);
        let samples_ms: Vec<u64> = arrivals
            .iter()
            .map(|arrival| (finished_at - *arrival).num_milliseconds().max(0) as u64)
            .collect();
        let max_tts = samples_ms.iter().copied().max();
        run.status = "published".to_string();
        run.generation = generation;
        run.doc_count = doc_count;
        run.searchable_docs = prepared.to_index.len();
        run.finished_at = Some(finished_at);
        run.time_to_search_max_ms = max_tts;

        if let Err(e) = self
            .storage
            .finalize_publish(&run, checkpoint, &samples_ms, lease)
            .await
        {
            let _ = self
                .storage
                .fail_publish(&publish_id, &e.to_string())
                .await;
            let _ = self
                .storage
                .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
                .await;
            return Err(e);
        }
        let _ = self
            .storage
            .release_publish_lock(PUBLISH_LOCK_KEY_LEXICAL, &lock.owner)
            .await;

        // 向量是派生面：词法/checkpoint 已原子发布后，异步补齐或清理；失败不回滚主发布。
        if !prepared.to_remove.is_empty() {
            let _ = self.vector.remove_documents(&prepared.to_remove).await;
        }
        for chunk in prepared.to_embed.chunks(32) {
            self.embed_and_upsert(chunk).await;
        }
        Ok(PublishOutcome {
            stored: prepared.stored,
            searchable: prepared.to_index.len(),
            hidden: prepared.hidden,
            failed: prepared.failed,
            generation,
            max_time_to_search_ms: max_tts,
            last_error: prepared.last_error.clone(),
        })
    }

    /// Passes a document through SafetySentinel + ValueGate, enriches fingerprints/codes,
    /// stores metadata, indexes into Tantivy, and selectively vectorizes into Qdrant.
    pub async fn ingest_document(&self, doc: IndexedDocument) -> Result<()> {
        let outcome = self
            .publish_documents_with_checkpoint(vec![doc], None, "node-0", None)
            .await?;
        if outcome.stored == 0 && outcome.failed > 0 {
            return Err(SousouError::Storage(
                outcome
                    .last_error
                    .unwrap_or_else(|| "document storage failed during single-document ingest".into()),
            ));
        }
        Ok(())
    }

    /// Ingests a crawl's worth of documents, embedding the ones that get vectors in
    /// batches (one API round trip per 32 instead of one per post). Returns how many rows
    /// were stored (including rows the gate marks hidden); only storage errors are skipped.
    pub async fn ingest_documents(&self, docs: Vec<IndexedDocument>) -> usize {
        match self
            .publish_documents_with_checkpoint(docs, None, "node-0", None)
            .await
        {
            Ok(outcome) => outcome.stored,
            Err(e) => {
                warn!("batch ingest publish failed: {e}");
                0
            }
        }
    }

    /// 后台索引开关「重新索引」用：按 DB 行重建向量（与入库同一实现）。
    pub async fn embed_and_upsert_public(&self, docs: &[IndexedDocument]) {
        self.embed_and_upsert(docs).await;
    }

    async fn embed_and_upsert(&self, docs: &[IndexedDocument]) {
        // Documents are embedded as passages; only search queries get the query instruction.
        let inputs: Vec<String> = docs.iter().map(|d| format!("{} {} {}", d.title, d.peer_title, d.body)).collect();
        match self.embedder.embed_passages(&inputs).await {
            Ok(vecs) => {
                for (doc, vec) in docs.iter().zip(vecs) {
                    let _ = self.vector.upsert_vector(doc, &vec).await;
                }
                sousou_core::heartbeat::ok("embedding", Some(format!("{} docs", docs.len())));
            }
            Err(e) => sousou_core::heartbeat::err("embedding", e),
        }
    }

    /// D04：入库处理交给独立 `DocProcessor`（事实抽取 / 门禁 / 标注 / 索引决策）。
    /// 本方法只负责编排：主体级安全升级、标注与文档落表、把结果交给索引提交。
    async fn store_document(
        &self,
        doc: IndexedDocument,
    ) -> Result<(StoredDocument, DocProcessStats)> {
        let processed = self.processor.process(doc, self.storage.as_ref()).await?;
        let doc = processed.document.clone();
        if processed.stats.safety_flagged {
            if let Some(detail) = &processed.safety_detail {
                // 内容行保留（数据面），但风险判定照常：主体级硬红线/累计阈值逻辑不变。
                warn!(
                    "SafetySentinel flagged doc {} (stored hidden): {}",
                    doc.doc_id, detail
                );
                if processed.stats.safety_needs_peer_action && doc.peer_id != 0 {
                    self.handle_blocked_document(doc.peer_id, detail, 1).await;
                }
            }
        }
        // 标注与文档落表由编排层执行（DocProcessor 不直接写库）。
        if !processed.annotations.is_empty() {
            if let Err(e) = self.storage.upsert_annotations(&processed.annotations).await {
                warn!("persist annotations failed for {}: {e}", doc.doc_id);
            }
        }
        self.storage.upsert_document(&doc).await?;
        let stored = match processed.decision {
            ProcessDecision::Hidden { .. } => StoredDocument::Hidden(doc.doc_id),
            ProcessDecision::LexicalOnly => StoredDocument::Lexical {
                doc,
                projection: processed.projection,
            },
            ProcessDecision::Hybrid => StoredDocument::Hybrid {
                doc,
                projection: processed.projection,
            },
        };
        Ok((stored, processed.stats))
    }

    /// 人工修改 / 重打标注后刷新单文档索引投影（risk_bits 以 annotations 表的 active 标注为准）。
    pub async fn refresh_document_projection(&self, doc_id: &str) -> Result<()> {
        let Some(doc) = self.storage.get_document(doc_id).await? else {
            return Ok(());
        };
        if !IndexPolicy::for_document(&doc).lexical {
            return Ok(());
        }
        let annotations = self.storage.list_annotations("content", doc_id).await?;
        let projection = sousou_core::DocumentProjection::from_annotations(&annotations);
        self.lexical.upsert_document_projected(&doc, &projection).await?;
        self.sync_shared_catalog(&sousou_core::collector_node_id()).await?;
        Ok(())
    }

    /// A single message tripped the safety sentinel (the message itself is never indexed).
    /// A hard-block phrase takes the whole channel down. A minor + sexual co-occurrence
    /// holds the channel for a human (hidden from search, not expanded) instead of a silent
    /// blacklist, unless an admin already reviewed and approved it.
    /// The same promotional text already sits in at least two *other* channels: a placed ad.
    /// It must point at another chat; the advertiser's own copy (it names itself) is kept,
    /// and plain reposts of news without a foreign link are left alone.

    /// 跨频道复制广告（同一文本出现在 >=3 个频道）统一转为隐藏 + 原因标记（行保留）。
    /// 返回本次转为隐藏的条数。
    pub async fn sweep_cross_posted_ads(&self) -> Result<usize> {
        let mut doomed: Vec<String> = Vec::new();
        for simhash in self.storage.cross_posted_simhashes(CROSS_POST_MIN_PEERS).await? {
            for doc in self.storage.list_documents_by_simhash(simhash).await? {
                if is_cross_post_candidate(&doc) && doc.status != PEER_STATUS_HIDDEN {
                    doomed.push(doc.doc_id);
                }
            }
        }
        if doomed.is_empty() {
            return Ok(0);
        }
        for id in &doomed {
            if let Ok(Some(mut d)) = self.storage.get_document(id).await {
                d.status = PEER_STATUS_HIDDEN.to_string();
                d.gate_reason = GateReason::CrossPostedAd.code().to_string();
                let _ = self.storage.upsert_document(&d).await;
            }
        }
        let _ = self.lexical.remove_documents(&doomed).await;
        let _ = self.vector.remove_documents(&doomed).await;
        info!("Hid {} cross-posted ad copies", doomed.len());
        Ok(doomed.len())
    }

    /// Re-embeds every vectorized document (channel cards and the posts the gate chose to
    /// vectorize) into the current vector collection: needed after switching the embedding
    /// model, whose new collection starts empty. Returns how many vectors were written.
    pub async fn rebuild_vectors(&self) -> Result<usize> {
        let mut written = 0usize;
        for peer in self.storage.list_all_peers().await? {
            let mut docs: Vec<IndexedDocument> = self
                .storage
                .list_peer_top_documents(peer.id, 100_000)
                .await?
                .into_iter()
                .filter(|d| d.has_vector && d.is_indexed())
                .collect();
            if let Ok(Some(card)) = self.storage.get_document(&format!("peer:{}", peer.id)).await {
                if card.is_indexed() {
                    docs.push(card);
                }
            }
            for chunk in docs.chunks(32) {
                let inputs: Vec<String> = chunk.iter().map(|d| format!("{} {} {}", d.title, d.peer_title, d.body)).collect();
                match self.embedder.embed_passages(&inputs).await {
                    Ok(vecs) => {
                        for (doc, vec) in chunk.iter().zip(vecs) {
                            if self.vector.upsert_vector(doc, &vec).await.is_ok() {
                                written += 1;
                            }
                        }
                    }
                    Err(e) => warn!("re-embedding {} docs of peer {} failed: {e}", chunk.len(), peer.id),
                }
            }
        }
        info!("Vector rebuild wrote {written} vectors");
        sousou_core::heartbeat::ok("vector_rebuild", format!("{written} vectors"));
        Ok(written)
    }

    /// Re-checks every stored post of a peer against the current rules (they change: lists
    /// are edited, new checks are added). Every failing row is kept in the data plane and
    /// set hidden with its gate reason; the peer is handled exactly as for a fresh hit.
    pub async fn sweep_peer_documents(&self, peer_id: i64) -> Result<SweepOutcome> {
        let docs = self.storage.list_peer_top_documents(peer_id, 100_000).await?;
        let mut hidden_ids = Vec::new();
        let mut unsafe_hidden = 0usize;
        let mut gated = 0usize;
        let mut hard_detail: Option<String> = None;
        let mut soft_detail: Option<String> = None;
        for doc in &docs {
            let inspection = ValueGate::inspect_with_detail(doc);
            if let Some(reason) = inspection.decision.hidden_reason() {
                let already_safety_hidden = doc.status == PEER_STATUS_HIDDEN
                    && GateReason::from_code(&doc.gate_reason).is_some_and(GateReason::is_safety);
                let newly_safety_hidden = reason.is_safety() && !already_safety_hidden;
                if newly_safety_hidden {
                    unsafe_hidden += 1;
                    if let Some(detail) = inspection.safety_detail.clone() {
                        if detail.contains("zero-tolerance") {
                            hard_detail.get_or_insert(detail);
                        } else {
                            soft_detail.get_or_insert(detail);
                        }
                    }
                }
                // 门禁统一改为隐藏 + 原因（DB 行保留，可人工翻回）。
                if doc.status != PEER_STATUS_HIDDEN || doc.gate_reason != reason.code() {
                    let mut hidden = doc.clone();
                    hidden.status = PEER_STATUS_HIDDEN.to_string();
                    hidden.gate_reason = reason.code().to_string();
                    let _ = self.storage.upsert_document(&hidden).await;
                    if !reason.is_safety() {
                        gated += 1;
                    }
                }
                hidden_ids.push(doc.doc_id.clone());
            }
        }
        if !hidden_ids.is_empty() {
            // 仅从全文/向量索引移除（DB 行保留为 hidden）。
            self.lexical.remove_documents(&hidden_ids).await?;
            let _ = self.vector.remove_documents(&hidden_ids).await;
        }
        if let Some(reason) = hard_detail.or(soft_detail) {
            self.handle_blocked_document(peer_id, &reason, unsafe_hidden as u32).await;
        }
        Ok(SweepOutcome { unsafe_hidden, gated })
    }

    /// A post tripped the safety rules (the row itself stays hidden in the data plane). A
    /// hard-block term takes the whole channel down. Otherwise the post alone goes; the
    /// channel is hidden for a human only once it has had `HOLD_AFTER_POST_HITS` such posts
    /// (stray hits in a big channel are usually bad reposts, not the channel).
    async fn handle_blocked_document(&self, peer_id: i64, reason: &str, hits: u32) {
        // A hard-block term in one post hides the channel at once, but for a human to
        // confirm rather than as a permanent blacklist: news and channel rules once took
        // 200k-member channels down. (In a channel's own name or description it still
        // takes the channel down outright; see `ingest_peer`.)
        if reason.contains("zero-tolerance") {
            // Even a channel a human approved goes back for review on a hard-block hit.
            if let Ok(Some(peer)) = self.storage.get_peer(peer_id).await {
                if peer.is_indexed() {
                    let _ = self.storage.set_peer_status(peer_id, PEER_STATUS_HIDDEN).await;
                }
            }
            self.record_safety_review(peer_id, "review", "csam_suspect", &format!("帖子命中硬拦截词：{reason}")).await;
            return;
        }
        if let Ok(Some(prior)) = self.storage.get_peer_review(peer_id).await {
            if prior.source == "admin" && prior.verdict == "accept" {
                return; // approved by a human: drop just this message
            }
        }
        let total = self.add_safety_post_hits(peer_id, hits).await;
        if total < *HOLD_AFTER_POST_HITS {
            info!("Hid 1 unsafe post of peer {peer_id} ({total} so far): {reason}");
            return;
        }
        if let Ok(Some(peer)) = self.storage.get_peer(peer_id).await {
            if peer.is_indexed() {
                let _ = self.storage.set_peer_status(peer_id, PEER_STATUS_HIDDEN).await;
            }
        }
        self.record_safety_review(peer_id, "review", "csam_suspect", &format!("消息命中（{total} 条）：{reason}")).await;
    }

    /// Running count of a peer's posts hidden by the safety rules, kept across restarts
    /// (one small settings row; hits are rare).
    async fn add_safety_post_hits(&self, peer_id: i64, hits: u32) -> u32 {
        let mut map: std::collections::HashMap<String, u32> = self
            .storage
            .get_setting(SAFETY_HITS_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let total = {
            let n = map.entry(peer_id.to_string()).or_insert(0);
            *n += hits;
            *n
        };
        if let Ok(value) = serde_json::to_value(&map) {
            let _ = self.storage.put_setting(SAFETY_HITS_KEY, &value).await;
        }
        total
    }

    async fn record_safety_review(&self, peer_id: i64, verdict: &str, reason_code: &str, note: &str) {
        let _ = self
            .storage
            .record_peer_review(&PeerReview {
                peer_id,
                verdict: verdict.into(),
                reason_code: reason_code.into(),
                source: "rules".into(),
                note: note.into(),
                reviewed_at: chrono::Utc::now(),
            })
            .await;
    }

    pub async fn search(&self, req: SearchRequest) -> Result<SearchResponse> {
        self.pipeline.execute(req).await
    }

    /// Settings key under which hot-tuned ranking weights are persisted.
    pub const WEIGHTS_SETTING_KEY: &'static str = "ranking_weights";

    /// Restores ranking weights saved from the admin console, if any. Returns true when applied.
    pub async fn load_persisted_weights(&self) -> Result<bool> {
        let Some(value) = self.storage.get_setting(Self::WEIGHTS_SETTING_KEY).await? else {
            return Ok(false);
        };
        match serde_json::from_value::<RankingWeights>(value) {
            Ok(w) => {
                *self.weights.write() = w;
                Ok(true)
            }
            Err(e) => {
                warn!("Ignoring persisted ranking weights that no longer parse: {e}");
                Ok(false)
            }
        }
    }

    /// Applies new ranking weights immediately and persists them across restarts.
    pub async fn update_weights(&self, weights: RankingWeights) -> Result<()> {
        let value = serde_json::to_value(&weights)
            .map_err(|e| SousouError::Internal(format!("serialize weights failed: {e}")))?;
        self.storage.put_setting(Self::WEIGHTS_SETTING_KEY, &value).await?;
        *self.weights.write() = weights;
        Ok(())
    }

    /// Removes documents from storage, the lexical index and the vector index.
    pub async fn takedown_documents(&self, doc_ids: &[String]) -> Result<usize> {
        if doc_ids.is_empty() {
            return Ok(0);
        }
        let removed = self.storage.delete_documents(doc_ids).await?;
        self.lexical.remove_documents(doc_ids).await?;
        self.sync_shared_catalog(&sousou_core::collector_node_id()).await?;
        // Recall serves documents straight from index payloads without re-reading storage,
        // so a leftover vector would resurface the content: fail loudly so the admin retries
        // (every step above is idempotent).
        self.vector.remove_documents(doc_ids).await.map_err(|e| {
            SousouError::Index(format!("removed from storage and full-text index, but vector delete failed (retry): {e}"))
        })?;
        Ok(removed)
    }

    /// Removes a peer that is not searchable content (a bot or personal account picked up
    /// by link discovery): drops its card and documents and marks it `dead`, without the
    /// blacklist rule a moderation takedown adds.
    pub async fn retire_peer(&self, peer_id: i64) -> Result<usize> {
        let mut doc_ids = self.storage.list_peer_document_ids(peer_id).await?;
        let card_id = format!("peer:{peer_id}");
        if !doc_ids.contains(&card_id) {
            doc_ids.push(card_id);
        }
        let removed = self.takedown_documents(&doc_ids).await?;
        self.storage.set_peer_status(peer_id, PEER_STATUS_HIDDEN).await?;
        Ok(removed)
    }

    /// Takes a whole channel/group out of search: deletes its card and every indexed
    /// message, marks the peer blacklisted and (optionally) adds a blacklist rule so
    /// crawlers and searches keep excluding it.
    pub async fn takedown_peer(&self, peer_id: i64, reason: &str, add_rule: bool) -> Result<usize> {
        let mut doc_ids = self.storage.list_peer_document_ids(peer_id).await?;
        let card_id = format!("peer:{peer_id}");
        if !doc_ids.contains(&card_id) {
            doc_ids.push(card_id);
        }
        let removed = self.takedown_documents(&doc_ids).await?;
        if add_rule {
            self.storage
                .add_blacklist_rule("peer_id", &peer_id.to_string(), reason)
                .await?;
        }
        self.storage.set_peer_status(peer_id, PEER_STATUS_HIDDEN).await?;
        Ok(removed)
    }

    /// Recomputes TGCred PageRank & Impersonation Scam flags across the entire peer graph.
    pub async fn recompute_tgcred_graph(&self) -> Result<usize> {
        // Retired and taken-down peers would skew the normalisation of everyone else.
        let peers: Vec<TgPeer> = self
            .storage
            .list_all_peers()
            .await?
            .into_iter()
            .filter(|p| p.is_indexed())
            .collect();
        let edges = self.storage.list_graph_edges().await?;
        if peers.is_empty() {
            return Ok(0);
        }

        let outputs = compute_tgcred_and_scam_risk(&peers, &edges, 30, 0.85);
        let batch: Vec<(i64, f64, bool)> = outputs
            .into_iter()
            .map(|o| (o.peer_id, o.tgcred_score, o.impersonation_risk))
            .collect();
        let count = batch.len();
        self.storage.update_peer_scores(&batch).await?;

        // Content quality, from the same live peers plus their post statistics.
        let stats = self.storage.peer_content_stats().await?;
        let now = chrono::Utc::now();
        let quality: Vec<(i64, f64)> = peers
            .iter()
            .map(|p| (p.id, sousou_algo::content_quality(p, stats.get(&p.id), now)))
            .collect();
        self.storage.update_peer_quality(&quality).await?;
        sousou_core::heartbeat::ok("tgcred", format!("{count} peers"));
        Ok(count)
    }

    /// Builds an in-Bot secondary aggregation preview card (channel bio + top posts + similar channels).
    /// Compatibility entry: uses FullAccess; real bot callers use `build_peer_preview_for`.
    pub async fn build_peer_preview(&self, peer_id: i64) -> Result<PeerPreviewCard> {
        self.build_peer_preview_for(peer_id, BotProfileMode::FullAccess).await
    }

    /// C01 detail surface: applies the same VisibilityPolicy as search and discovery.
    pub async fn build_peer_preview_for(
        &self,
        peer_id: i64,
        bot_profile: BotProfileMode,
    ) -> Result<PeerPreviewCard> {
        let peer = self
            .storage
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("peer {peer_id} not found")))?;
        let blacklisted = self
            .storage
            .is_peer_blacklisted(peer_id, peer.username.as_deref())
            .await
            .unwrap_or(false);
        let decision = VisibilityPolicy::evaluate_peer(
            "detail",
            &peer,
            !peer.is_indexed(),
            blacklisted,
            bot_profile,
        );
        if matches!(
            decision.action,
            VisibilityAction::Hide | VisibilityAction::AgeGate
        ) {
            return Err(SousouError::NotFound(format!("peer {peer_id} not found")));
        }

        let mut top_documents = Vec::new();
        for doc in self.storage.list_peer_top_documents(peer_id, 5).await? {
            let text = format!("{} {}", doc.title, doc.body);
            let compact: String = text
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let minor_age_signal =
                safety::explicit_minor_age(&compact).is_some()
                    || SafetySentinel::needs_age_review(&text).is_some();
            let decision = VisibilityPolicy::evaluate(&VisibilityInput {
                surface: "detail",
                doc: &doc,
                peer: Some(&peer),
                hidden_doc: !Visibility::from_status(&doc.status).is_visible(),
                blacklisted,
                bot_profile,
                minor_filter: false,
                minor_age_signal,
            });
            if matches!(
                decision.action,
                VisibilityAction::Hide | VisibilityAction::AgeGate
            ) {
                continue;
            }
            top_documents.push(doc);
        }

        let edges = self.storage.list_graph_edges().await?;
        let related_ids: Vec<i64> = edges
            .into_iter()
            .filter_map(|e| {
                if e.src_peer_id == peer_id {
                    Some(e.dst_peer_id)
                } else if e.dst_peer_id == peer_id {
                    Some(e.src_peer_id)
                } else {
                    None
                }
            })
            .take(10)
            .collect();
        let similar_map = self.storage.get_peers_batch(&related_ids).await?;
        let mut similar_peers: Vec<TgPeer> = similar_map.into_values().collect();
        let pairs: Vec<(i64, Option<String>)> = similar_peers
            .iter()
            .map(|p| (p.id, p.username.clone()))
            .collect();
        let blocked = self.storage.blacklisted_peers(&pairs).await.unwrap_or_default();
        similar_peers.retain(|p| {
            let decision = VisibilityPolicy::evaluate_peer(
                "detail",
                p,
                !p.is_indexed(),
                blocked.contains(&p.id),
                bot_profile,
            );
            !matches!(
                decision.action,
                VisibilityAction::Hide | VisibilityAction::AgeGate
            )
        });
        similar_peers.sort_by(|a, b| b.tgcred_score.total_cmp(&a.tgcred_score));
        similar_peers.truncate(5);

        Ok(PeerPreviewCard {
            peer,
            top_documents,
            similar_peers,
        })
    }
}

/// A-7：采集侧端口实现（crawler 只持 `Arc<dyn IndexPort>`，不依赖 `sousou-index`）。
/// 每个方法都转发到既有的 `SearchEngine` 入库 / 下线 / 扫描口。
#[async_trait::async_trait]
impl IndexPort for SearchEngine {
    fn storage(&self) -> &dyn StorageRepository {
        self.storage.as_ref()
    }

    fn storage_arc(&self) -> Arc<dyn StorageRepository> {
        self.storage.clone()
    }

    async fn ingest_peer(&self, peer: TgPeer) -> Result<()> {
        SearchEngine::ingest_peer(self, peer).await
    }

    async fn ingest_document(&self, doc: IndexedDocument) -> Result<()> {
        SearchEngine::ingest_document(self, doc).await
    }

    async fn retire_peer(&self, peer_id: i64) -> Result<usize> {
        SearchEngine::retire_peer(self, peer_id).await
    }

    async fn takedown_peer(&self, peer_id: i64, reason: &str, add_rule: bool) -> Result<usize> {
        SearchEngine::takedown_peer(self, peer_id, reason, add_rule).await
    }

    async fn sweep_peer_documents(&self, peer_id: i64) -> Result<SweepOutcome> {
        SearchEngine::sweep_peer_documents(self, peer_id).await
    }

    async fn sweep_cross_posted_ads(&self) -> Result<usize> {
        SearchEngine::sweep_cross_posted_ads(self).await
    }

    async fn publish_documents_with_checkpoint(
        &self,
        docs: Vec<IndexedDocument>,
        checkpoint: Option<&CrawlCheckpoint>,
        owner_node: &str,
        lease: Option<&TaskLease>,
    ) -> Result<PublishOutcome> {
        SearchEngine::publish_documents_with_checkpoint(self, docs, checkpoint, owner_node, lease).await
    }
}
