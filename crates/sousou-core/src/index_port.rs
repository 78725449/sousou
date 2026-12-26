//! 索引写入端口（A-7）：采集侧只依赖此 trait，不直接依赖 `sousou-index`。
//!
//! `sousou-index::SearchEngine` 实现该端口；`sousou-crawler` 持有 `Arc<dyn IndexPort>`，
//! 通过它调用统一的入库发布口，并通过 [`IndexPort::storage`] 访问 `StorageRepository`。

use crate::error::Result;
use crate::models::{CrawlCheckpoint, IndexedDocument, TaskLease, TgPeer};
use crate::traits::StorageRepository;
use async_trait::async_trait;
use std::sync::Arc;

/// 单主体安全 / 价值门禁扫描的结果（`SweepOutcome` 原先定义在 `sousou-index`）。
/// 这里作为端口的返回类型，统一定义在 `sousou-core`，`sousou-index` 重导出以保持兼容。
#[derive(Debug, Default, Clone, Copy)]
pub struct SweepOutcome {
    /// 本次扫描新隐藏的安全帖子（所属主体被 hold 或下线待审）。
    pub unsafe_hidden: usize,
    /// 价值规则（广告 / 噪音 / 有害内容）命中并隐藏的帖子（主体本身不受影响）。
    pub gated: usize,
}

/// 一次采集发布的结果计数（`PublishOutcome` 原先定义在 `sousou-index`）。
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

/// 采集侧使用的索引端口：入库发布 + 主体下线 / 扫描能力。
#[async_trait]
pub trait IndexPort: Send + Sync {
    /// 事实存储仓储（采集侧大量读取通过它）。
    fn storage(&self) -> &dyn StorageRepository;

    /// 事实存储仓储的 `Arc` 形式：需要把 storage 注入其它适配器
    /// （`with_health` / `MtprotoAccountPool::initialize`）时用。
    fn storage_arc(&self) -> Arc<dyn StorageRepository>;

    /// 入库一个主体（频道 / 群组）档案。
    async fn ingest_peer(&self, peer: TgPeer) -> Result<()>;

    /// 入库一条文档（走统一发布口）。
    async fn ingest_document(&self, doc: IndexedDocument) -> Result<()>;

    /// 下线一个主体：文档全部移出索引，状态置 hidden。
    async fn retire_peer(&self, peer_id: i64) -> Result<usize>;

    /// 彻底下架一个主体（含黑名单规则）。
    async fn takedown_peer(&self, peer_id: i64, reason: &str, add_rule: bool) -> Result<usize>;

    /// 对主体存量文档重跑价值 / 安全门禁。
    async fn sweep_peer_documents(&self, peer_id: i64) -> Result<SweepOutcome>;

    /// 全库跨帖广告扫描。
    async fn sweep_cross_posted_ads(&self) -> Result<usize>;

    /// 统一发布口：批量发布文档并提交抓取检查点（受租约围栏保护）。
    async fn publish_documents_with_checkpoint(
        &self,
        docs: Vec<IndexedDocument>,
        checkpoint: Option<&CrawlCheckpoint>,
        owner_node: &str,
        lease: Option<&TaskLease>,
    ) -> Result<PublishOutcome>;
}
