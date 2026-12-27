//! `wallet` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl WalletStore for MemoryStorage {
    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount> {
        Ok(self
            .wallets
            .get(&tg_user_id)
            .map(|w| w.clone())
            .unwrap_or(WalletAccount {
                tg_user_id,
                ..Default::default()
            }))
    }

    async fn credit_ad_wallet(
        &self,
        tg_user_id: i64,
        cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("deposit amount must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        if self.push_ledger(tx_id, tg_user_id, "usdt_deposit", BalanceKind::Ad, cents, memo) {
            let mut w = self.wallet_mut(tg_user_id);
            w.ad_balance_cents += cents;
            w.total_recharged_cents += cents;
        }
        Ok(self.wallet_mut(tg_user_id).clone())
    }

    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("swap amount must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        let updated = {
            let mut w = self.wallet_mut(tg_user_id);
            if w.earning_balance_cents < cents {
                return Err(SousouError::InsufficientBalance {
                    required: cents,
                    available: w.earning_balance_cents,
                });
            }
            w.earning_balance_cents -= cents;
            w.ad_balance_cents += cents;
            w.clone()
        };
        let swap_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.push_ledger(&format!("swap:{swap_id}:out"), tg_user_id, "earning_to_ad_swap", BalanceKind::Earning, -cents, "1:1 swap to ad balance");
        self.push_ledger(&format!("swap:{swap_id}:in"), tg_user_id, "earning_to_ad_swap", BalanceKind::Ad, cents, "1:1 swap from earnings");
        Ok(updated)
    }

    async fn adjust_wallet(
        &self,
        tg_user_id: i64,
        balance: BalanceKind,
        delta_cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if delta_cents == 0 {
            return Err(SousouError::Internal("adjustment amount must be non-zero".into()));
        }
        let _guard = self.money_lock.lock();
        if self.seen_txs.contains_key(tx_id) {
            return Ok(self.wallet_mut(tg_user_id).clone());
        }
        {
            let mut w = self.wallet_mut(tg_user_id);
            let available = match balance {
                BalanceKind::Ad => w.ad_balance_cents,
                BalanceKind::Earning => w.earning_balance_cents,
            };
            if available + delta_cents < 0 {
                return Err(SousouError::InsufficientBalance {
                    required: -delta_cents,
                    available,
                });
            }
            match balance {
                BalanceKind::Ad => {
                    w.ad_balance_cents += delta_cents;
                    w.total_recharged_cents += delta_cents.max(0);
                }
                BalanceKind::Earning => w.earning_balance_cents += delta_cents,
            }
        }
        let kind = if delta_cents > 0 { "admin_credit" } else { "admin_debit" };
        self.push_ledger(tx_id, tg_user_id, kind, balance, delta_cents, memo);
        Ok(self.wallet_mut(tg_user_id).clone())
    }

    async fn list_wallets(&self, limit: usize) -> Result<Vec<WalletAccount>> {
        let mut all: Vec<WalletAccount> = self.wallets.iter().map(|w| w.clone()).collect();
        all.sort_by_key(|w| std::cmp::Reverse(w.ad_balance_cents + w.earning_balance_cents));
        all.truncate(limit);
        Ok(all)
    }

    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>> {
        Ok(self
            .ledger
            .read()
            .iter()
            .rev()
            .filter(|t| tg_user_id.map(|u| t.tg_user_id == u).unwrap_or(true))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn finance_summary(&self) -> Result<FinanceSummary> {
        let today = Self::today();
        let mut out = FinanceSummary::default();
        for w in self.wallets.iter() {
            out.total_ad_balance_cents += w.ad_balance_cents;
            out.total_earning_balance_cents += w.earning_balance_cents;
            out.total_recharged_cents += w.total_recharged_cents;
        }
        out.ad_spend_today_cents = self
            .ledger
            .read()
            .iter()
            // `today` 已是北京自然日，时间戳要按同一时区归日后再比。
            .filter(|t| t.tx_kind == "ad_spend" && beijing_day(t.created_at) == today)
            .map(|t| -t.amount_cents)
            .sum();
        for w in self.withdrawals.read().iter().filter(|w| w.status == "pending") {
            out.pending_withdrawals += 1;
            out.pending_withdrawal_cents += w.amount_cents;
        }
        out.pending_ad_reviews = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_PENDING_REVIEW)
            .count() as i64;
        out.pending_ad_dispatch = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_DISPATCHING)
            .count() as i64;
        out.ad_delivery_issues = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_DELIVERY_ISSUE)
            .count() as i64;
        out.open_reports = self.reports.read().iter().filter(|r| r.status == "open").count() as i64;
        out.pending_peer_reviews = self
            .admission_reviews
            .read()
            .iter()
            .filter(|r| matches!(r.flow_status.as_str(), "pending_review" | "pending_rating"))
            .count() as i64;
        Ok(out)
    }

}
