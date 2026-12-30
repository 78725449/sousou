# 后端分层与能力插件契约（2026-12-24）

> 状态：**设计冻结，第一阶段迁移完成（2026-12-25，§11 验收基线逐条通过；后续优化见迁移清单 §7 末）**。
> 范围：约束 `sousou` 后端的分层职责、依赖方向、能力声明、插件骨架、新功能接入方式和架构校验规则。
> 关系：服从 `docs/architecture-target.md` 的长期总纲；命令/流程/话术契约以 `docs/command-subject-contract.md` 为准（`docs/bot-menu-contract.md`、`docs/body-template-contract.md` 已被它取代，`docs/archive/menu-orchestration-v3.md` 为设计存档）。本文只解决后端如何按能力分层、如何让新功能同级生长。
> 说明：本文中的层名与角色名是架构描述，不作为最终代码标识或文档命名的依据；实现时优先复用项目已有术语。
> **与 `docs/code-quality-standard.md` 的关系（2026-12-27 对齐）**：本文管 **层模型 + 能力插件**（含 `sousou-bot` 的模块级分层）；那份管 **crate 内部的布局与体量**。**层名以那份的「四层模型」为准**（接入 / 编排 / 领域与契约 / 基础设施）；本文的「能力插件层」是 `features/` 这一层的**业务能力切面**，归属「编排之下、领域之上」，不是第五个抽象层。两份文档冲突时：`code-quality-standard.md` > 本文。

## 1. 目标

把当前分散在页面、回调、能力清单、变量表和预览器中的能力实现，收敛成：

```text
接入适配层 → 应用编排层 → 能力插件切面（features/） → 领域与契约层 → 基础设施适配层
```

做到：

1. 每个业务能力是一个同级、可独立演进的插件切片；
2. 页面、按钮、动态变量、动作、命令入口只有一份声明来源；
3. 后台编排器只读能力目录，不理解具体业务；
4. Telegram、后台预览、未来 MiniApp 复用同一能力层，只换接入适配；
5. 新功能默认不改编排核心和接入层；能复用全局交互能力就不新增；
6. 代码边界可检查、可测试、可迁移，不产生新的平行实现。

## 2. 非目标

本轮架构治理**不包含**：

- 拆微服务、部署多节点运行时或引入远程插件加载；
- 动态热加载第三方插件；
- 重写领域搜索、索引、采集、支付、存储算法；
- 改变当前用户面交互和既有受保护基线；
- 为每个插件预加“适用界面”“每插件版本”“任意扩展元数据”等没有真实消费者的字段；
- 按业务功能新增一套全局按钮类型；
- 在页面或回调中继续堆积模块级 `match` 分支。

## 3. 层职责（四层 + 能力插件切面）

> 层名与 `docs/code-quality-standard.md` §2 的四层模型一致。能力插件（`features/`）不是独立抽象层，
> 是**编排之下、领域之上**的业务能力切面：它消费领域契约（`ActionDef` / 变量 / 视图模型），
> 由 `actions` 注册表与 `menu` 编排调用。

| 层 | 负责 | 不负责 |
|---|---|---|
| **接入适配层** | 接收 Telegram 更新、后台 HTTP 请求、MiniApp 请求；把输入转成中性动作调用；把中性视图模型渲染为当前界面的消息、按钮、JSON 或手机预览 | 业务规则、数据查询、菜单编排、能力清单、直接拼 Telegram callback 字符串 |
| **应用编排层** | 命令入口聚合、菜单/页面/回复树解析、动态变量绑定、按钮触发路由、统一动作调度、预览、校验、能力目录聚合 | 具体业务数据、页面文案、模块级业务分支 |
| **能力插件切面**（`features/`，属编排之下 / 领域之上） | 每个业务能力一个同级插件：声明、数据适配、动作、视图适配、预览样例、测试 | 依赖 Telegram/HTTP 类型；直接 import 另一个插件的内部实现；维护第二份全局注册表 |
| **领域与契约层** | 实体、值对象、规则、菜单文档、动态变量描述、按钮能力/模板、动作与绑定契约、中性视图模型 | IO、存储实现、Telegram/HTTP 细节、页面 HTML/键盘拼装 |
| **基础设施适配层** | 存储、索引、搜索算法、采集、支付、配置等端口实现 | 感知菜单、按钮、Telegram、后台页面 |

