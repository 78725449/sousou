# 技术债清单（Tech Debt Register）

> 记录已知但暂缓的适配项；每条包含 ID、状态、影响、后续处理方向。

## TD-001 审核队列 BOT 能力 vs 榜单「收益功能」能力未统一

- **状态**：待适配（后期补齐）；当前「收益功能」列先复用 `submission_capabilities()` 并按 key 临时筛选 5 项（自荐/定时广告/置顶广告/互推/助力）
- **发现时间**：2026-12-16
- **位置**：收录管理 → 审核队列 BOT 列（`console.rs::submission_capabilities`）；榜单管理 → 四榜「BOT 列」与「收益功能列」（`crates/sousou-admin/src/admin/admin.js`）
- **现状**：
  - 审核队列 BOT 列下方挂的是机器人能力（当前 8 项：群内搜索、自荐、定时广告、欢迎语、入群验证、置顶广告、互推、助力），来源 `group_settings.capabilities` + `self_promo_enabled` + `timed_ads` + `welcome_config` + `captcha_enabled`。
  - 榜单管理的 BOT 列沿用同一能力展示，同时新增「收益功能」列，需要列出所有能为其带来收入的功能开启情况。
  - 两套语义（机器人能力 / 变现能力）目前没有统一的能力字典、字段映射和收益功能清单。
- **影响**：四榜「BOT」「收益功能」列无法可靠区分运营能力与变现能力；可能出现同一能力重复或遗漏。
- **处理方向**：
  1. 抽出统一能力字典（key / 名称 / 类别：机器人能力 / 变现能力 / 增长能力）。
  2. 明确「收益功能」清单（如自荐、互推、置顶广告、定时广告、助力、拉新推送等）与收益归因字段。
  3. 审核队列与四榜共用同一能力接口，不再各写一份列表。
- **关联契约**：`docs/ranking-board-contract.md`

## TD-002 `ranking_entries` 四榜新列数据字段/聚合查询（已缓解）

- **状态**：已适配（2026-12-16：`admin_list_ranking_entries` 实时 enrich；四榜算法重算已把 `score/title/meta` 固化进 `ranking_entries` 与 `ranking_snapshots`，BOT/人数/受益人/收益功能仍按 target 实时回查）
- **位置**：`ranking_entries`（`0021_ranking_entries.sql` / `RankingEntry`）；`admin_list_ranking_entries`、`public_rankings`
- **现状**：条目只有 `def_key / target / title / kind / sort / pinned / hidden / score / meta`。四榜新列需要的 BOT、人数、质量/活跃、受益人、收益功能、来源频道/群组、类型都需要按 `target` 回查 `tg_peers` / `group_settings` / `indexed_documents` 或写入快照。
- **影响**：四榜页面目前无法直接渲染新列表。
- **处理方向**：后台 `admin_list_ranking_entries` 已实时 enrich（peer、BOT 能力、人数、质量/活跃、受益人、收益功能、视频来源 peer）；后续如需高性能可改为批量查询或固化进 `ranking_snapshots`。

## TD-003 四榜算法/指标口径（已落地）

- **状态**：已落地（2026-12-16）
- **位置**：`crates/sousou-algo/src/rankings.rs`；`console.rs::recompute_rankings`；`sousou-server/src/main.rs` 600s 调度
- **现状**：四榜公式与硬门槛按 `docs/ranking-algorithms-design.md` 实现，权重/门槛读取 `ranking_weights`；重算同步 `ranking_entries`（人工条目优先）并写 `ranking_snapshots`；算法条目下架为软隐藏持久化，重算不复活。
- **剩余**：见 TD-005（群活跃 `daily_posts` 为 3 天文档数代理）与 TD-006（视频候选窗口 2000 条）。

## TD-005 群组榜「今日消息数」暂无真实群消息聚合源

- **状态**：待适配
- **位置**：`console.rs::recompute_rankings`（`daily_posts = peer_window_stats.posts / 3`）、`rankings.rs::evaluate_group`
- **现状**：群组榜活跃公式的 `M = clamp(daily_posts / members / 0.05)` 当前用最近 3 天 `indexed_documents` 的日均帖数代理，不是群内真实消息数；Bot 群管模块尚未落 `today_messages / today_active` 日表。
- **处理方向**：Bot 群管按日聚合去重活跃用户与消息数写入日表后，换成真实 `today_messages`；权重公式不变。

## TD-006 视频榜候选为最近 2000 条视频文档的有界窗口

