//! 存储与搜索端口契约（Embedder / CandidateSnapshot / RemoteLeafClient / StorageRepository 等）。

pub(crate) use crate::error::Result;
pub(crate) use crate::ads::{AdOrder, AdOrderDraft, AdRevenueCandidate, AdSlot, KeywordTrafficSnapshot};
pub(crate) use crate::traffic::{TrafficEvent, TrafficToken};
pub(crate) use crate::earning::{
    EarningCreditOutcome, EarningCreditRequest, GroupUvRewardCandidate, InviteRewardCandidate, Referral,
    SearchRewardCandidate,
};
pub(crate) use crate::models::*;
pub(crate) use crate::menu::{Menu, MenuRevision};
pub(crate) use crate::incremental_sync::CrawlSyncChange;
pub(crate) use crate::annotation::DocumentProjection;
pub(crate) use crate::index_contract::{IndexCatalog, IndexSplit, PublishReceipt};
pub(crate) use crate::index_stats::PeerDocumentStats;
pub(crate) use crate::user::{UserPreference, UserSession};
pub(crate) use crate::trend::{ContentTermCounts, ContentTermGroupQuery, SearchTermCount};
pub(crate) use async_trait::async_trait;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use chrono::{DateTime, Utc};
pub(crate) use std::collections::HashMap;
pub(crate) use std::sync::Arc;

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

mod storage;

pub use storage::*;

/// 存储端口（组合 trait）：由各域子 trait 组合而成。
///
/// 2026-12-27 按域拆分：每个域一个子 trait（`traits/storage/<域>.rs`），
/// 这里只做组合 + blanket impl —— 所以 `dyn StorageRepository` 仍然可用，
/// 且任意 `impl 子trait... for X` 自动得到 `StorageRepository`。
pub trait StorageRepository:
    Send
    + Sync
    + AdmissionStore
    + AdsFulfillStore
    + AdsOrdersStore
    + AdsSlotsStore
    + AnnotationsStore
    + BotsStore
    + CatalogStore
    + CrawlStore
    + EarningStore
    + HotStore
    + MenuStore
    + CommandFlowStore
    + ModerationStore
    + OpsStore
    + PaymentsStore
    + PeersStore
    + SafetyStore
    + SettingsStore
    + TasksStore
    + TrafficStore
    + UsersStore
    + WalletStore
{
    /// A-7：把 `&dyn StorageRepository` 还原成 `Arc<dyn StorageRepository>`（供需要持有/注入
    /// Arc 的适配器使用，例如 crawler 的 `with_health`、MTProto 池）。默认不可还原。
    fn as_arc(&self) -> Option<Arc<dyn StorageRepository>> {
        None
    }
}

impl<T> StorageRepository for T where
    T: Send + Sync
        + AdmissionStore
        + AdsFulfillStore
        + AdsOrdersStore
        + AdsSlotsStore
        + AnnotationsStore
        + BotsStore
        + CatalogStore
        + CrawlStore
        + EarningStore
        + HotStore
        + MenuStore
        + CommandFlowStore
        + ModerationStore
        + OpsStore
        + PaymentsStore
        + PeersStore
        + SafetyStore
        + SettingsStore
        + TasksStore
        + TrafficStore
        + UsersStore
        + WalletStore
        + ?Sized,
{
}
