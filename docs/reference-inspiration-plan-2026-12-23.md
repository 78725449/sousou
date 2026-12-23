# 参考项目启发与后续计划（2026-12-23 采纳）

> 定位：记录对四个参考项目（`tg_searcher`、`TG-Radar`、`tg-keyword-trends`、`Chinses-search-for-TG`）及 maotan 上游复核后，**确实能补强 Sousou 现有架构**的启发与后续实施计划。
> 状态：**RI-01~RI-08 全部完成**（含 RI-08 点击反馈口径与 MiniApp 结果打开上报）。本文件同时作为后续排期与已完成项的实施记录。
> 调研源码：`scripts/runtime/2026-12-23-ref-research/`（SuperTG 根目录下的只读调研克隆，不进入构建与运行依赖）。
> 许可提醒：`tg_searcher` 为 MIT；`TG-Radar`（含插件仓库）、`tg-keyword-trends`、`Chinses-search-for-TG` 仓库内未见 `LICENSE` 文件。只借鉴机制与设计思想，不直接复制代码，除非后续确认授权；maotan 上游为 AGPL-3.0（Sousou 同源，沿用既有实现与许可）。

## 0. 边界与原则

1. **只借机制，不抄形态**：继续沿用 `领域模型 → Pipeline → Adapter`、唯一实现、框架 + 适配器；不新建平行事件流、任务队列、通知层或索引。
2. **多节点从第一天成立**：新增状态与端口必须说明节点归属、共享事实源、租约/幂等和失败恢复；不把进程内变量当全局事实源。
3. **DB 是事实源，索引是派生投影**：索引统计用于对账与可观测，不反过来替代 DB 成为业务事实源。
4. **保护既有基线**：不改变 `video` 默认行为、默认搜索评分、用户面既有交互契约和星索式直链结果卡；任何打分/分词变更必须先以可选实验验证。
5. **不重复已有更强实现**：Sousou 已有 `bot_jobs` 租约/去重/重试、采集租约、发布锁、原子 checkpoint、共享 catalog、快照/游标、删除宽限期、`QueryParser` phrase/exclude/range/facet/boost；这些不作为参考项目落地目标。
6. **每个 RI 项开工前**：按本文影响面补一次实际代码/表/接口/UI/测试/文档清单；完成时同步更新本文与 `architecture-target.md` 状态。

## 1. 计划总表

| ID | 计划项 | 优先级 / 建议顺序 | 来源启发 | 主要落点 |
|---|---|---|---|---|
| RI-01 | ✅ 入口链接归一化与多候选扇出 | P1，先做小修 | Chinses-search-for-TG | `sousou-bot` 入口适配层、`sousou-crawler` 候选提取 |
| RI-02 | ✅ 适配器健康与熔断契约（共享状态、多节点单探针、后台观测与人工恢复） | P1，稳定性主线 | `sousou-core` 通用适配器健康端口；`SourceAdapter` / `FetchAdapter` / 未来通知适配器 |
| RI-03 | ✅ 增量同步：缺口回填与变更缓冲（WebMirror 已接；共享变更缓冲/墓碑与租约围栏） | P1，采集正确性主线 | `sousou-crawler` WebMirror / checkpoint 消费、`sousou-core` 同步契约、存储与集成测试 |
| RI-04 | ✅ AnalyzerProfile 多语言分词适配器（可选实验 profile + 固定回归集基准；默认 jieba_v1 未切换） | P2，评估后立项 | `sousou-index` 分词器适配器、`DocMapping` 版本与回归门禁 |
| RI-05 | ✅ 主体级索引统计与对账（`IndexStatsPort` + DB 覆盖查询 + 只读对账 API/Dashboard；契约见 `docs/index-stats.md`） | P2 | tg_searcher | `sousou-index` 索引统计端口、`sousou-core`/`sousou-storage` 契约、后台可观测与对账 |
| RI-06 | ✅ 趋势指标契约与 TermGroup 词族（需求/供给分离 + 真实分母 + 版本化词族 + 管理接口/Dashboard；契约见 `docs/trend-metrics.md`） | P2，非搜索阻塞项 | tg-keyword-trends | `sousou-core` 指标/taxonomy、`sousou-storage` 真实分母查询、`sousou-admin` 分析接口/面板 |
| RI-07 | ✅ 短消息打分对照实验（BM25 vs ConstScore+IDF，离线固定集 7 文档/4 查询、开关与报告；默认 ScoringPolicy 未改，契约见 `docs/scoring-experiment.md`） | P3，研究项 | tg_searcher | `sousou-algo` 实验契约/公式、`sousou-index` 真实 BM25 对照、示例与回归 |
| RI-08 | ✅ 点击反馈口径与覆盖补齐（主体完成 + MiniApp 结果打开上报 `miniapp_result_open`；契约见 `docs/traffic-conversion-contract.md`） | P1，先核对配置、再拆口径 | maotan 上游 README / `chosen_inline_result` | `sousou-bot` Inline/入口、`sousou-admin` 事件与 MiniApp、`sousou-storage`/`sousou-algo` 指标消费 |

