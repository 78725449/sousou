# 架构偏差排查与修复目标（2026-12-22）

> 定位：对照唯一总纲 `docs/architecture-target.md`（2026-12-22 共识）逐层核对 `main` 代码后的偏差清单，作为下一阶段修复目标。
> 范围：只列与期望架构 / 已锁定契约的偏差；不改评分公式，不新增用户面筛选 UI，不推翻已锁定的星索式直链与既有交互契约。
> 证据：文件与行号基于本次排查时的 `main`；每项修复完成时同步回写总纲状态标记。

## 0. 结论

- **已经对齐、不作为本轮修复目标**：结果卡星索式直链（无摘要 / 富文本 / 自然结果中转，广告追踪保留）；用户面既有交互契约（Bot 分类按钮 / MiniApp 类型切换）；内容全量入库 + 软门禁 + 不锁索引开关；SafetySentinel 硬前置；频道 / 群组完成策略与 F 后置、采集租约与双游标；搜索主链失败分类 + FailOpenPolicy + 词法备份管线；通知模板可编辑 + `bot_jobs` 队列；D/E/F/G 配额配置化；`CandidateSource` trait 与 7 阶段搜索管线骨架。
- **原排查偏差共 28 项，分五组**：标注层 7 项（A）、索引与搜索内核 7 项（B）、策略与反馈 5 项（C）、采集与主体 4 项（D）、框架与文档债 5 项（E）。当前 **R0（A01~A07）、B01、B02、B03、B04、B05、B06、B07、C01、C02、C03、C04、D01、D02、D03、D04、E01、E02、E03、E04 已收口**，其余完成状态以 §5 为准。
- **最急需的是 R0 标注层收口**：Wave A 只落地了“能写能看”的一半，存在两套事实源与人工结论被覆盖的风险；不先收口，P0-5 策略引擎与 P0-6 反馈都会建立在不可靠的标注上。
- **原 28 项 GAP 与后续多节点演进已收口**：B08 接上真实远端 searcher HTTP leaf，B09 接上真实远端 lexical indexer 写路径，B10 完成 writer→indexer→root 双 leaf 闭环，B11 落索引 janitor，B12 落可配置物理 sharded `IndexSplit`（见 §5.4）；D03 的原始 Update 共享队列已评估并暂缓（见 `docs/bot-update-queue-evaluation.md`）。剩余仅为 P1/P2 可选演进项（见总纲 §10）。

## 1. 已对齐项（核对后保留）

| 项 | 核对结果 |
|---|---|
| 星索式直链结果卡 | 代码中无 `snippet` / `rich_body` / `media_kinds` / `posted_from` / `posted_to` / `exclude_risk_bits` 残留；`render.rs` 来源名指向频道、标题指向采集到的内容 `t.me` 链接；广告 token 保留 |
| 用户面交互契约 | Bot 同关键词分类重查、MiniApp `facets.kind` / `branch` / `category` 沿用；没有平行过滤字段或新增筛选界面 |
| 数据面 / 检索面 | 软门禁内容入库为 `hidden + gate_reason`，不物理丢弃；主体开关只联动检索面，不改单条 status；索引可重建 |
| 安全前置 | `SafetySentinel` 在入库 `ValueGate` 与查询 `QueryHydrator` 均生效；taxonomy 硬红线 key 拒绝人工编辑 |
| 采集多节点基础 | `CollectorNode` 心跳 / 任务租约 / 围栏回写 / `CrawlCheckpoint` 双游标 / 频道·群组 CompletionPolicy / F 后置已落地并有测试 |
| 搜索失败兜底 | `sousou-core::resilience` + `execute_backup` 已落地，主链失败按失败类别 fail-open 到词法备份并标记 `degraded` |
| 通知基础层 | `notify.rs` + `bot_jobs(kind=notify)` + `notify_templates` 可编辑已运行；日报复用同一层 |
| 候选源接入 | 搜索侧 `CandidateSource` trait + `CandidateProvider` 并行超时 fail-open；新检索源可加适配器，不需要改管线主流程 |
| 配额配置 | D/E/F/G 配额从 `app_settings.tier_quotas_defg` 载入，搜索 / 发现页 / 日报共用 |

## 2. 偏差清单

### 2.1 A 组：统一标注层（P0-0 收口）——R0，立即做

| ID | 期望 | 现状与证据 | 影响 | 修复完成标准 |
|---|---|---|---|---|
| **GAP-A01** | 来源优先级：红线 > 人工 > 规则 > 模型 > 导入；人工修改不被规则重打覆盖 | `upsert_annotations` 在 `storage/memory.rs` 与 `storage/pg_redis.rs` 只判断内容是否相同，随后无条件把旧 active 置 superseded，没有比较 `AnnotationSource::priority()`；`admin_reannotate_annotations` 会重写全部规则标注；测试 `annotations_reannotate_human_override_and_taxonomy_guard` 只测了 human 覆盖 rule，没测 rule 重打保留 human | 规则重打 / 再次采集 / 审核重算可能静默覆盖人工结论；与总纲决策 12 直接冲突 | 存储层冲突守卫：候选来源优先级不高于现有 active 时不得 supersede（硬红线 key 按硬前置规则处理）；memory + PG 双实现单测：先人工、再规则重打后 active 仍为人工；重打接口幂等且不覆盖人工 |
| **GAP-A02** | AI 结论标 `source=model`、人工结论标 `source=human`、规则标 `rule`；审核结论进入统一标注 | `annotators.rs::push_peer` 固定写 `AnnotationSource::Rule`；`push_ai_flags` 同时处理 `ai_result` 与 `human_result` 且都走 `push_peer`；`has_key` 先到先得，AI true 会挡住人工 false；`admin_review_admission` 与采集 `record_admission_result` 只写 `admission_reviews` / `peer_reviews`，没有把 peer 结论写入 `annotations` | 主体标注表基本为空（只有后台手工 API 才可能写）；审核抽屉读到的 annotations 与 `peer_marks` 的现算徽章两套口径；人工否决不生效 | 审核 / AI / 人工结论通过适配器写入 peer annotations：AI→model，人工→human，规则→rule；人工结论覆盖同 key 的 AI / 规则结论；端到端测试：提交→AI 初筛→人工审核→`list_annotations(peer)` 与展示徽章一致 |
| **GAP-A03** | `marks.rs` 只做 Badge 投影，从持久化的 active 标注派生；唯一事实源 | `algo/marks.rs::peer_marks` / `document_marks` 直接调用 `annotate_peer` / `annotate_document` 现算规则，不读 annotations 表；列表与审核抽屉（`console.rs` 3548 / 3899 / 4574）都走它 | 人工在标注卡里改了什么，标记列不会变；规则版本更新后徽章与标注表也可能不一致 | 列表 / 抽屉批量读取 active 标注做 Badge 投影；无标注时走显式回填而不是读时重算；人工修改后标记列立即变化；删除读时规则重算路径 |
| **GAP-A04** | 标注表只存判断 / 结论类；事实字段留文档与索引；批量写；入库与索引共用一次规则计算 | `FactAnnotator` 把 `doc_kind` / `media_kind` / `published_at` / `has_media` / `media_codes` / `source_peer_id` 也写入 annotations；`store_document` 先 `ValueGate` + 富化，再 `persist_document_annotations` 逐条 upsert（PG 每条 SELECT / UPDATE / INSERT）；随后 `lexical.upsert_documents` 又调一次 `annotate_document` 算 `risk_bits` | 每条约 5–6 条事实标注 + 风险 / 关系标注，入库写放大；规则被重复计算；与总纲“事实不进标注表、批量写、一次计算”冲突 | 从 Taxonomy 与写入器移除事实 key（事实只留文档 / 索引字段）；PG 批量 upsert（事务 / unnest）、memory 批量；`annotate_document` 结果一次计算后同时供门禁、存储、索引投影与 Badge 使用；补一致性与批量写测试 |
| **GAP-A05** | 至少 5 个 key 进 DocMapping 并被既有检索过滤 / 分面消费；人工修正刷新索引投影 | `DocMapping::lexical_v3` 新增 `posted_at` / `media_kind` / `has_media` / `risk_bits` / `source_peer_id`，但生产查询构造只用 `doc_kind` / `is_indexed` / 文本字段；新字段只在 `lexical.rs` 单测出现。`POST /api/admin/annotations` 只改标注表，不刷新 lexical / vector / risk_bits；投影的 `risk_bits` 由规则重算而非读 active 标注 | P0-0 验收③未达成；人工改 adult / 低质不影响搜索过滤；新字段白占索引空间 | 用 Taxonomy 的 `index_policy` 驱动投影；既有 kind / category / branch 筛选与分面计数消费这些 fast field（不新增 UI 筛选）；人工改标注后刷新该文档投影（必要时重建该文档索引）；测试“人工改 adult / 低质 → 既有过滤与分面变化” |
| **GAP-A06** | `Annotator` 基类 + 适配器注册表；五类内容适配器 + `SubjectProfiler`；关系 / 重复标注进入管线 | `annotate_document` 硬编码 4 个 annotator 数组；仅 Video 有专属 `VideoQualityAnnotator`，Photo / Audio / Post·Article·Message / File·Sticker 无适配器；taxonomy 的 `topic_l1` / `topic_l2` / `entities` / `language` / `quality_tier` / `violence` / `spam` / `ad_solicitation` / `editorial_category` / `rating_tier` / `review_reason` 全部 `enabled=false`；无 `SubjectProfiler`；入库 `annotate_document(..., false)`，`duplicate` 从未写过 true（只有展示时按 cross_posted 现算） | 标注面窄、无法支撑评分 / 策略 / 风控画像；重复关系不在标注资产里；新增类型仍要改内核函数 | 编译期注册表按 `doc_kind` 分派适配器；补齐五类内容适配器（先接已有规则 / 已有算法，模型位留空）；`SubjectProfiler` 按时间窗聚合 peer 标注并产出 `peer_*` 快照；`duplicate` 由入库前跨频道聚类传入并落表；关键 planned key 启用并补单测 |
| **GAP-A07** | 版本升级只重算受影响 `source_version` 的 key；superseded / retired 保留；一条命令可跑 | `admin_reannotate_annotations` 对所有文档全量生成全部规则标注并 upsert（默认 500 / 上限 5000），不按 `source_version` 过滤，不清理已删除 key，也不保留人工结论 | 规则升级只能全表重写，成本高且会覆盖人工；无退役历史 | 按 `(key, source_version)` 选择重算；跳过高于当前来源优先级的 active 标注；旧 key 置 retired；支持分页 / 游标；补 memory + PG 测试 |

### 2.2 B 组：索引与搜索内核（P0-1 / P0-2 / P0-3 / P0-7 / P0-8）——R1

