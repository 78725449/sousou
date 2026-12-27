# 后端能力归属与迁移清单（2026-12-24）

> 状态：**第一阶段迁移完成（2026-12-25，验收基线通过）**；§1–§2 为 2026-12-24 迁移前现状快照（保留作对照），进度、验证与后续优化见 §7。
> 作用：把当前实现按“现状文件/能力 → 目标层 → 能力插件归属 → 迁移顺序”列清，作为 `docs/backend-layering-contract.md` 的落地清单。
> 快照：基于 2026-12-24 `main`（`32df09a`）；文件行数为本次盘点快照，迁移后必须同步更新状态。
> 关系：服从 `docs/architecture-target.md`；菜单交互契约见 `docs/menu-orchestration-v3.md`、`docs/bot-menu-contract.md`、`docs/body-template-contract.md`。

## 0. 结论

当前后端已经有能力模块 trait、菜单文档、动作路由和模块目录，但能力实现仍集中在页面与回调层：

- `sousou-bot/src/pages.rs` 约 2290 行、`render.rs` 663 行、`callbacks.rs` 1186 行、`body_vars.rs` 518 行；
- `capabilities.rs`、`menu/registry.rs`、`menu/modules/*`、`commands.rs`、`handlers/preview.rs` 各自维护能力/页面/命令的一部分映射；
- `menu/modules/*` 目前主要是薄壳，`render_page` 仍转调 `pages.rs`，`handle_action` 多数未真正承载动作；
- `ModuleContext` 含 `BotRuntimeContext`，页面函数直接拼 Telegram 按钮/深链；
- 菜单视图存在 `RenderPlan`、`PageView`、`ButtonSpec`、`RenderButton` 多次转换；
- 预览器与真实 Bot 各自维护路由映射。

目标是把每个能力收进同级插件切片，页面层变薄，编排器和接入层只认契约。

## 1. 现状文件 → 目标层

