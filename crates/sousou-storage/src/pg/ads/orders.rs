//! `ads::orders` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsOrdersStore for PostgresRedisStorage {
    async fn create_ad_order(&self, owner_tg_uid: i64, draft: &AdOrderDraft) -> Result<AdOrder> {
        if owner_tg_uid <= 0 {
            return Err(SousouError::Config("ad_order: 用户无效".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let slot_row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1 FOR UPDATE",
        )
        .bind(draft.slot_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(slot_row) = slot_row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad slot #{}", draft.slot_id)));
        };
        let slot = Self::row_to_ad_slot(&slot_row);

        let request_key = draft.request_key.trim();
        if !request_key.is_empty() {
            let lock_key = format!("adorder:{}:{}", owner_tg_uid, request_key);
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1)::bigint)")
                .bind(&lock_key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            if let Some(existing) = sqlx::query(
                "SELECT * FROM ad_orders WHERE owner_tg_uid = $1 AND request_key = $2",
            )
            .bind(owner_tg_uid)
            .bind(request_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?
            {
                tx.rollback().await.map_err(db_err)?;
                return Ok(Self::row_to_ad_order(&existing));
            }
        }
        if !slot.enabled {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        validate_ad_order_draft(&slot, draft)?;

        let keyword = normalize_keyword(&draft.keyword);
        let target_chat = if !ad_kind_is_external(&slot.kind) {
            String::new()
        } else if draft.target_chat.trim().is_empty() {
            slot.target_chat.trim().to_string()
        } else {
            draft.target_chat.trim().to_string()
        };
        let is_keyword_rank = slot.kind == AD_KIND_KEYWORD_RANK;
        let rank_position = if is_keyword_rank { draft.rank_position } else { None };
        let unit_price = if let Some(rank) = rank_position {
            draft
                .quoted_price_cents
                .or_else(|| keyword_rank_price_cents(&slot, rank))
                .ok_or_else(|| SousouError::Config("ad_order: 关键词排名价格未配置".into()))?
        } else {
            slot.price_cents
        };
        if is_keyword_rank {
            let rank = rank_position.unwrap_or(0);
            let occupied: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM ad_orders WHERE kind = $1 AND lower(keyword) = $2 \
                 AND rank_position = $3 \
                 AND (status = 'pending_review' OR (status = 'active' AND ends_at > NOW()))",
            )
            .bind(AD_KIND_KEYWORD_RANK)
            .bind(&keyword)
            .bind(rank as i16)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if occupied > 0 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped_capacity = ad_capacity_scoped_by_keyword(&slot.kind, &keyword);
            let live_count: i64 = if scoped_capacity {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1 AND lower(keyword) = $2 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(slot.id)
                .bind(&keyword)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            } else {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(slot.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            };
            if live_count >= slot.capacity as i64 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }

        let match_mode = if draft.match_mode.trim().is_empty() { "broad" } else { draft.match_mode.trim() };
        let pending_status = if unit_price > 0 {
            AD_ORDER_PENDING_PAYMENT
        } else {
            AD_ORDER_PENDING_REVIEW
        };
        let quote_expires_at = if is_keyword_rank {
            Some(Utc::now() + chrono::Duration::hours(AD_KEYWORD_QUOTE_TTL_HOURS))
        } else {
            None
        };
        let quote_snapshot = draft
            .quote_snapshot
            .clone()
            .unwrap_or_else(|| serde_json::json!({}));
        let row = sqlx::query(
            "INSERT INTO ad_orders \
             (owner_tg_uid, slot_id, request_key, slot_name, kind, price_cents, duration_days, target_chat, \
              rank_position, quote_expires_at, quote_snapshot, title, target_url, keyword, content, match_mode, is_nsfw, \
              revenue_share_bps, status) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) \
             RETURNING *",
        )
        .bind(owner_tg_uid)
        .bind(slot.id)
        .bind(request_key)
        .bind(&slot.name)
        .bind(&slot.kind)
        .bind(unit_price)
        .bind(slot.duration_days)
        .bind(&target_chat)
        .bind(rank_position.map(|rank| rank as i16))
        .bind(quote_expires_at)
        .bind(&quote_snapshot)
        .bind(draft.title.trim())
        .bind(draft.target_url.trim())
        .bind(&keyword)
        .bind(draft.content.trim())
        .bind(match_mode)
        .bind(draft.is_nsfw)
        .bind(slot.revenue_share_bps)
        .bind(pending_status)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let order = Self::row_to_ad_order(&row);
        tx.commit().await.map_err(db_err)?;
        Ok(order)
    }

    async fn pay_ad_order(&self, id: i64, owner_tg_uid: i64) -> Result<AdOrder> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        };
        let mut order = Self::row_to_ad_order(&row);
        if order.owner_tg_uid != owner_tg_uid {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        }
        if order.status != AD_ORDER_PENDING_PAYMENT {
            tx.rollback().await.map_err(db_err)?;
            return Ok(order);
        }
        let slot_row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1 FOR UPDATE",
        )
        .bind(order.slot_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(slot_row) = slot_row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad slot #{}", order.slot_id)));
        };
        let slot = Self::row_to_ad_slot(&slot_row);
        if !slot.enabled {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        if order.kind == AD_KIND_KEYWORD_RANK {
            let rank = order.rank_position.unwrap_or(0);
            let occupied: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND kind = $2 \
                 AND lower(keyword) = $3 AND rank_position = $4 \
                 AND (status = 'pending_review' OR (status = 'active' AND ends_at > NOW()))",
            )
            .bind(order.id)
            .bind(AD_KIND_KEYWORD_RANK)
            .bind(&order.keyword)
            .bind(rank as i16)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if occupied > 0 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped_capacity = ad_capacity_scoped_by_keyword(&slot.kind, &order.keyword);
            let live_count: i64 = if scoped_capacity {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND slot_id = $2 AND lower(keyword) = $3 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(order.id)
                .bind(slot.id)
                .bind(&order.keyword)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            } else {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND slot_id = $2 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(order.id)
                .bind(slot.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            };
            if live_count >= slot.capacity as i64 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        if order.price_cents > 0 {
            let wallet = Self::lock_wallet(&mut tx, owner_tg_uid).await?;
            if wallet.ad_balance_cents < order.price_cents {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::InsufficientBalance {
                    required: order.price_cents,
                    available: wallet.ad_balance_cents,
                });
            }
            sqlx::query(
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1",
            )
            .bind(owner_tg_uid)
            .bind(order.price_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            // 幂等命中（同一 adorder:{id}:pay 已入账）= 重复支付：整笔事务回滚，
            // 连同上方的 wallets 扣款一起撤销，避免"扣了钱但没有流水"的重复扣款。
            let fresh = Self::insert_ledger(
                &mut tx,
                &format!("adorder:{}:pay", order.id),
                owner_tg_uid,
                "ad_purchase",
                BalanceKind::Ad,
                -order.price_cents,
                &format!("购买广告位 {} #{}", order.slot_name, order.id),
            )
            .await?;
            if !fresh {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("重复的广告订单支付键".into()));
            }
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = $2, updated_at = NOW() WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(AD_ORDER_PENDING_REVIEW)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        order = Self::row_to_ad_order(&updated);
        Ok(order)
    }

    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>> {
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_order))
    }

    async fn update_ad_order_creative(
        &self,
        id: i64,
        owner_tg_uid: i64,
        title: &str,
        target_url: &str,
        content: &str,
    ) -> Result<Option<AdOrder>> {
        validate_ad_order_creative(title, target_url, content)?;
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        };
        let order = Self::row_to_ad_order(&row);
        if order.owner_tg_uid != owner_tg_uid {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        }
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(
                "订单已进入投放或终结，不能修改创意".into(),
            ));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET title = $2, target_url = $3, content = $4, updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(title.trim())
        .bind(target_url.trim())
        .bind(content.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn list_ad_orders(
        &self,
        status: Option<&str>,
        owner_tg_uid: Option<i64>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE ($1::text IS NULL OR status = $1) \
               AND ($2::bigint IS NULL OR owner_tg_uid = $2) \
             ORDER BY id DESC LIMIT $3",
        )
        .bind(status)
        .bind(owner_tg_uid)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_ad_orders_for_keyword(
        &self,
        kind: &str,
        keyword: &str,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let keyword_norm = normalize_keyword(keyword);
        let rows = sqlx::query(
            "SELECT * FROM ad_orders WHERE kind = $1 AND lower(keyword) = $2 \
             ORDER BY id DESC LIMIT $3",
        )
        .bind(kind)
        .bind(keyword_norm)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_active_keyword_rank_orders(
        &self,
        keyword: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE kind = 'keyword_rank' AND lower(keyword) = $1 AND status = 'active' \
               AND (starts_at IS NULL OR starts_at <= $2) AND ends_at > $2 \
             ORDER BY rank_position ASC NULLS LAST, id ASC LIMIT $3",
        )
        .bind(keyword_norm)
        .bind(now)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_active_keyword_rank_candidates(
        &self,
        query: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let query_norm = normalize_keyword(query);
        if query_norm.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE kind = 'keyword_rank' AND status = 'active' \
               AND (starts_at IS NULL OR starts_at <= $2) AND ends_at > $2 \
               AND btrim(keyword) <> '' \
               AND (lower(keyword) = $1 OR strpos($1, lower(keyword)) > 0) \
             ORDER BY (lower(keyword) = $1) DESC, length(lower(keyword)) DESC, \
                      rank_position ASC NULLS LAST, id ASC LIMIT $3",
        )
        .bind(query_norm)
        .bind(now)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

}
