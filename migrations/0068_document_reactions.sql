-- ============================================================================
-- 0068: C-3 —— 消息 reaction 计数（`indexed_documents.reactions`）
--   Bot API `message_reaction_count` 给频道帖的匿名 reaction 总数（绝对值）；
--   `message_reaction` 给普通群/频道的单用户增删（按 delta 累加）。
-- ============================================================================

ALTER TABLE indexed_documents
    ADD COLUMN IF NOT EXISTS reactions INTEGER NOT NULL DEFAULT 0;
