# 后端架构框架（代码布局与设计默认做法）

> 状态：**框架（默认做法，不是硬法规矩）**（2026-12-28 转软）。本文给 `sousou` 后端一套默认骨架：
> 每一层大致怎么分、文件通常放哪、怎么命名、怎么拆。**先按它做**；遇到更合适的具体情形可以偏离，讲清理由即可。
> 关系：`architecture-target.md` = 业务目标与里程碑；`backend-layering-contract.md` = crate 级分层与能力插件；**本文 = crate 内部的布局与设计框架**。冲突时以更具体者为准（本文 > layering > target）。
> 生效：新增代码默认按本文落位；既有代码顺手时向本文收敛，不强求一次到位。
> **真正硬的东西只有被守卫测试 / CI 卡住的那几条**（见 §10），其余都是参考。

---

## 1. 总纲

> 这几条是**默认倾向**，帮你做选择时有个方向；不是每条都要照抄。**只有 §10 里写明有守卫/CI 的才是硬约束。**
> 偏离也可以，在提交说明里写一句「为什么这次不按这个来」就够。

1. **一个文件尽量只回答一个问题** —— 说出它「做什么」如果需要「和」，通常就该拆（§5.3 三问过不了就不拆）。
2. **依赖尽量向下** —— 跨层通过端口（trait）；确实做不到时，先看是不是接口设计的问题。
3. **端口先于实现** —— 先想清契约（trait + 领域类型），再写实现。
4. **同层尽量同构** —— 两个后端、两个插件、两个阶段长得像一点，读的人省心。
5. **布局先于命名** —— 先决定「它属于哪一层、哪个域」，再决定文件名。
6. **写了边界就顺手配一个检查** —— 能被测试/CI 卡住的边界才不容易退化；没有则写进 §9 自检。

---

## 2. 四层模型

| 层 | 职责 | 允许做 | 禁止做 |
|---|---|---|---|
| **接入适配层** | 收消息 / 收请求 → 转成中性调用 | 解析、校验、鉴权、参数转换、调下层 | 业务规则、SQL、算法、直接写库 |
| **应用编排层** | 串流程、定顺序、计时、降级 | 调用端口、组合结果、错误分类、fail-open | 具体算法、SQL、拼装页面文案 |
| **领域与契约层** | 模型、规则、端口定义、纯函数 | 类型、trait、纯函数、常量 | 任何 IO、存储、外部库类型 |
| **基础设施适配层** | 实现端口 | IO、SQL、外部库、缓存 | 依赖上层、感知 UI、感知菜单 |

依赖方向：**接入 → 编排 → 领域 ← 基础设施**（基础设施实现领域定义的端口，所以箭头朝上）。

---

## 3. 标准目录布局

### 3.1 通用骨架

```text
crates/<crate>/src/
  lib.rs            # 唯一门面：pub mod 声明 + pub use 导出 + 极少量装配
  <域>.rs           # 单文件域
  <域>/             # 多文件域
    mod.rs          # 域门面：声明 + 导出 + 极少装配
    <角色>.rs       # 实现 / 动作 / 变量 / 输入态
crates/<crate>/tests/
  <crate>_contract.rs        # 唯一测试目标
  <crate>_contract/
    <域>.rs                  # 一个域一个测试文件
```

**模块风格统一为 `foo/mod.rs`**（唯一风格，不再使用 2018 的 `foo.rs + foo/`）：
- 多文件域用 `<域>/mod.rs` 做门面；`<域>.rs` 只用于**单文件域**（没有同名目录）。
- 不允许 `<域>.rs` 与 `<域>/` 并存（会产生「`mod` 声明写在哪」的歧义）。
  **本条只约束 `src/` 下的域模块**：`tests/` 的 `<crate>_contract.rs` + `<crate>_contract/` 并存是 §3.8 规定的唯一测试目标形态，不是违规。

**测试布局的既有豁免**见 §3.8（本节不重复）。

### 3.2 领域与契约层：`sousou-core`

```text
sousou-core/src/
  lib.rs            # 模块声明 + 导出
  models.rs         # 数据模型（derive 为主的纯数据 + 少量模型自身的纯方法：格式化/判定）
  error.rs          # 错误枚举 + Result 别名
  config.rs         # 配置结构与加载
  traits/           # 全部端口 trait：按域分文件
    mod.rs          # 组合 trait（StorageRepository）+ 共用类型
    storage/
      mod.rs        # 域 trait 的分节聚合
      ads.rs / peers.rs / wallet.rs / ...
  <域>.rs           # 一个领域一个文件：ads / earning / traffic / annotation / ...
  <域>/             # 领域内多文件时用目录
    mod.rs
    ...
```

约束：
- **不依赖任何 workspace crate**（纯叶子）。
- **不出现 IO**：不 `use std::fs` / `reqwest` / `sqlx` / `tokio::net`。
- 模型是纯数据；规则是纯函数（输入 → 输出，不读环境）。
  **例外**：读取环境变量只允许用于「取配置默认值」的 tunable 函数（如 `search_cursor::search_cursor_ttl_secs`、
  `resilience` / `node_roles` 的开关），且必须 `env::var(...).ok()…unwrap_or(默认值)` 兜底、
  不得把 env 读值嵌进业务判定里。业务规则函数一律纯函数。
