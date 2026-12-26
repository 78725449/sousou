# Bot 菜单编排契约（v5，2026-12-25 最终收口）

> 交互与视觉见 `docs/menu-orchestration-v4.md`（§10.10 为最终收口），人工同构菜单蓝图与验收记录见 `docs/menu-v5-manual-blueprint.md`。
> **2026-12-26 目标态说明**：本文件记录当前已落地的 v5 实现（仍含 `ButtonSource`/`ActionVerb`/静态分类，待整改）。最新三层模型（命令=入口、动作=API 能力、菜单=装配）与整改顺序见 `docs/capability-plugin-plan-2026-12-25.md` §13；整改完成前不要按旧静态分类继续扩展示例。
> **2026-12-25 去模板化决定**：应用代码不保存任何默认菜单、默认页面或页面正文模板；没有菜单就是空状态，不回落代码预设。菜单数据只存在 `bot_menus` / `bot_menu_revisions`，人工创建页面只有 `root`、BOT 的 `cmd:<command>`、频道/群组的 `cmd:<surface>:<command>`（surface=channel/group）与 `p:<node_key>` 内部页（`p:` 继承父页作用域）；当前菜单由人工同构产物写入开发内存存储并导出快照，生产环境用同一 API/存储路径显式导入发布。

> 唯一事实源：`sousou-core::menu::MenuDoc` + `bot_menus` / `bot_menu_revisions`。旧 `menu_items`、旧全局根文案设置、旧 `/api/admin/menu-items*` / `menu-root` / `blocks` / `page_variables` / 模块默认页面与旧 `render_page` 路径均已删除，不保留兼容旁路。

## 1. 归属与入口

- 只有系统级 BOT 拥有可编排菜单：env 主 BOT + DB 中 `owner_tg_uid IS NULL` 的系统 BOT。
- 每个系统 BOT 1:1 一份菜单：草稿 + 不可变版本历史 + 发布指针；支持发布与回滚（回滚追加新版本）。
- 唯一入口：`BOT管理 → 菜单编排` 顶部系统 BOT 选择器；系统 BOT 列表不加「菜单」列，克隆 BOT 不在选择器中。
- 用户克隆 BOT 是用户资产：`bot_instances.parent_bot_username` 指向克隆来源系统 BOT，运行时跟随父系统 BOT 当前已发布菜单；缺失或父 BOT 非系统级时回落主系统 BOT；主系统 BOT 也无已发布菜单时为空菜单（空正文、空按钮），绝不由代码合成页面。
- 克隆 BOT 列表列固定：`渠道（母系统 BOT）/ 受益人（克隆用户）/ BOT（子 BOT）/ 类型 / 人数 / 功能状态 / 操作`。

## 2. 存储

- `0061_bot_menus.sql`：`bot_menus`、`bot_menu_revisions`、`bot_instances.parent_bot_username`。
- 旧 `menu_items` 与旧全局根文案/输入提示设置已由迁移删除。
- `StorageRepository` 方法：`get_bot_menu / save_bot_menu_draft / publish_bot_menu / list_bot_menu_revisions / rollback_bot_menu / set_bot_parent / list_system_bots`。
- 升级/清理旧架构时先备份 `bot_menus` 与 `bot_menu_revisions`（本次备份在 `scripts/runtime/2026-12-25-menu-v4/`，并附 `cleanup-old-menu.sql`），清空后由编辑器「新建菜单画布」手工创建，或用 `scripts/runtime/2026-12-25-menu-v4/import-manual-menu.py` 通过同一后台 API 显式导入人工同构快照并发布。

## 3. MenuDoc 数据模型

