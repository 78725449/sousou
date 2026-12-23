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
  - `hot_keywords` / `category_list` / `ranking_index`：热搜榜 / 发现更多（页面名；根菜单按钮仍为 `🧭 发现`，见 `docs/discover-more-slot-contract.md`） / 群频道榜（四榜 tab 同页切换，默认新秀榜）
  - `ranking_board`：直达指定榜单（`payload.board` ∈ `newcomer|channel|group|video`；也接受完整状态串 `board:sub:sort:minor:page`）
  - `action`：快捷动作（`me|earn|add_to_group|add_to_channel`）
  - `url` / `webapp`：外链 / 小程序入口（`payload.url` 必须 `https://`）
  - `page` 已收口（不再作为可新建 kind）：迁移 `0060_retire_page_menu_kind.sql` 将历史 `kind='page'` 节点转为 `builtin` + `payload.page='help'`；后台 schema/选择器与新建/编辑 API 均不再接受 `page`；Bot 渲染层仅保留旧节点临时兜底。
- 删除节点会级联删除全部后代（PostgreSQL 外键 `ON DELETE CASCADE`；内存 fallback 显式递归删除）。

## Bot 运行时

- 根菜单在 `/start` 时读取 `parent_id IS NULL` 的启用节点。
- 菜单回调统一为 `m:<menu_hash>:<node_id>`（版本化，hash 不匹配时刷新 `/start`）：
  - `submenu`：渲染 `body_text` + 子节点键盘 + `🔙 返回`（父节点；根节点子页返回根菜单）。
  - `builtin`：调用内置渲染器；无子节点时保留渲染器默认键盘（动态按钮如分享、金额、周报开关等不丢失）；有子节点时追加树键盘 + 返回。
  - `capability`：直接生成 `a:<capability_id>[:<args>]`；Ready 调用真实能力，Planned 由 `planned_page()` 统一渲染“筹备中 + 🏠 首页”。
  - `url` / `webapp` / `action(add_to_group|add_to_channel)` 直接输出外链按钮，不经过回调。
- 旧 maotan 回调（`me| / earn| / help| / menu| / rank| / w| / p|`）已不再解析；旧消息按钮点击仅返回回调应答。
- **唯一保留的旧回调边界**：`s|<qid>|...` 搜索会话分页（旧消息已签发的按钮）；新签发一律 `s:<qid>:...`；该边界只用于 Telegram 已发消息，不是内部双轨。
- **克隆机器人页（2026-12-19 对齐参考版）**：根菜单最后一行 `🤖 克隆机器人` 打开 `me_clone_bot`（参考文案：`➕ 克隆{品牌}机器人：` + 能力/收益/资料守卫说明 + 快捷创建 `点击此处` + BotFather 手动步骤 + 头像提示），页面不再有「开始克隆」按钮，也不再有第二层提示页；`点击此处` / `@BotFather` / `/newbot` / `@当前Bot` / `/setuserpic` 均为内嵌链接变量（`sub_bot::clone_bot_page_vars`）。私聊转发 BotFather Token 消息或粘贴纯 Token 自动进入克隆绑定，无需先进入 PendingInput。
- 默认种子（`migrations/0017` + `0034` + `0035` + `0036` + `0037` + `0046`，内存 fallback 同构）：
  - 根菜单（SOSO 采集版 4 行 × 2 列 + 最后一行）：`🔥热搜 / 🧭发现 / 🏆群频道榜 / 👤我的 / 🤝帮助 / 🎁赚钱 / 👥群组管理 / 📣频道管理`；第 5 行独占 `🤖克隆机器人`。系统级 BOT 点击直达 `me_clone_bot`；用户克隆 BOT 点击由交付层改写为主 BOT `/start <clone_bot token>` 深链（详见 `docs/sub-bot-contract.md`）。
  - 「我的」下挂：营销中心（→ 6 类广告能力 / 充值 / 历史账单 / 营销优惠码）、充值（→ USDT / Okpay）、邀请好友（→ 佣金账单/下级列表/申请提现/今日邀请排行榜/红利计划）、{brand}增长台、群组管理、频道管理
  - 「帮助」下挂：搜索教程、收录教程、群主管理、增长曝光、常用命令、官方公告、联系客服、营销中心、赚钱
  - 「赚钱」下挂：一键分享赚 USDT、邀请好友、个人简介奖励、昵称奖励、关注官方频道、添加到群组
  - 群组/频道管理页：资产按钮（`g:<chat>:view`）与 `➕ 添加新群组/新频道 ↗` 由 `render_me_assets` 动态渲染，不挂静态子节点。
  - 未实现的广告/邀请/Okpay/付费放大/Botgram 等按钮一律为 `kind=capability` 的 Planned 能力节点，不再写 `即将上线` 文案。
