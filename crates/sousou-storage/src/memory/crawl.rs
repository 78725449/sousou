//! `crawl` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl CrawlStore for MemoryStorage {
    async fn enqueue_crawl_task(&self, task: CrawlTask) -> Result<bool> {
        let key = crawl_target_key(&task.target);
        let mut q = self.crawl_queue.write();
        if let Some(row) = q.iter_mut().find(|r| crawl_target_key(&r.task.target) == key) {
            // 排队中/处理中不重复入队；已结束（indexed/failed/rejected）的目标可重新入队，
            // 例如人工通过后把浅采任务升级为 full 全量采集。
            if row.state == "queued" || row.state == "processing" {
                return Ok(false);
            }
            row.task = task;
            row.state = "queued".to_string();
            row.owner_node = None;
            row.lease_until = None;
            row.attempts = 0;
            self.seen_targets.insert(key, true);
            return Ok(true);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        q.push(CrawlQueueRow {
            id,
            task,
            state: "queued".to_string(),
            owner_node: None,
            lease_until: None,
            attempts: 0,
        });
        q.sort_by(|a, b| b.task.priority.cmp(&a.task.priority).then(a.id.cmp(&b.id)));
        self.seen_targets.insert(key, true);
        Ok(true)
    }

    async fn get_crawl_checkpoint(&self, subject_key: &str) -> Result<Option<CrawlCheckpoint>> {
        Ok(self.crawl_checkpoints.get(subject_key).map(|c| c.clone()))
    }

    async fn upsert_crawl_checkpoint(&self, checkpoint: &CrawlCheckpoint, lease: Option<&TaskLease>) -> Result<bool> {
        if let Some(lease) = lease {
            if !self.crawl_lease_valid(lease) {
                return Ok(false);
            }
        }
        let mut cp = checkpoint.clone();
        cp.updated_at = Some(Utc::now());
        cp.pending_gaps = merge_crawl_gaps(&cp.pending_gaps, std::iter::empty());
        self.crawl_checkpoints.insert(cp.subject_key.clone(), cp);
        Ok(true)
    }

    async fn append_crawl_sync_change(&self, change: &CrawlSyncChange) -> Result<CrawlSyncChange> {
        let mut rows = self.crawl_sync_changes.write();
        if let Some(existing) = rows.iter().find(|c| c.dedupe_key == change.dedupe_key) {
            return Ok(existing.clone());
        }
        let mut saved = change.clone();
        saved.id = self.next_crawl_sync_change_id.fetch_add(1, Ordering::Relaxed);
        saved.created_at = Some(Utc::now());
        saved.applied_at = None;
        rows.push(saved.clone());
        Ok(saved)
    }

    async fn list_pending_crawl_sync_changes(&self, subject_key: &str, limit: usize) -> Result<Vec<CrawlSyncChange>> {
        let mut out: Vec<CrawlSyncChange> = self
            .crawl_sync_changes
            .read()
            .iter()
            .filter(|c| c.subject_key == subject_key && c.applied_at.is_none())
            .cloned()
            .collect();
        out.sort_by_key(|c| c.id);
        out.truncate(limit);
        Ok(out)
    }

    async fn list_crawl_sync_deletions(&self, subject_key: &str) -> Result<Vec<CrawlSyncChange>> {
        let mut out: Vec<CrawlSyncChange> = self
            .crawl_sync_changes
            .read()
            .iter()
            .filter(|c| c.subject_key == subject_key && c.kind == CrawlSyncChangeKind::Delete)
            .cloned()
            .collect();
        out.sort_by_key(|c| c.id);
        Ok(out)
    }

    async fn mark_crawl_sync_changes_applied(&self, subject_key: &str, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let now = Utc::now();
        let mut rows = self.crawl_sync_changes.write();
        let mut marked = 0usize;
        for row in rows.iter_mut() {
            if row.subject_key == subject_key && ids.contains(&row.id) && row.applied_at.is_none() {
                row.applied_at = Some(now);
                marked += 1;
            }
        }
        Ok(marked)
    }

    async fn purge_crawl_sync_changes(&self, older_than_days: i64) -> Result<usize> {
        let cutoff = Utc::now() - chrono::Duration::days(older_than_days.max(0));
        let mut rows = self.crawl_sync_changes.write();
        let before = rows.len();
        rows.retain(|c| {
            let Some(created) = c.created_at else { return true };
            if created >= cutoff {
                return true; // 未过期，保留
            }
            // 过期后只删「已应用」的：未应用变更若被删掉就会丢失事件。
            c.applied_at.is_none()
        });
        Ok(before - rows.len())
    }

    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode> {
        let mut rows = self.collector_nodes.write();
        let now = Utc::now();
        if let Some(existing) = rows.iter_mut().find(|n| n.node_id == node_id) {
            existing.capabilities = capabilities.to_vec();
            existing.last_heartbeat = Some(now);
            return Ok(existing.clone());
        }
        let node = CollectorNode {
            node_id: node_id.to_string(),
            capabilities: capabilities.to_vec(),
            last_heartbeat: Some(now),
        };
        rows.push(node.clone());
        Ok(node)
    }

    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>> {
        let mut rows: Vec<CollectorNode> = self.collector_nodes.read().clone();
        rows.sort_by(|a, b| b.last_heartbeat.cmp(&a.last_heartbeat));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>> {
        let now = Utc::now();
        let lease_until = now + Duration::seconds(lease_secs.max(1));
        let mut q = self.crawl_queue.write();
        let idx = q.iter().position(|r| {
            r.state == "queued"
                || (r.state == "processing" && r.lease_until.is_some_and(|t| t < now))
        });
        if let Some(i) = idx {
            let row = &mut q[i];
            row.state = "processing".to_string();
            row.owner_node = Some(node_id.to_string());
            row.lease_until = Some(lease_until);
            row.attempts += 1;
            self.crawl_finished_at
                .insert(crawl_target_key(&row.task.target), now);
            let lease = TaskLease {
                task_id: row.id,
                owner_node: node_id.to_string(),
                lease_until: Some(lease_until),
                attempts: row.attempts as u32,
            };
            return Ok(Some((lease, row.task.clone())));
        }
        Ok(None)
    }

    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool> {
        let now = Utc::now();
        let mut q = self.crawl_queue.write();
        let Some(row) = q.iter_mut().find(|r| r.id == lease.task_id) else {
            return Ok(false);
        };
        if row.state != "processing" || row.owner_node.as_deref() != Some(lease.owner_node.as_str()) {
            return Ok(false);
        }
        if row.lease_until.is_some_and(|t| t < now) {
            return Ok(false);
        }
        row.lease_until = Some(now + Duration::seconds(lease_secs.max(1)));
        Ok(true)
    }

    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, _reason: Option<&str>) -> Result<bool> {
        let now = Utc::now();
        let mut q = self.crawl_queue.write();
        let Some(row) = q.iter_mut().find(|r| r.id == lease.task_id) else {
            return Ok(false);
        };
        // 租约围栏：只有当前持有未过期租约的节点可回写结果；过期/被接管的旧节点结果作废。
        if row.state != "processing" || row.owner_node.as_deref() != Some(lease.owner_node.as_str()) {
            return Ok(false);
        }
        if row.lease_until.is_some_and(|t| t < now) {
            return Ok(false);
        }
        row.state = state.to_string();
        row.owner_node = None;
        row.lease_until = None;
        self.crawl_finished_at
            .insert(crawl_target_key(&row.task.target), now);
        Ok(true)
    }

}
