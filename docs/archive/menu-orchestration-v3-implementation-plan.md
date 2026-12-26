> 历史文档：其中默认菜单种子、从模板新建及旧页面 key 方案已被 2026-12-25 去模板化实现取代（当前无代码默认菜单）。

# 菜单编排 v3 改造计划（Bot 适配器模块化 + 能力模块化 + 五件套编排）
> **历史文档（已归档为设计过程记录）**：当前最终契约为 `docs/bot-menu-contract.md`（v5）与 `docs/menu-orchestration-v4.md` §10.10；本文中旧 PageDoc 字段、模块默认页/render_page、blocks/page_variables、3 级限制等实现细节均已淘汰。

> 状态：**已实施并验收（2026-12-24）**；设计依据 `docs/menu-orchestration-v3.md`（含 2026-12-24 交互定稿与入口定稿）。
> 范围只做这一版设计，不重开架构讨论；每个工作包完成都要跑对应验证并按需更新文档。

## 0. 冻结口径（不得漂移）

1. **只有系统级 BOT 有菜单**：env 主 BOT + DB 中 `owner_tg_uid IS NULL` 的系统 BOT；每个系统 BOT 1:1 一份菜单（草稿 + 已发布版本历史）。
2. **入口是既有 `BOT管理 → 菜单编排` 页面**：顶部全局条选择系统 BOT；**不在系统 BOT 列表增加「菜单」列**。
3. **用户克隆 BOT 是用户资产**：不单独配菜单；用 `bot_instances.parent_bot_username` 跟随其「渠道」系统 BOT 的当前已发布菜单。克隆 BOT 列表列为：
   `渠道（母系统 BOT）/ 受益人（克隆用户，兼来源语义）/ BOT（克隆子 BOT）/ 类型 / 人数 / 功能状态 / 操作`（唯一「受益人」列，不设「来源」列）。
4. **五件套固定**：`Action / Block / Style / Placement / Rule`；三级树；只有叶子执行动作；`上一步 / 返回首页` 是可选系统导航动作（不自动注入）。
5. **编辑器交互**：`顶部全局条 + 左侧结构大纲 + 中间手机画布 + 右侧属性面板`；右键画布为唯一创建入口，右键空白/加子按钮/插入只创建未配置空白按钮并自动选中，功能目标统一在右侧可搜索目标选择器选择，不另开分类面板。
6. **作用域**：动作目标按当前顶级主题分组锁定；分组内全量可选 + 系统导航常驻；动态变量仅允许当前父级模块/页面声明的范围；根画布可选全部顶级入口。
7. **Bot 两层适配器**：`BotInstanceAdapter`（实例：Token/品牌/有效菜单解析）与 `BotSurfaceAdapter`（Telegram 渲染/回调解析/capture 预览）；后续 MiniApp/通知同端口。
8. **能力模块化**：`CapabilityModule` 编译期静态注册表拥有区块、动作处理器、默认页面与默认投放；旧 `capabilities.rs` 目录最终由模块派生，不双写。
9. **TG 约束**：`callback_data` 1–64B（短 `node_key/action_key`）；按钮语义色 `default|primary|success|danger`，一屏最多一个 primary；`copy_text` 1–256 字符；Rich/Widget/MiniApp 样式适配器不在本次范围。
10. **不做**：`menu_profiles/bot_menu_bindings` 多对多、DAG 节点引用、规则脚本/AB 引擎、独立 ActionPreset 首版、三栏 Studio/AI 起草、Rich Message/Widget/MiniApp 样式设计器。

## 0.1 功能落位卡（摘要，先卡后码）

