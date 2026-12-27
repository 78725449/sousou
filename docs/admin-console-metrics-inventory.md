# 管理后台统计能力总账（2026-12-27）

> 状态：盘点完成，**P1–P4 已落地**（见 §14 落地记录）。本文件是「管理后台所有统计展示 → 数据来源 → 是否真实 → 建议去向」的唯一总账。
> 盘点基线：`main` @ `9e6ad95`（2026-12-27 09:00 前后）。盘点范围：`crates/sousou-admin/src/admin/js/**`、`console/mod.rs` 及 `console/*.rs`、`sousou-core` 的指标结构体。
> 关系：导航实况见 `docs/admin-navigation.md`；统计口径不得与本文件 §7 冲突。

## 0. 一页结论

| 维度 | 数量 |
|---|---|
| 后台 section（`SECTIONS`） | 34 个（可见 30，隐藏 4） |
| `console_routes` 的 admin 接口 | 94 条 |
| 统计展示点 | 80+ 处（`tile()` 57 次 / `todoTile` 4 / `kpiRow` 3 组 / `jobTile` 8 项 ×2 页 / 图表 1 / 明细表 10+ / 侧栏角标 4） |
| 去重后的独立统计口径 | 约 60~70 个 |
| 有真实事件/数据支撑 | 约 80% |
| **写死 / 空壳 / 口径有错** | **8 处**（§6） |
| **后端算了但前端没展示** | **9 组**（§5.1 已逐项评估；3 组已否决，见 §13） |
| **后端有接口但前端无入口** | **16 条**（§5.2） |
| 统计类别 | **7 类 + 1 类非统计**（§2） |

**根因**：统计没有统一出口。同一个数可能在 `overview`、子接口、前端 `reduce` 三处各算一遍；`overview` 里 4 组字段后端返回了但前端从没读过。

**方向**：控制台 = 唯一「运营总览」；子页 = 各自的列表/详情/操作能力，不重复展示汇总指标。详见 §8 收敛方案。

---

## 1. 统计能力的后端来源

| 来源 | 产出 | 当前消费者 |
|---|---|---|
| `console/mod.rs::overview` | `metrics` + `finance` + `search_runtime` + `discovery_runtime` + `index_catalog` + `jobs` + `bots` | 控制中心、系统设置、财务概览 |
| `console/mod.rs::analytics` | 搜索 KPI、日趋势、热词、零结果词、按机器人、漏斗 8 项 | 控制中心 |
| `console/mod.rs::trends` / `index_reconcile` | 供需趋势、索引对账 | 控制中心（按需运行） |
| `console/peers.rs` | `summary`：total / channel / group / managed / pending | **前端未使用** |
| `console/discovery.rs` | 发现页曝光 / 点击 / 不感兴趣 + `runtime` | 发现页指标（`runtime` 未用） |
| `console/bots.rs` | BOT 活跃用户、最后活跃、7 天增长 | 系统BOT / 克隆BOT |
| `console/hot.rs` | 热搜词 + 分类 | 热搜榜单 |
| `console/menu.rs` | `bound_bots` / `affected_bots`、revisions、lint | 菜单编排（菜单 = 品牌） |
| `console/users.rs` | 每用户 channel/group/bot 计数、`search_count`、`roles`、余额 | 用户列表（部分未用） |
| `console/webapp.rs` | 搜索任务台账 | 任务队列 |
| `console/rankings.rs` | 重算摘要 | 排序调试（toast） |
| `console/moderation.rs` / `ads.rs` | 举报、广告订单 | 处置风险 / 广告订单 |
| `storage::{get_metrics, finance_summary, query_analytics, bot_active_user_counts}` | 底层聚合 | 上面所有 |
| `core::heartbeat` / `discovery_runtime_metrics` / `product_pipeline::runtime_metrics` | 心跳、发现运行时、搜索池 | 控制中心 / 系统设置 |
| `index::catalog_persist_stats` | catalog 持久化失败 | **前端未使用** |
| **前端自算** | 订单数/待支付/已支付/累计入账、提现「共 N 笔」 | 订单详情 / 提现管理 |

---

## 2. 分类体系（7 类 + 1 类非统计）

