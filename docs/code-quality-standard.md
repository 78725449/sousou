# 后端架构标准（代码布局与设计规范）

> 状态：**冻结（硬性标准）**。本文规定 `sousou` 后端「每一层怎么设计、每个文件该放哪、模块怎么布局」。
> 关系：`architecture-target.md` = 业务目标与里程碑；`backend-layering-contract.md` = crate 级分层与能力插件；**本文 = crate 内部的布局与设计规范**。冲突时以更具体者为准（本文 > layering > target）。
> 生效：新增代码一律按本文落位；既有代码向本文收敛。

---

## 1. 总纲

1. **一个文件只回答一个问题** —— 说出它「做什么」如果需要「和」，就是该拆。
2. **分层是强制的** —— 依赖只能向下；跨层只能通过端口（trait）。
3. **端口先于实现** —— 先定义契约（trait + 领域类型），再写实现。
4. **同层同构** —— 同层的两个东西形状必须一样（两个后端、两个插件、两个阶段）。
5. **布局先于命名** —— 先决定「它属于哪一层、哪个域」，再决定文件名。
6. **边界必须可执行** —— 写了边界就要有测试证明它被守住；没有测试的边界等于没有边界。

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
- 2026-12-27 已统一：`console/`、`handlers/`、`menu/` 三处由 `foo.rs` 改为 `foo/mod.rs`（commit `db171d7`）。

**测试布局的例外（现状已存在，保留）**：
| 例外 | 说明 |
|---|---|
| `sousou-storage/tests/pg_contract_env.rs` | PG-only 门禁（X-14 / S-1 / 0066 迁移数据搬运），与 `storage_contract` 并列的第二个测试目标 |
| `sousou-algo/tests/golden_video.rs` | 未并入 `algo_contract` 目录，测试目标名不叫 `algo_contract` |
| `sousou-admin` / `sousou-bot` / `sousou-bootstrap` / `sousou-agent` | 无 `tests/` 目录，测试全部内联在 `src/**` 的 `#[cfg(test)] mod tests` |

### 3.2 领域与契约层：`sousou-core`

```text
sousou-core/src/
  lib.rs            # 模块声明 + 导出
  models.rs         # 纯数据结构（derive 为主，无逻辑）
  error.rs          # 错误枚举 + Result 别名
  config.rs         # 配置结构与加载
  traits.rs         # 全部端口 trait（按域分节）
  <域>.rs           # 一个领域一个文件：ads / earning / traffic / annotation / ...
  <域>/             # 领域内多文件时用目录
    mod.rs
    ...
```

约束：
- **不依赖任何 workspace crate**（纯叶子）。
- **不出现 IO**：不 `use std::fs` / `reqwest` / `sqlx` / `tokio::net`。
- 模型是纯数据；规则是纯函数（输入 → 输出，不读环境）。
- 端口 trait 只引用 core 自己的类型，不出现任何实现层的类型。
- 一个领域一个文件；文件内按 §5.2 的顺序排。

### 3.3 域型：`sousou-storage`（端口实现按域切）

> 📋 **目标态**（2026-12-27 现状：`pg_redis.rs` 8,312 生产行 / `memory.rs` 6,007 生产行，
> 两个单文件；按域拆文件是待办，见 `KNOWN_OVERSIZE_FILES` 白名单）。下面的目录图是**收敛方向**，
> 不要当成已经存在的文件去 import。

```text
sousou-storage/src/
  lib.rs            # connect_or_fallback（装配）
  pg/
    mod.rs          # connect + 行映射 helper
    ads.rs          # 广告域
    wallet.rs       # 钱包 / 提现 / 支付订单域
    peers.rs        # 主体 / 审核域
    catalog.rs      # 文档 / 共享 catalog / 标注域
    ops.rs          # 适配器健康 / 发布锁 / 检查点 / 限流域
    menu.rs         # 菜单 / 品牌域
    ...
  memory/
    mod.rs
    ads.rs          # 与 pg/ 同名、同序、同构
    wallet.rs
    ...
```

**域目录是「按域合并」的**（`StorageRepository` 有 30 个 trait 分节，不逐一建文件）：
| 目录 | 合并了哪些 trait 分节 |
|---|---|
| `ads.rs` | Unified ad catalog（33 方法）+ 广告审核 / 账本 |
| `wallet.rs` | Commercial Ads & Wallets · Payment orders · Withdrawals · Earning engine · Admin console: ledger |
| `peers.rs` | Peers & Graph · Moderation · 收录审核（admission_reviews） |
| `catalog.rs` | Documents & Preview · 统一标注层 · Shared index catalog |
| `ops.rs` | 发布锁 / 发布日志 · Adapter health · Crawl Queue & Account Pool · Collector nodes · 限流 |
| `menu.rs` | Menu orchestration · Menu = brand · 子 Bot 实例 · 榜单管理 |
| 其余 | 任务管理 / 热搜 / 关键词定向 / Settings · Telemetry · Data-driven dimensions 等按域单独成文件 |