| 项 | 内容 |
|---|---|
| 业务目标 | 系统级 BOT 各有一份可编辑菜单（五件套 + 草稿/发布/回滚）；用户克隆 BOT 自动跟随其渠道系统 BOT；克隆 BOT 资产列对齐 |
| 业务对象 / 唯一事实源 | 配置事实：`bot_menus`、`bot_menu_revisions`、`bot_instances.parent_bot_username`；业务数据（推荐/榜单/人数/画像/流量）仍取各自事实源，不写进菜单文档 |
| 来源与能力档位 | 仅系统级 BOT 拥有菜单（env 主 BOT + DB `owner_tg_uid IS NULL`）；用户克隆 BOT 只读跟随，无独立菜单编辑能力；编排/发布只对管理员开放 |
| 接入流水线阶段 | 展示/路由层（Bot 消息、回调、预览）+ 后台配置；不进入采集/门禁/标注/索引/评分/榜单流水线 |
| 复用的既有实现 | `BotRuntimeContext`、`PageView`/`ButtonSpec`、`body_vars`、`traffic_events`+actor/trace、`menu-preview` 与 `orchestration-schema`、现有页面函数包装为 provider |
| 消费者与权限 | Bot 运行时（菜单渲染/回调）、后台菜单编排、预览 capture；克隆 BOT 继承父系统 BOT 菜单；无新增用户面入口 |
| 本次不做什么 | 不改搜索/排序/评分/四榜/video 基线/SafetySentinel/结果卡；不做 `menu_profiles` 多对多、Rule 脚本/AB、Rich/Widget/MiniApp 样式适配器、BOT列表菜单列 |
| 反向验收 | 非系统 BOT 无独立菜单读写/发布权限；克隆 BOT 不能自配菜单；跨主题动作、动态变量越域、>3 级、容器当叶子、非法 callback 长度在保存/发布/运行时被拒；`ctx.preview` 不签 traffic、不发 Telegram；非系统 BOT 不进入系统 BOT 选择器 |

## 0.2 保护基线（不可破）

- 不动：搜索管线/排序/评分、四榜公式、默认 `VERTICAL_PROFILE=video`、SafetySentinel、用户面交互与星索式直链结果卡、既有 `traffic_events` 语义。
- 预期差异仅两项且已确认：发现页反馈按钮已移除；旧 `page` kind 已退休。
- 每个里程碑收尾必须 `cargo check --workspace`、`cargo test --workspace`、全部 JS `node --check`、相关 Playwright/Edge 流程通过；不绿不合入。
## 0.3 傻瓜式配置与模块化验收（不可妥协）

### A. 编排菜单的傻瓜式标准

- **界面不出现内部术语**：`Action/Block/Style/Placement/Rule/Module/node_key/Revision` 等只在代码与文档；界面用词映射：Action→「点了之后」、Block→「页面内容」、Style→「外观」、Rule→「谁可以看到」、Module→「功能」、Placement→「位置/层级」、Revision→「历史版本」、Planned→「暂未开放」。
- **主流程三步**：右键手机屏空白 → 「新建按钮」→ 右侧只问三件事：
  1. 图标 + 名称；
  2. 点了之后（进入下级菜单 / 打开页面 / 执行功能 / 搜索关键词 / 打开链接 / 打开小程序 / 动态变量 / 先输入再执行 / 纯文本 / 返回上一页 / 返回首页）；
  3. 具体选哪个（只列当前父级允许的目标，可搜索）。
  外观/规则有合理默认值，收进「更多设置」，不打扰常规配置。
- **只给合法选项（防呆而不是报错）**：父级作用域之外的动作根本不显示；没有可用动态变量的页面该项置灰并写原因；第 3 级不能再加子按钮并说明；根页面不出现无意义的返回选项；容器按钮已有内部页时不能同时配成执行动作（提示先删内部按钮或改配置）。
- **防错与恢复**：草稿自动保存；有 error 时发布按钮禁用，列出人话原因 + 一键修复；发布前提示「将影响本 BOT 及 N 个跟随它的克隆 BOT」；可一键回滚；删除按钮/区块二次确认并说明会连带删除内部页。
- **快捷但不隐藏**：右键空白/按钮给「在此后插入 / 下方新起一行 / 加子按钮」；右键菜单提供「返回上一页」「返回首页」快捷项（等价于在动作目标里选，仍然不是自动注入）；空菜单提供「从模板新建 / 从其他系统 BOT 复制」；不设独立组件/分类弹窗，目标统一在右侧搜索选择器。
- **预览即真实**：中间手机屏 = `BotSurfaceAdapter` capture；样式/规则修改即时刷新；可切「静态布局 / 真实数据」和身份（新用户/群主/管理员）；预览不写库、不发 Telegram、不签 traffic。
- **新手验收（必须实测）**：未接触过架构术语的运营，不看文档，3 分钟内完成：选系统 BOT → 新建按钮「发现」→ 进入其内部页加 2 个子按钮（一个执行功能、一个返回首页）→ 预览 → 发布。全程 0 次术语解释、0 次手写英文/JSON、0 次因不合法被卡住。
- **错误文案三句法**：哪里不对 + 怎么改 + 一键修复按钮；不直接抛后端 error 原文。

