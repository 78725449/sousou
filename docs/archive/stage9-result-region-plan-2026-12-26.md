# 阶段 9 · 结果区局部刷新与动作边界整改计划（2026-12-26 冻结）

> 状态：**已实施并通过验收（2026-12-27）**。
> 当前运行基线：Stage 9（阶段 0–9 已完成，workspace 测试/门禁与 Playwright 回归通过）。
> 规范契约：`docs/result-region-contract.md`。本文只列实施目标、分步顺序与验收，不改变契约边界。

## 1. 目标

把 Stage 8 的三线主干推进到可长期维护的完整边界：

1. 动作结果明确区分 `Page`、`Region/Body Refresh`、`Data`、`NoPage`；
2. 动态变量形成有状态的结果区，支持局部正文刷新、分页控制和多结果区共存；
3. 结果区刷新正确保留 MenuDoc 页面壳与页面级按钮；
4. 动作按 `Direct / Template / Producer / Internal` 明确使用方式，编辑器与校验共用；
5. 交互令牌解决来源页、长关键词、区域状态和 64 字节回调限制；
6. 搜索、群管命令、权限、编辑器数据源全部收口到唯一实现。

## 2. 已确认问题 → 冻结决策

| 当前问题 | 证据位置 | 冻结决策 |
|---|---|---|
| `Refresh` 多种语义并存：成长开关跳 `/start`，`view.refresh` 又有 `r:` 特判 | `handlers/action_runtime.rs`、`menu/v5_runtime.rs` | 统一 `Refresh { scope: Body / Region(Option<key>) }`；MenuDoc 动作通过 `mi:` 令牌携带来源页/结果区；删除 `r:` 特判 |
| 发现页“换一批”返回裸 `PageView`，分类宫格和返回按钮丢失 | `features/discover/actions.rs`、`capabilities/discover.rs` | 返回 `Refresh(Region("推荐位"))`，轮次走发现会话；页面壳不动 |
| 分类关键词页丢弃 `words`，无关键词按钮 | `features/discover/actions.rs`、`discover-more-slot-contract.md` | 动态结果页渲染关键词宫格与返回按钮；分类预设宫格保持不变 |
| 动作选择器列出全部 41 个动作，Template/Producer/Internal 可被错误直绑 | `menu_editor/inspector.js`、`menu/contract.rs` | `ActionDef.binding_mode`；编辑器只列 Direct，发布前校验 |
| `PageContext` 在动作和模板中声明，但运行时没有提供并返回空值 | `menu/v5_runtime.rs`、`handlers/action_runtime.rs` | 从活动输入来源/模板绑定中移除；来源页/结果区只作系统上下文 |
| 长关键词直接拼入 `a:` 回调，超过 64 字节会丢按钮 | `menu/v5_runtime.rs` | MenuDoc 交互统一 `mi:<token>`，回调只带短令牌，服务端存来源/输入/续页状态 |
| 搜索有 `search_page_outcome` 与 `send_search` 两套请求/渲染管线 | `features/search/actions.rs`、`handlers/commands.rs` | 提取统一搜索执行服务；入口只在投递适配层不同 |
| 群管命令与 `/verify /mygroup /s /so /search` 绕过命令注册表，`/cancel` 有早分支 | `commands.rs`、`handlers/message.rs`、`handlers/commands.rs` | 全部斜杠命令注册进 `commands.rs`；Utility/Flow 指向 Action；Menu 才进左栏 |
| 编辑器变量来源重复：`catalog.variables`、`schema.body_vars.dynamic`、`SYSTEM_VARS`、token_editor/phone 硬编码 | `console/menu.rs`、`menu_editor/*.js` | 动态变量只认 catalog，配置变量只认 schema；预览按钮带稳定 `button_id`，不靠 callback 反推 |
| `capabilities/` 名称与实际职责不符，混合状态变更与展示 | `capabilities/group.rs`、`capabilities/mod.rs` | 改名 `result_views/`；状态变更迁回 `features/group/`；补资产访问权限 |

## 3. 全量修改目标