| ID | 期望 | 现状与证据 | 影响 | 修复完成标准 |
|---|---|---|---|---|
| **GAP-B01** | P0-1：`SplitMetadata` 完整元数据 + Catalog 进共享事实层 + 可按元数据剪枝 | `IndexSplit`（`core/index_contract.rs` 119-132）只有 split_id / index_name / doc_mapping_version / uri / state / generation / doc_count / created_at；缺 time_range / tags / maturity / source_id / node_id / delete_opstamp / num_merge_ops / doc_mapping_uid；`LocalIndexCatalog` 写本地 `catalog.json`（`index/catalog.rs`），每次 commit 复用同一本目录 URI，只做逻辑世代；`persist` 写失败被 `if let Ok` / `let _` 静默吞掉；history 上限 20 | 无法基于 catalog 做时间 / 标签 / kind 剪枝；多节点无法共享当前分片；发布失败不可见 | 补全 `IndexSplit` 元数据契约；本地 catalog 与 Postgres 共享 catalog 双适配器；查询能列出候选 split 并证明剪枝；catalog 持久化失败可观测、可重试；补元数据与剪枝测试 |
| **GAP-B02** | P0-1 / P0-2 前置：索引读写经端口接入，远程 indexer / searcher 只换 adapter | 原审计：`SearchEngine` 直接持有具体 `Arc<TantivyLexicalIndex>`、`Arc<HybridVectorStore>`、`Arc<MultiBackendEmbedder>`，写/删/批量 upsert 直接调具体类型，无 `IndexWriter` / `IndexReader` 端口。**2026-12-23 已收口**：`LexicalIndex` / `VectorIndex` 端口 + `CandidateSource` / `RemoteLeafClient` 读端口；`SearchEngine::from_ports` 统一注入，远端 stub 契约测试落地。 | “后续只替换 adapter”不成立；远程 indexer / searcher 会牵动 SearchEngine 与入库代码 | 抽象索引读写端口（可保留本地 Tantivy adapter 的薄包装）；`SearchEngine` 与入库只依赖端口；提供本地 adapter + 远端 stub 适配器契约测试；不把 Qdrant / 内存 fallback 强行多抽无关 trait |
| **GAP-B03** | P0-2：`SearchCoordinator` 读 catalog 生成 `SearchPlan`（候选 split、剪枝、每 leaf 预算、快照标识）→ `LeafSearcher` 本地 adapter → root 合并 partial top-K | 代码中无 `SearchPlan` / `SearchCoordinator` / `LeafSearcher`；`SearchEngine::search` 直接 `pipeline.execute`（`index/engine.rs` 658-660）；`CandidateProvider` 直接并发调本地 lexical + vector 两个 `CandidateSource`，无 catalog 剪枝、无 leaf 预算、无 root 合并 | Node 0 当前能跑，但形态与单机强耦合；加远程 leaf 需重写搜索入口 | `SearchPlan` / `SearchCoordinator` / `LeafSearcher` 落地；Node 0 通过本地 leaf adapter fan-out（先 1–2 个本地 leaf 验证）；root 合并 partial top-K / 聚合；测试：catalog 剪枝、每 leaf 预算、合并与远程 leaf stub 可替换；`CandidateSource` 仍可保留为 leaf 内部召回适配器 |
| **GAP-B04** | P0-2：每请求钉住快照 / 世代；版本化游标；GC 宽限期 > 游标 TTL；确定性 tie-break；并发写入期间翻页不重不漏 | `TantivyLexicalIndex::retrieve` 每次取当前 `reader.searcher()`；`SearchRequest` 分页仍是 `page` 偏移；`recall_limit = (page * page_size * 8).clamp(80, 400)`（`pipeline.rs` 36-39），深页超过 400 后截断；无 cursor / snapshot token；无删除宽限期；`ScoringPolicy` 排序仅按 tier 与 score（525-529），无 `doc_id` 等确定性 tie-break | 翻页期间有写入会重复 / 漏结果；深页结果不完整；`has_next_page` 来自截断后的召回集；删除立即可见导致进行中的游标失效 | 请求级快照钉住（searcher / generation）；版本化游标（sort key + 快照标识 + 版本）；GC 宽限期大于游标 TTL；排序加确定性 tie-break；Bot / MiniApp / 接口一次切到游标，不留 page 双轨；并发写翻页测试（不重不漏）与删除宽限测试 |
| **GAP-B05** | P0-3：按资源分池预算（向量外部调用、未来远程 leaf，不是全局搜索总闸）；简化 QueryCost；QualityFactor 自适应降载（先观测后阈值）；过载指标可看 | 原审计：无 QueryCost / QualityFactor / 资源池 / 过载指标；`cached_query_vector` 无 single-flight、20k 满后整表清空。**2026-12-23 已收口**：QueryCost 简化模型、QualityFactor（默认 shadow + 观测/降级/过载计数）、查询向量 single-flight 与有界缓存、独立嵌入/远程 leaf `ResourcePool`（等待/在飞/最大等待指标）、`/api/metrics` 与后台总览可观测；不设全局搜索总闸。 | 突发流量下外部向量服务会被重复请求打爆；无法随耗时 / 失败自适应收窄召回；无过载可视化 | 资源分池预算（嵌入外部调用、未来远程 leaf 分开）；查询成本简化模型；请求级 / 管线级 QualityFactor 默认观测，阈值可配后启用；查询向量 single-flight + 有界缓存；过载 / 降载指标与测试；坚持不做全局并发闸 |
| **GAP-B06** | P0-7：索引字段与查询能力服务既有筛选 / 分面 / 策略：posted_at / peer_id / category / tier / language / risk 等；phrase / exclude / range / boost / facet 聚合；与 Taxonomy 共用 key 注册表 | 原审计：DocMapping v3 只有上述 5 个新 fast field 且未被生产查询消费；缺 category / tier / language；无 facet / 聚合计数；查询仍只有 QueryParser 字段 boost + 媒体码 boost，业务化 phrase / exclude / range 未接入；Taxonomy 的 index_policy 并未驱动 schema。**2026-12-23 已收口**：DocMapping v5 增加 category / tier / language 强制 fast field，published_at / source_peer_id 纳入 taxonomy fast-field 注册；`indexed_taxonomy_keys()` 暴露启用中的 Taxonomy fast/facet key 清单并由契约测试校验与 DocMapping 对齐；写入投影 category/tier/language；Tantivy 支持 phrase / exclude / range 与本地 fast-field facet 聚合；`GET /api/admin/index/facets` 暴露白名单聚合。 | 无法用现有接口做高效分面 / 剪枝；后续策略引擎缺少字段；搜索相关性只能靠现有 BM25 + 白盒分 | 补齐 fast field 并统一由 Taxonomy / DocMapping 注册表生成；既有 kind / category / branch 过滤与分面计数走索引；phrase / exclude / range 等仅作内部查询能力，不新增用户筛选 UI；结果卡仍不做 Snippet / 摘要 |
| **GAP-B07** | P0-8：arrival → searchable 的 time-to-search、阶段转化指标；split 发布与 checkpoint 原子更新 + 发布锁；管理面板可见 | 无 time-to-search / 阶段计数；入库是 DB upsert → 索引 commit / 删除 → `catalog.record_commit` 顺序独立执行，catalog 更新在 commit 后且持久化错误被忽略；无发布锁、无原子 checkpoint（`index/lexical.rs` 181-228、`index/catalog.rs`、`index/engine.rs` 298-354） | 无法知道采集到可搜耗时与卡点；中途崩溃可能 DB / 索引 / catalog 不一致；无并发发布保护 | arrival / indexed / searchable 阶段打点与转化指标；发布锁 + catalog / checkpoint 原子发布（失败回滚 / 重试）；管理面板可看 time-to-search 与发布状态；并发发布测试 |

### 2.3 C 组：策略、失败与反馈（P0-4 / P0-5 / P0-6）——R3

| ID | 期望 | 现状与证据 | 影响 | 修复完成标准 |
|---|---|---|---|---|
| **GAP-C01** | P0-5：统一 Visibility Policy Engine：surface + 主体 / 内容标注 + gate_reason + viewer 关系 / 设置 + 风险 → Allow / Hide / Downrank / Label / AgeGate + reason_codes；SafetySentinel 硬前置 | 原审计：可见性规则散落在 ValueGate / FilterPolicy / IndexPolicy / SafeIos / minor_filter / IndexPolicy 多处，无统一 action 与 reason_codes。**2026-12-23 已收口**：`VisibilityPolicy` + `VisibilityFlags` 决策矩阵输出五类 action + reason_codes；搜索 FilterPolicy、发现实体候选与 Bot 详情卡（`build_peer_preview_for`）共用同一策略入口；安全门禁 / 隐藏 / 黑名单 / 主体隐藏 / SafeIos / minor_age / impersonation / adult 全部统一。 | 新策略要在多处加 if；reason_code 不统一；后台 / 搜索 / 发现页行为难对齐；安全规则易漏；无法做可解释的 Downrank / Label | 定义统一 `VisibilityPolicy`（输入 surface / subject / annotations / gate / viewer / profile，输出 action + reason_codes）；把现有可见性 / SafeIos / 未成年 / 黑名单 / 主体隐藏收口为策略适配器；SafetySentinel 保持硬前置不可覆盖；搜索 / 发现 / 详情共用同一入口；补决策矩阵测试 |
| **GAP-C02** | P0-6：Served 独立于 Impression / Click；已看去重（布隆或等价）；疲劳、debunch、小比例探索、固定位选择器；扩展指标面板 | 原审计：无 served；page 1 渲染直接把发出当曝光；无搜索侧用户去重；无 debunch / 探索 / 固定位。**2026-12-23 已收口**：served 覆盖全部结果页，impression 限 page 1 并按 task/用户+日去重；搜索已看状态投影驱动疲劳降权，小比例确定性探索、页内同主体 debunch、D/E/F/G 固定位与广告扣减统一由 SlotPolicy 执行；`/api/admin/analytics` 输出 served→impression→click 漏斗并在总览展示。 | 曝光 / 指标口径失真（只要被展示就算曝光）；容易形成同主体垄断；无法衡量真实消费；没有探索机制会让推荐越来越窄 | 新增 served 层事件并与 impression / click 分离；用户级去重（布隆或等价）与疲劳打分；debunch、小比例探索、固定位选择器；指标面板展示 served→impression→click 漏斗；双端共享同一事件流，不建平行事件库 |
| **GAP-C03** | 所有推荐 / 发现展示面回写曝光 / 点击；日报有专属指标 | Bot 发现页有 impression 与不感兴趣回写；MiniApp `/api/discover/categories` 只返回数据，不记曝光 / 点击，`feed.js::renderDiscover` 只做展示与跳搜索；日报 `digest.rs` 只生成内容并入队 notify，无曝光 / 点击回写（总纲决策 7 的自述也承认） | MiniApp 个性化缺真实反馈；日报无法评估打开 / 点击效果；全站用户行为数据不完整 | MiniApp 分类 / 关键词展示与点击回写统一 traffic_events（经验签身份）；日报投递记录 served / 打开 / 点击（若 Telegram 能取得）；复用现有事件模型，不新建库；补 HTTP / UI 闭合测试 |
| **GAP-C04** | P0-4：失败分类 + FailOpenPolicy + 备份管线；发现页回退热词 / 榜单 | 原审计：发现页 `recommendations_round` 在榜单读取失败时静默当作空实体，再用热词补位，无 degraded / reason / 指标；热词也失败则整页为空；`public_discover_categories` 无降级回退。**2026-12-23 已收口**：榜单 → 热词 → 固定关键词兜底链显式化；Bot 返回统一 `PipelineReport.degradation`；MiniApp 分类接口返回 degraded/reason 并在存储读取失败时回退内置分类；`DiscoveryRuntimeMetrics` 暴露到公共指标与发现指标接口。 | 发现页故障对用户表现为“没内容”，缺乏可观测性；无法区分正常无数据与降级 | 发现页显式失败分类与降级结果（榜单 → 热词 → 固定兜底），响应带 degraded / reason（不改用户布局）；补发现页降级测试与指标 |
| **GAP-C05** | 热词分类来自稳定判定而非首条结果 | `SideEffectSink` 在 page 1 取首条命中主体的单一分类写回 `hot_keyword_meta.category_id`（`pipeline.rs` 702-744） | 同一关键词的结果顺序变化就会导致热词分类漂移；分类不准影响发现页分类 | 改为多结果投票 / 主体分类汇总 / 置信阈值（具体算法设计前先记录）；单条结果不能决定关键词分类；补单测 |