约束：
- **一个域一个文件**；`pg/` 与 `memory/` 的目录结构完全同构（同名、同序）。
- 端口 trait 在 `core/traits.rs` 里按域分节；两个实现按**同样的域顺序**排列。
- 行映射（row → model）写在所属域文件里，不跨域复用。
- 只有本文件用的 helper 写 `fn`；同域跨文件用 `pub(super)`；不允许 `pub(crate)` 泄漏。
- 实现里不得出现「只有这个后端才有的公开类型」。
- **纯数据 / 纯 trait 文件例外**：`core/traits.rs`（实测 1,070 生产行）这类「只有 trait 声明、没有逻辑」的文件放宽到 1,200 行（按 §5.3 的 600 行上限会误伤）。同类的 `core/models.rs`（704）与 `core/traffic.rs`（1,098）也按同一豁免口径，但**豁免不等于可以继续长大**——§5.3 的 `no_production_file_over_600_lines` 白名单仍把它们按实际行数登记，超 1,200 一样要拆。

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
- 新增实现 = 新增一个文件 + 在 `lib.rs` 声明，不改 `engine.rs`。

### 3.5 阶段型：`sousou-algo`（流水线按阶段切）

> 📋 **目标态**（现状：`pipeline.rs` 2,336 生产行的单文件；拆成 `pipeline/` 是待办）。

```text
sousou-algo/src/
  lib.rs
  pipeline/
    mod.rs          # HomeMixerPipeline：七阶段顺序 + 计时 + fail-open
    hydrator.rs     # 阶段 1 查询水合
    coordinator.rs  # 阶段 2 多路召回（SearchCoordinator / LeafSearcher）
    feature.rs      # 阶段 3 特征水合
    filter.rs       # 阶段 4 可见性过滤
    scoring.rs      # 阶段 5 白盒排序
    slot.rs         # 阶段 6 配额与分页
  <算法域>.rs       # ads / quality / tgcred / rankings / vertical ...
```

约束：
- **一个阶段一个文件**，阶段策略是独立 struct，可单独测试。
- `mod.rs` 只写「阶段顺序 + 计时 + 降级」，**不写阶段内部逻辑**。
- 新增阶段 = 新增文件 + `mod.rs` 里加一行顺序。
- 阶段之间只通过 `mod.rs` 传递数据，不互相直接调用。

### 3.6 插件型：`sousou-bot`

```text
sousou-bot/src/
  features/             # 能力插件层（同级插件）
    mod.rs              # register_all() + catalog()
    <domain>/
      mod.rs            # register(registry) 声明
      actions.rs        # 动作实现
      variables.rs      # 变量声明（可选）
      input.rs          # 输入态（可选）
  handlers/             # 接入适配层：Telegram 收发、薄路由（mod.rs + 子模块）
    mod.rs
    message.rs / commands.rs / inline.rs / membership.rs / orchestrator.rs / preview.rs / ...
  result_views/         # 视图层：只渲染，不读 storage
    mod.rs
  actions/              # 动作调度（ActionRegistry）
    mod.rs
  menu/                 # 菜单编排
    mod.rs
    resolver.rs / v5_runtime.rs
```

约束：
- 一个能力 = 一个目录；目录内文件角色固定（`mod.rs` / `actions.rs` / `variables.rs` / `input.rs`）。
- `register()` 只注册，不写业务；`features/mod.rs::register_all()` 集中注册一行一个。
- 变量声明必须登记进 `FEATURE_VARIABLE_PROJECTIONS` 表（表驱动，不散落）。
- `features/` 不得 `use crate::handlers::*`（用 `crate::context::CapabilityContext`）。
- `result_views/` 不得依赖 `features` / `handlers` / `actions`，不得直接读 storage。
- `handlers/` 不得绕过 `features/` 直接写库。
- `handlers/` / `menu/` / `actions/` / `features/` / `result_views/` **都是 `mod.rs` 门面**（2026-12-27 已统一）。

### 3.7 接入层：`sousou-admin`

> 📋 **目标态**（现状：`lib.rs` 1,540 生产行，里面还有 35 个 `async fn` 的 payments / dashboard
> 路由 handler；`routes/` 目录尚不存在，拆出它是待办）。