### B. 菜单模块化的清晰度标准（验收）

- 一个主题一个 `CapabilityModule`；元数据写清 `theme/title/status/surfaces`；页面、区块、动作、动态变量都归它，不散落在中心 `match` 里。
- **新增一个菜单模块 = 只加一个模块文件 + 注册表一行**：不改 `menu.rs` 的 match、`callbacks.rs` 分支、`platform.rs` 手写清单、`bot_menu.js` 的选项列表、默认种子 SQL。
- 右侧目标选择器只显示模块声明且当前页面作用域允许的目标；跨主题目标在编辑器、发布校验、运行时都不出现。
- **玩具模块测试**：落地后新增 `demo` 模块（1 页面 + 1 区块 + 1 动作 + 1 动态变量），只写模块文件 + 注册表一行 + 测试，不改其它文件即可在编辑器看到、预览、发布。
## 1. 当前实现差距速查

| 现状 | 需要变成 |
|---|---|
| 全局 `menu_items` 单树（`traits.rs:737-739`；`memory.rs`/`pg_redis.rs` 实现；默认种子 `memory.rs::default_menu_items`） | 每系统 BOT 的 `bot_menus`（draft/published）+ `bot_menu_revisions`；旧表迁移后移除 |
| 菜单根欢迎语全局 `app_settings.bot_menu_root_text`（`console/menu.rs`） | 纳入该 BOT 的 MenuDoc 根页面（文案模板仍是现有 body 变量体系） |
| `sousou-bot/src/menu.rs` 的 `match kind`、`capability_for_page`、`pages.rs` 各页函数、`callbacks.rs` 的页面/能力分支 | `CapabilityModuleRegistry` + `BotSurfaceAdapter` + `ActionRouter`；逐主题搬迁后删除旧 match |
| `capabilities.rs` 只有平面目录；`platform.rs` 手写 kinds/builtin_pages | 模块自描述，schema 由注册表派生 |
| `callbacks.rs::handle_menu` 用 `m:<menu_hash>:<node_id>`，改菜单即全量失效 | `m:<node_key>` / `a:<action_key>`；节点存在即按当前版本响应，失效才提示更新并回首页 |
| `bot_instances` 无 `parent_bot_username`；克隆 BOT 列表 `来源=owner user / 渠道=克隆 BOT 自身` | 新增 `parent_bot_username`；克隆列表改为 `渠道（母系统BOT）/ 受益人（克隆用户）/ BOT（子BOT）…` |
| `views/bot_menu.js` 单全局树 + 手机实时预览 + 右键菜单（无 BOT 选择器、无结构大纲） | 顶部系统 BOT 选择器 + 可选结构大纲 + 始终以当前 BOT 画布工作 |
| `views/bots.js` 系统 BOT 无菜单列（正确，保留）；克隆列表列需调整 | 系统 BOT 列表不加菜单列；克隆列调整 + 只读「跟随 @系统BOT」可在菜单编排或克隆详情查看 |

已有参考：`menu-preview` 已走真实渲染器（`console/menu.rs::preview_menu_admin`，`uid/name` 预览上下文）；`orchestration-schema` 路由已存在（`console.rs:205`）；`BotRuntimeContext` 已有 `endpoint.username`、`bot_id`、`owner_tg_uid`、`preview` 等字段可作实例适配上下文；克隆/Managed Bot/手动 Token 两条入口都在 `sub_bot.rs`/`managed_bots.rs` 可拿当前系统 BOT 的 `ctx.endpoint.username`。

## 2. 工作包与顺序

### WP0 基线保护（先做，无行为变化）

- 补齐/固定当前渲染 golden：发现、热搜、四榜总览/榜单页、我的、赚钱、帮助、资产、克隆页、搜索命令/回调关键路径（复用 `handlers/tests.rs` 现有断言；必要时加 PageView text + 键盘 callback 快照）。
- 确认 `cargo test --workspace` 绿、JS `node --check` 绿后再动结构。
- 记下当前 `menu_items` 默认种子与 `bot_menu_root_text` 内容，作为迁移对照。