| 类 | 定义 | 代表项 |
|---|---|---|
| **A. 待办/积压** | 需要人去处理的数量 | 待审广告/提现/风险/频道、侧栏 4 角标 |
| **B. 流量与转化** | 用户行为漏斗 | 搜索 KPI、漏斗 8 项、日趋势、热词/零结果词、发现页 3 项 |
| **C. 内容与资产库存** | 现在有什么 | 收录主体、索引文档/视频、采集队列、协议号、投放中广告、用户/频道计数 |
| **D. 采集与发布流水** | 数据怎么流进来 | 到达/入库/隐藏/可搜、发布批次、TTFS、发布锁、采集终态、DocProcessor |
| **E. 系统健康与资源** | 系统撑不撑得住 | 8 心跳、适配器熔断、搜索池 5 项、索引对账 4 项、catalog / side_effect |
| **F. 资金与账务** | 钱 | 余额、充值、消耗、提现、订单 4 项、结算游标 |
| **G. 维度明细** | 按主体/用户/BOT 的细分 | 用户 6 列、BOT 活跃/增长、followers、explain、per-doc 指标 |
| **H. 非统计** | 配置/说明/占位 | 服务状态、权限矩阵、建议扩展、设计建议、配置边界 |

---

## 3. 全量总账（按页面）

**去向代码**：🏠 收敛到控制台（子页删） · 📄 留子页 · 🔗 控制台摘要 + 子页明细 · 🔧 修后保留 · 🗑 删除 · 🧩 待评估接线

### 3.1 控制中心 `#overview`（dashboard.js）

| 区块 | 统计项 | 口径 / 来源 | 真实性 | 去向 |
|---|---|---|---|---|
| 待处理 | 待审广告 | `finance.pending_ad_reviews`（只算 `pending_review`） | ⚠️ 漏 `dispatching`/`delivery_issue` | 🔧 🏠 |
| 待处理 | 待处理提现（+合计金额） | `finance.pending_withdrawals` / `pending_withdrawal_cents` | ✅ | 🏠 |
| 待处理 | 待处理风险 | `finance.open_reports` | ✅ | 🏠 |
| 待处理 | 待审频道 | `finance.pending_peer_reviews`（pending_review + pending_rating） | ✅（跳转缺筛选） | 🔧 🏠 |
| 搜索分析 | 搜索次数 / 搜索用户 / 平均耗时 / 零结果率 | `analytics` | ✅（日桶按 UTC 切） | 🔧 🏠 |
| 搜索漏斗 | 自然结果下发、首屏曝光、自然结果点击、Inline 选中、MiniApp 点赞、MiniApp 结果打开、广告点击（+曝光/CTR）、深链到达 | `analytics.funnel` | ✅（点击不可观测已标注） | 🏠 |
| 供需趋势 | 需求搜索总量、供给文档分母、供给发布主体、词族版本 + 表 | `/api/admin/trends` 按需 | ✅ | 🧩 默认折叠 |
| 资金 | 推广金余额、群主收益余额、累计充值、今日广告消耗 | `finance` | ✅（消耗文案时区写错） | 🔧 🏠 |
| 内容与流量 | 收录频道/群组、索引内容（+视频）、待采集任务、可用协议号、投放中广告 | `metrics` | ✅ | 🏠 |
| 采集与发布 | 到达文档、可搜索文档（+平均/P95）、发布批次（+失败/进行中）、最近发布（+世代/发布锁）、采集终态 3 项 | `metrics.ingest` / `metrics` | ✅ | 🏠 |
| 适配器健康 | 状态、连续失败、累计成功/失败、最近错误、更新时间 + 重置 | `metrics.adapter_health` | ✅ | 🔧 默认只列非 healthy |
| 最近发布记录 | 时间、节点、世代、可搜/入库、耗时、状态 | `ingest.recent_publishes` | ✅ | 📄（控制台折叠） |
| 搜索资源池 | 质量因子、向量嵌入池、远程 Leaf 池、过载观测、最近查询成本 | `search_runtime` | ✅ | 🏠 |
| 索引对账 | DB 已索引、词法索引可搜（+差值）、漂移主体、本次返回 + 表 | `/api/admin/index/reconcile` 按需 | ✅ | 🧩 默认折叠 |
| 后台任务 | 8 个心跳 tile | `jobs` | ⚠️ `collection` 无生产者 | 🔧 🏠 |
| 搜索分析详情 | 近 N 天搜索量堆叠柱图、零结果词表、热门词表、按机器人 | `analytics` | ✅（时间范围切换器埋在最底部） | 🔧 🏠 |
| 机器人 | 列表 | `overview.bots` | ✅ | 📄 |

