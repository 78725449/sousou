//! `ads::fulfill` 域存储端口（`AdsFulfillStore`）（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + AdsFulfillStore + ...`。

use super::super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait AdsFulfillStore: Send + Sync {
    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
    /// 审核：驳回退款；通过后搜索广告自动生成投放影子，外部广告进入待投放。
    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>>;
    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>>;
    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>>;
    /// 未投放前退款（幂等）；激活后的订单不在此接口退款。
    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>>;
    /// 到期收尾：active 且 ends_at<=now 的订单转 completed，并停用对应投放影子。
    async fn expire_ad_orders(&self, now: chrono::DateTime<chrono::Utc>) -> Result<u64>;

    // --- Admin console: ad review ---
    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>>;
    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>>;
    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>>;
    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>>;
}