- 端口 trait 只引用 core 自己的类型，不出现任何实现层的类型。
- 一个领域一个文件；文件内按 §5.2 的顺序排。

### 3.3 域型：`sousou-storage`（端口实现按域切）

> 下图为**目标布局**（规定应此形态，不是现状描述）。storage 已按此拆分（`pg/*.rs` + `memory/*.rs`，21 域）——
> 本文不记录现状。**同构豁免**（后端独有，不算违例）：`pg/migrations.rs`（迁移 SQL 注册表，只 PG 有）、`memory/seed.rs`（demo 播种，只 memory 有）。

```text
sousou-storage/src/
  lib.rs            # connect_or_fallback（装配）
  pg/
    mod.rs          # connect + 行映射 helper（跨域复用的 row_to_*）
    ads/            # 广告域 = 三个 trait 一个业务域 → 目录（§3.1「多文件域用 <域>/mod.rs」）
      mod.rs        # 声明 slots/orders/fulfill
      slots.rs      # AdsSlotsStore（广告位 / 活动 / 曝光）
      orders.rs     # AdsOrdersStore（订单状态机）
      fulfill.rs    # AdsFulfillStore（投放 / 分成）
    wallet.rs       # 钱包域（wallet / payments / earning 各一个 trait 一个文件）
    payments.rs
    earning.rs
    peers.rs        # 主体域（peers / moderation / admission）
    moderation.rs
    admission.rs
    catalog.rs      # 文档 / 共享 catalog（annotations 另成文件）
    annotations.rs
    ops.rs          # 适配器健康 / 发布锁 / 检查点 / 限流域
    menu.rs         # 菜单 / 品牌域（与 bots.rs / hot.rs / settings.rs / tasks.rs / traffic.rs 等并列）
    ...
  memory/
    mod.rs
    ads/            # 与 pg/ 同名、同序、同构
      mod.rs
      slots.rs
      orders.rs
      fulfill.rs
    wallet.rs
    ...
```

**一个 trait 一个文件；同名同序三处对齐**（**规则**）：

- 一 `StorageRepository` 域子 trait = 一个文件（`AdsSlotsStore` → `slots.rs` / `AdsOrdersStore` → `orders.rs` …）。
  **不要**把多个 trait 塞回一个 `ads.rs`。
- 一个业务域有**多个** trait 时（如广告域 3 个：slots / orders / fulfill），收进 `<域>/` 子目录
  （`<域>/mod.rs` 声明 + `<角色>.rs`），文件名**不带**域前缀（§5.4「名字不复述父路径」：
  父目录已给 `ads`，写 `slots.rs` 而不是 `ads_slots.rs`）。
- 一个业务域只有**一个** trait 时就是平铺的 `<域>.rs`（`wallet.rs` / `payments.rs` / `earning.rs` …）。
- 三处同名同构同序：`core/traits/storage/<域>[/<角色>].rs` ↔ `pg/<域>[/<角色>].rs` ↔ `memory/<域>[/<角色>].rs`。
- 加一个 trait = 这三处各加一份（多 trait 时进 `<域>/`），外加契约测试 `tests/storage_contract/<域>.rs`。

约束：
- **一个 trait 一个文件**（多 trait 的业务域收进 `<域>/` 子目录）；`pg/` 与 `memory/` 的文件集合完全同构（同名、同序）。
  后端独有的基础设施件不进同构要求（目前：`pg/migrations.rs`、`memory/seed.rs`，见本节图头豁免）。
- 端口 trait 在 `core/traits/` 里按域分文件（`traits/storage/<域>.rs` 或 `traits/storage/<域>/<角色>.rs`）；
  两个实现按**同样的域顺序**排列。
- 行映射（row → model）：**只在本域用**的写在该域文件里（`pg/<域>.rs`）；**跨域共用**的放上一层
  （`pg/mod.rs`）。不要为行映射另开文件（如 `rows.rs` / `*_shared.rs`）。
- 只有本文件用的 helper 写 `fn`；同域跨文件用 `pub(super)`；不允许 `pub(crate)` 泄漏。
- 实现里不得出现「只有这个后端才有的公开类型」。
- **纯声明文件不因「只有声明」被拆**：`core/traits/mod.rs` 这类「只有类型 / trait 声明、没有逻辑」的文件，拆它等于把接口打碎——它会自然很长但那是它该有的样子，不是问题（判断标准见 §5.3：先问概念，不问行数）。

### 3.4 端口型：`sousou-index`（端口与实现分离）

```text
sousou-index/src/
  lib.rs
  ports.rs          # 端口 trait：LexicalIndex / VectorIndex / IndexStatsPort
  lexical.rs        # TantivyLexicalIndex
  sharded.rs        # ShardedLexicalIndex
  vector.rs         # HybridVectorStore
  remote_leaf.rs    # HttpRemoteLeafClient
  remote_indexer.rs # HttpRemoteLexicalIndex
  engine.rs         # 编排：SearchEngine
  gate.rs           # 值门禁
  doc_processor.rs  # DocProcessor 端口 + RuleDocProcessor
  analyzer.rs / embedder.rs / catalog.rs
```