### 2.4 D 组：采集、主体与多节点（业务线）——R2，可与 R1 并行

| ID | 期望 | 现状与证据 | 影响 | 修复完成标准 |
|---|---|---|---|---|
| **GAP-D01** | 采集来源 = `SourceAdapter` 基类 + 适配器注册表；WebMirror / MTProto / 用户提交 / 雪球 / 相似频道 / 第三方搜索群 / 第三方 Bot 平级接入；`CrawlSource` 类型化 | `CrawlTask.source` 只是字符串；`crawler/scheduler.rs` 用 `stage` / `source` 字符串分支驱动 WebMirror、MTProto 富化、snowball_message、similar_channels、alias、admin、human_approved 等；无 `SourceAdapter` / `CrawlSource` 端口；关键词采集 / 第三方 Bot / 搜索群没有 Rust 执行逻辑（只有 `admin.js` 里 `keyword_collect` / `search_group` / `third_party_bot` / `sourceMode` 的孤儿文案映射）；`discovery_links` 只有后台手工录入 API + `DISCOVERY_HARVEST_ENABLED` 开关，未接自动来源；相似频道 / 雪球已有算法但仍是调度器内分支 | “补数据源”的业务核心仍无法用适配器扩展；第三方搜索 / Bot 来源未落地；`admin.js` 孤儿标签误导 | `SourceAdapter` trait + 编译期注册表（参考项目做法与原有方式平级）；把现有 WebMirror / MTProto / 用户提交 / 雪球 / 相似频道包成 adapter；新增关键词采集 / 第三方搜索群 / 第三方 Bot 适配器，产出统一候选写入 `discovery_links` / 收录流程；`CrawlTask` 带 `source_kind` 类型与来源元数据；清理孤儿文案；补每类适配器契约测试 |
| **GAP-D02** | 决定 10：收录主体必须 Bot 管理员；权限快照；`collector_state`（active / admin_lost / permission_lost）；`channel_post` / 群消息增量采集；`SubjectCollector` 领域对象 | `GroupSettings` 只有 `bot_is_admin: bool`（`core/models.rs` 752-754）；`handle_my_chat_member` 只同步这个布尔值（`bot/handlers.rs` 2177-2241）；Bot dispatcher 只有 `filter_message` / callback / my_chat_member / chat_member / chat_join_request，无 `channel_post` / `edited_channel_post` 分支（`handlers.rs` 240-255）；`handle_message` 是搜索命令 / 群模块入口，不是群消息归档器；没有权限快照、`collector_state`、`SubjectCollector` 或自动增量路径；全采完成（F）不触发 Bot 监听/增量 | 收录后的频道 / 群组无法通过 Bot 管理员持续汲取新内容；权限丢失无法停采；只能靠定时 Snowball 重采；与总纲决策 10 和“滚雪球 + 持续补充”目标缺口最大 | 领域对象 `SubjectCollector` + 权限快照 + collector_state；`my_chat_member` / 权限变更写状态；接入 `channel_post` / `edited_channel_post` 与群消息采集路径（经同一入库/标注/索引管线）；F 完成后启动增量监听；权限丢失停采并发通知；补权限变更 / 增量幂等测试 |
| **GAP-D03** | 多节点从 Node 0 同构：`TaskLease` / `RateLimitBudget` 领域类型；角色是配置不是代码分支；共享限速 / 更新队列 | `TaskLease` 仍是 `crawl_submissions` 行字段而非独立类型；`MtprotoAccountPool` 的 slots / `cooldown_until` / `flood_wait_until` / 租约全部在进程内 `RwLock`（`crawler/mtproto_pool.rs` 105-149、266-446），无共享 `RateLimitBudget`；`server/main.rs` 直接写死启动 crawler、TGCred、日报、收益、Bot、Admin；`node_id` 仅从 `COLLECTOR_NODE_ID` 读取用于采集；Bot 更新单进程消费，无共享队列 | 第二台采集节点无法共享账号冷却 / 配额，可能互相打爆；扩节点要改启动代码；搜索 / 索引角色无法拆出 | 类型化 `TaskLease` / `RateLimitBudget`（Postgres/Redis 共享）；账号冷却与限速共享；节点角色配置化（ingress / crawler / curator / indexer / searcher / scheduler / notifier 按配置启用）；评估共享更新队列；双节点共享限速与角色启动测试 |
| **GAP-D04** | 流水线每步模块化：入库是独立 `DocProcessor` 阶段，输出供标注 / 索引 / 门禁消费；不把存储与索引决策混在 SearchEngine | `SearchEngine::store_document` / `ingest_documents` / `ingest_document`（`index/engine.rs` 296-438）同时做 `ValueGate`、NSFW / 实体 / simhash / 媒体指纹富化、跨频道广告检测、存储 upsert、标注写入、`IndexPolicy` 决策、lexical / vector 写入调度；无 `DocProcessor` 端口；入库阶段无独立指标；`SearchEngine` 同时是存储编排 + 索引 + 搜索门面 | 入库逻辑改动牵一发动全身；规则 / 门禁 / 标注 / 索引不能作为独立模块被替换或测试；与“每步产出是下一步输入”有偏差 | 抽出入库阶段模块（事实抽取 / 门禁 / 标注 / 索引决策）与 `DocProcessor` 契约，输出结构化 `ProcessedDocument`；`SearchEngine` 只负责编排与索引适配器调用；入库阶段指标可观测；与 A04 共用一次规则计算；补 golden / 回归测试 |

### 2.5 E 组：框架分层、代码结构与文档债——R5（P1/P2，随改动收口）

| ID | 期望 | 现状与证据 | 影响 | 修复完成标准 |
|---|---|---|---|---|
| **GAP-E01** | 搜索 / 发现 / 日报 / 分类关键词共用推荐与排序框架（`ProductSurface` / `PipelineConfig`）；确有真实变体的组件才抽接口 | 搜索是 `HomeMixerPipeline` 7 阶段，但 `FeatureProvider` / `FilterPolicy` / `ScoringPolicy` / `SlotPolicy` / `SideEffectSink` 是具体结构体 + 关联函数，不是可替换组件；发现页是 `core/discovery.rs` 函数集 + `bot/discover_more.rs` provider 函数，未共用同一配置；无 `ProductSurface`（只有 `DiscoverySurface` 枚举）；`CandidateSource` 已抽 trait 是好例子 | 新增过滤 / 打分 / 槽位策略仍要改 `sousou-algo` 内核；发现页与搜索两套配置 / 指标 / 降级语义，后续一致性成本高 | 先收口成共享的 Pipeline 配置与阶段输出模型（允许先具体类型）；只对已有真实变体（候选源、标注器、完成策略、展示面、索引实现）建 trait；`ProductSurface` / 统一指标 / 降级契约落地；不为了抽象而抽象 |
| **GAP-E02** | SideEffect 同步 / 异步分清；重副作用不阻塞响应 | `SideEffectSink::emit` 在 `execute_with_metrics` 请求内 await（`pipeline.rs` 1132-1146），写入失败被吞掉；无异步队列 / 重试（当前写入轻，形态未达标） | 未来增加曝光明细、记忆、异步索引编译等副作用时直接拖慢首屏；失败不可观测 | 定义 SideEffect 端口与同步 / 异步分类；轻量写入可同步，重写入入队（复用持久化队列），失败可观测 / 重试；补超时与降级测试 |
| **GAP-E03** | 第 3 节分层：展示适配器 / 产品用例 / Pipeline 内核 / 领域契约 / 索引存储 / 采集适配器清晰分离 | 原审计：`admin/console.rs` 7736 行、`admin/admin.js` 7234 行、`bot/handlers.rs` 5294 行，HTTP 路由 / 数据组装 / 用例编排 / 展示耦合；`console.rs` 单文件 86 条路由。**2026-12-23 已收口**：`console.rs` 525 行入口 + `console/*`，`handlers.rs` 91 行入口 + `handlers/*`，`admin.js` 4 行入口 + `admin/js/{core,navigation,shell}.js` 与 `admin/js/views/*.js`。 | 修改一处页面 / 接口易影响其他功能；新人 / 代理难定位；审查成本高 | 随功能收口按用例拆模块（不单独为拆而拆）：HTTP handler → 用例层 → 仓储 / 索引；前端页面按视图拆；先拆当前正在修改的模块，保持每步可回归 |
| **GAP-E04** | 通知层统一且可解释：模板可编辑、频控、退订、通知资格链 | 基础层已统一（`notify.rs` + `bot_jobs` + `notify_templates`）；但无“谁该收到、何时不该收到”的资格链 / 频控决策，调用方分散 `enqueue_notify` / `enqueue_notify_job`；`NotificationAdapter` 未抽 trait（当前单一实现，按共识可暂不抽） | 通知增长后容易重复打扰、错过关键通知或无法统一审计；多通道扩展时要改调用点 | 建通知资格链（事件 → 用户偏好 / 去重 / 频控 → 模板渲染 → bot_jobs），调用方只发事件；模板与变量注册表复用现有；保留单一实现，不提前造多通道 trait；补频控 / 退订 / 去重测试 |
| **GAP-E05** | 总纲状态标记与代码一致；`PROJECT_STATE` / 契约 / 代码不出现过期描述；UI 文案无孤儿项 | `docs/architecture-target.md` 仍把 Annotation 与 P0-0~P0-8 整体标 📋（见 §2.1 / §6 阶段 7 / §10 开头），实际 Wave A 首批与 P0-4 搜索侧已落地；`admin.js` 保留 `keyword_collect` / `search_group` / `third_party_bot` 等无 Rust 实现的文案映射；本审计已同步总纲的这一部分状态 | 读文档的人（含代理）会把已落地项当未做、把设计位当现状；偏离“文档反馈最真实现状” | 审计与代码同步时更新总纲标记（本次执行）；每次交付收尾必须核对状态标记 / 旧路径 / 孤儿文案；以本审计文档作为当前缺口单一事实源 |

## 3. 下一步修复目标（按依赖排序）

> 两条线可并行：**数据内核线 R1** 与 **业务采集线 R2**；但每个 PR 必须唯一实现、无平行兼容路径，且用户面交互契约不变。R0 是其余各项的前置。

### R0 · 标注层收口（先做，P0-0 剩余）

- 范围：GAP-A01 ~ GAP-A07。
- 核心顺序：A01 / A02 / A03（来源优先级 + 审核结论入表 + 徽章读同一事实源）→ A04 / A05（事实出标注表、批量写、一次计算、投影接既有过滤）→ A06 / A07（适配器注册表、五类适配器、SubjectProfiler、版本重打）。
- 验收：`annotations` 只存判断 / 结论；memory + PG 测试证明“人工 > 规则 > 模型”；审核抽屉、列表标记、搜索过滤读取同一 active 标注；重打不覆盖人工；P0-0 五条验收全部可演示。

### R1 · 索引与搜索内核按分布式形态收口（P0-1 → P0-2 → P0-3）

1. **GAP-B01 + GAP-B02**：SplitMetadata 补全、共享 Catalog、IndexWriter / IndexReader 端口。
2. **GAP-B03 + GAP-B04**：SearchPlan / SearchCoordinator / LeafSearcher 本地 fan-out；请求级快照、版本化游标、删除宽限期、确定性 tie-break；Bot / MiniApp / 接口一次切换到游标，不留 page 双轨。
3. **GAP-B05**：资源分池 + QueryCost + QualityFactor（先观测后启用阈值）+ 查询向量 single-flight；不做全局搜索总闸。
- 验收：Node 0 本地多 leaf fan-out 合并正确；并发写翻页不重不漏；远程 leaf 仅换 adapter（stub 测试）；过载时可观测、可自适应收窄。

