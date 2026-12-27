//! `crawl` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + CrawlStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait CrawlStore: Send + Sync {
    // --- Crawl Queue & Account Pool ---
    async fn enqueue_crawl_task(&self, task: CrawlTask) -> Result<bool>;
    /// 采集检查点（newest_cursor 增量刷新 / oldest_cursor 历史回填）。
    async fn get_crawl_checkpoint(&self, subject_key: &str) -> Result<Option<CrawlCheckpoint>>;
    /// RI-03：写入双游标 + 待回填缺口；传 lease 时只允许当前未过期租约持有者回写（返回 false = 围栏拒绝）。
    async fn upsert_crawl_checkpoint(&self, checkpoint: &CrawlCheckpoint, lease: Option<&TaskLease>) -> Result<bool>;
    /// RI-03：追加源侧删除/编辑事件（按 dedupe_key 幂等）；同一变更在回填窗口后只回放一次。
    async fn append_crawl_sync_change(&self, change: &CrawlSyncChange) -> Result<CrawlSyncChange>;
    async fn list_pending_crawl_sync_changes(&self, subject_key: &str, limit: usize) -> Result<Vec<CrawlSyncChange>>;
    /// 主体全部 delete 墓碑（含已应用），防止旧回填/重试把已删除文档复活。
    async fn list_crawl_sync_deletions(&self, subject_key: &str) -> Result<Vec<CrawlSyncChange>>;
    async fn mark_crawl_sync_changes_applied(&self, subject_key: &str, ids: &[i64]) -> Result<usize>;
    /// C-2：清理过期的增量同步变更 / 删除墓碑（`created_at` 早于 `older_than_days` 天）。
    ///
    /// 只删**已应用**（`applied_at IS NOT NULL`）或超过 TTL 的行；返回值是删除行数。
    /// 删除墓碑必须保留到文档被永久删掉之后才能清，否则旧回填会复活已删内容。
    async fn purge_crawl_sync_changes(&self, older_than_days: i64) -> Result<usize>;

    // --- Collector nodes & crawl task lease (P3 agent) ---
    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode>;
    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>>;
    /// Agent claim: moves one queued (or lease-expired) crawl task to processing.
    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>>;
    /// 续约本节点持有的任务租约；任务已不属于该节点（过期被接管/已完成）返回 false。
    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool>;
    /// 租约围栏回写：只有当前持有未过期租约的节点可完成任务；被接管/过期后返回 false。
    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, reason: Option<&str>) -> Result<bool>;
}
