# 技术债清单（Tech Debt Register）

> 记录已知但暂缓的适配项；每条包含 ID、状态、影响、后续处理方向。

## TD-001 审核风控 BOT 能力 vs 榜单「收益功能」能力未统一

- **状态**：待适配（后期补齐）；当前「收益功能」列先复用 `submission_capabilities()` 并按 key 临时筛选 5 项（自荐/定时广告/置顶广告/互推/助力）
- **发现时间**：2026-12-16
- **位置**：运维管理 → 审核风控 BOT 能力（`console.rs::submission_capabilities`）；榜单管理 → 四榜「BOT 列」与「收益功能列」（`crates/sousou-admin/src/admin/admin.js`）
- **现状**：
  - 审核风控详情/操作中使用的机器人能力（当前 8 项：群内搜索、自荐、定时广告、欢迎语、入群验证、置顶广告、互推、助力），来源 `group_settings.capabilities` + `self_promo_enabled` + `timed_ads` + `welcome_config` + `captcha_enabled`。
  - 榜单管理的 BOT 列沿用同一能力展示，同时新增「收益功能」列，需要列出所有能为其带来收入的功能开启情况。
  - 两套语义（机器人能力 / 变现能力）目前没有统一的能力字典、字段映射和收益功能清单。
- **影响**：四榜「BOT」「收益功能」列无法可靠区分运营能力与变现能力；可能出现同一能力重复或遗漏。
- **处理方向**：
  1. 抽出统一能力字典（key / 名称 / 类别：机器人能力 / 变现能力 / 增长能力）。
  2. 明确「收益功能」清单（如自荐、互推、置顶广告、定时广告、助力、拉新推送等）与收益归因字段。
  3. 审核风控与四榜共用同一能力接口，不再各写一份列表。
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

## TD-009 第三方搜索协议号执行器（已接入，待真实账号联调）

- **状态**：实现已落地（2026-12-17），待真实 TG 协议号与目标搜索群/Bot 联调
- **位置**：`crates/sousou-crawler/src/collection.rs`、`mtproto_pool.rs`
- **已实现**：
  - `keyword_collect` 真实执行：executor 租约（支持渠道 `bound_account` 绑定）→ `resolve_username` → 发关键词 → 轮询机器人回复 → 解析 URL/WebView 按钮与文本 `t.me` 链接 → 解析回调按钮并通过 `messages.GetBotCallbackAnswer` 递归翻页到 `max_pages` → 去重落 G 档；超时/失败记录来源 `last_error` 并保留任务重试；FloodWait 回写账号状态。
  - `listener` 账号通过 `stream_updates` 监听已启用搜索群，仅提取非 bot 用户文本关键词入队 `group_listen`（60s 同词去重）。
  - 前台搜索（Bot `send_search` / MiniApp `explain_search` `record_search=true`）异步触发 `own_search` 高优先级任务（1000）；已有 queued 同词任务通过 `boost_collection_task` 提权，不抢占执行中任务；无渠道/无健康 executor 时自动不入队。
  - `collection_switches`（`federation_search_enabled` 默认开、`harvest_enabled` 默认关）后台可切换；打开顺路采集后为 G 档线索自动创建 `link_collect` 子任务。
- **剩余**：真实第三方机器人 UI/翻页按钮文案可能不同，需要真号联调后按 `parser_version` 细化解析；监听外部群时当前以群消息文本本身为关键词（必要时可加清洗规则）；运行中新增 `listener` 角色需重启会话才建立更新流。

## TD-010 G 档线索按来源关键词可检索的索引归因

- **状态**：待适配
- **位置**：`sousou-index/src/engine.rs::ingest_peer_clue`、搜索管线
- **现状**：G 档线索以 `peer:<id>` 卡片入统一索引，搜索命中依赖标题/简介文本；任务 payload 记录 `keyword` 仅用于采集列表归因，尚未作为可检索字段参与关键词匹配。真实第三方结果标题/简介通常含关键词，但不保证。
- **处理方向**：不建平行结果表；可在统一资源上维护 `clue_keywords` 或写入可检索的独立文档/字段（去重到 peer），确保按来源关键词命中 G 档并按 `search_tier_rank` 排在 D/E/F 之后。广告 + 已收录优先策略不变。

## TD-011 Bot 内联结果蓝字链接点击不可观测

- **状态**：已知边界（不做短链改造）
- **发现时间**：2026-12-17
- **位置**：`sousou-bot` 搜索结果渲染（原生 `<a href="https://t.me/...">`）；`search_tasks` / `search_task_events`
- **现状**：Bot 结果使用 Telegram 原生链接包装，用户点击外链不会回调我们的 Bot；`search_task_events` 只记录 callback 翻页/筛选与 MiniApp `open_result`。`/api/search/task-event` 负责 MiniApp 点击归因。
- **处理方向**：如未来必须统计 Bot 端外链点击，需引入自有跳转短链/中转页并评估成本；当前不做，避免为统计引入额外链路。

