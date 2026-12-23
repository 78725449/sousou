# 参考项目精髓审计（三遍迭代）· 2026-12-22

> 状态：历史存档（2026-12-23 移入 `docs/archive/`）；仅保留当时审计/复盘记录，现状以 `PROJECT_STATE.md` 与 `docs/architecture-target.md` 为准。

> 范围：本地 `suoyin/tantivy`（commit `8909d72`，2026-12-18）、`suoyin/quickwit`（`fd422bb`，2026-12-21）、`suoyin/the-algorithm`（`c54bec0`，2025-09-03）。
> 性质：架构输入审计，**不是实施承诺**，不改变 `architecture-target.md` 的唯一总纲地位。经你确认采纳的条目，再折入总纲并更新实现状态标记。
> 状态图例：✅ 我们已有并测试 ｜ 🟡 半有 / 形态不足 ｜ ❌ 没有 ｜ 🚫 明确不抄

## 0. 上次为什么会漏（先说根因，避免再犯）

1. **按“已有大纲的词”去找对应物，而不是按参考项目的机制全表扫。** 大纲没写到的类目（准入控制、失败分类、游标版本化、split 生命周期、合并策略、通知资格链、实验分桶……）就不会被问到。
2. **只读了 README / 概述，没读 internals 与核心类型。** 因此漏掉 Quickwit `SCHEDULING_AND_MEMORY_MANAGEMENT.md`、`SplitMetadata` 字段、ingest-v2、product-mixer 的 `FailOpenPolicy / QualityFactor / PipelineCursor`、Tantivy 的 collector / aggregation / tokenizer / query 家族。
3. **没有“机制矩阵”产物。** 看过的东西留在对话里，没有可对照、可勾选的表，几轮之后只剩印象。
4. **只看“架构名词”，没看“常量与操作细节”。** 真正值钱的是：split 删除宽限期必须大于 scroll TTL；内存许可按请求成批申请并按最短剩余时间优先；已知不存在的词也能缓存（known-absent terms）；QualityFactor 在慢时主动缩小请求宽度……这些决定了一线强不强。

## 1. 方法：连续三遍

- **第 1 遍（求全）**：按 10 个能力域，逐项抄录三个项目的机制、类型、关键源码位置，不做取舍。
- **第 2 遍（求真）**：逐条映射到 Sousou 现状（以本仓库 `main` 代码为准），判定 ✅/🟡/❌/🚫，并结合我们的业务前提（关键词优先、Telegram 搜索+发现+采集、多节点长期目标、数据面/检索面分离、评分暂不动、SafetySentinel 不弱化）说明为什么适合或不适合。
- **第 3 遍（求杠杆）**：去重合并，按“对 Sousou 变强的实际杠杆”排 P0 / P1 / P2，给落地形态与验收；同时列出明确不抄清单与防漏检查表。

---

## 2. 第 1 遍：机制全量清单（按能力域）

### 2.1 索引内核与数据结构（Tantivy）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| A1 | 不可变 segment + 原子 `meta.json` 提交；每次 commit 每线程一个 segment | `ARCHITECTURE.md`、`src/indexer/segment_updater.rs` | 崩溃安全、读者看到一致快照、批量写友好 |
| A2 | Searcher 持有 SegmentReader 列表 = 钉住的不可变快照，不受后续 commit / merge / GC 影响 | `src/core/searcher.rs`、`ARCHITECTURE.md` | 分页/滚动期间结果稳定 |
| A3 | 删除 = 按 opstamp 生成不可变 alive bitset（`segment.opstamp.del`）；合并时物理清除墓碑 | `src/indexer/delete_queue.rs`、`src/fastfield/alive_bitset.rs` | 逻辑删除可版本化、可重放；合并回收空间 |
| A4 | 段合并策略（LogMergePolicy）后台线程运行，不阻塞搜索；段数过多会拖慢搜索 | `src/indexer/log_merge_policy.rs` | 控制段数/查询放大与写放大 |
| A5 | DocId 紧凑空间 + 128 doc 一块的 delta/bitpack 倒排 + Block-WAND + positions + fieldnorm；FST 词典 + sstable | `src/postings`、`src/termdict`、`src/query/boolean_query` | Top-K 早停、短语查询、BM25 |
| A6 | fast field 列存（bitpack + min 元数据，随机访问 O(1)）+ 字节特征载荷 + facet | `src/fastfield`、`ARCHITECTURE.md` | 排序、过滤、聚合、LTR 特征读取 |
| A7 | Collector 框架：TopScore / TopSortKey / Count / Facet / Histogram / DocSet / MultiCollector / FilterWrapper | `src/collector` | 一次查询多目标收集；过滤前移 |
| A8 | 聚合框架：terms / histogram / date_histogram / range / composite + metrics，带中间结果与 PruneMode 合并 | `src/aggregation` | 分面计数、统计、分布式聚合合并 |
| A9 | 查询家族：Boolean(minimum_should_match)、Boost、ConstScore、DisjunctionMax、Phrase、Fuzzy、Regex、Range、TermSet、Exists、Exclude，带 Explanation | `src/query` | 表达力与可解释打分 |
| A10 | 结果摘要高亮 `SnippetGenerator` | `src/snippet` | 结果卡片命中片段 |
| A11 | 分词管线：simple / whitespace / ngram / raw / regex / lowercase / ascii_folding / stopwords / stemmer / remove_long / split_compound | `src/tokenizer` | 中文、番号、用户名混合文本的召回精度 |
| A12 | Schema 字段能力：stored / indexed / fast、IndexRecordOption(basic/with_freq/with_positions)、fieldnorms、per-field tokenizer | `src/schema` | 字段级取舍，写入与查询契约 |
| A13 | IndexWriter：`prepare_commit` + `rollback`、opstamp、单段写、多线程执行器、内存上限 | `src/indexer/index_writer.rs`、`prepared_commit.rs` | 批量写入要么全成要么回滚；内存可控 |
| A14 | ReloadPolicy（OnCommit / WithDelay / Manual）+ reader warming | `src/reader` | 控制可见性延迟与 reload 开销 |
| A15 | 空间占用统计（`space_usage`） | `src/space_usage` | 索引治理与容量评估 |

