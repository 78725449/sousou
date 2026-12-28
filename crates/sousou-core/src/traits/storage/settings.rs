//! `settings` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + SettingsStore + ...`。

use super::super::*;
use async_trait::async_trait;

/// `record_search_log` 的一条搜索日志（§5.3 T4：8 个位置参数收 struct；
/// 扩展字段见 [`SearchLogRecordExt`](crate::traits::SearchLogRecordExt)）。
pub struct SearchLogRecord<'a> {
    pub tg_user_id: Option<i64>,
    pub source_group_id: Option<i64>,
    pub bot_username: &'a str,
    pub query: &'a str,
    pub category: &'a str,
    pub result_count: usize,
    pub latency_ms: u64,
    pub chat_type: &'a str,
}

#[async_trait]
pub trait SettingsStore: Send + Sync {
    // --- Settings, audit trail, analytics ---
    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>>;
    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()>;
    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()>;
    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>>;
    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics>;
    /// 控制中心日序列：返回 `days` 个北京时间自然日的 `ConsoleDailyStat`（含今天，升序，
    /// 缺失日补零）。事实源只有 `search_logs` 与 `wallet_transactions`，只读现算。
    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>>;

    // --- Telemetry ---
    /// §5.3 T4：8 个参数收成 [`SearchLogRecord`]。
    async fn record_search_log(&self, record: &SearchLogRecord<'_>) -> Result<()>;
    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>>;
    /// 用户维度统一事件投影（读 `traffic_events`，按用户与时间窗口过滤；不新建事件流）。
    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>>;
    /// 批量取文档元数据（用户画像/已看状态回填分类与主体用）。
    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>>;
    /// 显式偏好（城市/领域/内容类型/语言/日报订阅）：可编辑、可清空。
    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>>;
    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference>;
    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()>;
    /// 用户会话游标（换一批/分页去重；后续多节点共享）。
    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>>;
    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession>;
}