### WP1 领域契约：`sousou-core::menu`

新增 `crates/sousou-core/src/menu/`（不依赖 teloxide）：

| 文件 | 内容 |
|---|---|
| `doc.rs` | `MenuDoc { schema_version, root_text?, pages: BTreeMap<PageKey, PageDoc>, placements/root_nodes, actions, blocks }`；`PageDoc`；`PlacementNode`（`node_key, parent, order, label, icon, trigger, action, style, rule, enabled`）；`BlockInstance` |
| `action.rs` | `ActionVerb`（`open_page/run/search/open_url/open_webapp/copy_text/dynamic_var/prompt_input/text/nav_back/nav_home`）、`ActionRef`、`ActionSpec`、`ArgSchema` |
| `style.rs` | `StyleSchema` 描述符与 `StyleValue`（columns/max_items/show_index/show_icon/show_subtitle/button_style 等） |
| `rule.rs` | `Rule/Condition/Fact/Op` + `eval(ctx) -> bool`；fact 固定枚举 |
| `lint.rs` | `lint_menu(&MenuDoc, &RegistryView) -> LintReport{errors}`：只做阻断发布的结构与动作有效性校验（key/层级/引用/参数/内联变量/primary/callback 长度）；不输出 warning/提醒（标准动作、空内部页、空规则提醒已于 2026-12-26 移除） |
| `plan.rs` | `RenderPlan`、`BlockModel`、`ActionInvocation`、`ActionOutcome`（Render/Patch/Toast/Prompt/Close）、`RenderContext`（bot identity、actor、surface、now） |

验收：纯单测覆盖序列化往返、scope 校验、动态变量越域拒绝、三级/叶子/导航 lint、规则求值；`cargo test -p sousou-core` 绿。  
注意：`node_key` / `action_key` 使用 ≤12 位 base62，测试 `callback_data` UTF-8 字节数 ≤64。

### WP2 存储与迁移：`sousou-storage` + migrations（下一编号 `0061` 起）

1. 新表：
   - `bot_menus(bot_username TEXT PRIMARY KEY, draft_doc JSONB NOT NULL DEFAULT '{}', published_revision_id BIGINT, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), updated_by BIGINT, updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW())`
   - `bot_menu_revisions(id BIGSERIAL PK, bot_username TEXT NOT NULL, version_no INT NOT NULL, doc JSONB NOT NULL, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), published_at TIMESTAMPTZ, published_by BIGINT, note TEXT, UNIQUE(bot_username, version_no))`
   - `ALTER TABLE bot_instances ADD COLUMN IF NOT EXISTS parent_bot_username TEXT`；`sousou-core::models::BotInstance` 同步新增 `parent_bot_username: Option<String>`（serde default），Memory/PG 行映射同步读写
2. `StorageRepository` 新方法（Memory + PG 同步实现；移除旧 `list_menu_items/upsert_menu_item/delete_menu_item` 放到 WP6 最终删除）：
   - `get_bot_menu(bot_username) -> Option<BotMenu>`（含 draft、published revision number、published doc）
   - `save_bot_menu_draft(bot_username, draft_doc)`
   - `publish_bot_menu(bot_username, doc, by, note) -> revision`
   - `list_bot_menu_revisions(bot_username)`
   - `rollback_bot_menu(bot_username, revision_no, by, note)`
   - `set_bot_parent(bot_username, parent_bot_username)`
   - `list_system_bots()`（env 由配置补充，DB 取 `owner_tg_uid IS NULL`）
3. 数据迁移边界：
   - WP2 **只建表/DAO**，不做旧树→MenuDoc 转换（旧 `kind` 映射依赖 WP3 模块 key）；旧 `bot_instances` 克隆行 `parent_bot_username` 先置 NULL（运行时回落主系统 BOT），不伪造父级。
   - 一次性转换在 WP3 注册表就绪后执行（启动期迁移或一次性管理脚本）：把现有 `menu_items` + `bot_menu_root_text` 转为主系统 BOT 的 MenuDoc v1（published + draft 同一份）。
   - 切换后 `bot_menus` 是唯一读写事实源；旧 `menu_items` 冻结只读作 SQL 备份，**不双写**，WP6 验证后删除。开发期临时开关只能存在于本地/分支，合入前删除，不长期双读。