### 2.2 分布式索引、查询计划与执行（Quickwit）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| B1 | Metastore（Postgres）为全集群共享事实：indexes / sources / splits / shards / checkpoints；所有节点无状态 | `docs/overview/architecture.md`、`quickwit-metastore` | 节点可随时加减，不搬数据 |
| B2 | `SplitMetadata` 完整契约：split_id、index_uid、partition_id、source_id、node_id、num_docs、uncompressed size、**time_range**、create_timestamp、**maturity（Mature/Immature+成熟期）**、**tags（field:value，高基数字段跳过并加 field! 标记）**、footer_offsets、delete_opstamp、num_merge_ops、**doc_mapping_uid（只允许同 mapping 合并）** | `quickwit-metastore/src/split_metadata.rs` | 剪枝、合并、GC、恢复、格式演进全靠这些元数据 |
| B3 | Split 单文件打包：Tantivy 文件 + 字段映射 + recovery metadata + footer JSON + **hotcache** + footer trailer(魔数 QWFT)；热打开只需一次范围读（<60ms 开对象存储 split） | `docs/internals/split-format.md` | 无状态 searcher 快速打开远程分片 |
| B4 | 查询前按 **time_range + tags** 剪枝 split（`list_relevant_splits`） | `quickwit-search/src/lib.rs` | 不做无用分片扫描 |
| B5 | Root / Leaf map-reduce：任意节点当 root；按 **rendezvous hashing** 把 split 任务分给叶子（亲和稳定利于缓存）；合并 partial top-K 与聚合中间结果（带 prune）；`search_stream` 边收边吐 | `quickwit-search/src/{root,leaf,search_job_placer,collector}.rs` | 水平扩展与分布式聚合 |
| B6 | 无状态 searcher 的缓存层级：storage_cache（footer/hotcache/fast field 范围，内存+磁盘预算，拥塞时大块回退直读）、split_cache（整 split LRU，限量/限盘）、predicate_cache（命中集与 known-absent，按衰减频率×填充 CPU/大小 淘汰）、partial_request_cache、list_fields_cache | `docs/overview/concepts/querying.md` | 降对象存储成本与尾延迟 |
| B7 | 查询成本模型：AST 形状权重 + 聚合权重 → complexity_factor / warmup_memory_factor（用于任务放置与内存预留） | `quickwit-search/src/cost.rs` | 贵查询可被识别与限额 |
| B8 | **SearchPermitProvider**：按请求成批申请许可；按最短剩余时间优先调度整条请求；并发 + 内存双限额；悲观预留→预热中指数增长→用完释放；单 split 最大分配使坏查询先 OOM；warmup（IO/tokio）与 search（CPU 池）分离；OOM 不重试并连带兄弟任务失败 | `quickwit-search/src/SCHEDULING_AND_MEMORY_MANAGEMENT.md`、`search_permit_provider.rs` | 高并发下不 OOM、整体请求延迟最优 |
| B9 | 重试与错误分类（retry 模块）、可重试/不可重试区分 | `quickwit-search/src/retry` | 不把重试浪费在确定性失败上 |
| B10 | Ingest V2：WAL shard（mrecordlog）由控制面动态分配到 indexer；写 OS 后即确认；摄入时同步校验 schema/JSON；入口打 **arrival timestamp** → 发布时记录 `quickwit_indexing_time_to_search_seconds`；内存/磁盘预算背压 | `docs/internals/ingest-v2.md`、`quickwit-ingest/src/ingest_v2` | 不丢已确认数据、可测“多久能搜到”、背压 |
| B11 | 索引流水线：缓冲到 `split_num_docs_target` 或 `commit_timeout_secs` 产 split；未成熟 split 按 merge_factor 迭代合并；`StableLogMergePolicy` 控制写放大（`const_write_amplification`）；发布到对象存储 + **checkpoint 原子更新**（exactly-once）；publish lock | `docs/overview/concepts/indexing.md`、`quickwit-indexing/src/{models,merge_policy}` | 批量/延迟平衡、不丢不重 |
| B12 | 文档聚类路由：fingerprinter（JSON 结构路径 + 原始值 + token 类型模板）+ clusterer 一致路由到 shard | `quickwit-indexing/src/docs_clustering` | 模板相同/相似文档落到同分片，利于合并压缩与去重 |
| B13 | 控制面调度：desired plan 与实际 plan 对账（事件驱动 + 3s 心跳 + 每分钟重建）；优化目标：少迁移、同源集中、负载均衡（30% 阈值/120% 虚拟容量）、AZ 局部性、下线优先；贪心 + 爬坡优化（稳定期 + 30s 冷却）；shard 级速率上限（5MB/s 未压缩） | `quickwit-control-plane/src/indexing_scheduler/scheduling/README.md` | 多节点采集/索引任务排布不抖动、有约束 |
| B14 | 集群成员与故障检测：chitchat（Scuttlebutt + phi-accrual） | `docs/overview/architecture.md` | 成员存活与状态扩散 |
| B15 | Janitor：GC、删除任务（opstamp 批量合并；只对 mature split；任务之后创建的 split 天然带更新 opstamp）、**留存策略执行器** | `quickwit-janitor/src/actors`、`docs/overview/concepts/deletes.md` | 维护与在线服务解耦 |
| B16 | 独立 Compaction 服务：planner + state，按策略把小 split 合成大 split | `quickwit-compaction` | 控制分片数、查询 fan-out 与成本 |
| B17 | **Split 删除宽限期**（scroll TTL 必须短于宽限期） | `quickwit-search/src/root.rs`（max_scroll_ttl） | 分页/滚动期间不被 GC 打断 |
| B18 | 确定性排序与文档 ID：doc_id = split + 本地 DocId；`_shard_doc` / `_doc` 作为最终 tie-break | `docs/overview/concepts/querying.md` | 多分片分页稳定不重复、不遗漏 |
| B19 | 索引模板、`partition_id`、tag 基数上限、doc mapping 模式；多租户隔离位 | `docs/internals/template-index.md`、`split_metadata.rs` | 多租户/多产品面复用配置 |
| B20 | 元数据版本化与向后兼容（SplitMetadataVersion、DocMappingUid、split recovery metadata）；升级先读后写两阶段 | `quickwit-metastore/src/split_metadata_version.rs`、`split-format.md` | 格式演进不锁死老数据 |
| B21 | Scroll / search_after 上下文（TTL、排序字段、与 GC 联动） | `docs/internals/scroll.md` | 深翻页与游标 |
| B22 | 索引层可观测：查询阶段/缓存命中/索引时延指标、OTel trace、访问 trace | `docs/operating/monitoring.md`、`internals/feuer-access-trace.md` | 诊断与容量规划 |

