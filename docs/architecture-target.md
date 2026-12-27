# 目标架构与里程碑决策（2026-12-21 锁定，2026-12-22 增补，2026-12-23 后续计划）

> 定位：这是项目长期架构、业务目标与分阶段实施的**唯一总纲**。与旧文档、旧实现或旧注释冲突时，以本文及后续单点契约为准；实现层面坚持唯一实现，不保留平行兼容路径。
> 版本：2026-12-21 统一定稿；2026-12-22 增补「1.2 精华借鉴方向」「2.2 统一标注层」「6 阶段 7（P0 执行包）」，并落地 E01 统一 `ProductSurface` / `ProductPipelineConfig` / `ProductPipelineReport`、D01 抓取执行通道统一为 `FetchAdapter` / `FetchRegistry`；来源审计见 `docs/archive/reference-essence-audit-2026-12-22.md`。 2026-12-22 架构偏差排查见 `docs/archive/architecture-gap-audit-2026-12-22.md`（28 项 GAP，修复顺序 R0–R5）。2026-12-23 增补「10.1 参考项目启发后续计划」（RI-01~RI-08 全部完成，见 `docs/archive/reference-inspiration-plan-2026-12-23.md`）。
>
> **实现状态图例（2026-12-21 逐项核对代码后标注）**：✅ 已落地并有测试 ｜ 🟡 部分落地 / 逻辑形态（能跑，但不是最终多节点或可插拔形态）｜ 📋 仅设计位（代码中尚无对应实现）｜ ⚠️ 口径偏差（实现与本文目标不一致，待收口）
> 状态以当前仓库 `main` 为准；每完成或调整一项，必须同步改标记，避免把设计稿当成现状。

## 0. 总目标

把 `sousou` 建设为**数据面优先、可多节点扩展的 Telegram 搜索、推荐与发现平台**：

```text
多来源采集
  → 全量内容数据面
  → 统一风险/质量/标记策略
  → 可重建、可剪枝的索引
  → 搜索 / 发现页 / 分类关键词 / 日报共用推荐与排序框架
  → 用户行为与显式偏好形成可解释反馈闭环
```

当前部署是 `Node 0`：一个节点承担全部角色；但节点身份、任务租约、检查点、索引分片目录、会话和信号都以多节点为前提设计。后续增加节点只是角色拆分和扩容，不重写业务链路。

> 现状（2026-12-23）：✅ Node 0 全角色可运行；🟡 采集侧已有独立低配节点 `sousou-agent`（心跳/领取/完成）；✅ B08 已落真实远端 leaf HTTP 检索（`SOUSOU_REMOTE_LEAVES` + `/api/index/leaf/retrieve` + `HttpRemoteLeafClient`），root 可按共享 catalog 路由远端 searcher；✅ B09 已落真实远端 lexical indexer HTTP 写路径（`SOUSOU_REMOTE_INDEXER_URL` + `/api/index/lexical/*` + `HttpRemoteLexicalIndex`，`LexicalIndex` 端口已异步化）；✅ B12 已落可配置物理 sharded lexical（`SOUSOU_LEXICAL_SHARDS`，默认 1；独立 shard 目录/IndexSplit，共享 catalog active_splits 与 split_id 路由）。

## 1. 长期原则

1. **领域模型优先**：先固定事实、生命周期和不变量，再长 Pipeline 与 Adapter。
2. **框架 + 适配器**：采集源、索引、存储、展示面、通知都通过接口接入；只对存在真实变体的地方抽接口。
3. **唯一实现**：不新建平行事件流、画像库、通知层、推荐引擎或索引。
4. **数据面 / 检索面分离**：内容全部保留在 DB；是否进词法索引、向量索引、fast field 是独立策略。
5. **全量入库，不锁索引开关**：有害/低质内容保留行并打标，默认 hidden；管理员可手动开关，不因主体审批批量覆盖单条状态。
6. **安全不弱化**：`SafetySentinel`、涉未成年、违法红线、黑名单始终生效。
7. **多节点从第一天成立**：节点、租约、心跳、检查点、分片目录、共享会话都是领域对象。
8. **抄机制与领域抽象，不照搬平台专属实现**：从 Tantivy / Quickwit 抄索引不变量、检查点、分片、剪枝、快照与多节点契约；从 the-algorithm 抄产品编排、候选源、特征、过滤、槽位、信号、反馈与游标；不照搬 follow graph、平台互动标签、145k 社区或重排模型权重。**多节点、分布式索引、对象存储、表示学习等即使本期不部署外部组件，也必须先进入领域模型、端口与配置位，不能未来补能力时重写核心。**
9. **评分体系保持现状**：未单独立项前不改 `content_quality`、四榜公式和现有搜索主评分公式。
10. **影响面先行**：每次契约冻结与验收基线必须列出受影响模块/表/接口/UI/测试/文档；未列入影响面视为漏项。

## 1.1 参考项目的真正价值与采用清单

> 参考的目的不是“抄功能”，而是把成熟项目解决固定问题的**领域模型、机制和接口**转成我们的长期内核。任何本期不启用的能力，都必须有领域对象/端口/配置位；不能因为暂时用不到就不设计。
> 下表“现状”按 2026-12-23 核对；2026-12-22 的逐项偏差与修复顺序以 `docs/archive/architecture-gap-audit-2026-12-22.md` 为准（GAP-A/B/C/D/E）。

### Tantivy（索引内核）

| 机制 | 我们的对应/目标 | 落地形态 | 现状（2026-12-23 核对） |
|---|---|---|---|
| 不可变 segment、原子 commit、后台 merge | `IndexSplit` / `IndexCatalog`；批提交、版本化快照 | 第一阶段先本地 adapter，后续可换 Quickwit/对象存储 | ✅ 批提交 + reader reload + SplitMetadata/共享 catalog；B12 支持每节点 N 个独立 Tantivy shard 目录与独立 IndexSplit（`SOUSOU_LEXICAL_SHARDS`，默认 1 兼容单目录）；Tantivy 内置 merge policy 负责段合并，独立跨 split compaction 生命周期仍 📋 |
| 删除用 alive bitset / tombstone | 逻辑隐藏/删除标记 + 宽限期物理清理 + 后台压缩 | 数据面保行，检索面立即隐藏；宽限期 > 游标 TTL；可重建 | ✅ 本地实现：DB 全量保行 + `is_indexed` fast field 查询前过滤；`IndexCatalog.pending_deletes` 记录隐藏时间与 `purge_after`，宽限期后物理清理（默认 1200s > 游标 TTL 900s）；索引可重建，无独立后台压缩 |
| Searcher 快照读 | `IndexSnapshot` / `SearchPlan` / `SearchSnapshotPack` | 查询固定版本，不被并发写打断；游标翻页只读快照包 | ✅ 本地查询级快照：`PinnedSearchCoordinator` + `TantivyLexicalSnapshot` 在 writer 锁内捕获固定 Searcher 与 catalog 世代；`SearchSnapshotPack` + 版本化游标供 Bot/MiniApp/Inline/API 翻页；B03 已接共享 catalog 剪枝与 `RemoteLeafClient` 路由（Node 0 本地 leaf + 远程 stub 契约），真实远程 searcher 进程尚未部署 |
| DocStore / fast field / fieldnorm / postings | `DocMapping` 的 stored/indexed/fast 能力 | 把 visibility/kind/time/tier/category 等变为可剪枝字段 | ✅ `DocMapping` v5 驱动 schema：`is_indexed` / `doc_kind` / `posted_at` / `category` / `tier` / `language` / `media_kind` / `has_media` / `risk_bits` / `source_peer_id` 均为 fast field；phrase/exclude/range 与本地 fast-field facet 聚合已落；B12 物理 sharded split 已落；独立后台 merge/compaction 生命周期仍为后续 |
| 词法评分、tokenizer、collector | 现有 Tantivy 词法主链路 + 可解释打分 | 保留并组件化，不重写 | ✅ 现有词法主链路保留并接入管线与 golden 回归 |
| 多字段查询/布尔组合/排序 | `SearchPipeline` 的 Query/Candidate 层 | 查询构造与业务解耦 | ✅ 现有查询构造/排序已在 QueryHydrator 与搜索/候选层内 |

### Quickwit（分布式索引与恢复）

| 机制 | 我们的对应/目标 | 落地形态 | 现状（2026-12-23 核对） |
|---|---|---|---|
| 不可变 split + hotcache/footer | `IndexSplit` / `IndexCatalog` | 本地磁盘先实现，URI 可切对象存储 | 🟡 本地物理 shard 目录 + 独立 IndexSplit + 共享 catalog（B12，Memory/Postgres，`0056`）已有；URI 仍为本地目录，对象存储未做 |
| Doc mapping 的 stored/indexed/fast/record | `DocMapping` / `IndexPolicy` | 统一字段能力声明，前后端只读契约 | ✅ `DocMapping` + `IndexPolicy` 统一声明并驱动实际写入 |
| 时间/标签/分区剪枝 | `SearchPlan` 先剪枝再召回 | 支持未来的分区/多租户/多节点 | ✅ B01/B03：`SplitMetadata`（time_range / tags / node_id / mapping_version）剪枝 + `SearchPlan` 每 leaf 预算；缺失元数据保守保留；`is_indexed` 查询前过滤继续保留 |
| Root/Leaf map-reduce 查询、无状态 searcher | `SearchCoordinator → LeafSearcher` | 第一节点本地 fan-out，第二节点接远程同接口 | 🟡 B03/B08：`SearchPlan` / 本地 fan-out + `RemoteLeafClient` 端口 + root partial top-K 合并已落；B08 已提供 `/api/index/leaf/retrieve` + `HttpRemoteLeafClient`，root 按 `SOUSOU_REMOTE_LEAVES` 路由真实远端 searcher；B09 已落远端 lexical indexer 写路径；B12 已落可配置物理 sharded split；对象存储/真实外部进程部署仍 📋 |
| Source checkpoint / WAL / 重试 | `CrawlCheckpoint` / `TaskLease` / 任务队列 | 采集断点可恢复、幂等；不靠进程内存 | ✅ 队列 + 类型化 `TaskLease` 领取/续约/过期接管/租约围栏回写 + `CrawlCheckpoint` 双游标 + 共享 `RateLimitBudget`（账号租约/冷却/flood wait/日计数/采集周期互斥）；🟡 无 WAL |
| Split 合并、缓存层级、保留策略 | `IndexLifecycle / Retention` 适配点 | 第一阶段只做必要实现，但保留接口 | 🟡 B11：`RetentionPolicy` + `LexicalIndex::run_janitor` + scheduler janitor 已落（到期物理删除回收 + catalog 历史裁剪）；Tantivy 内置 segment merge 策略负责段合并，独立跨 split compaction/对象存储保留策略仍 📋 |
| Ingest V2 文档校验/转换/指标 | `DocProcessor` / 归一化 / 门禁 / 指标 | 统一入库处理管道 | ✅ `sousou-index::doc_processor`：`DocProcessor` 端口 + `RuleDocProcessor`，一次计算输出事实 / 标注 / 投影 / 索引决策 / 阶段统计；`SearchEngine` 只做编排与落表/索引调用；`IngestMetrics.processor` 暴露阶段指标 |

