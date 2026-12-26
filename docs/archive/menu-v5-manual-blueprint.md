> **2026-12-25 去模板化更新（优先于本文旧描述）**：应用代码不再保存默认菜单、默认页面、默认正文模板或「从模板新建」；当前基线是后台同一 API 显式导入并发布的人工同构快照 manual-menu-snapshot.json（130 页 / 385 节点 / 236 动作，lint 0 错 0 警告）。文末或下文出现的默认菜单预设/模板蓝图仅作历史记录。

# 新架构人工创建等价数据与旧菜单清理收口（2026-12-25）

> 目的：按“先留档 → 彻底清理旧架构 → 用新架构人工创建等价重建”的顺序收口菜单。
> 本文记录“如果在新架构编辑器里由人工手工创建同一份菜单，会留下什么数据”，不记录旧渲染器字段。

## 1. 新架构人工创建留下的最小数据（目标契约）

只保留人工在编辑器操作时真正写入、且新架构渲染/执行真正消费的字段：

```text
MenuDoc
├─ schema_version
├─ root_text / start_hint_text            根欢迎语与输入框提示模板（token 文本）
├─ pages{page_key → PageDoc}
│   └─ page_key, title, command?, body_template, inserted_variables[], enabled
├─ nodes[]
│   └─ node_key, page_key, slot, order, label, icon, source,
│      registry_key, variable_key, template_key, action_key, enabled
└─ actions{action_key → ActionRef}
    └─ key, module_key, verb, target, params, confirm
```

旧架构字段（清理时删除，不进入留档）：`PageDoc.blocks`、`PageDoc.module_key`、`PageDoc.scope_theme`、`PageDoc.allowed_variables` 别名、`PageDoc.source=module`、`PageDoc.render_mode` 过渡字段；模块侧 `default_pages/default_placements/default_actions/render_page` 与 `capabilities::*::render_*` 的按钮构造。
人工创建中“触发/动作目标”的落位：`source` 取 `inline_variable / view_switch / interactive_execute / quick_function / page_entry / open_url / back`；动作写 `actions`（如 `Run hot.window args=today`、`OpenPage discover`、`NavBack root`），与右侧面板选择器完全对应。

## 2. 现有菜单的等价蓝图（人工新架构做法）

### 2.1 根页面（/start）

- 页面：`root`，正文 `root_text`，按钮 9 个 `page_entry`：`热搜 / 发现 / 群频道榜 / 我的 / 帮助 / 赚钱 / 群组管理 / 频道管理 / 克隆机器人`。
- 动作：`OpenPage` 指向各目标页（`hot / discover / ranking.overview / me.overview / help.home / earn.home / assets.group / assets.channel / clone.bot`）。

### 2.2 已完成 doc-only 纵线（留档校验基准）

| 页面 | 正文/变量 | 节点（slot → 内容） |
|---|---|---|
| `hot` 热搜榜 | `hot_keywords`，插入 `时间窗 / 热搜词列表` | slot0：`view_switch` 今天/近三天/近七天/近一月/近三月（Run `hot.window` args=today/3d/7d/30d/90d，选中项渲染 ✓）；slot1：`inline_variable` 关键词列表（`variable_key=热搜词列表`、`template_key=keyword_list`）；slot2：`back` 返回菜单（NavBack root） |
| `discover` 发现 | `category_list`，插入 `推荐位 / 分类提示 / 分类` | slot0：`inline_variable` 换一批（`推荐位/random_button`）；slot1：`inline_variable` 分类列表（`分类/category_list` 3×9）；slot2：`back` 返回（NavBack root） |
| `discover.keywords` 发现·分类关键词 | 正文 `{分类关键词}`，插入 `分类关键词` | slot0：`inline_variable` 关键词列表（`分类关键词/keyword_list`）；slot1：返回发现页（OpenPage discover） |

### 2.3 待按同一方式人工创建的等价数据

以下为清理旧菜单后需要用新架构手工/等价重建的页面数据（每格均为新架构节点/变量/动作，不沿用旧 renderer 字段）：