## 2. 分项说明

### RI-01 入口链接归一化与多候选扇出（P1，小修先行 · ✅ 2026-12-23 已实施）

- **来源启发**：Chinses-search-for-TG 在消息入口同时读取明文与 `MessageEntity`（`text_link` / `url`），并把一条消息里的多个频道链接逐个处理。
- **现状（2026-12-23 扫描）**：`extract_text_links` 只扫描文本；Bot 入口（如 `/submit` 的 `target_str`）尚未统一读取 `MessageEntity::TextLink` 中的隐藏 URL；一条消息多链接的候选拆分为独立任务尚未成为统一入口契约。
- **目标**：
  - 入口统一产出“候选信息源”，同时读取明文与实体 URL（`text_link` / `url`）；规范化用户名、邀请链接并去重；
  - 一条消息的 N 个候选拆成 N 个独立候选记录/后续任务，带幂等键，不绑成一个长任务；
  - 交给现有 `SourceAdapter` / 发现候选入队契约，不新起采集链路。
- **不做**：不自动抓取私密/无权限内容；不改用户提交交互；不转发到存储频道复制原帖；不把入口逻辑写进核心业务。
- **验收**：
  - 纯文本、`text_link`、`url` 实体、同一消息多链接均能抽出且去重；
  - 隐藏链接场景可触发后续正常探测/分流；重复消息不产生重复候选；
  - 现有私聊/群组搜索与提交审核流程回归通过。
- **影响面（预计）**：`sousou-core/src/source.rs`（提取工具/候选类型）、`sousou-bot` 消息/提交入口、`sousou-crawler` 候选记录、相关单测与文档。
- **实施结果（2026-12-23）**：
  - `sousou-core::source` 新增统一入口提取契约：`TelegramLinkTarget`、`parse_telegram_link_target`、`extract_telegram_link_targets`、`extract_link_candidates(text, entity_urls)`；公开用户名小写归一，邀请 hash 保留大小写，普通文本只接受显式 `@username` / `t.me` / `telegram.me` 链接；`DiscoveryRequest` 新增 `entity_urls`，`TextLinkSource` 直接复用同一提取实现。
  - `sousou-bot` `/submit` 统一读取正文与 `MessageEntityRef` 的 `text_link` 隐藏 URL / `url` 文本（文本与 caption 实体），按规范化目标去重；一条消息的多个候选逐个走原有审核申请 + 采集入队流程，不合并成一个长任务；单条消息最多处理 10 个目标，超出提示分批提交。同时修复同函数内“群内 `/submit` 无参数提交当前群”被空目标早退挡住的分支。
  - `sousou-crawler` 的 `SnowballTarget::parse_single` 与 `extract_snowball_targets` 的 Telegram 部分均委托 core 统一解析，不再维护第二套 Telegram 解析；`discovery_queue` 新增多候选测试：同一消息 4 个候选记录为 4 条独立任务，保留 `source=import` / `provider=text`；幂等沿用既有 `(keyword, source, username)` 唯一键与 `crawl_submissions.raw_target` 去重，不另造幂等表，重复消息不新增候选/任务。
  - 内存存储的邀请 hash 去重改为区分大小写，与 PG 唯一键语义一致；`DiscoveryLink::candidate` 不再把邀请 hash 一律小写。
  - 验证：`cargo check --workspace`、`cargo test --workspace` 全绿；新增/更新 core source 7 项、bot link entry 3 项、crawler discovery/queue 2 项测试。

### RI-02 适配器健康与熔断契约（✅ 2026-12-23 已完成）

- **来源启发**：TG-Radar 的插件状态记录连续失败、熔断停用、健康检查与最近错误；真正可借的是“故障隔离单位是适配器”。
- **现状（2026-12-23 扫描）**：MTProto 账户池已有 `health_score`、`flood_wait_until`、`cooldown_until` 等账户级状态；但来源/抓取适配器（`SourceAdapter` / `FetchAdapter`）尚无统一的健康、连续失败、熔断、恢复契约。
- **目标**：
  - 在 `sousou-core` 定义可复用的适配器健康端口/运行态模型：成功、连续失败、最近错误、冷却/熔断、健康检查（具体字段与存储方式设计时冻结）；
  - `SourceAdapter`、`FetchAdapter`、未来 `NotificationAdapter` 共用；单适配器失败后不影响整轮其他源；
  - 支持恢复探测或人工恢复；运行态是否共享到存储按多节点要求设计，不能只留在单个进程内存；
  - 指标接入现有 `SystemMetrics` / 管理后台观测面。
- **不做**：不复制 TG-Radar 的 `admin_jobs`（Sousou 已有更强 `bot_jobs`/租约/重试）；不引入动态插件加载/热重载代码；不新建平行任务队列。
- **验收**：
  - 模拟某一适配器连续失败后熔断，其他适配器/搜索/采集正常；
  - 恢复后重新参与调度；状态与错误可在指标/后台查看；
  - 多节点下状态归属与并发行为有测试或明确契约。
