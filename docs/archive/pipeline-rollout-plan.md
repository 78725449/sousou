# 业务流水线落地策划（Wave A~D）

> 状态：✅ 已归档（2026-12-23）。Wave A~D 与 P0-0~P0-8 已全部收口；本文保留为 2026-12-22 的执行编排记录，文中「仍缺 / 待 / 🟡」均为当时时点状态，现状以 `docs/architecture-target.md`、`docs/architecture-gap-audit-2026-12-22.md` 与 `PROJECT_STATE.md` 为准。

> 2026-12-22 批准。本文是 `docs/architecture-target.md` 阶段 7（P0-0~P0-8）的**执行编排**：不新增架构，只回答“先从哪条业务线动手、每一波交付什么、怎么验收、依赖与回滚”。与总纲冲突时以总纲为准。 当前偏差清单与修复顺序以 `docs/architecture-gap-audit-2026-12-22.md` 为准。

## 1. 当前 8 条业务流水线（代码实况）

| # | 业务线 | 实际路径 | 现状断点 |
|---|---|---|---|
| L1 | 用户搜索（Bot 私聊/群内/Inline + MiniApp） | 入口身份/封禁 → 建 `search_tasks` → `SearchEngine::search`（QueryHydrator→Candidate→Feature→Filter→Score→Slot→SideEffect）→ 广告（top_ad / button_sponsor / ranked_ads）→ 归因 token → 渲染 → 点击/曝光事件 + 热词 | ✅ 请求级快照 + 版本化游标 + 删除宽限（B04，page 双轨已移除）；✅ 失败分类 + FailOpenPolicy + 备份管线；✅ 标注投影进索引；✅ E01 ProductSurface / ProductPipelineConfig 共享配置与阶段报告；✅ E02 SideEffectPort（Sync 超时 / Deferred 持久化队列）。仍缺：QueryCost/资源分池与 QualityFactor 生产启用、更深候选窗口调优、分面计数；查询仍为基础布尔词法（phrase/exclude/range 待 B06） |
| L2 | 收录审核（频道/群组） | 提交 → `admission_reviews` → 首屏探测 + rule_gate + 可选 AI 初筛 → 人工抽屉（通过/驳回）→ full 入队 → F 完成后通知 | 审核结论未落统一标注；人工修正不回写标注；规则/AI/人工无合并优先级契约 |
| L3 | 采集入库（主动/被动） | `crawl_submissions` 队列（shallow/full）→ 租约/续约/围栏 → FetchRegistry（WebMirror / MTProto / 文章 / Bot 增量）→ 别名/规模闸门 → 规则/AI → 发布口（入库 → 发布锁 → Tantivy commit/catalog 世代 → checkpoint+指标事务）→ 向量补齐 → 完成策略 → F → 通知 | ✅ B07：跨节点发布租约、checkpoint 与发布日志/指标原子事务、time-to-search、阶段转化与管理总览已落；✅ D01 抓取执行通道统一 FetchAdapter / FetchRegistry（WebMirror / MTProto 邀请 / 文章 / Bot 增量）；失败不推进 checkpoint，重试幂等。共享 catalog（B01）与限速共享（D03）已落；B08/B09/B12 已落真实 remote leaf/indexer 与物理 sharded split；仍缺对象存储、自动 stale-preparing 回收 |
| L4 | 内容索引与可见性 | 全量 `indexed_documents` + 单条/主体开关 + 读时 `document_marks/peer_marks` | 标记不落库不入索引；可见性判断散落各处、无统一原因码 |
| L5 | 四榜 | 600s `recompute_rankings`：peers + 统计 + 权重 → 四榜快照 → 展示 + 发现候选 | 评分公式本轮不动；缺主体画像（标注聚合）输入 |
| L6 | 发现页 | `recommendations_round`（榜单实体 + 热词补位）→ 共享 `ProductPipelineConfig` + `select_slots`（D4E3F2G1 + 画像 + 负反馈 + 已看）→ `ProductPipelineReport` → 换一批/不感兴趣；MiniApp 分类词个性化共用同一配置/报告 | E01 已统一配置/阶段报告/降级契约；仍只有 impression/click/not_interested，无 served 层；无疲劳/debunch/探索/固定位；无主题标注 |
| L7 | 通知/日报 | `bot_jobs(kind=notify)` + `notify_templates`；审核结果/封禁/提现/漂移/到期/每日 09:00 日报 | E04 资格链/退订/去重/频控/静默已落；疲劳与日报主题标注驱动待后续 |
| L8 | 运营/商业 | 广告订单/到期/结算、收益结算、系统/克隆 BOT、群管、举报、规则中心；main 多个 cron | 作为标注/可见性/事件的消费方旁路接入 |

