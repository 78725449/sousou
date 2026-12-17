-- ============================================================================
-- 0033: 处置风险 — 统一举报与风险预警事件，增加警告状态与事件快照
-- ============================================================================

ALTER TABLE content_reports
    ADD COLUMN IF NOT EXISTS event_type TEXT NOT NULL DEFAULT 'report';

ALTER TABLE content_reports
    ADD COLUMN IF NOT EXISTS snapshot JSONB NOT NULL DEFAULT '{}'::jsonb;

ALTER TABLE content_reports DROP CONSTRAINT IF EXISTS content_reports_status_check;
ALTER TABLE content_reports
    ADD CONSTRAINT content_reports_status_check
    CHECK (status IN ('open', 'resolved', 'warned', 'dismissed'));

ALTER TABLE content_reports DROP CONSTRAINT IF EXISTS content_reports_event_type_check;
ALTER TABLE content_reports
    ADD CONSTRAINT content_reports_event_type_check
    CHECK (event_type IN ('report', 'risk_warning'));

CREATE INDEX IF NOT EXISTS idx_content_reports_event_status
    ON content_reports (event_type, status, created_at DESC);
