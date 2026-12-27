use crate::error::Result;
use crate::ads::{AdOrder, AdOrderDraft, AdRevenueCandidate, AdSlot, KeywordTrafficSnapshot};
use crate::traffic::{TrafficEvent, TrafficToken};
use crate::earning::{
    EarningCreditOutcome, EarningCreditRequest, GroupUvRewardCandidate, InviteRewardCandidate, Referral,
    SearchRewardCandidate,
};
use crate::models::*;
use crate::menu::{Menu, MenuRevision};
use crate::incremental_sync::CrawlSyncChange;
use crate::annotation::DocumentProjection;
use crate::index_contract::{IndexCatalog, IndexSplit, PublishReceipt};
use crate::index_stats::PeerDocumentStats;
use crate::user::{UserPreference, UserSession};
use crate::trend::{ContentTermCounts, ContentTermGroupQuery, SearchTermCount};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Arc;

/// Raw candidate recalled by Tantivy (lexical) or Qdrant (semantic vector).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecalledCandidate {
    pub document: IndexedDocument,
    pub lexical_rank: Option<usize>,
    pub lexical_score: f64,
    pub vector_rank: Option<usize>,
    pub vector_score: f64,
}

#[async_trait]
pub trait Embedder: Send + Sync {
    fn dimension(&self) -> usize;
    async fn embed_query(&self, text: &str) -> Result<Vec<f32>>;
    async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}

/// 一个被钉住的候选快照。Tantivy adapter 在打开快照后持有固定 Searcher；
/// 远程 leaf adapter 只需把同一个快照标识传给远端，不在调用方重写检索逻辑。
#[async_trait]
pub trait CandidateSnapshot: Send + Sync {
    fn source_name(&self) -> &'static str;
    fn snapshot_generation(&self) -> Option<u64> {
        None
    }
    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>>;

    /// B12：本地物理 shard 的 split 级召回；非分片实现默认退化为整源召回。
    async fn retrieve_split(
        &self,
        _split_id: &str,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.retrieve(query, request, limit).await
    }
}

/// 远程 leaf 检索请求（P0-2 / B03）：root 按共享 catalog 的 split 元数据路由到远端 searcher。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteLeafRequest {
    pub split_id: String,
    pub index_name: String,
    pub node_id: String,
    pub uri: String,
    pub generation: u64,
    pub snapshot_generation: u64,
}

/// 远程 leaf adapter 端口：本地/远程只换实现，root 合并逻辑不变。
#[async_trait]
pub trait RemoteLeafClient: Send + Sync {
    async fn retrieve(
        &self,
        leaf: &RemoteLeafRequest,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>>;
}

/// B08: HTTP remote leaf 请求体（`POST /api/index/leaf/retrieve`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteLeafCall {
    pub leaf: RemoteLeafRequest,
    pub query: HydratedQuery,
    pub request: SearchRequest,
    pub limit: usize,
}

/// B09: HTTP remote indexer 写入请求体（`POST /api/index/lexical/upsert`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteIndexerUpsertRequest {
    pub docs: Vec<IndexedDocument>,
    #[serde(default)]
    pub projections: Vec<DocumentProjection>,
    #[serde(default)]
    pub projected: bool,
}

/// B09: HTTP remote indexer 删除请求体（`POST /api/index/lexical/remove`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteIndexerRemoveRequest {
    pub doc_ids: Vec<String>,
}

/// B09: HTTP remote indexer 写入回执。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteIndexerReply {
    pub receipt: Option<PublishReceipt>,
}
/// B09: HTTP remote indexer facet 聚合响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteFacetReply {
    pub field: String,
    pub counts: Vec<(String, usize)>,
}
/// B08: HTTP remote leaf 响应体。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteLeafReply {
    pub split_id: String,
    pub generation: u64,
    pub hits: Vec<RecalledCandidate>,
}

#[async_trait]
pub trait CandidateSource: Send + Sync {
    fn source_name(&self) -> &'static str;
    /// 当前可检索快照的世代（供 SearchPlan 记录；非索引源返回 None）。
    fn snapshot_generation(&self) -> Option<u64> {
        None
    }
    /// 钉住当前快照。返回 `None` 的源（如当前向量 adapter）由协调器用实时包装器兼容，
    /// 整次查询的稳定分页仍由上层快照包保证。
    fn pin_snapshot(&self) -> Option<Arc<dyn CandidateSnapshot>> {
        None
    }
    async fn retrieve(
        &self,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>>;

    /// B12：按 catalog 中的物理 split 召回；默认整源召回，分片源按 split_id 路由。
    async fn retrieve_split(
        &self,
        _split_id: &str,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.retrieve(query, request, limit).await
    }
}

/// 单个 BOT 渠道某一天的运营增长（克隆 BOT 抽屉「每日增长」数据源）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BotDailyGrowth {
    /// YYYY-MM-DD（北京时间）。
    pub day: String,
    pub active_users: i64,
    pub search_tasks: i64,
    pub impressions: i64,
    pub clicks: i64,
}

