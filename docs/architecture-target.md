# 目标架构与里程碑决策（2026-12-21 锁定）

> 定位：这是项目长期架构、业务目标与分阶段实施的**唯一总纲**。与旧文档、旧实现或旧注释冲突时，以本文及后续单点契约为准；实现层面坚持唯一实现，不保留平行兼容路径。
> 版本：2026-12-21 统一定稿（合并此前两次分散表述，后续增补只改本文及单点契约）。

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

## 1. 长期原则

1. **领域模型优先**：先固定事实、生命周期和不变量，再长 Pipeline 与 Adapter。
2. **框架 + 适配器**：采集源、索引、存储、展示面、通知都通过接口接入；只对存在真实变体的地方抽接口。
3. **唯一实现**：不新建平行事件流、画像库、通知层、推荐引擎或索引。
4. **数据面 / 检索面分离**：内容全部保留在 DB；是否进词法索引、向量索引、fast field 是独立策略。
5. **全量入库，不锁索引开关**：有害/低质内容保留行并打标，默认 hidden；管理员可手动开关，不因主体审批批量覆盖单条状态。
6. **安全不弱化**：`SafetySentinel`、涉未成年、违法红线、黑名单始终生效。
7. **多节点从第一天成立**：节点、租约、心跳、检查点、分片目录、共享会话都是领域对象。
8. **抄机制，不抄平台专属模型**：从 Tantivy / Quickwit 抄索引不变量与恢复机制；从 the-algorithm 抄产品编排、信号、反馈与游标机制；不照搬 follow graph、SimClusters/RealGraph、ML 特征权重或 Quickwit 集群部署。
9. **评分体系保持现状**：未单独立项前不改 `content_quality`、四榜公式和现有搜索主评分公式。
10. **影响面先行**：每次契约冻结与验收基线必须列出受影响模块/表/接口/UI/测试/文档；未列入影响面视为漏项。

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

ProductSurface（Search / BotDiscoveryEntity / CategoryKeyword / DailyDigest / AdminCloneBots）
  ├─ RecommendationCandidate
  ├─ SlotPolicy
  ├─ SessionCursor
  └─ Impression / Feedback