| 当前路径/范围 | 当前职责 | 目标层 | 处理方向 |
|---|---|---|---|
| `sousou-core/src/menu/*` | 菜单文档、动作引用、规则、样式、lint、RenderPlan 等契约 | 领域与契约层 | 保留并扩展中性视图、动态变量/按钮模板/动作绑定契约；去掉传输/页面细节 |
| `sousou-core/src/{ads,discover,discovery,hot,keyword,keyword_rank,earning,traffic,notify,...}` | 领域模型与部分规则 | 领域与契约层 | 作为共享领域能力保留；能力插件通过领域服务/端口调用，不复制规则 |
| `sousou-bot/src/menu/registry.rs`、`resolver.rs`、`router.rs` | 能力模块注册、菜单解析、动作分发 | 应用编排层 | 保留通用注册/解析/调度；具体模块实现移入能力插件；不再维护第二份业务清单 |
| `sousou-bot/src/menu/modules/*` | 当前 10 个能力模块（ads/assets/clone/demo/discover/earn/help/hot/me/ranking），多数转调 `pages.rs` | 能力插件层 | 升级为真正的能力插件：拥有 manifest、数据适配、动作、视图、预览、测试；不是薄壳 |
| `sousou-bot/src/pages.rs` | 约 2290 行，混合查询、文案、HTML、按钮、页面分支 | 能力插件层 + 视图适配 | 按能力拆入插件 `data/view/actions`；页面渲染返回中性视图模型；不再拼 Telegram 按钮 |
| `sousou-bot/src/render.rs` | 搜索结果页、主体预览卡、分类/筛选/翻页按钮 | 能力插件层（搜索）+ 接入适配 | 拆出搜索能力的数据/视图/动作；按钮由中性控件描述生成，不在此写死 Telegram 结构 |
| `sousou-bot/src/callbacks.rs` | 约 1186 行，大量 `a:`/`g:`/`s:` 回调分发与业务分支 | 接入适配层（薄）+ 能力插件动作 | 只保留“解析回调→中性动作调用”；业务动作移入插件 `actions`；删除模块级大 switch |
| `sousou-bot/src/body_vars.rs` | 约 518 行，动态变量描述、默认文案、模板混在一起 | 能力插件 manifest + 契约/内容层 | 动态变量声明迁入各能力插件；系统变量/静态模板归契约或视图内容，不再维护第二份变量清单 |
| `sousou-bot/src/capabilities.rs` | 约 229 行能力目录（含 surfaces/miniapp 策略等） | 应用编排层（目录聚合） | 与模块注册表合并为唯一能力目录；不再保留平行清单；能力展示信息从插件 manifest 生成 |
| `sousou-bot/src/commands.rs` | 命令注册与能力映射 | 应用编排层（入口聚合） | 命令入口由能力插件 manifest 声明并聚合；Telegram `setMyCommands` 与后台命令列读同一来源 |
| `sousou-bot/src/handlers/preview.rs` | 约 571 行，模拟命令/页面/按钮并维护页面映射 | 应用编排层（预览） | 复用统一菜单/动作解析器，只加预览标记；不再维护第二份命令/页面路由 |
| `sousou-bot/src/page_view.rs`、`menu/surface_bot.rs` | `ButtonSpec`/`PageView` 与 `RenderPlan`/`RenderButton` 多次转换 | 契约（中性视图）+ 接入适配 | 收成一个中性视图模型；Telegram 接入层单独转成按钮、深链、callback；插件层不依赖 Telegram 类型 |
| `sousou-bot/src/handlers/message.rs`、`commands.rs`、`callbacks.rs` | Telegram 输入解析与命令分发 | 接入适配层 | 只做更新解析、身份/权限入口、调用应用层；业务分支迁入插件 |
| `sousou-bot/src/group_modules.rs`、`handlers/flows.rs`、`handlers/ad_order.rs`、`handlers/membership.rs` | 群管/流程/广告订单/成员动作 | 能力插件动作 + 应用服务 | 按群组/频道、广告等能力归属拆分；动作不直接依赖 Telegram 类型 |
| `sousou-bot/src/discover_more.rs` | 发现推荐候选与视图拼装 | 能力插件（发现） | 归入发现插件的数据/视图；与推荐管线契约对齐 |
| `sousou-bot/src/sub_bot.rs`、`managed_bots.rs` | 克隆/托管 Bot 管理 | 能力插件（克隆）+ 领域服务 | 业务规则与 UI/菜单解耦；能力插件只返回中性结果 |
| `sousou-bot/src/notify.rs`、`jobs.rs` | 通知模板、队列、重试、去重 | 应用/基础设施服务 | 保持独立通知层，不强行并入菜单能力插件；由能力动作调用统一通知接口 |
| `sousou-bot/src/ads_delivery.rs` | 广告投递/计费相关 | 广告能力 + 基础设施端口 | 与广告插件/支付服务分层；不把投放规则写进页面渲染 |
| `sousou-admin/src/console/menu.rs`、`admin/js/views/bot_menu.js`、`menu_editor/*` | 菜单 API、后台编辑器、硬编码模块/字段分支 | 接入适配层（Admin） | 由能力目录 API 驱动变量、模板、触发选项、字段；不维护业务清单 |
| `sousou-admin/src/console.rs`、`sousou-server` | 后台 HTTP、服务装配、入口 | 接入/组合根 | 只调用应用层/能力目录；不承载具体业务规则 |
| `sousou-storage`、`sousou-index`、`sousou-algo`、`sousou-crawler`、`sousou-payments` | 存储、索引、算法、采集、支付实现 | 基础设施适配层 | 通过领域端口被能力插件使用；不感知菜单、按钮、Telegram、后台 UI |

## 2. 能力 → 目标插件归属

> 当前 `menu/modules/*` 的十个模块作为种子；以下为目标边界建议，迁移时按真实职责拆分，不复制一份平行实现。