### R2 · 采集适配器与主体增量（业务线，可与 R1 并行；P0 业务目标）

1. **GAP-D01**：`SourceAdapter` + 注册表；现有 WebMirror / MTProto / 用户提交 / 雪球 / 相似频道包成 adapter；补关键词采集 / 第三方搜索群 / 第三方 Bot 适配器，候选统一进入 `discovery_links` / 收录流程；清理 admin.js 孤儿标签。
2. **GAP-D02**：`SubjectCollector` + Bot 管理员权限快照 + `collector_state` + `channel_post` / 群消息采集路径 + F 后增量监听 + `admin_lost` 停采。
3. **GAP-D03**：共享 `RateLimitBudget` / `TaskLease` 类型化、节点角色配置化、共享更新队列评估。
4. **GAP-D04**：入库 `DocProcessor` 模块化，与 A04 共用一次规则计算。
- 验收：新增采集来源只加 adapter（不改核心调度）；Bot 管理员频道 / 群组在 F 后可持续增量入库；权限丢失立即停采并通知；双节点共享限速可模拟验证。

### R3 · 策略与反馈（P0-5 → P0-6，依赖 R0 / R1）

- 范围：GAP-C01（Visibility Policy Engine）→ GAP-C02（Served 独立层、去重、疲劳、debunch、探索、固定位）→ GAP-C03（MiniApp / 日报回写）→ GAP-C04（发现页显式降级）→ GAP-C05（热词分类稳定化，可提前小修）。
- 验收：搜索 / 发现 / 详情共用同一可见性策略与 reason_codes；事件能区分 served / impression / click；MiniApp 与日报反馈进入统一事件流；发现页故障有降级标记与兜底。

### R4 · 索引能力与发布可观测（P0-7 → P0-8）

- 范围：GAP-B06（补齐 fast field、facet / 聚合、内部查询能力，不新增 UI 筛选）→ GAP-B07（time-to-search、阶段指标、原子发布 + 发布锁）。
- 验收：既有 kind / category / branch 筛选与分面走索引；采集到可搜耗时可见；发布失败可回滚 / 重试，并发发布受锁保护。

### R5 · 结构债（P1/P2，随改动收口）

- 范围：GAP-E01（共享 Pipeline / ProductSurface，按真实变体抽象）→ GAP-E02（SideEffect 异步）→ GAP-E03（大文件分层拆解）→ GAP-E04（通知资格链）→ GAP-E05（文档状态 / 孤儿文案核对，已随本次审计开始执行）。
- 原则：不为单一实现造 trait；不单独为拆而拆；只抽真实变体、只拆正在改的模块。

## 4. 设计位保留（不列入当前修复）

按“只对存在真实变体的环节抽接口、单一实现保持简单”的共识，下列对象保留为设计位，不因本审计提前造抽象：`NotificationAdapter` 多通道适配、`SurfaceRenderer` 全展示面抽象、`CloneBotSurface` 独立类型、`InterestCluster` / `RepresentationProvider`（无数据与模型前不接）、对象存储 / Quickwit 索引后端、远程 indexer / searcher 物理部署。它们对应的领域位与接口方向已在总纲保留；真正接入时走已定的 adapter 扩展点。

## 5. 执行结果（2026-12-22 本轮）

### 5.1 已完成（代码 + 全量测试通过）

- **D04 入库 DocProcessor 模块化（2026-12-22 完成）**：
  - 新增 `sousou-index/src/doc_processor.rs`：`DocProcessor` 端口（`process(doc, storage) -> Result<ProcessedDocument>`）+ 默认 `RuleDocProcessor` 实现；`ProcessedDocument` 输出「补全事实字段的文档 / 规则标注 / `DocumentProjection` / `ProcessDecision`（Hidden{reason} / LexicalOnly / Hybrid）/ 阶段统计 / 安全依据」，处理器不直接写文档表 / 标注表 / 索引。
  - `SearchEngine` 持有 `processor: Arc<dyn DocProcessor>`；`store_document` 只负责编排：调用处理器 → 主体级安全升级（`handle_blocked_document`）→ 标注与文档落表 → 按决策交给批量提交/删除；原内联的 ValueGate / NSFW / 实体 / simhash / 媒体指纹 / 跨频道广告 / 标注投影 / IndexPolicy 计算移入处理器，规则标注仍只计算一次；跨频道候选判定与 `sweep_cross_posted_ads` 共用同一实现。
  - 阶段指标：新增 `DocProcessMetrics`（docs_processed / docs_annotated / annotations_produced / docs_duplicate / safety_flagged / hidden_gate / hidden_safety / hidden_cross_posted / lexical_docs / hybrid_docs / process_ms_sum / process_ms_max），随 `PublishRunSummary.processor` 在 `IngestMetrics::record_finalize` 同事务累加；`/api/metrics` 与 `/api/admin/overview.metrics.ingest.processor` 可见。
  - 验证：`doc_processor` 单测（跨频道广告候选与决策结构）；现有 curation / golden / 发布测试回归通过；`admin_console` 断言 overview 的 processor 指标与隐藏/正常文档计数；`cargo test --workspace` 全绿。
- **D03 多节点共享限速 / 任务租约 / 角色拆分（2026-12-22 完成）**：
  - 类型化任务租约：`sousou-core::TaskLease`（task_id / owner_node / lease_until / attempts）；`claim_crawl_task_for_node` 返回 `(TaskLease, CrawlTask)`，`renew_crawl_task_lease` / `complete_crawl_task_leased` 接收 `&TaskLease`；调度器、Agent HTTP API（返回租约字段、完成时构造持有者租约）与 Memory/PG 存储统一改用该类型，旧 `i64` 参数双轨已删。
  - 共享 `RateLimitBudget`：新增领域结构（key / owner / lease_until / status / cooldown_until / flood_wait_until / window_day / window_count / last_used_at）与迁移 `0055_rate_limit_budget.sql`；Memory/PG 实现 `list_rate_limit_budgets / try_claim_rate_limit_budget（原子租约，过期接管）/ update_rate_limit_budget_usage / release_rate_limit_budget（owner 围栏释放）/ update_rate_limit_budget_limits（写入 flood wait / 冷却）`。
  - MTProto 账号池：`acquire_lease / acquire_executor_lease / acquire_executor_lease_for` 改为 async；每次领取先合并共享 `crawler_accounts` 与 `rate_limit_budgets`（其他节点的冷却 / flood wait / 日计数 / 角色变更），再以共享预算原子独占账号；similar 调用间距与日配额、resident 入群计数、主动冷却与 flood wait 全部跨节点共享；释放时写回冷却与计数；`MTPROTO_ACCOUNT_LEASE_SECS` 默认 180s，节点崩溃到期可接管；错误处理先于释放写共享 flood wait。
  - 关键词采集周期互斥：多节点共享预算键 `discovery:keyword_cycle`，同一周期只有一个节点能抢占执行，租约长度 = 采集周期。
  - 节点角色配置化：`NodeRoleSet` / `NodeStartPlan`（`SOUSOU_NODE_ROLES`，默认全角色、兼容 `all` / `node-0`）；7 个角色 ingress / crawler / curator / indexer / searcher / scheduler / notifier。服务器按 plan 启动：`crawler`（或 curator/indexer，当前共用采集 worker）启动采集、`scheduler` 启周期任务、`searcher` 启 HTTP / 后台 API、Bot 运行时按 `ingress`（更新处理）与 `notifier`（仅共享 bot_jobs worker，不轮询、不改资料）分别开关；`MultiBotOrchestrator::spawn_all` 接收角色集合。
  - 共享更新队列评估：新增 `docs/bot-update-queue-evaluation.md`——单 Bot Token 只能单消费者轮询，当前保持“单 ingress 直连 Dispatcher + 独立 notifier 消费 bot_jobs”；记录方案 B（bot_updates 表 + 多 worker）的触发条件与实施前置，暂不造表。
  - 验证：`sousou-core` node_roles 单测；`sousou-storage/tests/rate_limit_budget.rs`（双节点租约独占 / 过期接管 / usage owner 围栏 / 冷却共享 / flood wait 硬等待与过期恢复）；`crawl_lease.rs` 改用 TaskLease 后回写围栏 / 接管通过；`cargo test --workspace` 全绿。
- **D01 数据源适配器与第三方关键词采集核心（2026-12-22 完成）**：
  - 来源身份类型化：`CrawlSource`（admin / user_submit / owner_submit / human_approved / keyword_collect / search_group / third_party_bot / similar_channels / snowball_message / alias / discovery / seed / import / manual / Other）成为 `CrawlTask.source` 与 `DiscoveryLink.source` 的类型；`CrawlTask.meta`（keyword / provider / discovery_link_id）随迁移 `0054_discovery_adapter.sql` 落 `crawl_submissions.meta`，`discovery_links.provider` 记录具体渠道（搜索 Bot / 搜索群 / 引擎名 / 上游主体）。调度器把“任务来源”和“审核结论来源”拆成两个变量，不再混用。
  - 适配器注册表：`sousou-core::SourceAdapter`（`kind / keyword_driven / discover`）+ `SourceRegistry` + `DiscoveryRequest`；`sousou-crawler::discovery_sources::builtin_registry` 注册：`TextLinkSource`（文本/导入）、`SnowballSource`（雪球）、`SimilarChannelsSource`（MTProto 相似频道）、`KeywordSearchSource`（HTTP 关键词搜索引擎 URL 模板）、`MtprotoKeywordSource`（第三方搜索群 / 第三方搜索 Bot）。新增来源只需实现 trait 并注册，不改调度主流程。
  - 第三方执行：MTProto executor 租约发关键词 → 轮询回复 → 解析正文 `t.me` / `@username`、URL/WebView 按钮与「下一页」callback（最多 `max_pages`）→ 释放租约并回写 flood/错误；纯解析逻辑已单测。HTTP 搜索引擎按 `{keyword}` 模板请求并提取公开用户名；不可用/无账号 fail-open 记错误、不写候选。
  - 统一候选池与入队：雪球 / 相似频道候选由调度器标 `queued` 后直接入采集队列（保持原有滚雪球即时性）；关键词 / 搜索群 / Bot 候选写 `discovery_links`，按配置 `auto_harvest` 与 `harvest_limit` 转 `CrawlTask`，保留来源、关键词、provider 与候选 id。关键词种子 = `seed_keywords` + 近 7 天热搜词 + 关键词库启用词；冷却避免重复外呼，全部适配器失败不记冷却。
  - 配置与运行：`app_settings.discovery_sources`（默认 `enabled=false`，无配置不产生外呼）；后台 API `GET/POST /api/admin/discovery/sources`、`POST /api/admin/discovery/run`（可指定单个关键词）；`spawn_workers` 内 30 秒检查一次周期。默认关闭，本轮不改用户面 UI/交互。
  - 验证：`sousou-core` CrawlSource/TextLinkSource 单测；`sousou-crawler` source_adapters（雪球、回复解析、HTML 解析、本地 HTTP mock 搜索）+ discovery_sources（配置校验、候选→任务来源/元数据、冷却、配置回读）；`sousou-server` admin discovery API 校验；`cargo test --workspace` 全绿。
