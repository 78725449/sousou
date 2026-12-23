# Project State

> 状态板：当前阶段、本轮范围、未决决策、已知技术债、验证入口、下一步。
> 新会话/新代理接手顺序：个人规则 → 项目 `AGENTS.md` → 本文件 → 最近提交。

## 当前阶段

建设期（后台运营能力收敛 + 数据/状态契约统一）。

## 当前目标

- **长期架构**：见 `docs/architecture-target.md`。以领域模型为根、Pipeline 为执行编排、Adapter 为接入；从 Node 0 开始即按多节点可扩展设计（采集/索引/搜索/推荐/通知）。
- 后台四页（频道群组 / 内容索引 / 收录审核 / 处置风险）与四榜共用同一套状态、标记、单元格契约。
- 全局可见性状态只有两态：`已索引 / 已隐藏`；但主体总开关与单条索引开关分离，主体开关不覆盖单条状态。
- 管理后台是数据面：全量内容入库留痕；索引开关不锁死；四榜/质量评分本轮保持现状。

## 已完成（最近）

- **Bot 发现页反馈按钮收口（2026-12-23 完成）**：`render_discover_categories` 移除「👎 标题」推荐反馈按钮行与 `a:discover.feedback` 回调；保留实体曝光事件、`not_interested` 事件/过滤模型、MiniApp 上报接口与后台指标；测试断言改为「无反馈按钮」；契约见 `docs/discover-more-slot-contract.md`。
- **兼容尾巴收口（2026-12-23 完成）**：新增迁移 `0060_retire_page_menu_kind.sql`（历史 `page` 菜单节点转 `builtin` + `payload.page='help'`）；后台 schema、选择器、模板校验与新建/编辑 API 移除 `page` kind（Bot 渲染层保留旧节点兜底）；`docs/bot-menu-contract.md` 明确旧 `s|` 回调为唯一外部边界；四榜两套口径与候选大文件拆分列入「下一步深研待核」；测试补充 `kind='page'` 新建被拒。
- **阶段收尾基线清理（2026-12-23 完成）**：删除仓库根 3 个 0 字节杂物；提交 RI-01~RI-08 与后台收口阶段基线；按当前实现修订 `architecture-target.md`（阶段 2/7 状态、§10 端口清单）、`admin-navigation.md`、`ranking-board-contract.md`、`submission-review-flow.md`、`ranking-algorithms-design.md`；`pipeline-rollout-plan.md` 标注归档；`tech-debt.md` 重排为「待适配 / 挂起 / 已知边界 / 已关闭归档」（关闭 TD-010/TD-013、纠正 TD-004、TD-007 口径改为 F 档）；历史审计文档移入 `docs/archive/`；清理未使用依赖与死字段。全仓 `cargo check --workspace` / `cargo test --workspace` 与 JS 语法检查通过。