### the-algorithm（产品面编排与推荐）

| 机制 | 我们的对应/目标 | 落地形态 | 现状（2026-12-23 核对） |
|---|---|---|---|
| Product / Mixer / Recommendation Pipeline 分层 | `ProductSurface` + `PipelineConfig` | Search、BotDiscovery、CategoryKeyword、DailyDigest 共用组件 | ✅ E01：`ProductSurface` + `ProductPipelineConfig` 已统一；搜索 / Bot 发现页 / MiniApp 分类关键词 / 日报共用配置与 `ProductPipelineReport`（阶段策略仍为具体类型，有真实变体再抽 trait） |
| Candidate Sources（多路候选） | `CandidateProvider` | 个人搜索、个人分类、点击主体、热词、分类热词、相似主体 | 🟡 搜索：`CandidateProvider` + `CandidateSource` trait（Tantivy/向量并行、超时 fail-open）✅；发现页 Provider 是 `entity_candidates` / `hot_keyword_candidates` 异步函数，非 trait |
| Feature Hydration | `FeatureProvider` / `FeatureMap` | 用户、查询、候选特征分层加载 | 🟡 B13：`FeatureHydrator` 端口可注入（默认 `FeatureProvider` / `FeatureBundle`，批量水合、失败 fail-open）；用户/查询/候选三层 `FeatureMap` 仍未建 |
| Scoring Pipelines / Rescoring | `ScoringPolicy` + `Rescorer` 链 | 先白盒规则；未来模型只换 scorer | 🟡 B13：白盒规则保留，`Rescorer` 链端口已落（可注入，默认空）；`ScoringPolicy` 本身仍为具体结构体 |
| Filter / Selector / Diversity / Debunch | `FilterPolicy` / `SlotPolicy` / `DiversityPolicy` | 已看、疲劳、来源/主体多样性、D4E3F2G1 | ✅ B13：`DiversityPolicy` 端口（默认 SimHash/指纹折叠 + debunch）已注入 `SlotPolicy`；`FilterPolicy` + `SlotPolicy`（同主体上限、D/E/F/G 配额、广告扣减）保留；发现页疲劳/已看在共享配置 + `DiscoverySessionCursor` |
| Mixing / Ads / Fixed position | `Mixer` / `SlotPolicy` | 广告、实体推荐、关键词区分层编排 | 🟡 广告与自然结果编排在 `HomeMixerPipeline` + `SlotPolicy` 内；无独立 `Mixer` 端口 |
| Pagination / Cursor / Served | `SessionCursor` / `Impression` | Bot 换一批、发现页、日报共用 | ✅ `DiscoverySessionCursor` + `user_sessions`（换一批已看）、曝光/点击/反馈写 `traffic_events`；搜索分页仍用既有 `query_tokens`；无统一 `Impression` 类型 |
| UUA / USS 用户信号 | `UserSignal` / `UserBehaviorProfile` / `UserPreference` | 复用 `traffic_events` / `search_tasks`，不建第二事件流 | ✅ `sousou-core::user`：显式偏好 / 推断画像（时间衰减）/ 信号投影 / 已看状态，统一读两处事实源 |
| Community / Representation（SimClusters 等） | `InterestCluster` / `RepresentationProvider` 抽象 | 数据足够时接；不现在硬搬图模型 | 📋 未建（本期不接模型，但连领域位也还没有） |
| Fail-open / Side Effects / Quality Factor | `fail_open` 配置 + 异步 `SideEffect` | 单路慢/错不阻断页面 | ✅ 搜索候选源超时 fail-open；E02 `SideEffectPort` 已分 Sync（曝光计数/搜索日志，带超时）与 Deferred（流量事件/热词分类投票，复用 `bot_jobs` 持久化队列 + worker 重试 + `SystemMetrics.side_effect`） |

### 领域模型翻译（不照搬名字，照搬关系）

```text
Twitter Tweet/Post        → Content
Twitter User              → User + UserPreference + UserBehaviorProfile
Twitter Follow/Graph      → Relation + InterestCluster / 相似主体
Twitter Timeline/Surface  → ProductSurface
Twitter Candidate         → RecommendationCandidate
Twitter Impression/Feedback → Impression / UserFeedback
Quickwit Document/Field   → Content / DocField
Quickwit Split/Metastore  → IndexSplit / IndexCatalog
Quickwit Source/Checkpoint → CrawlSource / CrawlCheckpoint
Tantivy Segment/Searcher  → IndexSplit 内部实现 / IndexSnapshot
```

### 端口与适配器（长期可替换）

| 端口 | 第一节点实现 | 未来适配器 | 现状（2026-12-23） |
|---|---|---|---|
| `SourceAdapter` | 候选来源：雪球 / 相似频道 / 关键词搜索引擎 / 搜索群 / 第三方 Bot / 文本导入 | 更多平台与来源 | ✅ 核心：`CrawlSource` + `SourceAdapter` / `SourceRegistry`，第三方执行与候选池/队列已接；RI-02 已接共享健康/熔断 |
| `FetchAdapter` | WebMirror / MTProto 邀请 / 文章抽取 / Bot 增量 | 更多取数执行通道 | ✅ `sousou-crawler::fetch_adapter`：`FetchChannel` + `FetchInput` / `FetchOutput` + `FetchAdapter` / `FetchRegistry`；调度器已改为注册表路由，Bot 增量共用同一契约；RI-02 已接共享健康/熔断 |
| `AnalyzerProfile` | `jieba_v1`（默认，mapping v5）/ `multilingual_v1`（实验，mapping v6） | ICU 原生或其他多语言分析器（新 profile/version） | ✅ RI-04：`AnalyzerProfileSpec` + `AnalyzerAdapter` + `TantivyAnalyzer`；固定回归集基准见 `docs/analyzer-profiles.md`；默认未切换 |
| `IndexStatsPort` | 本地 Tantivy 统计 / 分片合并 / 远端 HTTP indexer 代理 | 更多索引后端（向量/对象存储）统计 | ✅ RI-05：`PeerIndexStats` + DB `peer_document_stats` + `/api/admin/index/reconcile`；只读对账，契约见 `docs/index-stats.md` |
| `TrendMetric` / `TermGroupRegistry` | 需求 `search_logs` + 供给 `indexed_documents` 真实分母；内置词族 v1 | 运营可编辑词族、更多趋势指标/画像特征 | ✅ RI-06：`sousou-core::trend` + Memory/PG 聚合 + `/api/admin/trends` + Dashboard 面板；不接入排序/查询注入，契约见 `docs/trend-metrics.md` |
| `ScoringExperiment` | 真实 Tantivy BM25（默认）/ 离线 ConstScore+IDF 对照 | 真实回放后评估短帖专用或融合变体 | ✅ RI-07：`ScoringExperimentMode` + 固定 7 文档/4 查询 + `rank_const_idf`；仅离线，默认 `ScoringPolicy` 未改，契约见 `docs/scoring-experiment.md` |
| `CrawlCompletionPolicy` | ChannelFull / GroupProfile | 运营商/来源特有完成策略 | ✅ `sousou-crawler::completion`：频道有界历史 / 群组档案+活跃样本；F 后置写入并通知 |
| `IndexWriter` / `IndexReader` | 本地 Tantivy / Qdrant | 对象存储、Quickwit、远程 Indexer | ✅ B02：写端口 `LexicalIndex` / `VectorIndex`（`TantivyLexicalIndex` / `HybridVectorStore` 实现），读端口 `CandidateSource` / `CandidateSnapshot` + `RemoteLeafClient`；`SearchEngine::from_ports` 可注入远端 stub；B08 已落远端 searcher HTTP leaf 服务/客户端；B09 已落远端 indexer HTTP 写服务/客户端（`SOUSOU_REMOTE_INDEXER_URL` + `/api/index/lexical/*`）；物理 IndexSplit 仍 📋 |
| `SearchCoordinator` / `LeafSearcher` | 本地单节点 | 多节点 fan-out、远程 searcher | ✅ B03/B08：`SearchPlan` + `SearchCoordinator` + `LeafSearcher` 本地 fan-out，`RemoteLeafClient` 可替换；真实远端 searcher HTTP leaf（`/api/index/leaf/retrieve` + `HttpRemoteLeafClient` + `SOUSOU_REMOTE_LEAVES`）已落并通过端到端测试 |
| `VectorIndex` | Qdrant / 内存 fallback | 其他向量库 | ✅ `VectorIndex` 端口（`HybridVectorStore` 实现）+ `Embedder` trait；B02 远端 stub 契约测试已覆盖 |
| `FeatureProvider` / `CandidateProvider` | 规则/已有行为事件 | 表示学习、社区聚类、图候选 | 🟡 搜索侧已组件化（具体结构体 + `CandidateSource` trait）；发现页是函数；表示学习/图候选 📋 |
| `SurfaceRenderer` | Bot / MiniApp / 日报 / 后台 | 新展示面 | 🟡 Bot 侧已收为中性 `PageView` + `capabilities/*` 插件与 `capabilities/dispatch.rs`（2026-12-25），接入层仅做 Telegram 落地（`callbacks.rs`/`render_frame.rs`）；MiniApp（`feed.js`）、后台（`admin.js`）仍各自渲染 |
| `NotificationAdapter` | `notify.rs` + `bot_jobs` | 其他推送渠道 | 🟡 `notify.rs` + `bot_jobs(kind=notify)` + 可编辑 `notify_templates` 已运行；单一实现，未抽 trait |
| `BotCollector` | Bot API admin updates | 更多群管/事件源 | ✅ `sousou-bot::collector`：权限快照 + `channel_post`/编辑/群消息增量；reaction 计数已接（C-3，`handlers/reactions.rs` → `indexed_documents.reactions`）；poll / boost 等事件源后续扩展 |