4. 验收：Memory/PG（若配置 `DATABASE_URL`）CRUD/发布/回滚幂等；WP3 转换后主 BOT 菜单与当前输出一致；旧数据可回退。

### WP3 能力模块化 + Bot 适配器（`sousou-bot/src/menu/` 新模块）

1. **注册表与协议**（`menu/registry.rs`）：
   - `CapabilityModule` trait（`meta/blocks/actions/handle_action/default_pages/default_placements`）；`ModuleMeta{key,title,theme,status,surfaces,requires,version}`；`BlockSpec`（+ `StyleSchema`）；`ActionSpec`（+ `ArgSchema`，含 `dynamic_var` 的允许变量来源）。
   - `CapabilityModuleRegistry` 静态表 + `schema()`（供既有 `/api/admin/orchestration-schema?bot=`，不新建 `/menu-schema`）+ `allowed_targets(scope)`（按 theme/module 过滤 + 全量分组 + 系统导航常驻）。
   - `Planned` 模块统一由 `planned_page` 渲染，不入真实动作执行。
2. **共享区块库**（`menu/blocks/`）：`text_panel`、`link_grid`、`numbered_list`、`stat_row/kv_summary`、`task_list`、`action_row/pager_bar`；每个声明 `StyleSchema` 与 provider 协议。
3. **BotSurfaceAdapter**（`menu/surface_bot.rs`）：
   - 输入 `RenderPlan` → 产出当前 `PageView`（text HTML + `ButtonSpec` rows）；遵守行/按钮语义/64B/系统导航解析；`capture` 模式可渲染到内存供后台预览；不写 traffic、不发 Telegram。
   - 后续 Rich Message 等只是同 trait 另一实现，本期不做。
4. **ActionRouter / 菜单解析**（`menu/router.rs` + `handlers/runtime.rs`/`orchestrator.rs` 轻接线）：
   - `EffectiveMenuResolver`：系统 BOT → 自己的 published revision；克隆 BOT → `parent_bot_username` 对应系统 BOT 的 published revision；父缺失 → 主系统 BOT/default；`preview` 用草稿。
   - 回调 `m:<node_key>` / `a:<action_key>`；node 不存在/禁用 → `answerCallbackQuery("菜单已更新")` + 当前 BOT 根菜单；`callback_query_mode` 兼容 `inline_message_id` 时仍可解析。
   - 动作执行统一包装 actor/trace/traffic、权限检查、错误转 toast；模块 `handle_action` 返回 `ActionOutcome` 由 adapter 执行。
   - 运行时同样校验动作目标在当前页面/父级作用域与当前 BOT 能力可用（不只依赖编辑期 lint）；旧 `m:<menu_hash>:<node_id>` 仅作已发消息的外部短期边界（映射到同 effective menu 的 node_id，存在则响应，否则提示更新），设 sunset 条件，不长期双轨。
5. **模块迁移清单（按此顺序，每迁一个删除旧分支）**：
   - `discover`（先；当前 `render_discover_categories/keywords`，无反馈按钮）→ `hot` → `ranking`（概览/四榜/分页）→ `me` → `earn` → `help` → `assets`（group/channel 共用，`kind` 参数）→ `clone` → `营销/广告`。
   - 每模块在迁移时定义：`blocks`（复用共享区块，返回中立 BlockModel）、`actions`（ActionSpec + ArgSchema + handle_action）、`default_pages`、`default_placements`；`Planned` 能力由注册表自动走 `planned_page`，不进入真实执行。
   - 迁移时旧函数包装成 provider/adapter（不重写业务算法）；每迁一个模块就删除对应旧 `match kind`/`capability_for_page` 分支与旧页面调用。
   - 每个旧 `kind`/`builtin` 页面映射到 `ActionRef`；`capability` → `run`；`hot_keywords/category_list/ranking_index/ranking_board` → `open_page(module,page,params)`；`submenu` → `enter_submenu`/page blocks；`url/webapp` → `open_url/open_webapp`；`action` → 对应能力/子页。
   - 保留现有 `body_vars` 变量体系；每个模块/页面声明 `allowed_variables`，编辑器动态变量动作目标按此过滤（运行时+lint 双校验）。
   - 默认菜单种子不再手写两份：默认 MenuDoc 由注册表 `default_pages/default_placements` 生成；现有 `default_menu_items`/SQL 种子作为 golden 对照，迁移后删除。
