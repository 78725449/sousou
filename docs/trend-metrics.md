# 供需趋势指标与 TermGroup 词族（RI-06）

> 状态：2026-12-23 已完成。范围：只读趋势分析契约、版本化词族注册表、管理接口与 Dashboard 按需面板。DB 仍是事实源；本能力不替代现有热搜榜、不改变搜索排序，也不自动把词族注入用户查询。

## 1. 指标契约

每个 `TrendMetric` 都携带完整口径元数据：

| 字段 | 含义 |
|---|---|
| `name` | 指标名（如 `demand_search_share`） |
| `side` | `demand` 或 `supply`，两侧严格分区 |
| `numerator` / `denominator` | 分子、分母（真实计数，可复算） |
| `value` | `numerator / denominator`；分母为 0 时为 `null` |
| `sample_size` | 该口径的最小样本量（与 `denominator` 同源） |
| `window` | `code / label / from / to / days`，与报告共用同一时间窗 |
| `sources` | 数据源集合（需求 `search_logs`；供给 `indexed_documents`） |
| `formula_version` | 口径/算法版本（当前 `trend_metric_v1`） |

报告顶层还带 `generated_at`、`algorithm_version`、`term_group_registry_version`、`term_group_source`，以及按词族展开的 `demand.rows` / `supply.rows`；每个词族行带 `group_version`、`group_source`、语言/文字系统、规范词、别名、翻译、转写。

## 2. 需求侧与供给侧口径

### 需求侧（`search_logs`）

- 时间窗：`HotWindow` 的 `[from, to)`（北京时间自然日边界，复用既有时间窗实现）。
- 真实分母：`search_logs` 中同窗口、非空 `query_norm`（旧行回退 `lower(btrim(query_raw))`）的全部搜索次数 `total_searches`。
- 词族命中：对归一化搜索词做大小写不敏感的子串匹配，命中词族的任一规范词/别名/翻译/转写即计入该词族；一个搜索可命中多个词族（指标是词族出现度，不是互斥分区）。
- 指标：
  - `demand_search_share = 命中词族的搜索次数 / total_searches`
  - `demand_zero_result_rate = 命中词族且 result_count=0 的搜索次数 / 命中词族的搜索次数`
- 不读取 Telegram 原生搜索量、不使用 `max-min+1` 估算，也不替代现有 `hot_keywords` 热搜榜。

### 供给侧（`indexed_documents`）

- 时间窗：同一 `[from, to)`，按内容 `published_at` 过滤。
- 供给宇宙（真实分母）：`status='indexed'` 且 `doc_kind NOT IN ('channel','group')` 的文档（排除主体卡片与隐藏行）；`total_documents` 为文档数，`total_publishers` 为不同非零 `peer_id` 数。
- 词族命中：`title + ' ' + body` 小写子串匹配词族的任一规范词/别名/翻译/转写；按 `COUNT(DISTINCT doc_id)` / `COUNT(DISTINCT peer_id)` 去重。
- 指标：
  - `supply_document_share = 命中词族的去重文档数 / total_documents`
  - `supply_publisher_share = 命中词族的去重发布主体数 / total_publishers`

## 3. TermGroup 词族契约

- `TermGroup` 字段：`id`、`canonical`、`aliases`、`translations`、`transliterations`、`language`、`script`、`version`、`source`。
- 当前内置只读种子 `TermGroupRegistry::builtin()`（`version=1`，`source=builtin_seed_v1`），内置词族覆盖中文字幕、高清、无码、合集、量化交易、Rust 异步、Telegram 搜索等；搜索侧不自动消费该表，视频垂类基线保持不变。
- 复用入口：
  - `find_exact(term)`：精确词形查找（仅用于审计/调用方，不自动注入查询）；
  - `matching_groups(text)`：子串候选匹配；
  - `controlled_expand(query)`：受控候选词返回（只读，不修改搜索请求）；
  - `seed_terms(limit)`：发现页种子候选（只读，需调用方显式选择）；
  - `content_group_queries()`：供给侧聚合查询展开。
- 词族合并（`build_demand_trend_section` / `build_supply_trend_section`）统一按注册表版本输出；同一窗口、同一来源、同一输入重复构建得到完全一致的 `TrendReport`。

## 4. 存储端口与管理接口

- `StorageRepository` 新增：
  - `search_term_counts(from, to)`：需求侧按归一化查询聚合 `searches` / `zero_results`；Memory 与 PostgreSQL 双实现。
  - `content_term_counts(from, to, groups)`：供给侧真实分母 + 词族去重命中；Memory 与 PostgreSQL 双实现。
  - 无新增迁移、无 schema 变更。
- `SearchEngine::trend_report(window, now)`：组合存储查询与 `build_trend_report`；只读。
- 管理接口：`GET /api/admin/trends?window=7d&top=30`
  - `window` 支持 `today / 3d / 7d / month / 3m`（缺省 `3d`；非法值 400）；
  - `top` 默认 30、范围 1–100，分别截断 `demand.rows` / `supply.rows`，不改变分母与汇总；
  - 返回 `TrendReport` 完整元数据。
- Dashboard「供需趋势（TermGroup）」面板：按需选择时间窗运行；表格并列展示需求搜索占比、需求零结果率、供给文档占比、供给主体占比。

## 5. 验证

- `sousou-core`：词族注册表版本/精确查找/受控展开、需求与供给分区、别名合并、零分母、同输入可复算单测。
- `sousou-storage/tests/storage_contract/trends.rs`：Memory 必跑；配置 `TEST_DATABASE_URL` + `TEST_REDIS_URL` 时同断言跑 PostgreSQL；覆盖窗口边界、真实分母、隐藏/卡片排除、词族去重与发布主体计数。
- `sousou-server/tests/server_contract/admin_console.rs`：`/api/admin/trends` 鉴权、参数校验、完整元数据与两区指标不混用。
- `node --experimental-default-type=module --check`：Dashboard JS 语法通过。
- 全仓 `cargo check --workspace`、`cargo test --workspace` 通过（跑通后同步）。

## 6. 边界与不做

- 当前词族为内置只读 v1，尚未提供后台编辑/迁移；后续若要运营编辑，应沿用同一 `TermGroupRegistry` 契约接入，不改变趋势指标口径。
- 供给侧词族匹配当前是大小写不敏感子串匹配（非分词/非向量语义），用于趋势分析，不参与排序。
- 本项不替代现有热搜榜、不将词族自动注入用户查询、不把趋势指标接入排序/发现页默认推荐。
- 需求、供给两套指标独立来源、独立分母、独立分区；聚合与展示均不得混合计算。