- **影响面（预计）**：`sousou-core`（模型/端口/错误策略）、`sousou-crawler`（Source/Fetch 适配器与 discovery cycle）、`sousou-admin`（指标/后台）、通知适配器接入点、测试与文档。
- **实施结果（2026-12-23）**：
  - 新增 `sousou-core::adapter_health`：`AdapterHealthPolicy`（连续失败阈值 / 冷却 / 探针租约，环境变量可配）、`AdapterHealth`、`AdapterCallDecision` 与统一状态转移纯函数；`SousouError::AdapterUnavailable` 映射为 `SearchFailureKind::SourceUnavailable`。
  - 新增 `migrations/0058_adapter_health.sql` 与 `StorageRepository` 五个端口（get/list/begin/finish/reset）；Memory 写锁与 PostgreSQL 事务行锁执行同一组 core 状态转移，支持多节点共享状态、冷却后单探针、探针过期接管与人工 reset。
  - `SourceRegistry::with_health` / `FetchRegistry::with_health` 接入门控与成功失败上报；`ThreeChannelCrawler::new` 按环境变量策略注入生产注册表；`run_discovery_cycle` 将熔断跳过计入 `DiscoveryCycleSummary.skipped`，其它适配器继续运行。
  - 管理后台新增 `GET /api/admin/adapter-health`、`POST /api/admin/adapter-health/reset`（审计 `adapter_health.reset`）与 Dashboard「适配器健康」面板；`/api/metrics` 公开投影移除 `last_error` / `last_node` / `probe_owner`，仅保留 `last_error_present` 与状态摘要。契约见 `docs/adapter-health.md`。
  - **验证**：core 状态机单测、storage 契约测试（Memory 实跑；PostgreSQL 条件双后端用例已就绪，配置 `TEST_DATABASE_URL` + `TEST_REDIS_URL` 时运行）、crawler 来源/抓取隔离与 `skipped` 计数、server 后台鉴权/人工恢复/审计/公开指标脱敏测试均通过；`cargo check --workspace`、`cargo test --workspace` 全绿。

### RI-03 增量同步：缺口回填与变更缓冲（✅ 2026-12-23 已完成）

- **来源启发**：tg_searcher 启动时按最后已索引消息补拉；实时流按消息 ID 检测缺口并回填；回填期间缓存删除事件，结束后回放，避免“删除先到、回填后复活”。
- **现状（2026-12-23 扫描）**：已有 `CrawlCheckpoint` 双游标、`PublishLock`、事务发布和租约；但未发现面向 MTProto/WebMirror 实时流的统一缺口检测、区间回填和回填期间变更缓冲契约。
- **目标**：
  - 在历史/实时同步适配器内建立“水位 + 缺口检测 + 区间回填”模型；
  - 回填窗口内并发的删除事件进入缓冲，在发布后按顺序回放（必要时同样覆盖编辑）；删除/隐藏优先级高于回填写入；
  - 复用现有 checkpoint、发布锁与租约，不改变 `F` 完成条件与群组策略。
- **适用范围**：仅 MTProto / WebMirror 等能读取历史或消息序列的通道；**Bot API 不具备任意历史与普通消息删除事件，不纳入本项**；群组仍按既有 `GroupProfile` 策略，不追全量历史。
- **验收**：
  - 模拟消息 ID 缺口可触发有限区间回填；
  - 模拟回填期间收到删除，发布后目标文档保持删除/隐藏，不成为僵尸；
  - 多节点租约/重试下不重复、不越权回写；Bot API 采集路径无行为变化。
- **影响面（预计）**：`sousou-crawler`（WebMirror / MTProto 同步适配器、checkpoint 消费）、`sousou-core`（同步状态/事件类型如需）、存储与集成测试、采集文档。
- **实施结果（2026-12-23）**：
  - `CrawlCheckpoint` 增加 `pending_gaps: Vec<CrawlGap>`（迁移 `0059_crawl_incremental_sync.sql`）；`sousou-core::incremental_sync` 提供纯函数：水位→首屏缺口检测、区间合并/收窄、删除墓碑覆盖层与编辑应用。
  - `WebMirrorScraper::crawl_backfill` + `FetchInput::PublicBackfill` 支持显式 `?before=` 有界回填（预算 `CRAWLER_MAX_HISTORY_MESSAGES`）；`ThreeChannelCrawler` 刷新阶段对频道触发缺口回填，剩余缺口留在 checkpoint，全量阶段清空且不改 `F` 完成策略。
  - 新增 `crawl_sync_changes` 表与 `StorageRepository` 变更缓冲端口（append/list pending/list deletions/mark applied）；`sousou-crawler::incremental_sync` 在发布前套用覆盖层、发布后按 id 回放；`source_deleted` 删除墓碑优先于编辑/回填，`RuleDocProcessor` 保持既有 `hidden + source_deleted` 行不复活。
  - `upsert_crawl_checkpoint(..., lease)` 与 `finalize_publish(..., lease)` 增加任务租约围栏；`publish_documents_with_checkpoint` 接受可选 `TaskLease`，旧节点无法推进 checkpoint。
  - **边界（如实记录）**：当前实接 WebMirror 缺口回填；MTProto 实时 update 监听本轮未新增，共享缓冲入口 `buffer_subject_delete` 已就绪供后续适配器复用。契约见 `docs/incremental-sync.md`。
  - **验证**：core `incremental_sync` 单测、storage `incremental_sync` 契约（Memory 实跑；PostgreSQL 条件双后端用例已就绪）、crawler `incremental_sync`（模拟缺口→回填→回填中删除→隐藏/不复活）与 `web_mirror` 本地 HTTP 回填测试；`cargo check --workspace`、`cargo test --workspace` 全绿。