- **RI-08 可选子项：MiniApp 结果打开上报（2026-12-23 完成）**：`sousou-core::traffic` 新增 `TRAFFIC_EVENT_MINAPP_RESULT_OPEN` 与 `miniapp_result_opens` 聚合；`sousou-admin` 新增 `POST /api/search/result-open`（签名 initData 用户、任务归属校验、文档存在性、`user+task+doc` 幂等、`surface=miniapp_result`），`feed.js` 在直开前用 `fetch(keepalive:true)` 上报且失败静默、不阻塞、不改直开/不加中转；后台 analytics 与 Dashboard 新增独立指标；该事件学习权重为 0，不改 `doc.clicks`、已看/画像/评分/排序。契约同步到 `docs/traffic-conversion-contract.md`；验证：core funnel/user、server 鉴权/幂等/不写 click/任务时间线测试、analytics 口径回归、`feed.js` 语法与全仓 `cargo check --workspace` / `cargo test --workspace` 全绿。
- **RI-07 短消息打分对照实验（2026-12-23 离线完成）**：`sousou-algo::scoring_experiment` 定义 `ScoringExperimentMode`（`SOUSOU_SCORING_EXPERIMENT=current_bm25|short_message_const_idf`，默认 `current_bm25`）、固定 7 文档/4 查询、`rank_const_idf`（手算 IDF + 字段 boost，无 tf 饱和/长度归一化）与报告构建（Recall@2 / MRR / differences / rank_movements / short-long 汇总）；`sousou-index::scoring_experiment_bench` + 示例用真实 Tantivy 默认 BM25/字段 boost 检索并对照同候选集 ConstScore+IDF。固定样本 BM25 Recall@2 0.75 / MRR 0.8333，ConstScore+IDF 1.00 / 1.0000，2 条查询 top-2 不同（报告 `scripts/runtime/2026-12-23-ri07/ri07-scoring-experiment.json`）。默认 `ScoringPolicy`、Tantivy BM25、字段 boost、评分/四榜/video 基线未改，未接入线上；契约见 `docs/scoring-experiment.md`。验证：algo 单测、index 真实 BM25 契约回归、示例运行与全仓 `cargo check --workspace`、`cargo test --workspace` 全绿。
- **RI-06 供需趋势指标与 TermGroup 词族（2026-12-23 完成）**：`sousou-core::trend` 定义 `TrendWindow` / `TrendMetric` / `TrendReport` 与版本化 `TermGroup` / `TermGroupRegistry`（内置只读 v1：规范词、别名、翻译、转写、语言/文字、版本、来源；`controlled_expand`/`seed_terms` 不自动注入查询）；每项指标携带分子/分母/样本量/时间窗/来源/公式版本，需求与供给分区。需求侧来自 `search_logs` 非空查询，供给侧来自 `indexed_documents`（`status=indexed`、排除主体卡片，真实文档/主体分母），不使用 `max-min+1`。`StorageRepository::search_term_counts` / `content_term_counts` Memory/PG 实现（无迁移）；`GET /api/admin/trends` 与 Dashboard 按需面板只读展示；不改现有热搜榜、搜索/排序、视频基线与结果卡。验证：core/storage/server 定向测试与全仓 `cargo check --workspace`、`cargo test --workspace` 全绿；JS 语法检查通过。契约见 `docs/trend-metrics.md`。
- **RI-05 主体级索引统计与对账（2026-12-23 完成）**：`sousou-core::index_stats` 定义 `PeerIndexStats` / `PeerDocumentStats` / `PeerIndexReconcile` / `IndexReconcileReport` 与纯函数对账/分片合并；`sousou-index::ports::IndexStatsPort` 由 `TantivyLexicalIndex`（倒排词典 + `Count` + `posted_at` fast field Top-1，仅每主体回读一条 stored payload）、`ShardedLexicalIndex`、`HttpRemoteLexicalIndex`（`/api/index/lexical/stats`）实现；`SearchEngine::peer_index_stats` / `reconcile_peer_index` 接入，`StorageRepository::peer_document_stats` Memory/PG 双后端（无迁移）；后台新增 `GET /api/admin/index/reconcile` 与 Dashboard 按需对账面板（只读、不自动修复）。验证：core/storage/index/server 定向测试与全仓 `cargo check --workspace`、`cargo test --workspace` 全绿；2,000 文档/20 主体本地基线约 8–9 ms。契约见 `docs/index-stats.md`。
- **RI-04 AnalyzerProfile 多语言分词适配器（2026-12-23 实验 profile 落地，默认未切换）**：`sousou-core::index_contract` 新增 `AnalyzerProfileSpec` / `resolve_analyzer_profile` / `DocMapping::for_analyzer`（`jieba_v1` mapping v5、`multilingual_v1` mapping v6，`SOUSOU_ANALYZER_PROFILE` 选择，非法回退默认）；`sousou-index::analyzer` 新增 `AnalyzerAdapter`、`JiebaV1Analyzer`（逐 token 保持旧行为）、`MultilingualV1Analyzer`（纯 Rust NFKD/去变音符/Unicode 小写 + CJK bigram/unigram，未引入 ICU 原生依赖）与 `TantivyAnalyzer`；索引按 profile 注册 tokenizer、映射版本和独立派生目录，默认路径与行为不变；边界：实验 profile 独立空目录，存量回填尚未接后台/CLI 自动入口，原文精确偏移与大规模延迟待验；新增固定 9 文档/12 查询基准与 `analyzer_profile_contract` 回归测试，实测 Recall@5 0.4615→1.0000、MRR 0.5000→0.9583（jieba→multilingual；延迟/体积仅本机样本）。验证：core/index 定向测试与全仓 `cargo check --workspace`、`cargo test --workspace` 全绿。契约见 `docs/analyzer-profiles.md`。
- **RI-03 增量同步：缺口回填与变更缓冲（2026-12-23 完成）**：`sousou-core::incremental_sync` 定义 `CrawlGap` / `CrawlSyncChange` 与缺口检测/合并/收窄/覆盖层；`CrawlCheckpoint` 增加 `pending_gaps`，迁移 `0059_crawl_incremental_sync.sql` 新增 `crawl_sync_changes` 缓冲表；WebMirror 新增 `crawl_backfill` / `FetchInput::PublicBackfill`，调度器刷新发现缺口后做有界 `?before=` 回填；发布前应用删除/编辑覆盖层、发布后按 id 回放，`source_deleted` 墓碑优先且 `RuleDocProcessor` 保持隐藏不复活；`upsert_crawl_checkpoint` / `finalize_publish` 增加 `TaskLease` 围栏；Bot API 路径未改。当前实接 WebMirror，MTProto 实时 update 监听未新增，共享缓冲入口已就绪。验证：core/storage/crawler/WebMirror 定向测试与 `cargo check --workspace`、`cargo test --workspace` 全绿。契约见 `docs/incremental-sync.md`。
- **RI-02 适配器健康与熔断契约（2026-12-23 完成）**：新增 `sousou-core::adapter_health`（三态状态机、策略/环境变量、`AdapterUnavailable` 映射）与 `migrations/0058_adapter_health.sql`；`StorageRepository` 五个共享端口由 Memory/PG 原子实现（PG 行锁，多节点冷却后单探针、租约接管、人工 reset 保留累计）；`SourceRegistry` / `FetchRegistry` 通过 `with_health` 接入统一门控，`ThreeChannelCrawler` 注入生产策略，`run_discovery_cycle` 熔断跳过计入 `skipped` 且不阻断其它适配器；后台新增适配器健康查看/人工恢复接口、Dashboard 面板与 `adapter_health.reset` 审计；`/api/metrics` 公开指标脱敏（仅状态摘要与 `last_error_present`）。验证：core/storage（Memory 实跑；PostgreSQL 条件双后端用例已就绪）/crawler/server 定向测试及 `cargo check --workspace`、`cargo test --workspace` 全绿。契约见 `docs/adapter-health.md`。
- **RI-08 点击反馈口径与覆盖补齐（2026-12-23 主体完成）**：`sousou-core::traffic` 新增 `inline_chosen` / `miniapp_like` / `ad_click` 语义与 `summarize_traffic_funnel`；自然搜索漏斗只统计 `surface=search_results` 的 `served/impression`（直链 `click_observable=false`、`click_rate=null`），广告曝光/点击独立成对，深链到达用 `bot_start + surface=deep_link` 观测并输出逐面计数；Inline 选中、MiniApp 点赞、广告令牌跳转/打开分别写新语义事件，存储广告快照只统计 `ad_click`；后台 analytics 与 Dashboard 按可观测口径展示；README / deploy / 克隆 Bot 使用规则 / traffic 契约补齐 `/setinlinefeedback` 人工核对指引。评分公式与 `doc.clicks/doc.impressions` 学习信号不变；MiniApp 结果打开上报可选子项已于 2026-12-23 完成（`miniapp_result_open` 独立语义，不改点击率/学习信号）。新增 core funnel/user、server analytics/点赞/广告跳转测试；验证：`cargo check --workspace`、`cargo test --workspace` 全绿。
- **RI-01 入口链接归一化与多候选扇出（2026-12-23 完成）**：`sousou-core::source` 统一解析明文 + `MessageEntity` 实体 URL（`text_link` / `url`），公开用户名小写归一化、邀请 hash 保留大小写、消息内按规范目标去重；`DiscoveryRequest` 增加 `entity_urls` 并接入 `TextLinkSource`；`sousou-bot` `/submit` 支持隐藏链接与一条消息多候选逐个走既有审核申请 + 采集入队（单消息上限 10 个，重复目标幂等），同时修复群内 `/submit` 无参数提交当前群；`sousou-crawler` `SnowballTarget::parse_single` 与 `extract_snowball_targets` 的 Telegram 部分委托统一解析。新增 core source / bot link entry / crawler discovery+queue 回归测试；验证：`cargo check --workspace`、`cargo test --workspace` 全绿。详见 `docs/reference-inspiration-plan-2026-12-23.md` §RI-01。
- **E01 ProductSurface / 共享产品流水线配置（2026-12-22 完成）**：新增 `sousou-core::product_pipeline`：`ProductSurface`（Search / BotDiscoveryEntity / MiniAppCategoryKeyword / BotCategoryKeyword / DailyDigest / AdminCloneBots）、`ProductPipelineConfig`（统一页大小、D/E/F/G 配额、已看/同主体疲劳、召回窗口、来源与 SideEffect 超时、游标 TTL/上限）与 `ProductPipelineReport` / `PipelineDegradation` / `PipelineStageMetric`。搜索 `HomeMixerPipeline` 删除本地 `SearchPipelineConfig` 并改用共享配置；Bot 发现页、MiniApp 分类关键词、日报均输出同一报告与降级语义，阶段统计统一进 `PipelineMetrics.report` / 分类 API `pipeline` 字段；`discovery` 删除 `DiscoverySurface`、`DiscoverySlotConfig`、`DiscoveryFatiguePolicy`。验证：`product_pipeline` / `discovery` / `digest` / `sousou-algo` / `sousou-bot` / `admin_console` 定向回归与全仓测试通过。
- **E02 SideEffect 同步 / 异步分层（2026-12-22 完成）**：新增 `sousou-core::side_effect`（`SideEffectKind` 分类：曝光计数/搜索日志 Sync，流量事件/热词分类投票 Deferred；`SideEffectPort` 端口；`SearchSideEffectBatch` 持久化批次）。`HomeMixerPipeline` 默认注入 `SideEffectSink` 可替换，请求级超时（`SIDE_EFFECT_TIMEOUT_MS` 默认 100ms）与同步写入超时（`SIDE_EFFECT_SYNC_TIMEOUT_MS` 默认 50ms）失败均不阻断响应并记录指标；重型批次复用 `bot_jobs` 持久化队列（`__sousou_side_effects__` / `search_side_effect`）由 server 独立 worker 消费，失败保留 `last_error` 并最多重试 3 次。`SystemMetrics.side_effect` 暴露队列/失败/重试状态，`/api/metrics` 与后台 overview 可见。验证：core 分类单测、algo 超时降级单测、storage `side_effect_queue` 延迟落库/重试/指标测试、集成搜索异步 drain 回归；全仓测试通过。
- **E04 通知资格链（2026-12-22 完成）**：新增 `sousou-core::notify` 统一事件入口 `NotifyEvent` / `enqueue_notify_event`（事件 → 偏好 / 去重 / 频控 / 静默 → `bot_jobs`），所有 admin / crawler / bot / digest 调用方改走事件入口，不再直接写 notify job。策略注册表：`daily_digest` 为 Digest（必须订阅、遵守 `notifications_enabled`、每日 1 条、最小间隔 20h、23:00–09:00 北京时间静默延后）；现有账号/交易/审核通知为 Transactional（关键通知直达，只做事件身份去重）。`UserPreference` 新增 `notifications_enabled`（默认 true，迁移 `0057_notification_preferences.sql`，Memory/PG + MiniApp 偏好接口）；`StorageRepository` 新增去重存在性与按模板频控计数（Memory/PG）。模板渲染仍复用现有 `notify_templates` 与发送 worker，不新建通知通道。验证：core 策略/静默单测、`notification_chain` 退订/去重/频控/静默/关键通知测试、偏好接口往返测试；全仓测试通过。
- **C03 日报曝光 / 点击回写（2026-12-22 完成）**：日报继续复用 `bot_jobs(kind=notify)` + 可编辑模板；入队时记 `served`（surface=`daily_digest`，按用户+日去重）；`build_daily_digest` 保留推荐主体元数据，`build_digest_buttons` 通过 `TrafficLinkBuilder` 生成热词搜索深链与推荐主体承接卡深链按钮（Telegram 内联键盘），新增 `TrafficPurpose::DailyDigest`；`/start` 记录 `bot_start`（打开）与 `digest_click_event` 精确 `click`（surface=`daily_digest`、placement=`digest_hot`/`digest_recommended`），热词复用既有搜索、推荐主体复用承接卡；统一 `traffic_tokens`/`traffic_events`，不建平行事件库。验证：core `digest_click_event` 单测、`admin_console` 日报按钮/令牌/served/幂等测试；全仓测试通过。
- **B01/B03 共享 Catalog + SearchPlan 剪枝 + 远程 Leaf（2026-12-22 完成）**：`IndexSplit` 完整元数据（time_range/tags/node_id/mapping_uid/delete_opstamp）；`LocalIndexCatalog` 累计摘要 + 持久化失败可观测/重试（`CatalogPersistStats` 进 `/api/metrics.index_catalog` 与后台 overview）；新增 `0056_shared_index_catalog.sql` 与 Memory/PG 共享 catalog 三方法，`SearchEngine` 在启动/发布/删除/隐藏恢复/重投影/重建后同步 active split；`SplitPruneFilter`/`matches_prune`/`select_splits` 从既有 `category_filter`/`facets.kind`/`branch_filter` 推导标签剪枝并支持时间/来源/节点/版本，缺失元数据保守保留；`SearchPlan::from_catalog` 生成候选 split、每 leaf 预算 `ceil(total/n)`、剪枝计数与快照世代，`candidate_leaves` 用 `node_id/split_id` 唯一路由键；新增 `RemoteLeafRequest`/`RemoteLeafClient` 端口，`PinnedSearchCoordinator::gather_catalog_with_plan` 并行路由本地 lexical 快照与远程 leaf（未配置/失败/超时 fail-open），root 按 doc_id 合并 partial top-K，主链附带本地向量辅助源、备份链只走词法；`HomeMixerPipeline` 优先读共享 catalog，catalog 为空/失败回退本地计划。验证：core 剪枝与预算单测、catalog 元数据/持久化故障恢复单测、storage `shared_index_catalog` 双节点聚合、pipeline 远程 stub 合并/fail-open、publish_pipeline 发布/隐藏恢复同步、admin_console 指标；全仓测试通过。
- **D04 入库 DocProcessor 模块化（2026-12-22 完成）**：新增 `sousou-index/src/doc_processor.rs`（`DocProcessor` 端口 + `RuleDocProcessor` + `ProcessedDocument` / `ProcessDecision` / `DocProcessStats`）；`SearchEngine` 持有 `processor: Arc<dyn DocProcessor>`，`store_document` 只做编排（调用处理器 → 主体级安全升级 → 标注/文档落表 → 按决策交给索引提交），原内联门禁/事实富化/标注投影/IndexPolicy 逻辑移入处理器且规则标注仍只算一次；新增 `DocProcessMetrics` 随 `PublishRunSummary.processor` 累计进 `IngestMetrics.processor`（`/api/metrics`、后台 overview 可见）。验证：doc_processor 单测 + 现有 curation/golden 回归 + admin overview processor 指标断言，`cargo test --workspace` 全绿。
- **D03 多节点共享限速 / 任务租约 / 角色拆分（2026-12-22 完成）**：`TaskLease` 类型化贯穿 claim/renew/complete、调度器与 Agent API；新增 `RateLimitBudget` 领域结构与迁移 `0055_rate_limit_budget.sql` + Memory/PG 共享实现（原子租约、过期接管、usage owner 围栏、冷却/flood wait、日计数）。`MtprotoAccountPool` 异步领取前合并共享账号与预算状态，跨节点共享账号独占、cooldown、flood wait、similar 间距/日配额；关键词采集周期用共享预算键互斥。新增 `NodeRoleSet` / `NodeStartPlan`（ingress / crawler / curator / indexer / searcher / scheduler / notifier，`SOUSOU_NODE_ROLES` 默认全角色），服务器按角色启停采集/周期/HTTP；Bot 运行时拆开 ingress 更新处理与 notifier 出站 job worker（notifier-only 不轮询不改资料）。共享原始 Update 队列完成评估（`docs/bot-update-queue-evaluation.md`，单 Token 单消费者下暂不造表，记录触发条件与前置）。验证：node_roles 单测、`rate_limit_budget.rs` 双节点测试、TaskLease 租约测试、`cargo test --workspace` 全绿。
- **D01 数据源适配器与第三方关键词采集核心（2026-12-22 完成）**：`CrawlSource` 类型化到 `CrawlTask.source` / `DiscoveryLink.source`，新增 `CrawlTask.meta`（keyword/provider/discovery_link_id）与 `discovery_links.provider`（迁移 `0054_discovery_adapter.sql`）；调度器拆分任务来源与审核结论来源。`SourceAdapter` + `SourceRegistry` 注册文本导入、雪球、相似频道、关键词搜索引擎（HTTP 模板）、第三方搜索群 / 第三方搜索 Bot（MTProto executor 租约发关键词、解析正文/按钮/callback 翻页）；雪球与相似频道候选写候选池并立即入队，关键词采集按 `app_settings.discovery_sources` 配置（默认关闭）从 seed_keywords + 7 天热搜 + 关键词库选词、冷却、自动/手动 harvest，保留来源与关键词元数据；后台新增 `GET/POST /api/admin/discovery/sources` 与 `POST /api/admin/discovery/run`。验证：core/crawler/server 新增适配器、解析、候选→任务、配置校验测试，`cargo test --workspace` 全绿。
- **D01 抓取执行通道适配器统一（2026-12-22 完成）**：新增 `sousou-crawler::fetch_adapter`：`FetchChannel`（WebMirror / MTProto 邀请 / 文章 / Bot 增量）、`FetchInput` / `FetchOutput`、`FetchAdapter` 端口与 `FetchRegistry` 编译期注册表；调度器改为只解析目标、决定阶段与通过注册表抓取，不再直接调用 WebMirror、MTProto 邀请或文章抽取器。`WebMirrorFetchAdapter` 统一首屏/历史两阶段，`MtprotoInviteFetchAdapter` 负责私密邀请加入，`ArticleFetchAdapter` 负责 Telegraph 抽取；`sousou-bot::collector::BotIncrementalFetchAdapter` 用同一端口承接 Bot 增量文档。验证：crawler 46 项（含通道路由/不匹配请求/缺失 seed/输出形状契约）、sousou-bot 90 项（含 Bot 增量契约）；全仓测试通过。
- **E03 大文件分层拆解（2026-12-23 完成）**：`sousou-admin/src/console.rs` 已按用例拆至 `console/*`（路由/共享 helper 入口约 525 行）；`sousou-bot/src/handlers.rs` 收敛为 91 行入口/导出层，核心消息入口拆至 `handlers/message.rs`、运行时上下文与回复键盘拆至 `handlers/runtime.rs`，其余按 `ad_order` / `preview` / `membership` / `commands` / `flows` / `inline` / `orchestrator` 分模块，回归测试移至 `handlers/tests.rs`；`sousou-admin/src/admin/admin.js` 收敛为 4 行入口，拆为 `admin/js/core.js`、`navigation.js`、`shell.js` 与 `admin/js/views/*.js`（dashboard / ads / finance / users / collection / rules / ranking / system / bot_menu / bots），后台新增白名单模块路由 `/admin/js/{*path}`，保持 CSP/Trusted Types、原路由与交互契约不变。验证：`cargo test --workspace` 全绿；全部前端 JS 通过 `node --check` 与 ESM link；Playwright/Edge 逐页加载 34 个后台 section、overview/collection 刷新及收录审核抽屉，无脚本错误（仅支付未启用时 `/api/payments/providers` 预期 503）；`/api/health` ok。
- **B06 fast field / 业务查询与 facet 收口（2026-12-23 完成）**：`DocMapping` 升级至 v5，`category` / `tier` / `language` 新增强制 fast field，`published_at` / `source_peer_id` 纳入 taxonomy fast-field 注册；写入投影按 `doc_kind.branch()` 生成 category（channel/group/bot/content）、tier（D/E/F/G/none 大写）与轻量语言检测（zh/ru/en/unknown）。`SearchRequest` 支持 `after`/`before` 时间范围与 category/tier/language facet 过滤；`TantivyLexicalIndex` 支持 phrase / exclude / range 查询和本地 fast-field facet 聚合计数；`LexicalIndex` 端口新增可选 `facet_counts`；后台新增白名单接口 `GET /api/admin/index/facets?field=category|doc_kind|media_kind|tier|language|risk_tags|has_media`。验证：core `DocMapping v5` 契约与 taxonomy 注册单测、index phrase/exclude/range/facet 单测、`admin_console` facet 接口鉴权/白名单/计数断言；全仓测试通过。
- **B13 搜索管线可插拔端口（2026-12-23 完成）**：`HomeMixerPipeline` 新增 `FeatureHydrator`（默认 `DefaultFeatureHydrator` = 现有 `FeatureProvider`）、`DiversityPolicy`（默认 `DefaultDiversityPolicy` = SimHash/视频指纹折叠 + debunch）与 `Rescorer` 链（默认空）；`ScoringPolicy::rank` 在排序前调用 rescorer 并同步 `ScoreBreakdown.final_score`，`SlotPolicy::materialize_with_diversity` 按策略折叠与重排；既有默认行为与 golden 保持一致。验证：`pipeline::tests::pluggable_rescorer_diversity_and_feature_hydrator_keep_default_golden` + 全仓测试通过。契约见 `docs/pipeline-ports.md`。
- **B12 物理 IndexSplit / 分片词法索引（2026-12-23 完成）**：新增 `SOUSOU_LEXICAL_SHARDS`（默认 1，1..=64）与 `ShardedLexicalIndex`；每 shard 独立 Tantivy 目录 + `catalog.json` + 独立 `IndexSplit`（`shard_id`、`sousou_lexical:shard-i:generation`）；`IndexCatalog.active_splits` 聚合多 active split，Memory/PG 共享 catalog 展开多个 split；`CandidateSource/CandidateSnapshot` 增加 `retrieve_split`，本地 SearchPlan 按 split_id 只查对应 shard，remote leaf 也按 split_id 路由；`ShardedLexicalIndex` 实现异步 `LexicalIndex`（FNV-1a 分片写入、跨 shard 删除、catalog/facet/janitor 汇总）与 `CandidateSource`（整源 fan-out 合并）；默认 1 shard 完全保持旧行为。验证：`crates/sousou-index/tests/sharded_split.rs`（2 shard 发布、共享 catalog、split 级路由、跨 shard 删除、`SearchEngine::initialize` 配置接线）与全仓测试通过。契约见 `docs/physical-splits.md`。
- **B11 索引生命周期 / Retention Janitor（2026-12-23 完成）**：新增 `RetentionPolicy` / `IndexJanitorReport` 契约与 `LexicalIndex::run_janitor` 端口；本地 Tantivy 执行到期删除物理清理 + `LocalIndexCatalog::prune_history`，远端 indexer 通过 `POST /api/index/lexical/janitor` 代理；新增 `SearchEngine::run_index_janitor`（执行后同步共享 catalog）；scheduler 角色按 `INDEX_JANITOR_INTERVAL_SECS`（默认 300s）和 `INDEX_CATALOG_HISTORY_LIMIT`（默认 20）周期运行。验证：catalog 历史裁剪持久化测试、Tantivy janitor 测试、remote indexer janitor 端到端测试与全仓测试通过。契约见 `docs/index-lifecycle.md`。
- **B10 多节点闭环验证（2026-12-23 完成）**：新增 `crates/sousou-server/tests/multi_node_topology.rs`：两个真实 HTTP leaf（node-a / node-b）+ writer 经 `SOUSOU_REMOTE_INDEXER_URL` 写入 node-a + root 通过 `SOUSOU_REMOTE_LEAVES` fan-out 两叶合并；覆盖同一 doc 并发重复写入幂等、跨 leaf 去重与真实 HTTP 读写闭环。内部 leaf/indexer 路由统一挂载 32 MiB body limit，支持批量索引请求。`cargo test --workspace` 全绿。
- **B09 真实远端 Lexical Indexer HTTP 写路径（2026-12-23 完成）**：`LexicalIndex` 端口异步化（`#[async_trait]`）；新增 `RemoteIndexerUpsertRequest` / `RemoteIndexerRemoveRequest` / `RemoteIndexerReply` / `RemoteFacetReply` 与 `HttpRemoteLexicalIndex`，按 `SOUSOU_REMOTE_INDEXER_URL` 将 docs-only / projected 批量写入、删除、catalog、facet 代理到 `/api/index/lexical/*`；后台新增 `sousou-admin/src/indexer.rs`（内部 token 鉴权、写入/删除后 `sync_shared_catalog_now`）；`SearchEngine::initialize` 自动以远端 indexer 作为 lexical port。验证：`crates/sousou-server/tests/remote_indexer.rs` 真实 HTTP 写入/catalog 同步/删除/401，core 配置与 B02 端口契约随异步化通过。契约见 `docs/remote-indexer.md`。`cargo test --workspace` 全绿。
- **B08 真实远端 Leaf HTTP 检索链路（2026-12-23 完成）**：新增 `RemoteLeafCall` / `RemoteLeafReply` / `RemoteLeafPeer` 与 `SOUSOU_REMOTE_LEAVES` / `SOUSOU_LEAF_TOKEN` 配置；`HttpRemoteLeafClient` 按 `node_id -> base_url` 路由远程 split；后台新增 `POST /api/index/leaf/retrieve`（独立 leaf token 鉴权、limit/index 校验、generation 冲突返回 409）；leaf 侧复用本地词法快照返回候选，root 仍做特征过滤、评分、槽位与分页；新增 `crates/sousou-server/tests/remote_leaf.rs` 做真实 HTTP fan-out、鉴权与 generation 冲突端到端验证。契约见 `docs/remote-leaf.md`。`cargo test --workspace` 全绿。
- **B02 索引读写端口契约收口（2026-12-23 完成）**：`SearchEngine::from_ports` 成为本地与远端索引适配的统一构造入口，可注入 `LexicalIndex` / `VectorIndex` / `CandidateSource` / `RemoteLeafClient`；本地初始化委托该入口；新增 `crates/sousou-index/tests/port_contract.rs`，用远端 indexer/vector stub 验证写入、投影批量写、向量写入、删除都经端口生效；远程 leaf 契约沿用 B03 stub 测试。验证：`cargo test -p sousou-index`（含新增契约测试）全绿。
- **B05 查询成本 / 资源分池 / 过载观测（2026-12-23 完成）**：`QueryCost` 简化成本模型进入 `ProductPipelineConfig` 产物与 `PipelineMetrics`；`QualityFactor` 增加观测/降级/过载计数并保持默认 shadow；新增 `sousou-algo::ResourcePool`，将查询嵌入（`SEARCH_EMBED_CONCURRENCY`，默认 32）与远程 leaf 调用（`SEARCH_REMOTE_LEAF_CONCURRENCY`，默认 16）分成独立资源池（带等待/在飞/最大等待指标），不设全局搜索总闸；`HomeMixerPipeline::runtime_metrics` / `SearchEngine::search_runtime_metrics` 经 `/api/metrics` 与后台总览“搜索资源池”区可观测。验证：core QueryCost/QualityFactor 单测、algo ResourcePool/并发单测、pipeline/remote leaf/query-vector 回归、`admin_console` 指标断言（32 项）、全仓测试全绿；后台总览浏览器无脚本错误。
- **C01 统一可见性策略收口（2026-12-23 完成）**：`VisibilityPolicy` 新增 `VisibilityFlags` 与 `evaluate_peer / evaluate_flags` 决策矩阵，覆盖 Allow / Hide / Downrank / Label / AgeGate 与 reason_codes；搜索过滤消费该策略（Hide/AgeGate 过滤，Downrank/Label 保留），SafeIos / 未成年信号 / 安全门禁 / 隐藏 / 黑名单 / 伪造风险统一判定；发现页实体候选人按同一策略过滤 SafeIos 成人项；Bot 详情卡新增 `build_peer_preview_for(peer_id, profile)`，按同一策略拒绝不可见主体并过滤不合规的帖子与相似频道。验证：core 决策矩阵单测、index 详情策略契约测试、algo/bot 相关回归全通过。
- **C04 发现页显式降级与兜底（2026-12-23 完成）**：Bot 顶部推荐按“榜单 → 热搜关键词 → 固定关键词兜底”执行，`DiscoverRecommendation` 不改变现有布局；榜单读取失败、热词失败与固定兜底分别产生明确 `degraded/reason`；MiniApp 分类接口在分类/热词/元数据读取失败时返回降级标记并回退内置分类；`HotKeywordsData` 携带热点降级状态；统一 `DiscoveryRuntimeMetrics` 经 `/api/metrics`、总览和发现指标接口可观测。验证：bot 降级链/固定兜底单测、admin 分类降级字段与公共 metrics 断言、全仓测试通过。
- **C02 Served 独立层 / 已看去重 / 疲劳 / 多样性与漏斗（2026-12-23 完成）**：`served` 继续覆盖每次结果页下发并与 page-1 `impression` 分离；`record_impressions` 只在 page 1 写入，impression 事件按 task 或用户+日去重；`FeatureProvider` 加载用户 30 天 `UserSeenState`，`ScoringPolicy` 对已看 doc/主体应用 `seen_penalty`/`seen_peer_penalty`，并对未见候选按可配置 `exploration_ratio`/`exploration_boost` 做确定性小比例探索；`SlotPolicy` 对每页执行同主体 debunch，固定 D/E/F/G 配额与广告扣减保持唯一固定位实现；`/api/admin/analytics` 输出 served→impression→click 漏斗，后台总览展示三块漏斗指标。验证：algo debunch/探索/已看疲劳单测、pipeline golden（按 intentional debunch 更新顺序）、全仓测试通过。
- **D02 主体增量采集收口（2026-12-22 完成）**：主体规范身份统一到 `sousou-core::peer_identity::deterministic_peer_id`（Web 镜像 / MTProto / Bot 共用；`doc_id = msg:{peer_id}:{msg_id}`，`AdmissionReview.chat_id` 用主体 ID；Telegram 真实 chat_id 只留在 `GroupSettings`，后台/Bot 按用户名 join 设置）；`SubjectCollector` 状态机 `inactive / active / admin_lost / permission_lost`，`my_chat_member` 写入真实权限快照（`can_*`）并区分加入/升权/降权/移出；仅 Bot 管理员且主体 F/E/D（全量收录）才采集，G 不启动增量；F 完成后调度器自动激活 `active`；失权立即停采并通过统一通知模板 `collector_stopped` 通知群主/频道主；新增 `sousou-bot::collector` 统一承接 `channel_post` / `edited_channel_post` / 群消息 / 编辑群消息（同 doc_id upsert 幂等；群内搜索触发词不归档内容库）。验证：core/bot/storage 新增 collector 测试，`cargo test --workspace` 全绿。后续 D01 抓取通道、D03 共享限速/租约与 D04 入库 DocProcessor 均已收口。
- **B07 发布锁 / 原子 checkpoint / time-to-search（2026-12-22 完成）**：`PublishLock`（跨节点租约，PG 迁移 `0053_publish_lock.sql` + Memory 等价）、`PublishRunSummary` / `IngestMetrics` / `PublishReceipt`；新增 `StorageRepository::{acquire,release,get}_publish_lock / begin_publish / finalize_publish / fail_publish`。采集调度器不再在发布前写 checkpoint，改为 `SearchEngine::publish_documents_with_checkpoint`：入库 → 发布锁 → 词法 commit/catalog 世代 → `finalize_publish` 同事务写 checkpoint + 发布日志 + 阶段指标；失败不推进 checkpoint，重试幂等，向量嵌入在发布提交后尽力补齐。`IngestMetrics` 持久化 batches/docs_received/stored/hidden/searchable/failed、最近发布记录与 time-to-search 样本（sum/count/max + 最近 512 样本）；`SystemMetrics` 增加 `ingest`、crawl 终态计数与 `active_publish_lock`。后台总览新增“采集与发布”区（平均/P95 time-to-search、阶段转化、最近发布、发布锁状态）。验证：`sousou-storage/tests/publish.rs`（并发锁/过期接管/fence、begin 不写 checkpoint、finalize 原子+幂等、fail 不推进、重试）、`sousou-server/tests/publish_pipeline.rs`（到达→可搜 ≥1s、隐藏内容计数、世代、并发两批发布）、`admin_console.rs` overview 与 /api/metrics ingest 字段；`cargo test --workspace` 全绿。

