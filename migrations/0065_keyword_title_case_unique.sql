-- 0065: M-12 —— keywords.title 的大小写不敏感唯一。
--
-- memory 后端 `upsert_keyword` 用 `eq_ignore_ascii_case` 查重（「BTC」和「btc」算同一条），
-- PG 只靠 `title TEXT UNIQUE`（区分大小写）：`BTC` 与 `btc` 会变成两条独立关键词。
-- `find_keyword` / `bump_keyword_search` 已按 `lower(title)` 比对，upsert 却用原始大小写，
-- 于是同词异写会在列表里重复、热度各记一份。
--
-- 做法：把 UNIQUE (title) 换成表达式唯一索引 `UNIQUE (lower(title))`，
-- `upsert_keyword` 用 `ON CONFLICT ((lower(title)))` 命中它。
-- 建索引前先把历史大小写重复合并掉（保留 id 最小的一行；其余 keyword_targets 重指向它后再删）。
-- 幂等：IF EXISTS / IF NOT EXISTS；重复执行安全。
--
-- 合并历史重复：1) 建 (dup_id, keep_id) 映射；2) 把无冲突的 targets 指到 keep；
-- 3) 删掉冲突的重复 targets（keep 名下已有同一 peer）；4) 重指向仍指向 dup 的（冲突已被删，
-- 理论上没有）；5) 删 dup keywords 行。

DROP TABLE IF EXISTS _kw_dup_map;
CREATE TEMP TABLE _kw_dup_map AS
SELECT dup.id AS dup_id, keep.id AS keep_id
FROM keywords dup
JOIN LATERAL (
    SELECT k.id FROM keywords k
    WHERE lower(k.title) = lower(dup.title)
    ORDER BY k.id
    LIMIT 1
) keep ON true
WHERE dup.id <> keep.id;

-- 1) 冲突的重复 targets（keep 已有同一 peer）先删
DELETE FROM keyword_targets kt
USING _kw_dup_map m
WHERE kt.keyword_id = m.dup_id
  AND EXISTS (
      SELECT 1 FROM keyword_targets x
      WHERE x.keyword_id = m.keep_id AND x.peer_id = kt.peer_id
  );

-- 2) 其余 targets 指到 keep
UPDATE keyword_targets kt
SET keyword_id = m.keep_id
FROM _kw_dup_map m
WHERE kt.keyword_id = m.dup_id;

-- 3) 删掉被合并的 keywords 行
DELETE FROM keywords k
USING (SELECT DISTINCT dup_id FROM _kw_dup_map) m
WHERE k.id = m.dup_id;

DROP TABLE _kw_dup_map;

ALTER TABLE keywords DROP CONSTRAINT IF EXISTS keywords_title_key;

CREATE UNIQUE INDEX IF NOT EXISTS idx_keywords_title_lower
    ON keywords (lower(title));
