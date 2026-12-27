//! `traffic` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl TrafficStore for PostgresRedisStorage {
    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(KeywordTrafficSnapshot::empty(keyword_norm, capacity, now));
        }
        let (y0, y1) = HotWindow::Yesterday.range(now);
        let (d0, d1) = (y0 - chrono::Duration::days(1), y0);
        let (w0, w1) = HotWindow::SevenDays.range(now);
        let (pw0, pw1) = pricing_week_window(now);
        let since_30d = now - chrono::Duration::days(30);

        let search = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE created_at >= $2 AND created_at < $3)::bigint AS yesterday, \
               COUNT(*) FILTER (WHERE created_at >= $4 AND created_at < $5)::bigint AS day_before, \
               COUNT(*) FILTER (WHERE created_at >= $6 AND created_at < $7)::bigint AS seven_day, \
               COUNT(DISTINCT tg_user_id) FILTER (WHERE created_at >= $6 AND created_at < $7 AND tg_user_id IS NOT NULL)::bigint AS searchers, \
               COUNT(*) FILTER (WHERE created_at >= $8 AND created_at < $9)::bigint AS pricing_week, \
               COUNT(DISTINCT tg_user_id) FILTER (WHERE created_at >= $8 AND created_at < $9 AND tg_user_id IS NOT NULL)::bigint AS pricing_searchers \
             FROM search_logs WHERE query_norm = $1",
        )
        .bind(&keyword_norm)
        .bind(y0)
        .bind(y1)
        .bind(d0)
        .bind(d1)
        .bind(w0)
        .bind(w1)
        .bind(pw0)
        .bind(pw1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let events = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE event_type = 'impression')::bigint AS impressions, \
               COUNT(*) FILTER (WHERE event_type = 'ad_click')::bigint AS clicks \
             FROM traffic_events WHERE matched_keyword_norm = $1 AND placement <> '' AND occurred_at >= $2 AND occurred_at < $3",
        )
        .bind(&keyword_norm)
        .bind(y0)
        .bind(y1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let related = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE occurred_at >= $2 AND occurred_at < $3)::bigint AS day_before, \
               COUNT(*) FILTER (WHERE occurred_at >= $3 AND occurred_at < $4)::bigint AS yesterday \
             FROM traffic_events \
             WHERE matched_keyword_norm = $1 AND event_type = 'impression' AND placement <> '' \
               AND query_norm <> '' AND query_norm <> matched_keyword_norm",
        )
        .bind(&keyword_norm)
        .bind(d0)
        .bind(y0)
        .bind(y1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let orders = sqlx::query(
            "SELECT \
               COUNT(DISTINCT rank_position) FILTER (WHERE status = 'pending_review' OR (status = 'active' AND ends_at > $2))::bigint AS occupied, \
               COUNT(*) FILTER (WHERE status IN ('pending_review', 'active', 'completed') AND created_at >= $3)::bigint AS paid_30d \
             FROM ad_orders WHERE kind = 'keyword_rank' AND lower(keyword) = $1",
        )
        .bind(&keyword_norm)
        .bind(now)
        .bind(since_30d)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let last_paid_price_cents: Option<i64> = sqlx::query_scalar(
            "SELECT price_cents FROM ad_orders \
             WHERE kind = 'keyword_rank' AND lower(keyword) = $1 \
               AND status IN ('pending_review', 'active', 'completed') \
             ORDER BY created_at DESC, id DESC LIMIT 1",
        )
        .bind(&keyword_norm)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;

        let prefix = format!("keyword_rank:{keyword_norm}:");
        let reminder_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM ad_inventory_reminders \
             WHERE left(inventory_key, length($1)) = $1",
        )
        .bind(&prefix)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let occupied_ranks = orders.try_get::<i64, _>("occupied").unwrap_or(0).max(0) as usize;
        let open_ranks = (capacity.max(0) as usize).saturating_sub(occupied_ranks);
        Ok(KeywordTrafficSnapshot {
            keyword_norm,
            computed_at: now,
            yesterday_searches: search.get("yesterday"),
            day_before_searches: search.get("day_before"),
            seven_day_searches: search.get("seven_day"),
            seven_day_unique_searchers: search.get("searchers"),
            pricing_week_start: pw0,
            pricing_week_end: pw1,
            pricing_week_searches: search.get("pricing_week"),
            pricing_week_unique_searchers: search.get("pricing_searchers"),
            related_impressions_yesterday: related.try_get::<i64, _>("yesterday").unwrap_or(0),
            related_impressions_day_before: related.try_get::<i64, _>("day_before").unwrap_or(0),
            occupied_ranks,
            open_ranks,
            reminder_count,
            paid_orders_30d: orders.try_get::<i64, _>("paid_30d").unwrap_or(0),
            last_paid_price_cents,
            ad_impressions_yesterday: events.try_get::<i64, _>("impressions").unwrap_or(0),
            ad_clicks_yesterday: events.try_get::<i64, _>("clicks").unwrap_or(0),
        })
    }

    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let now = Utc::now();
        let mut touched_tasks: Vec<i64> = Vec::new();
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        // P-6：先收集需要回写时间线的 search_task（保持「每个 search_callback 事件一次」的重数），
        // 再统一做一次 `unnest($1)` 聚合 UPDATE，避免逐条 UPDATE 往返。
        for event in events {
            if event.surface == "search_callback" {
                if let Some(task_id) = event.search_task_id {
                    touched_tasks.push(task_id);
                }
            }
        }
        // P-6：多值 INSERT（每批 <= TRAFFIC_EVENTS_INSERT_CHUNK 行，24 列 * 500 远低于 pg 65535 参数上限）。
        // 列清单与每行 push_bind 顺序必须一一对应（与原逐条 INSERT 完全一致）。
        const TRAFFIC_EVENTS_INSERT_CHUNK: usize = 500;
        for chunk in events.chunks(TRAFFIC_EVENTS_INSERT_CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                r#"INSERT INTO traffic_events
                    (event_type, occurred_at, received_at, tg_user_id, identity_source,
                     traffic_token, search_task_id, order_id, campaign_id, entry_kind, surface,
                     bot_username, source_chat_id, source_group_id, target_kind, target_ref,
                     target_url, placement, rank_position, query_norm, matched_keyword_norm,
                     attribution_level, meta, dedupe_key) "#,
            );
            qb.push_values(chunk.iter(), |mut row, event| {
                let occurred_at = event.occurred_at.unwrap_or(now);
                let received_at = event.received_at.unwrap_or(now);
                row.push_bind(&event.event_type)
                    .push_bind(occurred_at)
                    .push_bind(received_at)
                    .push_bind(event.tg_user_id)
                    .push_bind(&event.identity_source)
                    .push_bind(&event.traffic_token)
                    .push_bind(event.search_task_id)
                    .push_bind(event.order_id)
                    .push_bind(event.campaign_id)
                    .push_bind(&event.entry_kind)
                    .push_bind(&event.surface)
                    .push_bind(&event.bot_username)
                    .push_bind(event.source_chat_id)
                    .push_bind(event.source_group_id)
                    .push_bind(&event.target_kind)
                    .push_bind(&event.target_ref)
                    .push_bind(&event.target_url)
                    .push_bind(&event.placement)
                    .push_bind(event.rank_position.map(|rank| rank as i16))
                    .push_bind(&event.query_norm)
                    .push_bind(&event.matched_keyword_norm)
                    .push_bind(&event.attribution_level)
                    .push_bind(&event.meta)
                    .push_bind(&event.dedupe_key);
            });
            qb.push(" ON CONFLICT DO NOTHING");
            qb.build().execute(&mut *tx).await.map_err(db_err)?;
        }
        if !touched_tasks.is_empty() {
            // 一次 UPDATE 覆盖全部 touched_tasks；`cnt` 保留同一任务被多次命中的重数
            // （原逐条 UPDATE 会累加多次），语义与逐条等价。
            sqlx::query(
                r#"
                UPDATE search_tasks t SET
                    revision = t.revision + g.cnt,
                    interaction_count = t.interaction_count + g.cnt,
                    last_interaction_at = NOW(),
                    updated_at = NOW()
                FROM (
                    SELECT task_id, COUNT(*)::bigint AS cnt
                    FROM unnest($1::bigint[]) AS task_id
                    GROUP BY task_id
                ) g
                WHERE t.id = g.task_id
                "#,
            )
            .bind(&touched_tasks)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE ($1::bigint IS NULL OR search_task_id = $1)
              AND ($2::bigint IS NULL OR order_id = $2)
            ORDER BY id ASC
            LIMIT $3
            "#,
        )
        .bind(task_id)
        .bind(order_id)
        .bind(limit.clamp(1, 5000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()> {
        if tokens.is_empty() {
            return Ok(());
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        // P-6：多值 INSERT（18 列 * 500 行仍在 pg 65535 参数上限内）；
        // `created_at` 用 `COALESCE(col, NOW())` 在 SQL 侧兜底，与原逐条语句等价。
        const TRAFFIC_TOKENS_INSERT_CHUNK: usize = 500;
        for chunk in tokens.chunks(TRAFFIC_TOKENS_INSERT_CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                r#"INSERT INTO traffic_tokens
                    (token, purpose, creator_tg_uid, bot_id, bot_username, entry_kind,
                     search_task_id, order_id, campaign_id, source_chat_id, target_kind,
                     target_ref, target_url, meta, expires_at, single_use, used_at, created_at) "#,
            );
            qb.push_values(chunk.iter(), |mut row, token| {
                row.push_bind(&token.token)
                    .push_bind(&token.purpose)
                    .push_bind(token.creator_tg_uid)
                    .push_bind(token.bot_id)
                    .push_bind(&token.bot_username)
                    .push_bind(&token.entry_kind)
                    .push_bind(token.search_task_id)
                    .push_bind(token.order_id)
                    .push_bind(token.campaign_id)
                    .push_bind(token.source_chat_id)
                    .push_bind(&token.target_kind)
                    .push_bind(&token.target_ref)
                    .push_bind(&token.target_url)
                    .push_bind(&token.meta)
                    .push_bind(token.expires_at)
                    .push_bind(token.single_use)
                    .push_bind(token.used_at)
                    // 保留原 `COALESCE($18, NOW())` 语义：`created_at` 为 NOT NULL，
                    // NULL 时用 DB 时钟兜底。
                    .push("COALESCE(")
                    .push_bind_unseparated(token.created_at)
                    .push_unseparated(", NOW())");
            });
            qb.push(" ON CONFLICT (token) DO NOTHING");
            qb.build().execute(&mut *tx).await.map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let row = sqlx::query("SELECT * FROM traffic_tokens WHERE token = $1")
            .bind(token)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_traffic_token))
    }

    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM traffic_tokens WHERE token = $1 FOR UPDATE")
            .bind(token)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut record = Self::row_to_traffic_token(&row);
        // 可用性判定统一取 DB 时钟（NOW()），与同文件 `find_traffic_token_by_target` 的
        // `expires_at > NOW()` 以及本函数的 `UPDATE ... SET used_at = NOW()` 保持一致。
        let db_now = sqlx::query("SELECT NOW() AS now")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?
            .get::<DateTime<Utc>, _>("now");
        if !record.is_usable(db_now) {
            return Ok(None);
        }
        if record.single_use {
            let used_at = Utc::now();
            sqlx::query("UPDATE traffic_tokens SET used_at = NOW() WHERE token = $1")
                .bind(token)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            record.used_at = Some(used_at);
        }
        tx.commit().await.map_err(db_err)?;
        Ok(Some(record))
    }

    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>> {
        let row = sqlx::query(
            r#"
            SELECT * FROM traffic_tokens
            WHERE purpose = $1 AND target_ref = $2
              AND (expires_at IS NULL OR expires_at > NOW())
              AND (NOT single_use OR used_at IS NULL)
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(purpose)
        .bind(target_ref)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_traffic_token))
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

impl PostgresRedisStorage {
    fn row_to_traffic_token(r: &sqlx::postgres::PgRow) -> TrafficToken {
        TrafficToken {
            token: r.get("token"),
            purpose: r.get("purpose"),
            creator_tg_uid: r.try_get("creator_tg_uid").unwrap_or(0),
            bot_id: r.try_get("bot_id").unwrap_or(0),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            order_id: r.try_get("order_id").ok().flatten(),
            campaign_id: r.try_get("campaign_id").ok().flatten(),
            source_chat_id: r.try_get("source_chat_id").ok().flatten(),
            target_kind: r.try_get("target_kind").unwrap_or_default(),
            target_ref: r.try_get("target_ref").unwrap_or_default(),
            target_url: r.try_get("target_url").unwrap_or_default(),
            meta: r.try_get("meta").unwrap_or_else(|_| serde_json::json!({})),
            expires_at: r.try_get("expires_at").ok().flatten(),
            single_use: r.try_get("single_use").unwrap_or(false),
            used_at: r.try_get("used_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
        }
    }

}
