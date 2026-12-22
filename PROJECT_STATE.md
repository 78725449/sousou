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

- **共识固化（2026-12-22 复盘后）**：总纲修订并锁定：① 抄的是每一步的解决方案（收录→初筛→全采→入库→标注→索引→搜索→展示→反馈），参考做法与原有做法作为同一模块基类下的适配器平级，流水线框架即长期架构；② 唯一主体 = 频道/群组（档案袋），内容 = 档案资料，没有外来内容对象；频道/群组链接走初筛（G→全采→F），内容链接归主体打标、规则门禁决定是否索引，已收录主体增量走同一链路；③ 结果卡星索式直链（来源名→频道/群组、清洗截断标题→采集到的内容链接；无正文/摘要/中转；广告仍追踪）；④ 用户面只走既有交互契约（Bot 分类按钮/MiniApp 类型切换），不加平行过滤字段/新界面；⑤ P0-2 提前纳入 SearchPlan/Root/Leaf 本地 fan-out（Node 0 本地，远程只换 adapter），P0-3 改为按资源分池预算 + QualityFactor 自适应降载，P0-7 去掉 Snippet；同步修正 traffic-conversion-contract / annotation-contract / pipeline-rollout-plan 的过期表述。待办：标注层减负、人工优先守卫、AI/人工 source 修正、人工改标注刷新索引投影。
- **收口（2026-12-22）**：撤掉 Wave A 收尾时加的 4 个平行过滤字段 `media_kinds` / `posted_from` / `posted_to` / `exclude_risk_bits` 及其 lexical/FilterPolicy/测试（它们没有被任何入口使用，且与既有「分类按钮 / MiniApp 类型切换 = facets.kind + branch + category」契约平行）。搜索的界面型能力一律沿用原契约；标注投影字段（DocMapping v3 的 5 个 fast 字段）保留，供既有 kind/category/branch 过滤与后续内部策略使用。
- **结果展示与链接回归（2026-12-22）**：撤掉先前提交的合成摘要 `snippet`（以及未提交的 rich_body 尝试）；Bot / MiniApp / Inline Query 结果统一为星索式直链：来源名（频道名/群组名，可点 → `t.me/<username>`）+ 标题（可点 → 采集到的内容 `t.me` 链接）；不再经 `/r/<token>` 或 `/api/traffic/open` 中转、不显示正文；移除搜索结果的结果级点击令牌（广告点击令牌保留）；MiniApp 点赞不再携带 doc `traffic_token`；新增渲染测试 `result_links_are_direct_tme_links_for_title_and_source`。
- **Wave B 第一项 · P0-4 失败分类 + FailOpenPolicy + 备份管线（2026-12-22）**：新增 `sousou-core::resilience`（SearchFailureKind / classify_search_error / fail_open_policy：客户端/安全/配置 fail-loud，超时/来源不可用/内部可 fail-open）；`SearchResponse` 新增 `degraded` / `degraded_reason`；`HomeMixerPipeline::execute` 主链路失败且策略允许时自动走 `execute_backup`（仅词法源、无画像/广告/副作用，沿用过滤/评分/槽位），返回降级标记；新增 core 单测与集成测试 `backup_search_pipeline_is_degraded_lexical_only`。
- **Wave A 第一批（2026-12-22）**：落盘 `docs/pipeline-rollout-plan.md` 与 `docs/annotation-contract.md`；`sousou-core` 新增 `annotation` 契约（Annotation / AnnotationValue / SubjectType / Source / Status / Taxonomy v1 注册表 / Annotator trait / 来源优先级）；`sousou-algo` 新增规则标注器（Facts / Safety / VideoQuality / Relation + `annotate_peer`），`marks.rs` 改为 Badge 投影（不再自行判定）；迁移 `0051_annotations.sql` + Memory/PG 的 `upsert_annotations` / `list_annotations`；`SearchEngine::store_document` 入库同步写规则标注。待做（Wave A 后半）：关键 key 进 DocMapping 并被过滤/分面使用、审核抽屉读标注/人工修正、版本重打命令。
- **2026-12-22 架构增补（P0 折入总纲）**：`docs/architecture-target.md` 新增 `1.2 精华借鉴方向（三项目机制级取舍 + 明确不抄）、`2.2 统一标注层（Annotation / Taxonomy / Annotator / SubjectProfiler；旧 `marks.rs` 读时推导退役为 Badge 投影；红线 > 人工 > 规则 > 模型）、`5 决策 12、`6 阶段 7 P0-0~P0-8 执行包、`7 影响面行、`10 缺口说明；P0-0 统一标注层为其余 P0 的共同前置，下一步先出 `docs/annotation-contract.md` 与实现。
- **参考项目精髓审计（三遍迭代，2026-12-22）**：新增 `docs/reference-essence-audit-2026-12-22.md`，对本地 `suoyin/tantivy`、`suoyin/quickwit`、`suoyin/the-algorithm` 三仓库逐项审计（第 1 遍 70 项机制清单 → 第 2 遍逐条对照现状 → 第 3 遍 P0/P1/P2 杠杆排序 + 明确不抄清单 + 15 维防漏检查表）；作为待确认的架构输入，不改变 `architecture-target.md` 总纲；确认后折入总纲并同步状态标记。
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
  - `HomeMixerPipeline` 拆分为 `SearchPipelineConfig` + `CandidateProvider`（多路并行召回、单路超时/错误 fail-open）+ `FeatureProvider`（批量特征水合、失败 fail-open）+ `FilterPolicy` + `ScoringPolicy` + `SlotPolicy` + `SideEffectSink`；
  - `execute` 对外契约不变，新增 `execute_with_metrics`（阶段耗时/候选数/过滤数/命中数）与 `tracing` 管线指标事件；
  - golden 回归：`pipeline_golden.rs` 锁定完整 / Safe-iOS 分页两种场景的命中顺序、分数、折叠计数、过滤计数与 breakdown；
  - 新增 candidate fail-open 单测；`HomeMixerPipeline::new` 默认配置与旧行为完全一致。