- **D01 抓取执行通道适配器统一（2026-12-22 完成）**：
  - 新增 `sousou-crawler::fetch_adapter`：`FetchChannel`（WebMirror / MtprotoInvite / Article / BotIncremental）、`FetchInput` / `FetchOutput`、`FetchAdapter` 端口与 `FetchRegistry` 编译期注册表；统一输出语义为 Subject / Peer / Document，不强行抹平差异。
  - `WebMirrorFetchAdapter` 承接公开频道首屏与历史两阶段；`MtprotoInviteFetchAdapter` 承接私密邀请加入；`ArticleFetchAdapter` 承接 Telegraph 文章抽取；调度器只解析目标、决定阶段与调用注册表，不再直接调用这三个具体抓取实现。
  - `sousou-bot::collector::BotIncrementalFetchAdapter` 实现同一 `FetchAdapter`，Bot 增量消息先经过统一抓取契约再进入 `ingest_document`。
  - 验证：`sousou-crawler` 46 项（含通道编码、注册表路由、输出形状校验、缺失通道、适配器不匹配请求与历史缺少 seed）、`sousou-bot` 90 项（含 Bot 增量契约）；全仓测试通过。
- **D02 主体增量采集收口（2026-12-22 完成）**：
  - 主体身份统一：`sousou-core::peer_identity` 成为 `deterministic_peer_id` 单一实现（Web 镜像 / MTProto / Bot 共用），文档 `doc_id = msg:{peer_id}:{msg_id}`、`peer_id`、`AdmissionReview.chat_id` 一律用规范主体 ID；Telegram 真实 chat_id 只留在 `GroupSettings`；后台审核 / 内容 / 榜单与 Bot 群设置改为按公开用户名 join（`find_group_settings_by_username`）。
  - `SubjectCollector` 状态机：`inactive / active / admin_lost / permission_lost`；`my_chat_member` 写入管理员权限快照（`can_*`）、加入/升权/降权/移出分别落状态；只有 Bot 管理员 + 主体已全量收录（F/E/D）且未失权才可采集（G 不启动增量）；F 完成时调度器自动把监听置 `active`；失权立即停采并经统一通知层 `collector_stopped` 模板通知群主/频道主。
  - 增量入口：`sousou-bot::collector` 统一把 `channel_post` / `edited_channel_post` / 群消息 / 编辑群消息转为同一 `IndexedDocument` 走 `ingest_document`（同 doc_id upsert 幂等，不新建内容对象）；群内搜索触发词（/s 与 prefix/all 触发）不进入内容库；不改变群内搜索、封禁、验证、欢迎等既有行为。
  - 验证：`sousou-core` collector 纯函数测试（门禁矩阵 / 成员状态迁移）、`sousou-bot` collector 测试（规范 ID / 标题、群搜索触发不归档、同消息幂等 upsert）、`sousou-storage/tests/collector.rs`（F 后仅管理员激活、用户名 join）；`cargo test --workspace` 全绿。
- **R0 标注层收口（GAP-A01~A07）**：
  - A01 来源优先级守卫：`sousou-core::annotation::can_supersede` + Memory / PG `upsert_annotations` 双侧守卫（低优先级 / 人工硬红线不可覆盖）；补充存储与 HTTP 重打测试；
  - A02 AI / 人工结论入标注：`annotate_peer` 区分 `Rule / Model / Human`，人工显式 false 可覆盖 AI true；采集 `record_admission_result` 与后台 `admin_review_admission` 均写入 peer annotations；
  - A03 单一事实源：删除 `marks.rs` 读时规则重算，列表 / 审核抽屉批量读取 active 标注投影 Badge（`list_annotations_for_subjects` 批量接口）；
  - A04 减负：事实字段不再进入标注表（删除 FactAnnotator 写入）；入库 `store_document` 只算一次 `annotate_document` 并同时写标注与索引投影（`DocumentProjection`），`lexical.upsert_documents_projected` 不再重算；PG 写入包进单事务，Memory 批量校验；
  - A05 投影消费：`DocMapping` v4 新增 `risk_tags`（由 active 标注派生；v5 再补齐 category/tier/language 与时间范围），既有媒体 kind 筛选走 `media_kind` + `has_media`，`chat:@username` 走 `source_peer_id`，`minor_filter` 走 `risk_tags` 预过滤；人工改标注后 `refresh_document_projection` 刷新索引投影；
  - A06 适配器：`AnnotatorRegistry` + Photo / Audio / Post / File 专属规则适配器（连同 Video / Safety / Relation）；新增 `SubjectProfiler` / `SubjectProfile` 主体聚合契约；入库 duplicate 由跨频道 simhash 真实计算传入；
  - A07 重打：`reannotate` 只写需要变化的规则标注（跳过人工等更高优先级 / 同版本同内容），旧规则 key 置 `retired`，变更后刷新索引投影；新增 `retire_annotations_except`（Memory / PG）。
- **B04 请求级快照 + 版本化游标 + 删除宽限期（2026-12-22 完成）**：
  - 契约：`SearchRequest.cursor` 取代 `page`；`SearchResponse` 输出 `page_number / total_pages / next_cursor / previous_cursor`，不再接受页码分页；`sousou-core::search_cursor` 定义 `SEARCH_CURSOR_VERSION = 1`、`SearchCursorRecord`（version / snapshot_id / snapshot_generation / sort_key / page_size / query_fingerprint）和 `c1-<16hex>` 不透明 token，解析时校验版本、TTL、查询/筛选/用户指纹和排序栅栏。
  - 请求级快照：`PinnedSearchCoordinator` 把候选源钉成 `CandidateSnapshot`，本地 `TantivyLexicalSnapshot` 在同一 writer 锁下同时捕获固定 `Searcher` 与 catalog 世代；`SearchSnapshotStore` 物化完整页（默认 TTL 900 秒、最多 64 包、绝对 TTL、有界淘汰），翻页只读快照包，不再触碰索引/重算排序。候选窗口仍受 `ProductPipelineConfig.recall_max`（默认 400）这一资源预算约束，但不再按页码重算；QueryCost/更深窗口调优归 B03/B05。
  - 删除宽限期：`IndexCatalog.pending_deletes` 持久化；`TantivyLexicalIndex::remove_documents` 立即把索引文档改写为 `is_indexed=0` 隐藏（新搜索立即不可见），物理删除延迟到宽限期后执行；默认 1200 秒，且 `index_delete_grace_secs()` 强制不小于游标 TTL + 60 秒，重启后仍保留隐藏与待清理标记。
  - 全端切换：Bot 搜索回调、Inline Query 的 `next_offset`、MiniApp `feed.js`、`/api/search/explain` 与后台模拟器统一改走游标，不留 page 双轨；游标过期/不匹配返回 `SousouError::InvalidCursor`（客户端错误、不 fail-open），MiniApp 自动回首页重搜，Bot 提示重新发送关键词。
  - 验证：`cursor_pagination::cursor_pagination_survives_concurrent_writes_and_deleted_docs_without_dup_or_miss`（并发写入 + 删除期间翻页不重不漏、可回退、新搜索见写/不见删、错查询/旧版本游标拒绝）；`search_snapshot`（TTL/淘汰/指纹/排序栅栏）；`lexical`（pinned snapshot 世代与隐藏/宽限/物理清理）；`pipeline_golden`（游标下一页/上一页）；`admin_console`（游标接口且无 page 字段）。
- **B07 发布锁 + 原子 checkpoint + time-to-search（2026-12-22 完成）**：
  - 契约：`PublishLock` / `PublishRunSummary` / `IngestMetrics` / `PublishReceipt` 落入 `sousou-core`；`SystemMetrics` 增加 `ingest`、`crawl_indexed/rejected/failed` 与 `active_publish_lock`。`StorageRepository` 新增 `acquire/release/get_publish_lock`、`begin_publish`、`finalize_publish`、`fail_publish`。
  - 发布锁：本地 Tantivy writer 锁保留为进程内快路径；跨节点租约落 `index_publish_locks`（迁移 `0053_publish_lock.sql`：owner / fence / expires_at）；MemoryStorage 提供等价实现。过期租约可接管，fence 递增；引擎发布前等待锁、提交与 checkpoint 完成后释放。
  - 原子发布：`SearchEngine::publish_documents_with_checkpoint` 流程为“入库准备 → {publish_id} preparing 日志 → 词法 commit（返回 catalog generation）→ `finalize_publish` 在同一 DB 事务中写 crawl checkpoint + 发布日志 + 阶段指标”。提交失败调用 `fail_publish` 且不推进 checkpoint；`finalize_publish` 以 publish_id 幂等，重试重新入库覆盖（全文同名文档幂等），避免把部分完成误判为全部完成。调度器不再在采集前提前写 checkpoint，改为把目标 checkpoint 交给发布口一次提交。
  - time-to-search 与阶段转化：以文档 `indexed_at`（到达时刻）到词法提交时刻计算每批样本，持久化 sum/count/max 与最近 512 样本；统计 `batches / docs_received / docs_stored / docs_hidden / docs_searchable / docs_failed / failed_batches / pending_batches / last_generation / last_publish_* / recent_publishes`。管理后台总览新增“采集与发布”区，展示平均/P95 time-to-search、阶段计数、采集任务终态、最近发布记录与发布锁状态。
  - 验证：`sousou-storage/tests/publish.rs`（锁并发阻挡/释放/过期接管/fence、begin 不写 checkpoint、finalize 原子写 checkpoint+指标、幂等重放、失败不推进 checkpoint、重试成功）；`publish_pipeline.rs`（到达→可搜样本 ≥1s、隐藏内容入库计数、世代返回、并发两批发布得到不同 catalog 世代并最终都可搜）；`admin_console.rs`（overview 与 /api/metrics 暴露 ingest 指标）；全仓测试通过。

- **B01 共享 Catalog + SplitMetadata 剪枝（2026-12-22 完成）**：
  - `IndexSplit` 已补全 `time_range / tags / maturity / source_id / node_id / delete_opstamp / num_merge_ops / doc_mapping_uid`；`LocalIndexCatalog` 每次 commit 写入时间包络与 kind 标签并集，缺失元数据保守保留；本地 `catalog.json` 写失败计数与最近错误进入 `CatalogPersistStats`，下一次变更自动重试，`/api/metrics.index_catalog` 与后台 overview 可读。
  - 新增迁移 `0056_shared_index_catalog.sql` 与 `StorageRepository` 共享 catalog 三方法（Memory / PostgreSQL 双适配器）；`SearchEngine` 在启动、发布、删除、隐藏/恢复、重投影、重建后同步 active split；共享列表按 `(node_id, split_id)` 聚合 published splits，避免不同节点相同逻辑 split_id 互相覆盖。
  - `SplitPruneFilter` / `IndexSplit::matches_prune` / `select_splits` 从既有 `category_filter` / `facets.kind` / `branch_filter` 推导标签剪枝，并支持时间、来源、节点、DocMapping 版本；缺失元数据不剪。
  - 验证：`sousou-core` 剪枝与计划预算单测；`sousou-storage/tests/shared_index_catalog.rs` 双节点聚合；`sousou-index` catalog 元数据累计与持久化故障恢复单测；`publish_pipeline.rs` 发布/隐藏/恢复同步共享 catalog；`admin_console.rs` 指标断言。