### 1.2 精华借鉴方向（2026-12-22 三遍审计后锁定）

> 完整机制矩阵（70 项机制、逐条现状对照、P0/P1/P2）见 `docs/archive/reference-essence-audit-2026-12-22.md`。本节只保留“真正对我们有杠杆的”取舍原则。

**判断标准（三条同时满足才算精华）**：

1. 解决的是索引 / 搜索 / 推荐 / 采集里的**固定问题**，不是某个平台专属业务；
2. 产出的是**可复用契约或资产**（元数据、标注、事件、快照、游标），能被多处消费；
3. 第一节点就能落地，且与多节点长期形态**同构**（换的是 adapter 与规模，不是重写核心）。

**共识（2026-12-22）：抄的是每一步的解决方案，不是架构名词。** 任何借鉴点必须能落到主流程的某一个环节（收录 → 初筛 → 全采 → 入库 → 标注 → 索引 → 搜索 → 展示 → 反馈），并回答“这一步因此变好了什么”。参考项目的做法与我们原有做法**平级**，作为同一模块基类下的适配器接入；不复制它们的整壳，不为没有真实变体的环节造抽象。

**流水线框架（长期架构）**：主体流程固定不变；每一步是一个模块（基类契约 + 适配器 + 注册表），每步产出的领域对象是下一步的输入。只对存在真实变体的环节抽接口（采集来源、内容标注、完成策略、展示面、索引实现、搜索候选源）；只有一个实现的环节保持简单函数/结构体。

| 参考项目 | 真正要抄的精华（机制级） | 明确不抄 | 落在哪里 |
|---|---|---|---|
| Tantivy | 字段能力声明（stored/indexed/fast + positions + tokenizer）、查询家族（phrase/exclude/range/boost/explain）、Collector 与聚合中间结果、Snippet、prepare_commit + rollback、Searcher 钉住快照；**用现成 crate 能力** | 底层 FST/WAND/bitpack 自研；重复造索引内核 | P0-2、P0-7；DocMapping / 索引投影 |
| Quickwit | Metastore 共享事实 + SplitMetadata 完整元数据（time_range / tags / maturity / mapping_uid / delete_opstamp）；time/tags 剪枝；Root/Leaf + rendezvous；查询成本模型 + SearchPermit（批量许可、最短剩余时间、内存预留）；WAL/发布锁/checkpoint 原子 + time-to-search；merge/compaction/janitor/retention；删除宽限期 > 游标 TTL；meta 版本化 | Kafka/SQS/Lambda 连接器、chitchat 集群库、K8s、多 AZ 优化器、平台运维外壳 | P0-1/2/3/8；P1-9/10/13 |
| the-algorithm | Product/Mixer/Recommendation/Candidate 管线与可复用组件；FailOpenPolicy + 失败分类 + 备份管线；QualityFactor 自适应降载；版本化 PipelineCursor；FeatureMap / 异步特征；SideEffect 同步/异步区分；候选 Blender + 轻排→重排；多样性/疲劳/debunch/探索/固定位；**Served 与 Impression 分离**；Visibility 规则引擎（SafetyLevel × Features × Action）；信号统一（USS/UUA 思想）；通知资格链 | 重模型与平台专属算法（Navi/TwHIN/SimClusters 具体权重/Phoenix/URT/145k 社区/广告拍卖）；Scala/Thrift 栈与产品专属模块 | P0-3/4/5/6；P1-11/12/14/15；P2 只留接口 |
| 三项目共性 | 阶段指标 + 失败分类 + time-to-search + trace；配置即数据（参数/开关/gate/AB/模板）；冷数据维护（合并/压缩/GC/留存） | 没有数据与评测支撑的“大而全” | P0-8；P1-10/11 |

**不抄原则**：业务模型不同的不抄（平台专属算法、社交/广告业务规则）；已有现成 crate 能力的不重写；没有数据与评测支撑的模型不提前上（只留适配器位）。

## 2. 领域模型

```text
Subject（频道 / 群组 / Bot）
  ├─ AdmissionReview / PeerReview / Rating
  ├─ CrawlCheckpoint / SubjectCollector
  ├─ Relation*（Forward / Link / Similar）
  └─ Content*

SubjectCollector（Bot 管理员的增量采集状态）
  ├─ bot_username / is_admin / admin_permissions
  ├─ collector_state（active / admin_lost / permission_lost）
  └─ last_verified_at

Content（视频 / 图片 / 音乐 / 消息 / 文章 / 文件 / 贴纸）
  ├─ ContentTag / Risk / Quality
  ├─ Visibility / IndexPolicy
  └─ IndexDocument（检索派生对象，不是第二事实源）

User
  ├─ UserPreference（显式：城市、领域、内容类型、语言、日报订阅）
  ├─ UserBehaviorProfile（推断：分类/关键词/主体亲和，时间衰减）
  ├─ UserFeedback（不感兴趣、屏蔽、退订）
  └─ DigestSubscription

ProductSurface（Search / BotDiscoveryEntity / MiniAppCategoryKeyword / BotCategoryKeyword / DailyDigest / AdminCloneBots）
  ├─ RecommendationCandidate
  ├─ SlotPolicy
  ├─ SessionCursor
  └─ Impression / Feedback

CrawlSource / CrawlTask / TaskLease / RateLimitBudget
IndexDocMapping / IndexCatalog / IndexSplit / SearchPlan / IndexSnapshot
ProductPipelineConfig / CandidateProvider / FeatureProvider / FilterPolicy / ScoringPolicy / SlotPolicy / SideEffect
BotInstance / CloneBotSurface / SubjectCollector
```

关键不变量：

- 主体与内容分离；内容独立标记和指标，主体评级为资源权重；
- 内容全量入库；`IndexDocument` 可重建；
- `Visibility`（展示/搜索）、`Risk/Quality`（风险与质量）、`IndexPolicy`（stored/indexed/vector/fast）不混用；
- 主体总开关不覆盖单条内容开关；主体开启只恢复原本单条开启的内容；
- 频道与群组使用不同 F 完成策略；
- 用户显式偏好与行为推断分开存、合并用；显式优先，推断衰减；
- 产品展示面是配置，不是业务分支。

> 不变量落地状态（2026-12-22，E01 后）：前 6 条 ✅ 已由代码与测试守住；第 7 条 ✅ 已由统一 `ProductSurface` / `ProductPipelineConfig` / `ProductPipelineReport` 落地，搜索、Bot 发现页、MiniApp 分类关键词、日报共用同一配置与阶段报告；`BotCategoryKeyword` / `AdminCloneBots` 保留 surface 身份位，接入时走同一配置。

### 2.1 领域对象实现状态（2026-12-21 核对代码）

| 文档对象 | 状态 | 说明 |
|---|---|---|
| Subject / Content / Rating / AdmissionReview / Visibility / IndexPolicy | ✅ | `models.rs` / `index_contract.rs` / 收录审核与四榜已在运行 |
| SubjectCollector（Bot 管理员增量采集） | ✅ | `sousou-core::models::SubjectCollector` + `sousou-core::collector` 状态机；F/E/D 后仅管理员采集；频道/群消息增量、F 后激活、失权停采与通知已落 |
| Relation\* / InterestCluster | 📋 | 未建 |
| UserPreference / UserBehaviorProfile / UserSignal / UserSeenState | ✅ | `sousou-core::user` + 迁移 0050 |
| UserFeedback | 🟡 | 只有「不感兴趣」走 `traffic_events`（`not_interested`）；屏蔽/退订未独立建模（退订=偏好字段） |
| DigestSubscription | ✅ | `UserPreference.digest_subscribed` + `bot_jobs` 日报投递 |
| ProductSurface / ProductPipelineConfig | ✅ | E01：`sousou-core::product_pipeline` 统一 surface / 配置 / 阶段报告 / 降级契约；搜索、Bot 发现页、MiniApp 分类关键词、日报已接入 |
| RecommendationCandidate / SlotPolicy / SessionCursor / Impression / Feedback | 🟡 | 发现页已有对应函数/结构；Impression/Feedback 复用 `traffic_events`，无独立类型 |
| CrawlSource / CrawlTask / CrawlCheckpoint | 🟡 | `CrawlTask` + `CrawlCheckpoint` ✅；`CrawlSource` 只是 `CrawlTask.source` 字符串，无来源类型/端口 |
| TaskLease / RateLimitBudget | ✅ | `TaskLease`（task_id / owner_node / lease_until / attempts）贯穿调度器、存储与 Agent API；`RateLimitBudget`（迁移 0055 + Memory/PG）共享账号租约、冷却、flood wait、日计数与关键词采集周期互斥；`MtprotoAccountPool` 领取前合并共享状态并原子占用账号 |
| IndexDocMapping / IndexCatalog / IndexSplit / IndexSnapshot | ✅ / 🟡 | 本地单目录逻辑世代 + 共享 catalog（`0056`）；split 含 time_range / tags / node_id / mapping_uid；DocMapping v5 驱动 fast field / facet；`source_id` 预留未写 |
| SearchPlan | ✅ | B03：catalog 剪枝、每 leaf 预算、远程 leaf 端口、root 合并；真实远程节点未部署 |
| CandidateProvider / FeatureProvider / FilterPolicy / ScoringPolicy / SlotPolicy / SideEffect | 🟡 | 搜索侧已有同名具体结构体（非可插拔 trait）；发现页未接统一管线；E02 `SideEffectPort` 已可替换，重副作用延迟队列 |
| BotInstance | ✅ | `models.rs` / `bot_instances` / 后台系统BOT、克隆BOT 分页与增长 |
| CloneBotSurface | 📋 | 克隆 BOT 由后台与子 Bot 模块实现，无独立领域类型 |
| Annotation / TaxonomyKey / Annotator / SubjectProfiler | ✅（R0 收口 2026-12-22，见 `docs/archive/architecture-gap-audit-2026-12-22.md` §5.1） | Annotation / Taxonomy / Annotator / SubjectProfiler 已落 core+algo；五类内容适配器 + AnnotatorRegistry；审核结论入表并按 Rule/Model/Human 分源；存储层人工优先守卫；Badge 只读 active 标注；DocMapping v5 投影（`risk_tags`、category/tier/language fast field）；版本化重打 |