```text
sousou-admin/src/
  lib.rs            # 只装配：build_admin_router + 启动
  routes/           # 非 console 的路由
    mod.rs
    payments.rs
    dashboard.rs
    index.rs
    webapp.rs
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

**已存在的例外**（两类：**有意例外** = 设计上就该这样，保留；**允许拖欠** = 历史遗留，收敛方向是
`<crate>_contract/`，新增测试不要再照抄这个形态）：

| 例外 | 现状 | 性质 |
|---|---|---|
| `sousou-storage` 有 **2 个**测试目标 | `storage_contract`（双后端契约）+ `pg_contract_env`（PG-only 门禁：X-14 / S-1 / 0066 迁移数据搬运） | ✅ 有意例外（PG-only 门禁确实需要独立启动） |
| `sousou-algo` 的目标名是 `golden_video.rs` | 未并入 `algo_contract` 目录 | ⏳ 允许拖欠（收敛方向 = `algo_contract/`） |
| `sousou-admin` / `sousou-bot` / `sousou-bootstrap` / `sousou-agent` 无 `tests/` | 测试全部内联在 `src/**` 的 `#[cfg(test)] mod tests` | ⏳ 允许拖欠（新测试优先内联；要跨模块断言时再建 `<crate>_contract/`） |

---

## 4. 依赖与导入规则

**同 crate 内（严格向下）**：

```text
handlers / routes / console   （接入）
        ↓
menu / actions / engine       （编排）
        ↓
features / domain             （能力 / 领域）
        ↓
core 的类型与端口              （契约）
        ↑
infra 实现（storage / index / algo / crawler / payments）
```

| 规则 | 说明 |
|---|---|
| 只能向下 import | 下层不得 import 上层 |
| 跨层只能走端口 | 编排调 trait，不调具体实现类型 |
| 领域层零依赖 | `core` 不 import 任何 workspace crate |
| 跨 crate 只走 `pub use`（**新增**要求；既有 `pub mod` 不做追溯） | 新增跨 crate 引用走 `lib.rs` 的 `pub use`，不直接摸 `pub mod` 内部。**现状**：`pub mod` 数量很多（core 43 / bot 24 / algo 15 / crawler 15 / index 15 / admin 4），跨 crate 深路径引用尚有 12 处（`sousou_core::peer_identity::…` 等）；本规则只约束新增，不做存量追溯（存量收敛 = 可选重构） |
| 同层平级不互调 | `features/a` 不 import `features/b` 的内部模块 |
| 视图层只依赖领域类型 | `result_views` 只接收已查好的数据 |

---

## 5. 文件内部的设计规则

### 5.1 文件头

每个文件第一行是 `//!` 模块说明：**一句话说清这个文件负责什么**。有对应契约文档的注明 `docs/<契约>.md`。

### 5.2 文件内顺序（固定）

```text
1. //! 模块说明
2. use          （std → 外部 crate → 本 crate）
3. const / static
4. type / struct / enum
5. trait / impl（主类型）
6. 私有 helper
7. #[cfg(test)] mod tests
```

### 5.3 体量

| 对象 | 上限 | 机器检查 |
|---|---|---|
| 单文件（生产代码，不含 `#[cfg(test)]`） | 600 行 | ✅ `architecture_layers::no_production_file_over_600_lines`（白名单 `KNOWN_OVERSIZE_FILES`，**只减不增**） |
| 单函数 | 120 行 | ❌ 无（clippy 的 `too_many_lines` 未开启） |
| 单函数参数 | 7 个 | ❌ 无（clippy 默认报 `too_many_arguments`，但 CI 未跑 clippy，且仓内 11 个文件用 `#[allow]` 压掉 → 见 §7 反模式） |
| 单 trait 方法 | 50 个 | ❌ 无（`StorageRepository` 实测 **284** 方法，是已知超限，见下方说明） |
| 单文件 `pub` 导出 | 40 个 | ❌ 无 |

超限的处理：
- 文件超 600 行 → 按域 / 按阶段拆文件。
- 函数超 120 行 → 拆阶段函数（多阶段流水）。
- 参数超 7 个 → 引入 `XxxRequest` struct，**不是** `#[allow]`。
- trait 超 50 方法 → 先按域拆**文件**，再评估是否拆 trait。

**现状说明（2026-12-27，避免把「目标」当「现状」）**：
- 只有「单文件 600 行」这一条有机器检查（`no_production_file_over_600_lines`）；其余 4 条目前是
  **目标 / 评审口径**，没有闸门。**不要把它们当成"已经生效"去引用**。
- 现有 25 个超标文件（生产行 > 600）在白名单 `KNOWN_OVERSIZE_FILES` 里；最大两个是
  `sousou-storage/src/pg_redis.rs`（8,312 行）与 `memory.rs`（6,007 行）——§3.3 的按域拆分是它们的收敛方向。
- `StorageRepository` 的 284 个方法 = §3.3「30 个 trait 分节合并成 6 个域目录」的前提；
  「单 trait 50 方法」这条**不适用于它**（要么按域拆 trait，要么承认它是已知豁免）。
- `#[allow(clippy::too_many_arguments)]` 现存 24 处 / 11 个文件 —— 按 §7 反模式表应逐步换成 `XxxRequest` struct。

### 5.4 命名

| 对象 | 规则 | 例子 |
|---|---|---|
| 端口 trait | 名词 | `StorageRepository` / `LexicalIndex` / `FetchAdapter` |
| 实现 | `<技术/变体><端口>` | `TantivyLexicalIndex` / `MemoryStorage` / `WebMirrorFetchAdapter` |
| 编排 | `<域>Engine` / `<域>Pipeline` | `SearchEngine` / `HomeMixerPipeline` |
| 纯函数 | 动词短语 | `normalize_keyword` / `evaluate_video_quality` |
| 域文件 | 小写单数 | `ads.rs` / `wallet.rs` / `peers.rs` |
| 测试 | `<行为>_<条件>` | `payment_orders_settle_idempotently_and_expire` |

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
└─ 会超过 600 行吗？→ 先拆，再写
```

---

## 7. 禁止事项（反模式）

| 反模式 | 正解 |
|---|---|
| 一个文件装多个阶段 / 多个域 | 按阶段 / 按域拆文件 |
| 端口 trait 与实现混在一个文件 | 端口进 `ports.rs` / `traits.rs`，实现各自成文件 |
| 编排里写算法或 SQL | 算法进阶段文件，SQL 进适配层 |
| 视图层读 storage | 数据由 action 层查好传入 |
| `features/` 直接 `use crate::handlers::*` | 用 `crate::context::CapabilityContext` |
| 用 `#[allow]` 掩盖结构问题 | 结构性问题用结构解法（request struct / 拆文件） |
| 两个后端不同构（同域不同名 / 不同序） | 同名、同序、同构 |
| 新增端口方法不补契约测试 | 加方法就加断言 |
| 新建 `tests/xxx.rs` | 加到 `<crate>_contract/<域>.rs` |
| 在 `core` 里写 IO | IO 放适配层，core 只留契约 |
| 同一个概念两份声明 | 唯一实现；旧实现直接删，不留平行路径 |

---

## 8. 变更流程

| 变更 | 顺序 |
|---|---|
| 新增端口 | 改 trait → 改所有实现 → 补契约测试 → 改文档 |
| 新增端口方法 | 同上（4 处：trait / 每个实现 / 契约测试 / 调用方） |
| 新增适配器实现 | 新文件 + `lib.rs` 声明 + 在工厂/注册表登记 |
| 新增能力 | `features/<domain>/` 建目录 → `register_all()` 加一行 → 变量登记进投影表 |
| 新增流水线阶段 | `pipeline/` 加文件 → `mod.rs` 加一行顺序 |
| 新增数据域 | `pg/` 与 `memory/` 各加同名文件 → 契约测试加同名文件 |
| 调整布局 | **先改本文，再改代码** |

---

## 9. 提交前自检

1. 这个文件属于哪一层？（接入 / 编排 / 领域 / 适配）
2. 属于哪个域？文件名与域一致吗？
3. 生产行数 ≤ 600？函数 ≤ 120？参数 ≤ 7？
4. 新加的端口方法：两个实现都写了吗？契约测试加了吗？**顺序一致吗？**
5. 新加的边界有测试吗？
6. 有没有用 `#[allow]` 代替结构解法？
7. `cargo check --workspace --all-targets` 与 `cargo test --workspace` 绿吗？

---

## 10. 维护

- 本文是硬标准；新增条款必须同时给出「怎么验」，给不出验法的条款不写。
- **「怎么验」的落点**：要么是一条 `crates/<crate>/tests/<crate>_contract/*` 里的守卫测试（白名单式，
  新增违规即 fail —— 现有 `architecture_layers.rs` 的 `no_production_file_over_600_lines`、
  `bot_module_upward_imports_are_whitelisted`、`every_migration_file_is_registered_and_included` 就是这个模式），
  要么是 CI 步骤（`cargo fmt --check` / `clippy -D warnings` 之类）。**文字条款没有检查 = 尚未生效**，
  引用时请按本条判断它到底是「已生效」还是「目标」。
- 与 `backend-layering-contract.md` 的分工：那份管 **crate 之间**（谁依赖谁、能力插件骨架），本文管 **crate 内部**（文件怎么放、每层怎么设计）。
- 本文不记录现状与差距；现状以代码为准，改动以本文为准。
  （**例外**：§5.3 的现状说明与 §3.3/§3.5/§3.7 的 📋 目标态标注保留最小事实引用，是防止「把目标当现状」读错。）
