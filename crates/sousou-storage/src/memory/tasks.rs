//! `tasks` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl TasksStore for MemoryStorage {
    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask> {
        let now = Utc::now();
        let mut row = task.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.status.trim().is_empty() {
            row.status = "running".to_string();
        }
        if row.filters.is_null() {
            row.filters = serde_json::json!({});
        }
        if row.expires_at.is_none() {
            row.expires_at = Some(now + Duration::hours(24));
        }
        row.created_at = Some(task.created_at.unwrap_or(now));
        row.updated_at = Some(now);
        self.search_tasks.write().push(row.clone());
        Ok(row)
    }

    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>> {
        Ok(self
            .search_tasks
            .read()
            .iter()
            .find(|t| t.id == id)
            .cloned())
    }

    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        Ok(self
            .search_tasks
            .read()
            .iter()
            .rev()
            .find(|t| t.query_token == token)
            .cloned())
    }

    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>> {
        let needle = q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let mut rows: Vec<SearchTask> = self
            .search_tasks
            .read()
            .iter()
            .filter(|t| status.is_none_or(|s| t.status == s))
            .filter(|t| entry_kind.is_none_or(|s| t.entry_kind == s))
            .filter(|t| {
                needle.as_ref().is_none_or(|n| {
                    t.keyword.to_lowercase().contains(n)
                        || t.user_name.to_lowercase().contains(n)
                        || t.chat_title.to_lowercase().contains(n)
                        || t.bot_username.to_lowercase().contains(n)
                })
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>> {
        let mut rows: Vec<SearchTask> = self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.tg_user_id == Some(tg_user_id))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool> {
        let mut rows = self.search_tasks.write();
        if let Some(row) = rows.iter_mut().find(|t| t.id == id) {
            row.query_token = token.to_string();
            row.updated_at = Some(Utc::now());
            return Ok(true);
        }
        Ok(false)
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
        let now = Utc::now();
        let mut rows = self.search_tasks.write();
        let Some(row) = rows.iter_mut().find(|t| t.id == id) else {
            return Ok(false);
        };
        row.status = status.to_string();
        row.result_count = result_count;
        row.latency_ms = latency_ms;
        if message_id.is_some() {
            row.message_id = message_id;
        }
        row.error = error.to_string();
        row.updated_at = Some(now);
        if matches!(status, "done" | "failed") {
            row.finished_at = Some(now);
        }
        Ok(true)
    }

    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>> {
        let mut rows: Vec<SearchTaskEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.search_task_id == Some(task_id))
            .map(|e| SearchTaskEvent {
                id: e.id,
                task_id,
                kind: e
                    .meta
                    .get("legacy_kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&e.event_type)
                    .to_string(),
                payload: e.meta.clone(),
                created_at: e.occurred_at,
            })
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64> {
        let cutoff = Utc::now() - Duration::seconds(window_secs.max(1));
        Ok(self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.tg_user_id == Some(tg_user_id))
            .filter(|t| chat_id.is_none_or(|c| t.chat_id == c))
            .filter(|t| t.created_at.map(|at| at >= cutoff).unwrap_or(false))
            .count() as i64)
    }

    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64> {
        let cutoff = Utc::now() - Duration::seconds(window_secs.max(1));
        Ok(self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.chat_id == chat_id)
            .filter(|t| t.created_at.map(|at| at >= cutoff).unwrap_or(false))
            .count() as i64)
    }

    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        if let Some(key) = job.dedupe_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(existing) = rows
                .iter()
                .find(|j| j.dedupe_key.as_deref() == Some(key))
            {
                return Ok(existing.clone());
            }
        }
        let mut row = job.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.bot_username.trim().is_empty() {
            return Err(SousouError::Storage("bot job requires bot_username".into()));
        }
        if row.job_kind.trim().is_empty() {
            return Err(SousouError::Storage("bot job requires job_kind".into()));
        }
        if row.state.trim().is_empty() {
            row.state = "queued".to_string();
        }
        if row.payload.is_null() {
            row.payload = serde_json::json!({});
        }
        row.created_at = Some(now);
        row.updated_at = Some(now);
        rows.push(row.clone());
        Ok(row)
    }

    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool> {
        let key = dedupe_key.trim();
        if key.is_empty() {
            return Ok(false);
        }
        Ok(self
            .bot_jobs
            .read()
            .iter()
            .any(|j| j.dedupe_key.as_deref() == Some(key)))
    }

    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize> {
        Ok(self
            .bot_jobs
            .read()
            .iter()
            .filter(|j| {
                j.chat_id == chat_id
                    && j.job_kind == job_kind
                    && j.created_at.is_some_and(|t| t >= since)
                    && template.map_or(true, |tpl| {
                        j.payload.get("template").and_then(|v| v.as_str()) == Some(tpl)
                    })
            })
            .count())
    }

    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>> {
        let now = Utc::now();
        let lease_until = now + Duration::seconds(lease_secs.max(30));
        let mut rows = self.bot_jobs.write();
        let mut idxs: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                j.bot_username == bot_username
                    && j.run_at <= now
                    && (j.state == "queued"
                        || (j.state == "processing"
                            && j.lease_until.map(|u| u <= now).unwrap_or(true)))
            })
            .map(|(i, _)| i)
            .collect();
        idxs.sort_by(|&a, &b| {
            rows[a]
                .run_at
                .cmp(&rows[b].run_at)
                .then(rows[a].id.cmp(&rows[b].id))
        });
        idxs.truncate(limit.max(1));
        let mut out = Vec::with_capacity(idxs.len());
        for idx in idxs {
            let row = &mut rows[idx];
            row.state = "processing".to_string();
            row.attempts += 1;
            row.lease_owner = Some(owner.to_string());
            row.lease_until = Some(lease_until);
            row.updated_at = Some(now);
            out.push(row.clone());
        }
        Ok(out)
    }

    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        let Some(row) = rows.iter_mut().find(|j| j.id == id) else {
            return Ok(false);
        };
        // S-1 租约围栏：只有持有当前租约的 owner 才能结束任务（与 pg 侧 `lease_owner = $2` 一致）。
        if row.lease_owner.as_deref() != Some(owner) {
            return Ok(false);
        }
        row.state = state.to_string();
        row.last_error = error.to_string();
        row.lease_owner = None;
        row.lease_until = None;
        row.updated_at = Some(now);
        if matches!(state, "done" | "failed") {
            row.finished_at = Some(now);
        }
        Ok(true)
    }

    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        let Some(row) = rows.iter_mut().find(|j| j.id == id) else {
            return Ok(false);
        };
        // S-1 租约围栏：只允许当前 lease owner 重排任务。
        if row.lease_owner.as_deref() != Some(owner) {
            return Ok(false);
        }
        row.state = "queued".to_string();
        row.run_at = now + Duration::seconds(delay_secs.max(1));
        row.lease_owner = None;
        row.lease_until = None;
        row.updated_at = Some(now);
        Ok(true)
    }

    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool> {
        let mut rows = self.group_events.write();
        let key = (bot_username.to_string(), chat_id, event_key.to_string());
        if rows.contains_key(&key) {
            return Ok(false);
        }
        rows.insert(key, Utc::now());
        Ok(true)
    }

    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>> {
        if chat_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = self.group_events.read();
        let mut out: HashMap<i64, i64> = HashMap::new();
        for ((_, chat_id, event_key), at) in rows.iter() {
            // 只数群消息事件（`msg:<id>`），其它 event_key（欢迎/验证等）不算消息。
            if !event_key.starts_with("msg:") || *at < since || !chat_ids.contains(chat_id) {
                continue;
            }
            *out.entry(*chat_id).or_insert(0) += 1;
        }
        Ok(out)
    }

}
