//! `payments` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl PaymentsStore for MemoryStorage {
    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()> {
        // X-14：同一 order_id 重复写入是「覆盖」语义（PG 侧用 `ON CONFLICT (order_id) DO UPDATE`
        // 对齐）。`DashMap::insert` 天然幂等，重试/重放都返回 Ok。
        //
        // 注意：memory 后端**不**模拟 migration 0064 的 partial unique index
        // `(tg_user_id, provider, amount_cents) WHERE status IN ('created','pending')
        //  AND payment_url IS NOT NULL`。那条并发防线是 PostgreSQL 侧独有的（内存后端没有
        // 唯一约束/事务层可以拒绝写入）；而 `PaymentService::create_order` 里的「重读既有
        // open 单」分支在内存后端下永远走不到 —— 这也是期望的行为：内存后端下
        // `find_open_payment_order` 的先后顺序由 DashMap 的锁保证，同一 amount 的两次并发
        // 下单仍可能各建一单，但那只影响 tests/demo，不影响生产（生产走 PG）。
        self.payment_orders.insert(order.order_id.clone(), order.clone());
        Ok(())
    }

    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>> {
        Ok(self.payment_orders.get(order_id).map(|o| o.clone()))
    }

    async fn update_payment_order_created(
        &self,
        order_id: &str,
        trade_id: &str,
        payment_url: &str,
        receive_address: Option<&str>,
        actual_amount_usdt: Option<f64>,
        expires_at: Option<DateTime<Utc>>,
        raw: &serde_json::Value,
    ) -> Result<()> {
        let _ = actual_amount_usdt;
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            order.trade_id = Some(trade_id.to_string());
            order.payment_url = Some(payment_url.to_string());
            order.receive_address = receive_address.map(str::to_string);
            order.status = "pending".to_string();
            order.raw_create = Some(raw.clone());
            order.expires_at = expires_at;
        }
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
        let _guard = self.money_lock.lock();
        let mut order = self
            .payment_orders
            .get(order_id)
            .map(|o| o.clone())
            .ok_or_else(|| SousouError::NotFound(format!("payment order {order_id}")))?;
        if order.status == "paid" {
            return Ok(order);
        }
        if let Some(existing) = &order.trade_id {
            if existing != trade_id {
                return Err(SousouError::Internal("payment trade_id mismatch".into()));
            }
        }
        let tx_id = format!("epusdt:{}", trade_id);
        // X-15：用 push_ledger 的「首次插入才为 true」语义（对应 PG insert_ledger 的 fresh），
        // 只有真的新记一笔账才加余额 —— 以前先手动插 seen_txs 再 bump_ledger（合并语义），
        // 同一 trade_id 二次结算会把余额加两遍而账本行被合并成一笔（金额掩盖重复）。
        if self.push_ledger(
            &tx_id,
            order.tg_user_id,
            "usdt_deposit",
            BalanceKind::Ad,
            credit_cents,
            &format!("{} recharge {}", order.provider, trade_id),
        ) {
            let mut wallet = self.wallet_mut(order.tg_user_id);
            wallet.ad_balance_cents += credit_cents;
            wallet.total_recharged_cents += credit_cents;
        }
        order.status = "paid".to_string();
        order.trade_id = Some(trade_id.to_string());
        order.paid_cents = credit_cents;
        if let Some(block) = block_transaction_id {
            order.block_transaction_id = Some(block.to_string());
        }
        order.raw_callback = serde_json::from_str(raw_callback).ok();
        order.paid_at = Some(Utc::now());
        self.payment_orders.insert(order_id.to_string(), order.clone());
        Ok(order)
    }

    async fn fail_payment_order(&self, order_id: &str, error: &str) -> Result<()> {
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            if order.status != "paid" {
                order.status = "failed".to_string();
                order.error = Some(error.to_string());
            }
        }
        Ok(())
    }

    async fn list_payment_orders_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self
            .payment_orders
            .iter()
            .filter(|o| o.tg_user_id == tg_user_id)
            .map(|o| o.clone())
            .collect();
        orders.sort_by_key(|o| std::cmp::Reverse(o.created_at));
        orders.truncate(limit);
        Ok(orders)
    }

    async fn find_open_payment_order(&self, tg_user_id: i64, provider: &str) -> Result<Option<PaymentOrder>> {
        let now = Utc::now();
        let mut best: Option<PaymentOrder> = None;
        for order in self.payment_orders.iter() {
            let o = order.value();
            let open = o.tg_user_id == tg_user_id
                && o.provider == provider
                && (o.status == "created" || o.status == "pending")
                && o.payment_url.is_some()
                && o.expires_at.map(|t| t > now).unwrap_or(true)
                && o.created_at > now - Duration::minutes(15);
            if open && best.as_ref().map(|b| o.created_at > b.created_at).unwrap_or(true) {
                best = Some(o.clone());
            }
        }
        Ok(best)
    }

    async fn expire_stale_payment_orders(&self) -> Result<usize> {
        let now = Utc::now();
        let mut expired = 0usize;
        for mut entry in self.payment_orders.iter_mut() {
            let o = entry.value_mut();
            if o.status != "created" && o.status != "pending" {
                continue;
            }
            let past_deadline = o.expires_at.map(|t| t < now).unwrap_or(false);
            let too_old = o.created_at < now - Duration::minutes(15);
            if past_deadline || too_old {
                o.status = "expired".to_string();
                expired += 1;
            }
        }
        Ok(expired)
    }

    async fn mark_payment_order_expired(&self, order_id: &str) -> Result<()> {
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            if order.status == "created" || order.status == "pending" {
                order.status = "expired".to_string();
            }
        }
        Ok(())
    }

    async fn list_pending_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self
            .payment_orders
            .iter()
            .filter(|o| o.status == "pending" && o.trade_id.is_some())
            .map(|o| o.clone())
            .collect();
        orders.sort_by_key(|o| o.created_at);
        orders.truncate(limit);
        Ok(orders)
    }

    async fn list_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self.payment_orders.iter().map(|o| o.clone()).collect();
        orders.sort_by_key(|o| std::cmp::Reverse(o.created_at));
        orders.truncate(limit);
        Ok(orders)
    }

    /// 全量充值订单汇总（不受 limit 截断）：订单数 / 待支付 / 已支付 / 已支付实收合计。
    async fn payment_orders_summary(&self) -> Result<PaymentOrdersSummary> {
        let mut out = PaymentOrdersSummary::default();
        for o in self.payment_orders.iter() {
            out.total += 1;
            if o.status == "pending" {
                out.pending += 1;
            } else if o.status == "paid" {
                out.paid += 1;
                out.paid_cents += o.paid_cents;
            }
        }
        Ok(out)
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
        let _guard = self.money_lock.lock();
        {
            let mut w = self.wallet_mut(tg_user_id);
            if w.earning_balance_cents < amount_cents {
                return Err(SousouError::InsufficientBalance {
                    required: amount_cents,
                    available: w.earning_balance_cents,
                });
            }
            w.earning_balance_cents -= amount_cents;
        }
        let req = WithdrawalRequest {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            tg_user_id,
            amount_cents,
            chain: chain.to_string(),
            address: address.to_string(),
            status: "pending".into(),
            payout_tx_hash: None,
            reject_reason: None,
            created_at: Utc::now(),
            processed_at: None,
        };
        self.withdrawals.write().push(req.clone());
        self.push_ledger(
            &format!("withdraw:{}", req.id),
            tg_user_id,
            "withdraw_request",
            BalanceKind::Earning,
            -amount_cents,
            &format!("withdrawal #{} to {} {}", req.id, chain, address),
        );
        Ok(req)
    }

    async fn list_withdrawals(&self, status: Option<&str>, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WithdrawalRequest>> {
        let mut out: Vec<WithdrawalRequest> = self
            .withdrawals
            .read()
            .iter()
            .filter(|w| status.map(|s| w.status == s).unwrap_or(true))
            .filter(|w| tg_user_id.map(|u| w.tg_user_id == u).unwrap_or(true))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            (a.status != "pending")
                .cmp(&(b.status != "pending"))
                .then(b.created_at.cmp(&a.created_at))
                // 与 PG `ORDER BY ..., created_at DESC, id DESC` 对齐：新 id 在前。
                .then(b.id.cmp(&a.id))
        });
        out.truncate(limit);
        Ok(out)
    }

    async fn complete_withdrawal(&self, id: i64, payout_tx_hash: &str) -> Result<WithdrawalRequest> {
        let _guard = self.money_lock.lock();
        let mut list = self.withdrawals.write();
        let Some(w) = list.iter_mut().find(|w| w.id == id && w.status == "pending") else {
            return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
        };
        w.status = "paid".into();
        w.payout_tx_hash = Some(payout_tx_hash.to_string());
        w.processed_at = Some(Utc::now());
        Ok(w.clone())
    }

    async fn reject_withdrawal(&self, id: i64, reason: &str) -> Result<WithdrawalRequest> {
        let _guard = self.money_lock.lock();
        let req = {
            let mut list = self.withdrawals.write();
            let Some(w) = list.iter_mut().find(|w| w.id == id && w.status == "pending") else {
                return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
            };
            w.status = "rejected".into();
            w.reject_reason = Some(reason.to_string());
            w.processed_at = Some(Utc::now());
            w.clone()
        };
        self.wallet_mut(req.tg_user_id).earning_balance_cents += req.amount_cents;
        self.push_ledger(
            &format!("withdraw_refund:{id}"),
            req.tg_user_id,
            "withdraw_refund",
            BalanceKind::Earning,
            req.amount_cents,
            &format!("withdrawal #{id} rejected: {reason}"),
        );
        Ok(req)
    }

}
