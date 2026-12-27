# 代码结构与工程化标准（2026-12-27 冻结）

> 状态：**硬性标准（冻结）**。本文是「crate 内部怎么切、适配器内部怎么写、体量多大算超标、靠什么机器守」的唯一口径。
> 关系：服从 `docs/architecture-target.md`（长期总纲）与 `docs/backend-layering-contract.md`（crate 级分层与能力插件契约）；本文只解决**层次以下**的问题。
> 生效：自本文冻结起，**新增代码必须达标**；既有超标项按 §7 差距表逐项整改，不改不算完成。
> 校验：每条标准都对应一个**可执行的检查**（§6）；写不出检查的标准不进本文。

---

## 0. 一句话

**标准不是「写得好」，而是「可被机器验证」。**
没有自动化检查的条款是愿望，不是标准。本文每条规则都必须能在 §6 找到对应检查项；找不到检查项的规则，一律删除。

---

## 1. 六条总纲（所有细则的判据）

| # | 总纲 | 判断问句 |
|---|---|---|
| 1 | **一个文件只回答一个问题** | 说出这个文件「做什么」需要几个「和」？>1 就是该拆 |
| 2 | **边界必须是可执行的** | 这条边界有没有测试能证明它被守住了？没有 = 没边界 |
| 3 | **端口 / 实现 / 编排三者不混** | 这个文件是在「定义契约」「实现契约」还是「调用契约」？只能占一样 |
| 4 | **体量有硬上限** | 文件 / 函数 / 参数 / 方法数超没超 §5 的阈值 |
| 5 | **同构** | 同一层的两个东西，形状是不是一样的？（两个后端、两个插件、两个阶段） |
| 6 | **差距可追踪** | 现状与目标的差，有没有编号、有没进表、有没关单？ |

---

## 2. crate 级分层（已落地，仅引用）

四层，依赖只能向下（`docs/backend-layering-contract.md` §4）：

```
sousou-server（组合根）
   ↓
sousou-bot / sousou-admin / sousou-agent（接入适配层）
   ↓
sousou-core（领域与契约层：纯叶子，零 IO）
   ↑
sousou-storage / index / algo / crawler / payments（基础设施适配层）
```

守卫：`crates/sousou-core/tests/core_contract/architecture_layers.rs`（11 个测试）。
- `ALLOWED` 白名单断言正式依赖边
- `KNOWN_VIOLATIONS` 登记 9 条既有违规边，**只减不增**
- `FORBIDDEN_NEW_EDGES` 硬禁止表
- `leaf_and_isolated_crates_stay_leaf` 断言 core 无内部依赖
- `admin_talks_to_bot_only_through_admin_api` 断言 admin 只能走 `sousou_bot::admin_api`

**这一层已达标，不在本文整改范围。**

---

## 3. crate 内模块标准

### 3.1 目录必须按「角色」切，不按「技术」切

| 角色 | 目录形态 | 允许做的事 |
|---|---|---|
| 端口（契约） | `ports.rs` 或 `traits.rs` | 只定义 trait 签名 + 领域类型引用 |
| 实现 | `<name>.rs` 或 `<域>/` | `impl Trait for X`，可以有私有 helper |
| 编排 | `engine.rs` / `mod.rs` | 只调用端口，不写算法、不写 SQL |
| 插件 | `<domain>/{mod.rs, actions.rs, variables.rs}` | 同构、只注册 |
| 测试 | `tests/<crate>_contract/<name>.rs` | 断言，不写业务 |

**反例（现状）**：`sousou-algo/src/pipeline.rs` 一个文件里同时有 `FilterPolicy`、`ScoringPolicy`、`SlotPolicy`、`SearchCoordinator`、`FeatureHydrator`、`HomeMixerPipeline` —— 五层混在一处。

### 3.2 四种标准目录形态

**A. 端口型（`sousou-index` 已达标，作为范本）**

```
src/
  ports.rs          端口 trait：LexicalIndex / VectorIndex / IndexStatsPort
  lexical.rs        TantivyLexicalIndex 实现
  sharded.rs        ShardedLexicalIndex 实现
  vector.rs         HybridVectorStore 实现
  remote_leaf.rs    HttpRemoteLeafClient 实现
  remote_indexer.rs HttpRemoteLexicalIndex 实现
  engine.rs         编排（SearchEngine）
  gate.rs / doc_processor.rs / analyzer.rs / embedder.rs / catalog.rs
```