#[async_trait]
pub trait StorageRepository: Send + Sync {
    /// A-7：把 `&dyn StorageRepository` 还原成 `Arc<dyn StorageRepository>`（供需要持有/注入
    /// Arc 的适配器使用，例如 crawler 的 `with_health`、MTProto 池）。默认不可还原。
    fn as_arc(&self) -> Option<Arc<dyn StorageRepository>> {
        None
    }

    // --- Peers & Graph ---
    async fn upsert_peer(&self, peer: &TgPeer) -> Result<()>;
    async fn get_peer(&self, peer_id: i64) -> Result<Option<TgPeer>>;
    async fn get_peers_batch(&self, peer_ids: &[i64]) -> Result<HashMap<i64, TgPeer>>;
    /// 频道/群组的收录分类（tg_peers.hot_category_id），批量读取。
    async fn peer_hot_categories(&self, peer_ids: &[i64]) -> Result<HashMap<i64, Option<i64>>>;
    /// Every live peer: `active` ones and those `pending` a human review (retired and
    /// taken-down peers are left out).
    async fn list_all_peers(&self) -> Result<Vec<TgPeer>>;
    async fn update_peer_scores(
        &self,
        updates: &[(i64, f64, bool)], // (peer_id, tgcred_score, impersonation_risk)
    ) -> Result<()>;
    async fn record_graph_edge(&self, edge: &GraphEdge) -> Result<()>;
    async fn list_graph_edges(&self) -> Result<Vec<GraphEdge>>;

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

    // --- 发布锁、发布日志与阶段指标（P0-8 / B07）---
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

    // --- Blacklist & Safety ---
    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool>;
    /// Which of these peers a blacklist rule covers, in one round trip (search checks every
    /// candidate's peer; one query per candidate cost up to a second per search).
    async fn blacklisted_peers(&self, peers: &[(i64, Option<String>)]) -> Result<std::collections::HashSet<i64>> {
        let mut out = std::collections::HashSet::new();
        for (id, uname) in peers {
            if self.is_peer_blacklisted(*id, uname.as_deref()).await? {
                out.insert(*id);
            }
        }
        Ok(out)
    }
    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()>;
    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>>;