```text
MenuDoc {
  schema_version: 4,
  root_text: String,           // /start 第一条欢迎语模板
  start_hint_text: String,     // /start 第二条输入框提示模板
  pages: BTreeMap<PageKey, PageDoc>,
  nodes: Vec<PlacementNode>,
  actions: BTreeMap<ActionKey, ActionRef>,
}

PageDoc {                       // deny_unknown_fields：旧字段直接拒绝
  page_key, title, command?, body_template, inserted_variables[], enabled
}

PlacementNode {
  node_key, page_key, slot, order, label, icon, source, registry_key,
  variable_key, template_key, action_key?, style{}, rule?, enabled
}

ActionRef { key, module_key, verb, target, params, confirm }
```

- `ButtonSource`: `blank | inline_variable | view_switch | interactive_execute | quick_function | page_entry | open_url | back`。
- `ActionVerb`: `open_page | run | search | open_url | open_webapp | copy_text | dynamic_var | prompt_input | text | nav_back | nav_home | refresh`。
- 短 key（`node_key`/`action_key`）≤12 位 base62；`m:<node_key>` / `a:<action_key>[:args]` 回调 ≤64 字节；菜单树最大深度由 `MAX_MENU_DEPTH=16` 约束（支持多层父子页面）。
- 页面不保留 `render_mode/blocks/module_key/source/scope_theme/allowed_variables/style/rule`；`p:<node_key>` 是按钮内部页，名称由父按钮决定；其他页面可编辑名称与正文。
- 动态变量是全局能力目录，任何页面正文都可插入；`inserted_variables` 记录当前页已插入变量，供内联变量按钮门禁与运行时依赖解析。
- 节点样式仅白名单 `button_style` 等；`rule` 是声明式规则，不引入脚本引擎。

## 4. 能力模块与数据供应

- 静态模块注册：`menu/registry.rs::all_modules()`；模块文件只声明 `meta / manifest / capabilities / actions`，不拥有页面、投放、动作或渲染器。
- 模块当前：`discover / hot / ranking / me / earn / help / assets / clone / ads`（`demo` 仅测试注册）。
- 页面渲染唯一入口：`menu/doc_render.rs::render_page`；页面正文变量、依赖按钮项与布局由 `capabilities/menu_data.rs` 从 manifest 声明与会话数据计算。
- 依赖项动作有三种：`Url`、完整 `RawCallback`、`ActionArgs`（绑定节点动作并追加 `:` 参数）；布局从 manifest 依赖声明的 `columns/max_items/max_rows/item_template` 读取。
- 依赖 `interaction` 决定带参运行语义：`page_entry`/`random_refresh`/`switch_view` 用于文档页导航或视图重渲染；`execute_action`/`input_action` 用于执行能力动作（避免与同名文档页冲突）。
- 应用不存在默认菜单或页面正文模板；`menu_data` 只按页面 `inserted_variables` 和 manifest 的变量/依赖声明提供数据，不按 `page_key` 前缀分发。当前基线是人工同构快照：130 页 / 385 节点 / 236 动作（`root` + 7 个 `cmd:<command>` + `p:<node_key>` 内部页），通过后台同一 API 保存并发布，lint 0 错误（无提醒通道）。
- `PageView` 仍是适配器输出与搜索/群设置/互推/广告与充值事务结果页载体；能力插件不构造菜单页按钮。

## 5. 校验、发布与动作

同一份 `sousou-core::menu::lint_menu` 用于草稿保存、发布、运行时动作与预览：

