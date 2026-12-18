-- ============================================================================
-- 0038: 用户自建子 Bot（父子 Bot）实例契约
-- - 共用主 Bot 的菜单树 / PageView / SearchEngine / 钱包；本表只保存渠道身份和资料约束
-- - bot_username 仍是主键；bot_id 为 Telegram 数字 ID（便于归因与检索）
-- - owner_tg_uid 即运维口径里的“来源”，bot 本身即“渠道”
-- - token_cipher 使用 BOT_TOKEN_ENC_KEY 加密，token_masked 仅用于后台显示
-- - profile_aligned / profile_drift / revenue_enabled 由资料巡检维护
-- ============================================================================

ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS bot_id BIGINT;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS owner_tg_uid BIGINT;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS bot_name TEXT NOT NULL DEFAULT '';
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS token_cipher TEXT NOT NULL DEFAULT '';
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS profile_aligned BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS profile_drift JSONB NOT NULL DEFAULT '[]'::jsonb;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS revenue_enabled BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS last_profile_check_at TIMESTAMPTZ;
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ NOT NULL DEFAULT NOW();
ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS last_seen_at TIMESTAMPTZ;

CREATE UNIQUE INDEX IF NOT EXISTS bot_instances_bot_id_uidx
    ON bot_instances (bot_id) WHERE bot_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS bot_instances_owner_idx
    ON bot_instances (owner_tg_uid) WHERE owner_tg_uid IS NOT NULL;
