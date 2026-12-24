# Bot 菜单编排契约（v3，2026-12-24）

> 唯一事实源：`sousou-core::menu::MenuDoc` + `bot_menus` / `bot_menu_revisions`。
> 旧 `menu_items`、全局 `bot_menu_root_text` / `bot_menu_start_hint`、旧 `/api/admin/menu-items*` 与 `/api/admin/menu-root` 已退役并删除，不保留双写/双读或兼容入口。
> v3 之前的旧契约归档于 `docs/archive/bot-menu-contract-pre-v3.md`。

## 1. 归属与入口

- 只有系统级 BOT 有菜单：env 主 BOT + DB 中 `owner_tg_uid IS NULL` 的系统 BOT。
- 每个系统 BOT 1:1 一份菜单（草稿 + 已发布版本历史）。
- 唯一入口：`BOT管理 → 菜单编排`，页面顶部选择系统 BOT；系统 BOT 列表不加「菜单」列，克隆 BOT 不出现在选择器中。
- 用户克隆 BOT 是用户资产：`bot_instances.parent_bot_username` 指向克隆来源系统 BOT；运行时跟随父系统 BOT 当前已发布菜单。
  - 父记录缺失或非系统 BOT → 回落主系统 BOT；
  - 主系统 BOT 无已发布菜单 → 回落模块注册表默认菜单。
- 克隆 BOT 列表列：`渠道（母系统 BOT）/ 受益人（克隆用户）/ BOT（子 BOT）/ 类型 / 人数 / 功能状态 / 操作`；唯一「受益人」列，不设「来源」列。

## 2. 存储与迁移

- `0061_bot_menus.sql`：`bot_menus`、`bot_menu_revisions`、`bot_instances.parent_bot_username`。
- `0062_drop_legacy_menu.sql`：删除 `menu_items` 与旧 `bot_menu_root_text` 设置。
- `0063_drop_legacy_start_hint.sql`：删除旧 `bot_menu_start_hint` 设置。

`/start` 第一条欢迎语与第二条输入框提示均归属 `MenuDoc`（`root_text` / `start_hint_text`）；克隆 BOT 跟随父系统 BOT 的同一份菜单。
- `StorageRepository` v3 方法（Memory 与 PostgreSQL 同步）：
  `get_bot_menu / save_bot_menu_draft / publish_bot_menu / list_bot_menu_revisions / rollback_bot_menu / set_bot_parent / list_system_bots`。
- 发布：事务内取 `MAX(version_no)+1` 写 revision，并更新 `bot_menus` 草稿和发布指针。
- 回滚：读取目标版本后追加一个新版本并移动发布指针；历史不删除。
- 克隆创建的两条路径（Managed Bot 与手动 Token）均写 `parent_bot_username = 当前 ctx.endpoint.username`；非系统 BOT 拒绝。

## 3. MenuDoc 契约

```text
MenuDoc {
  schema_version: 3,
  root_text: String,        // /start 第一条欢迎语模板；空串用内置 root 模板
  start_hint_text: String,  // /start 第二条输入框提示模板；空串用内置 start_hint 模板
  pages: BTreeMap<PageKey, PageDoc>,
  nodes: Vec<PlacementNode>,
  actions: BTreeMap<ActionKey, ActionRef>,
}
```

- `PageDoc`：`page_key / title / body_template / blocks / allowed_variables / scope_theme / style / rule / enabled`。
  - 根页面 `root`；容器按钮的内部页 `p:<node_key>`；模块页面（如 `hot`、`discover`、`me.overview`）由能力模块提供。
  - 模块页面的 `body_template` 覆盖只替换正文模板，动态变量与按钮仍由模块渲染器生成（`RenderPlan.body_template` 保留模板元数据，`apply_page_body_override` 统一应用）；保存时校验模板变量作用域。
- `PlacementNode`：`node_key / page_key / slot / order / label / icon / trigger / action_key / style / rule / enabled`。
  - 最多 3 级；叶子必须绑定动作；有内部页或子节点的容器不能再绑定执行动作。
  - `trigger`: `inline | new_message | url | webapp`。
- `ActionRef`：`key / module_key / verb / target / params / confirm`。
  - `ActionVerb`: `open_page | run | search | open_url | open_webapp | copy_text | dynamic_var | prompt_input | text | nav_back | nav_home`。
  - `node_key`、`action_key` ≤12 位 base62；回调 `m:<node_key>` / `a:<action_key>` ≤64 字节。
