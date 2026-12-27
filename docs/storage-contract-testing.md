# 存储契约测试（memory + PostgreSQL/Redis 双后端）

> 状态：现行（2026-12-27，M-14 落地）。审计工单 M-14 的验收口径文档。

## 一句话

`sousou-storage` 的契约测试**同一套断言**跑两个后端：`MemoryStorage` 恒跑，
`PostgresRedisStorage`（PG + Redis）由环境变量 gate —— **未设 env 自动 skip（不 panic、不 `#[ignore]`）**，
设了就真连真库跑同一套断言。

## 怎么跑

```bash
# 1) 默认（本机无 PG/Redis）：只跑 memory 后端，PG 分支打印一行 skip 后跳过
cargo test -p sousou-storage --test storage_contract

# 2) 真 PG/Redis：务必用**一次性测试库**（用例会写真行，按随机 uid 隔离）
TEST_DATABASE_URL=postgres://user@127.0.0.1:5432/sousou_test \
TEST_REDIS_URL=redis://127.0.0.1:6379 \
cargo test -p sousou-storage --test storage_contract

# 3) 同上，但用 nextest（CI 口径）
TEST_DATABASE_URL=... TEST_REDIS_URL=... \
cargo nextest run -p sousou-storage

# 4) 只跑 PG-only 卡口（X-14 / S-1 / 0066 迁移数据搬运，见下；CI storage job 也跑）
TEST_DATABASE_URL=... TEST_REDIS_URL=... \
cargo nextest run -p sousou-storage --test pg_contract_env
```

未设 env 时，`cargo nextest run -p sousou-storage --test pg_contract_env` 也是全绿（每个用例打印
`skipped: TEST_DATABASE_URL/TEST_REDIS_URL not set (M-14 ... gate)` 后直接返回）。
**env 设了但连不上 → `expect` panic**（这是故意的：不许「静默跳过」冒充真跑过，正是 M-14 要堵的洞）。

CI 的 `storage-contract` job（`.github/workflows/ci.yml`）已经起 Postgres 16 + Redis 7 并设了这两个 env，
所以 **CI 上走的就是 PG 分支**；本机（env 未设）走 memory 分支。

## 文件组织

| 文件 | 作用 |
|---|---|
| `crates/sousou-storage/tests/storage_contract.rs` | 唯一测试目标（20 个子模块合并，只链接 1 次），用 `#[path]` 挂子模块 |
| `crates/sousou-storage/tests/storage_contract/backends.rs` | **双后端工厂**（M-14 新增）：`backends()` = memory + env-gated postgres；`backends_with(only_pg)`；`postgres_env_present()` |
| `crates/sousou-storage/tests/storage_contract/contract_gaps.rs` | **M-14 新增**：补上本轮审计点名、此前只在 PG 上编译验证过的三个方法的双后端契约（M-2 / M-3 / M-6） |
| `crates/sousou-storage/tests/pg_contract_env.rs` | **M-14 新增**：PG-only 卡口（X-14 幂等 / S-1 单次消费 / **0066 迁移数据搬运**），未设 env 整文件 skip |
| `crates/sousou-storage/tests/storage_contract/*.rs` | 其余既有契约模块（账本 / 广告 / 流量 / 爬取队列 …），后端工厂内联在各文件里 |

## 后端工厂（`storage_contract/backends.rs`）

```rust
pub type Store = Arc<dyn sousou_core::StorageRepository>;

pub async fn backends() -> Vec<(&'static str, Store)>     // memory 恒在；env 齐了再加 postgres
pub async fn backends_with(only_pg: bool) -> Vec<...>     // only_pg=true 时只要 postgres
pub fn postgres_env_present() -> bool
```

- env gate 判定 = `TEST_DATABASE_URL` **且** `TEST_REDIS_URL` 都有值；
- 任一缺失 → `eprintln!` 一行并只返回 memory 后端（**不 panic**）；
- 两者都设了但 `PostgresRedisStorage::connect` 失败 → `expect` panic（不许静默跳过）。

新写的契约测试**请复用** `backends()`，不要再内联一份 `fn backends()`。

## M-14 补的断言（此前只在 PG 上编译验证过）

| 编号 | 断言 | 位置 |
|---|---|---|
| M-2 | `list_ad_revenue_candidates`：只有「已投放（active）+ 目标群主 owner_tg_uid>0 + 分成比例>0」的订单才出候选；beneficiary 是**群主**不是下单人；已记账（`adrev:order:{id}`）的订单不再出候选 | `contract_gaps.rs::ad_revenue_candidates_pick_activated_order_and_owner` |
| M-3 | `search_peers_admin`：用户名/标题匹配**大小写不敏感**（含 `@` 前缀写法）；`status` 过滤与 `limit` 仍生效 | `contract_gaps.rs::admin_peer_search_is_case_insensitive` |
| M-6 | `bot_daily_growth`：按**北京时间自然日**分桶，桶升序终点是今天；30 小时前的任务落到「昨天」桶；`bot_username` 大小写/`@` 前缀归一化 | `contract_gaps.rs::bot_daily_growth_aligns_to_beijing_calendar_days` |
| X-14 | `create_payment_order` 同 `order_id` 写两次都 `Ok`（PG 靠 `ON CONFLICT (order_id) DO UPDATE`），且不会变成两行 open 单 | `pg_contract_env.rs::pg_x14_create_payment_order_same_order_id_twice_is_ok` |
| S-1 / U-3 | `consume_traffic_token` 单次消费：第一个 `Some`、之后（含 4 线程并发抢同一 token）恒 `None`；过期 token 不可消费 | `pg_contract_env.rs::pg_s1_consume_traffic_token_is_single_use` |
| 0066 | `0066_menu_brand.sql` 数据搬运：scratch 库重建 0061 旧表 + 数据后执行 0066 → 菜单/品牌唯一化、**保留 published 指针**、revisions 不丢、绑定 key 归一（`@Main_Bot`→`main_bot`）、旧表 DROP、旧品牌 setting 清理 | `pg_contract_env.rs::pg_0066_migrates_legacy_bot_menus_and_keeps_published_pointer` |

其余已在既有模块里双后端覆盖、本轮**不重复写**：X-14 的账本幂等（`payment_orders.rs`）、
S-1 单次消费的 memory/PG 双后端版（`traffic.rs`）。

## 写新用例的两条约定

1. **数据隔离**：每个用例用随机 `uid()`（纳秒 + 进程内原子计数）派生 `tg_user_id` / `chat_id` /
   `order_id` / `bot_username`，别用固定常量 —— PG 上是真库，并发跑会互相踩。
2. **跨日安全**：涉及「自然日」的断言用 `beijing_day_bounds(day)` 定位正午，别用 `Utc::now() - 30h`
   之类的相对量（跑在北京时间零点附近会翻桶）。
