# 阶段 4 · v5 编排器、后台 API 与 Bot 运行时切换（2026-12-26）

> 状态：已完成。契约依据 `docs/capability-plugin-plan-2026-12-25.md` §13.6 与 stage0 冻结产物。

## 1. 三线落地

### 命令线
- `sousou-bot/src/commands.rs` 成为唯一命令注册表：13 条冻结 `EntrypointSpec` 与 stage0 fixture 逐字段一致；`kind=menu` 才进入编排器左列。
- Bot 命令兜底路由只读 `CommandSpec.target`：`Page` 打开 v5 页面，`Action` 进入唯一 `ActionRegistry`；不再查询旧能力清单。
- `features::catalog` 投影 `actions(52) / entrypoints(13) / variables(13)`，`admin_orchestration_catalog` 与菜单 API 共用同一目录。
- 保留 `commands.rs` 的 Telegram `published_for` 投影；频道 `config` 归 `channel` 作用域，群组 `config` 为 `group + admin_only`。

### 菜单线
- `sousou-core/src/menu/contract.rs` 成为唯一菜单模型：`schema_version=5`、独立 `PageDoc`、独立 `ButtonDoc`、四类绑定 + `Unbound` 草稿态。
- 后台 `GET /api/admin/bot-menu` 返回 v5 `draft_doc/published_doc/revisions`、`catalog`、`schema.body_vars` 与 v5 lint（`ContractViolation` 映射为 `lint.errors`）。
- `POST .../draft` 接受校验未通过的 WIP 草稿（支持创建未绑定按钮后立即配置）；`publish` 必须 `MenuDoc::validate(catalog)` 零错误；回滚仍追加版本。
- `GET /api/admin/menu-preview` 走 v5 dry-run：按 `page_id` 渲染 v5 `PageView`，按 `action` 走 `ActionRegistry` 预览；预览上下文 `preview=true` 零副作用。
- `sousou-bot/src/menu.rs` 仅暴露 v5 门面：`start_page_for`、`render_menu_command_page`、`render_menu_page`、`preview_*`；运行时只消费 `MenuDoc + OrchestrationCatalog + ActionRegistry`。
- `v5_runtime` 支持 Page（`v5p:<fnv1a>`）/Action（`a:<action_id>`）/Url/Variable 四类按钮；变量按钮读取 producer 数据并按模板布局生成网格；页面正文按 `inserted_variables` 解析系统变量与动态变量。
- `callbacks.rs` 接入 `v5p:` 页回调；旧 `m:` 回调只刷新到 v5 `/start`，不保留双运行时。

### 动作线
- 全部 52 个冻结动作注册在 `features/*`，由 `ActionRegistry` 执行；旧 `legacy_actions.rs`、`capabilities/dispatch.rs`、旧菜单 router/registry/button_registry/doc_render/surface_bot 全部移除。
- 旧回调别名保留在 `handlers/action_runtime.rs::resolve_action_alias`；`search.peer` 细节卡改为直接渲染 `Option<PageView>`，不再依赖旧动作壳。

## 2. 前端编排器（`menu_editor/` + `bot_menu.js`）

