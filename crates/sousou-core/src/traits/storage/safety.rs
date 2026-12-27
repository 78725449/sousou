//! `safety` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + SafetyStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait SafetyStore: Send + Sync {
    // --- Blacklist & Safety ---
    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool>;
    /// Which of these peers a blacklist rule covers, in one round trip (search checks every
    /// candidate's peer; one query per candidate cost up to a second per search).
    async fn blacklisted_peers(&self, peers: &[(i64, Option<String>)]) -> Result<std::collections::HashSet<i64>> {
        let mut out = std::collections::HashSet::new();
        for (id, uname) in peers {
            if self.is_peer_blacklisted(*id, uname.as_deref()).await? {
                out.insert(*id);
            }
        }
        Ok(out)
    }
    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()>;
    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>>;

    // --- Group Settings & Viral Flywheel ---
    async fn upsert_group_settings(&self, settings: &GroupSettings) -> Result<()>;
    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>>;
    /// Every group/channel the bot has taken over (admin console list).
    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>>;
    /// 按公开用户名查找 Bot 设置（主体 join key：peer.username ↔ group_settings.chat_username）。
    async fn find_group_settings_by_username(&self, username: &str) -> Result<Option<GroupSettings>> {
        let key = crate::peer_identity::normalize_public_username(username);
        if key.is_empty() {
            return Ok(None);
        }
        Ok(self.list_group_settings().await?.into_iter().find(|g| {
            g.chat_username
                .as_deref()
                .is_some_and(|u| crate::peer_identity::normalize_public_username(u) == key)
        }))
    }
    /// 某位用户的「我的群频道」：按其 owner_tg_uid 列出已绑定的群组/频道。
    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>>;
}