- **B04 搜索快照 / 版本化游标 / 删除宽限期（2026-12-22 完成）**：`SearchRequest.cursor` + `SearchResponse.next_cursor/previous_cursor/page_number/total_pages` 全端替换 `page`（Bot 回调、Inline `next_offset`、MiniApp `feed.js`、`/api/search/explain`、后台模拟器），不留双轨；`sousou-core::search_cursor` 定义 `c1-<16hex>` 版本化游标（version / snapshot_id / generation / sort_key / query_fingerprint / page_size）；`PinnedSearchCoordinator` + `TantivyLexicalSnapshot` 在 writer 锁内钉住 Searcher 与 catalog 世代，`SearchSnapshotStore` 物化完整页（默认 TTL 900s、上限 64 包、有界淘汰），翻页只读快照；`IndexCatalog.pending_deletes` + `TantivyLexicalIndex` 删除宽限期（立即 `is_indexed=0` 隐藏、默认 1200s 且强制 > 游标 TTL 后物理清理、重启保持）；确定性 `(tier, score, doc_id)` tie-break 保留。验证：并发写+删除期间翻页不重不漏、回退同快照、新搜索见写/不见删、旧版本/错查询游标拒绝、删除宽限与快照世代单测。`cargo test --workspace` 全绿。候选窗口仍受 `recall_max`（默认 400）资源预算约束，属 B03/B05 成本调优边界。
- **架构偏差修复第一批（2026-12-22）**：R0 标注层收口完成（GAP-A01~A07：来源优先级守卫；AI / 人工 source 与 peer 标注写入；徽章读 active 标注；事实移出标注表 + 单次规则计算 + 批量 / 事务写；DocMapping v4→v5（`risk_tags` 与 category/tier/language 投影消费） + 人工改标注刷新；五类内容适配器 + AnnotatorRegistry + SubjectProfiler；版本化重打与 retired）。另落 B01 SplitMetadata / catalog 元数据、B02 LexicalIndex / VectorIndex 端口、B03 SearchPlan / LeafSearcher / SearchCoordinator 本地 fan-out、B05 QualityFactor + 查询向量 single-flight、B06 初版 `risk_tags` / 媒体字段查询消费、C01 VisibilityPolicy 初版、C02 `served` 事件层、C03 MiniApp 发现页 served/click 回写、C04 发现页降级状态、C05 热词投票分类、C03 日报 served、D03 Node 角色配置、D01 SourceAdapter 基类、D02 SubjectCollector 权限快照与采集状态 + channel_post 增量入库、admin.js 孤儿文案清理。`cargo test --workspace` 全绿；另落 B04 与 B07（见上）；原 E03 大文件分层拆解已于 2026-12-23 收口（见审计 §5.1）；B06 已收口（2026-12-23，见上）；B08/B09/B10/B11/B12 已落真实远端 searcher HTTP leaf、lexical indexer 写路径、多节点闭环、索引 janitor 与物理 sharded split；其余 P1/P2 与待拍板项见 `docs/architecture-gap-audit-2026-12-22.md` 与总纲。
- **架构偏差全面排查（2026-12-22）**：新增 `docs/architecture-gap-audit-2026-12-22.md`，对照总纲逐层核对代码，列出 28 项偏差（A 标注 7 / B 索引搜索 7 / C 策略反馈 5 / D 采集主体 4 / E 框架文档 5），逐项给出证据、影响与修复完成标准，并重排下一步 R0–R5；同步总纲状态标记（标注层 🟡、阶段 7 🟡）。本轮仅文档，不改代码。
- **防漂移复盘（2026-12-22）**：新增 `docs/archive/drift-review-2026-12-22.md`，记录本次路线漂移的事实回放（摘要 / 富文本、4 个平行过滤字段、自然结果中转 token、P0 被后置、标注层影子契约、文档只追加不维护）、根因、代理错误与固定防漂移机制（开工锚定卡 / 确认句式 / 发散与承诺分轨 / 证据分级 / 收尾漂移检查 / 决策留痕 / 红线测试）。本轮仅文档，不改业务代码。
- **共识固化（2026-12-22 复盘后）**：总纲修订并锁定：① 抄的是每一步的解决方案（收录→初筛→全采→入库→标注→索引→搜索→展示→反馈），参考做法与原有做法作为同一模块基类下的适配器平级，流水线框架即长期架构；② 唯一主体 = 频道/群组（档案袋），内容 = 档案资料，没有外来内容对象；频道/群组链接走初筛（G→全采→F），内容链接归主体打标、规则门禁决定是否索引，已收录主体增量走同一链路；③ 结果卡星索式直链（来源名→频道/群组、清洗截断标题→采集到的内容链接；无正文/摘要/中转；广告仍追踪）；④ 用户面只走既有交互契约（Bot 分类按钮/MiniApp 类型切换），不加平行过滤字段/新界面；⑤ P0-2 提前纳入 SearchPlan/Root/Leaf 本地 fan-out（Node 0 本地，远程只换 adapter），P0-3 改为按资源分池预算 + QualityFactor 自适应降载，P0-7 去掉 Snippet；同步修正 traffic-conversion-contract / annotation-contract / pipeline-rollout-plan 的过期表述。
- **收口（2026-12-22）**：撤掉 Wave A 收尾时加的 4 个平行过滤字段 `media_kinds` / `posted_from` / `posted_to` / `exclude_risk_bits` 及其 lexical/FilterPolicy/测试（它们没有被任何入口使用，且与既有「分类按钮 / MiniApp 类型切换 = facets.kind + branch + category」契约平行）。搜索的界面型能力一律沿用原契约；标注投影字段（当时的 5 个 fast 字段，现为 DocMapping v5）保留，供既有 kind/category/branch 过滤与后续内部策略使用。
- **结果展示与链接回归（2026-12-22）**：撤掉先前提交的合成摘要 `snippet`（以及未提交的 rich_body 尝试）；Bot / MiniApp / Inline Query 结果统一为星索式直链：来源名（频道名/群组名，可点 → `t.me/<username>`）+ 标题（可点 → 采集到的内容 `t.me` 链接）；不再经 `/r/<token>` 或 `/api/traffic/open` 中转、不显示正文；移除搜索结果的结果级点击令牌（广告点击令牌保留）；MiniApp 点赞不再携带 doc `traffic_token`；新增渲染测试 `result_links_are_direct_tme_links_for_title_and_source`。
- **Wave B 第一项 · P0-4 失败分类 + FailOpenPolicy + 备份管线（2026-12-22）**：新增 `sousou-core::resilience`（SearchFailureKind / classify_search_error / fail_open_policy：客户端/安全/配置 fail-loud，超时/来源不可用/内部可 fail-open）；`SearchResponse` 新增 `degraded` / `degraded_reason`；`HomeMixerPipeline::execute` 主链路失败且策略允许时自动走 `execute_backup`（仅词法源、无画像/广告/副作用，沿用过滤/评分/槽位），返回降级标记；新增 core 单测与集成测试 `backup_search_pipeline_is_degraded_lexical_only`。
- **Wave A 第一批（2026-12-22）**：落盘 `docs/pipeline-rollout-plan.md` 与 `docs/annotation-contract.md`；`sousou-core` 新增 `annotation` 契约（Annotation / AnnotationValue / SubjectType / Source / Status / Taxonomy v1 注册表 / Annotator trait / 来源优先级）；`sousou-algo` 新增规则标注器（Facts / Safety / VideoQuality / Relation + `annotate_peer`），`marks.rs` 改为 Badge 投影（不再自行判定）；迁移 `0051_annotations.sql` + Memory/PG 的 `upsert_annotations` / `list_annotations`；`SearchEngine::store_document` 入库同步写规则标注。
- **2026-12-22 架构增补（P0 折入总纲）**：`docs/architecture-target.md` 新增 §1.2 精华借鉴方向（三项目机制级取舍 + 明确不抄）、§2.2 统一标注层（Annotation / Taxonomy / Annotator / SubjectProfiler；旧 `marks.rs` 读时推导退役为 Badge 投影；红线 > 人工 > 规则 > 模型）、§5 决策 12、§6 阶段 7 P0-0~P0-8 执行包、§7 影响面、§10 缺口说明。
- **参考项目精髓审计（三遍迭代，2026-12-22）**：新增 `docs/archive/reference-essence-audit-2026-12-22.md`，对本地 `suoyin/tantivy`、`suoyin/quickwit`、`suoyin/the-algorithm` 三仓库逐项审计（第 1 遍 70 项机制清单 → 第 2 遍逐条对照现状 → 第 3 遍 P0/P1/P2 杠杆排序 + 明确不抄清单 + 15 维防漏检查表）；已折入 `architecture-target.md` §1.2 并同步状态标记。
- **文档真实性核对 + 配额小修（2026-12-21）**：逐项核对 `docs/architecture-target.md` 与代码，加入实现状态图例（✅ 已落地 / 🟡 部分或逻辑形态 / 📋 仅设计位 / ⚠️ 口径偏差），对参考机制对照表、端口适配器、领域对象、分层、多节点各节、阶段 0~6 与验收清单逐项标注真实现状；新增「文档中尚无代码对象的领域/端口」清单及可插拔度、展示/用例耦合、角色配置化、IndexSplit 元数据、副作用同步、测试缺口等条目；D/E/F/G 配额从写死 `[4,3,2,1]` 收敛为 `app_settings.tier_quotas_defg`（启动时载入搜索管线、发现页与日报，缺失/非法回退默认，含解析与广告扣减单测）；⚠️ 后台可视编辑入口待系统设置页统一收口。
- **2026-12-21 里程碑契约落盘**：新增 `docs/architecture-target.md`（目标架构/领域模型/多节点约束/影响面地图/验收基线），同步 `AGENTS.md` 与 `docs/submission-review-flow.md`、`docs/discover-more-slot-contract.md`。
- **阶段 1 首项**：`full` 采集阶段的 `stop_at` 改为 0（完整补历史），不再复用浅采写入的 `last_crawled_msg_id`；新增 `can_page_history` 单元测试。
- **阶段 2 首项 · 索引批量化**（2026-12-21）：`TantivyLexicalIndex` 新增 `upsert_documents`（一批一次 commit + reader reload）；`ingest_documents` 把门禁通过文档合并批写、隐藏行合并批删（lexical + vector），单条入口语义不变；新增批量写入单测。
- **阶段 1 · 分布式采集与完成策略（2026-12-21）**：
  - `CrawlTask.stage` 持久化（迁移 0049）；`enqueue_crawl_task` 支持已结束目标按新 stage 重新入队（人工通过 → full），排队/处理中不重复；
  - 主 worker 注册 `CollectorNode` 心跳，统一通过 `claim_crawl_task_for_node` / `renew_crawl_task_lease` / `complete_crawl_task_by_id` 租约领取与回写；移除单机 `pop_crawl_task`；
  - `CrawlCheckpoint` 双游标（newest 增量刷新 / oldest 历史回填）落库（memory + PostgreSQL）；
  - `CrawlCompletionPolicy`：频道 F 需 `history_complete`（有界历史翻完）；群组 F = 主体档案 + 活跃指标，不抓全量历史；不满足时任务 failed 并重试 full；
  - F 后置：人工通过只入队 full 采集，不提前写 F/不改写单条索引/不通知；完成事件后写 F 并通知提交人（`admission:{id}:approved`）；
  - 新增双节点租约接管 / 过期重领 / 阶段重入队 / 检查点测试（`crawl_lease.rs`）。