## TD-012 itboy 式完整群管能力尚未接入执行层

- **状态**：待适配（本次仅落 `bot_jobs` / `group_events` 骨架与搜索门禁）
- **发现时间**：2026-12-17
- **位置**：`crates/sousou-bot/src/group_modules.rs`、`group_settings`
- **现状**：已执行：屏蔽词删消息、欢迎文本+按钮、简易按钮入群提示、搜索门禁/限速/长度/去重、搜索消息延迟删除（`bot_jobs`）。未执行：完整入群验证状态机（私聊深链/超时/离群重入/人工接管）、搜索验证码 6 题型、欢迎模板变量与自动清理、广告链接白名单/关键词拦截/转发媒体拦截/刷屏、定时群发、关键词回复、频道 `channel_post` 自动收录与权限核验、定时/置顶广告与增长执行。
- **处理方向**：后续群管迭代直接复用 `bot_jobs` + `group_events` 租约/去重主干；`channel_post` 收录复用 `collection_tasks`（权限核验后入队），不新起平行机制。


## TD-013 用户封禁仅后台记录，尚未接入拦截执行

- **状态**：待适配
- **位置**：`user_bans`（迁移 0032）、`admin_set_user_ban`、用户列表「封禁」
- **现状**：后台可记录封禁原因与状态并在用户列表显示；Bot 搜索、MiniApp 入口、广告投放等链路尚未读取 `user_bans` 做拦截。
- **处理方向**：在统一鉴权/搜索入口读取有效封禁记录；复用同一状态，不另建黑名单副本。


## TD-014 风险预警事件自动触发尚未接入风险算法

- **状态**：待适配
- **位置**：`content_reports`（迁移 0033）、`create_moderation_event`、`docs/tech-debt.md`
- **现状**：处置风险已统一承载 `event_type = report | risk_warning`，并支持下架/警告/忽略三种处置；当前仅在演示种子中写入风险预警示例事件。风险分类占比/阈值达到预警条件时自动写入 `risk_warning` 事件的链路尚未实现。
- **处理方向**：在统一风险分类统计任务中调用 `create_moderation_event("risk_warning", None, target, reason, snapshot)`，复用同一处置风险队列与状态机，不新建平行事件表。

## TD-015 子 Bot 收益归属与查询统计未接结算

- **状态**：待适配
- **发现时间**：2026-12-18
- **位置**：`bot_instances.owner_tg_uid`、`search_logs.bot_username`、`search_tasks.bot_username`、`submission_reviews.source_bot_username`
- **现状**：子 Bot 实例、归属、加密 Token、动态拉起/停止、资料对齐与漂移暂停已落地；`search_tasks.bot_username` 与 `submission_reviews.source_bot_username` 已能按渠道区分，但 `search_logs.bot_username` 目前写入的是 profile mode（`full_access/safe_ios`，见 `sousou-algo/src/pipeline.rs`），且 `bot_instances.total_queries` 尚未汇总、子 Bot 带来的广告/推广收益也未按 `owner_tg_uid` 结算或分账。
- **处理方向**：先给统一搜索遥测补真实 `bot_username`（不改 video 排序输出），再以 `bot_instances.owner_tg_uid` 为来源归属，统一从 `search_tasks` / `search_logs` / 钱包账本聚合查询与收益；复用现有钱包账本幂等记账，不新建平行收益表；`revenue_enabled=false`（资料漂移）期间禁止产生可结算收益。

## TD-016 子 Bot 内打开 MiniApp 的平台级身份方案

- **状态**：已知边界（安全设计）
- **发现时间**：2026-12-18
- **位置**：`crates/sousou-admin/src/lib.rs::webapp_session`、`crates/sousou-bot/src/handlers.rs::launch_bot_runtime`
- **现状**：Telegram `initData` 由打开 MiniApp 的 Bot Token 签名。用户自建子 Bot 的 Token 由用户掌握，若用其验证平台 `/api/webapp/*`，绑定人可伪造任意用户身份访问钱包/订单；因此当前只信任平台自营 Bot Token，且子 Bot 不下发 MiniApp 菜单按钮，MiniApp「我的机器人」由主 Bot 提供。
- **处理方向**：如未来需要子 Bot 内使用 MiniApp，必须增加独立于 Bot Token 的平台账号绑定/会话签发机制（例如主 Bot 登录确认后签发短期会话），绝不可直接加入子 Bot Token 验签集合。