约束：
- `ports.rs` 里**只有 trait**，不写实现。
- 每个 `impl Trait for X` 写在**实现自己的文件**里，不集中到 `mod.rs`。
- `engine.rs` 只做编排（取数 → 调端口 → 组装返回），不写算法、不写 SQL。
- 新增实现 = 新增一个文件（`impl Trait for X` 写在实现自己的文件里）+ `lib.rs` 声明 + `engine.rs` 的
  构造处（选哪一种实现）加一行。**不要**把实现体写进 `engine.rs`——它只编排，不写算法。

### 3.5 阶段型：`sousou-algo`（流水线按阶段切）

> 下图为**目标布局**（规定应此形态）；2026-12-28 已落地（`pipeline/` 目录：`mod.rs` 编排 + 6 个阶段文件 + `effects.rs` 副作用）。
> 新增代码继续按本图落位。

```text
sousou-algo/src/
  lib.rs
  pipeline/
    mod.rs          # HomeMixerPipeline：七阶段顺序 + 计时 + fail-open
    coordinator.rs  # 阶段 2 多路召回（SearchCoordinator / LeafSearcher / PinnedSearchCoordinator）
    feature.rs      # 阶段 3 特征水合
    filter.rs       # 阶段 4 可见性过滤
    scoring.rs      # 阶段 5 白盒排序
    slot.rs         # 阶段 6 配额与分页
    effects.rs      # 阶段 7 副作用（SideEffectSink）
  <算法域>.rs       # ads / quality / tgcred / rankings / vertical ...
```

约束：
- **一个阶段一个文件**，阶段策略是独立 struct，可单独测试（阶段 1「查询水合」`QueryHydrator` 在
  `sousou-algo/src/query.rs`，与其它算法域文件同级，不属 `pipeline/`）。
- `mod.rs` 只写「阶段顺序 + 计时 + 降级」，**不写阶段内部逻辑**。
- 新增阶段 = 新增文件 + `mod.rs` 里加一行顺序。
- 阶段之间只通过 `mod.rs` 传递数据，不互相直接调用。

### 3.6 插件型：`sousou-bot`

```text
sousou-bot/src/
  features/             # 能力插件切面（同级插件）
    mod.rs              # register_all() + catalog()
    <domain>/
      mod.rs            # register(registry) 声明
      actions.rs        # 动作实现
      input.rs          # 输入态（可选）
  handlers/             # 接入适配层：Telegram 收发、薄路由（mod.rs + 子模块）
    mod.rs
    message.rs / commands.rs / inline.rs / membership.rs / orchestrator.rs / preview.rs / ...
  result_views/         # 视图层：只渲染，不读 storage
    mod.rs
  actions/              # 动作调度（ActionRegistry）
    mod.rs
  commands/             # 命令注册表（唯一一张表：命令 → 流程 → 默认话术）
    registry.rs         # commands() / flows() / copies() / engine()
    <command>/          # 一条命令 = 一个目录（command() + flow() + copy()）
  flows/                # 通用流程引擎（不含任何具体命令）
    engine.rs           # FlowEngine：命令 → flow → outcome
    runner.rs           # 多步推进（run_first / advance_after_input / call_port）
  entry/                # 开始触发：start_flow 展开 / 读写
    start_flow.rs
  session/              # 会话存取（FlowSessionStore，TTL 600s）
    mod.rs
  ports/                # 窄端口 trait（ActionPort / PortCtx / PortResult / PortRegistry）
    mod.rs
  render/               # 唯一碰 Telegram 消息/键盘的地方
    mod.rs
```

> **注**：旧的 `menu/`（MenuDoc 页面树 + 页面运行时）已按 `command-subject-contract.md` §11
> 步骤 6–9 删除（2026-12-29/30）：屏幕由命令的 flow 现场生成，菜单行只留品牌三字段。

约束（**能力插件的四条契约**）：
- **① 声明**：一个能力 = `features/<域>/` 一个目录，实现同一个 `Capability` 形态
  （`register(registry)`）；动作都在这一个目录声明。
  新增能力 = 建目录 + 在 `features::register_all` 加一行（**守卫** `every_feature_module_is_registered_in_register_all`）。
- **② 窄端口**：能力只依赖自己需要的端口（`core` 里声明的 trait 或注入的端口参数），
  **不得**拿整个 `SearchEngine`。取数据走 `ctx.storage()`（= `&dyn StorageRepository` 端口）。
  `CapabilityContext::engine()` 只留给编排/接入层；能力层**新增**对它的调用即 fail
  （守卫 `features_do_not_reach_through_engine`，白名单 `ENGINE_IN_FEATURES_WHITELIST` 只减不增）。