## 4. 依赖方向

依赖只能从上向下，下层不得反向依赖上层：

```text
接入适配层
   ↓
应用编排层
   ↓
能力插件切面（features/）
   ↓
领域与契约层
   ↑（实现领域端口）
基础设施适配层
```

硬规则：

1. 能力插件不得依赖 Telegram 适配库、HTTP 框架、Bot token/endpoint、callback 字符串或后台 JS。
2. 领域与契约层不得依赖 `sousou-bot`、`sousou-admin`、`sousou-storage` 等具体实现。
3. 基础设施适配层不得 import 菜单、页面、按钮或能力插件。
4. 插件之间平级：不直接调用对方内部模块；跨功能通过动态变量引用、已注册动作、共享领域服务或端口交互。
5. 只有应用编排层可以同时看见能力目录和统一动作契约；接入层只看见应用层接口。
6. 迁移期间若物理上暂不独立 crate，也必须先以目录与依赖规则落实上述边界；稳定后再按需拆 crate。
7. **模块级分层（2026-12-27 新增，针对 `sousou-bot` 内模块；crate 级护栏见 §9）**：
   ```text
   handlers/（接入适配：Telegram 收发、薄路由）
      ↓ 只允许向下
   menu/（编排） ──── actions/（动作注册表，同层）──── features/（能力插件）
      ↓                                                 ↓
   result_views/（视图渲染，PageView 构造）  ← 禁止向上依赖 features/handlers/actions；禁止直读 storage
   ```
   允许的边：`handlers → menu / actions / features / result_views`；`menu → actions / features`；
   `features → actions`（用 `ActionRegistry` / `ActionEnv` / `ActionOutcome` 类型注册自己的动作）；
   `compose → features`（**组合根** `crate::compose::registry()` 一次性装配，唯一装配点）；
   `actions → features` **已移除**（原来 `actions::registry()` 里调 `register_all` 的自注册已搬到 compose）；
   `result_views` 不 import 上面任何一层。未列出的边一律不允许。
   - **守卫**：`actions_never_reference_features`（`actions/` 正文不得出现 `crate::features::`）、
     `every_feature_module_is_registered_in_register_all`（`features/` 下每个能力目录都必须在
     `features::register_all` 登记）、`bot_module_upward_imports_are_whitelisted`（不得 `crate::handlers::`）。
   - `features/*` **不得** `use crate::handlers::*`（不得引用 `BotRuntimeContext`）；需要上下文时用 `crate::context::CapabilityContext`（`&dyn`）。
   - `result_views/*` **不得** 依赖 `features`/`handlers`/`actions`，**不得** 直接调 `ctx.engine().storage.*`（数据由 action 层查好传入，视图只做呈现）。
   - `actions/mod.rs` 的 `ActionEnv.ctx` 必须是 `&dyn CapabilityContext`（不得写具体 `&BotRuntimeContext`）。
   - `handlers/*` 不得绕过 `features/*` 直接写库（`upsert_group_settings`、`record_traffic_events` 等写路径只能在 features 或 features 调用的存储层）。
   - `menu/*` 不得自己实现解析链读 storage：解析唯一实现在 `sousou_core::menu::resolve`，bot 的 `menu/resolver.rs` 只是把 `&dyn StorageRepository` 转交给它（`ctx.engine.storage.as_ref()` 仅作参数透传，不再读/解任何菜单数据）。
   - `BotRuntimeContext` 定义在 `crate::context`（`crates/sousou-bot/src/context.rs`，2026-12-27 A-2 已迁走）；`handlers::BotRuntimeContext` 只是 re-export，**不要在别处复制一份**。
