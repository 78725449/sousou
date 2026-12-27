//! `catalog` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + CatalogStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait CatalogStore: Send + Sync {
    // --- Documents & Preview ---
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<()>;
    async fn get_document(&self, doc_id: &str) -> Result<Option<IndexedDocument>>;
    async fn list_peer_top_documents(&self, peer_id: i64, limit: usize) -> Result<Vec<IndexedDocument>>;
    async fn record_click(&self, doc_id: &str, tg_user_id: Option<i64>, kind: DocKind) -> Result<()>;
    async fn record_impressions(&self, doc_ids: &[String]) -> Result<()>;
    /// C-3：写入一条消息文档的 reaction 总数（Bot API `message_reaction_count` 的绝对值）。
    /// 返回 false = 文档不存在（未收录的消息不建新行）。
    async fn set_document_reactions(&self, doc_id: &str, total: i32) -> Result<bool>;
    /// C-3：按增量调整 reaction 总数（Bot API `message_reaction` 单用户增删；下限 0）。
    /// 返回 false = 文档不存在。
    async fn add_document_reactions(&self, doc_id: &str, delta: i32) -> Result<bool>;
    async fn get_user_category_affinity(&self, tg_user_id: i64) -> Result<HashMap<DocKind, f64>>;
    /// Counts one sign of a user's taste: an adult search or adult click (`adult`), or a
    /// click on something non-adult. Old signals fade (totals are halved past 200).
    async fn record_adult_signal(&self, tg_user_id: i64, adult: bool, weight: u32) -> Result<()>;
    /// Share of the user's signals that were adult, smoothed: 0.5 with no history.
    async fn get_adult_affinity(&self, tg_user_id: i64) -> Result<f64>;

    // --- Shared index catalog (B01 / P0-1) ---
    /// 写入某节点的索引目录快照（按 node_id + index_name 幂等，多节点共享事实层）。
    async fn upsert_shared_index_catalog(&self, node_id: &str, catalog: &IndexCatalog) -> Result<()>;
    /// 聚合列出某索引所有节点的 published splits（供 SearchPlan 剪枝与 leaf 路由）。
    async fn list_shared_index_splits(&self, index_name: &str) -> Result<Vec<IndexSplit>>;
    /// 读取某节点的共享目录快照（测试 / 审计）。
    async fn get_shared_index_catalog(&self, node_id: &str, index_name: &str) -> Result<Option<IndexCatalog>>;
}