- **阶段 2 · 可见性/索引策略与索引内核（2026-12-21）**：
  - `Visibility` / `IndexPolicy` 领域契约落在 `sousou-core::index_contract`（可见性、风险、索引策略分层，不混用）；`store_document` 与后台单条开关按 `IndexPolicy` 决定 lexical/vector 写入；
  - 主体可见性统一走 `SearchEngine::set_peer_visibility`（索引开关与驳回共用）：不改写单条 status，隐藏只移出检索面，恢复只重建单条 indexed；删除 `set_peer_documents_status` 平行实现；
  - `DocMapping` v2 驱动词法 schema 契约 + `is_indexed` 字符串 fast field，Tantivy 查询前过滤 hidden（不再占用 TopK 名额）；
  - `LocalIndexCatalog` / `IndexSplit` / `IndexSnapshot` 本地 adapter：每次 commit 发布世代 split 并持久化 `catalog.json`；
  - schema 版本不匹配时启动自动把旧索引目录改名备份并从 DB 重建词法索引（派生数据，不动 DB）；
  - 新增 schema 契约、fast field 预过滤、catalog 世代持久化测试。

- **阶段 3 · SearchPipeline 组件化与 golden 回归（2026-12-21）**：
  - `HomeMixerPipeline` 拆分为 `ProductPipelineConfig`（E01 统一）+ `CandidateProvider`（多路并行召回、单路超时/错误 fail-open）+ `FeatureProvider`（批量特征水合、失败 fail-open）+ `FilterPolicy` + `ScoringPolicy` + `SlotPolicy` + `SideEffectSink`；
  - `execute` 对外契约不变，新增 `execute_with_metrics`（阶段耗时/候选数/过滤数/命中数）与 `tracing` 管线指标事件；
  - golden 回归：`pipeline_golden.rs` 锁定完整 / Safe-iOS 分页两种场景的命中顺序、分数、折叠计数、过滤计数与 breakdown；
  - 新增 candidate fail-open 单测；`HomeMixerPipeline::new` 默认配置与旧行为完全一致。

