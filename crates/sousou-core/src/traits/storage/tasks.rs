//! `tasks` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + TasksStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait TasksStore: Send + Sync {
    // --- 任务管理：用户搜索任务台账、交互事件、通用出站任务与群事件去重 ---
    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask>;
    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>>;
    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>>;
    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>>;
    /// 任务中心：按用户（tg_user_id）查最近搜索任务台账。
    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>>;
    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool>;
    async fn complete_search_task(
        &self,
        id: i64,
        status: &str,
        result_count: i32,
        latency_ms: i64,
        message_id: Option<i32>,
        error: &str,
    ) -> Result<bool>;
    /// 任务时间线：读取统一 `traffic_events` 中该任务的记录（只读投影）。
    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>>;
    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64>;
    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64>;
    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob>;
    /// 通知资格链去重预检：同一事件身份是否已入队（最终仍由唯一约束兜底）。
    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool>;
    /// 通知频控：某用户自 `since` 起入队的 notify 任务数（可按模板过滤）。
    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize>;
    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>>;
    /// S-1：`owner` 是租约围栏——只有当前持有该任务租约的 worker 才能结束/重排它。
    /// 租约被接管（`lease_owner` 变成别人）后，旧 owner 的 finish/retry 必须不生效（返回 false）。
    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool>;
    /// S-1：同 `finish_bot_job`，`owner` 用于租约围栏。
    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool>;
    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool>;
    /// C-4（TD-005）：按会话统计 `since` 之后的真实群消息数（`group_events` 里 `msg:*` 事件）。
    ///
    /// 只有接入 Bot 群管的会话才有记录：返回 `HashMap<chat_id, 计数>`，缺键 = 没有记录
    /// （调用方回退旧的 `indexed_documents` 代理值，不把「没接入」当成 0 条消息）。
    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>>;
}