- **B03 SearchPlan + Catalog 路由 + 远程 Leaf（2026-12-22 完成）**：
  - `SearchPlan::from_catalog` 生成候选 split、每 leaf 预算 `ceil(total/n)`、被剪计数与快照世代；`candidate_leaves` 使用 `node_id/split_id` 路由键，保证多节点唯一。
  - 新增 `RemoteLeafRequest` / `RemoteLeafClient` 端口；`PinnedSearchCoordinator::gather_catalog_with_plan` 并行路由本地 lexical split（已钉住快照）与远程 split（未配置/失败/超时 fail-open），root 按 doc_id 合并 lexical/vector partial top-K；主链附带本地向量辅助源，备份链只走词法。
  - `HomeMixerPipeline` 每次搜索优先读取共享 catalog 生成可剪枝计划；catalog 为空或读取失败回退本地 leaf 计划，Node 0 与既有测试保持可用。
  - 验证：pipeline 单测（元数据剪枝、每 leaf 预算、远程 stub 调用与合并、远程失败 fail-open）；publish_pipeline 端到端发布后搜索走共享 catalog 计划；全仓测试通过。
- **C03 日报曝光 / 点击回写收尾（2026-12-22 完成）**：
  - 日报入队仍复用统一 `bot_jobs(kind=notify)` 与 `notify_templates`；入队时记录 `served`（surface=`daily_digest`，按用户+日去重）。
  - `build_daily_digest` 额外保留推荐主体的 username / peer_id / 类型 / 人数元数据；`build_digest_buttons` 通过 `TrafficLinkBuilder` 为热词生成搜索深链、为推荐主体生成日报承接卡深链（`t.me/<bot>?start=<token>`），按钮随 notify job 的 `buttons` 渲染为 Telegram 内联键盘。
  - `/start` 处理日报令牌时记录 `bot_start`（打开）与 `digest_click_event` 生成的精确 `click`（surface=`daily_digest`、target=热词/推荐主体、placement=`digest_hot`/`digest_recommended`）；热词复用既有搜索分支，推荐主体复用 `render_interpush_landing` 承接卡并带直接入口。新增 `TrafficPurpose::DailyDigest`，仍共用 `traffic_tokens` / `traffic_events` 单一事件模型。
  - 验证：`sousou-core` `digest_click_event` 单测；`admin_console::daily_digest_goes_through_notify_jobs_and_respects_subscription` 断言日报按钮、令牌 surface/purpose、served 事件与同日幂等；全仓测试通过。
- **E04 通知资格链（2026-12-22 完成）**：
  - 新增 `sousou-core::notify` 统一资格链：`NotifyEvent` → 用户偏好 / 去重 / 频控 / 静默 → `bot_jobs`；调用方只提交事件（模板 key、变量、事件身份、可选按钮），不再直接写 notify job。
  - 策略注册表 `NOTIFY_POLICIES`：`daily_digest` 为 Digest（必须订阅、遵守 `notifications_enabled` 总开关、每日 1 条、最小间隔 20h、23:00–09:00 北京时间静默延后）；其余现有通知为 Transactional（关键通知不受退订/频控/静默影响，只做事件身份去重）。新增营销类策略位 `NotifyPolicy::marketing()`，模板与策略必须显式登记（bot 模板测试校验）。
  - `UserPreference` 新增 `notifications_enabled`（默认 true，迁移 `0057_notification_preferences.sql`，Memory/PG 双实现，MiniApp 偏好接口可读写）；`digest_subscribed` 仍为日报专项订阅。
  - `StorageRepository` 新增 `bot_job_exists_by_dedupe_key` 与 `count_bot_jobs_since`（Memory/PG）；去重预检 + 唯一约束兜底，频控按模板统计当日/最小间隔；静默命中时写入未来 `run_at` 延后投递。模板渲染仍复用唯一发送 worker 的现有可编辑模板，不新建通知通道。
  - 调用方收口：admin 封禁/提现/审核、crawler 收录通过、bot 漂移/停采、日报全部改走 `enqueue_notify_event`；删除直接 `enqueue_notify_job` 入口。
  - 验证：`sousou-core` 策略/静默单测；`sousou-storage/tests/notification_chain.rs` 退订、去重、频控、静默延后、关键通知直达；`admin_console` 偏好接口 `notifications_enabled` 往返；全仓测试通过。
- **E02 SideEffect 同步 / 异步分层（2026-12-22 完成）**：
  - 新增 `sousou-core::side_effect`：`SideEffectKind` 明确分类——`RecordImpressions` / `SearchLog` 为 Sync（请求内带超时），`TrafficEvents` / `HotKeywordCategory` 为 Deferred（写入持久化队列）；`SideEffectPort` 成为搜索管线依赖的唯一副作用端口。
  - `HomeMixerPipeline` 默认注入 `SideEffectSink`，可替换；请求级 `side_effect_timeout_ms`（默认 100ms）超时后直接返回响应并记 `PipelineMetrics.side_effect_timed_out`；同步写入另有 50ms 超时与失败计数，不让副作用拖住首屏。
  - 重型批次（流量事件 + 热词分类投票）序列化为 `SearchSideEffectBatch`，复用 `bot_jobs` 持久化队列（保留消费端 `__sousou_side_effects__`、`job_kind=search_side_effect`、租约/重试），由 server 独立 worker 消费；失败保留 `last_error` 并最多重试 3 次。
  - `SystemMetrics.side_effect` 暴露 queued / processing / done / failed / retried / last_error；`/api/metrics` 与后台 overview 可直接观测。
  - 验证：`sousou-core` 分类单测；`sousou-algo` 慢 SideEffect 超时降级单测；`sousou-storage/tests/side_effect_queue.rs` 队列延迟执行/热词投票/失败重试与指标；集成搜索测试在异步队列 drain 后校验关键词流量；全仓测试通过。
- **E01 ProductSurface / 共享 Pipeline 配置与阶段报告（2026-12-22 完成）**：
  - 新增 `sousou-core::product_pipeline`：`ProductSurface`（Search / BotDiscoveryEntity / MiniAppCategoryKeyword / BotCategoryKeyword / DailyDigest / AdminCloneBots）、`ProductPipelineConfig`（统一页大小、配额、疲劳、召回窗口、超时、游标预算）、`ProductPipelineReport` / `PipelineDegradation` / `PipelineStageMetric`。
  - `HomeMixerPipeline` 删除本地 `SearchPipelineConfig`，统一读取 `ProductPipelineConfig`，`PipelineMetrics.report` 输出 `Search` 的阶段报告；Bot 发现页 `recommendations_round`、日报 `build_daily_digest` 与分类关键词接口共用同一配置 / 报告 / 降级模型（分类 API 暴露 `surface` 与 `pipeline`）。
  - `discovery` 删除 `DiscoverySurface` / `DiscoverySlotConfig` / `DiscoveryFatiguePolicy`，统一使用 `ProductSurface`；按真实变体保留具体策略类型，不为抽象而造 trait。
  - 验证：`sousou-core` product_pipeline / discovery / digest 单测、`sousou-algo` 搜索管线与报告断言、`sousou-bot`、`sousou-server --test admin_console` 回归；全仓测试通过。
- **B02 索引读写端口契约（2026-12-23 完成）**：
  - `SearchEngine::from_ports` 是本地与远端索引适配的统一构造入口：注入 `Arc<dyn LexicalIndex>`、`Arc<dyn VectorIndex>`、`Vec<Arc<dyn CandidateSource>>` 与可选 `RemoteLeafClient`；`initialize_with_remote_leaf` / `new_in_memory_with_remote_leaf` 委托同一入口。
  - `crates/sousou-index/tests/port_contract.rs` 用远端 indexer / vector stub 验证 `ingest_document` 的 `upsert_documents_projected`、`upsert_vector` 与 `takedown_documents` 的 `remove_documents` 均经端口生效；远端 searcher 契约由 B03 的 `RemoteLeafClient` stub 测试覆盖。
  - 验证：`cargo test -p sousou-index` 全绿（含新增契约测试）；全仓测试另跑。
- **B05 查询成本 / 资源分池 / 过载观测（2026-12-23 完成）**：
  - `sousou-core::QueryCost` 简化成本模型按召回窗口、词数、番号数与是否请求向量估算工作量，进入 `PipelineMetrics` 与运行态最近查询信息；`QualityFactor` 保持默认 shadow，新增观测/降级/过载计数。
  - `sousou-algo::ResourcePool` 提供独立嵌入池（`SEARCH_EMBED_CONCURRENCY`，默认 32）与远程 leaf 池（`SEARCH_REMOTE_LEAF_CONCURRENCY`，默认 16），记录 limit/in_flight/waiting/waits/max_wait；向量嵌入与远程 leaf 调用走各自池，不设全局搜索总闸。
  - `HomeMixerPipeline::runtime_metrics` → `SearchEngine::search_runtime_metrics` 接入 `/api/metrics` 与 `/api/admin/overview`；后台总览新增“搜索资源池”区，展示质量因子、两个资源池、过载观测与最近查询成本。
  - 验证：core QueryCost 与 QualityFactor 单测；algo ResourcePool 并发单测、pipeline 运行态指标测试、远程 leaf 池命中与 query-vector single-flight 回归；`admin_console` 32 项（含 search_runtime 断言）；全仓测试全绿；浏览器总览无脚本错误。
- **B06 fast field / 业务查询与 facet（2026-12-23 完成）**：
  - `DocMapping` 升级 v5：新增 `category` / `tier` / `language` 强制 fast field，`published_at` / `source_peer_id` 纳入 taxonomy fast-field 注册；`indexed_taxonomy_keys()` 暴露启用中的 Taxonomy `FastField/Facet` key 清单，契约测试校验其进入 `DocMapping`。
  - 写入投影：`category` 由 `doc_kind.branch()` 生成（channel/group/bot/content），`tier` 规范为大写 D/E/F/G/none，`language` 使用固定规则检测 zh/ru/en/unknown；`SearchRequest` 新增 `facet_value` 与 `time_range_filter`，内部调用方可用 `facets.category/tier/language/after/before`。
  - 查询与聚合：`TantivyLexicalIndex` 支持 phrase / exclude / range 查询与本地 fast-field facet 计数；`LexicalIndex` 端口新增可选 `facet_counts`（默认空列表，兼容远端 writer），`SearchEngine::facet_counts` 与 `GET /api/admin/index/facets?field=...` 暴露白名单字段聚合。
  - 验证：core `DocMapping v5` / taxonomy 注册 / 语言检测单测；index `fast_fields_phrase_exclude_range_and_facets_work`；`admin_console` facet 接口鉴权、白名单与计数断言；全仓测试通过。
- **C01 统一可见性策略（2026-12-23 完成）**：
  - `sousou-core::VisibilityPolicy` 扩展 `VisibilityFlags` / `evaluate_flags` / `evaluate_peer`：统一输出 Allow / Hide / Downrank / Label / AgeGate 与 reason_codes；优先级为硬隐藏（hidden / blacklist / 主体未索引 / safety_gate / SafeIos 成人 / minor_filter 未成年）→ AgeGate（未成年年龄信号）→ Downrank（impersonation_risk）→ Label（adult_content）→ Allow。
  - 搜索 `FilterPolicy` 消费新策略：Hide/AgeGate 过滤，Downrank/Label 保留；发现页实体候选按同一策略过滤 SafeIos 成人项；Bot 详情 `build_peer_preview_for(peer_id, profile)` 按同一策略拒绝不可见主体，并过滤顶部帖子与相似频道。
  - 验证：core 决策矩阵单测覆盖五类 action 与原因码；index `detail_preview_uses_same_visibility_policy_as_search` 契约测试；algo/bot/index 相关回归全绿。
