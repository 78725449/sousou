use crate::embedder::MultiBackendEmbedder;
use crate::gate::{GateDecision, GateReason, ValueGate};
use crate::lexical::TantivyLexicalIndex;
use crate::vector::HybridVectorStore;
use sousou_algo::{
    compute_simhash, compute_tgcred_and_scam_risk, infer_nsfw_content, vertical, HomeMixerPipeline,
    SafetySentinel,
};
use sousou_core::*;
use std::sync::Arc;
use tracing::{info, warn};

/// Posts removed by the safety rules before the whole channel is hidden for review
/// (`SAFETY_HOLD_AFTER_POST_HITS`, default 10). Below it only the posts themselves go.
static HOLD_AFTER_POST_HITS: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
    std::env::var("SAFETY_HOLD_AFTER_POST_HITS").ok().and_then(|v| v.trim().parse().ok()).filter(|&n| n >= 1).unwrap_or(10)
});
const SAFETY_HITS_KEY: &str = "safety_post_hits";

/// Distinct channels carrying one promotional text before it counts as a placed ad.
const CROSS_POST_MIN_PEERS: usize = 3;

/// A post that could be a placed ad if copied around: a real fingerprint, some text, a
/// link or handle to another chat, and not the advertiser's own copy.
fn is_cross_post_candidate(doc: &IndexedDocument) -> bool {
    if doc.simhash == 0 || matches!(doc.doc_kind, DocKind::Channel | DocKind::Group) {
        return false;
    }
    let text = format!("{} {}", doc.title, doc.body);
    let lower = text.to_lowercase();
    lower.chars().filter(|c| c.is_alphanumeric()).count() >= 20
        && crate::gate::external_targets(&lower, doc.peer_username.as_deref()) >= 1
        && !crate::gate::mentions_self(&text, doc.peer_username.as_deref())
}

/// What [`SearchEngine::sweep_peer_documents`] newly hid / reclassified.
#[derive(Debug, Default, Clone, Copy)]
pub struct SweepOutcome {
    /// Safety posts newly hidden by this sweep (the peer is held or taken down for review).
    pub unsafe_hidden: usize,
    /// Posts hidden/gated by value rules: ads, noise, harmful content (the peer is untouched).
    pub gated: usize,
}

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

/// 一次采集发布结果（B07）：计数、索引世代与 time-to-search。
#[derive(Debug, Clone, Default)]
pub struct PublishOutcome {
    pub stored: usize,
    pub searchable: usize,
    pub hidden: usize,
    pub failed: usize,
    pub generation: u64,
    pub max_time_to_search_ms: Option<u64>,
    pub last_error: Option<String>,
}

struct PreparedDocuments {
    stored: usize,
    hidden: usize,
    failed: usize,
    last_error: Option<String>,
    to_index: Vec<(IndexedDocument, sousou_core::DocumentProjection)>,
    to_remove: Vec<String>,
    to_embed: Vec<IndexedDocument>,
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
    pub embedder: Arc<MultiBackendEmbedder>,
    pub pipeline: HomeMixerPipeline,
    pub weights: SharedWeights,
}