判据：**`ports.rs` 里只有 trait；每个实现一个文件；`engine.rs` 只做编排。**

**B. 域型（`sousou-storage` 待整改，目标形态）**

```
src/
  lib.rs                 connect_or_fallback（30 行）
  pg/mod.rs              connect / row 映射 helper
  pg/ads.rs              ad_order / ad_slot / ad_campaign
  pg/wallet.rs           wallet / withdrawal / payment_order
  pg/peers.rs            peer / peer_review / admission_review
  pg/catalog.rs          document / shared_index_catalog / annotations
  pg/ops.rs              adapter_health / publish_lock / crawl_checkpoint / rate_limit_budget
  pg/menu.rs             menu / menu_revision / bot_menu_binding
  memory/...             同构（同域名、同顺序）
```

判据：**两个后端的目录结构完全同构**（同域名、同顺序），一个域一个文件。

**C. 插件型（`sousou-bot/features` 已达标，作为范本）**

```
features/
  ads/     {mod.rs, actions.rs, variables.rs}
  wallet/  {mod.rs, actions.rs, input.rs}
  group/   {mod.rs, member.rs, moderation.rs}
  ... 共 14 个
```

判据：每个插件 `register(registry)` 入口 + `features/mod.rs::register_all()` 集中注册；变量声明进 `FEATURE_VARIABLE_PROJECTIONS` 表（表驱动，无漂移）。

**D. 阶段型（`sousou-algo` 待整改，目标形态）**

```
algo/src/
  pipeline/mod.rs         HomeMixerPipeline（编排 + execute 七阶段顺序）
  pipeline/hydrator.rs    QueryHydrator
  pipeline/coordinator.rs SearchCoordinator / LeafSearcher / PinnedSearchCoordinator
  pipeline/feature.rs     FeatureHydrator trait + DefaultFeatureHydrator
  pipeline/filter.rs      FilterPolicy
  pipeline/scoring.rs     ScoringPolicy / Rescorer
  pipeline/slot.rs        SlotPolicy
```

判据：**一个阶段一个文件；`mod.rs` 只写「七阶段顺序 + 计时 + fail-open」。**

### 3.3 `mod.rs` 是门面，不是实现

`mod.rs` 只允许：`pub mod` / `pub use` / `mod` 声明 / 极少量的常量。
**禁止**：业务逻辑、SQL、`match` 大分支、超过 30 行的函数。

---

## 4. 适配器内部标准（核心）

### 4.1 一个适配器 = 四件套

```
① 端口 trait      （定义在 core 的 traits.rs，或 crate 的 ports.rs）
② 实现             （impl Trait for X，写在实现文件里）
③ 注册             （一处集中：FetchRegistry / connect_or_fallback / register_all）
④ 契约测试         （双后端 / 双实现，同一套断言）
```

缺一件就不算适配器，只是「一个类」。

### 4.2 端口方法标准

| 规则 | 说明 |
|---|---|
| **域分区** | 端口 trait 用 `// --- <域> ---` 分区；**分区顺序 = 两个实现的分区顺序 = 契约测试文件顺序** |
| **同构** | 两个实现的方法顺序必须一致（同一域内相邻） |
| **不泄漏实现类型** | 端口签名只能用领域模型 / 原始类型，不得出现 `sqlx::Row` / `tantivy::Document` |
| **一方法一断言** | 每个端口方法至少有 1 条契约测试覆盖；没有就补 |
| **无「只有一个实现」的假抽象** | 只有一个实现且无替换计划的端口，必须有注释说明「为什么抽」 |

**现状超标**：`StorageRepository` 281 个方法 / 30 个域 / 59 条契约测试 → 方法覆盖率 **21%**，无方法级覆盖守卫。
**现状超标**：`pg_redis.rs` 只有 18 处 `// ---` 分节、`memory.rs` 只有 5 处（trait 有 30 个域）。

### 4.3 编排与算法分离

- `engine.rs` / `mod.rs`：只做「取数 → 调端口 → 组装返回」，**不写算法、不写 SQL、不写 `match` 分支**
- 阶段策略（`FilterPolicy` / `ScoringPolicy` / `SlotPolicy`）：各自成文件，可单独测
- 任何 `engine.rs` 超过 600 行，先怀疑「算法混进编排了」

### 4.4 实现文件的私有 helper 规则

