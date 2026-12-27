//! `bots` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl BotsStore for PostgresRedisStorage {
    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance> {
        let drift = serde_json::json!(instance.profile_drift);
        let row = sqlx::query(
            r#"
            INSERT INTO bot_instances
                (bot_username, bot_id, owner_tg_uid, bot_name, token_cipher, token_masked,
                 profile_mode, companion_bot_username, parent_bot_username, is_active, profile_aligned, profile_drift,
                 revenue_enabled, last_profile_check_at, created_at, last_seen_at, total_queries, updated_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,NOW())
            ON CONFLICT (bot_username) DO UPDATE SET
                bot_id = EXCLUDED.bot_id,
                owner_tg_uid = EXCLUDED.owner_tg_uid,
                bot_name = EXCLUDED.bot_name,
                token_cipher = EXCLUDED.token_cipher,
                token_masked = EXCLUDED.token_masked,
                profile_mode = EXCLUDED.profile_mode,
                companion_bot_username = EXCLUDED.companion_bot_username,
                parent_bot_username = EXCLUDED.parent_bot_username,
                is_active = EXCLUDED.is_active,
                profile_aligned = EXCLUDED.profile_aligned,
                profile_drift = EXCLUDED.profile_drift,
                revenue_enabled = EXCLUDED.revenue_enabled,
                last_profile_check_at = EXCLUDED.last_profile_check_at,
                last_seen_at = EXCLUDED.last_seen_at,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(&instance.bot_username)
        .bind(instance.bot_id)
        .bind(instance.owner_tg_uid)
        .bind(&instance.bot_name)
        .bind(&instance.token_cipher)
        .bind(&instance.token_masked)
        .bind(instance.profile_mode.as_str())
        .bind(&instance.companion_bot_username)
        .bind(&instance.parent_bot_username)
        .bind(instance.is_active)
        .bind(instance.profile_aligned)
        .bind(&drift)
        .bind(instance.revenue_enabled)
        .bind(instance.last_profile_check_at)
        .bind(instance.created_at)
        .bind(instance.last_seen_at)
        .bind(instance.total_queries)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_bot_instance(&row))
    }

    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let row = sqlx::query(
            "SELECT * FROM bot_instances WHERE LOWER(bot_username) = LOWER($1) LIMIT 1",
        )
        .bind(cleaned)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_bot_instance))
    }

    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>> {
        let row = sqlx::query("SELECT * FROM bot_instances WHERE bot_id = $1 LIMIT 1")
            .bind(bot_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_bot_instance))
    }

    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>> {
        let rows = sqlx::query(
            "SELECT * FROM bot_instances ORDER BY created_at DESC, bot_username ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_bot_instance).collect())
    }

    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "DELETE FROM bot_instances WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        // 0066：实例没了，它的 `bot_menu_bindings` 行也一起清（memory 侧同语义）。
        sqlx::query("DELETE FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1)")
            .bind(cleaned)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "UPDATE bot_instances SET is_active = $2, updated_at = NOW() \
             WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .bind(active)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let drift_json = serde_json::json!(drift);
        let result = sqlx::query(
            "UPDATE bot_instances SET profile_aligned = $2, profile_drift = $3, \
             revenue_enabled = $4, last_profile_check_at = NOW(), updated_at = NOW() \
             WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .bind(aligned)
        .bind(&drift_json)
        .bind(revenue_enabled)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>> {
        let rows = sqlx::query(
            r#"
            SELECT LOWER(bot_username) AS bot_username,
                   COUNT(DISTINCT tg_user_id)::bigint AS active_users
            FROM search_tasks
            WHERE tg_user_id IS NOT NULL
              AND bot_username <> ''
              AND created_at >= NOW() - ($1::int * INTERVAL '1 day')
            GROUP BY LOWER(bot_username)
            "#,
        )
        .bind(days.max(1))
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| (r.get::<String, _>("bot_username"), r.get::<i64, _>("active_users")))
            .collect())
    }

    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let rows = sqlx::query(
            r#"
            SELECT LOWER(bot_username) AS bot_username, MAX(created_at) AS last_at
            FROM search_tasks
            WHERE bot_username <> ''
            GROUP BY LOWER(bot_username)
            "#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let bot: String = r.get("bot_username");
                let at: Option<DateTime<Utc>> = r.try_get("last_at").ok().flatten();
                at.map(|t| (bot, t))
            })
            .collect())
    }

    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "UPDATE bot_instances SET last_seen_at = NOW() WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn bot_daily_growth(&self, bot_username: &str, days: i32) -> Result<Vec<BotDailyGrowth>> {
        let bot = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let days = days.clamp(1, 90);
        let today = sousou_core::earning::beijing_day(Utc::now());
        let mut out: Vec<BotDailyGrowth> = (0..days)
            .rev()
            .map(|i| BotDailyGrowth {
                day: (today - chrono::Duration::days(i as i64)).format("%Y-%m-%d").to_string(),
                ..Default::default()
            })
            .collect();
        let index: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(i, g)| (g.day.clone(), i))
            .collect();
        let task_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS tasks,
                   COUNT(DISTINCT tg_user_id)::bigint AS users
            FROM search_tasks
            WHERE LOWER(bot_username) = $1
              AND created_at >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($2::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'
            GROUP BY 1
            "#,
        )
        .bind(&bot)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in task_rows {
            let day: String = r.get("day");
            if let Some(&i) = index.get(&day) {
                out[i].search_tasks = r.get::<i64, _>("tasks");
                out[i].active_users = r.get::<i64, _>("users");
            }
        }
        let event_rows = sqlx::query(
            r#"
            SELECT to_char((COALESCE(occurred_at, received_at) AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   -- 原始每日事件计数，不计算 CTR；点击类事件合并展示为 click + ad_click。
                   COUNT(*) FILTER (WHERE event_type = 'impression')::bigint AS impressions,
                   COUNT(*) FILTER (WHERE event_type IN ('click', 'ad_click'))::bigint AS clicks
            FROM traffic_events
            WHERE LOWER(bot_username) = $1
              AND COALESCE(occurred_at, received_at) >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($2::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'
            GROUP BY 1
            "#,
        )
        .bind(&bot)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in event_rows {
            let day: String = r.get("day");
            if let Some(&i) = index.get(&day) {
                out[i].impressions = r.get::<i64, _>("impressions");
                out[i].clicks = r.get::<i64, _>("clicks");
            }
        }
        Ok(out)
    }

    async fn list_digest_subscribers(&self) -> Result<Vec<i64>> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT tg_user_id FROM user_preferences WHERE digest_subscribed = TRUE ORDER BY tg_user_id",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>> {
        let rows = sqlx::query("SELECT * FROM search_tasks ORDER BY id DESC LIMIT $1")
            .bind(limit.clamp(1, 100_000) as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE COALESCE(occurred_at, received_at) >= $1
            ORDER BY id ASC
            LIMIT $2
            "#,
        )
        .bind(since)
        .bind(limit.clamp(1, 100_000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

}