- **状态**：待适配（可接受的有界实现）
- **位置**：`console.rs::recompute_rankings`（`VIDEO_CANDIDATE_WINDOW = 2000`）
- **现状**：通过 `list_documents_admin(&[DocKind::Video], 2000, 0)` 取最近入库的 2000 条视频评分；更早的视频若未进入窗口不会出现在算法榜（人工条目不受影响）。
- **处理方向**：后续需要时可加 SQL 聚合/预筛（按 views/forwards 排名取候选）再交给评分函数；保持纯函数评分不变。

## TD-007 新秀榜「首次收录时间」（已改为 E 档 tier_since，已关闭）

- **状态**：已解决（2026-12-17：新秀榜改由 `tg_peers.tier = E` 与 `tier_since` 起算 30 天，不再使用 `peer_first_indexed`）
- **位置**：`StorageRepository::peer_first_indexed`（`MIN(indexed_documents.indexed_at)`）
- **现状**：已通过审核但尚未产出文档的 peer 不进新秀榜；已有历史文档后被审核通过的 peer 以历史文档时间为准，不算新收录。
- **处理方向**：如需把「人工审核通过时间」也计入首次收录，可在 `submission_reviews` 审核通过时补写 `peers.first_indexed_at` 或在 `load_first_indexed` 中合并 `reviewed_at`。

## TD-004 榜单「受益人」的收益归属映射未完整实现

- **状态**：已解决（2026-12-17：新秀榜改由 `tg_peers.tier = E` 与 `tier_since` 起算 30 天，不再使用 `peer_first_indexed`）/待适配
- **位置**：`group_settings.owner_tg_uid`、提交收录人 `submitted_by`
- **现状**：频道主/群主字段存在（`owner_tg_uid`），但收益归属（如提交人、群主、互推受益人）在不同榜单类型下口径尚未最终确认；视频榜需通过来源频道/群组映射受益人。
- **处理方向**：确认受益人优先级（频道主/群主 > 提交人？）并在榜单 enrichment 中统一输出。
## TD-008 广告 A/B/C 全广告位权益矩阵与租期投放（挂起）

- **状态**：挂起（2026-12-17，用户决定先推进后续开发，恢复时再统一做）
- **已明确口径**：A/B/C 是**全广告类型通用商业租赁档位**（按时长租用，到期回收），不是关键词广告专属；关键词结果位 A=全站/约定页面随机1位、B=关键词+分类智能推荐随机2–3位、C=仅关键词4–10位 只是该广告位的权益示例。
- **待补全**：全部广告位清单（`top_keyword`、`button_sponsor`、`inline_top`、群内定时广告 `timed_ads`、群内置顶广告 `ad_top`、其他新增类型）及每个 `placement × tier(A/B/C)` 的投放面/位置/匹配范围/频控/轮播/租期/价格；统一数据字段（tier、租期起止）与 slot planner；租期租金 vs 租期内 CPM 计费方式。
- **现有实现差距**：`AdAuctionEngine::select_ads` 仅处理 `top_keyword`/`button_sponsor`，`inline_top` 未接入；无 tier/租期字段、无 1–10 位注入、无统一 slot 规则。

## TD-009 第三方搜索协议号执行器（关键词发送 / 翻页解析）尚未接入

- **状态**：待适配（2026-12-17 已打通调度骨架）
- **位置**：`crates/sousou-crawler/src/collection.rs::process_keyword_collect`
- **现状**：统一任务队列、渠道解析、G 档线索入库、Lease 领取与失败重试已实现；无真实 userbot 适配器时非 mock 任务失败并提示。离线测试通过 `payload.mock_results` 验证解析入库。
- **处理方向**：基于 `MtprotoAccountPool::acquire_executor_lease`（own_search 用 `executor_reserved`）实现：向自建搜索群 / 第三方 Bot 发关键词 → 等待回复 → 解析结果按钮 → 递归翻页到 `max_pages` → 产出 `KeywordHit`；监听外部搜索群仅解析用户关键词并入队 `group_listen`，不解析 Bot 回复。补充同关键词在途去重时对 `own_search` 的优先级提升（当前仅复用已有 queued/processing 任务，不抢占正在翻页的任务）。

## TD-010 G 档线索按来源关键词可检索的索引归因

- **状态**：待适配
- **位置**：`sousou-index/src/engine.rs::ingest_peer_clue`、搜索管线
- **现状**：G 档线索以 `peer:<id>` 卡片入统一索引，搜索命中依赖标题/简介文本；任务 payload 记录 `keyword` 仅用于采集列表归因，尚未作为可检索字段参与关键词匹配。真实第三方结果标题/简介通常含关键词，但不保证。
- **处理方向**：不建平行结果表；可在统一资源上维护 `clue_keywords` 或写入可检索的独立文档/字段（去重到 peer），确保按来源关键词命中 G 档并按 `search_tier_rank` 排在 D/E/F 之后。广告 + 已收录优先策略不变。