| 层 | 文件 / 模块 | 目标 |
|---|---|---|
| Core 契约 | `sousou-core/src/action/mod.rs`、`action/catalog.rs`、`action/entrypoint.rs`、`action/variable.rs` | 新增 `ActionBindingMode`、`VariableDef.pagination`、`EntrypointSpec.aliases`；移除 `InputSource::PageContext` / `VariableInputBinding::PageContext`；补对应校验与测试 |
| Core 菜单 | `sousou-core/src/menu/contract.rs` | `MenuDoc::validate` 按 `ActionBindingMode` 校验 Action 按钮；变量按钮与模板校验保持并适配新 catalog |
| Core 视图 | `sousou-core/src/view.rs` | 保留适配器无关 `PageView`；补结果区控制/来源元数据（用于预览稳定映射，不引入通用块 DSL） |
| Bot 动作模型 | `sousou-bot/src/actions/mod.rs`、`actions/session.rs` | `ActionOutcome::Data { rows, next_inputs }`、`Refresh { scope, inputs, text }`、`ActionEnv` 来源/命令上下文；统一结果区状态与交互令牌存储 |
| Bot 渲染 | `sousou-bot/src/menu/v5_runtime.rs`、`menu.rs` | 页面壳 + 多结果区组合；区域/正文刷新；`mi:` 回调和结果区下一页；删除 `view.refresh` 特判；禁止静默截断 |
| Bot 回调/投递 | `sousou-bot/src/callbacks.rs`、`handlers/action_runtime.rs` | `mi:` 路由、来源页/结果区刷新、`RegionContinuation`、长输入令牌；`Text/Page/Prompt` 等投递适配；删除 `r:` 特判 |
| Bot 功能动作 | `features/discover/actions.rs`、`features/discover/mod.rs`、`features/growth/actions.rs`、`features/system.rs`、`features/search/actions.rs`、`features/group.rs`、`features/assets/actions.rs`（及拆分的 `features/group/`） | 换一批 Region 刷新、发现轮次持久化、分类关键词宫格、成长开关 Body 刷新、`view.refresh` 回归 Direct、搜索共享服务、群管/资产权限 |
| Bot 搜索入口 | `handlers/commands.rs`、`handlers/message.rs`、`handlers/preview.rs` | 群内搜索与用户输入统一走搜索服务；预览通过同运行时模拟区域刷新 |
| Bot 命令 | `sousou-bot/src/commands.rs`、`handlers/message.rs`、`handlers/inline.rs`、`handlers/membership.rs` | 注册全部斜杠命令；`aliases`；`published` 与路由解绑；群管 Action + `GroupModerationPort`；`/cancel` 统一；频道 Action 明确处理 |
| Bot 结果页 | `capabilities/` → `result_views/`、`handlers.rs`、`handlers/preview.rs` | 改名、移出状态变更、统一页面/按钮构造协议、清理 `CAPABILITY_KEY` 与过时注释 |
| Admin API | `sousou-admin/src/console/menu.rs`、`handlers/preview.rs` | 移除 `schema.body_vars.dynamic`；返回新 catalog/动作绑定方式/分页能力；预览返回稳定 `button_id` 和区域刷新结果 |
| Admin 前端 | `menu_editor/state.js`、`token_editor.js`、`phone.js`、`inspector.js`、`context.js`、`bot_menu.js` | 单一变量源；动作选择器仅 Direct；手机预览直接按服务端 rows/稳定 ID 渲染；区域刷新保持页面上下文；统一渲染调度；删薄封装和死导出 |
| Fixtures | `orchestration-catalog.json`、`manual-menu-v5.json` | catalog 按新字段重新生成/冻结；MenuDoc 结构保持 138 页 / 387 按钮（如确需调整需单独说明并重新冻结） |
| 文档/门禁 | `result-region-contract.md`、`stage9-result-region-plan-2026-12-26.md`、`bot-menu-contract.md`、`command-registry-contract.md`、`stage5_governance.rs`、新测试 | 更新契约指针、旧符号门禁（`r:` 退出须在所有调用迁移之后）、结果区/命令/预览/分页验收用例 |

## 4. 实施阶段

### 9.0 契约与契约测试

- 更新 `result-region-contract.md` 与三份现有契约文档的 Stage 9 指针；
- 冻结 `ActionBindingMode`、`RefreshScope`、`ActionOutcome::Data.next_inputs`、`VariableDef.pagination`、`mi:<token>`、`EntrypointSpec.aliases`；
- 更新 `sousou-core` 契约类型/校验与 Stage 0 catalog fixture（先不改业务行为）；
- 为契约新增单测：绑定方式校验、分页 `next_inputs` 校验、`aliases` 唯一性、`PageContext` 禁止。