- `Rule`：声明式 `all: [{ fact, op, value }]`；不引入脚本/表达式引擎。
- `Style`：白名单字段（如 `button_style`），禁止自由 CSS/JS。

## 4. 校验与发布门禁

同一份 `sousou-core::menu::lint` 用于草稿保存、发布和运行时动作校验：

- 错误（阻断发布）：层级超过 3、孤儿节点/页面、空名称、叶子缺动作、动作或目标不存在、目标暂未开放、容器同时绑定动作、跨主题动作、动态变量越域、非法 URL、纯文本长度越界、callback 超长、同页多个 primary。
- 提醒（不阻断）：内部页缺少返回/首页出口、根页面放返回/首页、空内部页、空规则等。
- 发布前前端弹出影响说明（本 BOT + 跟随克隆数）和发布说明；有 error 时发布按钮禁用；支持历史版本一键回滚。可自动修复项（容器动作、缺失出口）提供「一键修复」。

## 5. 能力模块与 Bot 适配器

- 编译期静态注册表：`sousou-bot/src/menu/registry.rs::all_modules()`；新增模块 = 一个模块文件 + 注册表一行。
- `CapabilityModule` 拥有：`meta / blocks / actions / default_pages / default_actions / default_placements / allowed_variables / render_page / handle_action`。
- 当前模块：`discover / hot / ranking / me / earn / help / assets / clone / ads / demo`。
- 默认菜单由各模块默认页面、动作和投放生成；不再维护第二份手写种子。
- 共享区块：`shared.text_panel / link_grid / numbered_list / stat_row / kv_summary / task_list / action_row / pager_bar`；模块区块如 `discover.recommendations / discover.category_grid / ads.catalog / ads.orders / demo.sample`。
- Bot 实例上下文继续使用 `BotRuntimeContext`，不复制新身份结构；`BotSurfaceAdapter` 输入 `RenderPlan` 产出 `PageView`，Telegram/capture/后续 MiniApp/通知共用同一 Plan。

## 6. 运行时回调与交付

- 容器按钮：`m:<node_key>`；节点存在且启用则渲染内部页，缺失或停用则提示「菜单已更新」并回根菜单。
- 叶子按钮：`a:<action_key>`；动作存在且启用才路由执行，否则刷新根菜单。
- `a:<capability>[:args...]` 继续用于模块页面内部能力按钮，不用于菜单树叶子。
- `open_page / run` 在运行时复用同一 lint；跨主题、动态变量越域、非法目标即使伪造回调也拒绝。
- `nav_back / nav_home` 为显式可选系统导航动作，不自动注入；`nav_back` 返回父页或根，`nav_home` 回当前 BOT 根。
- 旧已发消息的 `m:<hash>:<node_id>` 只提示刷新回根，不双读旧树。
- 克隆 BOT 的克隆入口仅在预览或非克隆上下文中可执行；交付层改写为回主系统 BOT 的深链，没有可跳转系统 BOT 时隐藏该按钮。
- 触发方式为 `new_message` 时，回调出口发送新消息而非编辑当前消息。

## 7. 后台 API

- `GET /api/admin/bot-menu?bot=<username>`：系统 BOT 列表、当前 BOT、草稿、已发布信息、版本摘要、跟随克隆数、默认模板、模块 schema、lint。
- `POST /api/admin/bot-menu/{bot}/draft` `{ doc }`：解析、lint、保存草稿；错误草稿可保存但不能发布。
- `POST /api/admin/bot-menu/{bot}/publish` `{ doc?, note }`：lint 通过才在事务中发布；失败返回 `400 { error, lint }`。
- `POST /api/admin/bot-menu/{bot}/rollback` `{ version_no, note }`：追加回滚版本。
- `GET /api/admin/bot-menu/{bot}/revisions`：版本摘要。
- `GET /api/admin/menu-preview?bot=&mode=draft|published&uid=&name=&node_key=|page_key=`：真实 capture，不写 traffic、不发 Telegram。
- `/api/admin/orchestration-schema` 从模块注册表派生 `modules / blocks / actions / system_actions`，并下发 `body_vars / body_templates / page_template_keys`（页面 key → 正文模板 key），不再手写 kinds。
- `POST .../draft` 与 `publish` 在保存前校验 `root_text / start_hint_text / PageDoc.body_template` 的变量作用域；未知变量返回 400。
- 非系统 BOT 调用 bot-menu 写/发布/回滚 API 返回 400；克隆 BOT 不能独立配菜单。