### 3.2 系统设置 `#system-settings`（system.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 服务状态 | `/api/health` | ❌ **写死 `{status:"ok"}`** | 🔧 改真实健康检查，或 🗑 |
| 索引文档（+视频） | `metrics.total_documents` | ✅ 与控制中心重复 | 🏠（删此处） |
| 收录频道/群组 | `metrics.total_peers` | ✅ 重复 | 🏠（删此处） |
| 待采集任务 | `metrics.queued_crawl_tasks` | ✅ 重复 | 🏠（删此处） |
| 今日搜索 | `metrics.queries_today` | ⚠️ 两后端口径不一致 | 🔧 🏠（删此处） |
| 8 个后台任务心跳 | `jobs` | ⚠️ 与控制中心完全重复 | 🏠（删此处） |
| 权限矩阵 / 配置边界 / 建议扩展 / 设计建议 | 静态文案 | ❌ 非统计 | 🗑 或留作说明 |

> 系统设置本该是「配置/环境」页，不应承载运营指标。收敛后只留：品牌配置、通知模板、配置边界链接。

### 3.3 财务概览 `#finance-overview`（finance.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 推广金余额 / 群主收益余额 / 累计充值 / 今日广告消耗 | `overview.finance` | ✅ 与控制中心「资金」完全重复；`f.ad_spend_cents` 为死字段 | 🏠（删此处，留「资金入口 + 最近流水」） |
| 待打款提现 | `finance.pending_withdrawals` | ✅ | 🏠 |
| 最近流水表 | `/api/admin/transactions?limit=20` | ✅ 列表能力 | 📄 |

### 3.4 订单详情 `#payments`（finance.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 订单数 / 待支付 / 已支付 / 累计入账 | **前端对 `limit=500` 列表自算** | ⚠️ 超过 500 单失真，非后端聚合 | 🔧 改后端聚合，或 🏠 |
| 分页「第 x/y 页 · 共 N 条」 | 前端自算 | ⚠️ 同上 | 🔧 |

### 3.5 钱包与流水 `#wallets`（finance.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 用户详情 4 tile（推广金、群收益、累计充值、累计收益） | `/api/admin/wallets/{uid}` | ✅ 用户级详情 | 📄 |
| 余额排行表、最近流水表、提现记录表 | `/api/admin/wallets` 等 | ✅ | 📄 |

### 3.6 提现管理 `#withdrawals`（finance.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 「共 N 笔，合计 X」 | 前端对 `limit=200` 列表求和 | ⚠️ 非后端聚合 | 🔧 改后端或删 |

### 3.7 发现页指标 `#discovery-metrics`（bots.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 曝光 / 点击 / 不感兴趣 | `/api/admin/discovery/metrics` | ✅ | 🔗 控制台摘要 + 子页明细 |
| 不感兴趣 Top10 表 | 同上 | ✅ | 📄 |
| `runtime`（轮次/降级/失败/fallback） | 接口返回，**前端未用** | ✅ | 🧩 控制台「系统健康」 |

### 3.8 系统BOT `#sub-bots` / 克隆BOT `#cloned-bots`（bots.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 每行活跃用户（近 7 天去重）、最后活跃 | `bot_active_user_counts` / `bot_last_activity_times` | ✅ | 📄 |
| 抽屉：近 7 天活跃用户 / 搜索任务 / 曝光 / 点击 | `/bot-instances/{u}/growth?days=7` | ✅ | 📄 |

