-- 0054: D01 采集来源适配器
--   - crawl_submissions.meta        : 来源元数据（keyword / provider / discovery_link_id）
--   - discovery_links.provider      : 具体渠道标识（搜索 Bot / 搜索群 / 引擎名 / 上游主体）
-- 历史行的 source/provider/meta 均保持原值或空，不丢来源。

ALTER TABLE crawl_submissions
    ADD COLUMN IF NOT EXISTS meta JSONB NOT NULL DEFAULT '{}'::jsonb;

ALTER TABLE discovery_links
    ADD COLUMN IF NOT EXISTS provider TEXT NOT NULL DEFAULT '';

CREATE INDEX IF NOT EXISTS idx_discovery_links_source_provider
    ON discovery_links (source, provider, harvest_state);