- **阶段 4 · 用户信号与画像服务（2026-12-21）**：
  - 新增 `sousou-core::user`：`UserPreference`（显式：城市/领域/内容类型/语言/日报订阅，归一化+可编辑+可清空）、`UserSignal`（统一投影）、`UserBehaviorProfile`（行为推断：分类/关键词/主体亲和 + 时间衰减 + adult_affinity，读时聚合）、`UserSession`（换一批轮次 + 已看 keys）、`UserSeenState`（已看文档/主体/关键词）；
  - 行为推断只读 `search_tasks` + `traffic_events`（统一事件流），不新建平行事件库/画像库；显式偏好独立表 `user_preferences`、会话游标 `user_sessions`（迁移 0050，memory + PostgreSQL）；
  - MiniApp 新增 `GET/PUT /api/webapp/preferences`、`GET /api/webapp/behavior`，全部要求 `initData` 验签（无/伪造 401，不信任页面自报 uid）；
  - 新增 core 单测（偏好归一化、衰减与分层、信号投影/已看同源）、storage 往返测试、HTTP 鉴权与偏好往返测试。

- **阶段 5 · 发现页推荐引擎（第一批，2026-12-21）**：
  - 新增 `sousou-core::discovery`：`EntityTier` / `RecommendationCandidate` / `DiscoveryUserProfile`（合并显式偏好与行为推断）/ `DiscoverySessionCursor`；E01 起统一使用 `ProductSurface` / `ProductPipelineConfig`（D4E3F2G1，可配置）/ `ProductPipelineReport`；`score_candidate` / `select_slots`（分层配额 + 动态补位）/ `next_cursor`（换一批只降权已看，不纯 hash 重抽）/ `personalize_category_keywords`（关键词个性化，不套 D/E/F/G）/ `load_discovery_profile`；
  - Bot 发现页顶部推荐位重写为 DiscoveryEngine：Provider = 四榜快照实体（频道/群组/内容）+ 今日热搜关键词（仅补位）；换一批写入 `user_sessions`（round + seen_keys）做已看疲劳；
  - MiniApp `/api/discover/categories`：仅当 `initData` 验签通过才按用户画像重排分类内关键词（返回 `personalized: true` 与每词 score）；匿名/伪造回退为按搜索次数降序；
  - 新增 core 单测 4 项（D4E3F2G1 配额、缺层动态补位、换一批已看降权、关键词个性化）与 HTTP 测试（匿名/伪造/验签三态）。

