-- ============================================================================
-- 0046: 「克隆机器人」入口从「我的 → 克隆机器人」迁到首页根菜单最后一行
-- - 根菜单最后一行独占一个按钮（slot=4, sort=10），与其他根入口同树可编排；
-- - 用户克隆 BOT 点击同一节点时，交付层改写为主 BOT `/start <clone_bot token>` 深链；
-- - 幂等：已有根节点则复用并规范位置，清理旧的「我的」子节点与重复根节点。
-- ============================================================================

-- 1) 根菜单没有克隆入口时：把最早创建的子级克隆入口提升为根入口。
WITH candidate AS (
    SELECT id
    FROM menu_items
    WHERE parent_id IS NOT NULL
      AND kind = 'builtin'
      AND payload->>'page' = 'me_clone_bot'
    ORDER BY id ASC
    LIMIT 1
)
UPDATE menu_items m
SET parent_id = NULL,
    slot = 4,
    sort = 10,
    visibility = 'all',
    enabled = TRUE,
    updated_at = NOW()
FROM candidate c
WHERE m.id = c.id
  AND NOT EXISTS (
      SELECT 1 FROM menu_items r
      WHERE r.parent_id IS NULL
        AND r.kind = 'builtin'
        AND r.payload->>'page' = 'me_clone_bot'
  );

-- 2) 仍无根入口时：插入默认克隆入口。
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT NULL, 4, 10, '克隆机器人', '🤖', '', 'builtin', '{"page":"me_clone_bot"}'::jsonb
WHERE NOT EXISTS (
    SELECT 1 FROM menu_items r
    WHERE r.parent_id IS NULL
      AND r.kind = 'builtin'
      AND r.payload->>'page' = 'me_clone_bot'
);

-- 3) 规范根入口：最后一行首位、可见且启用（仅保留 id 最小的一条）。
DELETE FROM menu_items
WHERE parent_id IS NULL
  AND kind = 'builtin'
  AND payload->>'page' = 'me_clone_bot'
  AND id > (
      SELECT MIN(id) FROM menu_items r
      WHERE r.parent_id IS NULL
        AND r.kind = 'builtin'
        AND r.payload->>'page' = 'me_clone_bot'
  );

UPDATE menu_items
SET slot = 4,
    sort = 10,
    visibility = 'all',
    enabled = TRUE,
    updated_at = NOW()
WHERE parent_id IS NULL
  AND kind = 'builtin'
  AND payload->>'page' = 'me_clone_bot';

-- 4) 清理遗留的「我的 → 克隆机器人」子节点及其他非根克隆入口。
DELETE FROM menu_items
WHERE parent_id IS NOT NULL
  AND kind = 'builtin'
  AND payload->>'page' = 'me_clone_bot';