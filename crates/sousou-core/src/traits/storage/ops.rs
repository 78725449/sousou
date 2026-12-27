//! `ops` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + OpsStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait OpsStore: Send + Sync {
    // --- 发布锁、发布日志与阶段指标（P0-8 / B07） ---
    /// 获取跨节点发布锁（带 TTL 租约）。已被其他 owner 占用且未过期时返回 `None`。
    async fn acquire_publish_lock(&self, lock_key: &str, owner: &str, ttl_secs: i64) -> Result<Option<PublishLock>>;
    async fn release_publish_lock(&self, lock_key: &str, owner: &str) -> Result<bool>;
    async fn get_publish_lock(&self, lock_key: &str) -> Result<Option<PublishLock>>;
    /// 在索引提交前登记一次发布意图（状态 preparing）。
    async fn begin_publish(&self, run: &PublishRunSummary) -> Result<()>;
    /// 原子提交发布结果 + 可选采集 checkpoint + 阶段指标；同一 publish_id 重复调用幂等。
    async fn finalize_publish(
        &self,
        run: &PublishRunSummary,
        checkpoint: Option<&CrawlCheckpoint>,
        samples_ms: &[u64],
        lease: Option<&TaskLease>,
    ) -> Result<IngestMetrics>;
    /// 标记发布失败（不推进 checkpoint），累加失败指标供后台定位。
    async fn fail_publish(&self, publish_id: &str, error: &str) -> Result<IngestMetrics>;
    /// Records how a crawl ended: `indexed`, `failed` (retried later) or `rejected`
    /// (not indexable, e.g. a bot; never retried). Creates the row for crawls that did
    /// not come through the queue (admin "crawl now").
    async fn finish_crawl_task(&self, task: &CrawlTask, state: &str, reason: Option<&str>) -> Result<()>;
    /// Puts public-handle crawls back in the queue once their last run is older than
    /// `older_than_hours` (refresh new posts; retry failures). Returns how many were requeued.
    async fn requeue_stale_crawls(&self, older_than_hours: i64, limit: usize) -> Result<usize>;
    async fn list_submissions(&self, limit: usize) -> Result<Vec<(i64, CrawlTask, String)>>;
    async fn list_crawler_accounts(&self) -> Result<Vec<CrawlerAccount>>;
    async fn upsert_crawler_account(&self, account: &CrawlerAccount) -> Result<()>;
    /// 跨节点共享限速预算（D03）。
    async fn list_rate_limit_budgets(&self) -> Result<Vec<RateLimitBudget>>;
    /// 原子领取一个预算租约：仅当租约空闲（无 owner 或 lease_until <= now）才成功。
    async fn try_claim_rate_limit_budget(
        &self,
        key: &str,
        owner: &str,
        lease_until: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimitBudget>>;
    /// 持有者更新日计数 / 最近使用时间（仅当 owner 匹配）。
    async fn update_rate_limit_budget_usage(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool>;
    /// 持有者释放租约并写入最终冷却/状态/计数（仅当 owner 匹配；原子清空 owner/lease_until）。
    async fn release_rate_limit_budget(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool>;
    /// 写入共享冷却/状态（flood wait / 主动冷却 / 封禁），不改租约持有者。
    async fn update_rate_limit_budget_limits(
        &self,
        key: &str,
        status: &str,
        cooldown_until: Option<DateTime<Utc>>,
        flood_wait_until: Option<DateTime<Utc>>,
    ) -> Result<()>;
    async fn find_stale_resident_peers(&self, inactive_days: i64) -> Result<Vec<TgPeer>>;

    // --- Adapter health (RI-02; shared across nodes) ---
    async fn get_adapter_health(&self, adapter_key: &str) -> Result<Option<crate::adapter_health::AdapterHealth>>;
    async fn list_adapter_health(&self) -> Result<Vec<crate::adapter_health::AdapterHealth>>;
    /// Atomically acquire permission to call an adapter (cooldown / single half-open probe).
    async fn begin_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        policy: &crate::adapter_health::AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<crate::adapter_health::AdapterCallDecision>;
    /// Atomically record a permitted call outcome and return the resulting health row.
    async fn finish_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        success: bool,
        error: Option<&str>,
        policy: &crate::adapter_health::AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<crate::adapter_health::AdapterHealth>;
    /// Manual recovery: clear failures/circuit/probe and return to healthy.
    async fn reset_adapter_health(
        &self,
        adapter_key: &str,
        node_id: &str,
    ) -> Result<crate::adapter_health::AdapterHealth>;
}
