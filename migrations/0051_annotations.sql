-- 0051: 统一标注层（Annotation Layer，P0-0）
-- 同一 (subject_type, subject_id, key) 只允许一条 active；旧值保留为 superseded 历史。
CREATE TABLE IF NOT EXISTS annotations (
    id BIGSERIAL PRIMARY KEY,
    subject_type TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value JSONB NOT NULL,
    confidence DOUBLE PRECISION NOT NULL DEFAULT 1.0,
    source TEXT NOT NULL,
    source_version TEXT NOT NULL DEFAULT '',
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_annotations_active
    ON annotations (subject_type, subject_id, key) WHERE status = 'active';
CREATE INDEX IF NOT EXISTS idx_annotations_subject
    ON annotations (subject_type, subject_id);
CREATE INDEX IF NOT EXISTS idx_annotations_key_status
    ON annotations (key, status);
