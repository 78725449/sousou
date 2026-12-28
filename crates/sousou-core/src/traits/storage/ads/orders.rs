//! `ads::orders` 域存储端口（`AdsOrdersStore`）（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + AdsOrdersStore + ...`。

use super::super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait AdsOrdersStore: Send + Sync {
    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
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
}