- **群频道榜 / 四榜（2026-12-19 对齐）**：固定四榜同页展示，`⭐ 新秀榜 / 📣 频道榜 / 👥 群组榜 / 🎉 内容榜` 四个 tab 同一行（当前选中加 `✓`，默认新秀榜）；点击 tab 通过 `a:ranking.board:<board>:<sub>:<sort>:<minor>:<page>` 实时切换（后台编排与真实 Bot 走同一能力预览）。选中内容榜时展示 `🎉 内容总榜`，五类内容子榜 `🎬 视频 / 🖼️ 图片 / 🎧 音乐 / 💬 消息 / 📁 文件` **向上展开在四榜 tab 行上方**（成为键盘首行）；点击子榜切换为 `🎬 视频榜` 等（再点内容榜 tab 回到总榜）。其余榜单不显示内容子行，四榜 tab 即首行。
  - 控制行固定在最后一行：`🆕 最新`（默认 `sort=rel` 综合排序，但按钮显示“最新”；切换后 `sort=new`，按钮变 `♻️ 综合`，两态互斥）→ `🔞 过滤`（`minor=1` 排除 NSFW，激活后显示 `🔄 过滤`）→ `下一页`（仅当筛选排序后总页数 > 当前页才出现，每页 10 条）→ `🏠 返回首页`（`a:nav.start`，恒显）。
  - 榜单数据唯一来源：新秀/频道/群组读 `ranking_snapshots`；内容总榜及五类子榜读 `sousou_core::build_content_boards`（与 `/api/rankings` 的 `content_boards`、后台「内容索引」同源，只取已收录 active 内容，最多 50 条）。
  - 搜索关键词结果页控制行同样在 `最新/综合`、`过滤` 之后追加 `下一页`（仅 `has_next_page` 时）与 `🏠 返回首页`（恒显）；搜索页第一行分类默认全部展开，榜单页分类仅在选中内容榜后展开。
  - 赚钱首页不再重复渲染动态 `🎁 一键分享赚 USDT ↗` URL 行；分享入口只保留菜单树子节点（`一键分享赚 USDT → earn_share`）。

## 后台可视化设计器（BOT 管理 `#bots`）— v3 同源编排工作台（2026-12-18）

> 目标：后台编排不是另一套渲染，而是与 Telegram **同一个 PageView 渲染器** 的只读镜像 + 菜单树编辑器 + 同源消息模拟器。面板紧凑贴合屏幕，不堆说明文字。

- **唯一 schema**：`GET /api/admin/orchestration-schema` 返回
  - `capabilities`（来自 `sousou_bot::capabilities::CAPABILITIES`，含 `arg_spec` 参数规格）
  - `builtin_pages`（来自 `sousou_bot::pages::BUILTIN_PAGES`）
  - `boards`、`actions`、`special_kinds`、`kinds`、`click_modes`、`brand`、`menu_button_text`、`bot_username`
  - `reply_keyboard`（来自 `handlers::REPLY_KEYBOARD`）、`input_field_placeholder`、`commands`（来自 `commands::COMMANDS`）
  - 前端 `admin.js` 不再硬编码任何页面/榜单/动作/能力/命令/主菜单清单。
- **左侧手机 = Telegram 同构渲染**：
  - 根菜单渲染 `/api/admin/menu-preview` 返回的 `rows`；节点页渲染 `?node_id=` 的 `rows`；动态/系统按钮（自动返回、热搜词、时间窗等）只读可模拟。
  - 模拟消息：输入框（占位展开态 `🔍 输入关键词搜索...` / 收起态 `输入消息...`）支持直接输入文本并按 Enter 发送，走 `POST /api/admin/bot-simulate`（与线上 Bot 同一 `PageView` / `SearchEngine`）：
    - `/start` `/help` `/cancel` 与 `commands.rs` 注册命令；
    - ReplyKeyboard 文本（`🏠 首页` / `🧭 发现` / `👤 我的`）反向路由到对应能力页；
    - 关键词搜索返回真实 `render_search_page` 结果（不写搜索日志）。
  - 输入栏完全对齐 Telegram 客户端布局：左侧 BotMenuButton（文案来自品牌配置 `brand_menu_button`，默认 `{英文}发现`）+ 附件；右侧**合并态（收起键盘）3 个按钮**（展开键盘 / 表情 / 麦克风），**展开态隐藏表情按钮**（仅收起键盘 / 麦克风）；展开态显示 `ReplyKeyboardMarkup` 行（`🏠 首页` / `🧭 发现` / `👤 我的`），点击等效发送按钮文本；键盘状态记忆在 `localStorage`。附件/表情/麦克风/资料页「消息·静音·更多」是 TG 客户端原生 UI，点击只提示、不伪造配置。
  - 顶部头像与标题点击进入 **Bot 资料页**：手机内渲染资料页预览（头像、名称、@username、简介、描述、打开应用、客户端按钮），右侧面板编辑资料（见 `docs/bot-profile-contract.md`）。顶部广告位为 Telegram Ads（Sponsored Message），不属于 Bot API 配置，因此不进入编排器。
  - `ButtonSpec.node_id` → `MenuPreviewButton.node_id` 标记菜单来源；点击选中、双击/`›` 打开、长按 250ms 拖拽（每行最多 5 个，落点高亮/插入线）。停用按钮在编辑器末尾以「停用」行展示。
  - 右键菜单（全部能力入口，手机内直接完成）：按钮（编辑文案、右侧添加、下方创建、创建内部按钮、预览此页、复制、启用/停用、可见范围切换、编辑当前层文本、打开此层、返回/回根、删除）；文本区（编辑菜单文本、创建按钮）；真实按钮（模拟能力页/打开链接/打开节点）；模拟态（返回编排）；资料页（返回聊天、保存并应用）。