6. **BotInstanceAdapter**：
   - **不新建复制 `BotRuntimeContext` 字段的 `BotMenuIdentity`**：`BotRuntimeContext`（`endpoint.username`、`bot_id`、`owner_tg_uid`、`brand`、`preview`）继续是唯一实例上下文；resolver 只产出轻量 `EffectiveBotMenu { owner_system_bot, revision, doc }` 纯视图，编排预览/回调路由共用它。
   - `start_page` 从 `EffectiveMenu` 的 root 渲染；`render_menu_node` 改为通用 `menu.系统菜单树`；删除 `capability_for_page` 及 `match kind`（迁移完成后）。
   - `sub_bot.rs::bind_bot_instance`：克隆创建时写入 `parent_bot_username = 当前 ctx.endpoint.username`（Managed Bot `handle_managed_bot_update` 与手动 Token 路径均传当前系统 BOT 用户名）；非系统用户名拒绝；旧克隆保持 NULL。
7. 验收（golden）：迁移后每个模块的 `PageView`（text + rows callback）与迁移前逐字一致（仅已约定改动：发现页反馈按钮已移除、page kind 已退休）；`m:`/`a:` 新回调不影响旧测试；`try_render_tree_page` 等旧路由返回同一结果。

### WP4 后台五件套编辑器（`sousou-admin` + `views/bot_menu.js`）

1. **API**（`console/menu.rs` 重写路由，`console.rs` 调整）：
   - `GET /api/admin/bot-menu?bot=<username>` → `{ system_bots:[...], bot_username, draft_doc, published_revision, revisions_summary }`（仅系统 BOT；`/api/admin/orchestration-schema?bot=` 派生自注册表）。
   - `POST /api/admin/bot-menu/{bot}/draft`（保存草稿，lint 只返回 errors）
   - `POST /api/admin/bot-menu/{bot}/publish`（带 note，lint 必须通过 error；原子写 revision + 指针）
   - `POST /api/admin/bot-menu/{bot}/rollback`（revision_no）
   - `GET /api/admin/bot-menu/{bot}/revisions`
   - `GET /api/admin/menu-preview?bot=...&mode=draft|published&uid=...&name=...`（复用 BotSurfaceAdapter capture；选中身份/品牌；不写 traffic）
   - 旧 `/api/admin/menu-items*`、`/api/admin/menu-root` 在 WP6 删除（迁移过渡期仅后端自用）。
2. **编辑器（基于既有 `views/bot_menu.js` 改造，不另起页面）**：`bot_menu.js` 当前约 2800 行，改造时拆为 `views/menu_editor/{state,phone,inspector,context,token_editor}.js` + `bot_menu.js` 入口（沿用现有模块加载路由），不继续堆大文件。
   - 顶部全局条：`系统 BOT 选择器`（env + DB 系统 BOT；不含克隆）+ `草稿/已发布 vN` + `版本历史/回滚` + `发布`；切换 BOT 切换整张画布/草稿/版本/预览；无菜单时显示「新建菜单画布/从模板新建」。
   - 布局：顶部栏；可选左列「结构大纲」（只读层级树+搜索+点击跳转，宽屏显示，窄屏折叠/抽屉，不覆盖手机）；中间手机 preview（保持当前 `phone-stage` 9:16 实现）；右列属性面板按人话分区：`按钮（位置/触发）`、`点了之后（动作/目标）`、`页面内容（Block）`、`外观（Style）`、`谁可以看到（Rule）`；Block/Style/Rule 默认折叠在「更多设置」，只显示当前对象可用项。
   - 交互：右键空白 → 直接新建未配置按钮（落点插入、自动选中、右侧载入面板）；右键已有按钮 → 先载入右侧面板，再提供进入/加子按钮/插入/复制/删除及「返回上一页」「返回首页」快捷项；点击有子级按钮进入内部页，最深 3 级；`上一步/返回首页` 在每级目标选择器可选（系统导航分组），不自动注入，lint 提示。
   - 右侧目标选择器：可搜索分组下拉，按 theme/模块分组（发现/热搜/榜单/我的/赚钱/帮助/资产管理/克隆/营销/系统导航与通用），列当前作用域允许目标（按钮行为另含未选择功能/进入下级菜单）；按真实参数区分同名变体；`dynamic_var` 只列父级声明的变量；Planned 置灰。
   - 发布展示：diff（可先显示节点数/阻塞警告）+ 影响说明（本 BOT 及其子 BOT）+ 审计；草稿自动保存。
