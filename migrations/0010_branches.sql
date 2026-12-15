-- ============================================================================
-- 0010: branch normalization (R-11) — allow the `sticker` document kind and
--       keep the doc_kind CHECK in sync with DocKind (channel / group / video /
--       content: file|audio|photo|post|article / sticker).
-- ============================================================================

ALTER TABLE indexed_documents DROP CONSTRAINT IF EXISTS indexed_documents_doc_kind_check;
ALTER TABLE indexed_documents
    ADD CONSTRAINT indexed_documents_doc_kind_check
    CHECK (doc_kind IN ('channel','group','video','file','audio','photo','post','article','sticker'));