- **右侧面板（与手机同高，紧凑、平铺无折叠）**：
  - 未选中按钮（根层）：**根欢迎语**（回显当前真实欢迎语；未自定义时只读回显内置内容、编辑即覆盖；中文变量色块 `{品牌} {英文} {频道} {备用}` 与正文高亮同色、点击插入）、**预览身份 UID**、**快速定位按钮**、**左下角按钮**（只读展示品牌配置下的 BotMenuButton 文案）。
  - 选中按钮（仅 3 个分区）：`按钮标题`（emoji + 文案共用一个输入框，实时拆分为 icon/label 并更新手机）、`点击后`（触发方式 内联变化/下条打开/打开链接 + 单一动作目标 optgroup 选择器，能力参数按 `arg_spec` 生成）、`页面正文`（回显当前真实正文；未自定义时只读回显内置正文，编辑即覆盖并可「恢复内置」，变量色块与正文同色）。
  - 已移除底部操作区与「可见性与状态」分区：启停、可见范围切换在手机右键菜单完成，删除/复制/创建也在右键菜单与顶部快速操作中。
  - 说明文字收敛为字段旁的 `?` **正圆**帮助按钮：点击在按钮旁弹出，点击其他区域/Esc 自动消失。
  - 全部改动自动保存（输入防抖 450–600ms；右上角「待保存 / 保存中 / 已自动保存」）。
- **根菜单欢迎文本**：存储 `app_settings.bot_menu_root_text`（`GET/POST /api/admin/menu-root`）；右侧保存原始模板，左侧显示后端同源渲染结果；留空回退内置欢迎语。
- **v3.3 交互补充（2026-12-18）**：
  - 模拟输入框键入 `/` 调起可见命令（`BOT_SCHEMA.commands` 中 `scope=private`），支持前缀过滤、点击发送、↑↓ 高亮、Tab 补全、Enter 发送当前项、Esc 关闭；列表样式与 TG 对齐（左对齐）。
  - 输入任意非空内容自动折叠展开的 ReplyKeyboard（保留输入焦点与光标），键盘图标切回展开态。
  - 预览身份固定为 `uid=88888888` / `name=用户88888888`（所有 menu-preview 与 bot-simulate 请求），界面不再显示 UID 输入。
  - 手机高度随视口（`calc(100vh - 132px)`，页面无外层滚动）、列宽 450px；聊天/资料区域支持鼠标滚轮滚动，内容不被 flex 压缩。
  - 右侧面板不内滚，弹性分配：根欢迎语与页面正文编辑器（`is-grow`）填满剩余高度，无底部大片留白；节点编辑区首行 = 按钮标题 + 触发方式同行，动作目标（可搜索下拉 `createSearchableSelect`，fixed 弹层搜索过滤）独占一行。
  - 左下角 BotMenuButton（`.phone-bot-chip`）可直接左键选中、双击打开 `/feed` MiniApp、右键编辑/恢复；右侧编辑其标题模板（自动保存到品牌配置 `brand_menu_button`）并展示只读点击目标（`📱 打开 MiniApp · /feed · setChatMenuButton`）；根面板不再显示静态「左下角按钮」行。