- **②b 声明式入口**：命令表在 `commands/registry.rs`（flow 注册表），`CAPABILITIES` 表只用 `Capability { id, register }`
  ——变量投影 / `entrypoints()` 两段已退役（2026-12-30，`VariableDef` / `ActionBindingMode` 一并删）。
- **③ 单向装配**：装配在**组合根** `crate::compose`（`registry()` / `build_registry()`）一次做完；
  插件**不反调**注册表。`actions/` 不得引用 `crate::features::`（**守卫** `actions_never_reference_features`）。
- 结果返回**中性模型**（`PageView` / `Data` / `Text` / `Notice` / …）→ 投递与排版在 `handlers/`；
  不要让能力层生产 Telegram 专属形状（守卫 `features_do_not_produce_telegram_shaped_outcomes`）。
- `register()` 只注册，不写业务；`features/mod.rs::register_all()` 集中注册一行一个。
- `features/` 不得 `use crate::handlers::*`（用 `crate::context::CapabilityContext`）。
- `result_views/` 不得依赖 `features` / `handlers` / `actions`，不得直接读 storage。
- `handlers/` 不得绕过 `features/` 直接写库。
- `handlers/` / `commands/` / `flows/` / `actions/` / `features/` / `result_views/` **都是 `mod.rs` 门面**。

### 3.7 接入层：`sousou-admin`

> 下图为**目标布局**（规定应此形态）；2026-12-28 已落地（`routes/` 8 个文件，`lib.rs` 只剩 227 行装配）。
> 新增的非 console 路由继续按本图落位进 `routes/`。

```text
sousou-admin/src/
  lib.rs            # 只装配：build_admin_router + 启动
  routes/           # 非 console 的路由
    mod.rs
    payments.rs
    dashboard.rs
    index.rs
    webapp.rs
    traffic.rs
    observability.rs
    crawler.rs
  console/          # 后台用例（一个用例一个文件）
    mod.rs          # console_routes + 共享 helper
    ads.rs / peers.rs / users.rs / finance.rs / ...
  admin/            # 前端静态资源（admin.js + js/）
  feed.js
```

约束：
- 路由文件只做「解析请求 → 调下层 → 返回」，业务在 `console/` 或更下层。
- 一个用例一个文件，文件内只有该用例的 handler。
- `lib.rs` 只做装配，不放业务 handler。

### 3.8 测试布局

```text
crates/<crate>/tests/
  <crate>_contract.rs          # 唯一测试目标（编译期合并，避免重复链接）
  <crate>_contract/
    <域>.rs                    # 一个域一个测试文件
```

约束：
- 每个 crate **只有一个测试目标**；新增测试加到 `<crate>_contract/<域>.rs`，并在 `<crate>_contract.rs` 里 `#[path] mod`。
- 一个域一个测试文件，文件名与域同名。
- 双后端（或多实现）用同一套断言 + `backends()` 工厂，不复制断言。
- 单测写在被测文件底部的 `#[cfg(test)] mod tests`；跨模块/跨后端放 `tests/`。

**豁免（既有形态，不要求整改；新增测试仍按上面的规则落位）**：

| 豁免 | 说明 |
|---|---|
| `sousou-storage` 有 **2 个**测试目标 | `storage_contract`（双后端契约）+ `pg_contract_env`（PG-only 门禁）；两目标各有明确用途，属设计如此 |
| `sousou-algo` 现行目标名是 `golden_video.rs` | 既有单文件目标；新增测试补进 `algo_contract/`（与 `golden_video.rs` 并存或在建目标时一并收编）|
| `sousou-admin` / `sousou-bootstrap` / `sousou-agent` 无 `tests/` | 测试内联在 `src/**` 的 `#[cfg(test)] mod tests`；跨模块/跨后端断言再加 `tests/<crate>_contract/` |
| `sousou-bot` 已有 `tests/sousou_bot_contract.rs` + `sousou_bot_contract/` | 2026-12-30 起按标准形态建（命令 flow / 输入守卫 / 菜单编排契约）；单测仍内联在 `src/**` |

---

## 4. 依赖与导入规则

**同 crate 内（严格向下）**：

```text
handlers / routes / console     （接入）
        ↓
menu / engine                   （编排）
        ↓
features / actions / domain     （能力插件 + 动作注册表 / 领域）
        ↓
core 的类型与端口                （契约）
        ↑
infra 实现（storage / index / algo / crawler / payments）
```

| 规则 | 说明 |
|---|---|
| 只能向下 import | 下层不得 import 上层 |
| `features` → `actions` 单向（**不再有同层双向边**） | `features/*` 用 `actions::{ActionRegistry, ActionEnv, ActionInput, ActionOutcome}` 类型注册自己的动作；装配在组合根 `crate::compose`（`compose → features`）。`actions/` 不得回引 `crate::features::`（守卫 `actions_never_reference_features`）。新增能力不要再引入别的同层双向边 |
| 跨层只能走端口 | 编排调 trait，不调具体实现类型 |
| 领域层零依赖 | `core` 不 import 任何 workspace crate |
| 跨 crate 只走 `pub use` | **新增**跨 crate 引用走 `lib.rs` 的 `pub use`，不直接摸 `pub mod` 内部；既有 `pub mod` 深路径不做存量追溯（存量收敛属可选重构） |
| 同层平级不互调 | `features/a` 不 import `features/b` 的内部模块（守卫 `features_do_not_import_sibling_features`，白名单 `FEATURE_SIBLING_IMPORTS_WHITELIST`，只减不增） |
| 视图层只依赖领域类型 | `result_views` 只接收已查好的数据 |

