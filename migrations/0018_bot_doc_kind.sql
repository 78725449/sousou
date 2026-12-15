-- ============================================================================
-- 0018: bot doc kind — peer cards for bots (tg_peers.peer_type = 'bot')
--       so search results can filter by the 机器人 category.
-- ============================================================================

ALTER TABLE indexed_documents DROP CONSTRAINT IF EXISTS indexed_documents_doc_kind_check;
ALTER TABLE indexed_documents
    ADD CONSTRAINT indexed_documents_doc_kind_check
    CHECK (doc_kind IN ('channel','group','video','file','audio','photo','post','article','sticker','bot'));
