//! `crawl` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl CrawlStore for PostgresRedisStorage {
    async fn enqueue_crawl_task(&self, task: CrawlTask) -> Result<bool> {
        // 排队中/处理中不重复入队；已结束（indexed/failed/rejected）的目标可重新入队，
        // 例如人工通过后把浅采任务升级为 full 全量采集。
        let res = sqlx::query(
            r#"
            INSERT INTO crawl_submissions (raw_target, source, submitted_by_tg_uid, priority, state, stage, meta)
            VALUES ($1, $2, $3, $4, 'queued', $5, $6)
            ON CONFLICT (raw_target) DO UPDATE SET
                source = EXCLUDED.source,
                submitted_by_tg_uid = EXCLUDED.submitted_by_tg_uid,
                priority = EXCLUDED.priority,
                stage = EXCLUDED.stage,
                meta = EXCLUDED.meta,
                state = 'queued',
                reject_reason = NULL,
                processed_at = NULL,
                lease_until = NULL,
                owner_node = NULL,
                attempts = 0
            WHERE crawl_submissions.state NOT IN ('queued', 'processing')
            "#,
        )
        .bind(&task.target)
        .bind(task.source.code())
        .bind(task.submitted_by)
        .bind(task.priority)
        .bind(&task.stage)
        .bind(serde_json::to_value(&task.meta).unwrap_or_else(|_| serde_json::json!({})))
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    async fn get_crawl_checkpoint(&self, subject_key: &str) -> Result<Option<CrawlCheckpoint>> {
        let row = sqlx::query(
            "SELECT subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at FROM crawl_checkpoints WHERE subject_key = $1",
        )
        .bind(subject_key)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| {
            let pending: serde_json::Value = r.try_get("pending_gaps").unwrap_or_else(|_| serde_json::json!([]));
            CrawlCheckpoint {
                subject_key: r.get("subject_key"),
                newest_cursor: r.get("newest_cursor"),
                oldest_cursor: r.get("oldest_cursor"),
                pending_gaps: serde_json::from_value(pending).unwrap_or_default(),
                updated_at: r.get("updated_at"),
            }
        }))
    }

    async fn upsert_crawl_checkpoint(&self, checkpoint: &CrawlCheckpoint, lease: Option<&TaskLease>) -> Result<bool> {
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
                return Ok(false);
            }
        }
        let pending = serde_json::to_value(merge_crawl_gaps(&checkpoint.pending_gaps, std::iter::empty()))
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        sqlx::query(
            "INSERT INTO crawl_checkpoints (subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at) \
             VALUES ($1, $2, $3, $4, NOW()) \
             ON CONFLICT (subject_key) DO UPDATE SET newest_cursor = EXCLUDED.newest_cursor, \
                oldest_cursor = EXCLUDED.oldest_cursor, pending_gaps = EXCLUDED.pending_gaps, updated_at = NOW()",
        )
        .bind(&checkpoint.subject_key)
        .bind(checkpoint.newest_cursor)
        .bind(checkpoint.oldest_cursor)
        .bind(pending)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(true)
    }

    async fn append_crawl_sync_change(&self, change: &CrawlSyncChange) -> Result<CrawlSyncChange> {
        let row = sqlx::query(
            "INSERT INTO crawl_sync_changes (subject_key, doc_id, message_id, kind, payload, dedupe_key) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (dedupe_key) DO UPDATE SET dedupe_key = EXCLUDED.dedupe_key \
             RETURNING id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at",
        )
        .bind(&change.subject_key)
        .bind(&change.doc_id)
        .bind(change.message_id)
        .bind(change.kind.as_str())
        .bind(change.payload.clone())
        .bind(&change.dedupe_key)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_crawl_sync_change(&row))
    }

    async fn list_pending_crawl_sync_changes(&self, subject_key: &str, limit: usize) -> Result<Vec<CrawlSyncChange>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at \
             FROM crawl_sync_changes WHERE subject_key = $1 AND applied_at IS NULL \
             ORDER BY id ASC LIMIT $2",
        )
        .bind(subject_key)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_crawl_sync_change).collect())
    }

    async fn list_crawl_sync_deletions(&self, subject_key: &str) -> Result<Vec<CrawlSyncChange>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at \
             FROM crawl_sync_changes WHERE subject_key = $1 AND kind = 'delete' ORDER BY id ASC",
        )
        .bind(subject_key)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_crawl_sync_change).collect())
    }

    async fn mark_crawl_sync_changes_applied(&self, subject_key: &str, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let res = sqlx::query(
            "UPDATE crawl_sync_changes SET applied_at = NOW() \
             WHERE subject_key = $1 AND id = ANY($2) AND applied_at IS NULL",
        )
        .bind(subject_key)
        .bind(ids)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn purge_crawl_sync_changes(&self, older_than_days: i64) -> Result<usize> {
        // 只删「已应用 + 超过 TTL」的行；未应用变更绝不清理（否则事件丢失）。
        let res = sqlx::query(
            "DELETE FROM crawl_sync_changes              WHERE applied_at IS NOT NULL                AND created_at < NOW() - ($1::bigint * INTERVAL '1 day')",
        )
        .bind(older_than_days.max(0))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode> {
        let row = sqlx::query(
            "INSERT INTO collector_nodes (node_id, capabilities) VALUES ($1, $2) \
             ON CONFLICT (node_id) DO UPDATE SET capabilities = EXCLUDED.capabilities, last_heartbeat = NOW() \
             RETURNING *",
        )
        .bind(node_id)
        .bind(capabilities)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_collector_node(&row))
    }

    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>> {
        let rows = sqlx::query("SELECT * FROM collector_nodes ORDER BY last_heartbeat DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_collector_node).collect())
    }

    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>> {
        let row = sqlx::query(
            "UPDATE crawl_submissions \
             SET state = 'processing', owner_node = $1, \
                 lease_until = NOW() + ($2 || ' seconds')::interval, \
                 attempts = attempts + 1, processed_at = NOW() \
             WHERE id = ( \
                 SELECT id FROM crawl_submissions \
                 WHERE state = 'queued' \
                    OR (state = 'processing' AND lease_until IS NOT NULL AND lease_until < NOW()) \
                 ORDER BY priority DESC, id ASC LIMIT 1 FOR UPDATE SKIP LOCKED \
             ) \
             RETURNING id, raw_target, source, priority, submitted_by_tg_uid, stage, meta, lease_until, attempts",
        )
        .bind(node_id)
        .bind(lease_secs.max(1).to_string())
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| {
            let id: i64 = r.get("id");
            let lease = TaskLease {
                task_id: id,
                owner_node: node_id.to_string(),
                lease_until: r.try_get("lease_until").ok().flatten(),
                attempts: r.try_get::<i32, _>("attempts").unwrap_or(0).max(0) as u32,
            };
            (
                lease,
                CrawlTask {
                    target: r.get("raw_target"),
                    source: CrawlSource::from_code(&r.get::<String, _>("source")),
                    priority: r.get("priority"),
                    submitted_by: r.get("submitted_by_tg_uid"),
                    stage: r.get("stage"),
                    meta: row_to_crawl_meta(r.get("meta")),
                },
            )
        }))
    }

    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE crawl_submissions SET lease_until = NOW() + ($3 || ' seconds')::interval \
             WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
               AND (lease_until IS NULL OR lease_until >= NOW())",
        )
        .bind(lease.task_id)
        .bind(&lease.owner_node)
        .bind(lease_secs.max(1).to_string())
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, reason: Option<&str>) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE crawl_submissions SET state = $3, reject_reason = $4, processed_at = NOW(), \
             lease_until = NULL, owner_node = NULL \
             WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
               AND (lease_until IS NULL OR lease_until >= NOW())",
        )
        .bind(lease.task_id)
        .bind(&lease.owner_node)
        .bind(state)
        .bind(reason)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

fn row_to_crawl_sync_change(r: &sqlx::postgres::PgRow) -> CrawlSyncChange {
    let kind: String = r.try_get("kind").unwrap_or_default();
    CrawlSyncChange {
        id: r.get("id"),
        subject_key: r.get("subject_key"),
        doc_id: r.get("doc_id"),
        message_id: r.try_get("message_id").ok().flatten(),
        kind: CrawlSyncChangeKind::from_code(&kind).unwrap_or(CrawlSyncChangeKind::Delete),
        payload: r.try_get("payload").ok().flatten(),
        dedupe_key: r.get("dedupe_key"),
        created_at: r.try_get("created_at").ok().flatten(),
        applied_at: r.try_get("applied_at").ok().flatten(),
    }
}

fn row_to_collector_node(r: &sqlx::postgres::PgRow) -> CollectorNode {
    CollectorNode {
        node_id: r.get("node_id"),
        capabilities: r.get("capabilities"),
        last_heartbeat: r.get("last_heartbeat"),
    }
}