| 目标能力插件 | 当前主要来源/文件 | 迁移优先级 | 备注 |
|---|---|---|---|
| **hot** | `menu/modules/hot.rs`；`pages.rs::render_hot_page`；`commands.rs` 的 `/hotkeys`；热搜时间窗/热词相关 `callbacks`、`body_vars` | P1（纵切样板候选） | 数据来源相对独立、无支付副作用，适合作为第一条全链路样板 |
| **discover** | `menu/modules/discover.rs`；`pages.rs::render_discover_categories/keywords`；`discover_more.rs`；推荐/分类相关 `body_vars`、`callbacks` | P1/P2 | 顶部推荐文本、分类按钮组、分类关键词组需拆为同一插件下不同变量/模板 |
| **ranking** | `menu/modules/ranking.rs`；`pages.rs::render_rank_overview/board`；榜单 tab/筛选/翻页 `callbacks` | P2 | 视图切换控件与榜单数据视图分离；快照/算法归领域/算法层 |
| **search** | `render.rs::render_search_page`、`render_peer_preview_card`；`callbacks.rs` 的 `s:` 分支；`handlers/message.rs` 搜索入口 | P2 | 搜索类型/筛选/翻页为搜索能力视图；结果直链和广告按钮由接入/广告适配处理 |
| **help** | `menu/modules/help.rs`；`pages.rs::render_help_*`；帮助模板 | P1（低风险） | 可先迁移验证纯视图/静态内容型插件骨架 |
| **ads** | `menu/modules/ads.rs`；`pages.rs::render_ads_center`、`render_keyword_*`、`render_ad_order_*`；`callbacks.rs` 广告回调；`handlers/ad_order.rs` | P3（高风险） | 含订单/支付/余额，需权限、确认、幂等与黄金测试；支付基础设施保持下层 |
| **me** | `menu/modules/me.rs`；`pages.rs::render_me_overview/marketing/bills` 等 | P3 | 用户账户/入口类能力；与 earn/growth 的边界在迁移时按真实依赖拆清 |
| **earn** | `menu/modules/earn.rs`；`pages.rs::render_earn_*`、`render_wallet_withdraw`；`callbacks` 奖励/提现分支 | P3 | 奖励领取、邀请、提现（输入后执行）；副作用动作需声明权限/确认/幂等 |
| **growth** | `pages.rs::render_me_growth/report/recall`、自动自荐开关相关动作 | P3 | 指标/召回/自荐等；与 me/earn 共享领域服务，不共享页面实现 |
| **assets** | `menu/modules/assets.rs`；`pages.rs::render_me_assets` | P2/P3 | 群组/频道资产列表与详情；与群管能力共享资产领域服务 |
| **clone** | `menu/modules/clone.rs`；`pages.rs::render_me_clone_bot`；`sub_bot.rs`、`managed_bots.rs` | P3 | 克隆 Bot 能力与用户资产/管理边界明确；不在菜单核心中写特例 |
| **group/channel management** | `group_modules.rs`；`pages.rs::render_group_config_page`；`handlers/message.rs` 群管命令；`callbacks.rs` `g:` 分支 | P3/P4 | 覆盖群组与频道的管理命令/动作；渠道入口在命令声明中按作用域登记 |
| **interpush** | `pages.rs::render_interpush_landing`；流量 token/落地相关服务 | P3 | 落地卡与 CTA 作为独立能力；追踪与投放基础设施保持下层 |
| **system/navigation** | 菜单引擎、根页、命令聚合、动作路由、预览器、系统导航动作 | 应用编排层，不是业务插件 | 全局交互能力/导航/预览/校验在此层；不按业务页面拆分 |
| **notifications** | `notify.rs`、`jobs.rs` 通知模板/队列 | 应用/基础设施服务，不是菜单能力插件 | 被业务动作调用；不并入菜单渲染或页面函数 |
| **demo** | `menu/modules/demo.rs` | 清理候选 | 若仅用于示例/测试，应移出生产能力目录或明确标记测试专用，不混入业务能力清单 |

## 3. 迁移顺序

### 阶段 0：契约冻结（本轮完成）

- 固化 `docs/backend-layering-contract.md`；
- 固化本迁移清单与能力归属；
- 不改业务代码、不改用户面交互。

### 阶段 1：单一能力目录

- 将 `capabilities.rs`、`menu/modules/*`、`commands.rs`、`handlers/preview.rs` 中重复的能力/页面/入口映射收进唯一能力目录；
- 能力插件 manifest 提供入口命令（按 BOT/频道/群组作用域）、动态变量、按钮模板、动作；
- 后台能力目录 API 从该目录生成；禁止前端继续新增硬编码模块清单。