3. **BOT 列表页（`views/bots.js` + `console/bots.rs`）**：
   - 系统 BOT 列表列不变（不加菜单列）；
   - 克隆 BOT 列表改为 `渠道 / 受益人 / BOT / 类型 / 人数 / 功能状态 / 操作`；API 返回 `channel_bot {username,title}`（来自 parent_bot_username）、`beneficiary {uid,nickname,username}`、`bot {username,name,active,...}`；筛选按受益人/渠道；搜索覆盖这些。
   - 可选只读显示「跟随 @parent」在克隆行/详情（不提供编辑）。
4. 验收：Playwright/Edge 走通 新建空画布→加按钮→选动作（分层作用域）→选动态变量（只允许父级范围）→点击进入子页→继续加→选返回/首页→预览→发布→回滚；切换系统 BOT 隔离；克隆BOT表头/数据正确。

### WP5 多 BOT 跟随、活动发布与配额约束

- 克隆创建两条路径写 `parent_bot_username`，并补测试（Managed Bot + 手动 Token）。
- Resolver 规则测试：A 系统 BOT 发布/回滚，其子 BOT 与绑定跟随 A 的子 BOT 一起变化；B 系统 BOT 不受影响；无父记录回落主 BOT/default。
- 活动：草稿修改不生效；发布即生效；回滚/审计；紧急发布校验不跳过；后续可选定时/自动回退（不列本次必需）。
- `menu_lint` 与 UI 校验完全一致（同一 Rust 函数，前端只展示）。

### WP6 切换与清理（不保留双轨）

1. 数据切换：确认 `bot_menus` 为主事实源 → 冻结 `menu_items`（只读备份，**不双写/不双读**；临时开关合入前删除）→ 迁移 0062（或后续）删除旧表/旧 setting `bot_menu_root_text`（若已纳入 MenuDoc）；备份留存运维侧。
2. 删除旧代码：`sousou-bot/src/menu.rs` 旧 `match kind`、`capability_for_page`、旧 `render_menu_node`；`callbacks.rs` 旧 `m:<hash>:<node>` 解析（除外部旧消息短期兼容边界，必须设 sunset 注释）；`console/menu.rs` 旧 CRUD；`storage` 旧 `*_menu_item*` 方法与 `memory.rs::default_menu_items`；`platform.rs` 手写 kinds/builtin_pages 改由 registry 生成。
3. 删除/替换 `views/bot_menu.js` 中 `menu_items` CRUD/旧 kind 选择器/旧 preview 参数；更新 `docs/bot-menu-contract.md`、`docs/sub-bot-contract.md`、`docs/admin-navigation.md`、`docs/menu-orchestration-v3.md`（落地状态）、`PROJECT_STATE.md`。

### WP7 验证矩阵与上线门禁

| 类别 | 必须通过 |
|---|---|
| 单元 | core menu lint/rule/scope/dynamic_var/callback key；registry/schema；resolver fallback |
| 存储 | Memory/PG（有 `DATABASE_URL`）bot_menus / bot_menu_revisions / parent_bot_username 迁移、发布/回滚幂等；旧 `menu_items` 切换后只读不双写 |
| Bot 集成 | 系统 BOT A/B 独立菜单；克隆 BOT 跟随与回滚；旧消息 `m:<node_key>`；节点删除/禁用提示；系统导航动作；`callback_query_mode` inline_message_id 路径 |
| 管理 HTTP | 草稿保存、lint error 拒发布、发布/历史/回滚、预览按 BOT/身份、审计日志、无权限/非系统 BOT 拒绝 |
| 前端 | `node --check` 全部 JS；Playwright/Edge 走 WP4 交互全流程；BOT列表/克隆列显示 |
| 回归 | `cargo check --workspace`、`cargo test --workspace`；现有搜索/评分/榜单/video 基线/SafetySentinel/结果卡 golden 不变；发现页无反馈按钮 |
| 反向验收 | 非系统 BOT 调菜单写/发布 API 被拒；克隆 BOT 无独立菜单；跨主题目标、动态变量越域、>3 级、容器当叶子、超长 callback 被拒；预览不发 Telegram/不写 traffic |