8. **模块级双向依赖**：`handlers↔features`、`handlers↔actions`、`handlers↔menu`、`handlers↔sub_bot` 这 4 组双向依赖是 `Rust` 编译器允许的「隐形环」，任何新代码都不得新增双向边；整改时按 §9 源码级护栏收敛。
9. **共享只读层归属**：`queries.rs`（`hot_keywords`/`discover_categories`/`owner_growth`）、`notify.rs` 的模板目录、`brand.rs`、`token_crypto.rs` 等「bot 与 admin 共用」的纯逻辑应下沉 `sousou-core`（或独立 contract crate），**不得**让 admin 通过 `sousou_bot::*` 反向拿。
10. **admin → bot 的唯一契约面（2026-12-27 方案 B）**：`admin → bot` 的 Cargo 边仍存在（bot 的预览/绑定/推送/投递确实需要 bot 运行时，无法下沉 core），但**全部收敛为 `sousou_bot::admin_api`**——
    - `crates/sousou-bot/src/admin_api.rs` 逐个列出允许 admin 使用的符号（**12 个**：命令目录 `command_catalog`、预览/模拟（含 `PreviewRequest`）、bot 资料推送、子 Bot 绑定、管理模式、广告投递；2026-12-30 删除 5 个无消费者的旧导出：`action_registry` / `feature_catalog` / `preview_action_outcome` / `INPUT_FIELD_PLACEHOLDER` / `validate_page_template`）；
    - admin 侧**只许** `sousou_bot::admin_api::*`，其他任何 `sousou_bot::*` 路径都 fail（守卫：`crates/sousou-core/tests/core_contract/architecture_layers.rs::admin_talks_to_bot_only_through_admin_api` + `admin_api_module_exists_and_exports_expected_symbols`）；
    - 新增/删除符号要同步改 `admin_api.rs` + 该守卫的 `expected` 列表；能下沉 core 的一律先下沉并从这里删掉；
    - 等 `admin_api` 清空后，才能删 `KNOWN_VIOLATIONS` 里的 `("sousou-admin","sousou-bot")` 与 `sousou-admin/Cargo.toml` 的 `sousou-bot` 依赖。
11. **进程级引导 `sousou-bootstrap`（2026-12-27，A-6）**：`sousou-core` 只放纯领域/契约，**不持有 TLS crypto provider、IO、环境注册**。需要进程级副作用的（`ensure_tls_provider`：rustls `ring` provider 安装）统一走 `sousou_bootstrap::ensure_tls_provider()`。
    - `sousou-bootstrap` 是**纯叶节点**（只依赖 `rustls`，不依赖任何 `sousou-*`）；`index`/`crawler`/`payments`/`server`/`agent` 都在 `ALLOWED` 里登记了 `* → sousou-bootstrap`。
    - 禁止再在业务 crate 里写裸 `rustls::crypto::ring::default_provider().install_default()`。
12. **handlers 写库只经 features（2026-12-27，A-4）**：`handlers/*` 不得直接调 `ctx.engine.storage.<write>`。统一走 features 层写入口：
    - `features::group::save_group_settings(storage, gs)`（upsert group settings）
    - `features::search::service::finish_search_task(storage, ...)`（complete search task）
    - `features::search::service::record_event(storage, event)`（record traffic event）
    - `features::search::service::put_query_token(storage, token, query)`
    - `features::system::upsert_user_profile(storage, profile)`（写用户展示资料，2026-12-28 补齐）
    - `features::system::set_document_reactions(storage, doc_id, total)` / `add_document_reactions(storage, doc_id, delta)`（reaction 计数，2026-12-28 补齐）
    - 新增业务写路径时先在 features 层留 pub helper，再让 handler 调它。
    - **守卫**：`architecture_layers::handlers_do_not_write_storage_directly`（2026-12-28 补）——
      扫 `handlers/` 生产代码里 `storage.<写动词>`（`put_`/`upsert_`/`record_`/`save_`/`delete_`/
      `insert_`/`set_`/`update_`/`create_`/`remove_`/`add_`/`incr_`/`complete_`/`finish_`/`replace_` 前缀）；
      读方法不受限（handlers 读库正常）。