**退出标准：** `sousou-core` 测试通过；新增合同字段均有明确消费者与测试，旧动作定义可按新字段重新分类。

### 9.1 交互令牌与结果区运行时

- 引入 `mi:<token>` 交互令牌存储（`ActionInvocation` / `RegionContinuation`，复用会话/游标存储抽象，TTL，用户/会话绑定）；
- `v5_runtime` 生成 MenuDoc 交互令牌，页面壳 + 多结果区组合渲染；
- `action_runtime` / `callbacks` 支持 `Refresh { Body | Region }`、来源页/结果区解析、区域局部渲染；
- 删除 `view.refresh` 的 `r:` 特判；动作返回 `Refresh` 不再走 `start_page_for`；
- 变量结果分页：`next_inputs`、`VariableDef.pagination`、结果区“下一页”控制、禁止静默截断。

**退出标准：** 在 MenuDoc 非根页执行 `view.refresh`/开关动作保持当前页；区域刷新保留页面级按钮；长关键词通过 `mi:` 令牌可点击；不存在的下一页不显示。

### 9.2 真实场景迁移

- 发现页：`discover.recommendations.query` 使用持久化轮次；`discover.random_refresh` 改 `Refresh(Region("推荐位"))`；分类关键词动态页恢复关键词宫格和返回；
- 成长开关：返回 `Refresh(Body)`，不再跳根；
- 榜单/列表结果区：筛选/排序/翻页迁移到区域刷新和分页控制；
- 热搜/分类/资产变量宫格保留预设宫格，只增加分页/区域控制能力；
- 广告/群设置等动态结果页保持 `Page`，只做边界与权限校准。

**退出标准：** 发现页换一批、分类列表、分类关键词、成长开关、榜单翻页端到端通过；MenuDoc 页面壳与按钮不丢。

### 9.3 动作与搜索边界

- 41 个动作按 `Direct / Template / Producer / Internal` 完成分类并把 `binding_mode` 写入 catalog；
- 后台动作选择器过滤非 Direct；`MenuDoc::validate` 拒绝错误绑定；
- `Direct` + 必填输入要求输入处理器，注册阶段失败；
- 移除 `PageContext` 声明/绑定，清理运行时无用参数；
- 提取搜索共享执行服务，用户输入、群内搜索、模板搜索按钮、后台预览共用请求/渲染；
- `assets.asset.open` 补归属/管理员校验，`group.settings.toggle` 权限端口不可绕过；
- `help.tutorial.search_movie` 标记为唯一 Direct 预设动作。

**退出标准：** 编辑器不再出现无法独立执行的 Template/Producer/Internal 动作；搜索只有一套请求构造与渲染；动作权限测试通过。

### 9.4 命令注册化与上下文

- `commands.rs` 注册群管治理、`/verify`、`/mygroup`、`/cancel`、`/s /so /search`（搜索服务完成后）；
- 增加 `ActionInvocationContext`（消息、回复目标、命令参数等）与 `GroupModerationPort`，动作层不依赖 Telegram 类型；
- 增加 `EntrypointSpec.aliases`；`published` 只控制 Telegram 菜单投影，不阻断路由；
- 统一 `/cancel` 至 `system.cancel_input`，克隆 Token 旧 `PendingInputs` 迁移到 `ActionPrompt`；
- 频道 Action 目标明确实现或校验禁止；频道命令发布策略记录。

**退出标准：** `message.rs` 无群管/成员工具/群搜索业务分支；所有斜杠命令均在 `commands.rs` 注册（网关白名单仅 `/start` 深链与未注册命令拒绝）；群管权限与回复目标测试通过。

### 9.5 后台编排单源与清理

- 删除 `schema.body_vars.dynamic`；前端动态变量只读 `catalog.variables`，配置变量只读 `schema.body_vars.config`；删除 `SYSTEM_VARS` 与重复品牌映射；
- `MenuPreviewButton` 携带 `button_id`/区域/模板来源标识，手机按服务端 rows 渲染，不反推 callback；
- `MenuPreviewOutcome` 支持区域刷新预览，保持当前页/选中状态；
- `bot_menu.js` / `inspector.js` 渲染调度统一，删除 `renderButtonStripOnly`、死导出和重复 clear；
- `capabilities/` → `result_views/`，状态变更迁回 `features/group/`，清理旧命名与过时注释。

