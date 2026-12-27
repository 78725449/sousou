//! `ops` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl OpsStore for PostgresRedisStorage {
    async fn acquire_publish_lock(
        &self,
        lock_key: &str,
        owner: &str,
        ttl_secs: i64,
    ) -> Result<Option<PublishLock>> {
        let row = sqlx::query(
            "INSERT INTO index_publish_locks (lock_key, owner, fence, acquired_at, expires_at) \
             VALUES ($1, $2, 1, NOW(), NOW() + ($3::double precision * INTERVAL '1 second')) \
             ON CONFLICT (lock_key) DO UPDATE SET \
                owner = EXCLUDED.owner, \
                fence = index_publish_locks.fence + 1, \
                acquired_at = NOW(), \
                expires_at = EXCLUDED.expires_at \
             WHERE index_publish_locks.expires_at <= NOW() OR index_publish_locks.owner = EXCLUDED.owner \
             RETURNING lock_key, owner, fence, acquired_at, expires_at",
        )
        .bind(lock_key)
        .bind(owner)
        .bind(ttl_secs.clamp(1, 86_400) as f64)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| PublishLock {
            lock_key: r.get("lock_key"),
            owner: r.get("owner"),
            fence: r.get("fence"),
            acquired_at: r.get("acquired_at"),
            expires_at: r.get("expires_at"),
        }))
    }

    async fn release_publish_lock(&self, lock_key: &str, owner: &str) -> Result<bool> {
        // 不 DELETE 行：保留 fence 序列（fence 必须跨「释放→重新获取」单调递增；
        // 删行会让下一次 acquire 的 INSERT 从 fence=1 重新开始，与 memory 后端
        // 的全局 setTimeout 自增语义不一致）。置 expires_at = NOW() → 行立即失效，
        // get_publish_lock 的 `expires_at > NOW()` 过滤掉它，下一次 acquire 走
        // ON CONFLICT 的 `expires_at <= NOW()` 分支把 fence + 1。
        let result = sqlx::query(
            "UPDATE index_publish_locks SET expires_at = NOW()              WHERE lock_key = $1 AND owner = $2 AND expires_at > NOW()",
        )
        .bind(lock_key)
        .bind(owner)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn get_publish_lock(&self, lock_key: &str) -> Result<Option<PublishLock>> {
        let row = sqlx::query(
            "SELECT lock_key, owner, fence, acquired_at, expires_at \
             FROM index_publish_locks WHERE lock_key = $1 AND expires_at > NOW()",
        )
        .bind(lock_key)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| PublishLock {
            lock_key: r.get("lock_key"),
            owner: r.get("owner"),
            fence: r.get("fence"),
            acquired_at: r.get("acquired_at"),
            expires_at: r.get("expires_at"),
        }))
    }

    async fn begin_publish(&self, run: &PublishRunSummary) -> Result<()> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_begin(run);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn finalize_publish(
        &self,
        run: &PublishRunSummary,
        checkpoint: Option<&CrawlCheckpoint>,
        samples_ms: &[u64],
        lease: Option<&TaskLease>,
    ) -> Result<IngestMetrics> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        if let Some(lease) = lease {
            let allowed: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM crawl_submissions WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
                 AND attempts = $3 AND (lease_until IS NULL OR lease_until >= NOW())",
            )
            .bind(lease.task_id)
            .bind(&lease.owner_node)
            .bind(lease.attempts as i32)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
            if allowed.is_none() {
                return Err(SousouError::Crawler("crawl task lease lost; publish checkpoint rejected".into()));
            }
        }
        if let Some(cp) = checkpoint {
            let pending = serde_json::to_value(merge_crawl_gaps(&cp.pending_gaps, std::iter::empty()))
                .map_err(|e| SousouError::Storage(e.to_string()))?;
            sqlx::query(
                "INSERT INTO crawl_checkpoints (subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at) \
                 VALUES ($1, $2, $3, $4, NOW()) \
                 ON CONFLICT (subject_key) DO UPDATE SET newest_cursor = EXCLUDED.newest_cursor, \
                    oldest_cursor = EXCLUDED.oldest_cursor, pending_gaps = EXCLUDED.pending_gaps, updated_at = NOW()",
            )
            .bind(&cp.subject_key)
            .bind(cp.newest_cursor)
            .bind(cp.oldest_cursor)
            .bind(pending)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_finalize(run, samples_ms);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(metrics)
    }

    async fn fail_publish(&self, publish_id: &str, error: &str) -> Result<IngestMetrics> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_failure(publish_id, error);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(metrics)
    }

    async fn finish_crawl_task(&self, task: &CrawlTask, state: &str, reason: Option<&str>) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO crawl_submissions (raw_target, source, submitted_by_tg_uid, priority, state, reject_reason, processed_at, stage, meta)
            VALUES ($1, $2, $3, $4, $5, $6, NOW(), $7, $8)
            ON CONFLICT (raw_target) DO UPDATE SET
                source = EXCLUDED.source,
                submitted_by_tg_uid = EXCLUDED.submitted_by_tg_uid,
                priority = EXCLUDED.priority,
                state = EXCLUDED.state,
                reject_reason = EXCLUDED.reject_reason,
                processed_at = NOW(),
                stage = EXCLUDED.stage,
                meta = EXCLUDED.meta,
                lease_until = NULL,
                owner_node = NULL
            "#,
        )
        .bind(&task.target)
        .bind(task.source.code())
        .bind(task.submitted_by)
        .bind(task.priority)
        .bind(state)
        .bind(reason.map(|r| r.chars().take(500).collect::<String>()))
        .bind(&task.stage)
        .bind(serde_json::to_value(&task.meta).unwrap_or_else(|_| serde_json::json!({})))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn requeue_stale_crawls(&self, older_than_hours: i64, limit: usize) -> Result<usize> {
        let rows = sqlx::query(
            r#"
            UPDATE crawl_submissions SET
                state = 'queued',
                reject_reason = NULL,
                stage = CASE WHEN state = 'indexed' THEN 'shallow' ELSE stage END,
                lease_until = NULL,
                owner_node = NULL
            WHERE id IN (
                SELECT id FROM crawl_submissions
                WHERE raw_target LIKE '@%'
                  AND (
                    (state IN ('indexed', 'failed') AND processed_at < NOW() - make_interval(hours => $1::int))
                    OR (state = 'processing' AND lease_until IS NOT NULL AND lease_until < NOW())
                  )
                ORDER BY priority DESC, processed_at ASC
                LIMIT $2
            )
            RETURNING id
            "#,
        )
        .bind(older_than_hours.clamp(0, 24 * 365) as i32)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.len())
    }

    async fn list_submissions(&self, limit: usize) -> Result<Vec<(i64, CrawlTask, String)>> {
        let rows = sqlx::query(
            "SELECT id, raw_target, source, submitted_by_tg_uid, priority, state, stage, meta FROM crawl_submissions ORDER BY id DESC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| {
                (
                    r.get("id"),
                    CrawlTask {
                        target: r.get("raw_target"),
                        source: CrawlSource::from_code(&r.get::<String, _>("source")),
                        priority: r.get("priority"),
                        submitted_by: r.get("submitted_by_tg_uid"),
                        stage: r.get("stage"),
                        meta: row_to_crawl_meta(r.get("meta")),
                    },
                    r.get("state"),
                )
            })
            .collect())
    }

    async fn list_crawler_accounts(&self) -> Result<Vec<CrawlerAccount>> {
        let rows = sqlx::query("SELECT * FROM crawler_accounts ORDER BY health_score DESC")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| CrawlerAccount {
                id: r.get("id"),
                phone_masked: r.get("phone_masked"),
                session_path: r.get("session_path"),
                proxy_url: r.get("proxy_url"),
                status: r.get("status"),
                flood_wait_until: r.get("flood_wait_until"),
                joined_groups_count: r.get("joined_groups_count"),
                daily_joins: r.get("daily_joins"),
                total_crawled: r.get::<i64, _>("total_crawled") as u64,
                health_score: r.get("health_score"),
                roles: r
                    .try_get::<Vec<String>, _>("roles")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(sousou_core::default_crawler_roles),
                cooldown_until: r.try_get("cooldown_until").ok().flatten(),
            })
            .collect())
    }

    async fn upsert_crawler_account(&self, a: &CrawlerAccount) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO crawler_accounts (id, phone_masked, session_path, proxy_url, status, flood_wait_until, joined_groups_count, daily_joins, total_crawled, health_score, roles, cooldown_until, last_used_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,NOW())
            ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status,
                flood_wait_until = EXCLUDED.flood_wait_until,
                joined_groups_count = EXCLUDED.joined_groups_count,
                daily_joins = EXCLUDED.daily_joins,
                total_crawled = EXCLUDED.total_crawled,
                health_score = EXCLUDED.health_score,
                roles = EXCLUDED.roles,
                cooldown_until = EXCLUDED.cooldown_until,
                last_used_at = NOW()
            "#,
        )
        .bind(&a.id)
        .bind(&a.phone_masked)
        .bind(&a.session_path)
        .bind(&a.proxy_url)
        .bind(&a.status)
        .bind(a.flood_wait_until)
        .bind(a.joined_groups_count)
        .bind(a.daily_joins)
        .bind(a.total_crawled as i64)
        .bind(a.health_score)
        .bind(&a.roles)
        .bind(a.cooldown_until)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn list_rate_limit_budgets(&self) -> Result<Vec<RateLimitBudget>> {
        let rows = sqlx::query("SELECT * FROM rate_limit_budgets ORDER BY key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_rate_limit_budget).collect())
    }

    async fn try_claim_rate_limit_budget(
        &self,
        key: &str,
        owner: &str,
        lease_until: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimitBudget>> {
        let row = sqlx::query(
            r#"
            INSERT INTO rate_limit_budgets (key, owner, lease_until, status, updated_at)
            VALUES ($1, $2, $3, 'healthy', $4)
            ON CONFLICT (key) DO UPDATE SET
                status = CASE
                    WHEN rate_limit_budgets.status = 'flood_wait'
                         AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4)
                    THEN 'healthy' ELSE rate_limit_budgets.status END,
                flood_wait_until = CASE
                    WHEN rate_limit_budgets.status = 'flood_wait'
                         AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4)
                    THEN NULL ELSE rate_limit_budgets.flood_wait_until END,
                owner = $2,
                lease_until = $3,
                updated_at = $4
            WHERE (rate_limit_budgets.lease_until IS NULL OR rate_limit_budgets.lease_until <= $4)
              AND (
                  rate_limit_budgets.status NOT IN ('flood_wait', 'banned', 'disabled')
                  OR (rate_limit_budgets.status = 'flood_wait'
                      AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4))
              )
            RETURNING *
            "#,
        )
        .bind(key)
        .bind(owner)
        .bind(lease_until)
        .bind(now)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_rate_limit_budget))
    }

    async fn update_rate_limit_budget_usage(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE rate_limit_budgets \
             SET window_day = $3, window_count = $4, last_used_at = $5, updated_at = NOW() \
             WHERE key = $1 AND owner = $2",
        )
        .bind(&budget.key)
        .bind(expected_owner)
        .bind(budget.window_day)
        .bind(budget.window_count)
        .bind(budget.last_used_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn release_rate_limit_budget(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE rate_limit_budgets \
             SET owner = NULL, lease_until = NULL, status = $3, cooldown_until = $4, \
                 flood_wait_until = $5, window_day = $6, window_count = $7, last_used_at = $8, \
                 updated_at = NOW() \
             WHERE key = $1 AND owner = $2",
        )
        .bind(&budget.key)
        .bind(expected_owner)
        .bind(&budget.status)
        .bind(budget.cooldown_until)
        .bind(budget.flood_wait_until)
        .bind(budget.window_day)
        .bind(budget.window_count)
        .bind(budget.last_used_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn update_rate_limit_budget_limits(
        &self,
        key: &str,
        status: &str,
        cooldown_until: Option<DateTime<Utc>>,
        flood_wait_until: Option<DateTime<Utc>>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO rate_limit_budgets (key, status, cooldown_until, flood_wait_until) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (key) DO UPDATE SET \
                 status = EXCLUDED.status, cooldown_until = EXCLUDED.cooldown_until, \
                 flood_wait_until = EXCLUDED.flood_wait_until, updated_at = NOW()",
        )
        .bind(key)
        .bind(status)
        .bind(cooldown_until)
        .bind(flood_wait_until)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_adapter_health(&self, adapter_key: &str) -> Result<Option<AdapterHealth>> {
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1")
            .bind(adapter_key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_adapter_health))
    }

    async fn list_adapter_health(&self) -> Result<Vec<AdapterHealth>> {
        let rows = sqlx::query("SELECT * FROM adapter_health ORDER BY adapter_key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_adapter_health).collect())
    }

    async fn begin_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterCallDecision> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        let decision = adapter_health_on_begin(&mut health, node_id, policy, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(decision)
    }

    async fn finish_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        success: bool,
        error: Option<&str>,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterHealth> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        adapter_health_on_finish(&mut health, node_id, success, error, policy, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(health)
    }

    async fn reset_adapter_health(
        &self,
        adapter_key: &str,
        node_id: &str,
    ) -> Result<AdapterHealth> {
        let now = Utc::now();
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        adapter_health_reset(&mut health, node_id, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(health)
    }

    async fn find_stale_resident_peers(&self, inactive_days: i64) -> Result<Vec<TgPeer>> {
        let rows = sqlx::query(
            "SELECT * FROM tg_peers WHERE resident_account_id IS NOT NULL AND (last_message_at IS NULL OR last_message_at < NOW() - ($1 || ' days')::interval)",
        )
        .bind(inactive_days)
        .fetch_all(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows.iter().map(Self::row_to_peer).collect())
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

fn row_to_rate_limit_budget(r: &sqlx::postgres::PgRow) -> RateLimitBudget {
    RateLimitBudget {
        key: r.get("key"),
        owner: r.try_get("owner").ok().flatten(),
        lease_until: r.try_get("lease_until").ok().flatten(),
        status: r.try_get("status").unwrap_or_else(|_| "healthy".to_string()),
        cooldown_until: r.try_get("cooldown_until").ok().flatten(),
        flood_wait_until: r.try_get("flood_wait_until").ok().flatten(),
        window_day: r.try_get("window_day").ok().flatten(),
        window_count: r.try_get::<i32, _>("window_count").unwrap_or(0),
        last_used_at: r.try_get("last_used_at").ok().flatten(),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}

fn row_to_adapter_health(r: &sqlx::postgres::PgRow) -> AdapterHealth {
    let state: String = r.try_get("state").unwrap_or_default();
    AdapterHealth {
        adapter_key: r.get("adapter_key"),
        state: AdapterHealthState::from_code(&state).unwrap_or(AdapterHealthState::Healthy),
        consecutive_failures: r
            .try_get::<i32, _>("consecutive_failures")
            .unwrap_or(0)
            .max(0) as u32,
        total_successes: r.try_get::<i64, _>("total_successes").unwrap_or(0).max(0) as u64,
        total_failures: r.try_get::<i64, _>("total_failures").unwrap_or(0).max(0) as u64,
        last_error: r.try_get("last_error").unwrap_or_default(),
        last_success_at: r.try_get("last_success_at").ok().flatten(),
        last_failure_at: r.try_get("last_failure_at").ok().flatten(),
        circuit_open_until: r.try_get("circuit_open_until").ok().flatten(),
        probe_until: r.try_get("probe_until").ok().flatten(),
        probe_owner: r.try_get("probe_owner").unwrap_or_default(),
        last_node: r.try_get("last_node").unwrap_or_default(),
        version: r.try_get("version").unwrap_or(0),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}
