//! `payments` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl PaymentsStore for PostgresRedisStorage {
    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()> {
        // X-14：写入必须幂等。重试/并发重放同一个 order_id 时，`MemoryStorage::create_payment_order`
        // 是「覆盖」语义（`insert` 同一 key），这里用 `ON CONFLICT (order_id) DO UPDATE` 对齐，
        // 保证两边对「同一 order_id 写两次」都返回 Ok 且最终状态一致。
        sqlx::query(
            r#"INSERT INTO payment_orders
               (order_id, tg_user_id, provider, amount_cents, fiat_currency, fiat_amount,
                token, network, trade_id, payment_url, receive_address, block_transaction_id,
                status, paid_cents, error, raw_create, raw_callback, created_at, expires_at, paid_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)
               ON CONFLICT (order_id) DO UPDATE SET
                 tg_user_id = EXCLUDED.tg_user_id,
                 provider = EXCLUDED.provider,
                 amount_cents = EXCLUDED.amount_cents,
                 fiat_currency = EXCLUDED.fiat_currency,
                 fiat_amount = EXCLUDED.fiat_amount,
                 token = EXCLUDED.token,
                 network = EXCLUDED.network,
                 trade_id = EXCLUDED.trade_id,
                 payment_url = EXCLUDED.payment_url,
                 receive_address = EXCLUDED.receive_address,
                 block_transaction_id = EXCLUDED.block_transaction_id,
                 status = EXCLUDED.status,
                 paid_cents = EXCLUDED.paid_cents,
                 error = EXCLUDED.error,
                 raw_create = EXCLUDED.raw_create,
                 raw_callback = EXCLUDED.raw_callback,
                 created_at = EXCLUDED.created_at,
                 expires_at = EXCLUDED.expires_at,
                 paid_at = EXCLUDED.paid_at"#,
        )
        .bind(&order.order_id)
        .bind(order.tg_user_id)
        .bind(&order.provider)
        .bind(order.amount_cents)
        .bind(&order.fiat_currency)
        .bind(order.fiat_amount)
        .bind(&order.token)
        .bind(&order.network)
        .bind(&order.trade_id)
        .bind(&order.payment_url)
        .bind(&order.receive_address)
        .bind(&order.block_transaction_id)
        .bind(&order.status)
        .bind(order.paid_cents)
        .bind(&order.error)
        .bind(order.raw_create.clone())
        .bind(order.raw_callback.clone())
        .bind(order.created_at)
        .bind(order.expires_at)
        .bind(order.paid_at)
        .execute(&self.pg)
        .await
        .map_err(|e| {
            // migration 0064 的 partial unique index：同一 (tg_user_id, provider, amount_cents)
            // 只允许一个 open 单。并发双击时后到的那一单会撞上 23505；这里不当作存储故障，
            // 而是返回一个可辨识的错误，让 `PaymentService::create_order` 重读既有单。
            if let sqlx::Error::Database(db) = &e {
                if sqlx::error::DatabaseError::code(&**db).as_deref() == Some("23505") {
                    return SousouError::Internal(
                        "payment order conflict: an open order with the same amount already exists"
                            .into(),
                    );
                }
            }
            db_err(e)
        })?;
        Ok(())
    }

    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>> {
        let row = sqlx::query("SELECT * FROM payment_orders WHERE order_id = $1")
            .bind(order_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_payment_order))
    }

    async fn update_payment_order_created(
        &self,
        order_id: &str,
        trade_id: &str,
        payment_url: &str,
        receive_address: Option<&str>,
        actual_amount_usdt: Option<f64>,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
        raw: &serde_json::Value,
    ) -> Result<()> {
        let _ = actual_amount_usdt;
        sqlx::query(
            r#"UPDATE payment_orders SET
                 trade_id = $2, payment_url = $3, receive_address = $4,
                 status = 'pending', raw_create = $5, expires_at = $6
               WHERE order_id = $1"#,
        )
        .bind(order_id)
        .bind(trade_id)
        .bind(payment_url)
        .bind(receive_address)
        .bind(raw.clone())
        .bind(expires_at)
        .execute(&self.pg)
        .await
        .map_err(|e| {
            // X-14：回填 payment_url 让这一行进入「open 集」，会撞上 0064 的 partial unique
            // index —— 并发双击时另一个请求的同额单已经先变成 pending/有链接。这里返回
            // 可辨识的冲突错误，让 `PaymentService::create_order` 重读既有单。
            if let sqlx::Error::Database(db) = &e {
                if sqlx::error::DatabaseError::code(&**db).as_deref() == Some("23505") {
                    return SousouError::Internal(
                        "payment order conflict: an open order with the same amount already exists"
                            .into(),
                    );
                }
            }
            db_err(e)
        })?;
        Ok(())
    }

    async fn settle_payment_order(
        &self,
        order_id: &str,
        trade_id: &str,
        credit_cents: i64,
        block_transaction_id: Option<&str>,
        raw_callback: &str,
    ) -> Result<PaymentOrder> {
        if credit_cents <= 0 {
            return Err(SousouError::Internal("payment credit must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM payment_orders WHERE order_id = $1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(SousouError::NotFound(format!("payment order {order_id}")));
        };
        let mut order = Self::row_to_payment_order(&row);
        if order.status == "paid" {
            tx.rollback().await.map_err(db_err)?;
            return Ok(order);
        }
        if let Some(existing) = &order.trade_id {
            if existing != trade_id {
                return Err(SousouError::Internal("payment trade_id mismatch".into()));
            }
        }
        let tx_id = format!("epusdt:{}", trade_id);
        let fresh = Self::insert_ledger(
            &mut tx,
            &tx_id,
            order.tg_user_id,
            "usdt_deposit",
            BalanceKind::Ad,
            credit_cents,
            &format!("{} recharge {}", order.provider, trade_id),
        )
        .await?;
        if fresh {
            sqlx::query(
                r#"INSERT INTO wallets (tg_user_id, ad_balance_cents, total_recharged_cents)
                   VALUES ($1, $2, $2)
                   ON CONFLICT (tg_user_id) DO UPDATE SET
                     ad_balance_cents = wallets.ad_balance_cents + $2,
                     total_recharged_cents = wallets.total_recharged_cents + $2,
                     updated_at = NOW()"#,
            )
            .bind(order.tg_user_id)
            .bind(credit_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        let raw: serde_json::Value = serde_json::from_str(raw_callback).unwrap_or(serde_json::Value::Null);
        sqlx::query(
            r#"UPDATE payment_orders SET
                 status = 'paid', trade_id = COALESCE(trade_id, $2),
                 paid_cents = $3, block_transaction_id = COALESCE($4::text, block_transaction_id),
                 raw_callback = $5, paid_at = NOW()
               WHERE order_id = $1"#,
        )
        .bind(order_id)
        .bind(trade_id)
        .bind(credit_cents)
        .bind(block_transaction_id)
        .bind(raw)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        order.status = "paid".to_string();
        order.paid_cents = credit_cents;
        order.trade_id = Some(trade_id.to_string());
        if block_transaction_id.is_some() {
            order.block_transaction_id = block_transaction_id.map(str::to_string);
        }
        order.paid_at = Some(Utc::now());
        Ok(order)
    }

    async fn fail_payment_order(&self, order_id: &str, error: &str) -> Result<()> {
        sqlx::query(
            "UPDATE payment_orders SET status = 'failed', error = $2 WHERE order_id = $1 AND status <> 'paid'",
        )
        .bind(order_id)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_payment_orders_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query(
            "SELECT * FROM payment_orders WHERE tg_user_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    async fn find_open_payment_order(&self, tg_user_id: i64, provider: &str) -> Result<Option<PaymentOrder>> {
        let row = sqlx::query(
            r#"SELECT * FROM payment_orders
               WHERE tg_user_id = $1 AND provider = $2
                 AND status IN ('created','pending')
                 AND payment_url IS NOT NULL
                 AND (expires_at IS NULL OR expires_at > NOW())
                 AND created_at > NOW() - INTERVAL '15 minutes'
               ORDER BY created_at DESC LIMIT 1"#,
        )
        .bind(tg_user_id)
        .bind(provider)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_payment_order))
    }

    async fn expire_stale_payment_orders(&self) -> Result<usize> {
        let res = sqlx::query(
            r#"UPDATE payment_orders SET status = 'expired'
               WHERE status IN ('created','pending')
                 AND ((expires_at IS NOT NULL AND expires_at < NOW())
                      OR created_at < NOW() - INTERVAL '15 minutes')"#,
        )
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn mark_payment_order_expired(&self, order_id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE payment_orders SET status = 'expired' WHERE order_id = $1 AND status IN ('created','pending')",
        )
        .bind(order_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_pending_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query(
            "SELECT * FROM payment_orders WHERE status = 'pending' AND trade_id IS NOT NULL ORDER BY created_at ASC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    async fn list_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query("SELECT * FROM payment_orders ORDER BY created_at DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    /// 全量充值订单汇总（不受 limit 截断）：一条聚合 SQL 出四列。
    async fn payment_orders_summary(&self) -> Result<PaymentOrdersSummary> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*)::bigint AS total,
                   COUNT(*) FILTER (WHERE status = 'pending')::bigint AS pending,
                   COUNT(*) FILTER (WHERE status = 'paid')::bigint AS paid,
                   COALESCE(SUM(paid_cents) FILTER (WHERE status = 'paid'), 0)::bigint AS paid_cents
            FROM payment_orders
            "#,
        )
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(PaymentOrdersSummary {
            total: row.get("total"),
            pending: row.get("pending"),
            paid: row.get("paid"),
            paid_cents: row.get("paid_cents"),
        })
    }

    async fn create_withdrawal(
        &self,
        tg_user_id: i64,
        amount_cents: i64,
        chain: &str,
        address: &str,
    ) -> Result<WithdrawalRequest> {
        if amount_cents <= 0 {
            return Err(SousouError::Internal("withdrawal amount must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let wallet = Self::lock_wallet(&mut tx, tg_user_id).await?;
        if wallet.earning_balance_cents < amount_cents {
            return Err(SousouError::InsufficientBalance {
                required: amount_cents,
                available: wallet.earning_balance_cents,
            });
        }
        sqlx::query("UPDATE wallets SET earning_balance_cents = earning_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .bind(amount_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let row = sqlx::query(
            "INSERT INTO withdrawal_requests (tg_user_id, amount_cents, chain, address) VALUES ($1,$2,$3,$4) RETURNING *",
        )
        .bind(tg_user_id)
        .bind(amount_cents)
        .bind(chain)
        .bind(address)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let req = Self::row_to_withdrawal(&row);
        Self::insert_ledger(
            &mut tx,
            &format!("withdraw:{}", req.id),
            tg_user_id,
            "withdraw_request",
            BalanceKind::Earning,
            -amount_cents,
            &format!("withdrawal #{} to {} {}", req.id, chain, address),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(req)
    }

    async fn list_withdrawals(&self, status: Option<&str>, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WithdrawalRequest>> {
        let rows = sqlx::query(
            "SELECT * FROM withdrawal_requests WHERE ($1::text IS NULL OR status = $1) AND ($2::bigint IS NULL OR tg_user_id = $2) \
             ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, created_at DESC, id DESC LIMIT $3",
        )
        .bind(status)
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_withdrawal).collect())
    }

    async fn complete_withdrawal(&self, id: i64, payout_tx_hash: &str) -> Result<WithdrawalRequest> {
        let row = sqlx::query(
            "UPDATE withdrawal_requests SET status = 'paid', payout_tx_hash = $2, processed_at = NOW() \
             WHERE id = $1 AND status = 'pending' RETURNING *",
        )
        .bind(id)
        .bind(payout_tx_hash)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        row.as_ref()
            .map(Self::row_to_withdrawal)
            .ok_or_else(|| SousouError::NotFound(format!("pending withdrawal #{id}")))
    }

    async fn reject_withdrawal(&self, id: i64, reason: &str) -> Result<WithdrawalRequest> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query(
            "UPDATE withdrawal_requests SET status = 'rejected', reject_reason = $2, processed_at = NOW() \
             WHERE id = $1 AND status = 'pending' RETURNING *",
        )
        .bind(id)
        .bind(reason)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(row) = row else {
            return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
        };
        let req = Self::row_to_withdrawal(&row);
        Self::lock_wallet(&mut tx, req.tg_user_id).await?;
        sqlx::query("UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1")
            .bind(req.tg_user_id)
            .bind(req.amount_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        Self::insert_ledger(
            &mut tx,
            &format!("withdraw_refund:{id}"),
            req.tg_user_id,
            "withdraw_refund",
            BalanceKind::Earning,
            req.amount_cents,
            &format!("withdrawal #{id} rejected: {reason}"),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(req)
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

impl PostgresRedisStorage {
    fn row_to_withdrawal(r: &sqlx::postgres::PgRow) -> WithdrawalRequest {
        WithdrawalRequest {
            id: r.get("id"),
            tg_user_id: r.get("tg_user_id"),
            amount_cents: r.get("amount_cents"),
            chain: r.get("chain"),
            address: r.get("address"),
            status: r.get("status"),
            payout_tx_hash: r.get("payout_tx_hash"),
            reject_reason: r.get("reject_reason"),
            created_at: r.get("created_at"),
            processed_at: r.get("processed_at"),
        }
    }

    fn row_to_payment_order(r: &sqlx::postgres::PgRow) -> PaymentOrder {
        PaymentOrder {
            order_id: r.get("order_id"),
            tg_user_id: r.get("tg_user_id"),
            provider: r.get("provider"),
            amount_cents: r.get("amount_cents"),
            fiat_currency: r.get("fiat_currency"),
            fiat_amount: r.get("fiat_amount"),
            token: r.get("token"),
            network: r.get("network"),
            trade_id: r.get("trade_id"),
            payment_url: r.get("payment_url"),
            receive_address: r.get("receive_address"),
            block_transaction_id: r.get("block_transaction_id"),
            status: r.get("status"),
            paid_cents: r.get("paid_cents"),
            error: r.get("error"),
            raw_create: r.get("raw_create"),
            raw_callback: r.get("raw_callback"),
            created_at: r.get("created_at"),
            expires_at: r.get("expires_at"),
            paid_at: r.get("paid_at"),
        }
    }

}