**退出标准：** 后端改一个变量元数据无需改前端映射；多按钮同动作/同模板预览命中正确；菜单编排 Playwright 回归通过。

### 9.6 全量验证与旧口径切换

- 完整跑 workspace 测试、JS 检查、Playwright；
- 更新 `stage5_governance.rs` 与新门禁：禁止 `r:` 双轨、旧回调、错误绑定方式；允许的网关例外清单固定；
- 计算并记录回归指标：41 动作分类、138/387 MenuDoc 不变量、结果区分页 `next_inputs` 校验；
- 只有全部通过后，把 `bot-menu-contract.md` / `command-registry-contract.md` / `AGENTS.md` 的运行口径从 Stage 8 切到 Stage 9。

## 5. 验收场景清单

1. **发现页换一批**：页面壳、分类文字、分类宫格、返回按钮保留；推荐位更新；轮次重复刷新保持；左树/右侧选中不跳。
2. **分类列表**：仍可通过“内联变量”直接生成预设宫格；点击分类打开动态结果页，显示关键词按钮宫格与返回；不出现空文本页。
3. **榜单/关键词结果刷新**：筛选/排序/翻页只更新结果区，页面级按钮不动；`next_inputs` 为空不显示下一页；溢出不被静默截断。
4. **成长开关 / 刷新当前页**：非根页面点击后仍停留当前页且正文刷新；`view.refresh` 不依赖特殊前缀；动作回调不跳 `/start`。
5. **长关键词**：热搜关键词超过 64 字节时按钮仍存在、可点击；回调只含短令牌。
6. **群管命令**：`/warn`、`/del` 等能拿到回复目标；管理员校验在动作层；`/s /so` 路由到搜索且不进左栏/Telegram 主菜单；`/config` 仍在左栏。
7. **预览**：多按钮同动作/同模板时点击命中正确；区域刷新预览保持页面/选中状态；运行时“下一页”不出现在左树或右侧按钮标签条。

## 6. 门禁与验证

- Rust：`cargo check --offline --workspace`；`cargo test --offline --workspace --quiet`；
- JS：`node --check` 覆盖 `admin/js/views/bot_menu.js` 与 `menu_editor/*.js`；
- Playwright：现有阶段 7/8 回归 + 新增结果区、换一批、分类关键词、长关键词、群管、预览映射场景；
- 运行输出/报告统一放 `scripts/runtime/<任务>/`；不修改 `suoyin/`；
- `MenuDoc` 基线保持 138 页 / 387 按钮；catalog fixture 更新后在测试中做零漂移校验；
- `r:` 退出门禁必须在所有运行时调用迁移之后启用，不提前删除仍被使用的路径。

## 7. 迁移与风险控制

- **无 MenuDoc 数据迁移**：结果区状态/令牌只存在运行时；现有 `manual-menu-v5.json` 页面/按钮结构不变（除非发现页确需调整并重新冻结）。
- **动作定义变化**：`ActionOutcome::Data` 增加 `next_inputs`、`Refresh` 结构变化会导致编译期错误，逐 handler 修正，不保留旧 `Refresh` 兼容分支。
- **回调切换**：先让渲染器生成 `mi:`，再切换 dispatcher，再删除 `r:`；旧消息按钮若失效统一提示重新打开菜单，不保留旧别名旁路。
- **状态存储**：令牌必须有 TTL/清理，不能以进程内存作为多节点唯一状态；令牌校验失败统一提示失效。
- **范围控制**：不顺手改无关模块、不引入第三方依赖、不做全仓 `cargo fmt`；每阶段用可验证结果推进。

## 8. 下一步

阶段 9.0 从契约类型与 fixture 开始实施；在契约测试稳定前，不先改前端和业务动作。每完成一个阶段，更新 `PROJECT_STATE.md` 与本计划的状态/验证记录。

## 9. 实施结果与验证记录（2026-12-27）

