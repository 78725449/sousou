//! `ads::slots` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsSlotsStore for PostgresRedisStorage {
    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>> {
        let rows = sqlx::query(concat!(
            "SELECT ",
            ad_columns!(),
            " FROM ad_campaigns a \
             LEFT JOIN wallets w ON w.tg_user_id = a.owner_tg_uid \
             WHERE a.is_active = TRUE AND a.audit_status = 'approved' \
               AND (a.prepaid OR a.spent_day <> (NOW() AT TIME ZONE 'Asia/Shanghai')::date OR a.spent_today_cents < a.daily_budget_cents) \
               AND ($1 OR a.is_nsfw = FALSE) \
               AND (a.prepaid OR a.owner_tg_uid = 0 OR COALESCE(w.ad_balance_cents, 0) > 0)"
        ))
            .bind(include_nsfw)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad).collect())
    }

    async fn create_ad_campaign(&self, ad: AdCampaign) -> Result<i64> {
        let row = sqlx::query(
            r#"
            INSERT INTO ad_campaigns (owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, is_nsfw, bid_cpm_cents, daily_budget_cents, audit_status, is_active, review_note, prepaid, order_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
            RETURNING id
            "#,
        )
        .bind(ad.owner_tg_uid)
        .bind(&ad.advertiser)
        .bind(&ad.placement)
        .bind(&ad.keywords)
        .bind(&ad.match_mode)
        .bind(&ad.title)
        .bind(&ad.target_url)
        .bind(ad.is_nsfw)
        .bind(ad.bid_cpm_cents)
        .bind(ad.daily_budget_cents)
        .bind(&ad.audit_status)
        .bind(ad.is_active)
        .bind(&ad.review_note)
        .bind(ad.prepaid)
        .bind(ad.order_id)
        .fetch_one(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.get("id"))
    }

    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let Some(row) = sqlx::query(
            "SELECT owner_tg_uid, bid_cpm_cents, spend_remainder_millicents, prepaid, order_id FROM ad_campaigns WHERE id = $1 FOR UPDATE",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        else {
            return Ok(());
        };
        let prepaid: bool = row.try_get("prepaid").unwrap_or(false);
        let order_id: Option<i64> = row.try_get("order_id").ok().flatten();
        if prepaid || order_id.is_some() {
            sqlx::query("UPDATE ad_campaigns SET impressions = impressions + 1 WHERE id = $1")
                .bind(campaign_id)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            tx.commit().await.map_err(db_err)?;
            return Ok(());
        }
        let owner: i64 = row.get("owner_tg_uid");
        let bid_cpm: i32 = row.get("bid_cpm_cents");
        let remainder: i32 = row.get("spend_remainder_millicents");

        // CPM is cents per 1000 impressions, i.e. `bid_cpm` millicents per impression.
        let acc = remainder as i64 + bid_cpm.max(0) as i64;
        let due_cents = acc / 1000;
        let new_remainder = (acc % 1000) as i32;

        let charged = if owner != 0 && due_cents > 0 {
            let wallet = Self::lock_wallet(&mut tx, owner).await?;
            let charged = due_cents.min(wallet.ad_balance_cents.max(0));
            if charged > 0 {
                sqlx::query("UPDATE wallets SET ad_balance_cents = ad_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1")
                    .bind(owner)
                    .bind(charged)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                sqlx::query(
                    r#"
                    INSERT INTO wallet_transactions (tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo)
                    VALUES ('adspend:' || $1::text || ':' || (NOW() AT TIME ZONE 'Asia/Shanghai')::date::text, $2, 'ad_spend', $3, 'ad', 'campaign #' || $1::text || ' daily spend')
                    ON CONFLICT (tx_id) DO UPDATE SET amount_cents = wallet_transactions.amount_cents + EXCLUDED.amount_cents
                    "#,
                )
                .bind(campaign_id)
                .bind(owner)
                .bind(-charged)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            }
            charged
        } else {
            // House sponsorships are prepaid offline: track spend, bill nobody.
            due_cents
        };

        sqlx::query(
            r#"
            UPDATE ad_campaigns SET
                impressions = impressions + 1,
                spent_today_cents = CASE WHEN spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date THEN spent_today_cents + $2 ELSE $2 END,
                spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date,
                spend_remainder_millicents = $3,
                total_spent_cents = total_spent_cents + $2
            WHERE id = $1
            "#,
        )
        .bind(campaign_id)
        .bind(charged as i32)
        .bind(new_remainder)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>> {
        let row = sqlx::query(
            "UPDATE ad_campaigns SET clicks = clicks + 1 WHERE id = $1 RETURNING target_url",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.map(|r| r.get("target_url")))
    }

    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>> {
        let rows = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled \
             FROM ad_slots WHERE ($1 OR enabled = TRUE) ORDER BY id ASC",
        )
        .bind(include_disabled)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_slot).collect())
    }

    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>> {
        let row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_slot))
    }

    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot> {
        validate_ad_slot(slot)?;
        let key = slot.slot_key.trim();
        if key.is_empty() {
            return Err(SousouError::Config("ad_slot: slot_key 不能为空".into()));
        }
        let row = if slot.id > 0 {
            let row = sqlx::query(
                "UPDATE ad_slots SET slot_key=$2, name=$3, kind=$4, description=$5, price_cents=$6, \
                 duration_days=$7, capacity=$8, target_chat=$9, revenue_share_bps=$10, rank_prices_cents=$11, enabled=$12, updated_at=NOW() \
                 WHERE id=$1 RETURNING id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                 target_chat, revenue_share_bps, rank_prices_cents, enabled",
            )
            .bind(slot.id)
            .bind(key)
            .bind(slot.name.trim())
            .bind(slot.kind.trim())
            .bind(slot.description.trim())
            .bind(slot.price_cents)
            .bind(slot.duration_days)
            .bind(slot.capacity)
            .bind(slot.target_chat.trim())
            .bind(slot.revenue_share_bps)
            .bind(serde_json::json!(slot.rank_prices_cents))
            .bind(slot.enabled)
            .fetch_optional(&self.pg)
            .await
            .map_err(ad_slot_db_err)?;
            row.ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", slot.id)))?
        } else {
            sqlx::query(
                "INSERT INTO ad_slots (slot_key, name, kind, description, price_cents, duration_days, capacity, target_chat, revenue_share_bps, rank_prices_cents, enabled) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) \
                 RETURNING id, slot_key, name, kind, description, price_cents, duration_days, capacity, target_chat, revenue_share_bps, rank_prices_cents, enabled",
            )
            .bind(key)
            .bind(slot.name.trim())
            .bind(slot.kind.trim())
            .bind(slot.description.trim())
            .bind(slot.price_cents)
            .bind(slot.duration_days)
            .bind(slot.capacity)
            .bind(slot.target_chat.trim())
            .bind(slot.revenue_share_bps)
            .bind(serde_json::json!(slot.rank_prices_cents))
            .bind(slot.enabled)
            .fetch_one(&self.pg)
            .await
            .map_err(ad_slot_db_err)?
        };
        Ok(Self::row_to_ad_slot(&row))
    }

    async fn delete_ad_slot(&self, id: i64) -> Result<bool> {
        let used: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1")
            .bind(id)
            .fetch_one(&self.pg)
            .await
            .map_err(db_err)?;
        if used > 0 {
            return Ok(false);
        }
        let res = sqlx::query("DELETE FROM ad_slots WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()> {
        let key = inventory_key.trim();
        if owner_tg_uid <= 0 || key.is_empty() {
            return Err(SousouError::Config("ad_reminder: 参数无效".into()));
        }
        if subscribed {
            sqlx::query(
                "INSERT INTO ad_inventory_reminders (owner_tg_uid, inventory_key) VALUES ($1, $2) \
                 ON CONFLICT (owner_tg_uid, inventory_key) DO NOTHING",
            )
            .bind(owner_tg_uid)
            .bind(key)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query("DELETE FROM ad_inventory_reminders WHERE owner_tg_uid = $1 AND inventory_key = $2")
                .bind(owner_tg_uid)
                .bind(key)
                .execute(&self.pg)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>> {
        let rows = sqlx::query_scalar(
            "SELECT inventory_key FROM ad_inventory_reminders WHERE owner_tg_uid = $1 ORDER BY inventory_key",
        )
        .bind(owner_tg_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows)
    }

    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM ad_inventory_reminders WHERE inventory_key = $1",
        )
        .bind(inventory_key.trim())
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count)
    }

    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>> {
        let rows = sqlx::query(
            // LATERAL + LIMIT 1：chat_id→username 的 OR 匹配可能命中多行 group_settings，
            // 用 LATERAL 保证每个 order 至多产出一条候选（与 memory 侧 `.find()` 取首条同口径）。
            "SELECT o.id AS order_id, o.slot_id, o.slot_name, o.target_chat, \
                    g.owner_tg_uid AS beneficiary_uid, o.price_cents, o.revenue_share_bps \
             FROM ad_orders o \
             JOIN LATERAL ( \
                 SELECT gs.owner_tg_uid FROM group_settings gs \
                 WHERE gs.owner_tg_uid > 0 AND ( \
                     gs.chat_id::text = btrim(o.target_chat) \
                     OR (btrim(o.target_chat) LIKE '@%' \
                         AND lower(ltrim(COALESCE(gs.chat_username, ''), '@')) = lower(substring(btrim(o.target_chat) FROM 2))) \
                 ) \
                 ORDER BY gs.chat_id \
                 LIMIT 1 \
             ) g ON TRUE \
             WHERE o.status IN ('active', 'completed') \
               AND o.revenue_share_bps > 0 AND btrim(o.target_chat) <> '' \
               AND g.owner_tg_uid > 0 \
               AND NOT EXISTS ( \
                   SELECT 1 FROM wallet_transactions w \
                   WHERE w.tx_id = 'adrev:order:' || o.id::text \
               )",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| AdRevenueCandidate {
                order_id: r.get("order_id"),
                slot_id: r.get("slot_id"),
                slot_name: r.get("slot_name"),
                target_chat: r.get("target_chat"),
                beneficiary_uid: r.get("beneficiary_uid"),
                price_cents: r.get("price_cents"),
                revenue_share_bps: r.get("revenue_share_bps"),
            })
            .collect())
    }

}
