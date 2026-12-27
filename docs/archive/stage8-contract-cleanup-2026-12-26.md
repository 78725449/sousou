# 阶段 8 · 契约冻结、旧兼容清零与动作/视图收敛（2026-12-26）

> 状态：已完成。目标是把阶段 0–7 的 v5 三线契约真正落到代码、数据与门禁：旧兼容零残留、动作只保留原子能力、视图归 MenuDoc 页面、变量声明绑定生产输入。

## 1. 契约冻结点

- 命令：`commands.rs` 13 条入口，严格 `bot / channel / group` 作用域；`message.rs` 只保留统一斜杠分发与 `/start` 深链前置钩子；新增频道 `channel_post` 命令路由。
- 动作：41 个动作、13 个入口、19 个变量。删除旧固定包装与重复查询：
  - `hot.window.*`（5）删除，保留 `hot.keywords.query(window)`；
  - `ranking.board.*`（7）与 `ranking.board.goto` 删除，保留 `ranking.entries.query(board, sub, sort, minor, page)`；
  - 删除无消费者的 `discover.category_keywords.query`；
  - 新增 `group.settings.open / group.settings.toggle`、`search.peer.view`。
- 变量：`VariableDef` 新增 `producer_inputs`（字面量且按动作 schema 校验）。热搜 5 个时间窗变量、榜单 4 个榜单变量分别固定生产输入；不再把视图组合注册成动作。
- 菜单数据：人工同构 v5 快照收敛为 **138 页面 / 387 按钮**；删除 `page:migrated:0116`、`page:migrated:0054`、`page:migrated:0059` 等重复/不可达页；热搜与榜单改为“入口页 + 视图页”；新增 `cmd:group:config`、`cmd:channel:config` 入口页。
- 回调：只保留 `v5p:` / `r:` / `a:` / `s:` / `t:`；动作回调为 `a:<action_id>[:key=value...]` 并按输入 schema 严格解析；未知动作不再静默 Ack。删除 `m:`、`g:`、`s|`、`resolve_action_alias`、`resolve_ads_keyword_alias` 与全部旧别名。
- 群设置：`g:` 状态机删除；群设置通过 `group.settings.open/toggle` 动作和动态结果页承载。
- 旧页面构造：删除 capabilities 中的 `nav.start`、旧别名按钮与旧 helper；保留的 `capabilities/*` 仅作为动作 handler 的动态展示/数据辅助（搜索、广告交互、群设置、互推落地等）。
- 回复键盘：删除硬编码 `REPLY_KEYBOARD`、`reply_keyboard_action` 与按变量名猜页逻辑；输入框占位符仍从 `INPUT_FIELD_PLACEHOLDER` 投影。
- 后台 API：删除重复 `/api/admin/orchestration-catalog` ；`bot-menu` 返回的 `catalog` 为唯一目录，`schema` 不再重复 commands/actions/variables；`schema.body_vars` 仅服务编辑器变量芯片。
- 前端：清理未使用 import/export、旧 `showContextMenu` 路径及 52 个无引用菜单/手机旧 CSS 类（约 6KB）；菜单编排状态机与 v5 快照保持阶段 7 交互契约。

## 2. 旧符号/旧协议门禁

`stage5_governance.rs` 除既有旧壳符号外新增禁止项：
`resolve_action_alias`、`resolve_ads_keyword_alias`、`nav.start`、`fn menu_callback`、`fn action_callback`、`group_action`、`hot.window.`、`ranking.board.`、`discover.category_keywords.query`、`"m:`、`"g:`、`"s|`。

新增/更新测试：
- `commands::tests::command_lookup_never_crosses_scope`：私聊与群组/频道命令查找严格隔离。
- `OrchestrationCatalog::validate`：变量 `producer_inputs` 必填字段、未知字段、类型/Select 值校验。
- `stage5_governance::migrated_v5_manual_menu_snapshot_validates_against_frozen_catalog`：138/387/41/13/19 契约快照校验。
- `features::tests::every_frozen_catalog_action_definition_is_registered_without_drift` 等：catalog 与运行时注册零漂移。

## 3. 验证

- `cargo check --offline --workspace`：通过，0 第一方 warning。
- `cargo test --offline --workspace --quiet`：通过，0 failed（日志 `scripts/runtime/2026-12-26-contract-cleanup/test-workspace-final.log`）。
- `cargo test --offline -p sousou-core --tests --quiet`：通过。
- JS `node --check`：菜单编排 7 个模块通过。
- 后续执行：v5 快照导入 + 后台编排 Playwright 回归（实机/浏览器验收见收尾日志）。

## 4. 边界说明

- 动作结果页（搜索、广告确认/订单、群设置动态面板、互推落地）仍可由动作返回 `PageView`，但它们属于动作自身交互/系统搜索管线，不承载静态菜单树，也不生成旧导航动作按钮。
- 群管治理指令（`/warn /ban /mute /verify /mygroup` 等）由群管事件域处理，不进入菜单编排左列；菜单注册表只管理可编排入口。