验收：新增/修改一个能力声明只改插件与唯一注册处；命令列表、能力目录、后台选项同步变化。

### 阶段 2：中性上下文、视图与动作内核

- 定义不依赖 Telegram/HTTP 的请求上下文、中性视图模型、按钮控件描述、动作调用与绑定；
- 将 `search_intent_link`、callback 字符串、Telegram 按钮类型从能力层移除，统一放到 Telegram 适配层；
- 预览与运行时共用同一解析/执行器，预览禁止真实副作用。

验收：能力插件目录不出现 `teloxide`、`axum`、Bot token/endpoint、Telegram callback 字符串；预览和真实输出由同一解析链路产生。

### 阶段 3：第一条纵切样板

优先 `hot`（或 `discover`）：

- 插件拥有 manifest、数据适配、视图、动作、预览样例与测试；
- 后台通过能力目录插入变量/创建按钮模板；
- 手机预览与真实 Bot 输出一致；
- 删除 `pages.rs`/`callbacks.rs`/`body_vars.rs` 中该能力的旧实现，不保留双轨。

验收：该能力在 `pages.rs`/`callbacks.rs`/`body_vars.rs` 的硬编码按钮与业务分支清零；黄金对比通过。

### 阶段 4：按能力批次迁移

建议顺序：

1. 低风险：`help`、基础导航/链接；
2. 数据/搜索：`hot`、`discover`、`ranking`、`search`；
3. 用户与资产：`me`、`earn`、`growth`、`assets`；
4. 资金与订单：`ads`（含充值/支付/订单，必须补权限/确认/幂等与黄金测试）；
5. 管理与落地：`group/channel management`、`clone`、`interpush`；
6. 清理 `demo`、重复入口与遗留回调。

每迁一块必须：输出对比、删除旧代码、更新文档/状态板，不长期保留兼容旁路。

### 阶段 5：减薄接入层与后台编辑器

- `handlers/message.rs`、`callbacks.rs`、`commands.rs` 只做输入/回调适配与入口调用；
- `handlers/preview.rs` 复用统一解析器；
- 后台菜单编辑器全部选项由能力目录 API 返回，不再在 JS 内写模块/字段分支；
- `sousou-bot/src/menu/modules` 不再只是 `pages.rs` 的转发壳。

### 阶段 6：清理与治理固化

- 删除已迁走的页面函数、回调分支、旧变量声明和重复清单；
- 增加架构检查：依赖方向、能力/变量/动作/入口唯一性、未知引用拦截、预览一致性；
- 记录治理指标：新增功能改动核心文件数、硬编码按钮数量、重复路由数量；
- 新功能按 `docs/backend-layering-contract.md` 的接入清单执行。

## 4. 验收与不变量

1. **单一来源**：能力、变量、按钮模板、动作、命令入口不出现第二份人工清单。
2. **同级插件**：新增能力是一个同级插件目录，不要求改 `pages.rs` 主体或后台模块清单。
3. **依赖单向**：能力插件不依赖接入层；领域层不依赖基础设施实现；基础设施不感知菜单/UI。
4. **行为保护**：迁移不改变既有用户面交互、受保护视频基线、安全策略、评分与索引开关。
5. **预览一致**：预览/真实运行共用解析与执行链路；副作用在预览中不执行。
6. **最小声明**：manifest 只保留有真实消费者的字段；不预加适用界面、每插件版本、任意元数据。
7. **旧路清零**：每迁一块删除旧路径；不保留长期双轨或隐藏兼容分支。

## 5. 待决策 / 待验证项

这些不作为本轮已定结论，迁移前按真实需要确认：