### 2.3 产品面编排框架（the-algorithm · product-mixer）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| C1 | 三层管线：**Product Pipeline**（为请求选 Mixer/Recommendation 管线）→ **Mixer Pipeline**（异构候选混排：内容/广告/用户/对话）与 **Recommendation Pipeline**（同构候选 → 打分 → 选择）→ **Candidate Pipeline**（候选源→过滤→装饰→特征水合）；管线是配置，组件可复用 | `product-mixer/README.md`、`core/*/pipeline` | 新展示面=新配置，不是新一套代码 |
| C2 | 组件分类与作用域：CandidateSource、Query/Candidate Hydrator、Filter、Scorer、Selector、Truncator、SideEffect、Decorator、Marshaller、Gate、AccessPolicy、QualityFactor、Alert；每个组件带 CandidateScope 与类型化结果 | `core/*/functional_component` | 每段逻辑可测试、可组合、可复用 |
| C3 | `PipelineCursor`：产品自定义游标对象，序列化（base64 thrift）随请求往返，提供 isFirstPage / initialSortIndex | `pipeline/PipelineCursor.scala` | 分页状态可版本化、可回放 |
| C4 | `FailOpenPolicy` + `PipelineFailureCategory`：按失败类别决定是否 fail-open（Always / Never / 指定集合；MisconfiguredFeatureMap 永远失败要响）；区分 ClientFailure / ServerFailure / Unclassified，用于 SLO 与告警归属 | `pipeline/FailOpenPolicy.scala`、`pipeline_failure/*` | 失败不糊涂：哪些可降级、哪些必须报警 |
| C5 | `QualityFactor`：延迟/QPS 反馈回路，过载时主动降低请求宽度，恢复后回升（LinearLatency / QueriesPerSecondBased + Observer） | `quality_factor/*` | 过载时保成功率而不是一起雪崩 |
| C6 | `Gate`：按请求上下文/语言/频率/疲劳/时间窗控制某组件是否执行（灰度、资格判定） | `home-mixer/*/functional_component/gate`、`product-mixer/*/functional_component/gate` | 开关式渐进上线与资格控制 |
| C7 | 配置 API / Params / Feature Switch / AB 分桶（ParamsBuilder、GlobalParamRegistry、CrMixerLoggingABDecider、SetImpressedBucketsLocalContextFilter） | `cr-mixer/*/featureswitch`、`configapi` | 参数化实验、灰度、按桶曝光 |
| C8 | `FeatureMap / AsyncFeatureMap`：按“特征对象”注册/读写，异步 future 缓存，可序列化复用 | `core/feature/featuremap` | 加特征不改大结构体；批量水合可缓存 |
| C9 | SideEffect 明确区分同步（`ExecuteSynchronously`）与异步（`PipelineResultSideEffect`）；候选特征缓存回写 | `functional_component/side_effect` | 副作用不拖慢、可审计 |
| C10 | 候选融合器（Blender）家族：Interleave（轮询）、CountWeightedInterleave（加权轮询）、SourceTypeBackFill（按来源回填）、Switch、ContentSignal、AdsBlender | `cr-mixer/*/blender` | 多路候选公平/可控地混排 |
| C11 | 候选源路由与超时配置（CandidateSourcesRouter、TimeoutConfig）、轻排→过滤→重排漏斗（cr-mixer 轻排；pushservice 轻排+重排；FRS 候选→过滤→排序） | `cr-mixer/README.md`、`pushservice/README.md` | 便宜的分层淘汰、贵模型只看少量候选 |
| C12 | 派生“备份管线”：主推荐管线失败时回退到倒序基础管线（For You 的 backup conversation-service 候选） | `home-mixer/README.md` | 整条链路级兜底，不只是单源超时 |
| C13 | 候选预算截断（DropMaxCandidatesFilter）与批次探测 | `home-mixer/*/filter/DropMaxCandidatesFilter.scala` | 控制后续阶段成本 |

