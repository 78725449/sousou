//! 索引读写端口（P0-1/P0-2 前置）：SearchEngine 只依赖端口，远程 indexer / searcher 换 adapter。

use async_trait::async_trait;
use sousou_core::{
    CatalogPersistStats, DocumentProjection, IndexCatalog, IndexJanitorReport, IndexedDocument,
    PeerIndexStats, PublishReceipt, Result, RetentionPolicy,
};

/// 轻量主体级索引统计端口（RI-05）：只读、不回写事实源。
#[async_trait]
pub trait IndexStatsPort: Send + Sync {
    /// 按主体返回可检索文档数、最新非卡片内容时间与 message_id。
    /// `peer_ids=None` 表示索引内全部主体；`Some(&[])` 返回空。
    async fn peer_index_stats(&self, peer_ids: Option<&[i64]>) -> Result<Vec<PeerIndexStats>>;
}

/// 词法索引写 / 删端口。本地实现 = TantivyLexicalIndex；B09 远端实现 = HttpRemoteLexicalIndex。
/// 端口异步化：网络 indexer 不得阻塞 search/ingest 运行时线程。
#[async_trait]
pub trait LexicalIndex: IndexStatsPort + Send + Sync {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>>;
    async fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<Option<PublishReceipt>>;
    async fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &DocumentProjection,
    ) -> Result<Option<PublishReceipt>>;
    async fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &DocumentProjection)],
    ) -> Result<Option<PublishReceipt>>;
    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()>;
    /// B11：执行索引 janitor（到期删除物理清理 + catalog 历史裁剪）；远程 adapter 可代理到 indexer。
    async fn run_janitor(&self, _policy: &RetentionPolicy) -> Result<IndexJanitorReport> {
        Ok(IndexJanitorReport::default())
    }    /// B06 facet aggregation on a fast field; remote adapters may proxy or return an empty list.
    async fn facet_counts(&self, _field: &str) -> Result<Vec<(String, usize)>> {
        Ok(Vec::new())
    }
    /// 当前本地索引目录快照（B01：由 SearchEngine 同步到共享 catalog）；远程 adapter 可返回远端目录。
    async fn catalog_snapshot(&self) -> Option<IndexCatalog> {
        None
    }
    /// 本地 catalog 持久化失败次数与最近错误（B01 可观测）；远程 adapter 可返回 None。
    async fn catalog_persist_stats(&self) -> Option<CatalogPersistStats> {
        None
    }
}

/// 向量索引写 / 删端口。本地实现 = HybridVectorStore（Qdrant + fallback）。
#[async_trait]
pub trait VectorIndex: Send + Sync {
    async fn upsert_vector(&self, doc: &IndexedDocument, vector: &[f32]) -> Result<()>;
    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()>;
}