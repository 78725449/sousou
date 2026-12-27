//! `bots` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + BotsStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait BotsStore: Send + Sync {
    // --- 子 Bot 实例（父子 Bot：同一菜单/引擎/钱包，仅渠道身份独立） ---
    /// 按 bot_username 幂等写入；保留已有 created_at 与 total_queries。
    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance>;
    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>>;
    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>>;
    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>>;
    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool>;
    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool>;
    /// 记录资料巡检结果；漂移时同时设置 revenue_enabled=false。
    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool>;
    /// 近 `days` 天各 BOT 的去重活跃搜索用户数（key 为小写 bot_username）。
    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>>;
    /// 各 BOT 最后一条搜索任务的时间（key 为小写 bot_username）。
    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>>;
    /// 记录 BOT 实际处理了一次更新（最后活跃时间，节流由调用方负责）。
    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool>;
    /// 各 BOT 近 days 天的每日增长（活跃用户 / 搜索任务 / 曝光 / 点击），用于克隆 BOT 抽屉。
    async fn bot_daily_growth(
        &self,
        bot_username: &str,
        days: i32,
    ) -> Result<Vec<BotDailyGrowth>>;
    /// 跨所有渠道的最近搜索任务（用于按 bot_username 归因的每日增长聚合）。
    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>>;
    /// 已订阅日报的用户（user_preferences.digest_subscribed = true）。
    async fn list_digest_subscribers(&self) -> Result<Vec<i64>>;
    /// 统一事件按时间读取（用于按 bot_username 归因的每日增长聚合）。
    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>>;
}