### 2.4 推荐/搜索策略：多样性、疲劳、探索、去重（the-algorithm · home-mixer）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| D1 | 作者/聚类/媒体/引用多维去重：AuthorDedupFilter、ClusterBasedDedupFilter、MediaDeduplicationFilter、QuoteDeduplicationFilter | `home-mixer/*/filter` | 同源刷屏、同图多投 |
| D2 | 反馈疲劳：FeedbackFatigueFilter / FeedbackFatigueScorer；已看/已服务：PreviouslySeenTweets / MediaIds / ServedAncestors / ServedPreviews | `home-mixer/*/filter`、`scorer` | 不重复推、负反馈降权 |
| D3 | DebunchCandidates：限制连续同作者/同簇的最大“串”长度（可保留尾部比例） | `home-mixer/*/selector/DebunchCandidates.scala` | 结果不“扎堆” |
| D4 | 探索与位置：RandomShuffleCandidates（随机打散）、ScoreAveragingPositionSelector（多位置平均分）、SortFixedPositionCandidates（固定位） | `home-mixer/*/selector` | 冷启动探索、公平曝光、运营固定位 |
| D5 | 分层权重与 OON 缩放（OONTweetScalingScorer）、加权模型重排（WeighedModelRerankingScorer） | `home-mixer/*/scorer` | 可控权重与后期模型替换位 |
| D6 | **Served 与 Impression 分离**：HomeScribeServedCandidates、PublishImpressionBloomFilter（已曝光布隆过滤）、TimelinesPersistenceStore 更新/截断、LastNonPollingTime | `home-mixer/*/side_effect` | 服务≠看见，去重与疲劳才有真数据 |

