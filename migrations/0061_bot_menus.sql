-- ============================================================================
-- 0061: menu orchestration v3 storage
-- - one menu per system BOT: draft + published pointer
-- - immutable-ish revision history (rollback appends a new revision)
-- - clone BOT stores its channel system BOT in parent_bot_username
-- ============================================================================

CREATE TABLE IF NOT EXISTS bot_menus (
    bot_username TEXT PRIMARY KEY,
    draft_doc JSONB NOT NULL DEFAULT '{}'::jsonb,
    published_revision_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by BIGINT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS bot_menu_revisions (
    id BIGSERIAL PRIMARY KEY,
    bot_username TEXT NOT NULL,
    version_no INT NOT NULL,
    doc JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ,
    published_by BIGINT,
    note TEXT NOT NULL DEFAULT '',
    UNIQUE (bot_username, version_no)
);

CREATE INDEX IF NOT EXISTS idx_bot_menu_revisions_bot_version
    ON bot_menu_revisions (bot_username, version_no DESC);

ALTER TABLE bot_instances
    ADD COLUMN IF NOT EXISTS parent_bot_username TEXT;