`sousou-bot` 的**模块级**依赖图（`handlers/` / `menu/` / `features/` / `actions/` / `result_views/` 五者之间的具体箭头与禁令）见 `docs/backend-layering-contract.md` §4.7——那份是本文 §4 的细化，不冲突。

---

## 5. 文件内部的设计规则

### 5.1 文件头

每个文件第一行是 `//!` 模块说明：**一句话说清这个文件负责什么**。有对应契约文档的注明 `docs/<契约>.md`。

守卫：`architecture_layers::every_source_file_starts_with_module_comment`（白名单 `MISSING_MODULE_HEADER`，只减不增）。

### 5.2 文件内顺序（默认顺序）

```text
1. //! 模块说明
2. use          （std → 外部 crate → 本 crate）
3. const / static
4. type / struct / enum
5. trait / impl（主类型）
6. 私有 helper
7. #[cfg(test)] mod tests
```

### 5.3 拆分（按概念，不按行数）

**拆分依据只有一个**：文件里出现 **≥2 个可独立命名的概念**（域 / 阶段 / 策略）——按概念拆，一概念一文件。

**没有行数阈值**：文件多长不是拆分理由。行数不参与判断，判断只问「这里有几个概念」。

**拆分前三问**（任一问过不了 → 不拆）：

| # | 问 | 过不了的样子 |
|---|---|---|
| 1 | 这块**有名字**吗？ | 只能用「其余 / 共享 / 公共 / 通用 / 工具」这类相对词叫它 → 不是概念 |
| 2 | 这块**自含**吗？ | 引用它要先读原文件；类型在 A 文件、行为在 B 文件；测试放不进同一文件 |
| 3 | 拆完**能独立成立**吗？ | 要连读原文件才懂；不能单独测试 / 替换；唯一收益是「行数变短」 |

**不拆的情形**：

- 单一职责的大文件；
- 只被父文件使用的零散私有细节（没有独立名字 / 边界的 helper、内部类型）；
- 只能用相对词命名的块（「其余」「共享」「公共」「通用」）；
- 拆出来唯一收益是行数变少的块。

**拆过头的信号**（出现即拆错了）：一个概念要连读两三个文件才懂；`pub(super)` 在兄弟文件之间飞来飞去；
单文件只剩一两个类型。

**拆分触发条件**（任一条成立，通常就该拆；除 T2 / T4 有守卫外，其余是判断参考）：

| # | 触发 | 拆法 |
|---|---|---|
| T1 | 文件里出现 **≥2 个可独立命名的概念**（阶段 / 域 / 策略） | 一概念一文件 |
| T2 | `#[cfg(test)] mod` **不在文件最后**（后面还有生产代码） | 把测试块挪到文件末尾；挪不动就按域拆 |
| T3 | 函数里出现 **≥2 个顺序阶段**（每段能用一句话命名） | 拆阶段函数（多阶段流水） |
| T4 | 参数多到需要位置参数列表（读调用点要数第几个） | 引入 `XxxRequest` struct（**不是** `#[allow]`） |
| T5 | trait 混了多个域的职责 | 先按域拆**文件**，再评估是否拆 trait |
| T6 | 同一段逻辑在 **≥2 个文件**重复出现 | 抽到共享域 / 端口 |

**拆分验收判据**（拆完自检，四条都成立通常算拆对；这是自检尺，不是法律条文）：

1. **每块都能用一句话说清「我负责什么」**——`//!` 第一行必须写得出；写不出（或只能写「其余部分」）= 拆错了。
2. **不是按行号 / 按函数个数均分**——边界必须落在概念边界上。
3. **块之间依赖单向**——不互相调用成环；共用 helper 放上一层（`mod.rs`）或抽成独立文件。
4. **拆出来的块必须是完整概念**——有名字、自含、能独立成立（即过「拆分前三问」）；不满足 = 拆过头，并回去。

**怎么验**：有守卫 / CI 的（T2、T4）是硬约束；其余写进 §9 自检，是评审参考。

| 触发 | 检查落点 |
|---|---|
| T2 | `architecture_layers::test_module_is_last_in_file`（白名单 `KNOWN_TEST_MODULE_IN_MIDDLE`，只减不增） |
| T4 | `architecture_layers::too_many_arguments_allows_do_not_grow`（数 `#[allow(clippy::too_many_arguments)]` 出现次数；白名单 `TOO_MANY_ARGS_ALLOW_WHITELIST`，只减不增）+ CI `workspace` job 的单 lint 步骤 `cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::too_many_arguments`（管**裸写**的超参函数——只数 `#[allow]` 的守卫看不见它） |
| T1 | 人工：§9 自检第 3 条（这个文件里有几个概念？） |
| T3 | 人工：§9 自检第 7 条（拆出来的阶段能各用一句话命名吗？） |
| T5 | 人工：§9 自检第 4 条（trait 是否混了多个域？两个实现是否同构？） |
| T6 | 人工：§9 自检第 5 条（同一段逻辑是否已在别处写过？） |
| 拆分验收判据 1–4 | 人工：§9 自检第 7 条（四块验收判据），§6 决策树与本节同一条判据 |