## 5. 能力插件统一骨架

能力插件位于 `sousou-bot/src/features/<域>/`（**目录名以 `docs/code-quality-standard.md` §3.6 为准**；
`capabilities/` 是旧称，已不存在的目录不要照着建）。每个能力一个目录，文件角色固定：

```text
features/<域>/
  mod.rs         register(registry) 声明（必需）
  actions.rs     业务动作实现（必需）
  variables.rs   变量声明（可选）
  input.rs       输入态（可选）
```

- 注册入口：`features/mod.rs::register_all()`（集中注册一行一个）；动作统一进 `actions::ActionRegistry`。
- 没有实际内容的分层文件不强行创建；「manifest / data / view / preview / tests」这些切分是**可选的**
  （有内容再拆），不是必需文件。
- 能力声明与动态变量投影一起登记（见 §7 / `docs/code-quality-standard.md` §3.6）。

## 6. 最小能力声明

只保留有真实消费者的字段：

| 内容 | 必填 | 说明 |
|---|---|---|
| 稳定标识 | 是 | 菜单引用、变量引用、动作引用使用 |
| 显示名称 | 是 | 后台/界面展示 |
| 简短说明 | 可选 | 仅用于帮助说明，不参与执行 |
| 入口命令/作用域 | 有命令入口时必填 | 作用域按现有渠道分类（BOT / 频道 / 群组）；统一聚合到命令列与 Telegram 命令菜单 |
| 动态变量 | 有数据展示时必填 | 变量标识、名称、字段及类型、上下文要求、样例数据 |
| 按钮模板 | 有交互时必填 | 引用全局交互能力、字段绑定、默认项模板/布局、状态分支（仅多状态数据需要） |
| 业务动作 | 有执行时必填 | 动作标识、参数 schema、权限、确认、幂等与结果落点 |
| 视图提供者 | 有页面时必填 | 返回中性视图模型，不返回 Telegram 按钮/HTML |
| 预览样例 | 推荐 | 供后台预览与降级场景使用 |

明确暂不引入：

- 适用界面字段：当前由接入适配层决定可用面；只有出现同一能力在多个界面确实需要不同声明时再引入；
- 每插件版本字段：先以统一契约和迁移机制管理；真实不兼容变更出现后再加；
- 任意扩展元数据：每加一个字段必须有实际界面、校验或执行消费者。

## 7. 统一交互能力与绑定

全局交互能力/触发词汇由菜单契约维护，能力插件只能引用，不能自造一套 UI 语义。当前需要覆盖的语义族包括：

- 页面导航、内联变化、返回到祖先页面；
- 执行当前页能力、搜索、先输入再执行；
- 外部链接、复制文本；
- 按钮组与单按钮的同一能力表达。

能力声明只提供：

- 引用哪个统一交互能力；
- 哪些字段绑定到哪些参数（字面量、当前项字段、页面上下文）；
- 数据状态如何映射到允许的动作或禁用；
- 默认布局、项模板与样例。

应用编排层负责把绑定解析成真实参数并统一调度；预览与运行时共用同一解析器，预览标记禁止真实副作用。

## 8. 新功能接入流程

新增功能按以下顺序接入，不允许先改页面或后台 JS：

