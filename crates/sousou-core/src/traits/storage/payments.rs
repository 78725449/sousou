//! `payments` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + PaymentsStore + ...`。

use super::super::*;
use async_trait::async_trait;

/// `update_payment_order_created` 的回填字段（§5.3 T4：7 参收成 1 个 request）。
pub struct PaymentOrderCreation<'a> {
    pub order_id: &'a str,
    pub trade_id: &'a str,
    pub payment_url: &'a str,
    pub receive_address: Option<&'a str>,
    pub actual_amount_usdt: Option<f64>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    pub raw: &'a serde_json::Value,
}

#[async_trait]
pub trait PaymentsStore: Send + Sync {
    // --- Payment orders (provider-agnostic recharge) ---
    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()>;
    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>>;
    async fn update_payment_order_created(&self, created: &PaymentOrderCreation<'_>) -> Result<()>;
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
}
