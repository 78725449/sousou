//! `tasks` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl TasksStore for PostgresRedisStorage {
    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask> {
        let status = if task.status.trim().is_empty() { "running" } else { task.status.trim() };
        let filters = if task.filters.is_null() { serde_json::json!({}) } else { task.filters.clone() };
        let expires_at = task
            .expires_at
            .unwrap_or_else(|| Utc::now() + chrono::Duration::hours(24));
        let row = sqlx::query(
            r#"
            INSERT INTO search_tasks
                (query_token, entry_kind, traffic_token, bot_id, bot_username, chat_id, chat_title,
                 source_group_id, tg_user_id, user_name, keyword, filters, status,
                 result_count, latency_ms, message_id,
                 revision, interaction_count, error, expires_at, created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,COALESCE($21, NOW()))
            RETURNING *
            "#,
        )
        .bind(&task.query_token)
        .bind(if task.entry_kind.trim().is_empty() { "bot_private" } else { task.entry_kind.trim() })
        .bind(&task.traffic_token)
        .bind(task.bot_id)
        .bind(&task.bot_username)
        .bind(task.chat_id)
        .bind(&task.chat_title)
        .bind(task.source_group_id)
        .bind(task.tg_user_id)
        .bind(&task.user_name)
        .bind(&task.keyword)
        .bind(filters)
        .bind(status)
        .bind(task.result_count)
        .bind(task.latency_ms)
        .bind(task.message_id)
        .bind(task.revision)
        .bind(task.interaction_count)
        .bind(&task.error)
        .bind(expires_at)
        .bind(task.created_at)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(Self::row_to_search_task(&row))
    }

    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>> {
        let row = sqlx::query("SELECT * FROM search_tasks WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_search_task))
    }

    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let row = sqlx::query(
            "SELECT * FROM search_tasks WHERE query_token = $1 ORDER BY id DESC LIMIT 1",
        )
        .bind(token)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_search_task))
    }

    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>> {
        let needle = q.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(
            r#"
            SELECT * FROM search_tasks
            WHERE ($1::text IS NULL OR status = $1)
              AND ($2::text IS NULL OR entry_kind = $2)
              AND ($3::text IS NULL
                   OR keyword ILIKE '%' || $3 || '%'
                   OR user_name ILIKE '%' || $3 || '%'
                   OR chat_title ILIKE '%' || $3 || '%'
                   OR bot_username ILIKE '%' || $3 || '%')
            ORDER BY id DESC
            LIMIT $4
            "#,
        )
        .bind(status)
        .bind(entry_kind)
        .bind(needle)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>> {
        let rows = sqlx::query(
            "SELECT * FROM search_tasks WHERE tg_user_id = $1 ORDER BY id DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE search_tasks SET query_token = $2, updated_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(token)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn complete_search_task(
        &self,
        id: i64,
        status: &str,
        result_count: i32,
        latency_ms: i64,
        message_id: Option<i32>,
        error: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            r#"
            UPDATE search_tasks SET
                status = $2,
                result_count = $3,
                latency_ms = $4,
                message_id = COALESCE($5, message_id),
                error = $6,
                updated_at = NOW(),
                finished_at = CASE WHEN $2 IN ('done', 'failed') THEN NOW() ELSE finished_at END
            WHERE id = $1
            "#,
        )
        .bind(id)
        .bind(status)
        .bind(result_count)
        .bind(latency_ms)
        .bind(message_id)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT id,
                   search_task_id AS task_id,
                   COALESCE(meta->>'legacy_kind', event_type) AS kind,
                   meta AS payload,
                   occurred_at AS created_at
            FROM traffic_events
            WHERE search_task_id = $1
            ORDER BY id ASC
            LIMIT $2
            "#,
        )
        .bind(task_id)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task_event).collect())
    }

    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*) AS n FROM search_tasks
            WHERE tg_user_id = $1
              AND ($2::bigint IS NULL OR chat_id = $2)
              AND created_at >= NOW() - ($3::bigint * INTERVAL '1 second')
            "#,
        )
        .bind(tg_user_id)
        .bind(chat_id)
        .bind(window_secs.max(1))
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.try_get::<i64, _>("n").unwrap_or(0))
    }

    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*) AS n FROM search_tasks
            WHERE chat_id = $1
              AND created_at >= NOW() - ($2::bigint * INTERVAL '1 second')
            "#,
        )
        .bind(chat_id)
        .bind(window_secs.max(1))
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.try_get::<i64, _>("n").unwrap_or(0))
    }

    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob> {
        let payload = if job.payload.is_null() { serde_json::json!({}) } else { job.payload.clone() };
        let state = if job.state.trim().is_empty() { "queued" } else { job.state.trim() };
        let row = sqlx::query(
            r#"
            INSERT INTO bot_jobs
                (bot_username, chat_id, job_kind, dedupe_key, search_task_id, payload, run_at, state)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
            ON CONFLICT (dedupe_key) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(&job.bot_username)
        .bind(job.chat_id)
        .bind(&job.job_kind)
        .bind(&job.dedupe_key)
        .bind(job.search_task_id)
        .bind(payload)
        .bind(job.run_at)
        .bind(state)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        if let Some(row) = row {
            return Ok(Self::row_to_bot_job(&row));
        }
        // M-12：dedupe_key 冲突（DO NOTHING 未返回行）时读回既有 job —— 与 memory 后端
        // 「同 dedupe_key 返回既有行」语义一致；以前用 DO UPDATE SET dedupe_key=... 既
        // 命中这一步又要写一版新行（MVCC 死元组/行膨胀）。
        let key = job.dedupe_key.as_deref().unwrap_or("").trim();
        if key.is_empty() {
            return Err(SousouError::Storage("bot job dedupe conflict without dedupe_key".into()));
        }
        let existing = sqlx::query("SELECT * FROM bot_jobs WHERE dedupe_key = $1")
            .bind(key)
            .fetch_one(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(Self::row_to_bot_job(&existing))
    }

    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool> {
        let key = dedupe_key.trim();
        if key.is_empty() {
            return Ok(false);
        }
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM bot_jobs WHERE dedupe_key = $1 LIMIT 1)",
        )
        .bind(key)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(exists)
    }

    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM bot_jobs \
             WHERE chat_id = $1 AND job_kind = $2 AND created_at >= $3 \
               AND ($4::text IS NULL OR payload->>'template' = $4)",
        )
        .bind(chat_id)
        .bind(job_kind)
        .bind(since)
        .bind(template)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count.max(0) as usize)
    }

    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>> {
        let rows = sqlx::query(
            r#"
            WITH candidate AS (
                SELECT id FROM bot_jobs
                WHERE bot_username = $1
                  AND run_at <= NOW()
                  AND (state = 'queued'
                       OR (state = 'processing' AND (lease_until IS NULL OR lease_until <= NOW())))
                ORDER BY run_at ASC, id ASC
                LIMIT $3
                FOR UPDATE SKIP LOCKED
            )
            UPDATE bot_jobs j SET
                state = 'processing',
                attempts = j.attempts + 1,
                lease_owner = $2,
                lease_until = NOW() + ($4::bigint * INTERVAL '1 second'),
                updated_at = NOW()
            FROM candidate
            WHERE j.id = candidate.id
            RETURNING j.*
            "#,
        )
        .bind(bot_username)
        .bind(owner)
        .bind(limit.max(1) as i64)
        .bind(lease_secs.max(30))
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_bot_job).collect())
    }

    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool> {
        // S-1 租约围栏：`lease_owner = $2` 只认当前 lease owner（对齐 complete_crawl_task_leased），
        // 租约被接管后旧 owner 的 finish 不生效（rows_affected = 0 → false）。
        let res = sqlx::query(
            r#"
            UPDATE bot_jobs SET
                state = $3,
                last_error = $4,
                lease_owner = NULL,
                lease_until = NULL,
                updated_at = NOW(),
                finished_at = CASE WHEN $3 IN ('done', 'failed') THEN NOW() ELSE finished_at END
            WHERE id = $1 AND lease_owner = $2
            "#,
        )
        .bind(id)
        .bind(owner)
        .bind(state)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool> {
        // S-1 租约围栏：只允许当前 lease owner 重排任务。
        let res = sqlx::query(
            r#"
            UPDATE bot_jobs SET
                state = 'queued',
                run_at = NOW() + ($3::bigint * INTERVAL '1 second'),
                lease_owner = NULL,
                lease_until = NULL,
                updated_at = NOW()
            WHERE id = $1 AND lease_owner = $2
            "#,
        )
        .bind(id)
        .bind(owner)
        .bind(delay_secs.max(1))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool> {
        let res = sqlx::query(
            r#"
            INSERT INTO group_events (bot_username, chat_id, event_key)
            VALUES ($1,$2,$3)
            ON CONFLICT (bot_username, chat_id, event_key) DO NOTHING
            "#,
        )
        .bind(bot_username)
        .bind(chat_id)
        .bind(event_key)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>> {
        if chat_ids.is_empty() {
            return Ok(HashMap::new());
        }
        // 只数群消息事件（`msg:<id>`）：欢迎/验证等其它 event_key 不算消息数。
        let rows = sqlx::query(
            r#"
            SELECT chat_id, COUNT(*)::bigint AS messages
              FROM group_events
             WHERE chat_id = ANY($1)
               AND event_key LIKE 'msg:%'
               AND created_at >= $2
             GROUP BY chat_id
            "#,
        )
        .bind(chat_ids)
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out = HashMap::new();
        for r in &rows {
            out.insert(r.get::<i64, _>("chat_id"), r.get::<i64, _>("messages"));
        }
        Ok(out)
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

impl PostgresRedisStorage {
    fn row_to_search_task_event(r: &sqlx::postgres::PgRow) -> SearchTaskEvent {
        SearchTaskEvent {
            id: r.get("id"),
            task_id: r.get("task_id"),
            kind: r.get("kind"),
            payload: r.try_get("payload").unwrap_or_else(|_| serde_json::json!({})),
            created_at: r.try_get("created_at").ok().flatten(),
        }
    }

    fn row_to_bot_job(r: &sqlx::postgres::PgRow) -> BotJob {
        BotJob {
            id: r.get("id"),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            chat_id: r.try_get("chat_id").unwrap_or(0),
            job_kind: r.get("job_kind"),
            dedupe_key: r.try_get("dedupe_key").ok().flatten(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            payload: r.try_get("payload").unwrap_or_else(|_| serde_json::json!({})),
            run_at: r.get("run_at"),
            state: r.get("state"),
            attempts: r.try_get("attempts").unwrap_or(0),
            lease_owner: r.try_get("lease_owner").ok().flatten(),
            lease_until: r.try_get("lease_until").ok().flatten(),
            last_error: r.try_get("last_error").unwrap_or_default(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
            finished_at: r.try_get("finished_at").ok().flatten(),
        }
    }

}