### 5.4 命名

| 对象 | 规则 | 例子 |
|---|---|---|
| 端口 trait | 名词 | `StorageRepository` / `LexicalIndex` / `FetchAdapter` |
| 实现 | `<技术/变体><端口>` | `TantivyLexicalIndex` / `MemoryStorage` / `WebMirrorFetchAdapter` |
| 编排 | `<域>Engine` / `<域>Pipeline` | `SearchEngine` / `HomeMixerPipeline` |
| 纯函数 | 动词短语 | `normalize_keyword` / `evaluate_video_quality` |
| 域文件 | 小写单数 | `ads.rs` / `wallet.rs` / `peers.rs` |
| 文件 / 目录名 | **不复述父路径**——父目录已给的，名字里不再说 | `<域>/<角色>.rs`（不写 `<域>/<域>_<角色>.rs`） |
| 测试 | `<行为>_<条件>` | `payment_orders_settle_idempotently_and_expire` |
| 带版本的**数据**（schema/协议/索引映射） | 版本号只能在**数据值**里 | `schema_version: 5`、`v5p:` 回调前缀、`LEXICAL_MAPPING_VERSION = 5` |
| 代码标识（文件 / 函数 / 类型 / 类型别名 / 测试名） | **不带版本号** | 写 `AnalyzerProfileSpec::jieba()` 不写 `jieba_v1()`；写 `JiebaAnalyzer` 不写 `JiebaV1Analyzer` |

**「版本号不许进代码名」**（2026-12-28 定）：`v3_runtime` / `lexical_v5` / `MenuDocV5` 这类名字是历史包袱——
版本在数据里（`schema_version` / 回调协议前缀 / profile 字符串 id），代码名应描述「它是什么」（`AnalyzerProfileSpec::jieba()`）。
**例外**：与协议/数据字面量绑定的名字（回调前缀 `v5p:`、`Uuid::new_v5`、fixture 文件名）保持原样。
新增代码不得再起带版本号的名字；既有的一律收敛改掉（改时同步 docs 引用）。

**「文件名不复述父路径」**：名字只写比父上下文**多出来的那部分**。

- 文件：`<域>/<角色>.rs`，不是 `<域>/<域>_<角色>.rs`。
- 判据（**可机械检查**）：把 `<dir>` 与 `<file>` 各按 `_` 分词，**有交集词段** → 违规
  （`mtproto_pool/mtproto_leases.rs` 重复 `mtproto`；`web_mirror/web_mirror_parse.rs` 重复 `web`+`mirror`——两个 2026-12-28 已改名成 `leases.rs` / `parse.rs`，这里保留旧名只因它们是最好的反例）。
  守卫：`architecture_layers::module_file_names_do_not_repeat_the_directory`（白名单 `NAME_REPEATS_DIR_WHITELIST`，只减不增）。
- **标识符不以模块名做前缀作为硬规则**（2026-12-28 定）：模块路径本身就是命名空间，调用处写
  `preview::rows()` 已经说清了「谁家的 rows」；`fn` / 类型 / 常量叫什么由它自己表达的东西决定。
  带模块名前缀（如 `preview_rows`）**不算违规**，也不必为了去掉前缀去改既有名字。
  跨模块公开导出的 API 允许带域前缀（如 `admin_list_*` 路由）。

### 5.5 端口 trait 的写法

```rust
pub trait XxxRepository: Send + Sync {
    // --- 广告 ---
    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>>;
    async fn create_ad_order(&self, draft: &AdOrderDraft) -> Result<AdOrder>;
    // --- 钱包 ---
    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount>;
    ...
}
```

- 按域分节 `// --- <域> ---`。
- 分节顺序 = 每个实现的分节顺序 = 契约测试的文件顺序。
- 签名只用领域类型；不出现 `sqlx::Row` / `tantivy::Document` 等实现类型。
- 一个方法至少一条契约测试。
- 新增方法必须同时改：trait + 每个实现 + 契约测试（缺一不可）。

---

## 6. 新代码落位决策

