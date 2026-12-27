//! `users` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl UsersStore for PostgresRedisStorage {
    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>> {
        let rows = sqlx::query(
            r#"
            SELECT tg_user_id AS uid, COUNT(*) AS c, MAX(created_at) AS last_at
            FROM search_logs
            WHERE tg_user_id IS NOT NULL
            GROUP BY 1
            ORDER BY last_at DESC, c DESC
            LIMIT $1
            "#,
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| (r.get("uid"), r.get("c"), r.get("last_at")))
            .collect())
    }

    async fn list_user_channels(&self) -> Result<HashMap<i64, String>> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (tg_user_id) tg_user_id, bot_username
            FROM (
                SELECT tg_user_id, bot_username, created_at
                FROM search_tasks
                WHERE tg_user_id IS NOT NULL AND bot_username <> ''
                UNION ALL
                SELECT tg_user_id, bot_username, created_at
                FROM search_logs
                WHERE tg_user_id IS NOT NULL AND bot_username <> ''
                UNION ALL
                SELECT submitted_by AS tg_user_id, source_bot_username AS bot_username,
                       COALESCE(updated_at, created_at) AS created_at
                FROM admission_reviews
                WHERE submitted_by > 0 AND source_bot_username <> ''
            ) t
            ORDER BY tg_user_id, created_at DESC
            "#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out = HashMap::new();
        for r in rows {
            let uid: i64 = r.try_get("tg_user_id").map_err(db_err)?;
            let bot: String = r.try_get("bot_username").unwrap_or_default();
            if !bot.is_empty() {
                out.insert(uid, bot);
            }
        }
        Ok(out)
    }

    async fn list_user_bans(&self) -> Result<Vec<UserBan>> {
        let rows = sqlx::query(
            "SELECT tg_user_id, active, reason, banned_by, banned_at, updated_at              FROM user_bans ORDER BY updated_at DESC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_user_ban).collect())
    }

    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>> {
        let row = sqlx::query(
            "SELECT tg_user_id, active, reason, banned_by, banned_at, updated_at FROM user_bans WHERE tg_user_id = $1 AND active = TRUE",
        )
        .bind(tg_user_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_user_ban))
    }

    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan> {
        let row = sqlx::query(
            r#"
            INSERT INTO user_bans (tg_user_id, active, reason, banned_by, banned_at, updated_at)
            VALUES ($1, $2, $3, $4, NOW(), NOW())
            ON CONFLICT (tg_user_id) DO UPDATE SET
                active = EXCLUDED.active,
                reason = EXCLUDED.reason,
                banned_by = EXCLUDED.banned_by,
                banned_at = CASE WHEN EXCLUDED.active AND NOT user_bans.active THEN NOW() ELSE user_bans.banned_at END,
                updated_at = NOW()
            RETURNING tg_user_id, active, reason, banned_by, banned_at, updated_at
            "#,
        )
        .bind(ban.tg_user_id)
        .bind(ban.active)
        .bind(&ban.reason)
        .bind(&ban.banned_by)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_user_ban(&row))
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

fn row_to_user_ban(r: &sqlx::postgres::PgRow) -> UserBan {
    UserBan {
        tg_user_id: r.get("tg_user_id"),
        active: r.get("active"),
        reason: r.try_get("reason").unwrap_or_default(),
        banned_by: r.try_get("banned_by").unwrap_or_default(),
        banned_at: r.try_get("banned_at").ok().flatten(),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}