### 3.9 用户列表 `#user-list`（users.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 频道/群组/bot 计数、广告数、推广金、群收益、累计收益、累计充值、总余额 | `console/users.rs` | ✅ | 📄 |
| `search_count`、`last_search_at`、`roles`（advertiser/group_owner/bot_cloner/searcher） | 接口返回，**前端未展示** | ✅ | 🧩 评估是否补列 |

### 3.10 频道群组 `#collection`（collection.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 每行：人数、已索引条数、评级（+doc_count） | `peers/manage` | ✅ | 📄 |
| `summary`：total / channel / group / managed / pending | 接口返回，**前端未用** | ✅ | 🏠 控制台「内容资产」+ 子页顶部 |
| `total`（筛选后总数） | 接口返回，**前端未用** | ✅ | 📄 |

### 3.11 内容索引 `#collection-items`（collection.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 每行：转发、表情、评论、浏览 | `collection-items` | ✅ | 📄 |
| 抽屉：入库/已索引/已隐藏、成员/在线/平均浏览、样本浏览 | 同上 | ✅ | 📄 |

### 3.12 收录审核 `#submission-queue`（collection.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| 抽屉：`index_counts`（total/indexed/hidden/by_reason）、`rule_review`、annotations | `/admission-reviews` | ✅ | 📄 |

### 3.13 菜单编排 `#bots`（bot_menu.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| `affected_bots`：发布后受影响 BOT（`bound_bots` + 其克隆 BOT） | `/api/admin/menus/{id}` / `POST .../publish` | ✅ | 📄 |

### 3.14 排序调试 `#ranking`（ranking.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| explain 结果：候选数、归一化查询、识别番号、iOS 屏蔽数、TGCred、成员数、折叠同源数 | `/api/search/explain` | ✅ 按需 | 📄 |
| 重算 TGCred / 重建向量 toast | `/api/tgcred/recompute` 等 | ✅ | 📄 |

### 3.15 侧栏角标（shell.js）

| 统计项 | 来源 | 真实性 | 去向 |
|---|---|---|---|
| `open_reports`、`pending_peer_reviews`、`pending_ad_reviews`、`pending_withdrawals` | `overview.finance` | ✅ 与控制中心待办重复 | 🔗 角标保留（导航提示），控制台为总览 |

### 3.16 无统计展示的页面

`hot-keywords`、`hot-categories`、`ranking-*`（4 榜）、`rule-center`、`ads-list`、`ad-slots`、`earning-rules`、`transactions`、`payment-channels`、`task-queue`、`permissions`、`audit`、`content`、`keywords`、`algorithm-weights`。这些是列表/配置/操作页，**不需要**再加汇总指标。

---

## 4. 重复矩阵

| 重复项 | 出现位置 |
|---|---|
| 4 个资金 tile | 控制中心「资金」 + 财务概览 |
| 3 个内容/采集 tile | 控制中心「内容与流量」 + 系统设置 |
| 8 个心跳 | 控制中心「后台任务」 + 系统设置「后台任务」 |
| 待处理计数 | 控制中心 todo + 侧栏角标 + 提现管理「共 N 笔」 + 财务概览 |
| 收录总数 | `metrics.total_peers` + `peers.summary.total`（后者未展示） |
| 搜索总量 | `analytics.total_queries` + `queries_today` + `hot_keywords` |
| 用户余额 | 用户列表 + 钱包页 |

---

## 5. 缺口清单

### 5.1 后端算了但前端没展示（9 组，已逐项评估）