```text
我要加一个东西：
│
├─ 是「定义契约」还是「实现契约」？
│   ├─ 契约（trait / 类型 / 纯函数）→ 领域层（core）
│   └─ 实现（SQL / 索引 / 外部 IO）→ 基础设施层（storage / index / ...）
│
├─ 是「串流程」还是「算结果」？
│   ├─ 串流程 → 编排（engine.rs / pipeline/mod.rs / menu）
│   └─ 算结果 → 阶段文件 / 域文件
│
├─ 是「入口」还是「能力」？
│   ├─ 入口（消息 / 请求）→ 接入层（handlers / routes / console）
│   └─ 能力（可复用的业务动作）→ 插件目录（features/<domain>/）
│
├─ 属于哪个域？→ 放进同名域目录（<域>.rs 或 <域>/）
│
└─ 里面有没有 **≥2 个可独立命名的概念**？（§5.3 拆分前三问）
    ├─ 有 → 按概念拆成两个文件，再写（每块都要能一句话说清职责）
    └─ 没有（单一职责）→ 留在一个文件里，不拆
```

---

## 7. 反模式（常见绕路）

| 反模式 | 正解 |
|---|---|
| 一个文件装多个阶段 / 多个域 | 按阶段 / 按域拆文件 |
| 端口 trait 与实现混在一个文件 | 端口进 `ports.rs` / `traits/`，实现各自成文件 |
| 编排里写算法或 SQL | 算法进阶段文件，SQL 进适配层 |
| 视图层读 storage | 数据由 action 层查好传入 |
| 视图层写 storage（写 helper 放错层） | 写方法收进 `features` 写入口（`backend-layering-contract.md` §4.7 A-4） |
| 同一安全规则两份声明（词表/`SafetySentinel`） | 唯一实现 `sousou_core::safety`，其它 crate 只 `use` |
| `features/` 直接 `use crate::handlers::*` | 用 `crate::context::CapabilityContext` |
| 用 `#[allow]` 掩盖结构问题 | 结构性问题用结构解法（request struct / 拆文件） |
| 两个后端不同构（同域不同名 / 不同序） | 同名、同序、同构 |
| 新增端口方法不补契约测试 | 加方法就加断言 |
| 新建 `tests/xxx.rs` | 加到 `<crate>_contract/<域>.rs` |
| 在 `core` 里写 IO | IO 放适配层，core 只留契约 |
| 同一个概念两份声明 | 唯一实现；旧实现直接删，不留平行路径 |
| **为凑行数而拆**（按行号切 / 按函数个数均分 / 拆出一块「其余部分」） | 按概念拆（§5.3 T1）；行数不参与判断 |
| 拆出只有一个函数的空壳文件 | 拆过头了，并回去 |
| 拆出「其余 / 共享 / 公共」文件 | 不拆，并回原文件（§5.3 三问） |
| 名字重复上下文（`mtproto_pool/mtproto_roles.rs`） | 不复述：`mtproto_pool/roles.rs`（§5.4；2026-12-28 已改） |

---

## 8. 变更流程

| 变更 | 顺序 |
|---|---|
| 新增端口 | 改 trait → 改所有实现 → 补契约测试 → 改文档 |
| 新增端口方法 | 同上（4 处：trait / 每个实现 / 契约测试 / 调用方） |
| 新增适配器实现 | 新文件 + `lib.rs` 声明 + 在工厂/注册表登记 |
| 新增能力 | `features/<domain>/` 建目录 → `CAPABILITIES` 加一行（`register`）|
| 新增流水线阶段 | `pipeline/` 加文件 → `mod.rs` 加一行顺序 |
| 新增数据域 | `pg/` 与 `memory/` 各加同名文件 → 契约测试加同名文件 |
| 调整布局 | **先改本文，再改代码** |

---

## 9. 提交前自检

1. 这个文件属于哪一层？（接入 / 编排 / 领域 / 适配）
2. 属于哪个域？文件名与域一致吗？
3. 这个文件里有几个概念？（≥2 个 → 按 §5.3 拆；只有一个概念 → 不拆，多长都不拆）
4. 新加的端口方法：两个实现都写了吗？契约测试加了吗？**顺序一致吗？**（§5.3 T5：trait 混了多域吗？）
5. 新加的边界有测试吗？**同一段逻辑是不是别处已经写过了？**（§5.3 T6）
6. 有没有用 `#[allow]` 代替结构解法？（§5.3 T4，自动守卫 `too_many_arguments_allows_do_not_grow`）
7. 如果这次拆了文件：四块验收判据（§5.3）都过了吗？每块的 `//!` 能一句话说清职责吗？**拆出的阶段能各用一句话命名吗？**（§5.3 T3）
8. `cargo check --workspace --all-targets` 与 `cargo test --workspace` 绿吗？（CI `workspace` job 也跑这两条）

---

## 10. 维护

> **这份文是什么**：一套**默认骨架 / 参考框架**——告诉人和代理「通常会这么做」。
> 它**不是法规**，不拿来判别人的错。**唯一算硬约束的，是下面这张表里被守卫 / CI 卡住的条目**；
> 表里没有的，都是参考：偏离可以，写一句理由即可。

**硬约束（有守卫 / CI 兜底，违反了会红灯）**