Node / TaskLease / IndexCatalog / IndexSplit / SearchPlan
```

关键不变量：

- 主体与内容分离；内容独立标记和指标，主体评级为资源权重；
- 内容全量入库；`IndexDocument` 可重建；
- `Visibility`（展示/搜索）、`Risk/Quality`（风险与质量）、`IndexPolicy`（stored/indexed/vector/fast）不混用；
- 主体总开关不覆盖单条内容开关；主体开启只恢复原本单条开启的内容；
- 频道与群组使用不同 F 完成策略；
- 用户显式偏好与行为推断分开存、合并用；显式优先，推断衰减；
- 产品展示面是配置，不是业务分支。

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

## 4. 分布式与多节点

### 4.1 采集

- 统一 `CrawlSource / CrawlTask / CrawlCheckpoint`；
- provider 任务持久化队列：`claim → lease → heartbeat → complete/retry`；
- 主 worker 也注册 `node_id`，通过统一租约接口领取任务，不依赖 `pop_crawl_task()` 的单机假设；
- 限速、冷却、账号池状态共享；
- 任务幂等，租约过期自动接管；
- `CrawlCheckpoint` 分开 `newest_cursor`（刷新）与 `oldest_cursor`（补历史）。

### 4.2 索引

- 索引写入产生不可变 `IndexSplit`，登记到 `IndexCatalog`（时间范围、kind、source、doc_mapping_version、uri、state）；
- 查询由 `SearchCoordinator` 读取 catalog，生成 `SearchPlan`，按字段/时间/kind 剪枝后分发给 leaf；
- 第一节点本地仓库 + 本地 Tantivy adapter；后续对象存储/远程 searcher 只替换 adapter；
- Tantivy 批提交、快照 reader、fast field、查询前过滤；不逐条 commit/reload。

### 4.3 服务与副作用

- Bot/MiniApp/日报入口无状态；
- Candidate Provider / Feature Service / Session Store / Impression Store 可本地或远程；
- 每个候选源有超时和 fail-open；副作用异步，不阻塞首屏；
- 双节点模拟测试必须覆盖：租约过期接管、并发 claim、并发写同一 doc、split 分发、查询 fan-out 合并、共享会话/已看。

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

## 6. 实施顺序

### 阶段 0：契约冻结与基线

- 固化本文与相关单点契约；
- 按第 7 节影响面地图逐个确认受影响文件/表/接口/测试/文档；
- 跑现有基线测试并记录结果。

### 阶段 1：分布式采集与完成策略

- NodeRuntime/CollectorNode 接入主 worker；
- CrawlCheckpoint 双游标；
- 频道/群组 CompletionPolicy；
- F 后置写入/通知；
- 双节点租约测试。

### 阶段 2：可见性/风险/索引策略 + 索引内核

- Visibility/Risk/IndexPolicy 分层；
- DocMapping + fast field；
- 批量 Tantivy 提交、快照读、查询前过滤；
- IndexCatalog/IndexSplit 骨架（本地 adapter）。

### 阶段 3：Pipeline 内核与搜索回归

- `HomeMixerPipeline` 抽为 `SearchPipelineConfig` 与组件；
- golden test 锁定行为一致；
- fail-open、副作用、指标。

### 阶段 4：用户信号与画像服务

- UserSignal 统一投影、UserPreference、UserBehaviorProfile；
- Session/Impression/已看基础；
- 身份校验（Bot uid / MiniApp initData）。

### 阶段 5：发现页、分类关键词、日报

- DiscoveryEngine + Providers + Scoring + SlotPolicy + SessionCursor；
- Bot 实体推荐 + 换一批；
- MiniApp 分类关键词个性化；
- 日报 Consumer 与通知层；
- 用户兴趣补充入口；
- 后台 `系统BOT / 克隆BOT` 分页、用户列表 `频道/群组/bot` 三链接、每日增长抽屉。

### 阶段 6：反馈闭环与多节点验证

- 曝光/点击/不感兴趣回写；
- 探索/评测/指标面板；
- 真实第二节点接管 crawler/indexer/searcher；
- 后续再评估更强推荐表示/模型。

## 7. 影响面地图（契约冻结和验收基线必须同步）

| 契约/改造 | 主要受影响代码/数据 | 影响类型 | 验收关注 |
|---|---|---|---|
| Node/TaskLease/分布式采集 | `sousou-core/src/models.rs`、`traits.rs`、`sousou-storage/{memory,pg_redis}.rs`、`sousou-crawler/src/scheduler.rs`、`sousou-admin/src/console.rs`、迁移 | 数据模型、任务调度、接口 | 节点注册/心跳、租约接管、幂等、限速共享、双节点测试 |
| CrawlCheckpoint/CompletionPolicy/F | `web_mirror.rs`、`scheduler.rs`、`console.rs`、`admission_reviews`、`sousou-server/tests/curation.rs`、`docs/submission-review-flow.md` | 采集行为、审核状态、通知 | G→F 真能补历史；群组 F 不抓全量；F 仅在完成后写/通知；失败可恢复 |
| Visibility/Risk/IndexPolicy | `sousou-core/src/models.rs`、`sousou-index/{gate,engine,lexical,vector}.rs`、`sousou-admin/src/console.rs`、storage、迁移、`admin.js` | 状态语义、索引开关、内容标记 | 主体开关不覆盖单条；全量入库保留；管理员可手动开关；前后端字段一致 |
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
2. `node --check crates/sousou-admin/src/admin/admin.js`；
3. `cargo build -p sousou-server`，必要时重启并检查 `/api/health`；
4. 搜索 golden/回归对比（重构 Pipeline/索引时必须逐条一致，除非有意变更）；
5. 双节点模拟：租约接管、幂等、并发写、fan-out 合并；
6. 数据迁移检查：旧数据可读、可回滚/可重建索引；
7. 文档同步：`AGENTS.md`、`PROJECT_STATE.md`、受影响 docs 与 UI 契约；
8. 影响面地图逐项勾选，未列出的模块若被改动必须补充原因。

## 9. 非目标 / 不做

- 不照搬 Twitter follow graph、SimClusters/RealGraph、145k 社区、重排 ML 模型与平台特征；
- 不照搬 Quickwit 多节点集群部署；第一节点使用本地 adapter 实现同一套契约；
- 不把 D4E3F2G1 套到关键词；不把地区作为全局默认权重；
- 不新建平行用户事件库/画像库/通知层/推荐引擎；
- 不去掉 SafetySentinel、不做物理删除危险内容的捷径；
- 不在没有数据和评测前引入重模型。

## 10. 当前已知缺口（实施前必须修）

- `last_crawled_msg_id` 仅一个最新游标，浅采后 full 阶段 `crawl_history` 不会继续翻历史；
- `crawl_history` 对 `AccountKind::Group` 直接返回，群组无历史内容路径；
- 人工通过立即写 F、通知并批量 `set_peer_documents_status(indexed)`，早于全量完成且可能覆盖单条 hidden；
- `TantivyLexicalIndex` 逐条 commit + reload，且检索后才过滤 hidden；
- `spawn_workers` 使用 `pop_crawl_task()`，未接入已有 `CollectorNode` 租约体系；
- `discover_more.rs` 忽略 uid，仅接热词；MiniApp `/api/discover/categories` 匿名且无个性化；
- `hot_keyword_meta.category_id` 由首条结果分类决定，分类关联过脆；
- `docs/discover-more-slot-contract.md` 的 MiniApp 口径已过时。
- `handle_message` 不是群消息归档器；独立 `channel_post` / 群增量采集分支未实现；Bot 权限只有布尔值，没有权限快照；
- 克隆 BOT 还没有独立 `克隆BOT` 子导航、用户列表三链接、每日增长接口与抽屉；Bot 实例尚未全部进入运维来源渠道选项。
