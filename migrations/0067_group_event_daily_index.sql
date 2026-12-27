-- ============================================================================
-- 0067: TD-005 / C-4 —— 群组榜「今日消息数」真实计数所需的索引
--
-- `group_events` 已按 (bot_username, chat_id, event_key) 去重记录了每条群消息
-- （`event_key = 'msg:<telegram_message_id>'`，见 `handlers/message.rs`）。
-- 群组榜此前用「最近 3 天 indexed_documents 日均帖数」代理 daily_posts；
-- 改为按 `chat_id + created_at` 统计真实消息数，需要这条索引避免全表扫描。
-- ============================================================================

CREATE INDEX IF NOT EXISTS idx_group_events_chat_created
    ON group_events (chat_id, created_at);
