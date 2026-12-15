-- ============================================================================
-- 0014: kind facets (R-15 follow-up) — data-driven content-kind chips.
-- The bot reads these rows from /api/dimensions instead of a hard-coded array.
-- ============================================================================

INSERT INTO facets (vertical, key, code, label, sort) VALUES
    ('video', 'kind', 'video',   '视频', 10),
    ('video', 'kind', 'photo',   '图片', 20),
    ('video', 'kind', 'audio',   '音频', 30),
    ('video', 'kind', 'file',    '文件', 40),
    ('video', 'kind', 'article', '文章', 50)
ON CONFLICT (vertical, key, code) DO NOTHING;