### 2.2 统一标注层（Annotation Layer，P0-0，2026-12-22 锁定）

> 领域前提（2026-12-22 锁定）：**唯一主体是频道/群组（档案袋），内容是主体下的档案资料，不存在“外来的内容对象”。** 入口探测分流：频道/群组链接走收录初筛（浅提取 → 规则门禁 → AI 通过给 G → 人工通过 → 全采 → 完成给 F）；内容链接找到所属主体、归档其下、打标分类，是否建索引完全由规则门禁决定；已收录主体由 Bot 自动获取的最新内容走同一条内容标注 / 入库 / 索引链路。两条路径最终汇入同一套内容索引。
>
> 决策：**旧 `marks.rs` 的“读时推导展示标记”设计退役**，升级为通用标注层。现有抽取算法（ValueGate / keywords / simhash / media_fingerprint / video_vertical / AI 初筛 / 人工分类与评级）保留并成为第一批 Annotator 适配器；`marks.rs` 最终只做 **Badge 投影**（从标注派生供展示），不再自行推导。

**四样东西分开（不得混用）**：

- `Annotation`（标注）：带来源与证据的标签/分数记录，是资产；
- `Representation`（表示）：嵌入向量、媒体簇/相似簇 ID；
- `Feature`（特征）：供排序/过滤/策略读取的派生数值；
- `Badge`（徽章）：面向界面的展示投影（由标注派生）。

**Annotation 契约（逻辑字段）**：`subject_type`(content|peer) / `subject_id` / `key` / `value`（bool | enum | multi-enum | number | string）/ `confidence` / `source`(rule|model|human|import) / `source_version` / `evidence`（规则 id、关键词片段、模型名、人工备注）/ `status`(active|superseded|retired) / `created_at` / `expires_at`（只对评估类）。

**Taxonomy 标签字典（唯一事实，注册表而非写死枚举）**：每个 key 声明 facet、值类型、允许来源、索引策略（none / fast field / facet / tag）、基数上限、是否可人工改、是否硬红线、主体聚合方式、TTL。**必须控制基数**：低基数、要过滤/剪枝/分面的 key 才进索引（学 Quickwit tag 基数上限 + Tantivy fast field/facet）；高基数（实体、簇 ID、证据）落标注表/JSON。

**Facet 分层（框架要宽、第一批 key 要精）**：

| Facet | 含义 | 第一批 key（示例） |
|---|---|---|
| 事实层 | 客观、确定性抽取 | doc_kind / media_kind / language / has_media / duration_bucket / size_bucket / media_codes / source_peer / published_bucket / hashtags / links / file_mime |
| 语义主题 | 内容讲什么 | topic_l1 / topic_l2（多标签+分）/ entities / audience_hint |
| 质量价值 | 值不值得看 | quality_tier / low_quality / lure / short_preview / originality / completeness |
| 安全风险 | 红线与违规（可继续扩细分，带 source + score） | safety_redline / csam_suspect / adult / nsfw / violence / illegal / gambling / fraud / keyword_stuffing / spam / ad_solicitation / impersonation |
| 关系结构 | 重复与来源关系 | content_cluster_id / duplicate / forward_of / similar_peers |
| 行为反馈 | 用户侧信号投影 | impression / click / inline_chosen / miniapp_like / ad_click / not_interested / report / fatigue |
| 运营人工 | 人审与运营 | editorial_category / rating_tier / review_reason / featured / pinned |

**五类内容适配器 + 一个主体聚合器**：

- Video（文本 + 番号 + 时长/分辨率/大小 + 指纹 + 诱饵判定）；Photo（文本 + 尺寸/比例 + 指纹/重复簇，后续可接 OCR/NSFW 模型）；Audio（时长/码率/大小 + 音频指纹）；Post/Article/Message（文本 + 链接/提及/话题 + 转发链 + 风险规则）；File/Sticker（文件名/MIME/大小/hash/重复簇/命名风险）。新增内容类型只加适配器 + 注册 key，不改内核。
- `SubjectProfiler`：按时间窗把内容标注汇成主体画像（主题 Top-K、风险计数、成人占比、媒体类型分布、更新频率、质量分布）→ `peer_*` 标注/画像快照，作为后续主体评分与发现页特征（本轮不改评分公式）。

**标注管线时序（唯一入口）**：

1. 入库同步：便宜事实抽取 + 硬红线（SafetySentinel，不可覆盖）+ 规则风险 → 写标注并决定 gate_reason；
2. 入库后异步：主题分类、AI 初筛、跨频道重复聚类、未来模型 → 追加标注，不阻塞入库；
3. 审核抽屉：展示标注 + 证据，人工可改（source=human）；优先级：红线 > 人工 > 规则 > 模型；
4. 版本升级：按 source_version 只重打受影响的 key，不重抓原文；superseded/retired 保留历史；
5. 主体聚合：内容标注变化后按批重算主体画像。

**五处消费（否则不算资产）**：索引投影（fast field/facet/tag，检索过滤与剪枝）、Visibility Policy（Allow/Hide/Downrank/Label + 原因码）、特征与排序/发现（主题亲和、簇去重、质量分）、审核与后台（抽屉证据与人工修正）、统计与画像（主体聚合、指标面板）。

**验收（P0-0）**：① 标注表 + Taxonomy 注册表 + Annotation / Annotator / SubjectProfiler 契约落 core；② 现有 marks / ValueGate / video_vertical / keywords / simhash 全部迁为 Annotator，旧读时推导删除；③ 至少 5 个 key 进入 DocMapping 并被检索过滤/分面使用；④ 审核抽屉显示标注来源/证据并能人工修正；⑤ 版本重打可一条命令跑通且有测试。

## 3. 分层与扩展点

```text
展示适配器        Bot / MiniApp / 日报 / 后台
      ↓
产品用例          Search / Discovery / CategoryKeyword / DailyDigest
      ↓
Pipeline 内核     CandidateProvider → FeatureProvider → FilterPolicy
                  → ScoringPolicy → SlotPolicy → SideEffect
      ↓
领域契约          Subject / Content / UserPreference / UserSignal / Policy
      ↓
索引与存储适配器  Tantivy / Vector / Postgres / Redis / 对象存储
      ↓
采集适配器        WebMirror / MTProto / 第三方搜索 / 用户提交 / 相似频道
```

- 第一节点可以运行全部角色：`ingress / crawler / curator / indexer / searcher / scheduler / notifier`。
- 角色是配置，不是代码分支；节点加入/退出只影响任务分配和查询路由。
- 所有持久化事实在 Postgres/Redis/对象存储；节点本地只做缓存和索引分片。

**各层现状（2026-12-23）**：

| 层 | 状态 | 实情 |
|---|---|---|
| 展示适配器 | 🟡 | Bot / MiniApp / 日报 / 后台都可用；未抽统一 `SurfaceRenderer`；E03 已收口：`console.rs` 约 525 行入口 + `console/*`，`handlers.rs` 91 行入口 + `handlers/*`，`admin.js` 4 行入口 + `admin/js/core.js`、`navigation.js`、`shell.js`、`views/*.js`（10 个视图）；业务页面/用例已按视图与用例分模块 |
| 产品用例 | 🟡 | Search / Discovery / DailyDigest 在 `sousou-index` / `sousou-core` 有对应用例函数；未统一成产品用例层，部分仍直接在 HTTP/Bot 入口编排 |
| Pipeline 内核 | 🟡 | 搜索：`HomeMixerPipeline` 七阶段组件化 + golden；发现页：`sousou-core::discovery` 函数集（打分/槽位/游标），未共用同一 `PipelineConfig` |
| 领域契约 | ✅ | `sousou-core`：Subject/Content/Visibility/IndexPolicy/User*/Discovery*/Traffic |
| 索引与存储适配器 | 🟡 | 本地 Tantivy + Postgres/Memory 存储 + Embedder trait + B08/B09 HTTP remote leaf/indexer 适配器；含 B12 本地物理 sharded split；无对象存储；共享 catalog 已落，本地 `catalog.json` 仍为本地持久化 |
| 采集适配器 | 🟢 | 候选发现：`CrawlSource` + `SourceAdapter` 注册表（文本导入 / 雪球 / 相似频道 / 关键词搜索引擎 / 搜索群 / 第三方 Bot）已接，配置默认关闭；抓取执行（WebMirror / MTProto / 文章 / Bot 增量）保留调度器通道 |

- 「第一节点运行全部角色」：✅ 可运行；✅「角色是配置」：`NodeRoleSet` / `NodeStartPlan`（`SOUSOU_NODE_ROLES`，默认全角色）按 ingress / crawler / curator / indexer / searcher / scheduler / notifier 决定启动单元。
  **C-5（2026-12-27）起 crawler / curator / indexer 已是三个独立启动单元**：`crawler` 起采集 worker（crawl + 刷新 + 关键词发现 + 协议号清扫 + 节点心跳）、`curator` 起周期复检循环（`rereview_all`，`CURATION_REREVIEW_INTERVAL_SECS`）、`indexer` 起索引 janitor（物理删除回收 / catalog 历史裁剪 / `crawl_sync_changes` TTL）；节点心跳上报的 `collector_nodes.capabilities` 也只列本节点真正启动的角色。`ingress`/`notifier` 仍可在同一 Bot 运行时内分别开关。
