//! `ads::slots` 域存储端口（`AdsSlotsStore`）（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + AdsSlotsStore + ...`。

use super::super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait AdsSlotsStore: Send + Sync {
    // --- Commercial Ads & Unified Wallets ---
    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>>;
    async fn create_ad_campaign(&self, ad: AdCampaign) -> Result<i64>;

    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>>;
    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>>;
    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot>;
    /// 有订单历史的广告位不可删除（返回 false），只能停用。
    async fn delete_ad_slot(&self, id: i64) -> Result<bool>;
    /// 通用广告库存提醒订阅（唯一键：owner_tg_uid + inventory_key）。
    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()>;
    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>>;
    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64>;
    /// 频道/群组广告分成候选（已激活订单 + 目标群主 + 分成比例）。
    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>>;
    /// Bills one impression at the campaign's CPM bid with millicent precision
    /// (`bid_cpm_cents` per 1000 impressions == `bid_cpm_cents` millicents each).
    /// Wallet-billed campaigns debit the owner's ad balance atomically; the daily
    /// spend counter rolls over at UTC midnight. Campaigns whose owner cannot pay
    /// stop being returned by `list_active_ads`.
    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()>;
    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>>;
}
