-- ============================================================================
-- 0023: peer operations — self-promo switch stored with the group's settings.
-- ============================================================================

ALTER TABLE group_settings
    ADD COLUMN IF NOT EXISTS self_promo_enabled BOOLEAN NOT NULL DEFAULT FALSE;