impl SearchEngine {
    pub async fn initialize(config: &AppConfig, storage: Arc<dyn StorageRepository>) -> Result<Arc<Self>> {
        let embedder = MultiBackendEmbedder::from_config(config);
        let dir = &config.tantivy_index_dir;
        let (lexical, rebuilt) = match TantivyLexicalIndex::open_or_in_ram(Some(dir)) {
            Ok(index) => (Arc::new(index), false),
            Err(e) => {
                warn!("Lexical index at {dir} cannot be opened ({e}); rebuilding derived index from storage");
                relocate_incompatible_index_dir(dir).map_err(|io| {
                    SousouError::Index(format!("relocate incompatible index dir {dir}: {io}"))
                })?;
                (Arc::new(TantivyLexicalIndex::open_or_in_ram(Some(dir))?), true)
            }
        };
        let vector = Arc::new(
            HybridVectorStore::connect_or_fallback(
                config.qdrant_url.as_deref(),
                &config.qdrant_collection,
                embedder.dimension(),
            )
            .await,
        );

        let sources: Vec<Arc<dyn CandidateSource>> = vec![lexical.clone(), vector.clone()];
        let lexical_port: Arc<dyn crate::ports::LexicalIndex> = lexical.clone();
        let vector_port: Arc<dyn crate::ports::VectorIndex> = vector.clone();
        let mut pipeline = HomeMixerPipeline::new(
            storage.clone(),
            Some(embedder.clone()),
            sources,
            config.weights.clone(),
        );
        pipeline.set_tier_quotas(sousou_core::load_tier_quotas(storage.as_ref()).await);

        let engine = Arc::new(Self {
            storage,
            lexical: lexical_port,
            vector: vector_port,
            embedder,
            pipeline,
            weights: config.weights.clone(),
        });
        if rebuilt {
            match engine.rebuild_lexical_from_storage().await {
                Ok(n) => info!("Rebuilt lexical index from storage: {n} indexed documents"),
                Err(e) => warn!("Rebuilding lexical index after schema upgrade failed: {e}"),
            }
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
                self.lexical.upsert_documents(&to_index)?;
                total += to_index.len();
            }
            if n < PAGE {
                break;
            }
            offset += n;
        }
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
            let _ = self.lexical.remove_documents(&doc_ids);
            let _ = self.vector.remove_documents(&doc_ids).await;
            return Ok(doc_ids.len());
        }
        let mut restored = 0usize;
        let mut to_embed = Vec::new();
        for id in &doc_ids {
            if let Ok(Some(doc)) = self.storage.get_document(id).await {
                let policy = IndexPolicy::for_document(&doc);
                if policy.lexical {
                    if self.lexical.upsert_document(&doc).is_ok() {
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
        Ok(restored)
    }

    pub async fn new_in_memory(storage: Arc<dyn StorageRepository>) -> Result<Arc<Self>> {
        let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
        let embedder = MultiBackendEmbedder::new_feature_hash(256);
        let lexical = Arc::new(TantivyLexicalIndex::open_or_in_ram(None)?);
        let vector = Arc::new(HybridVectorStore::connect_or_fallback(None, "mem", 256).await);
        let sources: Vec<Arc<dyn CandidateSource>> = vec![lexical.clone(), vector.clone()];
        let lexical_port: Arc<dyn crate::ports::LexicalIndex> = lexical.clone();
        let vector_port: Arc<dyn crate::ports::VectorIndex> = vector.clone();
        let mut pipeline = HomeMixerPipeline::new(
            storage.clone(),
            Some(embedder.clone()),
            sources,
            weights.clone(),
        );
        pipeline.set_tier_quotas(sousou_core::load_tier_quotas(storage.as_ref()).await);
        Ok(Arc::new(Self {
            storage,
            lexical: lexical_port,
            vector: vector_port,
            embedder,
            pipeline,
            weights,
        }))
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
            impressions: 0,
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
        };
        for doc in docs {
            match self.store_document(doc).await {
                Ok(StoredDocument::Hidden(doc_id)) => {
                    prepared.stored += 1;
                    prepared.hidden += 1;
                    prepared.to_remove.push(doc_id);
                }
                Ok(StoredDocument::Lexical { doc, projection }) => {
                    prepared.stored += 1;
                    prepared.to_index.push((doc, projection));
                }
                Ok(StoredDocument::Hybrid { doc, projection }) => {
                    prepared.stored += 1;
                    prepared.to_embed.push(doc.clone());
                    prepared.to_index.push((doc, projection));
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
            self.lexical.upsert_documents_projected(&projected)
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
            if let Err(e) = self.lexical.remove_documents(&prepared.to_remove) {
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
            .finalize_publish(&run, checkpoint, &samples_ms)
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
            .publish_documents_with_checkpoint(vec![doc], None, "node-0")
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
            .publish_documents_with_checkpoint(docs, None, "node-0")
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

    /// Safety + value gate, enrichment, and data-plane storage. Lexical/vector writes are
    /// performed by the caller so a batch can commit the index once. The gate never discards
    /// a row: safety, gambling/fraud and other gate hits are stored hidden with a reason.
    async fn store_document(&self, mut doc: IndexedDocument) -> Result<StoredDocument> {
        let inspection = ValueGate::inspect_with_detail(&doc);
        if let Some(detail) = &inspection.safety_detail {
            // 内容行保留（数据面），但风险判定照常：主体级硬红线/累计阈值逻辑不变。
            let already_handled = self
                .storage
                .get_document(&doc.doc_id)
                .await
                .ok()
                .flatten()
                .is_some_and(|prior| {
                    prior.status == PEER_STATUS_HIDDEN
                        && GateReason::from_code(&prior.gate_reason).is_some_and(GateReason::is_safety)
                });
            warn!("SafetySentinel flagged doc {} (stored hidden): {}", doc.doc_id, detail);
            if !already_handled && doc.peer_id != 0 {
                self.handle_blocked_document(doc.peer_id, detail, 1).await;
            }
        }
        let decision = inspection.decision;

        let full_text = format!("{} {}", doc.title, doc.body);
        if doc.media_codes.is_empty() {
            doc.media_codes = vertical::current().extract_entities(&full_text);
        }
        doc.is_nsfw = doc.is_nsfw || infer_nsfw_content(&full_text, &doc.media_codes);
        if doc.simhash == 0 {
            doc.simhash = compute_simhash(&full_text);
        }
        if doc.media_fingerprint == 0 {
            doc.media_fingerprint = vertical::current().fingerprint(doc.doc_kind, &doc.media_meta);
        }

        // 门禁未通过（安全红线 / 网赌 / 诈骗 / 关键词堆砌 / 噪音 / 广告 / 跨频道复制广告）：
        // 一律入库 + 默认隐藏 + 原因标记，不写全文索引、不向量化；后台索引开关可翻回。
        let mut hidden_reason: Option<GateReason> = decision.hidden_reason();
        if hidden_reason.is_none() && self.is_cross_posted_ad(&doc).await {
            hidden_reason = Some(GateReason::CrossPostedAd);
        }
        doc.has_vector = decision == GateDecision::FullHybridVector && hidden_reason.is_none();

        if let Some(reason) = hidden_reason {
            doc.status = PEER_STATUS_HIDDEN.to_string();
            doc.gate_reason = reason.code().to_string();
        }
        // 规则标注只计算一次：同一结果既写标注表，也作为索引 risk_bits 投影供后续读取。
        let duplicate = if doc.simhash != 0 {
            self.storage
                .list_documents_by_simhash(doc.simhash)
                .await
                .map(|copies| {
                    copies
                        .iter()
                        .any(|other| other.doc_id != doc.doc_id && other.peer_id != doc.peer_id)
                })
                .unwrap_or(false)
        } else {
            false
        };
        let annotations = sousou_algo::annotate_document(&doc, duplicate);
        let projection = sousou_core::DocumentProjection::from_annotations(&annotations);
        if !annotations.is_empty() {
            if let Err(e) = self.storage.upsert_annotations(&annotations).await {
                warn!("persist annotations failed for {}: {e}", doc.doc_id);
            }
        }

        if hidden_reason.is_some() {
            self.storage.upsert_document(&doc).await?;
            // 已隐藏内容不进全文/向量索引（防止旧索引残留被搜到）。
            // 删除由调用方执行；批量入库时合并为一次 commit。
            return Ok(StoredDocument::Hidden(doc.doc_id));
        }

        self.storage.upsert_document(&doc).await?;
        let policy = IndexPolicy::for_document(&doc);
        if policy.lexical && policy.vector {
            Ok(StoredDocument::Hybrid { doc, projection })
        } else if policy.lexical {
            Ok(StoredDocument::Lexical { doc, projection })
        } else {
            Ok(StoredDocument::Hidden(doc.doc_id))
        }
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
        self.lexical.upsert_document_projected(&doc, &projection)?;
        Ok(())
    }

    /// A single message tripped the safety sentinel (the message itself is never indexed).
    /// A hard-block phrase takes the whole channel down. A minor + sexual co-occurrence
    /// holds the channel for a human (hidden from search, not expanded) instead of a silent
    /// blacklist, unless an admin already reviewed and approved it.
    /// The same promotional text already sits in at least two *other* channels: a placed ad.
    /// It must point at another chat; the advertiser's own copy (it names itself) is kept,
    /// and plain reposts of news without a foreign link are left alone.

    async fn is_cross_posted_ad(&self, doc: &IndexedDocument) -> bool {
        if !is_cross_post_candidate(doc) {
            return false;
        }
        let Ok(copies) = self.storage.list_documents_by_simhash(doc.simhash).await else {
            return false;
        };
        let others: std::collections::HashSet<i64> =
            copies.iter().map(|d| d.peer_id).filter(|p| *p != doc.peer_id).collect();
        others.len() >= CROSS_POST_MIN_PEERS - 1
    }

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
        let _ = self.lexical.remove_documents(&doomed);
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
            self.lexical.remove_documents(&hidden_ids)?;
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
        self.lexical.remove_documents(doc_ids)?;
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
    pub async fn build_peer_preview(&self, peer_id: i64) -> Result<PeerPreviewCard> {
        let peer = self
            .storage
            .get_peer(peer_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("peer {peer_id} not found")))?;
        let top_documents = self.storage.list_peer_top_documents(peer_id, 5).await?;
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
            .take(5)
            .collect();
        let similar_map = self.storage.get_peers_batch(&related_ids).await?;
        let mut similar_peers: Vec<TgPeer> = similar_map.into_values().collect();
        similar_peers.sort_by(|a, b| b.tgcred_score.total_cmp(&a.tgcred_score));

        Ok(PeerPreviewCard {
            peer,
            top_documents,
            similar_peers,
        })
    }
}