## 3. 里程碑（建议排期/交付顺序）

1. **M1 契约+存储（WP0–WP2）**：类型、lint、新表/DAO、`parent_bot_username`；不做旧树转换，不改用户可见行为。
2. **M2 旧数据转换 + 发现模块试点 + Bot 适配器（WP3）**：一次性把旧树转 `bot_menus` v1；`DiscoverModule` + `BotSurfaceAdapter` + `ActionRouter`/`node_key`；golden 一致；主系统 BOT 启动页切到新菜单。
3. **M3 五件套编辑器 v1 + 发布/回滚 + 多 BOT 选择（WP4，先发现/热搜/榜单）**：顶部 BOT 选择器、右键新建空白按钮、右侧搜索目标选择器、右侧面板、草稿/发布/回滚；左列结构大纲。
4. **M4 全模块迁移 + 克隆 BOT 列与 parent（WP5–WP6 部分）**：我的/赚钱/帮助/资产/克隆/营销；`parent_bot_username` 两条克隆路径；克隆列表新列。
5. **M5 清理与验收（WP6–WP7）**：删除旧 `menu_items`/match/旧 API/前端旧逻辑；全量测试+Playwright；文档同步；上线门禁通过。

## 4. 回滚与风险

- 迁移前备份 `menu_items`（PG `pg_dump`/表快照）；开发期 Memory 种子只读保留至 M5；旧 `menu_items` 数据在新菜单未验证前不删。
- 新表/新适配器可单独回退：发布版本保留历史，任何一次发布可回滚到上一版；迁移脚本幂等、可重复运行。
- 风险点：`menu_hash`→`node_key` 旧消息过渡（保留旧 `m:<hash>:<node>` 仅作外部边界并设删除条件）；动态变量 scope 与现有 `body_vars` 对齐；多 BOT 预览需正确切换 `endpoint.username/bot_id/brand`；克隆两条创建路径必须都写 parent；系统 BOT 选择器不得列克隆 BOT。
- 不把 `Planned` 能力当 Ready；未实现的能力显示筹备中。

## 5. 完成定义（DoD）

- 所有表/迁移、core 契约、sousou-bot 模块注册表/适配器、admin API/编辑器、BOT列调整、文档全部落地；旧实现清理完毕无并行双轨。
- WP7 验证矩阵全部通过；`github`/本地环境无未提交脏文件。
- 本文件与 `docs/menu-orchestration-v3.md` 的状态更新为“已实施（日期）”。

## 实施结果（2026-12-24）

- WP0–WP7 全部落地：`sousou-core::menu` 领域契约与 lint、`0061_bot_menus.sql` / `0062_drop_legacy_menu.sql`、Memory/PG DAO、`CapabilityModule` 注册表（含 `demo` 玩具模块）、`BotSurfaceAdapter` / `EffectiveMenuResolver` / `ActionRouter`、`bot_menu` v3 API、拆分后的五件套编辑器。
- 旧 `menu_items`、旧菜单种子/CRUD API/`match kind`/`capability_for_page` 与旧编辑器逻辑已删除，无平行实现。
- 系统 BOT 菜单 1:1 草稿/发布/回滚；克隆 BOT 通过 `parent_bot_username` 跟随并支持回退主系统 BOT/default；克隆 BOT 列表列已对齐。
- 验收证据：`cargo check --workspace`、`cargo test --workspace`、全部 `admin/js/**/*.js` 语法检查、Edge/CDP 实测 `ui-smoke.json` / `ui-flow.json`（模板新建、右键新增空白按钮、右侧搜索目标、改成下级菜单、加子按钮、右键载入、实时预览交互与返回、设置首页导航、发布）。