| 能力族 | 页面（page_key） | 动态变量 | 按钮/节点蓝图 |
|---|---|---|---|
| 榜单 `ranking` | `ranking.overview`、`ranking.newcomer`、`ranking.channel`、`ranking.group`、`ranking.video` | 榜单总览、榜单标题、榜单条目；视图状态 `board/sub/sort/filter/page` | 4 个榜单切换（新秀/频道/群组/内容）`view_switch` 行；内容榜子榜行（视频/图片/音乐/消息/文件，仅 video）；`最新`/`过滤` 排序过滤节点；分页（数据驱动上一页/下一页）；`刷新` 节点；`返回首页` back |
| 广告 `ads` | `ads.center`、`ads.keyword_home`、`ads.keyword_rank`、`ads.hot`、`ads.expiring`、`ads.brand_cert`、`ads.channel_ad`、`ads.group_pinned_carousel`、`ads.search_top_carousel`、`ads.search_bottom_button` | 营销余额、广告位目录、关键词广告条目、到期条目、订单状态 | 广告位类别网格（6 类，数据驱动/`OpenPage ads.*`）；`热门关键词`、`7天内到期` view_switch；每条广告的购买/编辑/提醒/取消等动作由变量状态分支声明；`刷新`、`返回` |
| 帮助 `help` | `help.home`、`help.search`、`help.index`、`help.admin`、`help.growth`、`help.commands`、`help.announce` | 机器人用户名 | 各页为正文模板页；`help.search` 放 `搜索` 节点：「搜『电影』」（`Search`/搜索深链）；其余无按钮或仅返回 |
| 我的 `me` | `me.overview`、`me.marketing`、`me.bills`、`me.recharge`、`me.usdt`、`me.invite`、`me.growth`、`me.report`、`me.recall`、`me.wallet` | 用户ID、用户昵称、营销余额、联盟余额、群组数、频道数、待办自荐、待办助力、增长建议、平台活跃统计、账单列表、充值说明、奖励/邀请/返佣变量等 | 首页→充值/邀请/营销/账单/增长/提现/群组/频道入口（page_entry/open_page）；增长台→`开启自动自荐` 动作；增长报表→`关闭群周报` 动作；钱包→`申请提现`、`首页`；各页对应能力动作按插件声明 |
| 赚钱 `earn` | `earn.home`、`earn.share`、`earn.invite`、`earn.badge`、`earn.bio`、`earn.follow` | 奖励余额、今日预估收益、一级/二级邀请奖励、搜索返佣、首次奖励、每日随机奖励、邀请链接 | `领取奖励`（badge/bio/follow 的 InteractiveExecute）、`打开官方频道`（open_url）、`电报分享/X分享`（open_url）、`一键分享赚 USDT` |
| 资产 `assets` | `assets.group`、`assets.channel` | 资产数量、资产列表、群主收益余额 | 资产列表项（数据变量依赖：每条资产→查看设置动作 `a:...:rank` 类似带参视图）；`添加新群组/频道 ↗`（open_url，带 bot username）；返回首页 |
| 克隆 `clone` | `clone.bot` | 当前克隆数量/提示 | `创建克隆机器人`（进入输入流程 PromptInput / 引导 @BotFather） |

> 数据驱动列表统一定义为变量依赖（dependency），不再在页面渲染器里拼按钮：`keyword_list`、`category_list`、`random_button`、`ranking_entry_list`、`ad_list`、`asset_list` 等由所属能力声明 `fields/dependencies/layout/bindings/action`；页面只放一个 `inline_variable` 节点。

## 3. 清理旧架构的清单（留档之后执行）