- **阶段 4 · 用户信号与画像服务（2026-12-21）**：
  - 新增 `sousou-core::user`：`UserPreference`（显式：城市/领域/内容类型/语言/日报订阅，归一化+可编辑+可清空）、`UserSignal`（统一投影）、`UserBehaviorProfile`（行为推断：分类/关键词/主体亲和 + 时间衰减 + adult_affinity，读时聚合）、`UserSession`（换一批轮次 + 已看 keys）、`UserSeenState`（已看文档/主体/关键词）；
  - 行为推断只读 `search_tasks` + `traffic_events`（统一事件流），不新建平行事件库/画像库；显式偏好独立表 `user_preferences`、会话游标 `user_sessions`（迁移 0050，memory + PostgreSQL）；
  - MiniApp 新增 `GET/PUT /api/webapp/preferences`、`GET /api/webapp/behavior`，全部要求 `initData` 验签（无/伪造 401，不信任页面自报 uid）；
  - 新增 core 单测（偏好归一化、衰减与分层、信号投影/已看同源）、storage 往返测试、HTTP 鉴权与偏好往返测试。

- **阶段 5 · 发现页推荐引擎（第一批，2026-12-21）**：
  - 新增 `sousou-core::discovery`：`EntityTier` / `DiscoverySurface` / `RecommendationCandidate` / `DiscoverySlotConfig`（D4E3F2G1，可配置）/ `DiscoveryUserProfile`（合并显式偏好与行为推断）/ `DiscoverySessionCursor` / `DiscoveryFatiguePolicy`；`score_candidate` / `select_slots`（分层配额 + 动态补位）/ `next_cursor`（换一批只降权已看，不纯 hash 重抽）/ `personalize_category_keywords`（关键词个性化，不套 D/E/F/G）/ `load_discovery_profile`；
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
  - 仍未实现（转入下一阶段/技术债）：远程 indexer/searcher 独立节点与物理 IndexSplit / 远程 leaf fan-out（当前为 Node 0 单目录逻辑世代 + 本地 catalog）；MiniApp 发现页曝光/点击回写尚未接入 UI。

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

## 下一步（已确认待做，按顺序）