| # | 字段 | 来源 | 数据性质 | 结论 |
|---|---|---|---|---|
| 1 | `discovery_runtime`（rounds / degraded / rankings_failures / hot_keyword_failures / fixed_fallbacks / last_reason） | `overview` | 进程内静态计数器（`LazyLock`），重启归零、多节点各算各的、无时间窗 | ❌ 不接（§13） |
| 2 | `index_catalog`（failures / last_error） | `overview` | 真实故障信号；下一次提交成功会清 `last_error` | ✅ 接（Zone 5 一行状态） |
| 3 | `metrics.side_effect`（queued / processing / done / failed / retried / last_error） | `overview` | `failed > 0` = 流量/热词事件在丢；`done` 是历史累计 | ⚠️ 只接 `failed` / `queued` |
| 4 | `metrics.ingest.processor`（DocProcessMetrics 11 项） | `overview` | 永久累计、无时间窗 | ❌ 不接（§13） |
| 5 | `search_runtime.queries_total` | `overview` | 进程内计数、重启归零；`degraded_queries` 已在「过载观测」展示 | ❌ 不接 |
| 6 | `peers/manage.summary`（5 项） | `peers/manage` | 真实聚合（total / channel / group / managed / pending） | ✅ 接（控制台「内容资产」） |
| 7 | `discovery/metrics.runtime` | `discovery/metrics` | 同 #1 | ❌ 不接 |
| 8 | `users.search_count` / `last_search_at` / `roles` | `/api/admin/users` | 真实数据，但缺决策场景 | ✅ `search_count` 已接（用户列表「搜索」列，P4）；`roles` 仍不展示 |
| 9 | `finance.js` 的 `f.ad_spend_cents` | 不存在 | 死字段 | 🗑 删除 |

### 5.2 后端有接口但前端无入口（16 条）

`seeds`、`index/facets`、`dimensions`、`facets`、`quick-filters`、`target-keywords`、`keyword-targets`、`discovery/harvest`、`bot-profile`、`ranking-entries`、`annotations/reannotate`、`collector/nodes`、`discovery/sources`、`discovery/links`、`discovery/run`、`peers/{id}/claim`。

> 其中「统计类」的只有 `index/facets`（索引分面计数）与 `collector/nodes`（采集节点状态）。其余是配置/动作接口，不是统计，不进控制台。

---

## 6. 写死 / 空壳 / 口径错误（8 处）

| # | 问题 | 位置 | 处理 |
|---|---|---|---|
| 1 | `/api/health` 永远返回 `{status:"ok"}` → 「服务状态」假绿 | `sousou-admin/src/lib.rs:959` | 接真实健康检查（DB/索引/心跳任一异常即非 ok）或删该 tile |
| 2 | `collection` 心跳无任何生产者 → 永远「尚未运行」标红 | `admin/js/core.js:608` + 全仓无 `heartbeat::ok("collection")` | 补生产者或删该条 |
| 3 | `queries_today`：PG 算「近 24h」，memory 算「进程启动至今」 | `pg/annotations.rs` / `memory/annotations.rs`（基线行号已随按域拆分失效） | 统一为北京时间自然日 |
| 4 | 「今日广告消耗」提示写 UTC，实际按北京日算 | `dashboard.js:206`、`finance.js:529` | 改文案 |
| 5 | 搜索分析 `daily` 按 UTC 日切，全站其他按北京日 | `pg/annotations.rs`、`memory/search_logs.rs`（基线行号已随按域拆分失效） | 统一北京日 |
| 6 | `pending_ad_reviews` 只算 `pending_review`，`dispatching` / `delivery_issue` 需人工处理但没进待办 | `finance_summary` | 加 `ad_orders_actionable` |
| 7 | 「待审频道」todo 跳转 `status=all`，没过滤 | `dashboard.js:197` | 改为 `status=pending_review`（或新增 pending 组合） |
| 8 | 订单详情 4 项是前端对 500 条自算 | `finance.js:420-427` | 后端聚合或删 |

---

## 7. 口径约定（本文件主张）

1. **「今日」= 北京时间自然日（UTC+8）**，与 `docs/earning-contract.md` 第 13 条一致。
2. **待办 = 需要人去处理的状态**，不只 `pending_review`；`dispatching` / `delivery_issue` 属待办。
3. **控制台只展示聚合与待办；子页只展示列表/详情/操作**，同一指标不在两处重复出现（侧栏角标除外，它是导航提示）。
4. **不做前端自算汇总**：所有汇总必须由后端接口返回（避免 `limit` 截断失真）。
5. **无法观测的指标必须标注**（如自然结果点击），不得用 0 冒充。

---

## 8. 收敛方案

