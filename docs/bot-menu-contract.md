# Bot 菜单与交互契约（2026-12-18 更新：多级菜单树）

## 数据源与结构

- Bot 主菜单是一棵树，数据来自 `menu_items` 表（不再只有一层）。
- 字段：
  - `parent_id`：`NULL` 表示 `/start` 根菜单；否则挂到父节点下（任意层级）
  - `slot`（所在行，0 起）→ `sort`（行内顺序）→ `id`（兜底）
  - `icon` + `label`：按钮文案
  - `body_text`：自定义子菜单正文（`kind=submenu`，支持 Telegram HTML）
  - `kind` + `payload`：节点行为（见下）
  - `visibility`：`all` / `private`；`enabled=false` 不向 Bot 下发
- 支持的 `kind`：
  - `submenu`：自定义子菜单页，显示 `body_text` + 子节点按钮；无子节点时只显示正文
  - `builtin`：内置动态页面（`payload.page` 取值见 `console.rs::BUILTIN_MENU_PAGES`），正文由 Bot 实时生成；若节点配置了子节点，则键盘改用树里的子按钮
  - `hot_keywords` / `category_list` / `ranking_index`：热搜榜 / 发现领域 / 排行榜总览
  - `ranking_board`：直达指定榜单（`payload.board` ∈ `newcomer|channel|group|video`）
  - `action`：快捷动作（`me|earn|add_to_group|add_to_channel`）
  - `url` / `webapp`：外链 / 小程序入口（`payload.url` 必须 `https://`）
  - `page`：旧版帮助页兼容
- 删除节点会级联删除全部后代（PostgreSQL 外键 `ON DELETE CASCADE`；内存 fallback 显式递归删除）。

## Bot 运行时

- 根菜单在 `/start` 与 `menu|home` 时读取 `parent_id IS NULL` 的启用节点。
- 子菜单回调统一为 `menu|node|<id>`：
  - `submenu`：渲染 `body_text` + 子节点键盘 + `🔙 返回`（父节点；根节点子页返回 `menu|home`）。
  - `builtin`：调用内置渲染器；无子节点时保留渲染器默认键盘（动态按钮如分享、金额、周报开关等不丢失）；有子节点时改为树键盘 + 返回。
  - 叶子快捷节点（热搜/发现/排行榜/榜单/我的等）保持既有回调。
- 旧的回调（`menu|me` / `menu|help` / `menu|earn` / `me|overview` / `me|marketing` / `me|recharge` / `me|growth` / `me|invite`）优先解析到树中对应 `builtin` 节点，保证旧消息里的返回按钮也能回到可编排的菜单树。
- 默认种子（`migrations/0017` + `0034` + `0035`，内存 fallback 同构）：
  - 根菜单：`🔥热搜 / 🧭发现 / 🏆排行榜 / 👤我的 / 🤝帮助 / 🎁赚钱 / ➕添加到群组 / ➕添加到频道`
  - 「我的」下挂：营销中心（→ 6 类广告子菜单 / 充值 / 历史账单 / 营销优惠码）、充值（→ USDT / Okpay）、邀请好友、搜搜增长台、群组管理、频道管理
  - 「帮助」下挂：搜索教程、收录教程、群主管理、增长曝光、常用命令、官方公告、联系客服
  - 「赚钱」下挂：一键分享赚 USDT、邀请好友、个人简介奖励、昵称奖励、关注官方频道、添加到群组
- 排行榜固定四榜：`⭐ 新秀榜 / 📣 频道榜 / 👥 群组榜 / 🎉 内容榜`（旧三榜定义由 `0034` 清理）。

## 后台可视化设计器（BOT 管理 `#bots`）

- 左侧仿手机屏幕预览：
  - 顶部状态栏 / Bot 聊天头 / 消息气泡 / Inline Keyboard 按钮真实排布（按 `slot` 分行、`sort` 排序）
  - 单击按钮选中并在右侧编辑；双击或点 `›` 进入下一层
  - 顶部面包屑 `/start › 我的 › 营销中心` 与手机内返回按钮用于回退层级
  - 拖拽按钮调整同层顺序（按每行 2 个重新编排 `slot/sort`）；右侧也提供上移/下移、所在行/行内顺序输入
  - `＋ 添加子按钮` / `＋ 根按钮` 打开表单：文案、图标、类型、正文、内置页、榜单、动作、URL、位置、可见性、启用
  - 停用节点在预览中淡化并带「停用」标记；内置动态页显示「正文由 Bot 实时生成」提示
- 右侧节点面板：
  - 展示节点 ID、完整层级路径、启用状态
  - 可编辑：文案、图标、节点类型（子菜单/内置页/指定榜单/快捷动作/外链/WebApp/热搜/发现/排行榜）、子菜单正文、内置页选择、榜单/动作/URL、可见范围、位置、启用
  - `保存节点` / `＋ 添加子按钮` / `进入此层` / `上移` / `下移` / `删除`
- 接口：
  - `GET /api/admin/menu-items` / `POST /api/admin/menu-items` / `DELETE /api/admin/menu-items/{id}`
  - 校验：kind 白名单、builtin page 白名单、ranking_board/action/url payload、parent 存在且不得形成环
- 保存即生效：Bot 每次渲染菜单都会实时读取 `menu_items`，无需重启。