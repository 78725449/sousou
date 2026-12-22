-- 0052: SubjectCollector（Bot 管理员增量采集）权限快照与采集状态
ALTER TABLE group_settings ADD COLUMN IF NOT EXISTS bot_permissions JSONB NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE group_settings ADD COLUMN IF NOT EXISTS collector_state TEXT NOT NULL DEFAULT 'inactive';
ALTER TABLE group_settings ADD COLUMN IF NOT EXISTS collector_verified_at TIMESTAMPTZ;
