//! `ops` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl OpsStore for MemoryStorage {
    async fn acquire_publish_lock(
        &self,
        lock_key: &str,
        owner: &str,
        ttl_secs: i64,
    ) -> Result<Option<PublishLock>> {
        let now = Utc::now();
        let mut locks = self.publish_locks.lock();
        if let Some(existing) = locks.get(lock_key) {
            if existing.expires_at > now && existing.owner != owner {
                return Ok(None);
            }
        }
        let acquired_at = locks
            .get(lock_key)
            .filter(|l| l.owner == owner && l.expires_at > now)
            .map(|l| l.acquired_at)
            .unwrap_or(now);
        let fence = self.publish_fence.fetch_add(1, Ordering::Relaxed);
        let lock = PublishLock {
            lock_key: lock_key.to_string(),
            owner: owner.to_string(),
            fence,
            acquired_at,
            expires_at: now + chrono::Duration::seconds(ttl_secs.clamp(1, 86_400)),
        };
        locks.insert(lock_key.to_string(), lock.clone());
        Ok(Some(lock))
    }

    async fn release_publish_lock(&self, lock_key: &str, owner: &str) -> Result<bool> {
        let mut locks = self.publish_locks.lock();
        if locks.get(lock_key).is_some_and(|l| l.owner == owner) {
            locks.remove(lock_key);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn get_publish_lock(&self, lock_key: &str) -> Result<Option<PublishLock>> {
        let now = Utc::now();
        let locks = self.publish_locks.lock();
        Ok(locks
            .get(lock_key)
            .filter(|l| l.expires_at > now)
            .cloned())
    }

    async fn begin_publish(&self, run: &PublishRunSummary) -> Result<()> {
        self.ingest_metrics.lock().record_begin(run);
        Ok(())
    }

    async fn finalize_publish(
        &self,
        run: &PublishRunSummary,
        checkpoint: Option<&CrawlCheckpoint>,
        samples_ms: &[u64],
        lease: Option<&TaskLease>,
    ) -> Result<IngestMetrics> {
        if let Some(lease) = lease {
            if !self.crawl_lease_valid(lease) {
                return Err(SousouError::Crawler(
                    "crawl task lease lost; publish checkpoint rejected".into(),
                ));
            }
        }
        if let Some(cp) = checkpoint {
            let mut cp = cp.clone();
            cp.updated_at = Some(Utc::now());
            cp.pending_gaps = merge_crawl_gaps(&cp.pending_gaps, std::iter::empty());
            self.crawl_checkpoints.insert(cp.subject_key.clone(), cp);
        }
        let mut metrics = self.ingest_metrics.lock();
        metrics.record_finalize(run, samples_ms);
        Ok(metrics.clone())
    }

    async fn fail_publish(&self, publish_id: &str, error: &str) -> Result<IngestMetrics> {
        let mut metrics = self.ingest_metrics.lock();
        metrics.record_failure(publish_id, error);
        Ok(metrics.clone())
    }

    async fn finish_crawl_task(&self, task: &CrawlTask, state: &str, _reason: Option<&str>) -> Result<()> {
        let key = crawl_target_key(&task.target);
        let mut q = self.crawl_queue.write();
        match q.iter_mut().find(|x| crawl_target_key(&x.task.target) == key) {
            Some(row) => {
                row.task = task.clone();
                row.state = state.to_string();
                row.owner_node = None;
                row.lease_until = None;
            }
            None => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                q.push(CrawlQueueRow {
                    id,
                    task: task.clone(),
                    state: state.to_string(),
                    owner_node: None,
                    lease_until: None,
                    attempts: 0,
                });
            }
        }
        self.seen_targets.insert(key.clone(), true);
        self.crawl_finished_at.insert(key, Utc::now());
        Ok(())
    }

    async fn requeue_stale_crawls(&self, older_than_hours: i64, limit: usize) -> Result<usize> {
        let now = Utc::now();
        let cutoff = now - Duration::hours(older_than_hours.max(0));
        let mut q = self.crawl_queue.write();
        let mut n = 0;
        for row in q.iter_mut() {
            if n >= limit || !row.task.target.starts_with('@') {
                continue;
            }
            let at = self
                .crawl_finished_at
                .get(&crawl_target_key(&row.task.target))
                .map(|t| *t)
                .unwrap_or(now);
            let due = match row.state.as_str() {
                // 刷新抓取只向前增量；失败的 full 任务保持 full 重试。
                "indexed" | "failed" => at < cutoff || (older_than_hours == 0 && at <= now),
                "processing" => row.lease_until.is_some_and(|t| t < now) || at < now - Duration::hours(1),
                _ => false,
            };
            if due {
                if row.state == "indexed" {
                    row.task.stage = "shallow".to_string();
                }
                row.state = "queued".to_string();
                row.owner_node = None;
                row.lease_until = None;
                n += 1;
            }
        }
        q.sort_by(|a, b| b.task.priority.cmp(&a.task.priority).then(a.id.cmp(&b.id)));
        Ok(n)
    }

    async fn list_submissions(&self, limit: usize) -> Result<Vec<(i64, CrawlTask, String)>> {
        let q = self.crawl_queue.read();
        Ok(q.iter().take(limit).map(|r| (r.id, r.task.clone(), r.state.clone())).collect())
    }

    async fn list_crawler_accounts(&self) -> Result<Vec<CrawlerAccount>> {
        Ok(self.accounts.iter().map(|a| a.value().clone()).collect())
    }

    async fn upsert_crawler_account(&self, account: &CrawlerAccount) -> Result<()> {
        self.accounts.insert(account.id.clone(), account.clone());
        Ok(())
    }

    async fn list_rate_limit_budgets(&self) -> Result<Vec<RateLimitBudget>> {
        Ok(self.rate_limit_budgets.read().values().cloned().collect())
    }

    async fn try_claim_rate_limit_budget(
        &self,
        key: &str,
        owner: &str,
        lease_until: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimitBudget>> {
        let mut map = self.rate_limit_budgets.write();
        let entry = map.entry(key.to_string()).or_insert_with(|| RateLimitBudget {
            key: key.to_string(),
            status: "healthy".to_string(),
            ..Default::default()
        });
        if entry.status.eq_ignore_ascii_case("flood_wait")
            && entry.flood_wait_until.is_none_or(|until| until <= now)
        {
            entry.status = "healthy".to_string();
            entry.flood_wait_until = None;
        }
        if entry.in_flood_wait(now)
            || entry.status.eq_ignore_ascii_case("banned")
            || entry.status.eq_ignore_ascii_case("disabled")
            || !entry.lease_free(now)
        {
            return Ok(None);
        }
        entry.owner = Some(owner.to_string());
        entry.lease_until = Some(lease_until);
        entry.updated_at = Some(now);
        Ok(Some(entry.clone()))
    }

    async fn update_rate_limit_budget_usage(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let mut map = self.rate_limit_budgets.write();
        let Some(row) = map.get_mut(&budget.key) else {
            return Ok(false);
        };
        if row.owner.as_deref() != Some(expected_owner) {
            return Ok(false);
        }
        row.window_day = budget.window_day;
        row.window_count = budget.window_count;
        row.last_used_at = budget.last_used_at;
        row.updated_at = Some(Utc::now());
        Ok(true)
    }

    async fn release_rate_limit_budget(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let mut map = self.rate_limit_budgets.write();
        let Some(row) = map.get_mut(&budget.key) else {
            return Ok(false);
        };
        if row.owner.as_deref() != Some(expected_owner) {
            return Ok(false);
        }
        row.owner = None;
        row.lease_until = None;
        row.status = budget.status.clone();
        row.cooldown_until = budget.cooldown_until;
        row.flood_wait_until = budget.flood_wait_until;
        row.window_day = budget.window_day;
        row.window_count = budget.window_count;
        row.last_used_at = budget.last_used_at;
        row.updated_at = Some(Utc::now());
        Ok(true)
    }

    async fn update_rate_limit_budget_limits(
        &self,
        key: &str,
        status: &str,
        cooldown_until: Option<DateTime<Utc>>,
        flood_wait_until: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let mut map = self.rate_limit_budgets.write();
        let entry = map.entry(key.to_string()).or_insert_with(|| RateLimitBudget {
            key: key.to_string(),
            status: "healthy".to_string(),
            ..Default::default()
        });
        entry.status = status.to_string();
        entry.cooldown_until = cooldown_until;
        entry.flood_wait_until = flood_wait_until;
        entry.updated_at = Some(Utc::now());
        Ok(())
    }

    async fn get_adapter_health(&self, adapter_key: &str) -> Result<Option<AdapterHealth>> {
        Ok(self.adapter_health.read().get(adapter_key).cloned())
    }

    async fn list_adapter_health(&self) -> Result<Vec<AdapterHealth>> {
        let mut out: Vec<AdapterHealth> = self.adapter_health.read().values().cloned().collect();
        out.sort_by(|a, b| a.adapter_key.cmp(&b.adapter_key));
        Ok(out)
    }

    async fn begin_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterCallDecision> {
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        Ok(adapter_health_on_begin(health, node_id, policy, now))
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
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        adapter_health_on_finish(health, node_id, success, error, policy, now);
        Ok(health.clone())
    }

    async fn reset_adapter_health(
        &self,
        adapter_key: &str,
        node_id: &str,
    ) -> Result<AdapterHealth> {
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        adapter_health_reset(health, node_id, Utc::now());
        Ok(health.clone())
    }

    async fn find_stale_resident_peers(&self, inactive_days: i64) -> Result<Vec<TgPeer>> {
        let cutoff = Utc::now() - Duration::days(inactive_days);
        Ok(self
            .peers
            .iter()
            .filter(|p| {
                p.resident_account_id.is_some()
                    && p.last_message_at.map(|t| t < cutoff).unwrap_or(true)
            })
            .map(|p| p.value().clone())
            .collect())
    }

}
