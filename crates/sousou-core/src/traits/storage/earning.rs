//! `earning` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + EarningStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait EarningStore: Send + Sync {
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
}