- **C04 发现页显式降级与兜底（2026-12-23 完成）**：
  - Bot 顶部推荐显式串联“榜单实体 → 当日热搜关键词 → 固定关键词兜底”：榜单读取失败、热词失败、固定兜底分别映射到 `rankings_unavailable_hot_fallback` / `hot_keywords_unavailable` / `discovery_unavailable`，不改用户布局。
  - `DiscoverData` / `HotKeywordsData` 携带 `PipelineDegradation`；MiniApp `/api/discover/categories` 返回顶层 degraded/reason 与 pipeline degradation，存储读取失败时回退 `builtin_category_specs()`（仅错误时回退，后台删空分类不回退）。
  - 新增 `DiscoveryRuntimeMetrics`（rounds/degraded/rankings_failures/hot_keyword_failures/fixed_fallbacks/last_reason），接入 `/api/metrics`、后台 overview 与 `/api/admin/discovery/metrics`。
  - 验证：bot 降级链与固定兜底单测；admin_console 分类降级与公共 metrics 断言；全仓测试通过。
- **C02 Served / 已看去重 / 疲劳 / 探索 / 多样性与漏斗（2026-12-23 完成）**：
  - `served` 覆盖每次结果页实际下发；`impression` 只记录 page 1，事件按 `search_task_id` 或 `tg_user_id + 日` 去重；`record_impressions` 仅在 page 1 同步更新文档曝光计数，避免翻页重复计入。
  - `FeatureProvider` 读取 30 天 `UserSeenState` 为已看 doc / 主体；`ScoringPolicy` 应用 `seen_penalty` / `seen_peer_penalty`，并对未见候选按 `exploration_ratio`（默认 0.10）与 `exploration_boost`（默认 0.03）做确定性探索（仅登录用户）。
  - `SlotPolicy` 保留固定 D/E/F/G 分层配额与广告扣减，新增页内同主体间隔 debunch；同文/同视频折叠与每页同主体上限继续生效。
  - `/api/admin/analytics` 聚合 served / impression / click 漏斗与转化率；后台总览新增“搜索漏斗”指标行。
  - 验证：algo 已看疲劳/debunch/探索单测；pipeline golden 按 intentional debunch 更新顺序并通过；全仓测试通过。
- **E03 大文件分层拆解（2026-12-23 完成）**：
  - `sousou-admin/src/console.rs` 收敛为约 525 行的路由与共享 helper 入口，业务用例继续按 `console/*` 子模块拆分。
  - `sousou-bot/src/handlers.rs` 收敛为 91 行入口/导出层：主消息入口拆至 `handlers/message.rs`，运行时上下文/回复键盘拆至 `handlers/runtime.rs`，其余按 `ad_order` / `preview` / `membership` / `commands` / `flows` / `inline` / `orchestrator` 分模块；回归测试移至 `handlers/tests.rs`。
  - `sousou-admin/src/admin/admin.js` 收敛为 4 行入口，拆为 `admin/js/core.js`、`navigation.js`、`shell.js` 与 `admin/js/views/*.js`（dashboard / ads / finance / users / collection / rules / ranking / system / bot_menu / bots）；新增编译期白名单路由 `/admin/js/{*path}`，保持 CSP、Trusted Types、原路由与交互契约不变。
  - 验证：`cargo test --workspace` 全绿；全部前端 JS 通过 `node --check` 与 ESM link；Playwright + Edge 逐页加载 34 个后台 section、overview/collection 刷新及收录审核抽屉，无脚本错误（支付未启用时 `/api/payments/providers` 的 503 为预期业务状态）；`/api/health` ok。
- **C05 热词分类**：由首条结果决定改为本次展示结果的主体分类投票（同票取较小分类 ID），避免结果顺序变化导致分类漂移。
- **E05 部分**：清理 `admin.js` 中无 Rust 实现的 `keyword_collect / search_group / third_party_bot / sourceMode` 等孤儿文案；本轮文档同步执行结果。

### 5.2 部分完成（已落实现，仍需后续收口）

- **E05**：已清理孤儿文案并同步本次文档；后续每次交付仍需按清单核对。

### 5.3 尚未执行（下一轮必须继续）

- 暂无。E03 大文件分层拆解已于 2026-12-23 收口（见 §5.1）。

### 5.4 后续架构演进（不在原 28 项 GAP 内）

- **B08 真实远端 Leaf HTTP 检索（2026-12-23 完成）**：
  - 共享协议：`RemoteLeafCall` / `RemoteLeafReply` / `RemoteLeafPeer`（`sousou-core`）；`RecalledCandidate` 可序列化，供 HTTP 传输。
  - 配置：`SOUSOU_REMOTE_LEAVES`（`node_id=base_url` 路由表）与 `SOUSOU_LEAF_TOKEN`（回退 `ADMIN_API_TOKEN`）；`AppConfig::remote_leaves` / `leaf_api_token`。
  - 客户端：`HttpRemoteLeafClient` 按请求的 `node_id` 调用 `/api/index/leaf/retrieve`；未配置/非 2xx/解析失败返回错误，由搜索管线 fail-open。
  - 服务端：`sousou-admin::leaf::leaf_retrieve` 鉴权后调用 `SearchEngine::retrieve_local_leaf`（只查本地词法快照）；校验 limit / index_name / generation 落后冲突（409）。
  - 接线：`SearchEngine::initialize` 在配置了远端 leaf 时自动注入客户端；root 仍负责特征水合、过滤、评分、槽位、分页与副作用。
  - 验证：`crates/sousou-server/tests/remote_leaf.rs` 真实 HTTP leaf 端到端、token 401、generation 409；core 配置解析单测；全仓测试通过。契约见 `docs/remote-leaf.md`。

- **B09 真实远端 Lexical Indexer HTTP 写路径（2026-12-23 完成）**：
  - `LexicalIndex` 端口异步化（`#[async_trait]`），避免网络 indexer 阻塞异步运行时；`TantivyLexicalIndex` 保持本地同步实现并由 trait 层 async 包装。
  - `HttpRemoteLexicalIndex` 走 `/api/index/lexical/{upsert,remove,catalog,facets}`；支持 docs-only / projected 批量写、删除、目录读取、facet 代理；连接/非 2xx 上抛错误，写入由发布链路 fail-closed。
  - 后台 `indexer.rs` 使用内部节点 token 鉴权，写入/删除后调用 `SearchEngine::sync_shared_catalog_now()`，共享 catalog 与本地 Tantivy 保持一致。
  - `SOUSOU_REMOTE_INDEXER_URL` 配置后 `SearchEngine::initialize` 自动以 `HttpRemoteLexicalIndex` 作为 lexical port；`AppConfig` 增加 `remote_indexer_url`。
  - 验证：`crates/sousou-server/tests/remote_indexer.rs` 真实 HTTP 写入、catalog 同步、删除与 token 401；核心配置与 B02 端口契约随异步化通过；全仓测试通过。契约见 `docs/remote-indexer.md`。

- **B10 多节点闭环验证（2026-12-23 完成）**：
  - 新增 `crates/sousou-server/tests/multi_node_topology.rs`：两个真实 HTTP leaf 节点（node-a / node-b）、writer 经远端 indexer 写入、root 经 `SOUSOU_REMOTE_LEAVES` fan-out 两叶合并；覆盖同一 doc 并发重复写入幂等与跨 leaf 去重。
  - 内部 leaf / indexer 路由统一挂载 32 MiB body limit，避免批量远程索引请求被 axum 默认 2 MiB 限制截断。
  - 验证：`cargo test -p sousou-server --test multi_node_topology --test remote_leaf --test remote_indexer` 全通过；全仓测试通过。

- **B11 索引生命周期 / Retention Janitor（2026-12-23 完成）**：
  - 契约：`RetentionPolicy` / `IndexJanitorReport`；`LexicalIndex::run_janitor` 统一本地与远端 indexer 的清理入口。
  - 本地：`TantivyLexicalIndex` 执行 `purge_expired_deletions()` + `LocalIndexCatalog::prune_history(max)`；`SearchEngine::run_index_janitor` 执行后同步共享 catalog。
  - 远端：`HttpRemoteLexicalIndex` 调用 `/api/index/lexical/janitor`，indexer 执行并回写共享 catalog；scheduler 定期 worker 用 `INDEX_JANITOR_INTERVAL_SECS`（默认 300）与 `INDEX_CATALOG_HISTORY_LIMIT`（默认 20）配置。
  - 验证：catalog `prune_history_keeps_newest_and_persists`、Tantivy `janitor_purges_expired_deletes_and_prunes_history`、remote indexer janitor 端到端测试；全仓测试通过。契约见 `docs/index-lifecycle.md`。

- **B12 物理 IndexSplit / 分片词法索引（2026-12-23 完成）**：
  - `IndexSplit.shard_id` + `IndexCatalog.active_splits`；`ShardedLexicalIndex` 每 shard 独立 Tantivy 目录/catalog/split；`SOUSOU_LEXICAL_SHARDS` 默认 1（兼容单目录），1..=64。
  - 共享 catalog Memory/PG 展开 `active_splits`；`CandidateSource` / `CandidateSnapshot` 新增 `retrieve_split`，本地 SearchPlan 与远端 leaf 按 `split_id` 路由物理 shard；整源召回跨 shard 合并。
  - `ShardedLexicalIndex` 异步 `LexicalIndex` 实现 FNV-1a 分片写入、跨 shard 删除、catalog/facet/janitor 汇总；默认 1 分片行为不变。
  - 验证：`crates/sousou-index/tests/sharded_split.rs` 2 shard 发布、共享 catalog、split 级路由、跨 shard 删除、`SearchEngine::initialize` 配置接线；全仓测试通过。契约见 `docs/physical-splits.md`。

- **B13 搜索管线可插拔端口（2026-12-23 完成）**：
  - `FeatureHydrator`（默认委托现有 `FeatureProvider`）、`DiversityPolicy`（默认现有折叠 + debunch）与 `Rescorer` 链（默认空）注入 `HomeMixerPipeline`；默认行为与 golden 一致。
  - 验证：`pluggable_rescorer_diversity_and_feature_hydrator_keep_default_golden`（默认顺序、rescorer 重排、自定义折叠、自定义特征水合）；全仓测试通过。契约见 `docs/pipeline-ports.md`。
- **RI-01 入口链接归一化与多候选扇出（2026-12-23 完成）**：
  - `sousou-core::source` 统一解析 Telegram 公开用户名 / 邀请链接并读取 `DiscoveryRequest.entity_urls`；`DiscoveryLink` 与内存存储保留邀请 hash 大小写。
  - `sousou-bot` `/submit` 读取 `MessageEntity` `text_link` / `url`（含 caption），一消息多候选逐个走既有审核申请与采集入队流程，按规范目标去重，单条消息最多 10 个目标；修复群内 `/submit` 无参数提交当前群的分支。
  - `sousou-crawler` `SnowballTarget::parse_single` 与 `extract_snowball_targets` 的 Telegram 部分委托 core 解析；新增 snowball 统一解析与多候选 4 条独立任务/重复消息幂等测试。验证：`cargo check --workspace`、`cargo test --workspace` 全绿。详见 `docs/reference-inspiration-plan-2026-12-23.md` §RI-01。
