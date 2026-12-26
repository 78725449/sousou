# 适配器健康与熔断契约（RI-02）

> 状态：2026-12-23 已落地。实现以 `crates/sousou-core/src/adapter_health.rs`、`migrations/0058_adapter_health.sql` 与管理后台接口为准。
> 适用范围：来源适配器（`SourceAdapter`）、抓取适配器（`FetchAdapter`），以及后续复用同一端口/存储的通知适配器。账户级健康仍由既有 `MtprotoAccountPool` / `RateLimitBudget` 管理，不混入本表。

## 1. 设计边界

- **单一事实源**：`adapter_health` 表，一行对应一个适配器；Memory / PostgreSQL 只做原子读写，状态转移只调用 `sousou-core::adapter_health` 的纯函数。
- **故障隔离单位是适配器**：某个来源或抓取通道失败/熔断，不阻断同轮其它适配器、搜索或发布链路。
- **多节点共享**：状态不留在单进程内存；PostgreSQL 事务内 `SELECT ... FOR UPDATE` 保证多节点阈值、冷却与半开探针的原子性。
- **不做**：不复制 TG-Radar 的 `admin_jobs`、动态插件热加载或新任务队列；不因适配器失败丢弃已有候选或改变业务状态机。

## 2. 键与模型

- 统一键：`adapter_health_key(domain, id)` → `<domain>:<adapter>`，小写归一化。
  - 来源适配器：`source:<CrawlSource.code()>`，例如 `source:third_party_bot`、`source:search_group`。
  - 抓取适配器：`fetch:<FetchChannel.code()>`，例如 `fetch:web_mirror`、`fetch:mtproto_invite`。
- 行字段（`AdapterHealth`）：
  - `adapter_key`、`state`（`healthy | open | half_open`）
  - `consecutive_failures`、`total_successes`、`total_failures`
  - `last_error`（最多 512 字符）、`last_success_at`、`last_failure_at`
  - `circuit_open_until`、`probe_until`、`probe_owner`
  - `last_node`、`version`、`updated_at`
- 迁移：`migrations/0058_adapter_health.sql`（主键 `adapter_key`、状态检查约束、状态索引）。

## 3. 状态机与并发不变量

```text
healthy --连续失败达到阈值--> open
open --冷却未结束--> Skip(retry_after=circuit_open_until)
open --冷却结束，第一个节点--> half_open（Single Probe，写 probe_owner/probe_until）
half_open --探针仍在租约内，其它节点--> Skip(retry_after=probe_until)
half_open --探针成功--> healthy（清空连续失败、错误、熔断与探针）
half_open --探针失败--> open（重新计算冷却）
half_open --探针租约过期--> 下一个请求可接管为新探针
open / half_open --非探针的迟到成功--> 不提前关闭熔断，只累计 total_successes
任意状态 --人工 reset--> healthy（保留 total_successes / total_failures 历史累计）
```

关键实现：

- `begin_adapter_call(key, node_id, policy, now)`：在存储写锁/行锁内调用 `adapter_health_on_begin`，返回 `Allow | Probe | Skip { retry_after }`。
- `finish_adapter_call(key, node_id, success, error, policy, now)`：调用 `adapter_health_on_finish`，返回最新行。
- `reset_adapter_health(key, node_id)`：人工恢复，清空失败计数、最近错误、熔断与探针；不删除行、不清空累计次数。
- 冷却结束后的第一个请求自动成为探针；探针租约默认 30 秒，防止探针节点崩溃后永久卡在 `half_open`。

## 4. 配置

默认值：连续失败阈值 `3`、冷却 `60s`、探针租约 `30s`。可经环境变量覆盖（非法或 ≤0 回退默认）：

| 环境变量 | 默认 | 说明 |
|---|---:|---|
| `ADAPTER_HEALTH_FAILURE_THRESHOLD` | 3 | `healthy` 状态连续失败达到该值进入 `open` |
| `ADAPTER_HEALTH_COOLDOWN_SECS` | 60 | `open` 冷却秒数；结束后放行单探针 |
| `ADAPTER_HEALTH_PROBE_LEASE_SECS` | 30 | `half_open` 探针租约秒数 |

调度器在 `ThreeChannelCrawler::new` 中用 `AdapterHealthPolicy::from_env()` 统一读取，并注入 `SourceRegistry::with_health(...)` 与 `FetchRegistry::with_health(...)`；节点标识读取 `COLLECTOR_NODE_ID`（默认 `node-0`），用于探针归属与最近节点记录。

## 5. 调用链接入

- **来源发现**：`SourceRegistry::discover_one` 先 `begin_adapter_call`；`Skip` 映射为 `SousouError::AdapterUnavailable`（不会调用上游）；执行后 `finish_adapter_call` 记录成功/失败。`discover()` 按适配器逐个调用，单个失败或跳过不影响其它已注册来源。
- **抓取通道**：`FetchRegistry::fetch` 使用同一套门控与结果上报；输出通道校验失败也计为一次失败。
- **关键词采集轮次**：`run_discovery_cycle` 收到 `AdapterUnavailable` 时计入 `DiscoveryCycleSummary.skipped`，不伪装为成功，也不重复计为普通 `errors`；其它适配器继续执行，关键词是否记冷却仍按“至少一个适配器成功返回”判断。

错误映射：`SousouError::AdapterUnavailable` 在 `resilience` 中归为 `SearchFailureKind::SourceUnavailable`。

## 6. 可观测与人工恢复

- 管理端（需 `x-admin-token`）：
  - `GET /api/admin/adapter-health` → `{ "adapters": [AdapterHealth...] }`，按 `adapter_key` 排序，含完整 `last_error`、节点与探针归属。
  - `POST /api/admin/adapter-health/reset`，请求体 `{ "adapter_key": "source:..." }`：仅允许重置已存在的行（未知 key 返回 404）；成功回到 `healthy`，并写入审计 `adapter_health.reset`（含 `from` / `to` / `previous_failures`）。
  - `GET /api/admin/overview` 的 `metrics.adapter_health` 为完整状态，供 Dashboard“适配器健康”面板展示与人工重置。
- 公开指标 `GET /api/metrics`：
  - 保留 `adapter_key`、`state`、`consecutive_failures`、累计次数与时间戳等健康摘要；
  - **不暴露** `last_error`、`last_node`、`probe_owner`；改为 `last_error_present: bool`，避免公开内部错误、URL、账号或节点信息。
- 副作用：`SystemMetrics.adapter_health` 由存储指标聚合填充（Memory/PG 均实现）。

## 7. 测试与验收

- core 单测：连续失败打开、冷却后单探针、探针失败重开、人工 reset、迟到成功不提前关闭。
- storage 双后端测试：`crates/sousou-storage/tests/storage_contract/adapter_health.rs`（Memory 必跑；设置 `TEST_DATABASE_URL` + `TEST_REDIS_URL` 时同一套断言跑 PostgreSQL，含多节点单探针与行隔离/排序）。
- crawler 测试：`crates/sousou-crawler/tests/crawler_contract/adapter_health.rs` 与 `fetch_adapter.rs` 单测，覆盖熔断跳过、`skipped` 计数、其它适配器继续成功、人工 reset 后恢复调用。
- server 测试：`crates/sousou-server/tests/server_contract/admin_console.rs`，覆盖管理端查看/重置鉴权、未知 key 404、审计、公开指标脱敏。
- 验收口径：单适配器连续失败后熔断，其它适配器/搜索/采集正常；冷却后半开探针恢复；多节点共享状态与单探针成立；状态/错误可在管理后台查看并人工恢复。