- **阶段 5 · 日报 Consumer 与克隆 BOT 管理（第二批，2026-12-21）**：
  - 日报：新增 `sousou-core::digest`（`DailyDigest` / `build_daily_digest` / `digest_notify_vars` / `enqueue_daily_digest` / `enqueue_daily_digests_now` / `digest_send_window_open`）；复用 `notify::TEMPLATES` 新增 `daily_digest` 模板 + `bot_jobs(job_kind=notify)` 投递，`dedupe_key=digest:<uid>:<YYYY-MM-DD>` 按天幂等；server 周期任务在北京时间 09:00 后为 `digest_subscribed=true` 用户入队；
  - 存储新增 `BotDailyGrowth` / `bot_daily_growth`（按 bot_username 归因，北京时间按日聚合活跃用户/搜索任务/曝光/点击，memory + PostgreSQL）、`list_recent_search_tasks`、`list_traffic_events_since`、`list_digest_subscribers`；
  - 后台 BOT 分页：`/api/admin/bot-instances?tab=system|clone&source=<uid>` 支持系统/克隆分页；新增 `/api/admin/cloned-bots`（来源 owner 含昵称/@username、渠道、类型、近 7 天活跃用户、功能状态）；新增 `/api/admin/bot-instances/{username}/growth?days=7|30` 每日增长；
  - 后台导航：`BOT管理` = 菜单编排 / 系统BOT / 克隆BOT；克隆BOT 页含每日增长抽屉（7 天）与启停操作；用户列表 `频道/群组/bot` 拆为三个落点（频道/群组 → 收录管理按来源过滤，bot → 克隆BOT 按来源过滤，0 置灰）；
  - 测试：digest 单测 2 项 + HTTP 日报订阅/幂等测试 + 克隆BOT 分页/每日增长端点测试；`node --check` 通过。