- **RI-02 适配器健康与熔断契约（2026-12-23 完成）**：
  - 新增 `sousou-core::adapter_health` 状态模型/策略/转移纯函数与 `StorageRepository` 五个共享状态端口；`migrations/0058_adapter_health.sql` + Memory/PG 原子实现（PG 行锁，多节点冷却后单探针、租约接管、人工 reset）。
  - `SourceRegistry` / `FetchRegistry` 统一接入 `with_health` 门控与结果回写；`ThreeChannelCrawler` 注入环境策略；`run_discovery_cycle` 将 `AdapterUnavailable` 计入 `skipped`，不阻断其它适配器。
  - 后台新增适配器列表/人工恢复接口与 Dashboard 面板（审计 `adapter_health.reset`）；公开 `/api/metrics` 脱敏（不含原始错误、节点与探针归属，仅 `last_error_present`）。
  - 验证：core 状态机、storage 契约（Memory 实跑；PostgreSQL 条件双后端用例已就绪，需配置测试库环境变量运行）、crawler 隔离与 skipped、server 鉴权/恢复/审计/脱敏测试通过；`cargo check --workspace`、`cargo test --workspace` 全绿。契约见 `docs/adapter-health.md`。
- **RI-03 增量同步：缺口回填与变更缓冲（2026-12-23 完成）**：
  - `sousou-core::incremental_sync` 新增 `CrawlGap` / `CrawlSyncChange` 与缺口检测/合并/收窄/覆盖层纯函数；`CrawlCheckpoint` 扩展 `pending_gaps`（迁移 `0059_crawl_incremental_sync.sql`）。
  - WebMirror 新增 `crawl_backfill` + `FetchInput::PublicBackfill`；调度器刷新发现缺口后按 `CRAWLER_MAX_HISTORY_MESSAGES` 执行有界 `?before=` 回填，剩余缺口持久化到 checkpoint；全量阶段清空缺口，`F` 与群组策略不变。
  - 新增 `crawl_sync_changes` 变更缓冲（delete/edit、dedupe_key、applied_at）与存储端口；发布前覆盖批次、发布后按 id 回放；`source_deleted` 墓碑优先于编辑与旧回填，`RuleDocProcessor` 保持删除隐藏行不复活。
  - `upsert_crawl_checkpoint` / `finalize_publish` 接受 `TaskLease` 围栏，旧节点不能推进 checkpoint；Bot API 采集路径未改。当前实接 WebMirror；MTProto 实时 update 监听未新增，共享缓冲入口已就绪。契约见 `docs/incremental-sync.md`。
  - 验证：core、storage（Memory 实跑；PostgreSQL 条件双后端用例已就绪）、crawler（模拟缺口→回填→回填中删除→不复活）、WebMirror 本地 HTTP 回填测试与全仓 `cargo check --workspace` / `cargo test --workspace` 全绿。
- **RI-04 AnalyzerProfile 多语言分词适配器（2026-12-23 实验 profile 落地，默认未切换）**：
  - `AnalyzerProfileSpec` / `DocMapping::for_analyzer` 绑定 profile、tokenizer 与 mapping version（`jieba_v1`=5、`multilingual_v1`=6）；`SOUSOU_ANALYZER_PROFILE` 选择，非法值明确回退默认。
  - 新增 `sousou-index::analyzer`（`AnalyzerAdapter`、`JiebaV1Analyzer`、`MultilingualV1Analyzer`、`TantivyAnalyzer`）：默认逐 token 保持旧行为；实验 profile 使用纯 Rust NFKD/去变音符/Unicode 小写 + CJK bigram/unigram（未引入 ICU 原生依赖，偏移为归一化文本偏移）。
  - `TantivyLexicalIndex` / `ShardedLexicalIndex` 按 profile 注册 tokenizer、使用 profile mapping version 与独立派生目录；`SplitPruneFilter`/分片 catalog 读取当前 profile mapping version；默认配置路径与行为不变。
  - 固定回归集：9 文档 / 12 查询，`cargo run -p sousou-index --example analyzer_profile_bench`；实测 Recall@5 0.4615→1.0000、MRR 0.5000→0.9583（jieba→multilingual），token 179→208、索引 21179→22181 B（约）；测试 `analyzer_profile_contract` 回归断言。契约见 `docs/analyzer-profiles.md`。
  - 验证：core/index 定向测试与全仓 `cargo check --workspace` / `cargo test --workspace` 通过；默认 `jieba_v1`、video 基线、评分公式、结果卡未改。
  - 边界：实验 profile 使用独立空目录，切过去后的存量回填尚未接后台/CLI 自动入口（需调用 `SearchEngine::rebuild_lexical_from_storage()`）；原文精确偏移与大规模语料延迟尚未验证。
- **RI-05 主体级索引统计与对账（2026-12-23 完成）**：
  - `sousou-core::index_stats`：`PeerIndexStats` / `PeerDocumentStats` / `PeerIndexReconcile` / `IndexReconcileReport` / `build_index_reconcile_report`；只读、不替代 DB 事实源或 catalog。
  - `sousou-index::ports::IndexStatsPort` 由 `TantivyLexicalIndex`（倒排词典 + `Count` + `posted_at` fast field Top-1，仅每主体回读一条 stored payload）、`ShardedLexicalIndex`（分片合并）、`HttpRemoteLexicalIndex`（`/api/index/lexical/stats`）实现；`SearchEngine::peer_index_stats` / `reconcile_peer_index` 接入；`StorageRepository::peer_document_stats` Memory/PG 双后端（无迁移）。
  - `GET /api/admin/index/reconcile`（`peer_id`/`only_drift`/`limit`）+ Dashboard 按需对账面板；内部节点接口 `GET /api/index/lexical/stats`。判定：missing/extra/latest_mismatch/ok；计数漂移优先，最新时间按秒级比对。
  - 验证：core 单测、storage `index_stats`（Memory 必跑 + PG 条件）、index 契约（隐藏/缺失/重建/多余全链路 + 2,000 文档/20 主体约 8–9 ms 基线）、server admin HTTP 与真实远端 indexer 测试通过。契约见 `docs/index-stats.md`；不改变默认 profile、mapping version、video 基线、评分公式与结果卡。
- **RI-06 供需趋势指标与 TermGroup 词族（2026-12-23 完成）**：
  - `sousou-core::trend`：版本化 `TermGroup` / `TermGroupRegistry`（规范词、别名、翻译、转写、语言/文字、版本、来源）与 `TrendMetric` / `TrendReport` 契约；指标带分子、分母、样本量、时间窗、来源集合、公式版本，需求/供给分区。
  - 需求真实分母 = 同窗口 `search_logs` 非空归一化查询总数；供给真实分母 = 同窗口 `indexed_documents` 中 `status=indexed` 且排除 `channel/group` 卡片的文档与不同非零 `peer_id` 数；不使用 `max-min+1` 估算。
  - `StorageRepository::search_term_counts` / `content_term_counts` Memory/PG 双实现（无迁移）；`SearchEngine::trend_report` + `GET /api/admin/trends?window=&top=` + Dashboard「供需趋势（TermGroup）」按需面板；内置词族只读 v1，不自动注入查询、不替代热搜榜、不接入排序。
  - 验证：core 单测、storage `trends`（Memory 必跑 + PG 条件）、server admin HTTP 测试与全仓 `cargo check` / `cargo test`；契约见 `docs/trend-metrics.md`。
- **RI-07 短消息打分对照实验（2026-12-23 离线完成）**：
  - `sousou-algo::scoring_experiment`：`ScoringExperimentMode`（`current_bm25` / `short_message_const_idf` 开关，默认 BM25）、固定 7 文档/4 查询、`rank_const_idf`（手算 IDF + 字段 boost，不做 tf 饱和/长度归一化）、Recall@2/MRR/差异/名次移动报告。
  - `sousou-index::scoring_experiment_bench` + 示例：用真实 Tantivy 默认 BM25 + 字段 boost 检索同一固定语料，ConstScore+IDF 在同一候选集重排；固定样本 BM25 Recall@2 0.75 / MRR 0.8333，ConstScore+IDF 1.00 / 1.0000，2 条查询 top-2 不同（长文多词 vs 短文重复词）。
  - 验证：algo 单测、index 契约回归（重复运行一致、开关不改变对照基线）与全仓测试；默认 `ScoringPolicy`、BM25/boost、四榜、video 基线未改，未接入线上。契约见 `docs/scoring-experiment.md`。
- **RI-08 点击反馈口径与覆盖补齐（2026-12-23 完成，含 MiniApp 结果打开上报）**：
  - `sousou-core::traffic` 新增 `inline_chosen` / `miniapp_like` / `ad_click` 语义常量与 `summarize_traffic_funnel`：自然结果只聚合 `surface=search_results` 的 `served/impression`（直链 `click_observable=false`），广告曝光/点击独立成对，深链到达用 `bot_start + surface=deep_link` 观测，并输出 `surfaces` 逐面计数。
  - `sousou-bot` Inline 选中写 `inline_chosen`；`sousou-admin` 点赞写 `miniapp_like`、广告令牌跳转/打开写 `ad_click`；`sousou-storage` 广告点击快照只统计 `ad_click`；`sousou-core::user` 保留新语义的原有学习权重，不改评分公式。
  - 后台 `/api/admin/analytics` 与 Dashboard 按可观测口径展示；README / deploy / sub-bot 契约 / traffic 契约补 `/setinlinefeedback` 人工核对指引（系统 Bot 逐个核对，克隆 Bot 由所有者自行设置；Bot API 无法查询或自动开启）。
  - MiniApp 结果打开可选子项（2026-12-23 完成）：`TRAFFIC_EVENT_MINAPP_RESULT_OPEN` + `TrafficSurfaceMetrics.miniapp_result_opens`；`POST /api/search/result-open`（initData 鉴权、search task 归属校验、doc 存在性、`user+task+doc` 幂等、`surface=miniapp_result`）；`feed.js` 直开前 `fetch(keepalive:true)` 上报、失败静默不阻塞、不中转；analytics/Dashboard 独立指标；学习权重 0，不改 `doc.clicks`/画像/评分；契约见 `docs/traffic-conversion-contract.md`。
  - 验证：core funnel/user、bot 规则、server analytics/点赞/广告跳转及 `miniapp_result_open_is_exact_idempotent_and_not_click` 测试通过；`cargo check --workspace`、`cargo test --workspace` 全绿。
- **参考项目启发后续计划（2026-12-23 采纳，RI-01~RI-08 全部实施）**
  - 新增 `docs/reference-inspiration-plan-2026-12-23.md`，登记 RI-01~RI-08：入口链接归一化与多候选扇出、适配器健康与熔断契约、增量同步缺口回填与变更缓冲、AnalyzerProfile 多语言分词适配器、主体级索引统计与对账、趋势指标契约与 TermGroup 词族、短消息打分对照实验、点击反馈口径与覆盖补齐（先核对 Inline feedback、拆清 click/miniapp_like/impression 口径，普通 Bot 直链不改中转）。
  - 该计划**不在原 28 项 GAP 内**，不改变既有评分公式、`video` 基线、用户面交互契约与星索式直链结果卡；不重复 Sousou 已有的 `bot_jobs`/租约/发布锁/`QueryParser`/共享 catalog/快照游标；开工前补实际影响面与验收基线。
  - 明确不采纳：TG-Radar 单进程/动态插件热加载/照搬 `admin_jobs`；tg_searcher 的 Whoosh 语法、单机内存分页、逐条 commit；tg-keyword-trends 的原生搜索与 `max-min+1` 估算；Chinses-search-for-TG 的 SQLite `LIKE`/混表/存储频道转发/伪续传。

> 对照结论：**R0 全部收口；B01~B07、C01~C05、D01~D04、E01~E04 收口并通过全量测试**；E05 已清理孤儿文案并随每次交付核对。原 28 项偏差已全部收口；B08~B12 已落真实远端 searcher leaf、lexical indexer 写路径、多节点闭环、索引 janitor 与物理 sharded IndexSplit（见 §5.4）；D03 原始 Update 共享队列按评估暂缓；P1/P2 见总纲 §10。
