//! `ads::fulfill` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsFulfillStore for PostgresRedisStorage {
    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>> {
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
        if order.status != AD_ORDER_PENDING_REVIEW {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(format!(
                "订单当前状态为 {}，不能审核",
                order.status
            )));
        }
        if approve && order.kind == AD_KIND_KEYWORD_RANK && order.target_url.trim().is_empty() {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(
                "关键词排名订单缺少投放链接，待补全创意后再审核".into(),
            ));
        }
        let note = note.trim();
        let updated = if approve {
            if order.kind == AD_KIND_KEYWORD_RANK {
                // 固定名次库存：直接激活订单，不创建通用竞价影子。
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'active', review_note = $2, reviewed_at = NOW(), \
                     starts_at = NOW(), ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .bind(order.duration_days)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            } else if let Some(placement) = ad_placement_for_kind(&order.kind) {
                let keywords: Vec<String> = if order.keyword.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![order.keyword.trim().to_string()]
                };
                let bid_weight = (order.price_cents / (order.duration_days.max(1) as i64))
                    .clamp(1, i32::MAX as i64) as i32;
                let campaign = sqlx::query(
                    "INSERT INTO ad_campaigns \
                     (owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, is_nsfw, \
                      bid_cpm_cents, daily_budget_cents, audit_status, is_active, review_note, prepaid, order_id) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,0,'approved',TRUE,'',TRUE,$10) RETURNING id",
                )
                .bind(order.owner_tg_uid)
                .bind(format!("UID:{}", order.owner_tg_uid))
                .bind(placement)
                .bind(&keywords)
                .bind(&order.match_mode)
                .bind(&order.title)
                .bind(&order.target_url)
                .bind(order.is_nsfw)
                .bind(bid_weight)
                .bind(order.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                let _campaign_id: i64 = campaign.get("id");
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'active', review_note = $2, reviewed_at = NOW(), \
                     starts_at = NOW(), ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .bind(order.duration_days)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            } else {
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'dispatching', review_note = $2, reviewed_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            }
        } else {
            let updated = sqlx::query(
                "UPDATE ad_orders SET status = 'rejected', review_note = $2, reviewed_at = NOW(), \
                 refunded_at = NOW(), updated_at = NOW() WHERE id = $1 RETURNING *",
            )
            .bind(order.id)
            .bind(note)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            Self::refund_ad_order_wallet(&mut tx, &order).await?;
            Self::row_to_ad_order(&updated)
        };
        tx.commit().await.map_err(db_err)?;
        Ok(Some(updated))
    }

    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>> {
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
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("只有待投放/投放异常的外部广告订单可以确认投放".into()));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = 'active', starts_at = NOW(), \
             ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
             delivery_message_id = COALESCE($2, delivery_message_id), delivery_error = '', updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(message_id)
        .bind(order.duration_days)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>> {
        let row = sqlx::query(
            "UPDATE ad_orders SET status = 'delivery_issue', delivery_error = $2, updated_at = NOW() \
             WHERE id = $1 AND status IN ('dispatching', 'delivery_issue') \
               AND kind IN ('group_pinned_carousel', 'channel_ad') RETURNING *",
        )
        .bind(id)
        .bind(error.trim())
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_order))
    }

    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>> {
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
        if matches!(order.status.as_str(), AD_ORDER_REFUNDED | AD_ORDER_REJECTED) {
            tx.rollback().await.map_err(db_err)?;
            return Ok(Some(order));
        }
        if matches!(order.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED) {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("已开始投放的订单不能直接退款".into()));
        }
        if order.status == AD_ORDER_PENDING_PAYMENT {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("未支付订单不能退款".into()));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = 'refunded', refunded_at = NOW(), \
             review_note = COALESCE(NULLIF($2, ''), review_note), updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(note.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        Self::refund_ad_order_wallet(&mut tx, &order).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn expire_ad_orders(&self, now: DateTime<Utc>) -> Result<u64> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let rows = sqlx::query(
            "SELECT id FROM ad_orders WHERE status = 'active' AND ends_at IS NOT NULL AND ends_at <= $1 FOR UPDATE",
        )
        .bind(now)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let ids: Vec<i64> = rows.iter().map(|r| r.get("id")).collect();
        if ids.is_empty() {
            tx.rollback().await.map_err(db_err)?;
            return Ok(0);
        }
        sqlx::query("UPDATE ad_orders SET status = 'completed', updated_at = NOW() WHERE id = ANY($1)")
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE ad_campaigns SET is_active = FALSE WHERE order_id = ANY($1)")
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(ids.len() as u64)
    }

    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>> {
        let rows = sqlx::query(concat!(
            "SELECT ",
            ad_columns!(),
            " FROM ad_campaigns WHERE ($1::text IS NULL OR audit_status = $1) ORDER BY created_at DESC LIMIT $2"
        ))
            .bind(audit_status)
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad).collect())
    }

    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>> {
        let row = sqlx::query(concat!("SELECT ", ad_columns!(), " FROM ad_campaigns WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad))
    }

    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>> {
        let res = sqlx::query(
            "UPDATE ad_campaigns SET audit_status = $2, review_note = $3, reviewed_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(if approve { "approved" } else { "rejected" })
        .bind(note)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_ad_campaign(id).await
    }

    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>> {
        let res = sqlx::query("UPDATE ad_campaigns SET is_active = $2 WHERE id = $1")
            .bind(id)
            .bind(active)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_ad_campaign(id).await
    }

}