1. 判断是否能复用已有全局交互能力；能复用就不新增全局能力；
2. 新增/扩展能力插件目录，声明入口命令、动态变量、按钮模板、动作、视图与样例；
3. 注册到唯一能力目录；
4. 通过能力目录让后台自动显示变量、按钮模板与触发选项；
5. 补契约/动作/视图测试与预览样例；
6. 在真实页面切一条纵线验收，删除该能力对应的旧页面/回调硬编码。

只有出现**系统里确实不存在的交互形态**（例如未来的 WebApp 或多步选择），才先扩展全局交互能力契约、校验、执行与测试，再由能力插件引用。

## 9. 架构校验规则

0. **依赖方向护栏（2026-12-27 起，已落地为测试）**：`crates/sousou-core/tests/core_contract/architecture_layers.rs`（G-1）解析 10 个 `Cargo.toml`，断言正式依赖边只能向下（crate 边清单见该文件 `ALLOWED`）。
   - 既有违规边（V1 `admin→bot` 等）登记在 `KNOWN_VIOLATIONS` 白名单，**白名单只减不增**（删一条 = 修完一条，同时断言该边确实消失）。
   - **任何新增的违规依赖边会直接 fail 测试**；`sousou-core` 必须是纯叶节点；`dev-dependencies` 不得用于绕过分层。
   - 改动分层时：先改本文 §4，再同步 `ALLOWED` / `KNOWN_VIOLATIONS`。
   - 当前违规清单与工单映射见 `.alma/audit/sousou-2026-12-26/00-merged-work-orders.md`（G-1 / A-4 等）。

1. **单一目录**：能力、动作、动态变量、按钮模板、命令入口不得在页面函数、接入层、`body_vars.rs`、后台 JS 各自维护第二份清单（现状：`features/mod.rs::register_all()` 集中注册 + `actions::registry()` 是唯一动作注册表；命令入口在 `commands.rs`，动态变量在 `FEATURE_VARIABLE_PROJECTIONS`）。
2. **未知引用拦截**：变量、字段、动作、触发、插件不存在时，保存/发布/运行时均报错。
3. **上下文校验**：动态变量/动作声明上下文要求；缺失时给出明确空态/禁用/提示，不静默失败。
4. **依赖检查**：能力层禁止依赖接入层；基础设施层禁止依赖菜单/能力；适配层禁止出现模块级业务 `switch`。
5. **预览一致性**：预览和真实运行使用同一解析器、同一能力视图；预览不得产生真实业务副作用。
6. **重复检测**：动作/变量/入口标识唯一；相同交互能力不得在不同模块各造一套。
7. **消费者原则**：新增 manifest 字段或全局能力必须有实际用例、测试和验收，不能预测性添加。
8. **状态同步**：能力目录、命令入口、按钮模板变化必须同步更新能力目录 API、菜单 lint 与相关契约文档。

## 10. 迁移与实施约束

- 采用“先契约、再单一目录、再中性视图/动作内核、再纵切一条、再批量迁移”的顺序；
- 具体文件、能力归属和阶段清单见 `docs/archive/capability-migration-inventory-2026-12-24.md`；
- 迁移时保持用户可见行为不变，用黄金对比保护现有输出；
- 每迁一块就删除旧硬编码路径，不保留长期双轨；
- 在能力层稳定前不大改菜单编辑器 UI；UI 改动以能力目录接口为前置。

## 11. 验收基线

架构治理第一阶段验收：

1. 每个目标能力有唯一插件归属、声明和目录；
2. 能力/页面/动作/命令入口只有一份注册来源；
3. 至少一条纵线（热搜或发现）完成“声明→编排→预览→运行→校验”全链路；
4. 能力层不依赖 Telegram/HTTP；接入层不再包含该纵线的业务逻辑；
5. 预览与真实 Bot 输出一致；旧路径删除且测试通过；
6. 新功能接入清单与 CI 架构检查可执行。

本文件为设计契约，不表示上述迁移已完成；完成一项必须同步更新 `PROJECT_STATE.md` 和迁移清单状态。