- **v3.4 细化（2026-12-18）**：
  - 节点编辑区「按钮标题」与「触发方式」等宽各占 50%；「动作目标」保持独占一行。
  - 动作目标可搜索下拉：被选中选项的说明以内嵌浅色文本显示在选择器触发器内（选项名后，仅选中后显示）；下拉列表只显示选项名称；不再渲染 `.bot-target-meta` 信息卡，仅保留可交互的能力参数、URL 配置与「前往配置 →」链接。
  - Bot 资料页统一到对话页面板逻辑：右侧只显示 Bot API 可编辑的 Bot 名称（setMyName）/ 简介（setMyShortDescription）/ 描述（setMyDescription）三个字段；移除重复标题、只读边界徽章与脚注；简介/描述使用与页面正文相同的变量高亮编辑器 + `{品牌}/{英文}/{频道}/{备用}` 色块 + 字符计数 + 恢复默认；700ms 防抖自动保存（复用 `saveState`），不再有独立的「保存并应用」按钮。手机资料预览保留视觉结构，标签简化为「简介 / 描述」，不显示技术方法名。

- **v3.9 编排布局（2026-12-18）**：
  - 模拟手机屏幕严格 9:16（`aspect-ratio: 9 / 16`），设计器高度改为 `calc(100vh - 84px)` 并把 BOT 页底部内边距收紧至 24px，充分利用底部空间且页面不产生外层滚动；右侧面板与手机同高（顶底对齐）。
  - 修复点击动态按钮后画面跳动/丢失引用标题：实时预览与编排态始终保留用户发出的消息气泡与引用块（`超级管理员 / 指令`）——TG 中点击内联按钮是原地 `editMessageText`，原消息的作者/引用/位置不会丢失；实时预览只替换 bot 卡片正文与按钮，卡片继续贴底对齐输入栏上方（不跳动、不丢标题）。
- **v3.8 编辑器内 HTML 格式识别（2026-12-18）**：
  - 保留默认模板与动态输出中的 `<b>/<i>/<code>` 等 Telegram HTML 标签（它们决定 TG 的加粗/斜体/等宽显示，不清理）。
  - Token 编辑器自身按同一白名单把标签解析为行内格式 DOM（加粗/斜体/下划线/删除线/等宽/代码块/引用/链接/换行），不再向操作者显示标签符号；保存时序列化回规范 Telegram HTML 并转义普通文本，变量 token 仍输出 `{key}`。手机预览与编辑器、真实 TG 三处表现一致。
- **v3.7 编排预览与按钮交互（2026-12-18）**：
  - 模板保留 Telegram HTML 标签（`<b>/<i>/<code>/<a>`）——它们是 TG 加粗/斜体/等宽/链接的唯一依据；手机预览不再粗暴剥离标签，而是按 Telegram HTML 白名单渲染为对应 DOM（`strong/em/code/a`），后台看到的排版与 TG 一致。
  - 按钮一致化：**单击就是执行点击**，点击后右侧面板同步显示该按钮的内容（容器/内置/特殊页面按钮单击即进入该页面并选中；能力节点单击选中并在手机实时打开能力页；URL 直接打开）。移除双击展开旧约定、移除手机内文本/按钮双击编辑、移除右键「编辑按钮文案 / 编辑当前层文本 / 编辑菜单文本」及对应 inline 编辑实现。
  - 去除独立的「模拟预览」模式与空白右侧面板：真实动态按钮（时间窗、分类、榜单等）与输入消息直接调用真实后端渲染器（`/api/admin/menu-preview`、`/api/admin/bot-simulate`，只读无副作用），在同一手机内以「实时页面 / 消息测试」展示，右侧面板保持当前编排编辑；手机头部提供「↩ 编排」退出，正文只读且不再出现“模拟”字样。
  - BotMenuButton 单击选中并在右侧编辑，右键可打开 MiniApp（不再使用双击）。
- **v3.5 正文 Token 模板与根菜单两条消息（2026-12-18）**：
  - 页面正文升级为「行内 Token 模板」：`{变量}` 在编辑器中是 `contenteditable=false` 彩色胶囊（前置文字/后置文字可编辑、变量不可编辑但可整体删除移动）；配置变量显示系统设置的实际内容（未配置显示变量名），动态变量完整显示该变量在当前页面的实时内容（保留换行与全部文本，不截断；空/无结果显示变量名）。
  - 底部变量栏：配置变量色块显示实际内容（未配置显示变量名）；动态变量沿用「＋ 动态变量」按钮弹出列表（定义名 + 说明），点击即插入编辑器并完整显示实时内容。节点动态变量值从 `menu-preview` 的 `body_vars` 注入。
  - 后端新增 `body_vars.rs`（配置/动态变量注册表、默认模板、单遍解析、作用域校验）与 `PageView.body_template`；所有 builtin/特殊页正文改为模板 + 动态变量渲染，节点覆盖只改模板不覆盖动态数据；保存 `/api/admin/menu-items` 与 `/api/admin/menu-root` 校验未知变量。详见 `docs/body-template-contract.md`。
  - `/start` 拆为两条消息：第一条根欢迎语（`bot_menu_root_text`，默认不含输入框提示）+ 内联菜单；第二条输入框提示（`bot_menu_start_hint`，默认 `👇 在输入框发送你想找的关键词`）+ ReplyKeyboardMarkup；根面板改为两个独立编辑器（第一条/第二条），并移除重复的展开预览面板。


