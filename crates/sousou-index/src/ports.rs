//! 索引读写端口（P0-1/P0-2 前置）：SearchEngine 只依赖端口，远程 indexer / searcher 换 adapter。

use async_trait::async_trait;
use sousou_core::{DocumentProjection, IndexedDocument, PublishReceipt, Result};

/// 词法索引写 / 删端口。本地实现 = TantivyLexicalIndex。
pub trait LexicalIndex: Send + Sync {
    fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>>;
    fn upsert_documents(&self, docs: &[IndexedDocument]) -> Result<Option<PublishReceipt>>;
    fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &DocumentProjection,
    ) -> Result<Option<PublishReceipt>>;
    fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &DocumentProjection)],
    ) -> Result<Option<PublishReceipt>>;
    fn remove_documents(&self, doc_ids: &[String]) -> Result<()>;
}

/// 向量索引写 / 删端口。本地实现 = HybridVectorStore（Qdrant + fallback）。
#[async_trait]
pub trait VectorIndex: Send + Sync {
    async fn upsert_vector(&self, doc: &IndexedDocument, vector: &[f32]) -> Result<()>;
    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()>;
}