### RI-04 AnalyzerProfile 多语言分词适配器（✅ 2026-12-23 实验 profile 已落地）

- **来源启发**：tg_searcher 的 ICU analyzer：NFKC casefold、ICU 分词、CJK bigram + unigram 双路、阿拉伯语/希伯来语归一化、变音符号折叠与精确字段、原文偏移。
- **现状（2026-12-23 扫描）**：`SousouJiebaTokenizer` 为单一实现，主要是有限繁简映射、ASCII 小写、Jieba 分词；token 偏移为占位值；无 ICU、多语言归一化与 CJK 双路召回。
- **目标**：
  - 把分析器抽象为可版本化 `AnalyzerProfile` 适配器，与 `DocMapping` 版本绑定；
  - 先做一个可选 profile（ICU 多语言）并建立对比基准：召回、短语、排序、延迟、索引体积、构建依赖（含 Windows 构建）；
  - 通过 golden/评测后再决定是否成为新默认；默认 profile 与 `video` 基线保持不动。
- **不做**：不直接替换当前全局分词器；不改变现有结果卡（不新增摘要/Snippet UI）；未经验证不引入原生重依赖。
- **验收**：
  - 定义清晰的 profile 接口、版本字段、兼容/回退路径；
  - 新旧 profile 在固定回归集上有可重复对比报告；
  - 默认配置行为不变，测试全绿。
- **影响面（预计）**：`sousou-index/src/lexical.rs`、`sousou-core/src/index_contract.rs`（映射/版本）、依赖与构建脚本、索引重建/迁移说明、搜索回归集。
- **实施结果（2026-12-23，实验 profile 已落地，默认未切换）**：
  - `AnalyzerProfileSpec` + `resolve_analyzer_profile`/`active_analyzer_profile`（`SOUSOU_ANALYZER_PROFILE`，未知值回退 `jieba_v1`）；`DocMapping::for_analyzer` 绑定 `analyzer_profile` / `tokenizer` / mapping version（默认仍 5，实验 `multilingual_v1` 为 6）。
  - `sousou-index::analyzer`：`AnalyzerAdapter` 适配器、`JiebaV1Analyzer`（逐 token 保留旧行为）、`MultilingualV1Analyzer`（纯 Rust NFKD/去变音符/Unicode 小写 + CJK bigram/unigram + 字母数字词切分；未引入 ICU 原生依赖与原文精确偏移）；`TantivyAnalyzer` 注册到 Tantivy。
  - `TantivyLexicalIndex` / `ShardedLexicalIndex` 按 profile 选 tokenizer、mapping version 与派生目录（非默认目录 `<base>.analyzer-<id>`，默认目录不变）；`SplitPruneFilter` 与分片 catalog 使用当前 profile mapping version；默认参数路径保持原行为。
  - 固定基准：`sousou-index/src/analyzer_bench.rs` + `examples/analyzer_profile_bench.rs` + `tests/analyzer_profile_contract.rs`；9 文档 / 12 查询，本地 Run：`jieba_v1` Recall@5 0.4615 / MRR 0.5000 / 179 tokens / 21179 B，`multilingual_v1` Recall@5 1.0000 / MRR 0.9583 / 208 tokens / 22181 B（延迟仅本机样本）。契约见 `docs/analyzer-profiles.md`。
  - **边界（如实记录）**：`multilingual_v1` 使用独立派生目录，切过去后是空索引；存量文档需调用 `SearchEngine::rebuild_lexical_from_storage()` 回填，当前尚未接后台/CLI 自动触发入口。纯 Rust 原型未实现原文精确偏移，延迟与索引体积只在 9 文档固定集上测过，真实语料规模待复测。
  - **验证**：core profile/fallback/mapping 契约、index analyzer 单测与固定回归集测试通过；`cargo check --workspace`、`cargo test --workspace` 全绿。**默认 `jieba_v1`、video 基线、评分公式与结果卡未改。**

### RI-05 主体级索引统计与对账（P2）