关键事实：**Bot 与 MiniApp 共用同一个 `SearchEngine::search` 与搜索管线**——准入、快照、失败兜底、可见性做在管线内，两入口同时受益。

## 2. P0 与业务线落点

| P0 | 落点 | 当前业务收益 |
|---|---|---|
| P0-0 统一标注层 | L3 入库同步 + L2 抽屉 + L4 内容索引 + L1 过滤/分面 + L5 聚合 + L6 解释 | 审核抽屉看到同一套标注与证据；内容索引标记由标注派生；搜索可按标注筛；主体画像有原料 |
| P0-7 索引字段与查询能力 | L1 搜索、L4 内容索引 | 分面计数、时间范围、短语/排除、卡片高亮摘要 |
| P0-2 快照 + 游标 + 删除宽限期 | L1 翻页、L6 换一批/浏览 | 🟡 Node 0 本地已落（B04）：并发写入/删除期间翻页不重不漏；删除宽限期 > 游标 TTL；共享存储/远程 leaf 留 B03 |
| P0-3 准入控制 + 成本模型 | L1 搜索、L6 发现 | 高并发下内存有界、慢查询先限、P95 可控 |
| P0-4 失败分类 + FailOpen + 备份管线 | L1 搜索、L6 发现 | 主排失败回退基础关键词；发现回退热词/榜单 |
| P0-5 Visibility Policy Engine | L4/L1/L6/L2/举报 | 统一原因码；安全红线硬前置；散落 if 收口 |
| P0-6 served/impression/click + 疲劳/多样性/探索 | L1、L6、L7 | 连刷不扎堆；负反馈影响下一轮；服务→看见→点击漏斗 |
| P0-1 SplitMetadata + 共享 Catalog | L3 发布、L4 索引 | 时间/标签剪枝与多节点地基；先只写不改变搜索行为 |
| P0-8 time-to-search + 原子发布 + 发布锁 | L3、后台指标 | 🟡 Node 0 已落（B07）：采集到可搜耗时/阶段计数可查，发布锁 + checkpoint 事务 + 失败重试；B12 已落物理分片发布；跨节点对象存储仍后续 |

## 3. 四个波次（执行顺序）

### Wave A — 标注横切线（P0-0 + P0-7 最小集）｜🟡 首批已落地，剩余缺口见 GAP-A01~A07
- 范围：Annotation 契约 + Taxonomy v1 注册表 + 五类 Annotator（迁入 marks/ValueGate/keywords/simhash/video_vertical/AI 初筛/人工分类）+ 入库同步抽取 + 审核抽屉读标注与人工修正 + 内容索引标记改标注投影 + 5 个 key 进 DocMapping（posted_at/language/topic_l1/media_kind/risk_bits，连同已有 doc_kind/is_indexed）+ 最小查询（term filter、facet 计数）；结果卡不做摘要/Snippet（只显示来源名与采集标题，均为 t.me 直链）。
- 验收：同一内容在抽屉/内容索引/搜索卡同源一致；人工改一处三处同步；≥2 个搜索筛选项由索引字段驱动；旧 `marks.rs` 读时推导删除；版本重打可跑通。
- 风险控制：第一批只启用 15~20 个 key；高基数不进索引；回填+对账。

