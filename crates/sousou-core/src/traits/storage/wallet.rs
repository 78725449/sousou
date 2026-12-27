//! `wallet` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + WalletStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait WalletStore: Send + Sync {
    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount>;
    async fn credit_ad_wallet(&self, tg_user_id: i64, cents: i64, tx_id: &str, memo: &str) -> Result<WalletAccount>;
    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount>;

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
    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>>;
    async fn finance_summary(&self) -> Result<FinanceSummary>;
}