| 动作 | 项目 | 去处 |
|---|---|---|
| **搬到控制台（唯一入口）** | 系统设置 5 tile + 8 心跳 | 删掉，系统设置只留「运行状态 → 控制台」链接 |
| | 财务概览 5 tile | 控制台已有，财务概览改「流水 + 入口」 |
| | 发现页 3 KPI | 控制台加摘要行，子页保留明细 |
| | `peers.summary` 5 项 | 控制台「内容资产」（子页只留列表 `total`） |
| **补展示（数据已有且达标）** | `index_catalog`（failures/last_error）、`side_effect.failed/queued`、`peers.summary` | 控制台「系统健康」/「内容资产」 |
| **不接（不达标，见 §13）** | `discovery_runtime`、`ingest.processor`、`search_runtime.queries_total` | 保留接口不渲染 |
| | 广告订单 dispatching / delivery_issue 计数 | 控制台待办（需后端补聚合，P2） |
| **待评估（不达标不接线）** | `users.roles`、collector/nodes、index/facets（`search_count` 与 `finance_daily` 已落地，见 §14） | 见 §9 / §11 |
| **留在子页（别搬）** | 钱包 4 tile、BOT 增长抽屉、per-doc 指标、explain、广告位/订单、结算游标、用户列表数值列、频道群组行内指标 | 子页详情 |
| **修/删** | health 假绿、collection 心跳、queries_today 口径、今日消耗文案、analytics 日桶、`ad_spend_cents` 死字段、待审频道链接、前端自算汇总 | — |

### 8.1 控制台最终分区（目标态）

```
Zone 0  顶部体检条（总状态灯 + 数据刷新时间）
Zone 1  待办收件箱（钱 / 内容 / 系统 三组，全 0 折叠）
Zone 2  今日核心指标（5–8 个，带环比 + sparkline）
Zone 3  趋势与漏斗（搜索量堆叠柱 + 分组漏斗 + 供给流水）
Zone 4  内容缺口与机会（零结果词 / 热门词 / 发现页摘要）
Zone 5  系统健康（默认折叠：心跳、适配器、搜索池、发布、索引对账、index_catalog 失败、side_effect 失败/排队）
```

### 8.2 子页去留

| 子页 | 保留什么 |
|---|---|
| 系统设置 | 品牌配置、通知模板、配置边界链接（删 5 tile + 8 心跳） |
| 财务概览 | 资金入口、最近流水（删 5 tile） |
| 发现页指标 | 3 KPI + Top10 表（控制台加摘要） |
| 频道群组 | 列表（`total` 只作分页/筛选提示；`summary` 归控制台「内容资产」） |
| 其他列表页 | 不变（它们本来就没有汇总指标） |

---

## 9. 待评估（是否真的需要）

| 项 | 评估问题 | 建议 | 结论（2026-12-27 落地后） |
|---|---|---|---|
| `users.search_count` / `roles` | 用户列表已有「近期搜索」列，`search_count` 是否够用？ | 先补「搜索次数」列，`roles` 暂不展示 | ✅ 已补「搜索」列（P4）；`roles` 仍不展示 |
| `collector/nodes` | 多节点部署才需要 | 单机阶段不做，接口保留 | ⏸ 不做（接口保留） |
| `index/facets` | 索引分面计数，运营是否需要看？ | 暂不做，控制台已有总量 | ⏸ 不做 |
| 供需趋势 / 索引对账 | 低频诊断 | 控制台默认折叠，或移「运维管理」子页 | ✅ 已折叠进控制台 Zone 5 |
| 财务日序列（近 7/30 天消耗/充值） | 当前后端无此数据 | 需要先补 `finance_daily` 接口，再决定是否上图 | ✅ 已由 `console_daily_stats` 覆盖，无需单独接口 |

---

## 10. 实施顺序（建议）

| 阶段 | 内容 | 是否动后端 |
|---|---|---|
| P1 | 信息架构重排：Zone 0–5、漏斗改条形、时间范围上移、修 UTC 文案、渲染已有未用指标、修 collection 心跳、待审频道链接 | 几乎纯前端 |
| P2 | 补关键数据：`overview` 增加 `todos` 聚合、`today/yesterday`（北京日）、`finance_daily`、DAU/新增、广告待处理计数；统一 `queries_today` 口径 | 小后端 |
| P3 | 增强：环比箭头 + sparkline、P95、自动刷新、告警阈值、数据新鲜度 | 前后端各一点 |