- 左列：`BOT / 频道 / 群组` 扁平文本渠道选择器；命令来自 `catalog.entrypoints(kind=menu)`；文件夹式虚线树、默认折叠、每命令一条 `expandedPaths` 路径（同命令同时只开一条分支，嵌套路径可保持展开，切换命令互不干扰）。
- 每个命令树：`📄正文` 与按钮同级；按钮前缀由绑定直接得出 `页面· / 动作· / 变量· / 链接·`；未绑定草稿临时显示 `按钮·`；页面目标可展开，遇到循环展开链仍显示行但不继续展开。
- 手机：9:16 常显；渠道主题切换头像/头部颜色；右键命令气泡只保留 `引用回复`（创建该命令唯一页面）；右键按钮菜单仅 `创建按钮 / 内联变量 / 复制按钮 / 隐藏按钮(恢复显示) / 删除按钮`，无旧静态分类、无四方向添加组。
- 内联变量子菜单只列当前页面 `inserted_variables` 中每个变量声明的模板；无已插入变量时禁用并提示。
- 右侧三段：页面名称+页面正文（系统变量芯片 + 全局 `＋ 动态变量` 13 项）→ 按钮标签条（按 `slot/order/id`）→ 当前按钮区（`按钮名 + 触发(页面/动作/链接) + 同名选择器`）；变量按钮不进入下区；页面选择器含 `＋ 创建页面` 与除当前页外的全部页面；动作选择器选定即完成；链接选择器自由文本。
- 同步：单一状态记录 `channelTab / command / selectedPageId / selectedButtonId / previewPageId / expandedPaths`；左树、手机、右侧标签条选中态与预览统一；树/手机/标签条共用 `drag.js` 重排并写回 `slot/order`。
- 预览：`refreshPreview` 调 v5 `menu-preview?page_id=`，草稿暂不合法时自动退回本地文档渲染。

## 3. 验证

- `cargo test --offline --workspace --quiet`：63 个测试套件全部通过，0 失败（日志 `scripts/runtime/2026-12-26-stage4/cargo-test-workspace.log`）。
- `cargo build --offline -p sousou-server --bin sousou`：通过（新 JS/CSS 嵌入二进制）。
- JS 语法：`node --check` 全部修改文件通过。
- Playwright QA（`scripts/runtime/2026-12-26-stage4/qa-stage4-*.cjs`）：
  - 1600×1000 无页面溢出，手机 `486×864` 精确 9:16；
  - 9 个入口按钮、9 条命令、13 个动态变量、130 页面选项、52 个动作选项正确；
  - 树嵌套展开/单支切换、右键菜单、内联变量子菜单、创建/配置/删除按钮、三处同步、群组 `/config` 引用回复建页全部通过；
  - 页面异常 0，`[object Object]` 0。
- 人工同构 v5 快照（130 页 / 385 按钮 / 13 变量）经草稿校验 `lint 0 errors` 并发布成功。


## 4. 阶段 6 补充（2026-12-26）

阶段 4 基础上又补齐了页面数据源管理（`＋ 数据源` / 移除保护）、可搜索页面/动作选择器、手机关键词搜索模拟、标准 dry-run 结果种类（page/toast/prompt/refresh/none）、producer 单次渲染记忆化与只读动作门禁。详见 `docs/stage6-optimization-closure-2026-12-26.md`。


## 5. 页面进入与按钮定位语义修正（2026-12-26）

- 手机左键点击 `ButtonBinding::Page`：进入目标页后清除 `selectedButtonId`，令 `selectedPageId = previewPageId = 目标页`；右侧整个区域（页面区、按钮条、当前按钮区）立即表示目标页，当前按钮区隐藏。
- 左树 `页面·` 行左键同样进入目标页并切右侧目标页；展开/收起仍只由箭头控制。
- 右侧中部按钮条左键点击：只执行“定位/选中”，等同左树右键定位的选中效果，不执行、不进入目标页；自动展开左树路径使对应按钮行可见并高亮，手机与按钮条显示同一 `is-selected`，下部显示 `按钮名 / 触发 / 同名选择器`。
- 手机/左树右键按钮：停留在按钮所属页面，选中按钮并弹出管理菜单，不进入目标页。
- Playwright 回归 `qa-stage4-page-flow.cjs`：`/start` 左键进入“发现”后右侧页面名为“发现”、按钮条为“换一批/分类列表/返回”、下区隐藏；点击右侧“返回”后手机仍停留“发现”、左树定位 `页面·返回`、按钮条/手机高亮“返回”、下区显示 `按钮名/触发/页面选择器`；右键手机“返回”停留发现并弹菜单；consoleErrors=0，httpErrors=0。
