# 环境变量 / 配置清单（配置统计）

> 目的：把系统里所有配置项集中列出来，便于判断哪些该**统一收进 `AppConfig`**、哪些该进
> 后台「系统设置」。**这是统计文档，不是设置页的最终设计**。
>
> 统计口径：`crates/**/src/**/*.rs` 里 `env::var("...")` 的每一次出现（含解析默认值所在处）。
> 生成于 2026-12-27；改配置时请同步本表。

## 总览

| 口径 | 数量 |
|---|---|
| 全部出现过的 env 变量名（含同名的多处出现） | **105** 个不同名字 |
| `AppConfig::from_env()` 解析（`crates/sousou-core/src/config.rs`） | **87** 个 |
| 仍在 `config.rs` 之外读取 | **18** 个 |

## 已收进 `AppConfig` 的 87 个（按域分组）

以下全部由 `AppConfig::from_env()` 读取一次，组件只拿 `&AppConfig` 字段，不再自己 `env::var`。

### 采集 / 爬虫（13）

| 环境变量 | 字段 | 默认 |
|---|---|---|
| `CRAWLER_ENABLED` | `crawler_enabled` | `true` |
| `CRAWLER_CONCURRENCY` | `crawler_concurrency` | `4` |
| `CRAWLER_MAX_HISTORY_MESSAGES` | `crawler_max_history_messages` | `300` |
| `CRAWLER_PRIVATE_GROUP_LIMIT_PER_ACCOUNT` | `crawler_private_group_limit` | `450` |
| `CRAWLER_DEAD_GROUP_DAYS` | `crawler_dead_group_days` | `7` |
| `CRAWLER_ENABLE_SIMILAR_CHANNELS` | `crawler_enable_similar_channels` | `true` |
| `CRAWLER_JOIN_PRIVATE_INVITES` | `crawler_join_private_invites` | `false` |
| `CRAWLER_REFRESH_HOURS` | `crawler_refresh_hours` | `6` |
| `CRAWLER_MIN_MEMBERS` | `crawler_min_members` | `100`（**本轮新收**） |
| `CRAWLER_EXPAND_MIN_MEMBERS` | `crawler_expand_min_members` | `500`（**本轮新收**） |
| `CRAWLER_LEASE_SECS` | `crawler_lease_secs` | `300`，最小 15（**本轮新收**） |
| `CRAWLER_LANGUAGES` | `crawler_languages` | `zh`（**本轮新收**） |
| `CRAWLER_ENABLE_...` 剩余项 | 见结构体 | — |

### 采集审校 / 发现 / 协议号 / 熔断（本轮新收 16）

| 环境变量 | 字段 | 默认 |
|---|---|---|
| `REVIEW_API_MODEL` | `review_api_model` | 空（不启用 AI 初筛） |
| `REVIEW_API_BASE` | `review_api_base` | 回退 `EMBEDDING_API_BASE` |
| `REVIEW_API_KEY` | `review_api_key` | 回退 `EMBEDDING_API_KEY` |
| `REVIEW_API_MODEL_SECONDARY` | `review_api_model_secondary` | 空 |
| `DISCOVERY_HARVEST_ENABLED` | `discovery_harvest_enabled` | `false` |
| `CRAWLER_SIMILAR_DAILY_CAP` | `crawler_similar_daily_cap` | `200` |
| `MTPROTO_ACCOUNT_LEASE_SECS` | `mtproto_account_lease_secs` | `180`，最小 15 |
| `CRAWLER_EXECUTOR_COOLDOWN_SECS` | `crawler_executor_cooldown_secs` | `5` |
| `CRAWLER_EXECUTOR_RESERVED_COOLDOWN_SECS` | `crawler_executor_reserved_cooldown_secs` | `2` |
| `CRAWLER_RESIDENT_COOLDOWN_SECS` | `crawler_resident_cooldown_secs` | `0` |
| `CRAWLER_SIMILAR_COOLDOWN_SECS` | `crawler_similar_cooldown_secs` | `0` |
| `ADAPTER_HEALTH_FAILURE_THRESHOLD` | `adapter_health_failure_threshold` | `3` |
| `ADAPTER_HEALTH_COOLDOWN_SECS` | `adapter_health_cooldown_secs` | `60` |
| `ADAPTER_HEALTH_PROBE_LEASE_SECS` | `adapter_health_probe_lease_secs` | `30` |

> 原来 `scheduler.rs` 的 `env_i32()`、`AiReviewer::from_env()`、`discovery_queue::harvest_enabled()`、
> `AdapterHealthPolicy::from_env()` 已删除；`MtprotoAccountPool::initialize` 不再读 env，直接用
> `config` 字段。

### Telegram（7）

`TG_API_ID`、`TG_API_HASH`、`TG_SESSIONS_DIR`、`TG_SESSIONS_JSON`、`TELOXIDE_TOKEN`、`BOT_USERNAME`、
`COMPANION_VIDEO_BOT_USERNAME`。

### 存储 / 索引（11）

`DATABASE_URL`、`REDIS_URL`、`QDRANT_URL`、`QDRANT_COLLECTION`、`TANTIVY_INDEX_DIR`、`SOUSOU_LEXICAL_SHARDS`、
`SOUSOU_REMOTE_INDEXER_URL`、`SOUSOU_REMOTE_LEAVES`、`SOUSOU_LEAF_TOKEN`、`INDEX_JANITOR_INTERVAL_SECS`、
`INDEX_CATALOG_HISTORY_LIMIT`、（`SEED_DEMO_DATA` → 种子数据）、
`CRAWL_SYNC_CHANGES_TTL_DAYS`（C-2：增量同步变更缓冲 TTL，默认 30 天）、
`CURATION_REREVIEW_INTERVAL_SECS`（C-5：`curator` 角色周期复检间隔，0=关闭，默认 6 小时）。