| 约束 | 守卫 / CI |
|---|---|
| crate 依赖只能向下（含禁边、叶 crate） | `core_contract/architecture_layers.rs`（`dependency_edges_are_layered_downward_only` 等） |
| `sousou-bot` 不向上 import `handlers` | `bot_module_upward_imports_are_whitelisted` + `result_views_never_imports_upward` |
| `admin` 只经 `sousou_bot::admin_api` 调 bot | `admin_talks_to_bot_only_through_admin_api` |
| 每个迁移文件都被注册并 `include_str!` | `every_migration_file_is_registered_and_included` |
| `#[cfg(test)] mod` 在文件末尾 | `test_module_is_last_in_file`（§5.3 T2） |
| `actions/` 不引用 `features/` | `actions_never_reference_features` |
| 每个 feature 模块都在 `CAPABILITIES` 表里 | `every_feature_module_is_registered_in_register_all` |
| 能力不穿过 `engine()` 拿实现细节 | `features_do_not_reach_through_engine`（§3.6） |
| 能力层不生产 Telegram 专属形状（结果走中性模型） | `features_do_not_produce_telegram_shaped_outcomes`（§3.6） |
| 变量模板链不回来（`VariableDef` / `ActionBindingMode` 等） | `no_variable_template_regression`（`command_contract.rs`，§6.1 第 17 条） |
| 代码名不带版本号（`_v5` / `V1` / `v1_…`） | `code_names_do_not_carry_version_suffix`（§5.4） |
| 文件名不复述父目录 | `module_file_names_do_not_repeat_the_directory`（§5.4） |
| 每个源文件有 `//!` 文件头 | `every_source_file_starts_with_module_comment`（§5.1） |
| `features/a` 不 import `features/b` 内部 | `features_do_not_import_sibling_features`（§4） |
| `handlers/` 不直接写 storage（§4 A-4） | `handlers_do_not_write_storage_directly` |
| 不用 `#[allow(clippy::too_many_arguments)]` 掩盖 | `too_many_arguments_allows_do_not_grow`（§5.3 T4） |
| 参数不超 7 个（含裸写，不看 `#[allow]`） | CI `workspace` job：`cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::too_many_arguments`（§5.3 T4） |
| `AGENTS.md` / `PROJECT_STATE.md` 保持常驻小体量 | `always_loaded_rule_files_stay_small` |
| 全量 check + 测试 | CI `workspace` job（`cargo check --workspace --all-targets`、`cargo test --workspace`） |

> 表里以外的一切（分层怎么划的细节、文件怎么拆、命名习惯、目录布局、落位决策树）都是**框架**：
> 照着做少走弯路；有更合适的做法就用更好的，写清理由。

- **本文只写「默认怎样做」，不写「现在怎样」**。以下内容**不属本文**，写进别处：
  - 现状 / 差距 / 进度快照（行数、方法数、超标文件清单、✅/❌）→ `docs/tech-debt.md`；
  - 里程碑与实现状态图例（✅/🟡/📋）→ `docs/architecture-target.md`；
  - 某个域的业务契约 / 数据口径 → 对应 `*_contract.md`。
  本文引用它们时只写**指向**（`见 docs/tech-debt.md`），不复制数字。
- 目录图写的是**目标布局**（做出来的样子），不是现状描述；读者要按图落位，不要按图去 import。
- **本文是框架（默认做法），不是法规**。决定「是不是硬规矩」的唯一标准是：**有没有被守卫测试 / CI 卡住**。有 → 硬约束（违反了会红灯）；没有 → 参考做法。
  所以每条条款都尽量回答「**违反了谁会发现**」，发现方式只有两种，写进条款的「怎么验」列：
  1. **自动**：`crates/<crate>/tests/<crate>_contract/*` 里的白名单式守卫测试（新增违规即 fail，修好删白名单条目），
     或 CI 步骤（`cargo check --workspace --all-targets` / `cargo test --workspace`，见 `.github/workflows/ci.yml` 的 `workspace` job）。
  2. **人工**：写进 §9「提交前自检」的编号项，评审时逐条对照。
  既不能自动、又没进 §9 自检的，就只是「推荐做法」——可以写，但**不能说成必须**，也不能拿它判别人的错。
- 与 `backend-layering-contract.md` 的分工：那份管**层模型与能力插件骨架**（含 `sousou-bot` 模块级依赖图），本文管 **crate 内部的布局与拆分**。**层名以本文 §2 的四层模型为准**；两份冲突时本文优先。
- 本文只写规则，不记录现状与差距：现状以代码为准，进度与差距登记在 `docs/tech-debt.md`。
- **框架要克制，不为「对齐」加规则**：只有「不守就会真出事」的才配守卫；风格偏好、可读性偏好、一次性审美只当参考、不做硬要求。
  一条规则进来前先问：**违反了会出什么具体的问题？** 答不上来的，最多写成「推荐」。
  也不要为了显得严格给规则配守卫——守卫同样要克制（守卫要减少真实的出错概率，只报「顺序不对 / 风格不对」的不加）。
- **差距是台账的事**：框架与代码的差距登记在 `docs/alignment-checklist.md`（对账台账，**不是标准**，不新增约束，可以缓、可以不做）。改对齐时先判「框架对、代码补」还是「代码对、框架改」；别把两者混进同一次重构里当理由。
