-- ============================================================================
-- 0013: search log fields (R-25) — branch / section / result source / bot profile.
-- ============================================================================

ALTER TABLE search_logs
    ADD COLUMN IF NOT EXISTS branch TEXT NOT NULL DEFAULT 'all',
    ADD COLUMN IF NOT EXISTS section TEXT NOT NULL DEFAULT 'own',
    ADD COLUMN IF NOT EXISTS result_source TEXT NOT NULL DEFAULT 'own',
    ADD COLUMN IF NOT EXISTS bot_profile TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS position INT;
