//! `wallet` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl WalletStore for PostgresRedisStorage {
    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount> {
        let row = sqlx::query("SELECT * FROM wallets WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row
            .map(|r| WalletAccount {
                tg_user_id: r.get("tg_user_id"),
                ad_balance_cents: r.get("ad_balance_cents"),
                earning_balance_cents: r.get("earning_balance_cents"),
                total_recharged_cents: r.get("total_recharged_cents"),
                total_earned_cents: r.get("total_earned_cents"),
            })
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
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let fresh = Self::insert_ledger(&mut tx, tx_id, tg_user_id, "usdt_deposit", BalanceKind::Ad, cents, memo).await?;
        if fresh {
            sqlx::query(
                r#"
                INSERT INTO wallets (tg_user_id, ad_balance_cents, total_recharged_cents)
                VALUES ($1, $2, $2)
                ON CONFLICT (tg_user_id) DO UPDATE SET
                    ad_balance_cents = wallets.ad_balance_cents + $2,
                    total_recharged_cents = wallets.total_recharged_cents + $2,
                    updated_at = NOW()
                "#,
            )
            .bind(tg_user_id)
            .bind(cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
    }

    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("swap amount must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let current = Self::lock_wallet(&mut tx, tg_user_id).await?;
        if current.earning_balance_cents < cents {
            return Err(SousouError::InsufficientBalance {
                required: cents,
                available: current.earning_balance_cents,
            });
        }
        sqlx::query(
            "UPDATE wallets SET earning_balance_cents = earning_balance_cents - $2, ad_balance_cents = ad_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
        )
        .bind(tg_user_id)
        .bind(cents)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let swap_id = uuid::Uuid::new_v4();
        Self::insert_ledger(&mut tx, &format!("swap:{swap_id}:out"), tg_user_id, "earning_to_ad_swap", BalanceKind::Earning, -cents, "1:1 swap to ad balance").await?;
        Self::insert_ledger(&mut tx, &format!("swap:{swap_id}:in"), tg_user_id, "earning_to_ad_swap", BalanceKind::Ad, cents, "1:1 swap from earnings").await?;
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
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
        let kind = if delta_cents > 0 { "admin_credit" } else { "admin_debit" };
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let current = Self::lock_wallet(&mut tx, tg_user_id).await?;
        // M-12：先校验余额再写 ledger（以前先 insert_ledger 再校验，被拒时靠事务回滚
        // 抹掉 ledger 行；提前校验让「余额不足」不会先占住 tx_id 再回滚）。
        let available = match balance {
            BalanceKind::Ad => current.ad_balance_cents,
            BalanceKind::Earning => current.earning_balance_cents,
        };
        if available + delta_cents < 0 {
            tx.rollback().await.map_err(db_err).ok();
            return Err(SousouError::InsufficientBalance {
                required: -delta_cents,
                available,
            });
        }
        if !Self::insert_ledger(&mut tx, tx_id, tg_user_id, kind, balance, delta_cents, memo).await? {
            // Replayed request id: already applied once.
            tx.rollback().await.map_err(db_err)?;
            return self.get_wallet(tg_user_id).await;
        }
        let sql = match balance {
            // A manual ad credit is an offline top-up, so it counts as recharge.
            BalanceKind::Ad => {
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents + $2, \
                 total_recharged_cents = total_recharged_cents + GREATEST($2, 0), updated_at = NOW() WHERE tg_user_id = $1"
            }
            BalanceKind::Earning => {
                "UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1"
            }
        };
        sqlx::query(sql)
            .bind(tg_user_id)
            .bind(delta_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
    }

    async fn list_wallets(&self, limit: usize) -> Result<Vec<WalletAccount>> {
        let rows = sqlx::query(
            "SELECT * FROM wallets ORDER BY (ad_balance_cents + earning_balance_cents) DESC, updated_at DESC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_wallet).collect())
    }

    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>> {
        let rows = sqlx::query(
            "SELECT tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo, source_ref, earning_day, created_at FROM wallet_transactions \
             WHERE ($1::bigint IS NULL OR tg_user_id = $1) ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| WalletTransaction {
                tx_id: r.get("tx_id"),
                tg_user_id: r.get("tg_user_id"),
                tx_kind: r.get("tx_kind"),
                amount_cents: r.get("amount_cents"),
                balance_kind: r.get("balance_kind"),
                memo: r.get("memo"),
                source_ref: r.get("source_ref"),
                earning_day: r.get("earning_day"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    async fn finance_summary(&self) -> Result<FinanceSummary> {
        let row = sqlx::query(
            r#"
            SELECT
                (SELECT COALESCE(SUM(ad_balance_cents), 0)::bigint FROM wallets) AS ad_bal,
                (SELECT COALESCE(SUM(earning_balance_cents), 0)::bigint FROM wallets) AS earn_bal,
                (SELECT COALESCE(SUM(total_recharged_cents), 0)::bigint FROM wallets) AS recharged,
                (SELECT COALESCE(SUM(-amount_cents), 0)::bigint FROM wallet_transactions
                    WHERE tx_kind = 'ad_spend' AND created_at >= (NOW() AT TIME ZONE 'Asia/Shanghai')::date) AS spend_today,
                (SELECT COUNT(*) FROM withdrawal_requests WHERE status = 'pending') AS wd_count,
                (SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM withdrawal_requests WHERE status = 'pending') AS wd_cents,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'pending_review') AS ads_pending,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'dispatching') AS ads_dispatching,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'delivery_issue') AS ads_delivery_issues,
                (SELECT COUNT(*) FROM content_reports WHERE status = 'open') AS reports_open,
                (SELECT COUNT(*) FROM admission_reviews WHERE flow_status IN ('pending_review','pending_rating')) AS peers_pending
            "#,
        )
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(FinanceSummary {
            total_ad_balance_cents: row.get("ad_bal"),
            total_earning_balance_cents: row.get("earn_bal"),
            total_recharged_cents: row.get("recharged"),
            ad_spend_today_cents: row.get("spend_today"),
            pending_withdrawals: row.get("wd_count"),
            pending_withdrawal_cents: row.get("wd_cents"),
            pending_ad_reviews: row.get("ads_pending"),
            pending_ad_dispatch: row.get("ads_dispatching"),
            ad_delivery_issues: row.get("ads_delivery_issues"),
            open_reports: row.get("reports_open"),
            pending_peer_reviews: row.get("peers_pending"),
        })
    }

}