---

## 11. 收敛判定原则（回答「这些能力真的需要吗」）

一个统计项进入控制台，必须同时满足三条，否则不接线：

1. **有人会为它做决定**：数值变化会改变当天的运营动作（补采集、调规则、改价、处理待办）。
2. **数据真实且口径唯一**：有真实事件/表支撑，能说清「今日 = 北京时间自然日」，不靠前端 `limit` 自算。
3. **控制台是它唯一的聚合出口**：子页只保留列表/详情/操作，不再重复摆同一指标。

按这三条，`users.roles`、`collector/nodes`、`index/facets` 三项目前**不达标**（分别缺消费场景、缺多节点、缺决策价值），列在 §9 待评估，不接线。（`users.search_count` 与 `finance_daily` 已在 P4 / P2 落地，见 §14。）

---

## 12. 统计项归属一览（收敛后）

| 归属 | 统计项 |
|---|---|
| **控制台** | 待办（广告/提现/风险/频道/系统异常）、今日核心 KPI、搜索漏斗、趋势图、零结果词、热门词、发现页摘要、资金 4 项、内容资产（peers.summary + 文档/视频/队列/协议号/投放中广告）、采集与发布流水、搜索资源池、心跳、适配器、索引对账、`index_catalog` 失败、`side_effect.failed/queued` |
| **侧栏角标** | 4 个待处理计数（导航提示，允许与控制台重复） |
| **子页（只列表/详情/操作）** | 钱包 4 tile、BOT 活跃/增长、per-doc 指标、explain、广告位/订单、结算游标、用户数值列、频道群组行内指标、收录审核抽屉、菜单 followers |
| **删除** | 系统设置 5 tile + 8 心跳、财务概览 5 tile、`ad_spend_cents` 死字段、「建议扩展/设计建议」占位文案 |
| **不接（不达标）** | `discovery_runtime`、`ingest.processor`、`search_runtime.queries_total`（见 §13） |
| **待评估** | `users.search_count`/`roles`、`collector/nodes`、`index/facets`、`finance_daily`、供需趋势/索引对账是否移子页 |

---

## 13. 已否决的接线（「这些能力真的需要吗」逐项回答）

以下 5 项**后端有、前端没展示，但明确不接控制台**，理由如下：

| 项 | 为什么看起来有用 | 为什么否决 |
|---|---|---|
| `discovery_runtime` | 「发现页降级了几次」听着像健康信号 | 进程内静态计数器（`LazyLock<Mutex<…>>`）：**重启归零、多节点各算各的、无时间窗、无持久化**。数字会永远从 0 开始涨，看不出「现在」是否健康；已有可替代项：`traffic_events` 的发现页曝光/点击/不感兴趣（真持久）。 |
| `index_catalog`（failures/last_error） | 索引目录写失败是真问题 | ✅ 这一项**保留**（已列 §5.1 #2），只在 Zone 5 显示「失败 N 次 + 最近错误」一行，不做图表。 |
| `metrics.side_effect` | 队列积压 = 事件在丢 | 只接 `failed` / `queued` 两个数（`failed > 0` 才是信号）；`done` 是历史累计，不展示。 |
| `ingest.processor`（DocProcessMetrics） | 入库处理很细 | 12 个永久累计计数、无时间窗、无重置，看不出当天/近期趋势；运营不会为「累计处理了 12 万条」改动作。真要看入库质量，用已有「到达 → 入库 → 可搜」流水与 `ingest.recent_publishes`。 |
| `search_runtime.queries_total` | 总查询数 | 进程内计数、重启归零；`degraded_queries` 已经在「过载观测」tile 里展示；真实总量用 `analytics.total_queries`（持久化、有时间窗）。 |

**判定口径**：一个「后端算了没展示」的字段，只有同时满足 §11 三条才接线；否则保留接口、不渲染，并在本表登记理由。前端不因为「后端返回了」就顺手渲染——那正是这次要收敛掉的毛病。

---

## 14. 落地记录（P1–P4，2026-12-27）

### P1 — 信息架构重排（`fd9e3a9`）