- ✅「所有持久化事实在 Postgres/Redis/对象存储」：任务、会话、事件、偏好、画像都在存储层（Postgres 或测试内存实现）；索引 catalog 已有本地 `catalog.json` + 共享事实层（Memory/Postgres）双写（B01），B12 已落本地物理 shard 目录/多 active split；对象存储未做。

## 4. 分布式与多节点

### 4.1 采集

- ✅ `CrawlTask` / `CrawlCheckpoint` 已落地；`CrawlSource` 类型化（`CrawlTask.source` / `DiscoveryLink.source`）+ `CrawlMeta` 来源元数据；抓取通道仍按目标类型分发；
- ✅ 任务持久化队列：`claim → lease → 续约（心跳）→ complete/retry`，完成回写带租约围栏；
- ✅ 主 worker 也注册 `node_id`，统一租约领取；`pop_crawl_task()` 已移除；
- ✅ `mtproto_pool` 账号租约、flood_wait/cooldown、similar 间距/日配额与 resident 计数经共享 `RateLimitBudget` + `crawler_accounts` 跨节点协调；节点崩溃租约到期可接管；
- ✅ 按目标去重入队、结束后可按新 stage 重新入队；租约过期自动接管；被接管旧节点回写被拒（409）；
- ✅ `CrawlCheckpoint` 分开 `newest_cursor`（刷新）与 `oldest_cursor`（补历史）；群组 F 不追全量历史。

### 4.2 索引

- ✅ 每次 commit 发布逻辑世代 `IndexSplit` 并写入 `IndexCatalog`（带 `time_range / tags / node_id / mapping_uid` 等元数据）；共享 catalog 已落；`source_id` 预留未写；
- ✅ `SearchPlan` / catalog 剪枝 / 每 leaf 预算 / 本地+远程 leaf 分发与 root 合并已落（B03 端口/stub；B08 已落真实 HTTP 远端 leaf 服务与客户端，端到端测试通过；B12 已落可配置物理 sharded split）；
- ✅ 第一节点本地仓库 + 本地 Tantivy / Qdrant adapter；B02 已收口：`SearchEngine::from_ports` 注入 `LexicalIndex` / `VectorIndex` / `CandidateSource` / `RemoteLeafClient`，远端 stub 写入与远程 leaf 契约测试通过；B08 已落真实远程 searcher HTTP leaf；B09 已落真实远端 lexical indexer HTTP 写路径；B12 已落可配置物理 sharded split；
- ✅ 批量 `upsert_documents` 一次 commit + `reader.reload()`；`is_indexed` fast field 查询前过滤；无逐条 commit；请求级固定快照 + 版本化游标 + 删除宽限期已落（B04）；

### 4.3 服务与副作用

- ✅ 业务状态都在存储层；进程内 `PendingInputs` / `group_card_seen` 只是可丢缓存；🟡 Bot 更新仍是单进程消费，未做共享队列分发。
- 🟡 Session Store / Impression Store（`user_sessions` / `traffic_events`）在 DB，可共享；Candidate / Feature 仍是进程内实现。
- ✅ 每个候选源有超时和 fail-open；E02 `SideEffectPort`：轻量同步带超时，重型副作用入 `bot_jobs` 持久化队列由独立 worker 执行/重试，失败可观测且不阻塞首屏。
- 双节点模拟测试现状：✅ 租约过期接管、租约独占、非持有者回写被拒、入队去重；✅ B08 真实 HTTP leaf 分发与 root 合并（`remote_leaf.rs`）；✅ B09 真实 HTTP remote indexer 写入/删除/catalog 同步（`remote_indexer.rs`）；✅ B10 两 HTTP leaf + writer 跨节点读写闭环与并发重复写入幂等（`multi_node_topology.rs`）；✅ B12 物理 sharded split 发布/共享 catalog/split 路由（`sharded_split.rs`）；📋 双节点并发共享 session/已看 未覆盖。

### 4.4 节点拓扑与共享状态

```text
Node 0（当前）
  roles = ingress + crawler + curator + indexer + searcher + scheduler + notifier

共享事实层
  Postgres: subjects/content/crawl_tasks/leases/checkpoints/catalog/user/impressions
  Redis: 锁/限速/短期缓存（可重建，不作为唯一事实）
  对象存储/本地盘: IndexSplit 文件与元数据

未来节点
  Node 1 crawler      Node 2 indexer      Node 3 searcher
  Node 4 ingress      Node 5 notifier
```

- 🟡 采集侧：租约过期自动接管 + 围栏回写已有测试；索引/搜索侧已有 B08 remote leaf / B09 remote indexer 真实 HTTP 适配器与 B10 双叶闭环测试；独立索引进程的故障接管/租约仍待补。
- ✅ 现状单 ingress 消费 Bot 更新（不抢 offset）；`notifier` 可独立为 `bot_jobs` 共享消费者；共享原始 Update 队列已评估（`docs/bot-update-queue-evaluation.md`：单 Token 单消费者约束下暂不造表，记录触发条件与前置）。
- ✅ Search 无状态、本地缓存可丢；✅ `SearchPlan` / `SearchCoordinator` / `LeafSearcher` 已落，split 定位读取共享 catalog（B01/B03）；本地 `catalog.json` 仅作本节点持久化。
- ✅ 采集 ✅（持久化队列 + 租约）；通知 ✅（`bot_jobs` 持久化队列）；索引写入已有发布锁（B07）与远端 indexer HTTP 写路径（B09）；索引任务独立队列/租约仍待补。
- ✅ 阶段 6 起采集侧多节点测试已纳入；B08/B09/B10 已补真实 HTTP remote leaf/indexer 与双叶闭环/重复写入测试。

## 5. 已锁定的业务决策

1. **内容全量入库**：所有门禁原因（`safety_redline / csam / gambling / fraud / keyword_stuffing / low_value_noise / lure_ad / promotion / cross_posted_ad`）入库 `hidden + gate_reason`，不物理删除；索引开关可人工打开/关闭。
2. **主体开关与单条开关分离**：主体隐藏时不删除/不改写单条状态；主体恢复时只恢复单条原本开启的内容。
3. **F 完成条件**：
   - 频道 F = 有界历史采集完成（上限可配置）；
   - 群组 F = 主体档案 + 近期活跃样本（窗口/条数可配置）+ 活跃指标 + 分类/风险标记完成，不要求全量历史；
   - F 只在完成事件后写入并通知；人工通过只代表进入采集，不代表 F。
4. **Bot 发现页顶部推荐区 = 频道/群组/内容结果**；
   - 实体槽位使用 D4E3F2G1 + 动态补位；
   - 换一批只刷新顶部实体区，使用 session/已看/疲劳，不使用纯 hash 重抽；
   - 点击复用现有结果动作。
5. **MiniApp 发现页**：不加上方实体推荐区、不加换一批；只做分类按钮 → 个性化关键词排名；关键词不套 D/E/F/G；身份必须通过 websession/initData 验证。
6. **用户画像**：显式偏好（城市、领域、内容类型、语言、日报订阅）+ 行为推断（从交通事件/search_tasks 读时聚合）分层；城市仅用于局部场景，不做全局权重。
7. **日报**：复用 `notify.rs` + `bot_jobs` + `notify_templates`，作为 DiscoveryEngine 的 Consumer；支持订阅、频控、退订、模板编辑、曝光/点击回写。
8. **评分**：本轮不改四榜公式、内容质量公式和现有搜索主评分；后续如需改动单独立项并有回放/评测。
9. **旧契约覆盖**：`docs/discover-more-slot-contract.md` 的“MiniApp 完全不动”旧口径以本文为准（MiniApp 仍不做实体推荐区/换一批，但分类关键词可以个性化）。

10. **收录主体的 Bot 管理员前提与增量采集**：
   - 被收录频道/群组必须 Bot 管理员；记录权限快照（`can_post_messages` / `can_edit_messages` / `can_delete_messages` / `can_restrict_members` / `can_promote_members` / `can_change_info` / `can_invite_users` / `can_pin_messages` / `can_manage_topics` / 等）；Bot 被降权/移除即 `collector_state=admin_lost` 并停止增量。
   - 采集目标分六类：主体档案；内容（频道有界历史+新帖，群组近期样本+新消息）；活跃指标；关系；治理/审核；转化/运营。
   - 频道增量：Bot `channel_post` / `edited_channel_post` + WebMirror/MTProto 历史/对账；群组增量：Bot 消息/编辑/反应 + `chat_member` / `chat_join_request` + 活跃聚合，不追全量历史。
   - Bot API 不提供任意历史消息/搜索历史/完整成员枚举；频道浏览量/转发等指标按实际可得来源补；Bot Token 只能由单个 ingress 消费，更新写共享队列。
   - 现有 `handle_message` 不是群消息归档器，需补 `channel_post` 与群消息采集路径。
11. **克隆 BOT 后台管理**：
   - `BOT管理` 收敛为 `菜单编排 / 系统BOT / 克隆BOT`；系统 BOT 与用户克隆 BOT 分页，避免同一克隆 BOT 两页重复操作。
   - 用户列表 `频道/群组/bot` 拆为三个落点：频道 → `#collection?kind=channel&source=<uid>`，群组 → `kind=group`，Bot → `#cloned-bots?source=<uid>`；0 置灰。
   - 克隆 BOT 页列：来源（owner 用户）/ 渠道（克隆 Bot 自身）/ 类型（克隆 BOT）/ 人数（近 7 天活跃用户）/ 功能状态（启用、资料对齐、收益能力、profile mode 等真实字段）/ 操作；抽屉显示 7/30 天每日增长数据（活跃用户、搜索、曝光/点击等，来自 `search_tasks` / `traffic_events` 按 `bot_username` 聚合）。
   - 克隆 BOT 作为运维管理来源/渠道：`bot_username` 是唯一渠道身份；所有系统/克隆 Bot 都进入渠道选项；统一 `search_tasks.bot_username`、`admission_reviews.source_bot_username`、`search_logs` 渠道归因。