- **来源启发**：tg_searcher 直接从倒排词典/fast field 取每个 chat 的文档数与最新消息，不必扫存储文档。
- **现状（2026-12-23 扫描）**：`IndexSplit` / catalog 有 split 级 `doc_count`；主体级索引统计尚未形成统一对账契约。DB 仍是事实源。
- **目标**：
  - 定义轻量 `IndexStatsPort`（按主体统计索引条数、最新时间/消息、可选的索引覆盖差异）；
  - 后台/运维用于 DB 与索引对账、发现漂移；不改变业务事实源、不替代 catalog。
- **不做**：不让索引计数成为审核/展示的唯一依据；不扫全量 stored document 做在线统计。
- **验收**：给定测试语料可得到与索引一致的主体级统计；删除/隐藏/重建后对账结果正确；有性能基线。
- **影响面（预计）**：`sousou-index`（端口/实现/统计）、`sousou-admin`（对账视图或接口）、测试与运维文档。
- **实施结果（2026-12-23 完成）**：
  - `sousou-core::index_stats` 定义 `PeerIndexStats` / `PeerDocumentStats` / `PeerIndexReconcile` / `IndexReconcileReport` 与纯函数 `build_index_reconcile_report` / `merge_peer_index_stats`；DB 事实源不改，索引统计只读词法索引。
  - `sousou-index::ports::IndexStatsPort` + `TantivyLexicalIndex` / `ShardedLexicalIndex` / `HttpRemoteLexicalIndex` 适配器；`SearchEngine::peer_index_stats` / `reconcile_peer_index` 组合存储与索引；内部接口 `/api/index/lexical/stats`。
  - `StorageRepository::peer_document_stats` 由 Memory / PostgreSQL 实现（`status` 计数 + 最新非卡片内容），不新增迁移。
  - 管理接口 `GET /api/admin/index/reconcile`（`peer_id` / `only_drift` / `limit`）与 Dashboard「主体级词法索引对账」按需面板；只读、不自动修复。
  - 验证：core/storage/index/server 定向测试与全仓 `cargo check --workspace` / `cargo test --workspace`；2,000 文档 / 20 主体本地基线约 8–9 ms。Hiding、索引缺失、DB 回填重建、多余索引漂移均覆盖；契约见 `docs/index-stats.md`。
  - 边界：只覆盖词法索引，不含向量索引；PostgreSQL 条件用例在本机未配置测试库时跳过；不改变 mapping version、默认 profile、视频基线、评分公式与结果卡。

### RI-06 趋势指标契约与 TermGroup 词族（P2）

- **来源启发**：tg-keyword-trends 将关键词命中与时间窗/活动量结合，并支持词族分组与可复现研究报告。
- **现状（2026-12-23 扫描）**：公开热搜统计来自 `search_logs`，属于**用户搜索需求侧**；尚无统一的供给侧内容趋势指标契约；视频垂类有同义词扩展，但没有通用 `TermGroup` 注册表。
- **目标**：
  - 定义趋势指标契约：指标名、分子、分母、时间窗、样本量、来源集合、口径/算法版本；需求侧与供给侧分开；
  - 供给趋势用 Sousou 自有全量数据计算真实分母，不使用 `max-min+1` 估算；
  - `TermGroup` 作为 taxonomy/词典领域对象：规范词、别名、翻译/转写、语言/脚本、版本、来源；供趋势聚合、发现页种子与受控查询扩展复用。
- **不做**：不替代当前搜索热度/热词口径；不将词族自动无约束注入用户查询；不把试验性趋势指标直接接入排序公式。
- **验收**：指标结果携带完整口径元数据；同一窗口/来源下可复算；词族合并有版本与单测；需求/供给指标不混用。
- **影响面（预计）**：`sousou-core`（指标/taxonomy 类型与 storage trait）、`sousou-algo`（发现/画像可选特征）、`sousou-admin`（分析接口/视图）、迁移与测试。
- **实施结果（2026-12-23 完成）**：
  - `sousou-core::trend`：`TrendWindow` / `TrendMetric` / `TrendReport` / `DemandTrendSection` / `SupplyTrendSection` / `TermGroup` / `TermGroupRegistry` / `build_demand_trend_section` / `build_supply_trend_section`；每项指标携带 `numerator` / `denominator` / `sample_size` / `window` / `sources` / `formula_version`，需求/供给分区且不混用。
  - 内置只读 `TermGroupRegistry` v1（`builtin_seed_v1`）：规范词、别名、翻译、转写、语言/文字系统、版本、来源；提供 `find_exact` / `matching_groups` / `controlled_expand` / `seed_terms`，搜索侧不自动注入、不改视频基线。
  - 需求侧真实分母 = 同窗口 `search_logs` 非空归一化查询总数；供给侧真实分母 = 同窗口 `indexed_documents` 中 `status=indexed` 且排除 `channel/group` 卡片的文档/不同非零 `peer_id` 数；不使用 `max-min+1` 估算。Memory / PostgreSQL 均实现 `search_term_counts` / `content_term_counts`，无迁移。
  - `SearchEngine::trend_report` + `GET /api/admin/trends?window=&top=` + Dashboard「供需趋势（TermGroup）」按需面板；不替代现有 `hot_keywords` 热搜榜、不接入排序/默认推荐。
  - 验证：core 单元（词族版本/受控展开/别名合并/需求供给分区/可复算）、storage `trends`（Memory 必跑 + PG 条件）、server admin HTTP 测试；全仓 `cargo check --workspace` / `cargo test --workspace`；JS 语法检查。契约见 `docs/trend-metrics.md`。
  - 边界：词族当前为内置只读 v1，尚未接后台编辑/迁移；供给匹配为大小写不敏感子串（非分词/向量语义）；趋势指标为实验分析口径，不进入排名。