1. **数据清理**：先导出/备份当前旧 `bot_menus` 草稿与 `bot_menu_revisions`；随后清空旧编排菜单与旧版本，避免旧字段/旧节点继续流入。
2. **文档模型清理**：删除 `PageDoc.blocks / module_key / scope_theme / allowed_variables（别名）/ source=module / render_mode` 等旧字段；页面只保留 `page_key/title/command?/body_template/inserted_variables/enabled`。
3. **模块与能力清理**：删除 `CapabilityModule::{default_pages, default_placements, default_actions, render_page}` 旧菜单职责；删除 `capabilities::*::render_*` 中的按钮构造与旧 `dispatch::render_page`、`surface_bot::append_page_nodes`、旧 `a:capability:args` 降级路由；能力只保留变量数据、字段、动作、选项声明。
4. **模板清理**：根欢迎语/输入框提示/页面正文模板改为新架构页面数据（`MenuDoc` 内 `body_template`）持有；不再由模块 `default_template` 表偷偷兜底。
5. **重建设计**：以本文件 §2 为蓝图，用与编辑器手工创建同一套节点/动作字段构造 `MenuDoc`（纯数据，可 lint、可展示、可发布），不调用任何旧渲染函数；接入统一 doc renderer（`menu/doc_render.rs` 泛化为按节点类型 + 变量依赖渲染，模块只解析变量数据/动作）。
6. **验收**：删除旧路径后全局 grep 不得再有旧字段/旧渲染入口；默认菜单 lint 全绿；手机编辑态/实时预览/真实 Bot `/start` 输出一致；`ranking/ads/help/me/earn/assets/clone` 逐族对拍后合并。

## 4. 收口完成记录（2026-12-25）

- **旧菜单备份**：清理前已通过后台 API 导出 `bot_menus` 当前草稿、默认文档与 schema 到 `scripts/runtime/2026-12-25-menu-v4/backup-old-menu.json`、`orchestration-schema-before.json`、`cleanup-old-menu.sql`。
- **旧字段清理**：`PageDoc` 只保留 `page_key / title / command? / body_template / inserted_variables / enabled`，并对未知字段做反序列化拒绝；`blocks`、`module_key`、`scope_theme`、`allowed_variables` 别名、`source`、`render_mode`、页面级 `style/rule` 已删除。`BlockInstance`、`PageSource`、`PageRenderMode` 同步移除。
- **模块菜单职责清理**：`CapabilityModule` 只保留 `meta / manifest / capabilities / actions`；`default_pages/default_placements/default_actions/render_page/allowed_variables/blocks` 已删除，`all_blocks` 与 `registry.page_variables` 已删除。
- **唯一渲染器**：`menu/doc_render.rs` 对 root、能力入口页、命令页、按钮内部页统一渲染；页面正文与内联变量只消费 `capabilities/menu_data.rs` 的纯变量/依赖数据。`render_hot_page`、`render_discover_categories`、`render_rank_overview`、`render_me_*`、`render_ads_center`、`render_help_*`、`render_earn_*` 等旧菜单页面构造器全部删除。仅保留与菜单无关的搜索结果、互推落地页、群设置页与广告/充值事务结果页。
- **默认菜单重建**：`menu/defaults.rs` 直接按 `MenuDoc` 的 `PageDoc + PlacementNode + ActionRef` 字段构造 46 页、176 节点、166 动作的纯数据预设（root 9 入口、hot、discover、ranking 5 页、ads 10 页、help 8 页含 privacy、me 10 页、earn 6 页、assets 2 页、clone 1 页），不调用任何模块默认页/旧页面渲染函数。编辑器「从模板新建」保存后 `has_menu=true`，草稿与手工创建产物同构，lint 0 错 0 警告，页面无旧字段。
- **路由与预览**：`OpenPage` 按目标页面渲染；`ViewSwitch`/数据依赖按 `view.args` 重渲染；`InlineVariable` 依依赖声明区分「重渲染文档页 / 执行能力动作」；交互执行恢复走真实 `TgRewardCheck` 动作分发；`MenuRouterOutcome::CapabilityAction` 让回调和预览共用同一执行/刷新路径。
- **验证**：`cargo check --workspace` 通过；`cargo test --workspace` 62 个套件 / 499 passed（Bot 118、Admin Console 39）；JS 18 文件语法通过；`check-template.js`（9 入口、0 lint、0 错误）、`qa-layout.js`（3 视口）、`qa-menu-ui.js` 20/20、`qa-phone-commands.js` 18/18、`qa-hot-doc.js` 5/5、`qa-discover-doc.js` 6/6、`probe-menu-v5.cjs`（46 页 + 9 条命令全部可渲染）全部通过。

> 本文 §2.3 为清理前重建蓝图；最终实现以 `crates/sousou-bot/src/menu/defaults.rs` 与 `menu/doc_render.rs` 为准。