1. 能力层最终是独立 crate，还是先在 `sousou-bot` 内以严格目录边界实现后再抽取；以编译依赖与维护成本决定。
2. `me`、`earn`、`growth` 的最终插件边界（当前存在共享资产/余额/报告数据，需按真实依赖拆，不按页面名机械拆分）。
3. 频道管理命令与群组管理命令的入口声明如何映射到 BOT / 频道 / 群组作用域；频道能力不能被遗漏。
4. `demo` 是否直接移出生产注册表，仅保留为测试样例。
5. 第一阶段纵切选 `hot` 还是 `discover`；两者都可，以能覆盖“动态变量→按钮模板→动作→预览”为准。
6. 现有预览/golden 测试覆盖是否足够支撑逐块迁移；不足时先补行为快照再迁移。

## 6. 关联文档

- `docs/architecture-target.md`：长期总纲与领域/多节点约束；
- `docs/backend-layering-contract.md`：本清单对应的最小分层契约；
- `docs/menu-orchestration-v3.md`、`docs/bot-menu-contract.md`：菜单编排与按钮契约；
- `docs/body-template-contract.md`：正文变量/动态变量编辑契约；
- `docs/tech-debt.md`：运行类技术债与挂起项。
> 后续方向：能力插件化的三层结构（全局按钮能力 / 功能插件 / 编排器）、动态变量能力声明、6 类按钮与六阶段精进计划、执行顺序审计，见 `docs/capability-plugin-plan-2026-12-25.md`；页面交互定盘见 `docs/menu-orchestration-v4.md`。

## 7. 执行进度（2026-12-25，进行中）

### 已完成 / 已落代码

- **核心契约层**：`sousou-core/src/menu/capability.rs`（最小能力声明：入口、动态变量/字段、按钮模板、参数绑定、布局）；`sousou-core/src/view.rs`（`PageView / ButtonSpec / BodyTemplateMeta` + `ButtonSpec::action_data/action/group_data/group_action` 回调协议编码）。
- **能力插件目录**（`sousou-bot/src/capabilities/`）：
  - `catalog.rs`：能力目录（`CAPABILITIES` / `arg_spec` / `planned_page`）；
  - 插件：`hot`、`help`、`clone`、`discover`、`interpush`、`ranking`、`group`、`growth`、`assets`、`ads`、`me`、`earn`、`search`、`system`，各自拥有 `manifest()`、渲染入口、动作与测试；
  - `dispatch.rs`：`render_page`（只读页面）+ `dispatch_action`（交互动作），真实 Bot 回调与后台预览共用同一映射；
  - `menu::registry::CapabilityModule` 暴露 `manifest()/capabilities()`；`all_manifests()` 聚合声明并进入 `schema_json()` 与后台 `admin_orchestration_schema().manifests`。
