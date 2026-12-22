-- 0056: B01 共享索引目录（按节点保存各自 catalog；查询聚合 published splits 做剪枝/路由）
CREATE TABLE IF NOT EXISTS shared_index_catalogs (
    node_id TEXT NOT NULL,
    index_name TEXT NOT NULL,
    catalog JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (node_id, index_name)
);

CREATE INDEX IF NOT EXISTS idx_shared_index_catalogs_index
    ON shared_index_catalogs (index_name);