### RI-07 短消息打分对照实验（P3，研究项）

- **来源启发**：tg_searcher 对短消息使用 `ConstScoreQuery` + 手算 IDF，不用 BM25 长度归一化（长文档不因长度受罚/短文档不因长度占优）。
- **目标**：作为 `ScoringPolicy` 可选实验变体，在离线回放/评测集对比现有 BM25 与字段 boost；给出是否影响短帖/长帖召回排序的结论报告。
- **不做**：不改当前默认打分、不改四榜公式、不直接切 video 基线；无评测结论不进入线上。
- **验收**：可切换实验开关/离线运行；固定评测集指标与差异样例；默认配置结果逐条不变。
- **影响面（预计）**：`sousou-algo`（ScoringPolicy 变体/评测脚本）、离线评测数据与报告、回归测试。
- **实施结果（2026-12-23 离线实验完成）**：
  - `sousou-algo::scoring_experiment`：`ScoringExperimentMode`（`current_bm25` / `short_message_const_idf`，`SOUSOU_SCORING_EXPERIMENT` 开关，默认 `current_bm25`）、固定 7 文档/4 查询语料、`rank_const_idf`（手算 IDF + 字段 boost，无 tf 饱和/长度归一化）、报告构建（Recall@2 / MRR / differences / rank_movements / short-long 汇总）。
  - `sousou-index::scoring_experiment_bench` + `examples/scoring_experiment.rs`：用真实默认 Tantivy BM25/字段 boost 产生基线与同一候选集，再对照 ConstScore+IDF；固定小样本结果：BM25 Recall@2 0.75 / MRR 0.8333，ConstScore+IDF Recall@2 1.00 / MRR 1.0000；2 条查询 top-2 不同（代表：`rust async tokio` BM25 将长文排第 3，ConstScore+IDF 排第 1）。
  - 验证：algo 单测、index 真实 BM25 契约回归（重复运行逐字段一致、开关不改变对照基线）与全仓 `cargo check --workspace` / `cargo test --workspace`；既有 golden/video 回归保持不变。**默认 `ScoringPolicy`、Tantivy BM25、字段 boost、评分/四榜/video 基线均未改，未接入线上。**
  - 边界：固定集是构造小样本，真实业务相关性需后续流量回放/人工标注；ConstScore+IDF 忽略词频/长度，是否用于短帖及如何融合长帖未定。契约见 `docs/scoring-experiment.md`。

### RI-08 点击反馈口径与覆盖补齐（P1，先核对配置、再拆口径 · ✅ 已完成）

- **来源启发**：maotan 上游 README 的「BotFather 手动设置」写明 `/setinline` + `/setinlinefeedback`（100% 或 10%）：用户选中并发送内联结果后，Telegram 回传 `chosen_inline_result`；其 `handlers.rs` 将 `result_id`（`d:<doc_id>`）映射到文档并调用 `record_click`。该机制只覆盖 Inline 结果选择，不覆盖普通直链结果点击。
- **现状（2026-12-23 扫描）**：
  - 已有：Sousou `handlers/inline.rs` 用 `t:<traffic_token>` 收 `chosen_inline_result`，调用 `record_click` 并写 `traffic_events(click, surface=inline_query)`；广告走 `/r/<token>`；日报/互推/深链按钮走 `/start <token>` 记录。
  - 缺失/偏差：Bot 私聊/群内普通结果与 MiniApp `openResultLink()` 是星索式直链，无点击事件；`record_impressions` 对多搜索面统一累加 `doc.impressions`，而 `doc.clicks` 同时被 Inline 选中（`record_click`）和 MiniApp 点赞（`/api/search/like` 也调用 `record_click`）修改；`quality.rs` / `pipeline.rs` 使用 `clicks/impressions` 作为 CTR 信号，口径混合。
  - 配置：`/setinlinefeedback` 只能在各 Bot 的 BotFather 里手工设置，代码无法自动开启；克隆 Bot 由用户自己的 BotFather 管理。