12. **统一标注层替代旧标记设计（2026-12-22）**：
   - 内容/主体打标统一走 `Annotation`（value / confidence / source / version / evidence）+ `Taxonomy` 注册表 + 内容类型 `Annotator` 适配器 + `SubjectProfiler` 聚合；
   - 标注 ≠ 徽章：`marks.rs` 只做 Badge 投影；旧的读时推导标签设计退役，不留兼容；
   - 来源优先级：安全红线（SafetySentinel 硬前置）> 人工 > 规则 > 模型；非硬红线允许人工修正，红线不可覆盖；
   - Facet 分层：事实 / 语义主题 / 质量价值 / 安全风险 / 关系结构 / 行为反馈 / 运营人工；框架要宽、第一批 key 要精；低基数才进索引，高基数落表；
   - 版本化重打：规则/模型升级只重算对应 source_version 的 key；
   - 标注表只存“判断/结论类”标注（安全、质量、主题、关系、人工结论）；事实字段（doc_kind / published_at / has_media / media_codes / source_peer_id 等）留在文档与索引里，不重复写表；写入批量化，入库与索引共用一次规则计算；
   - 标注环节 = 基类 + 适配器：`Annotator` 是基类，规则 / 模型 / AI / 人工 / 第三方都是适配器，原有规则与学到的做法平级；适配器只产标注，不决定是否建索引、不决定展示（由规则门禁与索引/展示策略统一消费）。

13. **结果展示与点击（2026-12-22 锁定，星索式直链）**：
   - 每条搜索结果 = 来源名（频道名/群组名，可点 → `https://t.me/<username>`，原生打开频道/群组）+ 清洗截断后的标题（可点 → 采集到的内容链接 `https://t.me/<username>/<message_id>`，原生跳到该帖）；
   - 不显示正文，不做摘要 / Snippet，不做 rich_body 与内嵌超链重建；结果链接不经 `/r/<token>` 或 `/api/traffic/open` 中转；
   - 广告点击仍走 `/r/<token>` 追踪；Inline Query 的 `chosen_inline_result` token 保留；自然结果的点击监控暂缺（后续再设计，不为此加中转）。
14. **用户面只走既有交互契约**：Bot 结果消息 = 关键词搜索 + 原有分类按钮（频道/群组/视频/图片/音乐/消息/文件/机器人）用同关键词按类型重查 + 原有最新/过滤/下一页/返回；MiniApp = 输入框搜词 + 既有类型/分类切换（`facets.kind` / `branch` / `category`）。不新增筛选界面、不加与既有契约平行的过滤字段；后端增强只能让既有按钮/切换的结果更准更快，做到用户无感。

> 落地状态（2026-12-22）：第 1~9、11 条已实现并测试；第 10 条中 Bot 管理员前提、权限快照、`channel_post`/`edited_channel_post`/群消息与编辑增量、F 后自动激活监听、失权停采与通知已实现；共享原始 Update 队列已评估（见 `docs/bot-update-queue-evaluation.md`，当前单 ingress + 独立 notifier）；第 7 条日报已接入入队 served + /start 打开/点击回写（热词搜索深链、推荐主体承接卡深链，统一 traffic_tokens/traffic_events）；E04 通知资格链已落（退订 / 去重 / 频控 / 静默时段，关键通知直达）；第 12 条 P0-0 仅首批落地，剩余缺口见 `docs/archive/architecture-gap-audit-2026-12-22.md` GAP-A01~A07；第 13、14 条已实施。

## 6. 实施顺序

> 阶段状态：✅ 已完成 ｜ 🟡 部分完成 ｜ 📋 未开始。完成情况以 `PROJECT_STATE.md` 与代码为准。

### 阶段 0：契约冻结与基线 — ✅ 已完成

- 固化本文与相关单点契约；
- 完成参考机制映射、端口/适配器清单、留出未来扩展点（见 1.1）；
- 按第 7 节影响面地图逐个确认受影响文件/表/接口/测试/文档；
- 跑现有基线测试并记录结果。

### 阶段 1：分布式采集与完成策略 — ✅ 已完成（采集侧；索引侧不在此阶段）

- NodeRuntime/CollectorNode 接入主 worker；
- CrawlCheckpoint 双游标；
- 频道/群组 CompletionPolicy；
- F 后置写入/通知；
- 双节点租约测试。

### 阶段 2：可见性/风险/索引策略 + 索引内核 — ✅ 已完成（本地形态 + 共享 Catalog/SearchPlan + 物理分片 + 真实远程节点；对象存储仍后续）

- Visibility/Risk/IndexPolicy 分层；
- DocMapping + fast field；
- 批量 Tantivy 提交、快照读、查询前过滤；
- IndexCatalog/IndexSplit 骨架（本地 adapter）。

### 阶段 3：Pipeline 内核与搜索回归 — ✅ 已完成（搜索管线；发现页另见阶段 5）

- `HomeMixerPipeline` 抽为 `ProductPipelineConfig` 与组件；
- golden test 锁定行为一致；
- fail-open、副作用、指标。

### 阶段 4：用户信号与画像服务 — ✅ 已完成

- UserSignal 统一投影、UserPreference、UserBehaviorProfile；
- Session/Impression/已看基础；
- 身份校验（Bot uid / MiniApp initData）。

### 阶段 5：发现页、分类关键词、日报 — ✅ 已完成

- DiscoveryEngine + Providers + Scoring + SlotPolicy + SessionCursor；
- Bot 实体推荐 + 换一批；
- MiniApp 分类关键词个性化；
- 日报 Consumer 与通知层；
- 用户兴趣补充入口；
- 后台 `系统BOT / 克隆BOT` 分页、用户列表 `频道/群组/bot` 三链接、每日增长抽屉。

### 阶段 6：反馈闭环与多节点验证 — 🟡 部分完成（反馈闭环 / 指标面板 / 采集租约围栏与双节点 HTTP 测试 / 共享 catalog + 真实 HTTP remote leaf 检索 + 真实 HTTP remote indexer 写路径 + 物理 sharded split ✅；更强表示/模型 📋）

- 曝光/点击/不感兴趣回写；
- 探索/评测/指标面板；
- 真实第二节点接管 crawler/indexer/searcher；
- 后续再评估更强推荐表示/模型。

### 阶段 7：P0 执行包（2026-12-22 锁定，✅ 已完成）

> 来源：`docs/archive/reference-essence-audit-2026-12-22.md` 第 4 节。顺序即实施顺序；P0-0 是其余各项的共同前置。现状：P0-0 已收口；P0-2 的 Node 0 本地快照/版本化游标/删除宽限期（B04）已收口；P0-4 搜索主链已落；P0-7 的 fast field / phrase / exclude / range / facet 聚合（B06）已收口；P0-8 的发布锁/原子 checkpoint/time-to-search（B07）已落；B08/B09/B12 已落真实远端 searcher leaf、lexical indexer 写路径与物理 sharded split；B10~B13 与 RI-01~RI-08 亦已完成，P0-0~P0-8 全部收口；逐项偏差、证据与修复顺序见 `docs/archive/architecture-gap-audit-2026-12-22.md`。

- **P0-0 统一标注层**（见 §2.2）：Annotation 契约 + Taxonomy 注册表 + 五类 Annotator + SubjectProfiler；旧 marks 读时推导退役；验收见 §2.2。
- **P0-1 SplitMetadata 补全 + Catalog 共享事实层**：补 time_range / tags / maturity / source_id / node_id / delete_opstamp / num_merge_ops / doc_mapping_uid；catalog 落 Postgres；查询能列出候选 split 并证明剪枝。
- **P0-2 SearchPlan / Root / Leaf 本地 fan-out + 快照 + 游标 + 删除宽限期**：`SearchCoordinator` 读 catalog 生成 `SearchPlan`（候选 split、剪枝、每 leaf 预算、快照标识）→ `LeafSearcher` 本地 adapter（Node 0 本地 fan-out，远程 searcher 只换 adapter）→ root 合并 partial top-K / 聚合；每请求钉住快照/世代；版本化游标（sort key + 快照标识 + 版本）；GC 宽限期 > 游标 TTL；确定性 tie-break；并发写入期间翻页不重不漏。**当前进度（2026-12-22）**：B04 已落（`PinnedSearchCoordinator`/`TantivyLexicalSnapshot`/`SearchSnapshotStore`/版本化 cursor/Bot·MiniApp·Inline·API 全切/`pending_deletes` 删除宽限期 + 并发写与宽限测试）；B01/B03 已落（共享 catalog 剪枝、每 leaf 预算、`RemoteLeafClient` 端口、root partial top-K 合并、失败 fail-open）；B08 已落真实 HTTP remote searcher leaf（`SOUSOU_REMOTE_LEAVES` + `/api/index/leaf/retrieve` + `HttpRemoteLeafClient`，端到端测试通过）；B09 已落真实远端 lexical indexer HTTP 写路径（`SOUSOU_REMOTE_INDEXER_URL` + `/api/index/lexical/*` + `HttpRemoteLexicalIndex`，端到端测试通过）；B12 已落可配置物理 sharded split（`SOUSOU_LEXICAL_SHARDS`，每 shard 独立目录/IndexSplit，shared catalog active_splits + split_id 路由）。
- **P0-3 资源预算与 QualityFactor**：按资源分池预算（向量嵌入等外部调用、未来远程 leaf；不是给所有搜索一个总闸）；简化 QueryCost；QualityFactor 按可调宽度自适应降载（延迟/失败升高 → 收窄召回宽度、缩短或跳过可选路，恢复后回升；先观测再启用阈值）；过载指标可看。 **当前进度（2026-12-23）**：B05 已落——`QueryCost`、QualityFactor（默认 shadow + 观测/降级/过载计数）、独立嵌入/远程 leaf `ResourcePool`（配置与等待/在飞/最大等待指标）、`/api/metrics` 与后台总览“搜索资源池”区；查询向量 single-flight + 有界缓存沿用；不做全局搜索总闸。
- **P0-4 失败分类 + FailOpenPolicy + 备份管线**：Client/Server/Timeout/Safety/Config 分类；每类明确降级或报警；搜索主排失败回退基础关键词；发现页回退热词/榜单。 **当前进度（2026-12-23）**：C04 已落——搜索主备链、Bot 发现榜单→热词→固定兜底、MiniApp 分类接口（degraded/reason + 内置分类兜底）及 `DiscoveryRuntimeMetrics` 均可观测。
- **P0-5 Visibility Policy Engine**：surface + 主体/内容标注 + gate_reason + viewer 关系/设置 + 风险 → Allow/Hide/Downrank/Label/AgeGate + reason_codes；散落判断收口；SafetySentinel 硬前置。 **当前进度（2026-12-23）**：C01 已落——`VisibilityPolicy` + `VisibilityFlags` 输出五类 action / reason_codes，搜索、发现实体候选与 Bot 详情共用；SafetySentinel 仍为硬前置。
- **P0-6 三层事件与疲劳/多样性/探索**：Served 独立于 Impression/Click；已看去重（布隆或等价）；疲劳打分；debunch；小比例随机探索；固定位选择器；指标面板扩展。 **当前进度（2026-12-23）**：C02 已落——served 独立层、page-1 impression 去重与曝光计数修正、搜索已看去重/疲劳、确定性小比例探索、页内同主体 debunch、固定 D/E/F/G 槽位与漏斗指标面板。
- **P0-7 索引字段与查询能力升级**：posted_at / peer_id / category / tier / language / risk 等 fast field；phrase（positions）/ exclude / range / boost；facet / 聚合计数；与 P0-0 的索引投影共用同一 key 注册表。结果卡不做摘要 / Snippet。 **当前进度（2026-12-23）**：B06 已落——`DocMapping` v5 将 category / tier / language 纳入强制 fast field，published_at / source_peer_id 纳入 taxonomy fast-field 注册；写入投影 category / tier / language；`SearchRequest` 支持 after/before 与 category/tier/language facet；Tantivy 支持 phrase/exclude/range 与本地 fast-field facet 聚合；后台白名单接口 `/api/admin/index/facets` 可查；结果卡仍不显示摘要 / Snippet。
- **P0-8 采集→可搜可观测与原子发布**：arrival→searchable 的 time-to-search；阶段转化计数；split 发布与 checkpoint 原子更新 + 发布锁；管理面板可见。**当前进度（2026-12-22）**：B07 已落（`PublishLock` 跨节点租约 + `0053_publish_lock.sql`；`publish_documents_with_checkpoint` 发布口；`finalize_publish` 同事务写 checkpoint + 发布日志 + `IngestMetrics`；后台总览展示平均/P95 time-to-search、阶段计数与发布状态；并发/幂等/失败重试测试通过）。B12 已落物理 sharded split；仍缺：跨节点对象存储发布和自动 stale-preparing 回收（共享 catalog 已由 B01 落地）。