- 只在本文件用的 helper：`fn`（私有）
- 跨同域文件用：`pub(super)`
- 跨 crate 用：必须先进端口或 `pub` API，**不许 `pub(crate)` 泄漏**

### 4.5 双后端（或多实现）一致性规则

**同一输入 → 同一输出**，这是硬要求，不是建议：

1. 两个实现**同域名、同顺序**
2. 每个域一个契约测试文件，同一套断言跑两个后端（`backends()` 工厂）
3. 新增端口方法 → 必须同时加：trait 签名 + memory 实现 + PG 实现 + 契约测试（4 处，缺一不可）
4. **方法级覆盖守卫**：`every_storage_method_has_a_contract_test`（待建，见 §7 G-03）

---

## 5. 体量标准（硬阈值）

| 对象 | 上限 | 超标即 | 现状超标数 |
|---|---|---|---|
| 单文件（生产代码，不含 `#[cfg(test)]`） | **600 行** | 按域/阶段拆 | **25 个** |
| 单函数 | **120 行** | 拆阶段函数 | **~12 个** |
| 单 trait 方法数 | **50 个** | 拆子 trait 或按域拆文件 | `StorageRepository` 281 |
| 单函数参数 | **7 个** | 引入 request struct | 36 处（clippy） |
| 单文件 `pub` 导出 | **40 个** | 收窄导出面 | 待核 |

### 5.1 超标处理原则

- **600 行**：先看是不是「多个域混在一起」（→ 按域拆），再看是不是「测试没拆出去」（→ `#[cfg(test)]` 移到 `tests/`）
- **120 行**：先看是不是「多阶段流水」（→ 拆阶段函数，见 `execute_with_metrics` 的 7 阶段）
- **7 参数**：引入 `XxxRequest` struct，**不是**加 `#[allow(clippy::too_many_arguments)]`
- **281 方法**：先按域拆**文件**（不是拆 trait）；拆完再评估要不要拆 trait

### 5.2 当前最大超标项（按生产行数排序）

| 文件 | 生产行数 | 应拆为 |
|---|---|---|
| `sousou-storage/src/pg_redis.rs` | 8,300 | 按域 → `pg/{ads,wallet,peers,catalog,ops,menu,...}.rs` |
| `sousou-storage/src/memory.rs` | 6,456 | 同构拆 `memory/{...}.rs` |
| `sousou-algo/src/pipeline.rs` | 2,337 | 按阶段 → `pipeline/{hydrator,coordinator,feature,filter,scoring,slot}.rs` |
| `sousou-admin/src/lib.rs` | 1,540 | 路由装配拆 `routes/{payments,dashboard,index,webapp}.rs` |
| `sousou-index/src/engine.rs` | 1,357 | 拆 `engine/{ingest,search,catalog,stats}.rs` |
| `sousou-admin/src/console/rankings.rs` | 1,303 | 拆榜单计算与榜单查询 |
| `sousou-core/src/traits.rs` | 1,067 | 端口按域拆文件（`traits/storage/{ads,wallet,...}.rs`） |

---

## 6. 门禁（每条标准对应一个机器检查）

**这是本文最重要的表**：左列是标准，右列是检查。检查不在 CI = 标准没有生效。

> **数字是快照**（2026-12-27 21:00 UTC+8，`main` @ `5811285`）。仓库在活跃开发中，`clippy`/`fmt`/体量数字会随他人改动小幅浮动（实测 302~308 条之间）；**核对时以当时命令输出为准，本文只锁「状态是 ✅ 还是 ❌」**。

| # | 标准 | 检查命令 / 测试 | 当前状态 |
|---|---|---|---|
| G-01 | crate 依赖只能向下 | `architecture_layers.rs`（11 个测试） | ✅ 已入 CI |
| G-02 | bot 模块不得向上引用 | `bot_module_upward_imports_are_whitelisted` 等 3 个 | ✅ 已入 CI |
| G-03 | 每个 storage 端口方法有契约测试 | **待建**：`every_storage_method_has_a_contract_test` | ❌ 无 |
| G-04 | workspace 能编译 | `cargo check --workspace --all-targets --locked` | ❌ 不在 CI |
| G-05 | 全量测试通过 | `cargo test --workspace --locked` | ❌ 不在 CI（CI 只跑 70/555 ≈ 13%） |
| G-06 | 格式统一 | `cargo fmt --all -- --check` | ❌ 237 文件 / 2,760 处 diff |
| G-07 | 无 lint 警告 | `cargo clippy --workspace --all-targets -- -D warnings` | ❌ ~305 条（269 条可自动修） |
| G-08 | JS 语法 | `find crates -name '*.js' -not -path '*/target/*' \| xargs -n1 node --check` | ❌ CI 只查 2 个（21 个文件） |
| G-09 | 文件体量 | **待建**：`no_production_file_over_600_lines` | ❌ 无 |
| G-10 | 函数体量 | **待建**：`no_function_over_120_lines` | ❌ 无 |
| G-11 | 端口域顺序一致 | **待建**：`storage_domain_order_matches_trait` | ❌ 无 |
| G-12 | 工具链固定 | `rust-toolchain.toml`（当前 rustc 1.100.1） | ❌ 无 |