- 错误（阻断发布）：schema 版本、节点 key 重复/非法、空名称、层级越界、挂载页不存在、孤儿节点/页面、叶子缺动作或动作/引用不存在、容器同时绑定动作、OpenPage 目标缺失、Run 目标既不是文档页也未注册、URL 非法、复制文本长度越界、Search 关键词为空、内联变量未插入当前页或未选模板、同页多个 primary、回调超长等。
- lint 只输出阻断发布的 `errors`，不输出 `warnings`；菜单编排页不显示任何提醒栏、提醒条或提醒列表。编排不设标准动作：不检查内部页返回/首页、根菜单返回按钮冗余、内部页是否有按钮、显示规则是否为空；空内部页、空规则都是合法编排状态。
- `POST /api/admin/bot-menu/{bot}/draft`：`MenuDoc` 严格解析 + lint 后保存草稿（错误草稿可保存但不可发布）。
- `POST /api/admin/bot-menu/{bot}/publish`：lint 0 错误才发布新版本，记录本 BOT + 跟随克隆数。
- `POST /api/admin/bot-menu/{bot}/rollback`：回滚到目标版本并在历史追加新版本。
- 运行时：`m:<node_key>` 打开 `p:` 内部页；`a:<action_key>` 按 `ActionRef` 执行：
  - `OpenPage` → 目标 MenuDoc 页；`ViewSwitch` / 数据依赖 `switch_view` → 以 `view.args` 重渲染当前页或目标页；
  - 业务动作 → 回调层用真实 `TgRewardCheck` 调 `capabilities::dispatch::dispatch_action`；
  - `Refresh` → 重渲染当前页；`NavBack/NavHome` → 目标页或根；`Search` → 发送搜索提示；外链直接由 Telegram 按钮打开。
- 旧 `a:<capability>:args` 不再作为菜单页面渲染入口；保留的回调只服务于既有非菜单动作（如搜索/广告事务）并在找不到新 action key 时有限回退。

## 6. 后台 API 与预览

- `GET /api/admin/bot-menu?bot=<username>`：系统 BOT 列表、当前菜单状态、草稿/发布信息、版本摘要、跟随克隆数、schema、lint（不再下发 `default_doc`）。
- `GET /api/admin/orchestration-schema`：能力/动作/manifest/button_registry/commands（含 `kind`）/品牌/回复键盘；不再下发 `body_templates` 或 `page_template_keys`，模块不提供旧页面清单或 blocks。
- `GET /api/admin/menu-preview?bot=&mode=draft|published&uid=&name=&page_key=|node_key=&view=`：文档页统一走 `doc_render`；`capability+args` 只读映射仅作事务/动作结果预览，无独立结果页时返回 `{kind:"none"}`（200），不得回退根页；编排端据此回退按钮所在页。内联变量组按所在页预览，自有子页时打开子页；单个生成项执行自身动作。
- `POST /api/admin/bot-simulate`：命令、ReplyKeyboard 按钮与关键词走真实 `doc_render`/搜索管线，只读无副作用。
- 编排手机容器与真实 Telegram Bot 都以 `MenuDoc` 为唯一数据源：真实 Bot 由 `doc_render` 自渲染（含自身 `✓` 视图标记）；编排手机容器以 `MenuDoc + selectedNodeKey` 投影按钮与选中态，`/api/admin/menu-preview` 的派生 rows 只按 `node_key` 回指文档节点作为数据，容器统一使用 `.phone-kb-btn.is-selected` 蓝色描边且不透传 Bot 的 `✓` 文本样式；后台预览不写业务状态。

## 7. 已删除的旧架构清单

- `PageRenderMode / PageSource / BlockInstance`；`PageDoc` 的 `render_mode/blocks/module_key/scope_theme/source/allowed_variables/style/rule`。
- `CapabilityModule::{default_pages,default_placements,default_actions,render_page,allowed_variables,blocks}` 与 `all_blocks`、`registry.page_variables`、`default_pages_from_modules`。
- 旧菜单页面构造器（`render_hot_page`、`render_discover_categories/keywords`、`render_rank_overview/board`、`render_me_*`、`render_ads_center`、`render_help_*`、`render_earn_*` 等）与 `append_page_nodes / apply_page_body_override / render_doc_page` 过渡路径。
- 后台前端旧 PageDoc 字段与服务端解析旧字段的兼容分支。

- `menu/defaults.rs`、`default_menu_doc`、`body_vars::default_template`、`all_templates`、`page_template_key(s)`、`body_template_default/key` 与「从模板新建」入口。