    // --- Group Settings & Viral Flywheel ---
    async fn upsert_group_settings(&self, settings: &GroupSettings) -> Result<()>;
    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>>;
    /// Every group/channel the bot has taken over (admin console list).
    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>>;
    /// 按公开用户名查找 Bot 设置（主体 join key：peer.username ↔ group_settings.chat_username）。
    async fn find_group_settings_by_username(&self, username: &str) -> Result<Option<GroupSettings>> {
        let key = crate::peer_identity::normalize_public_username(username);
        if key.is_empty() {
            return Ok(None);
        }
        Ok(self.list_group_settings().await?.into_iter().find(|g| {
            g.chat_username
                .as_deref()
                .is_some_and(|u| crate::peer_identity::normalize_public_username(u) == key)
        }))
    }
    /// 某位用户的「我的群频道」：按其 owner_tg_uid 列出已绑定的群组/频道。
    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>>;
    // --- Commercial Ads & Unified Wallets ---
    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>>;
    async fn create_ad_campaign(&self, ad: AdCampaign) -> Result<i64>;

    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>>;
    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>>;
    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot>;
    /// 有订单历史的广告位不可删除（返回 false），只能停用。
    async fn delete_ad_slot(&self, id: i64) -> Result<bool>;
    /// 创建订单：校验名额/幂等，生成 `pending_payment`（免费单直接 `pending_review`）。
    /// 价格与规则全部快照自广告位；余额校验与扣款统一在 `pay_ad_order` 完成。
    async fn create_ad_order(&self, owner_tg_uid: i64, draft: &AdOrderDraft) -> Result<AdOrder>;
    /// 支付待支付订单：再次校验名额与营销余额，幂等扣款并进入 `pending_review`；
    /// 余额不足返回 `InsufficientBalance`，订单保持 `pending_payment` 以便充值后重试。
    async fn pay_ad_order(&self, id: i64, owner_tg_uid: i64) -> Result<AdOrder>;
    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>>;
    /// 支付后/审核前复用 `ad_orders` 的 title/target_url/content 更新创意；仅订单所有者可改。
    async fn update_ad_order_creative(
        &self,
        id: i64,
        owner_tg_uid: i64,
        title: &str,
        target_url: &str,
        content: &str,
    ) -> Result<Option<AdOrder>>;
    async fn list_ad_orders(
        &self,
        status: Option<&str>,
        owner_tg_uid: Option<i64>,
        limit: usize,
    ) -> Result<Vec<AdOrder>>;
    /// 按关键词与广告类型读取订单（关键词排名库存/名次占用查询复用）。
    async fn list_ad_orders_for_keyword(
        &self,
        kind: &str,
        keyword: &str,
        limit: usize,
    ) -> Result<Vec<AdOrder>>;
    /// 当前有效（已审核、在投放期内）的关键词排名订单，按名次升序。
    async fn list_active_keyword_rank_orders(
        &self,
        keyword: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>>;
    /// 统一关键词广告候选：匹配查询词的有效名次订单（精确匹配自然排在最前，
    /// 其次为查询词包含的已购买关键词，更长匹配优先），再按名次升序。
    async fn list_active_keyword_rank_candidates(
        &self,
        query: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>>;
    /// 统一关键词流量/库存特征快照；未验证指标不在此臆造。
    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot>;
    /// 统一漏斗事件入口（曝光/点击/到达/加入/验证/退出等）；广告不再走独立事件表。
    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()>;
    /// 读取统一事件（按任务/订单过滤）；用于任务时间线与漏斗核验。
    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>>;
    /// 批量签发统一流量令牌（`traffic_tokens`）。
    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()>;
    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>>;
    /// 原子消费单次令牌；校验过期与使用状态；用户绑定由调用方按 purpose 校验。
    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>>;
    /// 按 purpose + target_ref 反查最近的有效令牌（邀请链接/验证挑战/互推目标）。
    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>>;
    /// 通用广告库存提醒订阅（唯一键：owner_tg_uid + inventory_key）。
    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()>;
    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>>;
    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64>;
    /// 审核：驳回退款；通过后搜索广告自动生成投放影子，外部广告进入待投放。
    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>>;
    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>>;
    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>>;
    /// 未投放前退款（幂等）；激活后的订单不在此接口退款。
    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>>;
    /// 到期收尾：active 且 ends_at<=now 的订单转 completed，并停用对应投放影子。
    async fn expire_ad_orders(&self, now: chrono::DateTime<chrono::Utc>) -> Result<u64>;
    /// 频道/群组广告分成候选（已激活订单 + 目标群主 + 分成比例）。
    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>>;
    /// Bills one impression at the campaign's CPM bid with millicent precision
    /// (`bid_cpm_cents` per 1000 impressions == `bid_cpm_cents` millicents each).
    /// Wallet-billed campaigns debit the owner's ad balance atomically; the daily
    /// spend counter rolls over at UTC midnight. Campaigns whose owner cannot pay
    /// stop being returned by `list_active_ads`.
    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()>;
    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>>;
    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount>;
    async fn credit_ad_wallet(&self, tg_user_id: i64, cents: i64, tx_id: &str, memo: &str) -> Result<WalletAccount>;
    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount>;

    // --- Admin console: ad review ---
    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>>;
    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>>;
    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>>;
    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>>;

    // --- Admin console: ledger ---
    /// Signed manual adjustment of one wallet bucket. Idempotent on `tx_id`; refuses to
    /// take a bucket below zero.
    async fn adjust_wallet(
        &self,
        tg_user_id: i64,
        balance: BalanceKind,
        delta_cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount>;
    async fn list_wallets(&self, limit: usize) -> Result<Vec<WalletAccount>>;
    /// 用户列表用：有搜索记录的用户、搜索次数与最近搜索时间。
    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>>;
    /// 每个用户在最近一次搜索/提交记录中使用的 Bot（渠道）。
    async fn list_user_channels(&self) -> Result<HashMap<i64, String>>;
    async fn list_user_bans(&self) -> Result<Vec<UserBan>>;
    /// 读取单个用户的有效封禁（仅 active=true 返回 Some）。
    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>>;
    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan>;
    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>>;
    async fn finance_summary(&self) -> Result<FinanceSummary>;

    // --- Earning engine: referrals, unified ledger credits, settlement inputs ---
    async fn get_referral(&self, invitee_uid: i64) -> Result<Option<Referral>>;
    /// first-touch 归因：仅插入不存在记录时返回 true。
    async fn bind_referral(&self, referral: &Referral) -> Result<bool>;
    async fn user_has_search_activity(&self, tg_user_id: i64) -> Result<bool>;
    async fn count_earning_events(&self, beneficiary_uid: i64, tx_kind: &str, source_ref: &str) -> Result<i64>;
    /// 唯一收益入账入口：幂等（tx_id）+ 事务内校验上限 + 余额与不可变流水同事务。
    async fn credit_earning(&self, req: &EarningCreditRequest) -> Result<EarningCreditOutcome>;
    async fn sum_earning_by_kind(&self, beneficiary_uid: i64) -> Result<HashMap<String, i64>>;
    /// 已达有效用户窗口（绑定后 N 天内至少一次有效搜索）且尚未入账的邀请奖励。
    async fn list_pending_invite_rewards(&self, valid_within_days: i64) -> Result<Vec<InviteRewardCandidate>>;
    /// 某自然日按被邀请人聚合的有效搜索次数（含邀请人/二级邀请人）。
    async fn list_search_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<SearchRewardCandidate>>;
    /// 某自然日按群聚合的独立搜索用户数（排除群主本人）。
    async fn list_group_uv_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<GroupUvRewardCandidate>>;

    // --- Payment orders (provider-agnostic recharge) ---
    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()>;
    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>>;
    #[allow(clippy::too_many_arguments)]
    async fn update_payment_order_created(
        &self,
        order_id: &str,
        trade_id: &str,
        payment_url: &str,
        receive_address: Option<&str>,
        actual_amount_usdt: Option<f64>,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
        raw: &serde_json::Value,
    ) -> Result<()>;
    /// Atomically credits the ad wallet and marks the order paid. Idempotent on trade_id.
    async fn settle_payment_order(
        &self,
        order_id: &str,
        trade_id: &str,
        credit_cents: i64,
        block_transaction_id: Option<&str>,
        raw_callback: &str,
    ) -> Result<PaymentOrder>;
    async fn fail_payment_order(&self, order_id: &str, error: &str) -> Result<()>;
    async fn list_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>>;
    /// 全部充值订单的汇总（不受分页/limit 截断）：总数、待支付、已支付、已支付实收合计（分）。
    async fn payment_orders_summary(&self) -> Result<PaymentOrdersSummary>;
    async fn list_payment_orders_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<PaymentOrder>>;
    /// Newest still-payable order for this user/provider (created within 15 minutes).
    async fn find_open_payment_order(&self, tg_user_id: i64, provider: &str) -> Result<Option<PaymentOrder>>;
    /// Marks created/pending orders expired when their deadline passed or they are older than 15 minutes.
    async fn expire_stale_payment_orders(&self) -> Result<usize>;
    async fn mark_payment_order_expired(&self, order_id: &str) -> Result<()>;
    async fn list_pending_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>>;

    // --- Withdrawals (group-owner earnings payout) ---
    /// Atomically moves `amount_cents` out of the earning balance into a pending request.
    async fn create_withdrawal(
        &self,
        tg_user_id: i64,
        amount_cents: i64,
        chain: &str,
        address: &str,
    ) -> Result<WithdrawalRequest>;
    async fn list_withdrawals(&self, status: Option<&str>, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WithdrawalRequest>>;
    /// pending -> paid. Errors with `NotFound` when the request is missing or not pending.
    async fn complete_withdrawal(&self, id: i64, payout_tx_hash: &str) -> Result<WithdrawalRequest>;
    /// pending -> rejected, refunding the frozen amount to the earning balance.
    async fn reject_withdrawal(&self, id: i64, reason: &str) -> Result<WithdrawalRequest>;

    // --- Moderation: reports, takedown, peers ---
    async fn create_report(&self, reporter_uid: Option<i64>, target: &str, reason: &str) -> Result<i64>;
    /// 统一风险事件入口：`event_type` 为 report（用户举报）或 risk_warning（风险预警）。
    async fn create_moderation_event(
        &self,
        event_type: &str,
        reporter_uid: Option<i64>,
        target: &str,
        reason: &str,
        snapshot: serde_json::Value,
    ) -> Result<i64>;
    async fn list_reports(&self, status: Option<&str>, limit: usize) -> Result<Vec<ContentReport>>;
    async fn get_report(&self, id: i64) -> Result<Option<ContentReport>>;
    async fn resolve_report(&self, id: i64, status: &str, resolution: &str) -> Result<Option<ContentReport>>;
    async fn remove_blacklist_rule(&self, id: i64) -> Result<bool>;
    async fn set_peer_status(&self, peer_id: i64, status: &str) -> Result<bool>;
    /// 内容可见性开关（indexed / hidden）。
    async fn set_document_status(&self, doc_id: &str, status: &str) -> Result<bool>;
    /// 某主体下所有内容的可见性（随主体索引开关联动）。
    /// 候选文档中处于隐藏状态的 doc_id 集合（搜索时过滤用）。
    async fn hidden_document_ids(&self, doc_ids: &[String]) -> Result<std::collections::HashSet<String>>;
    /// 读取用户展示资料缓存（昵称 / @username）。
    async fn get_user_profiles(&self, tg_user_ids: &[i64]) -> Result<HashMap<i64, TgUserProfile>>;
    /// 写入/更新用户展示资料缓存（Bot 消息、回调、MiniApp 验签时顺手调用）。
    async fn upsert_user_profile(&self, profile: &TgUserProfile) -> Result<()>;

    /// 生命周期档位流转（G/F/E/D）：认领或审核通过 F/G→E，到期 E→D 等。
    async fn set_peer_tier(
        &self,
        peer_id: i64,
        tier: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<bool>;
    /// 新秀扶持期满：所有 E 档且 `tier_since <= cutoff` 的同学自动毕业为 D，返回数量。
    async fn graduate_expired_newcomers(&self, cutoff: DateTime<Utc>) -> Result<usize>;
    async fn set_peer_nsfw(&self, peer_id: i64, is_nsfw: bool) -> Result<bool>;
    /// Manual category override from the console (`None` clears it).
    async fn set_peer_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool>;
    /// Manual resource-type override (`channel` / `group`).
    async fn set_peer_type(&self, peer_id: i64, peer_type: &str) -> Result<bool>;
    /// 收录分类 = 内容分类（hot_categories.id）。
    async fn set_peer_hot_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool>;
    async fn find_peer_by_username(&self, username: &str) -> Result<Option<TgPeer>>;
    /// Per-peer post statistics (cards excluded) for the content-quality score.
    async fn peer_content_stats(&self) -> Result<HashMap<i64, ContentStats>>;
    /// RI-05：按主体汇总 DB 可索引覆盖（status=indexed / hidden）供词法索引对账；只读事实查询。
    /// `peer_ids=None` 表示全部主体，`Some(&[])` 返回空。
    async fn peer_document_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<HashMap<i64, PeerDocumentStats>>;
    /// Earliest `indexed_at` per peer (first time indexed), used by the newcomer ranking.
    async fn peer_first_indexed(&self, peer_ids: &[i64]) -> Result<HashMap<i64, DateTime<Utc>>>;
    /// Stores recomputed content-quality scores; leaves `updated_at` alone (derived data).
    async fn update_peer_quality(&self, updates: &[(i64, f64)]) -> Result<()>;
    /// Posts (not channel/group cards) carrying exactly this text fingerprint, any peer.
    async fn list_documents_by_simhash(&self, simhash: u64) -> Result<Vec<IndexedDocument>>;
    /// Fingerprints of posts found in at least `min_peers` distinct peers (cross-posted text).
    async fn cross_posted_simhashes(&self, min_peers: usize) -> Result<Vec<u64>>;
    /// Peers with exactly this title (at most 20), for spotting one chat under several usernames.
    async fn find_peers_by_title(&self, title: &str) -> Result<Vec<TgPeer>>;
    async fn record_peer_review(&self, review: &PeerReview) -> Result<()>;
    async fn get_peer_review(&self, peer_id: i64) -> Result<Option<PeerReview>>;
    async fn list_peer_document_ids(&self, peer_id: i64) -> Result<Vec<String>>;
    async fn delete_documents(&self, doc_ids: &[String]) -> Result<usize>;
    async fn search_peers_admin(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<PeerAdminView>>;

    // --- Data-driven dimensions (R-15) ---
    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>>;
    /// Insert or update by unique `slug`; returns the stored row.
    async fn upsert_category(&self, category: &Category) -> Result<Category>;
    // --- 热搜管理：内容分类与关键词运营覆盖 ---
    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>>;
    /// Insert or update by unique `slug`.
    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory>;
    /// 按给定 slug 顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize>;
    /// 删除分类（含内置播种的分类）；关联热搜词的 category_id 置空，不留引用。
    async fn delete_hot_category(&self, slug: &str) -> Result<bool>;
    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>>;
    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta>;
    /// 按给定关键词顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize>;

    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>>;
    /// Insert or update by unique `(vertical, key, code)`.
    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet>;
    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>>;
    /// Insert or update by unique `(vertical, facet_key, code)`.
    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter>;

    // --- Keyword targeting (R-20) ---
    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>>;
    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword>;
    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>>;
    async fn bump_keyword_search(&self, title: &str) -> Result<()>;
    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>>;
    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<KeywordTarget>;
    async fn delete_keyword_target(&self, id: i64) -> Result<bool>;

    // --- Discovery links (P3, link-only; harvesting is a separate switch) ---
    /// Upsert a discovered link by `(keyword, source, username)`; true when newly inserted.
    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool>;
    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>>;
    /// Move up to `limit` pending links to `queued` and return them.
    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>>;


    // --- Collector nodes & crawl task lease (P3 agent) ---
    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode>;
    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>>;
    /// Agent claim: moves one queued (or lease-expired) crawl task to processing.
    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>>;
    /// 续约本节点持有的任务租约；任务已不属于该节点（过期被接管/已完成）返回 false。
    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool>;
    /// 租约围栏回写：只有当前持有未过期租约的节点可完成任务；被接管/过期后返回 false。
    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, reason: Option<&str>) -> Result<bool>;

    // --- 任务管理：用户搜索任务台账、交互事件、通用出站任务与群事件去重 ---
    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask>;
    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>>;
    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>>;
    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>>;
    /// 任务中心：按用户（tg_user_id）查最近搜索任务台账。
    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>>;
    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool>;
    async fn complete_search_task(
        &self,
        id: i64,
        status: &str,
        result_count: i32,
        latency_ms: i64,
        message_id: Option<i32>,
        error: &str,
    ) -> Result<bool>;
    /// 任务时间线：读取统一 `traffic_events` 中该任务的记录（只读投影）。
    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>>;
    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64>;
    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64>;

    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob>;
    /// 通知资格链去重预检：同一事件身份是否已入队（最终仍由唯一约束兜底）。
    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool>;
    /// 通知频控：某用户自 `since` 起入队的 notify 任务数（可按模板过滤）。
    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize>;
    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>>;
    /// S-1：`owner` 是租约围栏——只有当前持有该任务租约的 worker 才能结束/重排它。
    /// 租约被接管（`lease_owner` 变成别人）后，旧 owner 的 finish/retry 必须不生效（返回 false）。
    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool>;
    /// S-1：同 `finish_bot_job`，`owner` 用于租约围栏。
    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool>;
    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool>;
    /// C-4（TD-005）：按会话统计 `since` 之后的真实群消息数（`group_events` 里 `msg:*` 事件）。
    ///
    /// 只有接入 Bot 群管的会话才有记录：返回 `HashMap<chat_id, 计数>`，缺键 = 没有记录
    /// （调用方回退旧的 `indexed_documents` 代理值，不把「没接入」当成 0 条消息）。
    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>>;
    // --- Menu orchestration & rankings (P3) ---
    // --- Menu = brand (2026-12-27): menus / menu_revisions / bot_menu_bindings ---
    /// 全部菜单（按 id ASC）。第一条是最早创建的菜单（主菜单兜底）。
    async fn list_menus(&self) -> Result<Vec<Menu>>;
    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>>;
    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    /// 改品牌三字段（品牌名唯一，重名由实现返回 Storage 错误，后台映射 400）。
    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    async fn save_menu_draft(
        &self,
        menu_id: i64,
        draft_doc: &serde_json::Value,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    async fn publish_menu(
        &self,
        menu_id: i64,
        doc: &serde_json::Value,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision>;
    /// 按 version_no DESC。
    async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>>;
    async fn rollback_menu(
        &self,
        menu_id: i64,
        version_no: i32,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision>;
    /// BOT 绑定的菜单 id（`bot_username` 统一 trim + 去 @ + 小写）。
    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>>;
    /// `None` = 删绑定；`Some(menu_id)` = upsert。返回是否写入成功。
    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool>;
    /// 全部绑定 (bot_username, menu_id)，按 bot_username ASC。
    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>>;
    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool>;
    async fn list_system_bots(&self) -> Result<Vec<BotInstance>>;
    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>>;
    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef>;
    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()>;
    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>>;
    // --- 榜单管理：人工条目与手动排序（算法后置写 score/快照） ---
    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>>;
    /// Insert or update by unique `(def_key, target)`.
    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry>;
    /// 按给定 id 顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize>;
    async fn delete_ranking_entry(&self, id: i64) -> Result<bool>;

    // --- 收录审核（admission_reviews）：唯一审核事实源 ---
    /// 按 `chat_id` 唯一写入；重复提交会刷新申请内容。
    async fn upsert_admission_review(&self, review: &AdmissionReview) -> Result<AdmissionReview>;
    async fn get_admission_review(&self, id: i64) -> Result<Option<AdmissionReview>>;
    async fn get_admission_review_by_chat(&self, chat_id: i64) -> Result<Option<AdmissionReview>>;
    async fn list_admission_reviews(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AdmissionReview>>;
    async fn review_admission(
        &self,
        id: i64,
        flow_status: &str,
        tier: &str,
        note: &str,
        reviewed_by: i64,
        human_result: Option<&serde_json::Value>,
    ) -> Result<Option<AdmissionReview>>;
    /// 榜单/搜索/后台用的采集窗口指标（非观察期）。
    async fn peer_window_stats(&self, peer_ids: &[i64], days: i32) -> Result<HashMap<i64, PeerWindowStats>>;
    /// Per-day metrics for the last `days` days (oldest first).
    async fn peer_daily_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, Vec<PeerDayStats>>>;

    /// 管理后台「收录列表」用：按 doc_kind 取已入库内容，`kinds` 为空表示全部。
    async fn list_documents_admin(
        &self,
        kinds: &[DocKind],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<IndexedDocument>>;

    // --- 子 Bot 实例（父子 Bot：同一菜单/引擎/钱包，仅渠道身份独立） ---
    /// 按 bot_username 幂等写入；保留已有 created_at 与 total_queries。
    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance>;
    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>>;
    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>>;
    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>>;
    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool>;
    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool>;
    /// 记录资料巡检结果；漂移时同时设置 revenue_enabled=false。
    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool>;
    /// 近 `days` 天各 BOT 的去重活跃搜索用户数（key 为小写 bot_username）。
    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>>;
    /// 各 BOT 最后一条搜索任务的时间（key 为小写 bot_username）。
    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>>;
    /// 记录 BOT 实际处理了一次更新（最后活跃时间，节流由调用方负责）。
    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool>;
    /// 各 BOT 近 days 天的每日增长（活跃用户 / 搜索任务 / 曝光 / 点击），用于克隆 BOT 抽屉。
    async fn bot_daily_growth(
        &self,
        bot_username: &str,
        days: i32,
    ) -> Result<Vec<BotDailyGrowth>>;
    /// 跨所有渠道的最近搜索任务（用于按 bot_username 归因的每日增长聚合）。
    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>>;
    /// 已订阅日报的用户（user_preferences.digest_subscribed = true）。
    async fn list_digest_subscribers(&self) -> Result<Vec<i64>>;
    /// 统一事件按时间读取（用于按 bot_username 归因的每日增长聚合）。
    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>>;

    // --- Shared index catalog (B01 / P0-1) ---
    /// 写入某节点的索引目录快照（按 node_id + index_name 幂等，多节点共享事实层）。
    async fn upsert_shared_index_catalog(&self, node_id: &str, catalog: &IndexCatalog) -> Result<()>;
    /// 聚合列出某索引所有节点的 published splits（供 SearchPlan 剪枝与 leaf 路由）。
    async fn list_shared_index_splits(&self, index_name: &str) -> Result<Vec<IndexSplit>>;
    /// 读取某节点的共享目录快照（测试 / 审计）。
    async fn get_shared_index_catalog(&self, node_id: &str, index_name: &str) -> Result<Option<IndexCatalog>>;

    // --- Settings, audit trail, analytics ---
    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>>;
    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()>;
    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()>;
    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>>;
    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics>;
    /// 控制中心日序列：返回 `days` 个北京时间自然日的 `ConsoleDailyStat`（含今天，升序，
    /// 缺失日补零）。事实源只有 `search_logs` 与 `wallet_transactions`，只读现算。
    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>>;

    // --- Telemetry ---
    async fn record_search_log(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
    ) -> Result<()>;
    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>>;
    /// 用户维度统一事件投影（读 `traffic_events`，按用户与时间窗口过滤；不新建事件流）。
    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>>;
    /// 批量取文档元数据（用户画像/已看状态回填分类与主体用）。
    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>>;
    /// 显式偏好（城市/领域/内容类型/语言/日报订阅）：可编辑、可清空。
    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>>;
    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference>;
    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()>;
    /// 用户会话游标（换一批/分页去重；后续多节点共享）。
    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>>;
    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession>;
    // --- 统一标注层（Annotation Layer，P0-0） ---
    /// 写入标注：同 (subject_type, subject_id, key) 的旧 active 置 superseded 后插入新 active；返回新写入条数。
    async fn upsert_annotations(&self, annotations: &[crate::annotation::Annotation]) -> Result<usize>;
    /// 列出某主体当前 active 标注（按 key 升序）。
    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<crate::annotation::Annotation>>;
    /// 版本重打后：把某来源（默认规则）不再产出的旧 active 标注置 retired（保留历史）。
    ///
    /// 无默认实现：历史上这里曾是 `Ok(0)` 空操作，导致某个后端「看起来实现了」但
    /// 标注永不 retire。现在要求每个实现显式写出（memory 与 pg_redis 均已实现）。
    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: crate::annotation::AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize>;
    /// 批量列出多个主体的 active 标注（列表 / 徽章投影用；返回非空主体）。
    async fn list_annotations_for_subjects(
        &self,
        subject_type: &str,
        subject_ids: &[String],
    ) -> Result<HashMap<String, Vec<crate::annotation::Annotation>>> {
        let mut out = HashMap::new();
        for id in subject_ids {
            let anns = self.list_annotations(subject_type, id).await?;
            if !anns.is_empty() {
                out.insert(id.clone(), anns);
            }
        }
        Ok(out)
    }
    /// 单个关键词在 `[from, to)` 内的实际搜索次数（关键词排名查价/广告曝光口径）。
    async fn keyword_search_count(
        &self,
        keyword: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64>;
    /// 热搜词统计：search_logs 中 `[from, to)` 内的非空 query_raw 按次数排行。
    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>>;
    /// RI-06 需求侧趋势：按时间窗聚合非空查询的搜索次数与零结果次数（不替代 hot_keywords）。
    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>>;
    /// RI-06 供给侧趋势：按时间窗统计可索引非卡片文档的真实分母与词族命中。
    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts>;
    /// R-25: search log with branch / section / result source / bot profile.
    ///
    /// 无默认实现：历史上这里有一个「只转发 8 参数版」的默认实现，会**静默丢弃**
    /// branch / bot_profile / section / result_source / search_task_id 五个列
    /// （会重演 `retire_annotations_except` 的 `Ok(0)` 教训）。现在要求每个存储后端
    /// 显式实现（memory 与 pg_redis 均已实现）。
    #[allow(clippy::too_many_arguments)]
    async fn record_search_log_ext(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
        branch: &str,
        bot_profile: &str,
        section: &str,
        result_source: &str,
        search_task_id: Option<i64>,
    ) -> Result<()>;
    /// Short-lived token -> query text map backing bot pagination buttons and deep links
    /// (callback_data and start parameters are capped at 64 bytes).
    async fn put_query_token(&self, token: &str, query: &str) -> Result<()>;
    async fn get_query_token(&self, token: &str) -> Result<Option<String>>;
    /// 删除一个短时令牌（`get_query_token` 的反向操作）。
    ///
    /// 无默认实现：交互令牌的「一次性消费」语义完全依赖它，后端漏实现会静默退化为
    /// 「24h 内可无限重放」，因此要求每个存储后端显式声明自己的删除能力。
    async fn delete_query_token(&self, token: &str) -> Result<()>;
    /// Short-lived interaction token payload (MenuDoc actions/region continuation).
    /// Reuses the same shared token storage as search pagination; payload carries
    /// its own expiry and user/chat binding.
    async fn put_interaction_token(&self, token: &str, payload: &str) -> Result<()> {
        self.put_query_token(&format!("mi:{token}"), payload).await
    }
    async fn get_interaction_token(&self, token: &str) -> Result<Option<String>> {
        self.get_query_token(&format!("mi:{token}")).await
    }
    /// 读取并**消费**交互令牌（一次性）：命中即删除，避免同一按钮在 TTL 内被重放。
    ///
    /// 默认实现先取后删；`get` 为空时不写操作，避免无谓的删除往返。
    async fn take_interaction_token(&self, token: &str) -> Result<Option<String>> {
        let key = format!("mi:{token}");
        let value = self.get_query_token(&key).await?;
        if value.is_some() {
            self.delete_query_token(&key).await?;
        }
        Ok(value)
    }
    async fn get_metrics(&self) -> Result<SystemMetrics>;
}