### 6.1 CI 现状与目标

**现状**（`.github/workflows/ci.yml`）只有 3 个 job：`payments`(11 测试)、`storage`(60 测试)、`frontend`(2 个 JS)。
**6 个 crate 从未在 CI 被编译**：`algo` / `index` / `crawler` / `bot` / `admin` / `server`（≈70% 的代码）。

**目标**：加 1 个 `workspace` job：

```yaml
  workspace:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy
      - uses: Swatinem/rust-cache@v2
      - run: cargo check --workspace --all-targets --locked
      - run: cargo test --workspace --locked
      - run: cargo fmt --all -- --check
      - run: cargo clippy --workspace --all-targets -- -D warnings
```

并把 `frontend` job 的检查从 2 个文件改成全量 `find ... xargs node --check`。

### 6.2 历史教训（为什么门禁必须是机器而不是自觉）

| 教训 | 根因 |
|---|---|
| `0066_menu_brand` 迁移列名写错（`v` → `value`），PG 上直接失败 | CI 没有真 PG 迁移校验 |
| `payment_orders_summary` 契约测试撞 0064 唯一索引（PG 才挂） | memory 后端没有该索引，本地全绿 |
| `0019–0027` 共 9 个孤儿迁移未注册 | 无迁移注册守卫（已补 `every_migration_file_is_registered_and_included`） |
| `0061/0062` UTF-8 BOM 导致 PG syntax error | 无 BOM 守卫（已补） |
| `peer_daily_stats` / `peer_window_stats` memory 侧漏 `searches` 统计 | 无「双后端一致性」方法级守卫 |

**结论**：靠人对照两个 8,000 行的文件是不可能的。必须把「同构」变成检查。

---

## 7. 差距表（Gap Register）

> 每条：编号 / 标准 / 现状 / 目标 / 依赖。**关单时删行**。

| 编号 | 项 | 现状 | 目标 | 依赖 |
|---|---|---|---|---|
| **G-01** | CI 扩面 | 70/555 测试；6 crate 未编译 | `workspace` job 全量 check+test | 无 |
| **G-02** | fmt 落地 | 237 文件 / 2,760 处 diff | `cargo fmt --all` 一次 + CI `--check` | `.gitattributes`（eol=lf） |
| **G-03** | clippy 清零 | 308 条（269 可自动修） | `cargo clippy --fix` + 剩余手修 + CI `-D warnings` | G-01 |
| **G-04** | storage 按域拆 | `pg_redis.rs` 8,300 / `memory.rs` 6,456 | `pg/{域}.rs` + `memory/{域}.rs` 同构 | G-01 |
| **G-05** | 端口方法级覆盖守卫 | 无；59/281 ≈ 21% | `every_storage_method_has_a_contract_test` | G-04 |
| **G-06** | algo 按阶段拆 | `pipeline.rs` 2,337 生产行 | `pipeline/{hydrator,coordinator,feature,filter,scoring,slot}.rs` | G-01 |
| **G-07** | 文件/函数体量守卫 | 25 文件 >600 行；~12 函数 >120 行 | 测试断言 + 逐步清零 | G-04 / G-06 |
| **G-08** | JS 语法全量 | CI 只查 2/21 | 全量 `node --check` | 无 |
| **G-09** | 前端纯函数单测 | 0 | `node --test` 覆盖 `core.js` 纯函数 | 无 |
| **G-10** | 工具链固定 | 无 `rust-toolchain.toml` | 固定 1.100.1 | 无 |
| **G-11** | admin `lib.rs` 拆 | 1,540 行 / 58 条 route | `routes/{payments,dashboard,index,webapp}.rs` | G-01 |
| **G-12** | 端口域顺序一致 | trait 30 域 vs PG 18 分节 vs memory 5 分节 | 三处同序 + 守卫 | G-04 |