- **保存即生效**：每次渲染实时读 `menu_items` / 品牌 / 能力页，无需重启。

## 真实预览与模拟（所见即所得）

- 接口：
  - `GET /api/admin/menu-preview`：根菜单 `{ text, fixed_rows:[], rows, menu_button }`（`menu_button` 始终返回按品牌模板解析的 BotMenuButton 文案）。
  - `GET /api/admin/menu-preview?node_id=<id>`：任意节点真实页面。
  - `GET /api/admin/menu-preview?capability=<id>&args=<args>`：能力页真实预览（Ready/Planned 统一）。
  - 通用可选参数 `uid` / `name`：以指定用户身份渲染数据页（默认 uid=0）。
  - `POST /api/admin/bot-simulate`：`{ text, uid?, name? } → { page }`，与线上 Bot 同源的命令/按钮/关键词模拟（不记搜索日志）。
  - `GET/POST /api/admin/bot-profile`：Bot 资料页模板与即时推送（见 `docs/bot-profile-contract.md`）。
- `MenuPreviewButton` 含 `text/kind/url/callback/node_id`；`node_id` 是菜单树来源的唯一标记。
- 模拟预览只读页面与编辑层互斥：点「返回编排」回到编辑；模拟页里的 `m:` 按钮落到对应菜单节点编辑层，`a:` 按钮继续模拟能力页。
- 编辑保存后刷新同源预览；模拟器发出气泡与引用块回显用户输入。

## 键盘模型（2026-12-18 最终口径：参考 kbindex / SOSO 双层结构）

> 取代 maotan 旧逻辑：渲染器不再拼静态导航键盘。

- **静态导航按钮**：全部来自 `menu_items` 树（后台可视化编排），包含「我的 / 营销中心 / 充值 / 邀请好友 / 增长台 / 群组管理 / 频道管理 / 帮助各页 / 赚钱各页 / 邀请好友占位入口 / 添加群组与频道动作」等。
- **动态数据按钮**：留在内置渲染器里，只返回真正依赖用户/实时数据的按钮行：
  - 热搜时间窗 + 热词、发现更多、排行榜四榜与条目
  - USDT 充值金额档位与自定义金额（未配置支付时为空）
  - 邀请好友 / 一键分享（电报、X 分享链接，含 uid）
  - 增长台「为 xxx 开启自荐」、增长报表「开启/关闭群周报」、召回提醒对象列表
  - 个人简介 / 昵称奖励「领取奖励」
- **合并规则**：`render_menu_node` 对 `builtin` 节点 = 动态按钮行（如有）+ 树子节点行 + 自动 `🔙 返回`（回到父节点；根节点子页返回根菜单）。`submenu` 节点 = 正文 + 树子节点 + 自动返回。
- **返回按钮统一**：渲染器不再输出任何「返回用户中心 / 返回帮助首页 / 首页」等硬编码返回；只由树按 `parent_id` 生成。
- **纯文本页**（历史账单、常用命令、官方公告、营销中心、充值方式、我的概览、帮助首页等）：动态按钮为空，键盘完全由树子节点 + 返回构成。
- **静态导航补齐**：树种子（`memory.rs::default_menu_items`）新增：帮助子页入口、增长台静态导航、邀请好友占位入口、群组/频道管理添加入口、帮助首页的营销中心/赚钱快捷入口。
- 动态/静态按钮的完整合并结果直接由 `/api/admin/menu-preview` 返回，后台不再自行重组行。

## Bot 点击模式运行时

- `payload.mode = "new_message"` 的节点经 `m:<hash>:<node_id>` 回调渲染后发送新消息；其余 `inline` 仍编辑当前消息。
- `url`/`webapp` 节点直接生成 Telegram URL / WebApp 内联按钮，不经过 Bot 回调。
- `payload.mode` 仅允许 `inline` | `new_message`（后台 API 校验）。
- `action = group_manage` → 群组管理（`me|assets|group`）；`action = channel_manage` → 频道管理（`me|assets|channel`）。