- 控制中心重排为 Zone 0–5：体检条 → 待处理 → 今日核心指标 → 搜索分析 → 资金 / 内容资产 / 内容与流量 → 系统健康（默认折叠）。
- 漏斗改分组（自然结果 / 交互信号 / 广告 / 深链到达）。
- 系统设置删 5 tile + 8 心跳 + 「建议扩展」占位；财务概览删 5 tile（改一句指回控制中心的说明）。
- 时间范围（今日 / 7 天 / 30 天）上移到「搜索分析」标题右侧。
- 「今日广告消耗」提示文案由 UTC 改为北京时间自然日。

### P2 — 补关键数据（`f68ac8d`）

- 新 `ConsoleDailyStat` + `StorageRepository::console_daily_stats(days)`（memory / PG 双后端）：
  按**北京时间自然日**返回 `days` 个连续桶（缺失补零），字段 `searches / search_users / zero_results / avg_latency_ms / p95_latency_ms / ad_spend_cents / recharged_cents / new_users`。
- `FinanceSummary` 增 `pending_ad_dispatch` / `ad_delivery_issues`（`dispatching` / `delivery_issue` 两类广告订单，此前被 `pending_ad_reviews` 吞掉）。
- 控制中心「今日核心指标」8 个 tile + 环比 + 近 N 天 sparkline；待办收件箱按「钱 / 内容」分组。
- `queries_today` 两侧统一为北京时间自然日（memory 原来是「进程启动以来」、PG 是「近 24 小时」）。

### P3 — 增强（`ca1740e`）

- `ConsoleDailyStat.p95_latency_ms`（memory：排序取 `ceil(n*0.95)-1`；PG：`percentile_disc(0.95) WITHIN GROUP (ORDER BY latency_ms)`）。
- `/api/admin/overview?days=1|7|30`（非法值回落 7），时间范围贯通到日序列与标题。
- 告警阈值：零结果率 >30% warn / >50% alert；P95 >1500ms warn / >3000ms alert（`tile attention is-warn|is-alert`）。
- 自动刷新（0 / 30 / 60 秒，localStorage 记忆，不可见或离开控制中心即停）。

### P4 — 遗留收敛（`8246f34`）

- 控制台接 `peers/manage` 的 `summary` → 「内容资产」5 tile（收录总数 / 频道 / 群组 / 已接管 / 待索引），并删掉重复的「收录频道 / 群组」tile。
- 控制台接 `discovery/metrics` 的 3 个 KPI → 「发现页摘要（近 7 天）」+ 明细入口。
- 用户列表补「搜索」列（`search_count`，后端一直在返回）。
- 充值订单 4 个 tile 不再前端对 `limit=500` 自算：新 `PaymentOrdersSummary` + `payment_orders_summary()`，`/api/payments/orders` 响应增 `summary`（保留前端回退）。
- 提现页「共 N 笔，合计 X」改读 `overview.finance` 全量汇总（保留回退）。

### 自查修复（`81c757a`）

- `scheduleAuto()` 写回模块级 `autoSecs`：此前选 30s 后下一次 re-render 用初始值 0 把定时器顶掉。
- 「今日零结果率」环比改为**比率差**（pt），不再拿 `zero_results` 次数比 rate。

### 卫生（本轮）

- `peer_daily_stats` / `peer_window_stats`：memory 侧补 `search_logs` 的 `searches` 统计（此前只有 PG 有 → 双后端不一致）；两侧日桶由 UTC 改北京时间（`AT TIME ZONE 'Asia/Shanghai'` / `beijing_day()`）。
- `admin.css` 去重 `.tile.attention` 与 `a.tile.attention` 重复规则，并补 `a.tile.attention:hover` 保持告警色（`a.tile:hover` 优先级更高）。
- 契约测试：`payment_orders_summary_aggregates_all_orders`、`peer_stats_count_searches_on_both_backends`（双后端）。

### 仍未做（明确不达标，不接线）

`users.roles`、`collector/nodes`、`index/facets`、`discovery_runtime`、`ingest.processor`、`search_runtime.queries_total` —— 理由见 §9 / §11 / §13。`finance_daily` 已由 `console_daily_stats` 覆盖，不再需要单独接口。
