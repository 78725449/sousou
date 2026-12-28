//! `earning` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl EarningStore for PostgresRedisStorage {
    async fn get_referral(&self, invitee_uid: i64) -> Result<Option<Referral>> {
        let row = sqlx::query(
            "SELECT invitee_uid, inviter_uid, grand_uid, source_bot_username, created_at FROM referrals WHERE invitee_uid = $1",
        )
        .bind(invitee_uid)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| Referral {
            invitee_uid: r.get("invitee_uid"),
            inviter_uid: r.get("inviter_uid"),
            grand_uid: r.get("grand_uid"),
            source_bot_username: r.get("source_bot_username"),
            created_at: r.get("created_at"),
        }))
    }

    async fn bind_referral(&self, referral: &Referral) -> Result<bool> {
        let res = sqlx::query(
            "INSERT INTO referrals (invitee_uid, inviter_uid, grand_uid, source_bot_username, created_at) \
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (invitee_uid) DO NOTHING",
        )
        .bind(referral.invitee_uid)
        .bind(referral.inviter_uid)
        .bind(referral.grand_uid)
        .bind(&referral.source_bot_username)
        .bind(referral.created_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn user_has_search_activity(&self, tg_user_id: i64) -> Result<bool> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM search_tasks WHERE tg_user_id = $1 LIMIT 1)",
        )
        .bind(tg_user_id)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(exists)
    }

    async fn count_earning_events(&self, beneficiary_uid: i64, tx_kind: &str, source_ref: &str) -> Result<i64> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM wallet_transactions \
             WHERE tg_user_id = $1 AND tx_kind = $2 AND source_ref = $3 AND balance_kind = 'earning' AND amount_cents > 0",
        )
        .bind(beneficiary_uid)
        .bind(tx_kind)
        .bind(source_ref)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(n)
    }

    async fn credit_earning(&self, req: &EarningCreditRequest) -> Result<EarningCreditOutcome> {
        if req.amount_cents <= 0 {
            return Err(SousouError::Internal("earning amount must be positive".into()));
        }
        if req.beneficiary_uid <= 0 {
            return Err(SousouError::Internal("earning beneficiary must be positive".into()));
        }
        if req.tx_id.trim().is_empty() {
            return Err(SousouError::Internal("earning tx_id must not be empty".into()));
        }
        if !is_earning_tx_kind(&req.tx_kind) {
            return Err(SousouError::Internal(format!("unsupported earning tx_kind: {}", req.tx_kind)));
        }
        let has_caps = req.user_daily_cap_cents.is_some()
            || req.user_lifetime_cap_cents.is_some()
            || req.global_daily_cap_cents.is_some();
        if has_caps && req.earning_day.is_none() {
            return Err(SousouError::Internal("earning caps require earning_day".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        if req.global_daily_cap_cents.is_some() {
            let key = format!(
                "earning:{}:{}",
                req.tx_kind,
                req.earning_day.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
            );
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1)::bigint)")
                .bind(&key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        let _wallet = Self::lock_wallet(&mut tx, req.beneficiary_uid).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM wallet_transactions WHERE tx_id = $1)",
        )
        .bind(&req.tx_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        if exists {
            tx.rollback().await.map_err(db_err)?;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        if let Some(cap) = req.user_daily_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tg_user_id = $1 AND tx_kind = $2 AND balance_kind = 'earning' \
                   AND amount_cents > 0 AND earning_day = $3::date",
            )
            .bind(req.beneficiary_uid)
            .bind(&req.tx_kind)
            .bind(req.earning_day.unwrap())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        if let Some(cap) = req.user_lifetime_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tg_user_id = $1 AND tx_kind = $2 AND balance_kind = 'earning' AND amount_cents > 0",
            )
            .bind(req.beneficiary_uid)
            .bind(&req.tx_kind)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        if let Some(cap) = req.global_daily_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tx_kind = $1 AND balance_kind = 'earning' AND amount_cents > 0 \
                   AND earning_day = $2::date",
            )
            .bind(&req.tx_kind)
            .bind(req.earning_day.unwrap())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        let fresh = Self::insert_ledger_src(
            &mut tx,
            &crate::LedgerSrcRow {
                tx_id: &req.tx_id,
                tg_user_id: req.beneficiary_uid,
                tx_kind: &req.tx_kind,
                balance: BalanceKind::Earning,
                amount_cents: req.amount_cents,
                memo: &req.memo,
                source_ref: &req.source_ref,
                earning_day: req.earning_day,
            },
        )
        .await?;
        if !fresh {
            tx.rollback().await.map_err(db_err)?;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        sqlx::query(
            "UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, \
             total_earned_cents = total_earned_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
        )
        .bind(req.beneficiary_uid)
        .bind(req.amount_cents)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(EarningCreditOutcome::Credited)
    }

    async fn sum_earning_by_kind(&self, beneficiary_uid: i64) -> Result<HashMap<String, i64>> {
        let rows = sqlx::query(
            "SELECT tx_kind, COALESCE(SUM(amount_cents), 0)::bigint AS total FROM wallet_transactions \
             WHERE tg_user_id = $1 AND balance_kind = 'earning' GROUP BY tx_kind",
        )
        .bind(beneficiary_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(|r| (r.get("tx_kind"), r.get("total"))).collect())
    }

    async fn list_pending_invite_rewards(&self, valid_within_days: i64) -> Result<Vec<InviteRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT r.invitee_uid, r.inviter_uid AS beneficiary_uid, 1 AS level \
             FROM referrals r \
             WHERE r.inviter_uid > 0 AND r.inviter_uid <> r.invitee_uid \
               AND EXISTS (SELECT 1 FROM search_tasks t WHERE t.tg_user_id = r.invitee_uid \
                           AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
                           AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
                           AND t.created_at >= r.created_at \
                           AND t.created_at <= r.created_at + make_interval(days => $1::int)) \
               AND NOT EXISTS (SELECT 1 FROM wallet_transactions w \
                               WHERE w.tx_id = 'invite:l1:' || r.inviter_uid::text || ':' || r.invitee_uid::text) \
             UNION ALL \
             SELECT r.invitee_uid, r.grand_uid AS beneficiary_uid, 2 AS level \
             FROM referrals r \
             WHERE r.grand_uid IS NOT NULL AND r.grand_uid > 0 \
               AND r.grand_uid <> r.invitee_uid AND r.grand_uid <> r.inviter_uid \
               AND EXISTS (SELECT 1 FROM search_tasks t WHERE t.tg_user_id = r.invitee_uid \
                           AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
                           AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
                           AND t.created_at >= r.created_at \
                           AND t.created_at <= r.created_at + make_interval(days => $1::int)) \
               AND NOT EXISTS (SELECT 1 FROM wallet_transactions w \
                               WHERE w.tx_id = 'invite:l2:' || r.grand_uid::text || ':' || r.invitee_uid::text) \
             ORDER BY 3, 2, 1",
        )
        .bind(valid_within_days.clamp(1, 90) as i32)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| InviteRewardCandidate {
                invitee_uid: r.get("invitee_uid"),
                beneficiary_uid: r.get("beneficiary_uid"),
                level: r.get("level"),
            })
            .collect())
    }

    async fn list_search_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<SearchRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT r.invitee_uid, r.inviter_uid, r.grand_uid, COUNT(t.id)::bigint AS valid_searches \
             FROM referrals r \
             JOIN search_tasks t ON t.tg_user_id = r.invitee_uid \
             WHERE t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
               AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
               AND t.created_at >= r.created_at AND t.created_at >= $1 AND t.created_at < $2 \
             GROUP BY r.invitee_uid, r.inviter_uid, r.grand_uid \
             HAVING COUNT(t.id) > 0",
        )
        .bind(start)
        .bind(end)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| SearchRewardCandidate {
                invitee_uid: r.get("invitee_uid"),
                inviter_uid: r.get("inviter_uid"),
                grand_uid: r.get("grand_uid"),
                valid_searches: r.get("valid_searches"),
            })
            .collect())
    }

    async fn list_group_uv_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<GroupUvRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT g.chat_id AS group_id, g.owner_tg_uid, COUNT(DISTINCT t.tg_user_id)::bigint AS unique_searchers \
             FROM group_settings g \
             JOIN search_tasks t ON t.source_group_id = g.chat_id \
             WHERE g.owner_tg_uid > 0 \
               AND t.entry_kind = 'own_search_group' \
               AND t.tg_user_id IS NOT NULL AND t.tg_user_id > 0 AND t.tg_user_id <> g.owner_tg_uid \
               AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
               AND t.created_at >= $1 AND t.created_at < $2 \
             GROUP BY g.chat_id, g.owner_tg_uid",
        )
        .bind(start)
        .bind(end)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| GroupUvRewardCandidate {
                group_id: r.get("group_id"),
                owner_tg_uid: r.get("owner_tg_uid"),
                unique_searchers: r.get("unique_searchers"),
            })
            .collect())
    }

}
