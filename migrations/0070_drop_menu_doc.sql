-- ============================================================================
-- 0070: 删掉 MenuDoc 页面树快照（docs/command-subject-contract.md §11 步骤 9）
--
-- §11「要删的」表：`menu_revisions` 整包 MenuDoc 快照 → 删表重建（新快照在
-- `revision` 表，见 0069_command_flow）；`menus.draft_doc` / `published_revision_id`
-- 也随 MenuDoc 一起废掉。
--
-- §5.2 数据迁移口径：138 页 / 387 按钮**不迁**；旧 `menu_revisions` 历史不迁；
-- 品牌三字段（`brand_name` / `official_channel` / `menu_button`）与
-- `bot_menu_bindings` 原样保留（品牌解析链不变）。
-- ============================================================================

DROP TABLE IF EXISTS menu_revisions;

ALTER TABLE menus DROP COLUMN IF EXISTS draft_doc;
ALTER TABLE menus DROP COLUMN IF EXISTS published_revision_id;