0. **2026-12-21 里程碑（已锁定）**：以 `docs/architecture-target.md` 为唯一目标总纲（合并 Bot 管理员采集、克隆 BOT 后台管理等最终口径）；按该文档实施；先做阶段 0 契约冻结与影响面/验收基线，再按阶段 1→6。
1. ~~导航顺序调整~~（已完成）
2. ~~审核结果回推提交人~~（已完成）
3. ~~用户封禁接入拦截（TD-013）~~（已完成）
4. ~~内容软门禁改「入库+隐藏+标记」~~（已完成）
5. ~~内容全量入库 + 类型化标记适配器~~（已完成）
6. **待实施（按顺序）**：
   - ~~阶段 0：契约冻结、影响面地图、验收基线~~（已完成）；
   - ~~阶段 1：NodeRuntime/CollectorNode 租约接入、CrawlCheckpoint 双游标、频道/群组 CompletionPolicy、F 后置写入/通知~~（已完成 2026-12-21，待与阶段 2 一起跑完整回归）；
   - ~~阶段 2：Visibility/Risk/IndexPolicy 分层、DocMapping + fast field + 查询前过滤、IndexCatalog/Split 骨架~~（已完成 2026-12-21）；
   - ~~阶段 3：SearchPipeline 组件化 + golden 回归~~（已完成 2026-12-21，行为逐条锁定一致）；
   - ~~阶段 4：UserSignal 统一投影、UserPreference、UserBehaviorProfile、Session/Impression/已看基础、Bot/MiniApp 身份校验~~（已完成 2026-12-21）；
   - ~~阶段 5：DiscoveryEngine + Bot 实体推荐 + 换一批 + MiniApp 分类关键词个性化 + 日报 Consumer + 后台系统BOT/克隆BOT 分页与每日增长抽屉~~（已完成 2026-12-21）；
   - ~~阶段 6：曝光/点击/不感兴趣回写、发现页指标面板、采集租约围栏与双节点接管验证~~（部分完成 2026-12-21：反馈闭环 / 指标面板 / 采集多节点围栏已完成；远程 indexer/searcher 与物理 split fan-out 未做）；
   - **阶段 7：P0 执行包（已折入总纲 `6，按顺序实施）**：P0-0 统一标注层（前置，先出《标注契约 v1》与实现）→ P0-1 SplitMetadata + Catalog → P0-2 查询快照/游标/删除宽限期 → P0-3 准入控制与成本模型 → P0-4 失败分类/FailOpenPolicy/备份管线 → P0-5 Visibility Policy Engine → P0-6 三层事件与疲劳/多样性/探索 → P0-7 索引字段与查询能力 → P0-8 采集→可搜可观测与原子发布；P1/P2 见 `docs/reference-essence-audit-2026-12-22.md`。
   - 仍挂起（需用户拍板）：风险预警算法插入点（TD-014）、子 Bot 渠道收益结算（TD-015）、`env` 主 Bot `bot_name` getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。
7. 其他挂起项：风险预警算法插入点（TD-014）、子 Bot 渠道收益结算（TD-015）、`env` 主 Bot `bot_name` getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。

1. ~~导航顺序调整~~（已完成：`用户列表 / 频道群组 / 收录审核 / 内容索引 / 处置风险 / 规则中心`）。
2. ~~审核结果回推提交人~~（已完成：通知层）。
3. ~~用户封禁接入拦截（TD-013）~~（已完成：Bot/MiniApp 入口统一闸门 + 通知）。
4. ~~内容软门禁改「入库+隐藏+标记」~~（已完成：GateReason + gate_reason）。
5. ~~内容全量入库 + 类型化标记适配器~~（已完成：2026-12-21；有害内容入库隐藏不丢弃，索引开关不锁死，评分算法保持现状）。
6. （待用户拍板）下一批功能候选：风险预警算法插入点（TD-014，挂起）、子 Bot 渠道收益结算（TD-015，挂起）、`env` 主 Bot `bot_name` 启动时 getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。

## 未决决策

- 内容级审核是否现在做（涉及 `indexed_documents` 增内容审核状态 / 或复用 `admission_reviews` 之外的新事实源；属结构改，需先给方案）。
- 榜单默认状态是否保持「全部状态」（当前已按用户确认改为默认全部）。

## 已知技术债 / 已知缺口（来自代码核查，2026-12-21）

- ~~审核通过/驳回没有回推提交人~~（已补：通知层）。
- ~~`user_bans` 只写不读~~（已补：Bot/MiniApp 入口统一闸门）。
- 风险预警 `risk_warning` 事件只有种子数据，无算法触发（TD-014）。
- 子 Bot 渠道收益/`total_queries` 未汇总、BOT 列表无渠道收益列（TD-015）。
- `tg_users` 只有用户下次与 Bot/MiniApp 交互才写入昵称；历史用户回退 UID。
- env 主 Bot 的 `bot_name` 为空（渠道昵称列回退 `@username`）。
- 评分体系暂保持现状：`content_quality` / 四榜使用既有算法；主体多维交叉评分待后续设计（用户 2026-12-21 明确本轮不动）。
- 子 Bot 渠道收益分成挂起（TD-015），后续再做。
- 已知架构缺口（按 `docs/architecture-target.md` 实施）：阶段 1~4 已补（双游标/CompletionPolicy/F 后置、Visibility/IndexPolicy、批索引+fast field+逻辑 split、Pipeline 组件化+golden、用户画像/会话）；阶段 5 已补（DiscoveryEngine/Bot 实体推荐+换一批/MiniApp 分类关键词个性化/日报/克隆 BOT 后台）；阶段 6 已补（曝光/点击/不感兴趣回写、发现页指标面板、采集租约围栏与双节点 HTTP 测试）。剩余：IndexSplit 仍为单目录逻辑世代（物理分片/远程 catalog/多 leaf fan-out 未做）；远程 indexer/searcher 独立节点未实现；`hot_keyword_meta.category_id` 由首条结果决定；`handle_message` 非群消息归档器、Bot 权限快照/频道增量未实现；MiniApp 发现页曝光/点击 UI 回写未接入。

## 验证入口

```bash
# Windows：先 vcvars64，再 CARGO_PROFILE_DEV_DEBUG=0
cargo check --workspace
cargo test --workspace
node --check crates/sousou-admin/src/admin/admin.js
cargo build -p sousou-server   # 前端 include_str! 嵌入，改 admin.js 必须重建并重启
```

本地服务：`PORT=18088 target/debug/sousou.exe`；健康检查 `GET /api/health`；后台接口需 `x-admin-token`。

## 最后更新

2026-12-21