- **目标**：
  1. **配置核对（可立即做，不改代码）**：检查系统 Bot 的 `/setinline` 与 `/setinlinefeedback` 已开启（100% 或至少 10%）；在部署/克隆 Bot 指引中写清克隆 Bot 也需要用户自行开启，否则 Inline 点击反馈永远收不到。
  2. **语义与指标口径拆分**：`traffic_events` 保持唯一漏斗事实流；明确区分 `inline_chosen`、`miniapp_like`、`ad_click`、`deep_link_click` 等事件语义与 `surface`；曝光/点击分析只使用该面可观测的分母，不再把全局 `doc.clicks / doc.impressions` 当作干净的全站 CTR。
  3. **可选子项（2026-12-23 已确认并实施）**：MiniApp 普通结果打开时，在 `openResultLink()` 调用 `tg.openTelegramLink()` 前用短小 `fetch(..., {keepalive:true})` 记录一次 `miniapp_result_open`（带签名 initData 用户、`search_task_id`、`doc_id`），仍直开原帖、不改视觉、不加中转；`docs/traffic-conversion-contract.md` 的自然结果不写点击条款已同步修订为“Bot 原帖点击不可观测；MiniApp 结果打开单独语义、不进 click_rate”。
- **不做**：不为普通 Bot 直链改成 `/r/<token>` 中转或增加前置 callback 点击；不改用户可见交互和星索式直链；不在本项修改默认搜索评分、四榜公式和 `content_quality`（评分冻结，先修观测口径）；不推断或伪造不可观测点击。
- **验收**：
  - 系统 Bot BotFather 配置核对项与克隆 Bot 指引落文档；明确 Inline feedback 未开启时的现象；
  - 事件/指标语义有单测或回归：Inline 选中、MiniApp 点赞、广告点击、深链点击可按 `surface` / 事件类型区分，不混为同一个 CTR；默认搜索/排序 golden 不变；
  - 若批准 MiniApp 结果打开上报：真实用户 + 搜索任务 + doc_id 精确关联，按任务幂等，上报失败不阻塞打开原帖；契约文档同步更新。
- **影响面（预计）**：`sousou-bot/src/handlers/inline.rs`、`sousou-bot/src/handlers/message.rs`（深链）、`sousou-admin/src/{lib.rs,feed.js}`（点赞/结果打开）、`sousou-storage/{memory,pg_redis}.rs`（`record_click` / `record_impressions` 及必要事件字段）、`sousou-algo/src/{pipeline,quality}.rs`（消费口径；本项不改公式）、`docs/traffic-conversion-contract.md`、`README.md` / `deploy/README.md`、相关测试。
- **实施结果（2026-12-23，主体完成）**：
  - 配置核对项已落到 `README.md`、`deploy/README.md`、`docs/sub-bot-contract.md` 与克隆 Bot 使用规则：系统 Bot 逐个在 @BotFather 核对，克隆 Bot 由所有者自行开启；明确未开启 `/setinlinefeedback` 时 `chosen_inline_result` 不回传、Inline 选中为 0，不是统计漏报。BotFather 状态无法由 Bot API 查询或自动设置，需运营者手动核对。
  - `sousou-core::traffic` 新增语义常量 `inline_chosen` / `miniapp_like` / `ad_click`，保留 `bot_start + surface=deep_link` 作为深链点击/到达的可观测证据（不伪造独立点击）；新增 `summarize_traffic_funnel` 按 surface 与语义聚合，输出自然结果、广告、逐面计数。
  - `sousou-bot` Inline 选中改记 `inline_chosen`（`surface=inline_query`）；`sousou-admin` 点赞改记 `miniapp_like`、广告令牌跳转/打开改记 `ad_click`；`sousou-storage` 广告点击快照只统计 `ad_click`；`sousou-core::user` 为新语义保留原有学习权重，不改评分公式。
  - 后台 `/api/admin/analytics` 漏斗拆为：自然结果 `search_results` 的 `served/impression`（直链点击 `click_observable=false`、`click_rate=null`）、广告口径 `ads.impressions/ads.clicks`、`inline_chosen`、`miniapp_like`、`ad_click`、`deep_link_click` 与 `surfaces` 明细；Dashboard 改为按可观测口径展示，不再把筛选回调/点赞/广告曝光混入自然结果点击率。
  - 验证：core `traffic::funnel_tests`、`user` 新语义权重测试、bot `rules_include_brand_and_limit`、server `analytics_funnel_keeps_surface_and_event_semantics_separate`、`webapp_like_records_miniapp_like_semantics_not_click`、`keyword_rank_click_redirect_records_event_and_never_open_redirects` 定向通过；`cargo check --workspace`、`cargo test --workspace` 全绿，后台 Dashboard JS 通过 `node --experimental-default-type=module --check`。
  - **可选子项实施（2026-12-23 完成）**：
    - `sousou-core::traffic` 新增 `TRAFFIC_EVENT_MINAPP_RESULT_OPEN = "miniapp_result_open"` 与 `TrafficSurfaceMetrics.miniapp_result_opens` / `total_miniapp_result_opens()`；`user.rs` 中该事件学习权重为 0，不进入画像/评分/已看状态，不改 `doc.clicks`。
    - `sousou-admin` 新增 `POST /api/search/result-open`（签名 initData 鉴权、`task_id` 存在且归属该用户、`doc_id` 存在、`surface=miniapp_result`、`target=doc`、`user+task+doc` 幂等）；`feed.js` 在 `openResultLink()` 直开前以 `fetch(keepalive:true)` 上报、错误静默且不 `await`，不改变直开行为。
    - 后台 analytics 暴露 `miniapp_result_open`，Dashboard 新增独立「MiniApp 结果打开」指标；`docs/traffic-conversion-contract.md` 明确它不是 Telegram 到达证明、不是中转点击、不进自然结果 `click_rate`，Bot 原帖点击仍不可观测。无迁移。
    - 验证：core funnel/user、server `miniapp_result_open_is_exact_idempotent_and_not_click`、analytics 口径回归；`feed.js` 语法检查；全仓 `cargo check --workspace` / `cargo test --workspace`。**不改默认搜索/排序、评分公式与四榜。**

