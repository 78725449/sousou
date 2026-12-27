//! Bot 测试脚手架：构造 `BotRuntimeContext`、`NoReward` 等替代实现。

use std::sync::Arc;

use sousou_core::{BotEndpointConfig, BotProfileMode};
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;

use crate::context::BotRuntimeContext;

pub(crate) async fn test_ctx(preview: bool) -> (BotRuntimeContext, Arc<MemoryStorage>) {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let ctx = BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "t".into(),
            username: "test_bot".into(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine,
        group_prefixes: vec![],
        public_base_url: None,
        withdraw_min_cents: 0,
        payment: None,
        action_sessions: Arc::new(crate::actions::PendingActionSessions::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0,
        brand: crate::brand::Brand::default(),
        owner_tg_uid: None,
        env_bot_usernames: vec![],
        preview,
        pinned_menu_id: None,
    };
    (ctx, storage)
}

pub(crate) struct NoReward;

#[async_trait::async_trait]
impl crate::actions::RewardCheckPort for NoReward {
    async fn user_display_name(&self, _uid: i64) -> Option<String> { None }
    async fn user_bio(&self, _uid: i64) -> Option<String> { None }
    async fn channel_member(&self, _channel: &str, _uid: i64) -> Option<bool> { None }
}
