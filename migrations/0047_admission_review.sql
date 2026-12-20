-- ============================================================================
-- 0047: 收录审核收敛 — admission_reviews 单一审核事实源、评级 G/F/E/D、内容独立评级
-- 旧观察期与旧 submission_reviews 数据按约定干净重置。
-- ============================================================================

DROP TABLE IF EXISTS submission_observation;
DROP TABLE IF EXISTS submission_reviews;
DROP TABLE IF EXISTS collection_tasks;
DROP TABLE IF EXISTS collection_sources;
DROP TABLE IF EXISTS federated_items;
DROP TABLE IF EXISTS keyword_snapshots;

CREATE TABLE IF NOT EXISTS admission_reviews (
    id BIGSERIAL PRIMARY KEY,
    chat_id BIGINT NOT NULL UNIQUE,
    chat_username TEXT,
    chat_title TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'channel' CHECK (kind IN ('channel', 'group')),
    origin TEXT NOT NULL DEFAULT 'user_submit',
    submitted_by BIGINT NOT NULL DEFAULT 0,
    member_count INT NOT NULL DEFAULT 0,
    bot_admin BOOLEAN NOT NULL DEFAULT FALSE,
    flow_status TEXT NOT NULL DEFAULT 'pending_review'
        CHECK (flow_status IN ('pending_review', 'pending_rating', 'approved', 'rejected', 'human_rejected', 'down')),
    tier TEXT NOT NULL DEFAULT '' CHECK (tier IN ('', 'D', 'E', 'F', 'G')),
    tier_since TIMESTAMPTZ,
    review_note TEXT NOT NULL DEFAULT '',
    reviewed_by BIGINT,
    reviewed_at TIMESTAMPTZ,
    source_bot_username TEXT NOT NULL DEFAULT '',
    ai_result JSONB NOT NULL DEFAULT '{}'::jsonb,
    human_result JSONB NOT NULL DEFAULT '{}'::jsonb,
    snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_admission_reviews_status
    ON admission_reviews (flow_status, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_admission_reviews_tier
    ON admission_reviews (tier, updated_at DESC);

-- 评级语义重置：G=浅收录、F=全量收录、E=新秀期满、D=预留。
ALTER TABLE tg_peers DROP CONSTRAINT IF EXISTS tg_peers_tier_check;
UPDATE tg_peers SET tier = '', tier_since = NULL;
ALTER TABLE tg_peers ALTER COLUMN tier SET DEFAULT '';
ALTER TABLE tg_peers
    ADD CONSTRAINT tg_peers_tier_check CHECK (tier IN ('', 'D', 'E', 'F', 'G'));

-- 内容独立评级字段；评分算法后续实现。
ALTER TABLE indexed_documents
    ADD COLUMN IF NOT EXISTS tier TEXT NOT NULL DEFAULT '';


-- 旧搜索任务台账的聚合/采集关联字段一并清理；搜索主链路不再依赖平行采集。
ALTER TABLE search_tasks DROP COLUMN IF EXISTS aggregation_state;
ALTER TABLE search_tasks DROP COLUMN IF EXISTS collection_task_id;
