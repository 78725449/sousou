-- ============================================================================
-- 0012: group module settings (R-23) — welcome / captcha / shield words /
--       timed ads / bot menu config (JSONB, data-driven).
-- ============================================================================

ALTER TABLE group_settings
    ADD COLUMN IF NOT EXISTS welcome_config JSONB,
    ADD COLUMN IF NOT EXISTS captcha_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS shield_words TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN IF NOT EXISTS timed_ads JSONB,
    ADD COLUMN IF NOT EXISTS menu_config JSONB;