> 阶段 7 之后（P1，详见审计文档）：远程 searcher adapter、merge/compaction/janitor/retention、管线配置化 + FeatureMap + Gate/Params/AB、Blender + 轻排重排、采集调度优化、关系图特征（通知资格链已由 E04 落地）。

## 7. 影响面地图（契约冻结和验收基线必须同步）

| 契约/改造 | 主要受影响代码/数据 | 影响类型 | 验收关注 |
|---|---|---|---|
| Node/TaskLease/分布式采集 | `sousou-core/src/models.rs`、`traits.rs`、`sousou-storage/{memory,pg_redis}.rs`、`sousou-crawler/src/scheduler.rs`、`sousou-admin/src/console.rs`、迁移 | 数据模型、任务调度、接口 | 节点注册/心跳、租约接管、幂等、限速共享、双节点测试 |
| CrawlCheckpoint/CompletionPolicy/F | `web_mirror.rs`、`scheduler.rs`、`console.rs`、`admission_reviews`、`sousou-server/tests/server_contract/curation.rs`、`docs/submission-review-flow.md` | 采集行为、审核状态、通知 | G→F 真能补历史；群组 F 不抓全量；F 仅在完成后写/通知；失败可恢复 |
| Visibility/Risk/IndexPolicy | `sousou-core/src/models.rs`、`sousou-index/{gate,engine,lexical,vector}.rs`、`sousou-admin/src/console.rs`、storage、迁移、`admin.js` | 状态语义、索引开关、内容标记 | 主体开关不覆盖单条；全量入库保留；管理员可手动开关；前后端字段一致 |
| 统一标注层 / Annotation | `sousou-core`（annotation 契约）、`sousou-algo`（marks→annotators）、`sousou-crawler`（入库同步抽取）、`sousou-index`（DocMapping 投影）、`sousou-admin`（审核抽屉/指标）、storage/迁移 | 领域模型、索引字段、审核与策略、展示 | 标注带 value/confidence/source/version/evidence；旧 marks 读时推导删除；关键 key 入索引；人工修正与重打有测试 |
| DocMapping/批索引/fast field | `sousou-index/{lexical,engine,vector}.rs`、新 `IndexCatalog/Split`、`sousou-algo/src/pipeline.rs` | 索引结构、性能、查询 | 批提交、快照读、预过滤、隐藏不占候选、索引可重建 |
| SearchPipeline 抽取 | `sousou-algo/src/{pipeline,query}.rs`、`sousou-core/src/models.rs`、`sousou-index` 调用、测试 | 排序编排、接口 | golden 对比结果一致；组件独立；fail-open；副作用不阻塞 |
| UserSignal/Preference | `sousou-core/src/{traffic,models,traits}.rs`、storage、admin/bot API、迁移 | 用户数据、隐私、身份 | 显式/推断分层；MiniApp initData；可编辑清空；不建平行事件流 |
| DiscoveryEngine/Surfaces | `sousou-bot/src/{discover_more,pages,queries,handlers,callbacks}.rs`、`sousou-admin/src/{console.rs,feed.js,admin.js}`、`docs/discover-more-slot-contract.md` | 推荐、展示、回调、协议 | Bot 实体推荐+D4E3F2G1；MiniApp 仅关键词；换一批不重复；个性化可解释 |
| Daily Digest | `sousou-bot/src/{notify,jobs}.rs`、`sousou-admin/src/console.rs`、通知模板、迁移 | 通知、订阅、调度 | 复用 bot_jobs/notify；频控/退订/模板；日报指标 |
| Bot 管理员采集/增量 | `sousou-bot/src/{handlers,group_modules}.rs`、`sousou-crawler`、`group_settings`、`traffic_events`、`search_tasks` | 权限快照、更新处理、指标 | channel_post/群消息分支、权限降级停采、增量幂等、A/B 边界 |
| 克隆 BOT 后台管理 | `sousou-admin/src/{admin.js,console.rs}`、`sousou-core/src/models.rs`、`sousou-storage`、`docs/sub-bot-contract.md` | 导航、列表列、抽屉、渠道归因 | 系统/克隆分页；x/x/x 三链接；每日增长；Bot 进入渠道选项 |
| 规则/文档 | `AGENTS.md`、`PROJECT_STATE.md`、`docs/*`、测试脚本 | 规则、契约、验收 | 契约与代码一致；过期规则清理；影响面不遗漏 |

## 8. 验收基线与检查清单

每次契约冻结/阶段收尾至少：

1. `cargo check --workspace`、`cargo test --workspace` 全绿；
2. `node --check` 检查后台入口与全部 `admin/js/**/*.js`（ESM 模块用 `node --experimental-default-type=module --check`）；
3. `cargo build -p sousou-server`，必要时重启并检查 `/api/health`；
4. 搜索 golden/回归对比（重构 Pipeline/索引时必须逐条一致，除非有意变更）；
5. 双节点模拟：租约接管、幂等、并发写、fan-out 合并（现状 🟡：租约接管/独占/围栏/入队去重、B08/B09 HTTP remote leaf/indexer、B10 双叶闭环与重复写入、B12 物理 sharded split 已有测试；共享 session/已看并发未覆盖）；
6. 数据迁移检查：旧数据可读、可回滚/可重建索引；
7. 文档同步：`AGENTS.md`、`PROJECT_STATE.md`、受影响 docs 与 UI 契约；
8. 影响面地图逐项勾选，未列出的模块若被改动必须补充原因。
9. 扩展性验收：新增采集源只加 SourceAdapter，新增索引实现只加 IndexAdapter，新增展示面只加 SurfaceRenderer/PipelineConfig，新增候选/特征/过滤/排序/槽位只加组件；不得要求改核心业务代码（现状 ⚠️ 仅「新增候选源」可通过 `CandidateSource` trait 达成；其余仍需改核心或入口文件，见第 10 节）。
10. 多节点验收不是可选：租约接管、split catalog、远程 leaf fan-out、共享 session/impression 必须可模拟验证（现状 🟡：采集租约侧、共享 catalog、B08/B09/B10 真实 HTTP 节点闭环已可模拟验证；独立进程外部部署与共享 session/impression 并发仍待补）。

## 9. 非目标 / 不做

- 不照搬 Twitter follow graph、SimClusters/RealGraph 的现成权重、145k 社区与重排模型；但保留 UserSignal / InterestCluster / RepresentationProvider / CandidateProvider 等抽象和可选适配器位；
- 不把 Quickwit 的产品化集群运维外壳当作当前部署依赖；但**必须实现其多节点核心契约**（split、catalog、root/leaf、checkpoint、剪枝、快照），第一节点只是本地 adapter 部署；
- 不把 D4E3F2G1 套到关键词；不把地区作为全局默认权重；
- 不新建平行用户事件库/画像库/通知层/推荐引擎；
- 不去掉 SafetySentinel、不做物理删除危险内容的捷径；
- 不在没有数据和评测前引入重模型。

## 10. 当前实现缺口（2026-12-23 更新）

> 原 28 项架构 GAP 已全部收口；B08/B09/B10 已落真实 HTTP remote leaf/indexer 与多节点闭环，B11 已落索引 janitor（保留策略/历史裁剪），B12 已落可配置物理 sharded split。当前剩余项见下方列表与 `docs/archive/architecture-gap-audit-2026-12-22.md` §5.4；设计位对象在实现前不得当作现状引用。