### 2.5 用户信号、特征与表示（the-algorithm）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| E1 | User Signal Service（USS）：显式（赞/转/回）与隐式（点击/观看/访问）信号统一格式，供召回与特征 | `user-signal-service/README.md` | 一套信号口径供多处消费 |
| E2 | Unified User Actions（UUA）：实时动作流，adapter 把原始事件规范化后广播给多个消费者 | `unified_user_actions/README.md` | 实时特征与离线同源 |
| E3 | Recos-Injector：消费任意事件流 → 过滤 → 写给图服务（GraphJet） | `recos-injector/README.md` | 把行为变成图资产 |
| E4 | 图特征与图候选：GFS 成对图特征、UTEG 用户-内容交互图遍历、RealGraph 交互预测 | `graph-feature-service`、README | 关系图谱同时供候选与特征 |
| E5 | 表示服务边界：Representation Manager（嵌入门面）、Representation Scorer（成对/列表相似特征）、SimClusters ANN（top N 簇 × top M 项近似余弦，去流行度偏置） | `representation-manager`、`representation-scorer`、`simclusters-ann` | 相似召回与表示特征的服务化 |
| E6 | 主题标注与社交证明（Topic Social Proof）：主题分类 + 用户主题偏好 + 相关性分，用于推荐模块 | `topic-social-proof/README.md` | “同好也在看”式解释型推荐 |
| E7 | Follow Recommendations：按展示位（display location）定义 RecommendationFlow：候选→过滤（重过滤后置）→排序→转换；产品=流程+配置 | `follow-recommendations-service/README.md` | 同一推荐能力服务多入口 |

### 2.6 安全、可见性与质量（the-algorithm + Quickwit）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| F1 | `visibilitylib` 规则引擎：SafetyLevel（产品上下文）× Features（安全标签、用户标记、关系、设置、举报）× Action（过滤/提示/降权/标签）集中判定 | `visibilitylib/README.md` | 可见性逻辑集中、可审计，不再散落 if |
| F2 | Trust & Safety 模型族（pNSFWMedia/Text、pToxicity、pAbuse 等）作为打分信号 | `trust_and_safety_models` | 风险打分位（我们可先规则后模型） |
| F3 | 聚合级风控：Quickwit 删除任务只作用于 mature split、opstamp 批量、慎用 | `docs/overview/concepts/deletes.md` | 删除/屏蔽类操作不拖垮在线 |

### 2.7 通知/推送（the-algorithm · pushservice）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| G1 | 推送资格链：目标资格过滤 → 取候选 → 批量水合 → 轻过滤 → 轻排 → 重排 → 发送判定（SendHandler 再做投递资格） | `pushservice/README.md` | 推送不是群发，是带资格与排序的管线 |

### 2.8 可观测、运营与平台化（三项目共有）

| # | 机制 | 出处 | 解决什么问题 |
|---|---|---|---|
| H1 | 分阶段指标 + 失败分类 + 质量因子 + 缓存命中率 + 索引 time-to-search；trace/span 贯穿 | Quickwit docs、product-mixer | 可诊断、可容量规划 |
| H2 | 配置即数据：管线配置、参数注册表、gate、AB 分桶、索引模板 | product-mixer、Quickwit | 改行为不改代码/可灰度可回滚 |
| H3 | 冷数据维护：GC、留存、合并、压缩、删除任务（Janitor/Compaction） | Quickwit | 系统跑久了不腐化 |

---

## 3. 第 2 遍：逐条对照 Sousou 现状（以仓库 main 为准）

### 3.1 我们已经有的（✅）

- Tantivy 批提交（`upsert_documents` 一次 commit + reload）、`is_indexed` fast field 查询前过滤、DocMapping v2 驱动 schema、schema 不匹配自动重建派生索引、`LocalIndexCatalog` 逻辑世代（🟡 形态，见下）。
- SearchPipeline：`ProductPipelineConfig` + `CandidateProvider`（多源并行、单源超时 fail-open）+ `FeatureProvider` + `FilterPolicy` + `ScoringPolicy` + `SlotPolicy` + `SideEffectPort`，有阶段指标、统一 `ProductPipelineReport` 与 golden 回归；D/E/F/G 配额已配置化（`tier_quotas_defg`），搜索 / 发现页 / 日报 / 分类关键词共用同一配置与降级契约（E01）。
- 采集：持久化队列 + 节点心跳 + 租约领取/续约/过期接管 + 租约围栏回写；`CrawlCheckpoint` 双游标；频道/群组不同完成策略；F 后置写入与通知；`sousou-agent` 独立低配节点。
- 用户与反馈：`UserPreference`（显式）、`UserBehaviorProfile`（推断，时间衰减）、`UserSignal`、`UserSeenState`；统一 `traffic_events`；曝光 / 点击 / 不感兴趣回写 + 发现页反馈过滤 + 指标面板；MiniApp initData 验签；日报走 `bot_jobs` + 可编辑模板。
- 风控底线：`SafetySentinel` 硬红线、软门禁全量入库 hidden+gate_reason、类型化标记、主体开关与单条索引开关分离。
- 后台数据面：收录审核、频道群组、内容索引、四榜、克隆 BOT 分页与增长等已与统一状态契约对齐。

### 3.2 有但只做了“半套”的（🟡 → 需要升级）