- **契约与 catalog**：新增 `ActionBindingMode`、`VariableDef.pagination`、`EntrypointSpec.aliases`、`Data.next_inputs`、`Refresh { scope, inputs, text }`、`mi:<token>` 交互令牌；移除 `InputSource::PageContext` / `VariableInputBinding::PageContext`。冻结 catalog 为 **53 actions / 26 entrypoints / 19 variables**；人工同构 `MenuDoc` 仍为 **138 页 / 387 按钮**，`MenuDoc::validate(catalog)` 零违约。
- **运行时**：`v5_runtime` 按页面壳 + 多结果区渲染；结果区分页由 `pagination + next_inputs` 驱动，溢出拒绝而非静默截断；静态模板（无逐项绑定）只生成一个按钮并使用 authored 按钮文案；`mi:` 覆盖普通动作按钮、变量模板按钮和结果区续页；`RegionContinuation` 合并当前覆盖 + `next_inputs` 后只重算目标结果区；`Refresh(Body/Region)` 保留页面壳与页面级按钮；`r:` 刷新旁路已删除。
- **真实场景**：发现页“换一批”返回 `Refresh(Region(None))` 并保持页面壳；分类列表 27+ 项走结果区分页；分类关键词动态结果页恢复关键词宫格与“返回发现”；成长开关/`view.refresh` 返回 `Refresh(Body)` 不跳根页；长关键词与筛选参数只进入 `mi:` 服务端载荷。
- **动作与搜索**：53 个动作完成 `Direct / Template / Producer / Internal` 分类；后台动作选择器只列 `Direct`；`assets.asset.open` 增加归属/管理员校验；群设置权限端口缺失拒绝；克隆 Token 输入态迁入 `ActionPrompt` 并删除 `PendingInputs`；搜索统一到 `features/search/service.rs`（私聊输入、`/s /so /search`、`search.query` 模板、预览共用）。
- **命令注册化**：25→26 条入口（新增 Group `/cancel`）；群管 9 条治理命令、`/verify`、`/mygroup`、`/search`（别名 `s/so`）全部在 `commands.rs` 注册；`EntrypointSpec::validate` 拒绝 Channel + Action；`published` 不再阻断路由；`message.rs` 仅保留统一斜杠分发、群搜索门禁与 `/start` 深链/归因例外。
- **后台与清理**：删除 `schema.body_vars.dynamic`、前端 `SYSTEM_VARS`、`VAR_CLASS/VAR_ALIAS`、`phone.js` 硬编码品牌替换、`renderButtonStripOnly`、`showContextMenu`、`CAPABILITY_KEY`；动态变量只读 `catalog.variables`，配置变量只读 `schema.body_vars.config`（用 `brand_field` / `css_class`）；预览按钮带稳定 `button_id / region_key / template_key / row_index / preview_action / preview_inputs`；`MenuPreviewOutcome::Refresh` 返回刷新后页面；`capabilities/` 改名 `result_views/`，状态变更迁回 `features/group/`；`features/group/` 新增 moderation/member 原子动作。
- **自动化验证**：
  - `cargo check --offline --workspace --tests`：通过（第一方 0 warning）；
  - `cargo test --offline --workspace --quiet`：全部套件通过（含新增 `stage9_contract` 4 项、v5 分页/溢出、群管权限与回复目标、`mi:` 令牌等）；
  - 7 个后台 JS 模块 `node --check` 全部通过；
  - Stage 4 编排 Playwright 回归脚本（flows/tree/page-flow/optimizations/sync-matrix/sync-audit/variable-select）在当前 Stage 9 构建上全部 exit 0；`consoleErrors` / `httpErrors` 为空；
  - 新增 Stage 9 预览回归（`scripts/runtime/2026-12-26-stage9/qa-preview-ui.cjs`）：发现页 29 个预览按钮（换一批 + 27 分类 + 返回），点击“换一批”后页面/选中保持且无错，点击分类进入带“返回发现”的动态结果页；后台 API `menu-preview` 的 `discover.random_refresh` 返回 `kind=refresh / scope=region` 且页码内按钮带稳定 `button_id`、`preview_action`。
- **已知边界**：频道命令不发布到 Telegram 命令菜单；频道页面交互令牌使用 `uid=0` 通配但强绑定 `chat_id`；后台浏览器回归使用嵌入式 MemoryStorage 开发实例，产物位于 `scripts/runtime/2026-12-26-stage9/`。