## 8. 编辑器交互

- 布局：顶部全局条（系统 BOT 选择、发布状态、自动保存、预览版本/身份、跟随克隆数、历史版本、发布）+ 左侧当前按钮树（桌面默认显示，窄屏自动收起）+ 中间手机画布 + 右侧属性面板；手机、左列、右侧面板同高对齐，手机随窗口缩放完整显示，不产生整页翻页。
- 左列不再展示全量总按钮与“X 个按钮”计数；未选中按钮时只显示提示，选中后显示祖先路径（标“上级”）+ 当前按钮 + 其下级子树，并支持在当前按钮树内搜索。
- 右键手机屏空白直接新增未配置的空白按钮，自动选中并在右侧面板载入其属性；右键已有按钮先载入右侧面板，再提供进入内部页、加子按钮、在此后插入、下方新起一行、复制、删除以及返回上一页/返回首页快捷项；不另开组件/分类选择弹窗。
- 三区职责：手机 = 视图与创建（右键创建/插入/复制/隐藏/删除、左键选中/进入/实时预览）；左侧 = 当前选中按钮的祖先路径 + 下级子树概览；右侧 = 配置编辑（标题、触发、目标、参数、外观、规则、页面设置）。
- 右侧节点面板不重复创建/删除/隐藏/进入内部页：`启用这个按钮` 复选框与底部动作条已移除，隐藏统一走手机右键「隐藏按钮/恢复显示」；容器页面标题、正文、区块只在 `页面设置` 编辑。
- 右侧面板用人话分区：`按钮`、`点了之后`、`更多设置`（外观、谁可以看到）；不显示内部领域术语或原始 key。
- 欢迎语/页面正文/资料页等模板文本区统一复用 `views/menu_editor/token_editor.js`（唯一实现，不造第二套）：可编辑文案 + `contenteditable=false` 的变量胶囊；`{key}` 保存为规范模板。配置变量来自系统设置品牌配置（`{品牌}` `{英文}` `{频道}` `{备用}`），胶囊显示当前配置值，未配置显示变量名；动态变量按 `body_vars.dynamic[].templates` 作用域过滤，通过文本区下方「＋ 动态变量」弹层插入，胶囊完整显示当前页面的实时内容（保留换行）；支持 Telegram HTML 编辑/序列化、粘贴解析、整体删除 token、清空恢复内置模板。
- 覆盖范围与旧版对齐：根欢迎语（第一条）、输入框提示（第二条，`start_hint`）、容器内部页正文（`submenu` + `{按钮名}`）、模块页面正文（`hot / discover / ranking / me / help / earn / assets / clone` 等由 `page_template_keys` 映射，动态变量从 `menu-preview` 实时回填）、Bot 资料页（名称单行 + 简介/描述 Token 编辑器，复用 `/api/admin/bot-profile`）、左下角 BotMenuButton 文案（点击手机底部按钮打开快速编辑，复用 `/api/admin/brand`）。
- `点了之后` 使用可搜索的分组目标选择器，只列当前父级主题允许的目标与按钮行为；目标按真实参数去重匹配；动态变量只列当前页面允许变量；第 3 级不能加子级；Planned 目标置灰。
- 草稿自动保存；有 error 时发布按钮禁用；发布弹窗给出影响说明；历史版本可一键回滚。
- 源码：`views/bot_menu.js` 入口 + `views/menu_editor/{state,phone,context,inspector,token_editor}.js`；样式在 `admin.css`，满足 CSP `style-src 'self'`。
- 视觉基线：手机预览与右侧面板必须复用既有 `bot-designer` / `phone-*` / `bot-inspector-*` 骨架和 `admin.css` 原样式，不另造平行 UI；v3 只接入菜单数据、草稿/发布与右键创建能力。

## 9. 验证与保护基线

- `cargo check --workspace`、`cargo test --workspace`。
- 全部后台 JS：`node --experimental-default-type=module --check`。
- Edge/CDP 实测：模板新建、空白新增按钮、右侧搜索分组目标、右键载入、叶子/容器点击、内部页加子按钮、实时预览交互与返回、设置返回首页、发布、回滚。
- 不改变搜索、评分、四榜、默认 `VERTICAL_PROFILE=video`、SafetySentinel、用户面交互和星索式直链结果卡。
