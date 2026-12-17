# Bot 菜单与交互契约（2026-12-17）

## 数据源与结构

- Bot 主菜单由数据库 `menu_items` 表驱动，禁用硬编码增删一级按钮。
- 字段：`slot`（所在行，0 起）→ `sort`（行内顺序）→ `id`（兜底）；`icon` + `label` 组成按钮文案；`enabled=false` 的按钮不下发；`visibility` 支持 `all` / `private`。
- 支持的 `kind`：
  - `hot_keywords` → `menu|hot`（热搜榜）
  - `category_list` → `menu|discover`（发现领域）
  - `ranking_index` → `menu|rank`（排行榜总览）
  - `ranking_board` → `rank|<payload.board>`（直达指定榜单，`board` ∈ `newcomer|channel|group|video`）
  - `page` → `menu|help`（帮助首页）
  - `action` → `payload.action` ∈ `me|earn|add_to_group|add_to_channel`
- 默认种子（`migrations/0017` + `0034`，内存 fallback 同样内置）：
  - 第 1 行：`🔥 热搜` | `🧭 发现`
  - 第 2 行：`🏆 排行榜` | `👤 我的`
  - 第 3 行：`🤝 帮助` | `🎁 赚钱`
  - 第 4 行：`➕ 添加到群组` | `➕ 添加到频道`

## 排行榜（Bot）

- 总览固定四榜，顺序与图标：`⭐ 新秀榜` → `📣 频道榜` → `👥 群组榜` → `🎉 内容榜`（`ranking_defs.key` 分别为 `newcomer / channel / group / video`）。
- 旧版三榜（`most_active_group / hot_updating_channel / new_quality`）由迁移 `0034_bot_menu_rank_cleanup.sql` 删除；`ordered_ranking_defs` 亦只取四榜，避免遗留数据泄漏到 Bot。
- 总览每榜展示前 3 条并给出四榜切换按钮；`rank|<key>` 详情展示前 10 条，前 5 条提供直达搜索按钮；返回 `menu|rank` / `menu|home`。
- 文案与顺序来自 `ranking_defs` / `ranking_snapshots`，Bot 不写死榜单名称或假数据。

## 后台菜单编排（BOT 管理 `#bots`）

- 接口：`GET /api/admin/menu-items`、`POST /api/admin/menu-items`（新增 / 更新）、`DELETE /api/admin/menu-items/{id}`。
- 页面顶部工具条：状态选择器 → 搜索框 → 搜索 → 刷新 → `＋ 添加按钮`。
- 列表：拖拽排序 / 按钮 / 点击动作 / 位置 / 可见性 / 状态开关 / 操作（编辑、删除）；拖拽排序按每行 2 个按钮重新排布 `slot/sort`。
- 新增与编辑弹窗支持：文案、图标、点击动作（含四榜直达）、所在行、行内顺序、可见范围、启用状态。
- 保存即生效：Bot 每次 `/start` 与返回主菜单都会重新读取 `menu_items`，无需重启。