### Wave B — 搜索稳态（P0-1 前置 + P0-2 + P0-3 + P0-4）｜🟡 P0-2 本地（B04）与 P0-4 主链已落；P0-1 共享 Catalog、P0-3 资源预算待做
- 范围：P0-1 SplitMetadata/Catalog 前置；SearchPlan / SearchCoordinator / LeafSearcher 本地 fan-out；查询级快照 + 版本化游标（page→cursor，Bot/MiniApp 一次性改，不留双轨）+ 删除宽限期；按资源分池预算 + 简化 QueryCost + QualityFactor（先 shadow 观测再启用阈值）+ 查询向量 single-flight；失败分类 + FailOpenPolicy + 备份管线（搜索主链已落，发现页显式降级待补）。
- 验收：并发写入翻页无重漏；注入失败仍有结果；压测内存有界、P95 与错误分类可看。

### Wave C — 可见性统一 + 反馈数据面（P0-5 + P0-6）
- 范围：Visibility Policy Engine（surface × 标注 × gate_reason × viewer → Action + reason_codes；SafetySentinel 硬前置；先 shadow 对账再切主）；served / impression / click 三层；已看去重、疲劳、debunch、小比例随机探索、固定位；发现页指标漏斗。
- 验收：搜索/发现/内容索引同一原因码；发现页连刷不扎堆；负反馈改变下一轮；漏斗可见。

### Wave D — 索引发布可观测（P0-8），随后 P1｜🟡 B07 本地收口；物理 IndexSplit（B12）与共享 Catalog 已落；后续 P1 继续
- 范围：发布与 checkpoint 原子化 + 发布锁；arrival→searchable time-to-search 与阶段转化指标；管理面板可见（SplitMetadata / 共享 Catalog / 剪枝属于 Wave B 的 P0-1 前置）。
- 验收：DB 可列出并剪枝 split（对比无漏结果）；发布失败可重试不丢不重；面板显示各阶段耗时。
- 随后 P1：远程 searcher adapter、merge/compaction/janitor/retention、管线配置化 + FeatureMap + Gate/AB、Blender + 轻排重排、采集调度优化、关系图特征（通知资格链已由 E04 落地）。

## 4. 落地后的目标态流水线（主干）

- 搜索：入口（身份/封禁）→ 准入许可 + 成本估算 → 规范化 → 快照/游标解析 → 多源候选 → 特征（含标注投影）→ Visibility 决策 → 过滤/打分/槽位（配额 + Blender）→ 广告 → 结果投影（来源名 + 清洗截断标题，均直链 t.me）→ served + search_task；失败走备份管线。
- 审核→采集→索引：提交 → 首屏探测 → 规则 + AI（model 标注）→ 抽屉（读标注/证据，人工改 human 标注，通过/驳回）→ full 入队 → 采集（同步事实/红线标注 → 软门禁 → 批索引 → split 发布 + checkpoint 原子）→ 完成策略 → F → 通知 → time-to-search。
- 内容索引：全量文档 + 标注投影（Badge/筛选/统计）+ 单条开关 + 主体开关。
- 发现：候选（榜单实体 + 主题/热词 + 相似）→ 画像 + 负反馈 → Visibility + 已看/疲劳 → 槽位（D/E/F/G + debunch + 探索 + 固定位）→ served → 展示 → 反馈下一轮。

## 5. 边界与变更纪律

- 不改四榜公式、内容质量公式、搜索主评分；不接重模型；不上多节点优化器；不做全量 Taxonomy（只留接口位）。
- 游标是契约变更，一次改到位，不留双轨分页。
- Visibility 先 shadow 对账再切主；SafetySentinel 红线永不被策略覆盖。
- 每波带开关与回滚条件、独立验收指标；不“全部做完再验”。