| 机制（出处） | 我们现在 | 差在哪 |
|---|---|---|
| Pipeline 组件化（C1/C2） | 搜索是 6 个具体结构体的固定链；发现页是 `sousou-core::discovery` 一组函数 | 阶段不是可配置管线；新展示面/新策略要改核心代码；没有 Product/Mixer/Recommendation/Candidate 分层 |
| 索引世代（A1/B2/B3） | `LocalIndexCatalog` 本地 `catalog.json` 记录逻辑世代；split 只有 split_id/index/mapping_version/uri/state/generation/doc_count | 无 time_range / tags / maturity / source / delete_opstamp / mapping_uid / footer；不能剪枝、合并、跨节点；catalog 是本地文件而非共享事实 |
| 查询快照与分页（A2/C3/B17/B18） | 每次查询取当前 searcher；分页是 `page` 号从第 1 页重算（`SlotPolicy::select` 循环到 page） | 无查询级钉住快照；无版本化游标；索引写入并发时分页会漂移；无删除宽限期概念 |
| 采集幂等与指标（B10/B11） | 队列 + 租约 + checkpoint；入队按目标去重 | 无 publish+checkpoint 原子协议；无 arrival→searchable 的 time-to-search 指标；无发布锁/WAL 语义 |
| 反馈闭环（D2/D6） | traffic_events 记 impression/click/not_interested；user_sessions 记 seen_keys | 没有 **served**（服务了≠用户看见）事件层；无布隆去重；无反馈疲劳打分；无 debunch/随机探索/固定位选择器 |
| 风控与标记（F1） | SafetySentinel + ValueGate + document_marks/peer_marks + 各入口拦截 | 判定散落在各模块，无统一“上下文 + 特征 → 动作 + 原因码”的策略评估器；难以审计“为什么隐藏/降权” |
| 候选融合（C10/C11） | CandidateProvider 按 doc_id 合并候选后统一打分；没有显式融合器 | 多源之间没有公平轮询/加权/回填契约；没有轻排→重排两段漏斗 |
| 通知（G1） | 日报：`build_daily_digest` → notify job → 模板；退订走偏好 | 无推送资格链、候选排序、频控/疲劳/静默时段 |
| 指标（H1） | 搜索 `PipelineMetrics`；发现页指标面板 | 无缓存命中、time-to-search、失败分类 SLO、质量因子 |

### 3.3 完全没有、但确实会让我们变强的（❌ → 重点补）

| 机制（出处） | 对我们的价值 |
|---|---|
| SplitMetadata 丰富元数据 + 共享 Metastore（B2/B1） | 多节点、剪枝、合并、GC、恢复的共同地基；不做就永远只能单机全量扫描 |
| Time/Tags 剪枝 + SearchPlan/Root/Leaf + rendezvous 放置（B4/B5） | 分布式搜索的正确骨架；单节点可先本地 fan-out，再换远程 |
| 查询成本模型 + SearchPermit 批量许可（B7/B8） | 高并发下“保谁、限谁、内存怎么留”的解法，直接回应你之前对并发性能的担心 |
| FailOpenPolicy + 失败分类 + 备份管线（C4/C12） | 单源 fail-open 已有；缺整条链路的失败归类与兜底（如主排失败→基础关键词/时序结果） |
| QualityFactor 自适应降载（C5） | 慢时自动收窄召回宽度/重排量，恢复后回升，避免雪崩 |
| Visibility Policy Engine（F1） | 把安全与可见性收口成唯一可审计策略；与“数据面/检索面分离、原因码可解释”天然契合 |
| 三层事件（Served / Impression / Click）+ 布隆去重 + 疲劳打分（D2/D6） | “越用越聪明”的数据底座，当前只有 impression/click 且在同一条流里未分层 |
| Debunch / 随机探索 / 固定位（D3/D4） | 发现页与搜索的多样性、冷启动、运营位；现在只有 SimHash 折叠和同主体上限 |
| 候选 Blender（Interleave / 加权 / 回填）与两段排序（C10/C11） | 多路候选公平融合 + 便宜的先淘汰、贵的只看少量；搜索与发现都能用 |
| 关键字段 fast field（时间/主体/分类/评级/语言/标记）+ 查询家族 + snippet + 聚合/facet（A6–A11） | 直接可见的搜索质量：时间范围、短语、排除词、高亮摘要、筛选计数；现在只有 doc_kind/is_indexed 两个 fast field |
| MergePolicy / Compaction / Janitor / Retention / 删除 opstamp（A4/B11/B15/B16） | 分片多了以后不乱：合并控制查询放大、后台维护、留存与 GC |
| PipelineCursor 版本化游标（C3） | 分页稳定、可跨版本兼容；也能用于换一批与滚动会话 |
| FeatureMap / AsyncFeatureMap（C8） | 新特征不改大结构体；异步水合缓存；特征可解释 |
| Gate / Params / AB 分桶（C6/C7） | 灰度上线新排序/新政策而不靠改代码；实验可回滚 |
| Ingest 同步校验 + WAL + time-to-search（B10） | 提交即知对错；全链路时效可测；背压可管 |