- ~~`last_crawled_msg_id` 仅一个最新游标~~（2026-12-21 阶段 1：`CrawlCheckpoint` 双游标 newest/oldest；旧字段保留作兜底）；
- ~~群组无历史完成路径~~（2026-12-21 阶段 1：`CrawlCompletionPolicy::GroupProfile` 不抓全量历史，主体档案+活跃指标即 F）；
- ~~人工通过立即写 F、通知并批量 `set_peer_documents_status(indexed)`~~（2026-12-21 阶段 1：人工通过只入队 full 采集，完成事件才写 F/通知；阶段 2：`SearchEngine::set_peer_visibility` 统一主体开关/驳回的检索面联动，不改写单条 status，`set_peer_documents_status` 已删除）；
- ~~`TantivyLexicalIndex` 逐条 commit 且检索后过滤~~（2026-12-21 阶段 2：已批提交；DocMapping v5 驱动 schema，`is_indexed` fast field 查询前过滤 hidden；`IndexSnapshot` 只读快照信息；`LocalIndexCatalog` 以 `catalog.json` 记录 split 世代；后续 B08/B09/B12 已补真实远程 leaf/indexer 与物理分片；对象存储仍后续）；
- ~~`spawn_workers` 使用 `pop_crawl_task()`~~（2026-12-21 阶段 1：主 worker 注册 `CollectorNode`，统一 claim/renew/complete 租约；租约接口已移除单机 pop）；
- ~~`discover_more.rs` 忽略 uid，仅接热词；MiniApp `/api/discover/categories` 匿名且无个性化~~（2026-12-21 阶段 5：Bot 顶部推荐走 DiscoveryEngine（榜单实体 + 热词补位）并按 uid 读画像；MiniApp 分类仅验签后个性化；阶段 6 补曝光/点击回写与反馈过滤（Bot 发现页不感兴趣按钮 2026-12-23 移除，事件与过滤保留））；
- ~~`docs/discover-more-slot-contract.md` 的 MiniApp 口径已过时~~（已按里程碑口径更新，并补阶段 6 曝光回写；不感兴趣按钮已收口移除）；
- ~~克隆 BOT 没有独立子导航 / 用户列表三链接 / 每日增长抽屉~~（2026-12-21 阶段 5 已完成）；
- **多节点进展**：B08 已落真实 HTTP 远端 searcher leaf；B09 已落真实远端 lexical indexer 写路径；B12 已落可配置物理 sharded split（`SOUSOU_LEXICAL_SHARDS`，每 shard 独立目录/IndexSplit）；仍待对象存储/外部独立进程部署。共享 catalog、SearchPlan 剪枝、root partial top-K 合并与 Node 0 本地 fan-out 已落并可通过 Memory/PG 与 stub 验证（采集侧已有节点心跳、租约独占、过期接管与租约围栏回写）；MiniApp 发现页曝光/点击已接统一事件流；日报 served/打开/点击已接；通知资格链（退订 / 去重 / 频控 / 静默）已由 E04 落地；
- `hot_keyword_meta.category_id` 由首条结果分类决定，分类关联过脆；
- 频道帖 / 群消息 / 编辑消息的增量采集统一由 `sousou-bot::collector` 接管（只归档，不改变群内搜索与群管行为）；
  reaction 事件已接入（C-3，2026-12-27）：`handlers/reactions.rs` 消费 `message_reaction_count`（匿名总数 →
  `set_document_reactions` 绝对值）与 `message_reaction`（单用户增删 → `add_document_reactions` 增量），
  写 `indexed_documents.reactions`（迁移 0068）；只更新已收录文档（`doc_id = msg:<peer_id>:<msg_id>`），
  未收录的消息不建行。其它活跃聚合事件（如 poll / boost）仍未接入。
- **文档中尚无代码对象的领域/端口（📋）**：`SurfaceRenderer`、`NotificationAdapter`、`InterestCluster`、`RepresentationProvider`、`CloneBotSurface`；`DiversityPolicy` / `Rescorer` 已由 B13 落地，`RetentionPolicy` / `IndexJanitorReport` / `run_janitor` 已由 B11 落地。
- **可插拔度继续收口**：B13 已为 `HomeMixerPipeline` 提供 `FeatureHydrator` / `DiversityPolicy` / `Rescorer` 注入点；`FilterPolicy` / `ScoringPolicy` / `SlotPolicy` 本体仍是具体结构体；发现页 Provider 是函数、展示适配器/通知适配器仍未抽端口。
- ~~**展示/用例层耦合**~~（E03 已收口，2026-12-23）：`console.rs` 约 525 行入口 + `console/*`、`handlers.rs` 91 行入口 + `handlers/*`、`admin.js` 4 行入口 + `admin/js/views/*.js` 已按用例与视图拆开；后续新增页面/用例按同一约定落模块，不再回写大文件。
- **角色配置化已落（D03）**：`NodeRoleSet` / `NodeStartPlan` 按 `SOUSOU_NODE_ROLES` 启停阶段；独立 indexer 可经 `SOUSOU_REMOTE_INDEXER_URL` 接入（B09）。C-5 起 crawler / curator / indexer 已拆成三个独立启动单元（见 §10 首条），notifier 独立进程拆分仍后续。
- ~~**IndexSplit 元数据不足**~~（B01 已收口：time_range / tags / node_id / mapping_uid / delete_opstamp 已写入，本地 catalog + 共享 catalog 双适配器、按元数据剪枝与持久化失败可观测已落；`source_id` 预留未写）。
- ~~**搜索管线副作用同步执行**~~（E02 已收口：`SideEffectPort` + Sync/Deferred 分类 + `bot_jobs` 持久化队列 worker + 超时降级 + `SystemMetrics.side_effect` 可观测）。
- **测试缺口**：B10 已覆盖 writer→remote indexer→root 双 HTTP leaf 闭环与并发重复写入幂等；B12 已覆盖物理 sharded split 发布/路由（`sharded_split.rs`）；📋 双节点并发共享 session/已看并发仍缺；split catalog 聚合、剪枝预算、remote leaf（B08）与 remote indexer（B09）鉴权/写入测试与 stub fail-open 已有测试。
- **小修已收口（2026-12-21）**：D/E/F/G 配额已从写死 `[4,3,2,1]` 收敛为 `app_settings.tier_quotas_defg`（JSON `[D,E,F,G]`，启动时载入搜索管线、发现页与日报，非法/缺失回退默认）；⚠️ 后台可视编辑入口尚未提供（待系统设置页统一收口）。

### 10.1 参考项目启发后续计划（2026-12-23 采纳；RI-01~RI-08 全部完成）

> 来源：`docs/archive/reference-inspiration-plan-2026-12-23.md`。此项不是原 28 项 GAP，不改变当前已收口结论、既有评分公式、`video` 基线、用户面交互契约与星索式直链结果卡；仅登记为后续计划，开工前需补实际影响面与验收基线。

| ID | 后续计划 | 建议顺序 | 主要落点 |
|---|---|---|---|
| RI-01 | ✅ 入口链接归一化与多候选扇出（明文 + `MessageEntity` 隐藏链接；一消息多候选拆独立任务） | P1 小修先行 | `sousou-core` 统一解析、`sousou-bot` 入口、`sousou-crawler` 候选提取 |
| RI-02 | ✅ 适配器健康与熔断契约（共享状态、多节点单探针、后台观测与人工恢复；契约见 `docs/adapter-health.md`） | P1 稳定性主线 | `sousou-core` 适配器健康端口、`sousou-crawler` Source/Fetch 适配器、`sousou-admin` 指标/后台 |
| RI-03 | ✅ 增量同步：缺口回填与变更缓冲（`pending_gaps` + 有界 `?before=` 回填 + 发布前覆盖/发布后回放 + 删除墓碑 + 租约围栏；契约见 `docs/incremental-sync.md`） | P1 采集正确性主线 | `sousou-core` 同步契约、`sousou-crawler` WebMirror/调度器、`sousou-storage`/`sousou-index` 发布口 |
| RI-04 | ✅ AnalyzerProfile 多语言分词适配器（可选 `multilingual_v1` + 映射/目录隔离 + 固定回归集基准；默认 `jieba_v1` 未切换，契约见 `docs/analyzer-profiles.md`） | P2 评估后立项 | `sousou-core` 映射/profile、`sousou-index` analyzer/lexical/sharded、基准脚本与测试 |
| RI-05 | ✅ 主体级索引统计与对账（`IndexStatsPort` + DB 计数/最新内容 + 只读对账 API/Dashboard；契约见 `docs/index-stats.md`） | P2 | `sousou-core`/`sousou-storage`/`sousou-index`/`sousou-admin` |
| RI-06 | ✅ 趋势指标契约 + TermGroup 词族（需求/供给分离；真实分母；版本化内置只读 v1；契约见 `docs/trend-metrics.md`） | P2，非搜索阻塞 | `sousou-core` trend/taxonomy、`sousou-storage` 聚合、`sousou-admin` 分析接口/面板 |
| RI-07 | ✅ 短消息打分对照实验（`ConstScore + IDF` vs 真实 BM25，固定集开关与报告；默认 ScoringPolicy 未改，契约见 `docs/scoring-experiment.md`） | P3 研究项 | `sousou-algo` 实验公式/报告、`sousou-index` 真实 BM25 对照、示例与回归 |
| RI-08 | ✅ 点击反馈口径与覆盖补齐（`inline_chosen` / `miniapp_like` / `miniapp_result_open` / `ad_click` / 深链到达与分 surface 漏斗；MiniApp 结果打开独立上报） | P1，先核对配置、再拆口径 | `sousou-core` traffic 漏斗、`sousou-bot` Inline、`sousou-admin` 事件/Dashboard/MiniApp、`sousou-storage` 广告点击兼容 |

**明确不采纳**：TG-Radar 单进程/动态插件热加载/照搬 `admin_jobs`；tg_searcher 的 Whoosh 语法、单机内存分页、逐条 commit；tg-keyword-trends 的 Telegram 原生搜索与 `max-min+1` 估算；Chinses-search-for-TG 的 SQLite `LIKE`、混表、存储频道转发、伪断点续传。详细边界与验收见计划文档。
