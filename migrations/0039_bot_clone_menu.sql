-- ============================================================================
-- 0039: 系统级 BOT「我的 → 克隆机器人」入口
-- - 用户级克隆 BOT 只在系统级 BOT 对话中通过该入口接收 @BotFather Token 创建
-- - 用户克隆 BOT 共享菜单树，但菜单渲染层会隐藏该入口防止继续克隆
-- ============================================================================

INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 4, 10, '克隆机器人', '🤖', '', 'builtin', '{"page":"me_clone_bot"}'::jsonb
FROM menu_items p
WHERE p.parent_id IS NULL
  AND p.kind = 'builtin'
  AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (
      SELECT 1 FROM menu_items c
      WHERE c.parent_id = p.id AND c.payload->>'page' = 'me_clone_bot'
  )
LIMIT 1;