## 3. 建议实施顺序

1. **RI-01**（入口小修，风险低，先补统一入口契约）
2. **RI-08 ✅**（配置核对、事件口径拆分与 MiniApp 结果打开上报均已完成；自然结果直链零中转）
3. **RI-02 ✅**（适配器健康/熔断，已完成；后续采集与通知稳定性的共同底座）
4. **RI-03 ✅**（增量同步缺口回填与变更缓冲，已完成；不改变 Bot API 路径）
5. **RI-04 ✅**（AnalyzerProfile 与固定回归集基准已落地；默认仍 jieba_v1，待扩展评测后再议切换）
6. **RI-05 ✅**（主体级 `IndexStatsPort` 与 DB↔词法索引只读对账已落地；无 schema 迁移）
7. **RI-06 ✅**（供需趋势契约、真实分母与版本化 TermGroup 已落地；内置只读 v1，未接排序）
8. **RI-07 ✅**（短消息打分离线对照完成；默认 ScoringPolicy 未改，待真实回放后再议是否立项线上变体）

## 4. 明确不采纳（防止后续重复讨论）

| 不采纳 | 原因 |
|---|---|
| TG-Radar 单进程 asyncio / 动态插件热加载 / `admin_jobs` | 与 Sousou 多节点、编译期静态分派、既有 `bot_jobs` + 租约 + 发布锁冲突；已有更强实现 |
| tg_searcher 的 Whoosh 语法、单机内存分页、逐条 commit、本地状态 | 源码实际不支持其 README 声称的 `AND/OR/NOT/通配符`；且单机形态不符合多节点与快照/游标契约 |
| tg-keyword-trends 用 Telegram 原生搜索、`max-min+1` 估算总量 | 不能替代自建索引；估算不是统计真值；与需求侧热搜不能混用 |
| Chinses-search-for-TG 的 SQLite `LIKE`、频道元信息与消息混表、存储频道转发链接、伪断点续传、自动加频道 | 无分词/无相关性/会截断，数据模型混表，链接非原帖，不能恢复任务，存在合规风险 |
| 用参考项目替代现有 `QueryParser` / `DocMapping` / `pending_deletes` / `SearchSnapshot` / 共享 catalog / 通知层 | 这些方向 Sousou 已更完整，回退会破坏既有基线与多节点契约 |

## 5. 参考来源与证据

- `tg_searcher`：单机 Tantivy 搜索 Bot；重点核实 `crates/tantivy-analyzer-icu`、`crates/tg-searcher-index/src/lib.rs`、`src/backend.rs`（补拉/缺口/删除缓冲）与测试（172 个测试注解）；MIT。
- `TG-Radar` 与 `TG-Radar-Plugins`：单进程监控运行时；重点核实规则编译、`admin_jobs`、插件熔断/健康检查；主仓库 5 个测试，仓库内无 `LICENSE` 文件。
- `tg-keyword-trends`：Telegram 原生搜索趋势分析 CLI；重点核实 `plotting.py`（分母为命中消息 ID 跨度估算）与输入/下载/报告模块；仓库内无 `LICENSE` 文件。
- `Chinses-search-for-TG`：SQLite `LIKE` 的频道收集 + 搜索群 Demo；重点核实 `extractor.py`、`database.py`、`search.py`、`crawler.py`、`bot.py`；无自动化测试（仅脚本内演示函数）、无 `LICENSE` 文件。
- `maotan` 上游（`ranyu696/maotan`）：重点核实 README「BotFather 手动设置」的 `/setinlinefeedback` 说明，以及 `crates/sousou-bot/src/handlers.rs` 的 `handle_chosen_inline_result` / `record_click` 用法；仅覆盖 Inline 结果选中，不代表普通直链点击可观测。

> 以上证据仅用于说明取舍；落地时以 Sousou 自己的代码、契约和验收基线为准。
