//! `traffic` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + TrafficStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait TrafficStore: Send + Sync {
    // --- Unified ad catalog (6 SOSO kinds) & order state machine ---
    /// 统一关键词流量/库存特征快照；未验证指标不在此臆造。
    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot>;
    /// 统一漏斗事件入口（曝光/点击/到达/加入/验证/退出等）；广告不再走独立事件表。
    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()>;
    /// 读取统一事件（按任务/订单过滤）；用于任务时间线与漏斗核验。
    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>>;
    /// 批量签发统一流量令牌（`traffic_tokens`）。
    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()>;
    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>>;
    /// 原子消费单次令牌；校验过期与使用状态；用户绑定由调用方按 purpose 校验。
    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>>;
    /// 按 purpose + target_ref 反查最近的有效令牌（邀请链接/验证挑战/互推目标）。
    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>>;
}