- **阶段 6 · 反馈闭环与多节点验证（2026-12-21）**：
  - 反馈闭环（统一 `traffic_events`，不建平行事件流）：Bot 发现页每轮展示的实体逐条写 `impression`（surface=`bot_discovery`、placed=`discovery_top`、带 stable_key/round）；实体推荐下方出现「👎 标题」反馈按钮（每个主体一个、2 个一行）→ 回调 `a:discover.feedback:<round>:<peer_id>` 写 `not_interested`（surface=`bot_discovery_feedback`）并立即按当前轮次重绘；MiniApp `POST /api/webapp/discovery/feedback` 仅接受 initData 验签用户；`load_discovery_profile` 读取近 30 天 `not_interested(peer)` 写入 `negative_peer_ids`，`select_slots` 过滤这些主体；
  - 点击归因：搜索深链令牌 meta 记录 `placement`（发现页=`discovery_top`、分类页=`discover_category`），`/start` 命中令牌时写入 `bot_start` 事件的 `placement`，指标可区分发现页点击；
  - 后台指标面板：`GET /api/admin/discovery/metrics?days=7|30`（曝光/点击/不感兴趣 + 不感兴趣主体 Top10）；后台「运维管理 → 发现页指标」页（7/30 天切换、KPI、Top10 表、刷新）；
  - 多节点租约围栏：`complete_crawl_task_leased(id, node_id, state, reason)`（memory + PostgreSQL 同条件：`owner_node = node_id` 且处于 processing 且租约未过期）；主 worker 与 `sousou-agent` 完成协议都带 `node_id`，被接管的旧节点回写返回 409 并作废；`sousou-storage/tests/crawl_lease.rs` 与 `admin_console.rs` 覆盖双节点注册、租约独占、接管后旧节点被围栏、非持有者回写被拒；
  - 多节点进展：共享 catalog（B01）、SearchPlan 剪枝、远程 leaf 端口与 root 合并（B03）、真实 HTTP remote leaf（B08）与 remote lexical indexer 写路径（B09）、多节点闭环（B10）、索引 janitor（B11）、物理 sharded split（B12）已落；对象存储/外部独立进程部署仍后续；MiniApp 发现页曝光/点击回写尚未接入 UI。

- **内容全量入库 + 类型化标记适配器（2026-12-21）**：
  - `ValueGate` 不再丢弃任何内容行；`safety_redline / csam / gambling / fraud / keyword_stuffing / low_value_noise / lure_ad / promotion / cross_posted_ad` 全部入库为 `hidden + gate_reason`。
  - 采集调度不再预过滤网赌/诈骗帖；门禁统一分类并保留数据面；`SafetySentinel` 检测与主体级风险累计/转人工逻辑保留。
  - `document_marks` 按 `DocKind` 分派：所有内容类型产出通用风险标记（安全红线/涉未成年/网赌/诈骗/关键词堆砌/违规广告/低质/成人），视频垂类标记（诱饵短片/短视频预览）仅对 `Video` 生效。
  - 索引开关保持可翻（后台数据面，不锁死）；隐藏内容默认不进搜索，管理员可手动打开/关闭。
  - 评分体系（`content_quality`、四榜算法）本轮保持不动；后续做主体多维交叉评分。

- 审核抽屉「初筛依据」四张卡补实：`snapshot.rule_gate`（规则层结论 verdict/reason_code/note）+ `snapshot.sample_posts`（首屏 8 条样本帖）+ `snapshot.about`；规则门禁卡另带 `checks` 逐项打分依据（实测值 / 阈值 / hit，由 `curation::rule_gate` 与结论同一次计算产出）
  接口 `/api/admin/admission-reviews` 新增 `rule_gate`，`about` 优先取抓取快照；抽屉规则卡优先 `rule_gate`，旧记录回退 `peer_reviews`；
  修复抽屉内时间渲染为 `[object HTMLTimeElement]` 的问题（`time()` 返回节点不能传给 `text:`）。

- 通知层落地：`notify.rs` + `bot_jobs` 的 `notify` 分支 + 模板存 `app_settings.notify_templates`（系统设置页可编辑）；已接入审核结果 / 封禁解封 / 提现结果 / 子 Bot 资料漂移 / 关键词到期；索引过滤提前到候选源（已隐藏不占召回名额）。

