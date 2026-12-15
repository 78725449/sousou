-- ============================================================================
-- 0019: chat_type on group_settings ("group" | "channel") for Miniapp 群管 / 我的.
-- ============================================================================

ALTER TABLE group_settings
    ADD COLUMN IF NOT EXISTS chat_type TEXT NOT NULL DEFAULT 'group';