### 3.4 明确不抄（🚫）与理由

- **重模型与平台专属算法**：Navi 模型服务、TwHIN/SimClusters 具体算法与 145k 社区、Phoenix/Heavy Ranker 权重、URT、广告拍卖细节——业务模型不同且我们数据尚未成熟；只保留 RepresentationProvider / 模型重排接口位（P2）。
- **Twitter 的 Scala/Thrift/Finagle 技术栈与产品专属模块**（社交上下文、对话模块、Grok 注解等）。
- **Quickwit 的连接器与集群外壳**：Kafka/Pulsar/Kinesis/SQS/Lambda、chitchat 集群库、K8s operator、多 AZ 放置优化——我们现在用 Postgres 心跳即可，等真有 >2 个 indexer 节点再考虑优化器。
- **Tantivy 底层结构重写**：FST/WAND/bitpack 直接用现成 crate 能力，不自研索引内核。

---

## 4. 第 3 遍：杠杆排序（哪些确实能让 Sousou 更强）

排序依据：是否**解锁能力上限**（没有它后续做不了）、是否**直接提升用户可感知质量**、是否**现在单节点就能落地并与多节点目标同向**。

### P0（先做；做完能力上限与稳定性明显不同）

1. **SplitMetadata 补全 + Catalog 进共享事实层**
   - 补：time_range、tags、maturity、source_id、node_id、delete_opstamp、num_merge_ops、doc_mapping_uid；catalog 表落 Postgres（本地文件仅作文件存储位置）。
   - 验收：按时间范围/类型/来源查询时能列出“候选 split 集”并证明未扫描被剪枝的 split；meta 可版本化读写。
2. **查询级快照 + 版本化游标 + 删除宽限期**
   - 每请求钉住 `Searcher`/快照世代；游标携带 sort key + 快照标识 + 版本；GC 宽限期 > 游标 TTL；确定 tie-break。
   - 验收：并发写入期间翻页无重复/遗漏；旧游标过期后返回明确错误而非错页。
3. **准入控制与成本模型（单节点先落地）**
   - 请求级批量许可、并发上限、内存预算（悲观预留→按需增长→释放）、按成本/剩余工作量调度；简化版查询成本 = 形状权重 + 聚合/向量权重。
   - 验收：并发压测下内存有界、慢查询被限额/先失败、整体 P95 可控；指标可看。
4. **失败分类 + FailOpenPolicy + 备份管线**
   - 错误分类（客户端/服务端/超时/安全/配置）；每类明确 fail-open 或 fail-loud；搜索主排失败回退基础关键词检索；发现页推荐失败回退热词/榜单。
   - 验收：注入单源/整排失败，页面仍有可用结果；配置错误必报不静默。
5. **Visibility Policy Engine（可见性/风控唯一评估器）**
   - 输入：surface 上下文 + 主体/内容标记 + gate_reason + viewer 关系/设置 + 风险级别；输出：Allow / Hide / Downrank / Label / AgeGate + reason_codes；SafetySentinel 作为硬前置不可覆盖。
   - 验收：搜索结果、发现页、抽屉“为什么被隐藏/降权”同一套原因码；现有散落判断收敛到一处。
6. **三层事件与疲劳/多样性/探索**
   - served（服务候选）独立于 impression/click；已看布隆或等价去重；疲劳打分；debunch；小比例随机探索；固定位选择器。
   - 验收：同一用户连刷不重复扎堆；负反馈输入真实改变下一轮权重；指标可量化。
7. **索引字段能力升级（Tantivy 现成能力直接用）**
   - 增 fast field：posted_at、peer_id、category、tier、language、risk/marks；query 支持短语（需 positions）、排除、范围、boost；`SnippetGenerator` 高亮；facet/聚合计数。
   - 验收：筛选项计数来自索引而非全表扫；结果卡片有命中高亮；时间范围/短语查询可用且有回归。
8. **采集→可搜的观测与原子发布**
   - 记录 arrival→searchable 的 time-to-search；阶段计数（发现/提交/门禁/审核/入库/可搜）；split 发布与 checkpoint 原子更新 + 发布锁。
   - 验收：指标面板能看到每条链路的转化与耗时；失败点可定位。

### P1（第二阶段；多节点与规模化）