### 嵌入 / 排序 / 实验（12）

`EMBEDDING_MODE`、`EMBEDDING_MODEL_NAME`、`EMBEDDING_DIM`、`EMBEDDING_API_BASE`、`EMBEDDING_API_KEY`、
`EMBEDDING_API_MODEL`、`EMBEDDING_API_DIMENSIONS`、`EMBEDDING_QUERY_INSTRUCTION`、`RANKER_BM25_WEIGHT`、
`RANKER_VECTOR_WEIGHT`、`RANKER_TGCRED_WEIGHT`、`RANKER_VIDEO_QUALITY_WEIGHT`、`RANKER_BAIT_PENALTY`、
`AD_CLICK_SHARE_RATIO`、`VERTICAL_PROFILE`、`GROUP_SEARCH_PREFIXES`。

### 支付 / 后台 / 平台（剩余）

`PAYMENTS_ENABLED`、`PAYMENT_PROVIDER`、`PAYMENT_CREDIT_MODE`、`PAYMENT_WEBHOOK_SECRET`、
`PAYMENTS_LEGACY_WEBHOOK_ENABLED`、`RECHARGE_MIN_CENTS`、`RECHARGE_MAX_CENTS`、`WITHDRAW_MIN_CENTS`、
`EPUSDT_*`（8 个）、`ADMIN_API_TOKEN`、`ADMIN_BIND_ADDR`、`PORT`、`PUBLIC_BASE_URL`、
`RAILWAY_PUBLIC_DOMAIN`、`TGCRED_RECOMPUTE_INTERVAL_SECS`、`BOT_MATRIX_CONFIG`。

## 尚未收进 `AppConfig` 的 18 个（仍在各处 `env::var`）

这些不是遗漏，而是**故意留在调用点**（启动期一次性、进程级身份、或属于其它 crate 的局部配置）。
若后续要全部统一，可按下表逐项迁移（工作量小，但需确认语义）。

| 环境变量 | 读取位置 | 作用 |
|---|---|---|
| `COLLECTOR_NODE_ID` | `sousou-core/src/node_roles.rs:28` | 多节点共享 lease 的节点标识（也是 `collector_node_id()` 的源） |
| `SOUSOU_NODE_ROLES` | `sousou-core/src/node_roles.rs:71` | 本进程启用的节点角色（`NodeRoleSet::from_env`） |
| `BOT_API_BASE` | `sousou-bot/src/profile.rs:24` | Telegram Bot API 中继地址（主 Bot / 子 Bot 共用） |
| `TELOXIDE_API_URL` | `sousou-bot/src/profile.rs:25` | 同上，`BOT_API_BASE` 的兼容别名 |
| `SOUSOU_DISABLE_DISPATCH` | `sousou-bot/src/handlers/orchestrator.rs:49` | 调试开关：禁用消息派发 |
| `SEARCH_CURSOR_MAX_PACKS` | `sousou-core/src/search_cursor.rs:44` | 搜索游标打包上限 |
| `SEARCH_QUALITY_FACTOR_ENABLED` | `sousou-core/src/resilience.rs:94` | 质量因子开关 |
| `SEARCH_QUALITY_TARGET_MS` | `sousou-core/src/resilience.rs:97` | 质量目标延迟（毫秒） |
| `SIDE_EFFECT_ENQUEUE_TIMEOUT_MS` | `sousou-algo/src/pipeline/effects.rs` | 副作用入队超时 |
| `SIDE_EFFECT_SYNC_TIMEOUT_MS` | `sousou-algo/src/pipeline/effects.rs` | 副作用同步超时 |
| `SIDE_EFFECT_TIMEOUT_MS` | `sousou-core/src/product_pipeline.rs:122` | 副作用总超时 |
| `SAFETY_HOLD_AFTER_POST_HITS` | `sousou-index/src/engine.rs:20` | 安全命中阈值（自动 hold） |
| `SOUSOU_ANALYZER_PROFILE` | `sousou-core/src/index_contract.rs:84` | 分析器 profile（索引契约） |
| `COORDINATOR_URL` | `sousou-agent/src/main.rs:21` | 远端采集节点 → 协调器地址 |
| `AGENT_NODE_ID` | `sousou-agent/src/main.rs:23` | 远端采集节点自报身份 |
| `AGENT_CAPABILITIES` | `sousou-agent/src/main.rs:24` | 远端采集节点能力列表 |
| `TG_API_ID` / `TG_API_HASH`（另见 `sousou-server/src/bin/mtproto_login.rs`） | CLI 登录工具自读 | 一次性登录工具，不走 AppConfig |
| `DATABASE_MAX_CONNECTIONS` / `VERTICAL_PROFILE`（`sousou-storage/src/pg/mod.rs` 另有读取） | 存储层兜底 | 建池时直读，非启动配置 |

## 接下来是否要收口？

- 采集/审核/协议号/熔断这 16 个**已经全部收进 `AppConfig`**，crawler 侧 `env::var` 为 **0**。
- 剩下 18 个里有 6 个是**进程级身份**（`COLLECTOR_NODE_ID`、`SOUSOU_NODE_ROLES`、`AGENT_*`、`COORDINATOR_URL`），
  建议保持「函数直接读」而非进配置结构（它们是部署事实，不是可热改的参数）。
- 若要更进一步，可把 `SIDE_EFFECT_*`、`SEARCH_QUALITY_*`、`SEARCH_CURSOR_MAX_PACKS`、
  `SAFETY_HOLD_AFTER_POST_HITS` 这几个**运行调参**收进 `AppConfig`（与 `adapter_health_*` 同款式）。