- `1852542` 全局可见性状态收敛（迁移 `0048`：`tg_peers.status` / `indexed_documents.status` = `indexed|hidden`；`admission_reviews.flow_status` 去 `down`；新增 `tg_users` 昵称缓存）。
- 标记列唯一推导 `sousou_algo::peer_marks` / `document_marks`（主体 15 类、内容 4 类）。
- 渠道/来源/类型/内容统一两行单元格（上昵称站内、下用户名外链；无用户名两行同一站内链接）。
- 收录审核只保留审核流程 4 状态（已通过退出工作台）；类型/分类只读、改到抽屉；去掉来源选择器。
- `内容收录` 改名 `内容索引`；四榜列与来源页对齐；频道/群组榜单去类型选择器；频道群组去内容筛选；评级 chip 只读。
- 用户列表 `x/x/x` 跳频道群组。

## 下一步修复目标（2026-12-22 架构偏差排查后重排）

> 唯一依据：`docs/architecture-gap-audit-2026-12-22.md`（原 28 项 GAP，已完成）；2026-12-23 起新增 `docs/reference-inspiration-plan-2026-12-23.md`（RI-01~RI-08 全部完成；不改变既有评分/交互基线）。阶段 0–6 状态以总纲 §6 为准；本列表取代旧的阶段 7 清单。

0. **已冻结前提**：`docs/architecture-target.md` 为唯一总纲；唯一实现、不留平行兼容；用户面交互契约与星索式直链不变；评分公式本轮不动。
1. ✅ **R0 · 标注层收口（2026-12-22 已完成，GAP-A01~A07）**：GAP-A01~A07 —— 人工优先守卫；AI / 人工 source 修正与 peer 标注写入；徽章读同一事实源；事实字段移出标注表 + 批量写 + 一次规则计算；投影接入既有过滤 / 分面；人工改标注刷新投影；五类内容适配器 + SubjectProfiler；版本化重打。
2. **R1 · 索引与搜索内核（P0-1→P0-2→P0-3）**：GAP-B01~B05 —— SplitMetadata + 共享 Catalog、IndexWriter / IndexReader 端口；SearchPlan / SearchCoordinator / LeafSearcher 本地 fan-out + 查询快照 + 版本化游标 + 删除宽限期（Bot / MiniApp / 接口一次切换，不留 page 双轨）；按资源分池预算 + QueryCost + QualityFactor（先观测后阈值，不做全局搜索总闸）+ 查询向量 single-flight。**当前进度：B01/B02/B03/B04/B05/B06 全部已完成。**
3. **R2 · 采集适配器与主体增量（业务线，可与 R1 并行）**：GAP-D01~D04 —— `SourceAdapter` + 注册表（现有 WebMirror / MTProto / 用户提交 / 雪球 / 相似频道入 adapter；补关键词采集 / 第三方搜索群 / Bot；清理 admin.js 孤儿标签）；`SubjectCollector` + Bot 管理员权限快照 + `channel_post` / 群消息采集 + F 后增量监听 + 权限丢失停采；共享 `RateLimitBudget` / `TaskLease` 类型化、角色配置化；入库 `DocProcessor` 模块化。**当前进度：D01 数据源与抓取通道、D02、D03、D04 已完成。**
4. **R3 · 策略与反馈（P0-5→P0-6，依赖 R0 / R1）**：GAP-C01~C05 —— Visibility Policy Engine（Allow / Hide / Downrank / Label / AgeGate + reason_codes，SafetySentinel 硬前置）；Served 独立层 + 去重 / 疲劳 / debunch / 探索 / 固定位；MiniApp 发现页与日报回写；发现页显式降级；热词分类不再由首条结果决定。**当前进度：C01、C02、C03、C04、C05 全部已完成。**
5. **R4 · 索引能力与发布可观测（P0-7→P0-8）**：GAP-B06~B07 —— fast field 补全并服务既有筛选 / 分面（不新增 UI）；phrase / exclude / range / facet 聚合；time-to-search、阶段指标、原子发布 + 发布锁。**当前进度：B06 与 B07 全部已完成（fast field/查询与 facet + 发布锁 + 原子 checkpoint/指标 + time-to-search + 后台总览）。**
6. **R5 · 结构债（P1/P2，随改动收口）**：GAP-E01~E05 —— 搜索 / 发现共享 Pipeline / ProductSurface（按真实变体抽象）；SideEffect 异步；大文件分层拆解；通知资格链；文档状态与孤儿文案核对。**当前进度：E01 ProductSurface / 共享配置、E02 SideEffect、E03 大文件分层拆解、E04 通知资格链、E05 文档与孤儿文案均已完成。**
7. **仍挂起（需用户拍板）**：风险预警算法插入点（TD-014）、子 Bot 渠道收益结算（TD-015）、`env` 主 Bot `bot_name` getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。
8. ✅ **参考项目启发后续计划（2026-12-23 采纳；RI-01~RI-08 全部完成）**：按 `docs/reference-inspiration-plan-2026-12-23.md` 执行，建议顺序 RI-01（入口链接归一化/多候选扇出）→ RI-08 ✅（配置核对、事件口径拆分与 MiniApp `miniapp_result_open` 上报均已完成）→ RI-02 ✅（适配器健康与熔断契约，已完成）→ RI-03 ✅（增量同步缺口回填与变更缓冲，已完成）→ RI-04 ✅（AnalyzerProfile 多语言分词适配器，实验 profile 已落地，默认未切换）→ RI-05 ✅（主体级索引统计与对账，只读边界已落地）→ RI-06 ✅（供需趋势指标与 TermGroup 词族，只读分析边界已落地）→ RI-07 ✅（短消息打分对照实验离线完成，默认 ScoringPolicy 未改）。不改变 `video` 基线、默认评分、用户面交互与星索式直链；不重复已有 `bot_jobs`/租约/发布锁/`QueryParser`/共享 catalog/快照游标；普通 Bot 直链不改中转；每项开工前补实际影响面与验收。

## 未决决策

- 内容级审核是否现在做（涉及 `indexed_documents` 增内容审核状态 / 或复用 `admission_reviews` 之外的新事实源；属结构改，需先给方案）。

> 已确认：榜单默认状态为「全部状态」（非未决）。

## 已知技术债 / 已知缺口（最新核对 2026-12-22）

- ~~审核通过/驳回没有回推提交人~~（已补：通知层）。
- ~~`user_bans` 只写不读~~（已补：Bot/MiniApp 入口统一闸门）。
- 风险预警 `risk_warning` 事件只有种子数据，无算法触发（TD-014）。
- 子 Bot 渠道收益/`total_queries` 未汇总、BOT 列表无渠道收益列（TD-015）。
- `tg_users` 只有用户下次与 Bot/MiniApp 交互才写入昵称；历史用户回退 UID。
- env 主 Bot 的 `bot_name` 为空（渠道昵称列回退 `@username`）。
- 评分体系暂保持现状：`content_quality` / 四榜使用既有算法；主体多维交叉评分待后续设计（用户 2026-12-21 明确本轮不动）。
- 子 Bot 渠道收益分成挂起（TD-015），后续再做。
- 架构缺口：已统一列入 `docs/architecture-gap-audit-2026-12-22.md` 的 28 项 GAP（R0–R5），本文件不再维护第二份架构缺口清单；本节只保留运行类技术债与待拍板项。

## 下一步深研待核

- **四榜两套消费口径核对**：后台四榜 = 频道群组 / 内容索引数据面直读（`peers/manage`、`collection-items`），Bot/MiniApp = `ranking_snapshots` 算法快照；深研榜单链路时核对状态过滤、只读列与排序定义不漂移，并补一致性验证。
- **大文件拆分候选（非紧急）**：`sousou-storage/src/pg_redis.rs`、`sousou-storage/src/memory.rs`、`sousou-algo/src/pipeline.rs`、`sousou-bot/src/pages.rs`。

## 验证入口

```bash
# Windows：先 vcvars64，再 CARGO_PROFILE_DEV_DEBUG=0
cargo check --workspace
cargo test --workspace
node --check crates/sousou-admin/src/admin/admin.js
# 模块化后台还需逐个检查 admin/js/**/*.js（node --experimental-default-type=module --check）
cargo build -p sousou-server   # 前端 include_str! 嵌入，改 admin.js 必须重建并重启
```

本地服务：`PORT=18088 target/debug/sousou.exe`；健康检查 `GET /api/health`；后台接口需 `x-admin-token`。

## 最后更新

2026-12-23