9. **SearchPlan + Root/Leaf 本地 fan-out，再换远程 searcher**（rendezvous 放置；partial top-K 与聚合中间结果合并；search_stream 可选）。
10. **合并/压缩/Janitor/留存**：merge policy（含写放大上限）、后台 compaction、GC/retention、删除任务 opstamp 批处理。
11. **管线配置化 + FeatureMap + Gate/Params/AB**：展示面是配置；特征是注册表；灰度与实验有桶。
12. **候选 Blender + 轻排→重排漏斗**：搜索与发现共用。
13. **采集调度优化**：容量感知领取 / desired-plan 对账 / 共享 RateLimitBudget（账号冷却、来源限额跨节点共享）。
14. **通知资格链**：日报/提醒的候选、排序、频控、疲劳、静默时段。
15. **关系图作为候选/特征源**：相似主体、互推关系、同管理员/同聚类、转发/引用；先 SQL 版图特征，不引入图数据库。

### P2（保留接口位，数据/规模到位再做）

16. Representation 服务边界：嵌入门面、成对相似特征、近似余弦 ANN（SimClusters 思路的接口，不是照搬算法）。
17. 实时信号流与投影（当前 DB 事件+读时聚合足够）。
18. 学习排序/模型服务（Navi 式接口位）。
19. 多租户索引模板与每租户预算（克隆 BOT 规模化后）。
20. 控制面调度优化器（爬坡/亲和/AZ；节点数 >2 后）。

---

## 5. 防再漏：固定检查表（每阶段契约冻结/大改必过）

| 维度 | 看 Tantivy | 看 Quickwit | 看 Twitter | 我们要回答 |
|---|---|---|---|---|
| 不可变单位与提交 | segment / meta.json / opstamp | split / metastore / hotcache | — | 我们的不可变单位是什么？元数据够不够剪枝/合并/GC？ |
| 查询与剪枝 | Query 家族 / Collector / 聚合 | SearchPlan / time+tags 剪枝 | 候选预算截断 | 查询前能剪掉什么？查询中能早停什么？ |
| 执行与准入 | — | cost model / SearchPermit / 内存预留 | QualityFactor | 过载时保谁、限谁、内存怎么保证有界？ |
| 失败与降级 | 事务回滚 | retry / 错误分类 | FailOpenPolicy / 失败分类 / 备份管线 | 哪类失败可降级、哪类必须报警？兜底管线是什么？ |
| 索引维护 | merge policy / GC | Compaction / Janitor / retention / 删除宽限 | — | 分片/历史世代怎么合、怎么删、怎么保分页安全？ |
| 写入与一致性 | prepare_commit / rollback | WAL / 发布锁 / checkpoint 原子 / time-to-search | — | 写入到可搜之间不丢不重的保证是什么？怎么度量？ |
| 管线与配置 | — | index template / doc mapping | Product/Mixer/Recommendation/Candidate、Gate、Params、AB | 新展示面/新策略是加配置还是改核心？ |
| 特征与信号 | fast field 特征载荷 | — | FeatureMap / USS / UUA / 实时流 | 信号口径唯一吗？加特征要改多少代码？ |
| 排序与融合 | BM25 / boost / 排序字段 | — | Blender / 两段漏斗 / 重排 | 多源怎么公平融合？贵的计算只看多少候选？ |
| 多样性/疲劳/探索 | — | — | 去重 / 疲劳 / debunch / 探索 / 固定位 | 用户连刷体验如何不腻、不重复、可探索？ |
| 反馈与记忆 | — | — | served vs impression / 布隆 / 持久化存储 | 我们记录的是“服务过”还是“看见过”还是“点过”？ |
| 安全与可见性 | — | 删除任务限速 | visibilitylib 规则引擎 | 可见性判定是否集中、可审计、带原因码？ |
| 通知 | — | — | pushservice 资格链 | 推送是否有资格、排序、频控、静默？ |
| 平台化 | — | 多租户/模板/配额 | 多展示位共用推荐流 | 新租户/新入口要复制多少代码？ |
| 可观测 | 空间占用 | 阶段指标/缓存/time-to-search/trace | SLO/失败类别/告警 | 出问题能否 5 分钟内定位到阶段？ |

**使用规则**：以后每次契约冻结或结构性改动，先过这张表；每个采纳/否决都要留下“机制 → 源码位置 → 我们对应 → 状态 → 优先级”一行（本文即第一版）。未经这张表检查的方案，不算完成影响面分析。

---

## 6. 与总纲的关系

- 本文是 `architecture-target.md` 的上游审计。建议把第 4 节 P0 条目确认后：在总纲新增/修订对应领域对象（SplitMetadata 字段、SearchPlan/SearchCoordinator、Permit/QualityFactor、FailOpenPolicy、VisibilityPolicy、ServedEvent 等），并同步更新实现状态图例。
- 在确认之前，总纲保持现状，不把审计结论偷偷当已定决策。