### 7.1 建议顺序（依赖关系）

```
G-01（CI 扩面）
  ├→ G-08（JS 全量）· G-10（工具链）—— 零依赖，可并行
  ├→ G-02（.gitattributes → fmt）→ G-03（clippy）
  ├→ G-04（storage 拆域）→ G-05（覆盖守卫）→ G-12（域顺序守卫）
  ├→ G-06（algo 拆阶段）
  └→ G-07（体量守卫）
G-09（前端单测）—— 独立
```

**先做 G-01**：它不改一行代码、可单 commit revert，但能一次性关掉「本地绿、真机红」的窗口。

---

## 8. 正例 / 反例（写新代码前对照）

### ✅ 正例 1：`sousou-index` 的端口型结构

```
ports.rs  →  trait LexicalIndex: IndexStatsPort
lexical.rs → impl LexicalIndex for TantivyLexicalIndex
sharded.rs → impl LexicalIndex for ShardedLexicalIndex
remote_indexer.rs → impl LexicalIndex for HttpRemoteLexicalIndex
engine.rs → 只编排
```
**为什么好**：端口只有一个文件；3 个实现各自独立；新增实现不改 engine。

### ✅ 正例 2：`sousou-bot/features` 的插件型结构

14 个插件同构；`register_all()` 一处注册；`FEATURE_VARIABLE_PROJECTIONS` 表驱动变量投影（表里登记就必须 extend，有测试守）。
**为什么好**：新增功能 = 新增一个目录 + 一行 register；不改菜单核心。

### ✅ 正例 3：`crawler/fetch_adapter.rs` 的「端口 + 薄实现」

`FetchAdapter` trait + `FetchRegistry` + 3 个实现（每个 20–50 行，只包一层已有函数）。
**为什么好**：抽象有真实变体、实现足够薄 —— 符合「只对存在真实变体的地方抽接口」。

### ❌ 反例 1：一个文件装 7 个阶段

`pipeline.rs` 2,337 生产行里同时有 `FilterPolicy` / `ScoringPolicy` / `SlotPolicy` / `SearchCoordinator` / `FeatureHydrator` / `HomeMixerPipeline`。
**代价**：改「多样性配额怎么算」要在 2,337 行里找 `SlotPolicy::materialize_with_diversity`；单测无法只测一个阶段。

### ❌ 反例 2：两个后端 8,000 行，纵向没切

`pg_redis.rs` 8,300 行 / `memory.rs` 6,456 行；trait 有 30 个域，PG 只有 18 处分节、memory 只有 5 处。
**代价**：新增一个方法要改 4 处（trait + memory + PG + 测试），改漏不会报错 —— 已发生 2 次（`peer_daily_stats` / `peer_window_stats`）。

### ❌ 反例 3：把 `#[allow]` 当解药

36 处 `too_many_arguments` 如果都加 `#[allow]`，等于把债藏起来。
**正解**：引入 request struct（`AdOrderDraft` 就是这么做的）。

---

## 9. 落地检查清单（PR / commit 前自检）

新代码提交前，逐条回答：

1. 这个文件属于哪个角色？（端口 / 实现 / 编排 / 插件 / 测试）
2. 文件生产行数 ≤ 600？函数 ≤ 120？参数 ≤ 7？
3. 新加的端口方法，两个实现都写了吗？契约测试加了吗？
4. 新加的端口方法，两个实现的**分区顺序**一致吗？
5. 新加的边界，有对应的**测试**吗？（没有测试的边界 = 没边界）
6. 这个 `#[allow(...)]` 是必要的吗？有没有结构性解法？
7. 改动后 `cargo check --workspace --all-targets` 和 `cargo test --workspace` 绿吗？

---

## 10. 维护

- **本文是硬标准**：新增条款必须同时给出 §6 的检查项；给不出检查项的条款不得写入。
- **关单**：§7 差距表的行关掉时直接删行（不保留历史），历史在 commit 里。
- **与既有文档的关系**：`architecture-target.md` 是「要做成什么」；`backend-layering-contract.md` 是「crate 级怎么分层」；本文是「crate 内部与工程化怎么达标」。三者冲突时以更具体者为准（本文 > layering > target）。
- **下次核对**：每次大改后重新核对 §5 的体量数字与 §6 的状态列。