- **旧页面层退役**：`pages.rs`、`render.rs`、`telegram_actions.rs` 已删除；搜索页/详情卡/`s:` 解析/点击归因令牌迁入 `capabilities/search.rs`；通用文本辅助（`escape_html`/`clean_title`/`format_count`/`query_token`/`html_escape`/`truncate_chars`）归 `view_support.rs`。
- **命令入口单一来源**：`CapabilityEntrypoint` 扩展 `admin_only/published/order`；39 条斜杠命令迁入各插件 manifest 与 `system.rs`；`commands::all()` 由 `all_manifests()` 聚合排序（静态 `COMMANDS` 已删）；命令顺序稳定测试。
- **动态变量单一来源**：`CapabilityVariable.templates`；47 条 `DYNAMIC_VARS` 迁入各插件 manifest；`body_vars::dynamic_vars()` / `dynamic_vars_for()` 由 manifest 派生（`CONFIG_VARS`/`DYNAMIC_VARS` 常量已删）；无丢失/模板 key/重复校验测试。
- **能力层与 Telegram 上下文解耦**：`context.rs` 的 `CapabilityContext: Send + Sync` trait 由 `BotRuntimeContext` 实现；能力插件、`view_support`、`links`、`queries`、`discover_more` 签名改为 `&dyn CapabilityContext`；能力层不引用 `BotRuntimeContext`/`endpoint`/`teloxide`/`crate::handlers`（仅 `dispatch.rs` 测试除外）；`html_escape`/`truncate_chars` 归 `view_support`，`set/take_recharge_return_order` 归 `queries`。
- **动作内核与交互型回调迁移**：`actions.rs` 的 `ActionRequest`/`ActionOutcome`/`PromptSpec`/`ActionContext`/`RewardCheckPort`；各插件 `action_*`；`callbacks.rs::dispatch_capability_action` 收敛为「系统/菜单入口 + `dispatch_action` + `apply_action_outcome`」；`TgRewardCheck` 实现 `RewardCheckPort`；`group::apply_setting_action` 承载群管设置切换规则（`callbacks.rs::handle_group` 只做管理员校验/持久化/渲染）。
- **回调协议收口**：能力插件不再手写 `a:`/`g:` 前缀，统一经 `ButtonSpec::action_data/action/group_data/group_action`；架构测试禁止插件出现 `format!("a:` / `format!("g:`。`s:` 搜索会话回调整体封闭在 `search` 插件内部（编码 + 解析同文件）。
- **预览一致性校验**：新增 `preview_and_runtime_share_the_same_capability_page_mapping` 测试，对 17 个只读页面能力断言 `capability_preview_page` 与 `dispatch::render_page` 输出（正文+按钮）逐字节一致。
- **冗余清理**：删除 `catalog::by_status/supports` 两个无消费者函数；`escape_html` 复用 `html_escape` 单一实现，删除 `menu/router.rs` 重复的 `escape_html`；`handlers` 侧 `html_escape`/`truncate_chars` 统一从 `view_support` 引入；`menu/modules/{help,ranking,me,earn}` 的可共享页面改走 `dispatch::render_page`，仅保留非目录页面键的本地映射。
- **注册表样例收敛**：`menu/modules/demo.rs` 仅 `#[cfg(test)]` 注册；移除 `render_me_invite`/`render_earn_share`/`render_me_recharge` 未使用的 `back_cb` 参数；`Toast` 去除未使用的 `alert` 字段。

### 验证

- `cargo check --workspace` 通过（无新增 warning）；
- `cargo test -p sousou-bot --lib`：115 通过（含动作内核、群管设置动作、回调协议架构校验、预览一致性测试）；
- `cargo test --workspace`：62 个测试套件全部 ok、0 失败（日志 `scripts/runtime/migrate-callbacks-2026-12-25/workspace-test.log`）；
- 本地服务重启后 `/api/health` 返回 ok。

### 治理指标（2026-12-25 快照）

- 能力插件：`capabilities/*.rs` 17 个文件、约 4413 行；14 个能力插件各自独立 `manifest()`（`demo` 仅测试注册）；
- 命令入口：39 条斜杠命令全部由 manifest 聚合（`commands::all()`），静态命令表已删除；
- 动态变量：47 条全部由 manifest 的 `variables[].templates` 聚合；
- 接入层瘦身：`callbacks.rs` 1186 → 769 行；`pages.rs`（约 2290 行）、`render.rs`（约 706 行）、`telegram_actions.rs` 已删除；
- 手写回调协议：能力插件内 `format!("a:` / `format!("g:` 为 0（由 `ButtonSpec::action*/group_*` 统一编码，架构测试守护）；
- 架构/一致性测试：manifest↔命令注册表、命令↔能力目录、插件依赖与回调协议禁令、动态变量完整性、命令顺序稳定、动作内核、群管设置动作、预览一致性，共 11 个新增测试（`sousou-bot` lib 单测 113 → 115，含既有测试 104 基线）。

### 后续优化（不阻塞本阶段验收，下一阶段按需推进）

- `handlers/ad_order.rs` 广告下单向导 / 充值输入流程是 Telegram 多步会话流程（发提示、读写 `PendingInput`、逐字段校验），仍属接入层流程模块，尚未按动作内核（端口 + `PromptSpec`）进一步收敛；
- 后台编排器已能读取 `manifests`，但前端编辑器尚未用 manifest 的 `button_templates` 生成「从模板创建按钮」选项；
- `capabilities/catalog.rs` 的能力条目（id/title/group/status/surfaces/miniapp）与插件 manifest 的分工：目录=能力 ID 与展示面策略，manifest=插件声明的入口/变量/模板；是否把能力 id 归属下沉到插件待评估（受“不预加适用界面字段”契约约束）；
