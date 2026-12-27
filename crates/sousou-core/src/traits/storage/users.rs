//! `users` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + UsersStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait UsersStore: Send + Sync {
    // --- Admin console: ledger ---
    /// 用户列表用：有搜索记录的用户、搜索次数与最近搜索时间。
    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>>;
    /// 每个用户在最近一次搜索/提交记录中使用的 Bot（渠道）。
    async fn list_user_channels(&self) -> Result<HashMap<i64, String>>;
    async fn list_user_bans(&self) -> Result<Vec<UserBan>>;
    /// 读取单个用户的有效封禁（仅 active=true 返回 Some）。
    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>>;
    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan>;
}
