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

- 页面无顶部工具栏容器：进入 `#bots` 直接显示手机预览与右侧配置面板。
- 左侧仿 Telegram 手机预览（深色聊天界面）：
  - 头部：返回、蓝色 Bot 头像、`SOSO 搜搜` + 月活副标题、搜索/菜单图标；点击标题回根菜单；底部输入栏
  - 聊天气泡：`/start` 发出气泡 + Bot 消息卡片；卡片顶部为**引用块**：引用名称固定 `超级管理员`，引用内容为当前消息引用的命令/文本（根菜单为 `/start`）
  - **引用规则**：`内联变化` 导航时引用内容保持不变；点击 `下条打开` 模式的按钮进入新消息时，引用内容更新为该按钮文案
  - 文本区域在上、Inline Keyboard 按钮区在下；**每行最多 5 个按钮，行数不限**；1 个独占整行，2–5 个按列等宽自适应（3/4/5 列自动缩小字号与内边距）
  - 左键单击按钮选中并在右侧配置点击行为；左键双击或点 `›` 进入下一层；手机返回按钮逐级返回
  - 长按按钮（约 250ms）拖拽：ghost 跟随指针，落点行高亮/插入线；拖到未满 5 个的行 → 加入该行共享宽度；拖到空行/行间或已满 5 个的行 → 新建独占整行的按钮行
  - **右键菜单（所有能力都收敛到右键菜单）**：
    - 右键按钮：`编辑按钮文案`（按钮内出现输入框，修改图标+文案）、`在右侧添加按钮`、`在下方创建按钮`、`创建内部按钮`、`编辑当前层文本`、`打开此层`（容器时）、`返回上一级`/`回到根菜单`（有上级时）、`删除按钮`
    - 右键文本区域：`编辑菜单文本`（原地出现文本域修改菜单文本/根欢迎语）、`在当前层下方创建按钮`、`创建内部按钮`、`返回上一级`、`回到根菜单`
    - 右键空白处：`在当前层创建按钮（整行）`、`创建内部按钮`、`返回上一级`、`回到根菜单`
    - 编辑输入框失去焦点或 Enter（文本域 Ctrl+Enter）自动保存，Esc 取消
  - 停用节点淡化并标注「停用」；内置动态页显示「正文由 Bot 实时生成」
- 右侧面板（与手机区域同高，固定操作区）：
  - **不显示文案/菜单文本编辑框**（文字编辑在手机屏幕内右键完成），顶部提示右键直接编辑
  - `点击后` 选择器：
    - `内联变化`（`payload.mode` 缺省 / `inline`）：点击后编辑当前消息为下一层（`edit_message_text`），引用内容不变
    - `下条打开`（`payload.mode = "new_message"`）：点击后发送一条新消息展示目标页（`send_message`），引用内容更新为按钮文案
    - `打开链接`（`kind = "url"` / `webapp` + `payload.url`）：按钮直接为 URL / WebApp 按钮，点击由 Telegram 直接打开链接
  - 前两种模式下显示 `点击行为`（动作目标：自定义子菜单 / 内置动态页面 / 指定榜单 / 快捷动作 / 热搜 / 发现 / 排行榜）及对应内置页/榜单/动作字段；`打开链接` 时显示 `目标链接`
  - 快捷动作包含：我的、赚钱、群组管理、频道管理、添加到群组、添加到频道
  - 所有配置项平铺展示（右侧面板无任何折叠项）：`可见范围`、`启用该按钮` 直接与点击模式/点击行为并排显示
  - 修改自动保存（输入防抖，选择/勾选即时保存；状态显示「待保存 / 保存中 / 已自动保存」）
  - 操作按钮均在右侧面板内：`＋ 右侧添加`（同一行并在选中按钮后，行满 5 个自动新建整行）、`＋ 下方创建`（选中行下方新建整行）、`＋ 内部创建`（在选中节点内部创建子按钮并进入该层）、`进入此层`、`删除`（二次确认并级联）
  - 新建按钮默认 `新按钮` / `🔹` / `submenu`，创建后自动选中并在手机中显示；在叶子上创建内部按钮会自动把该节点切换为自定义子菜单
- 根菜单欢迎文本：存储于 `app_settings.bot_menu_root_text`，接口 `GET/POST /api/admin/menu-root`；Bot `/start` / 返回首页优先使用该文本，留空回退内置 `START_WELCOME`。
- 保存即生效：Bot 每次渲染菜单都会实时读取 `menu_items`，无需重启。

## 真实预览（所见即所得）

- 手机屏幕中的文本和按钮**不是前端拼出来的占位**，而是直接调用 Bot 的真实渲染函数：
  - 接口：`GET /api/admin/menu-preview`（根菜单）/ `GET /api/admin/menu-preview?node_id=<id>`（节点页）
  - 根菜单返回：`text`（实际欢迎语：`bot_menu_root_text` 或内置 `START_WELCOME`）+ `fixed_rows`（真实固定入口行：WebApp / 拉我进群 / 内联搜索）+ `menu_button`（仅配置了 https `PUBLIC_BASE_URL` 时的常驻菜单按钮文案）
  - 节点页返回：`text`（内置动态页的真实输出或节点 `body_text`）+ `rows`（真实 Inline Keyboard：树子按钮 + 返回，或内置页默认键盘）
  - 复用函数：`sousou_bot::handlers::preview_menu_root` / `preview_menu_node`，与 Bot 线上渲染同源（`start_fixed_rows` / `configured_menu_rows` / `render_menu_node`）
- 预览中固定入口按钮（拉我进群 / 试试内联搜索 / WebApp）标记为只读（`data-real`），右键提示不可编排；可编排按钮来自 `menu_items`。
- 手机头部显示真实 Bot 用户名（来自 `/api/menu.bot_username`）；不再显示虚构月活、虚构时间、虚构底部标签。
- 预览用户为匿名管理员（uid=0），因此「我的」等动态页中的余额/群数显示为 0，属于真实空数据渲染结果。
- 编辑保存（`persistNode` / 根欢迎语保存）后会重新请求预览接口刷新屏幕。

## Bot 点击模式运行时

- `payload.mode = "new_message"` 的节点（含快捷叶子节点如热搜/排行榜/动作）经 `menu|node|<id>` 回调渲染后发送新消息；其余 `inline` 仍编辑当前消息。
- `url`/`webapp` 节点直接生成 Telegram URL / WebApp 内联按钮，不经过 Bot 回调。
- `payload.mode` 仅允许 `inline` | `new_message`（后台 API 校验）。
- `action = group_manage` → 群组管理（`me|assets|group`）；`action = channel_manage` → 频道管理（`me|assets|channel`）。
