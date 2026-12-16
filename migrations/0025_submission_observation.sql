-- ============================================================================
-- 0025: 收录观察期 — 申请进入 observing，记录 3 天观察与自动裁决。
-- ============================================================================

ALTER TABLE submission_reviews DROP CONSTRAINT IF EXISTS submission_reviews_status_check;
ALTER TABLE submission_reviews
    ADD CONSTRAINT submission_reviews_status_check
    CHECK (status IN ('pending', 'observing', 'approved', 'rejected'));

CREATE TABLE IF NOT EXISTS submission_observation (
    submission_id   BIGINT PRIMARY KEY REFERENCES submission_reviews(id) ON DELETE CASCADE,
    started_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_checked_at TIMESTAMPTZ,
    sample_posts    INT NOT NULL DEFAULT 0,
    metric_score    DOUBLE PRECISION NOT NULL DEFAULT 0,
    decision_source TEXT NOT NULL DEFAULT '',
    decided_at      TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_submission_observation_open
    ON submission_observation (decided_at) WHERE decided_at IS NULL;
