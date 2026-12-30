# 技术债清单（Tech Debt Register）

> 记录尚未关闭的适配项、挂起项与已知边界；已解决项归入文末「已关闭归档」。最后核对：2026-12-30。
>
> **§ 引用约定**：本文的 `§x.y` 一律指 `docs/code-quality-standard.md` 的章节（除非当场另点了文档名）。

## 状态总览

| 分类 | 条目 |
| --- | --- |
| 待适配 / 待开发 | TD-001、TD-004、TD-006、TD-012、TD-017、TD-018、TD-019 |
| 挂起 / 待外部条件 | TD-008、TD-009、TD-014、TD-015、TD-024 |
| 已知边界（不修） | TD-011、TD-016 |
| 已关闭归档 | TD-002、TD-003、TD-005、TD-007、TD-010、TD-013、TD-020、TD-021、TD-022、TD-023、TD-025、TD-026 |

## 一、待适配 / 待开发

## TD-001 收录审核 BOT 能力 vs 榜单「收益功能」能力未统一

- **状态**：待适配（后期补齐）；当前「收益功能」列先复用 `submission_capabilities()` 并按 key 临时筛选 5 项（自荐/定时广告/置顶广告/互推/助力）
- **发现时间**：2026-12-16
- **位置**：运维管理 → 收录审核 BOT 能力（`console/mod.rs::submission_capabilities`）；榜单管理 → 四榜「BOT 列」与「收益功能列」（`crates/sousou-admin/src/admin/js/`）
- **现状**：
  - 收录审核详情/操作中使用的机器人能力（当前 8 项：群内搜索、自荐、定时广告、欢迎语、入群验证、置顶广告、互推、助力），来源 `group_settings.capabilities` + `self_promo_enabled` + `timed_ads` + `welcome_config` + `captcha_enabled`。
  - 榜单管理的 BOT 列沿用同一能力展示，同时新增「收益功能」列，需要列出所有能为其带来收入的功能开启情况。
  - 两套语义（机器人能力 / 变现能力）目前没有统一的能力字典、字段映射和收益功能清单。
- **影响**：四榜「BOT」「收益功能」列无法可靠区分运营能力与变现能力；可能出现同一能力重复或遗漏。
- **处理方向**：
  1. 抽出统一能力字典（key / 名称 / 类别：机器人能力 / 变现能力 / 增长能力）。
  2. 明确「收益功能」清单（如自荐、互推、置顶广告、定时广告、助力、拉新推送等）与收益归因字段。
  3. 收录审核与四榜共用同一能力接口，不再各写一份列表。
- **关联契约**：`docs/ranking-board-contract.md`

## TD-004 榜单「受益人」的收益归属映射未完整实现

- **状态**：待适配（2026-12-23 核对：状态文字纠正；受益人归属优先级尚未最终确认）
- **位置**：`group_settings.owner_tg_uid`、提交收录人 `submitted_by`
- **现状**：频道主/群主字段存在（`owner_tg_uid`），但收益归属（如提交人、群主、互推受益人）在不同榜单类型下口径尚未最终确认；视频榜需通过来源频道/群组映射受益人。
- **处理方向**：确认受益人优先级（频道主/群主 > 提交人？）并在榜单 enrichment 中统一输出。

## TD-006 视频榜候选为最近 2000 条视频文档的有界窗口

- **状态**：待适配（可接受的有界实现）
- **位置**：`console/ranking_recompute.rs::recompute_rankings`（`VIDEO_CANDIDATE_WINDOW = 2000`）
- **现状**：通过 `list_documents_admin(&[DocKind::Video], 2000, 0)` 取最近入库的 2000 条视频评分；更早的视频若未进入窗口不会出现在算法榜（人工条目不受影响）。
- **处理方向**：后续需要时可加 SQL 聚合/预筛（按 views/forwards 排名取候选）再交给评分函数；保持纯函数评分不变。

## TD-012 itboy 式完整群管能力尚未接入执行层

- **状态**：待适配（本次仅落 `bot_jobs` / `group_events` 骨架与搜索门禁）
- **发现时间**：2026-12-17
- **位置**：`crates/sousou-bot/src/group_modules.rs`、`group_settings`
- **现状**：已执行：屏蔽词删消息、欢迎文本+按钮、简易按钮入群提示、搜索门禁/限速/长度/去重、搜索消息延迟删除（`bot_jobs`）、入群验证（`group_verify` single-use token：入群禁言 → 「我不是机器人」按钮 → `complete_group_verify` 原子消费令牌解禁并写 `verified`；支持 callback 与 `/start <verify_token>` 两种入口，2026-12-27 加）。未执行：搜索验证码 6 题型、欢迎模板变量与自动清理、广告链接白名单/关键词拦截/转发媒体拦截/刷屏、定时群发、关键词回复、频道 `channel_post` 自动收录与权限核验、定时/置顶广告与增长执行。
- **处理方向**：后续群管迭代直接复用 `bot_jobs` + `group_events` 租约/去重主干；`channel_post` 收录复用统一收录审核与 `CrawlTask`（权限核验后入队），不新起平行机制。

## TD-017 SOSO 剩余收益源与广告变现链路

- **状态**：部分完成（2026-12-19 统一广告系统已落地，其余待接）
- **发现时间**：2026-12-19
- **位置**：`docs/ads-contract.md`、`migrations/0041_ad_slots_orders.sql`、`crates/sousou-core/src/ads.rs`、`crates/sousou-storage/src/{pg,memory}/*.rs`、`crates/sousou-admin/src/{console/*.rs,admin/js/**}`、`referrals` 与钱包账本
- **已完成**：六类广告位目录 `ad_slots`（`keyword_rank / brand_cert / search_top_carousel / search_bottom_button / group_pinned_carousel / channel_ad`）+ 订单状态机 `ad_orders`（请求幂等、价格/规则快照、容量、审核、到期、驳回/幂等退款）；搜索类订单自动生成预付费 `ad_campaigns` 影子；外部群组/频道订单自动投递 + `delivery_issue` 人工接管；频道/群组广告按 `revenue_share_bps` 经统一收益引擎写 `channel_revenue`；后台「广告位 / 广告订单」与 Bot 营销中心下单向导；见 `docs/ads-contract.md`。
- **剩余**：邀请排行榜 / 下级列表 / 佣金账单 / 红利计划 UI；小程序提现页、提现手续费与自动出款；违规收益反冲（`earning_clawback` 已预留类型但无入口）；`Botgram 变现`；搜索顶部多卡轮播渲染（当前沿用单 `SponsoredSlot` 竞价胜者）；广告订单状态通知与子 Bot 渠道归属（订单尚无 `bot_username` 字段）。
- **处理方向**：邀请下游数据直接从 `referrals` + 账本衍生查询，不建平行结算表；违规回收只追加 `earning_clawback` 反冲流水；广告扩展继续扩充 `ad_slots`/`ad_orders` 字段，不新增平行表。

## TD-018 广告产品模型与 SOSO 实测标准层偏离

- **状态**：部分完成（关键词排名样版已落地；其余广告位待补证；禁止猜测式设计）
- **发现时间**：2026-12-19
- **位置**：`migrations/0041_ad_slots_orders.sql`、`crates/sousou-core/src/ads.rs`、`crates/sousou-bot/src/{handlers,pages}.rs`、`docs/ads-contract.md`、`docs/soso-ad-standard.md`、`docs/ads-standard-refactor-plan.md`
- **已观察事实**：当前 `ad_slots` 是通用槽位（价格/时长/容量/目标/分成），仅能支撑 v1 订单/支付/退款/到期与预付费影子。实测 SOSO 前台六类入口呈现明显不同：
  1. 关键词排名：有 `/key 关键词` 查价页；页面显示 1–10 名次月价、已售/到期提醒、24h 报价确认页；文案写智能推荐、前序空缺递补、组合词补位。
  2. 品牌认证：3/6/12 月价格与赠展示量；草稿含品牌词/标题/链接/简介/封面/两排按钮（`&&`、`#p/#g/#r`、自定义 Emoji、`##`）、预览与校验；“先提交审核，审核通过后再付款”拦截。
  3. 搜索结果顶部/底部：两页均有 6 档展示量套餐、购买/转移入口、广告草稿（标题/链接/暂停/投放诊断/总展现上限/启动/最近展现）；顶部有开始时间、底部无；**两页钱包是否共享/独立未验证**。
  4. 群组置顶消息轮播：页面文案为所有搜索群轮播、800U/月、每群每次30分钟、覆盖19266群/在投88个/页面预估次数；广告主不选目标群；草稿含文本/图片/按钮、待付款、预览强制广告披露。
  5. 频道广告：页面为官方审核频道目录（频道名/成员数/ID/链接/NFT链接），按频道展示置顶1/3/7/30天（100/200/700/2000U）与消息广告100U，购买前收集广告文本，附频道统计/“为Ta助力”入口。
- **明确偏离**：当前 0041/0042 仍缺少上述品牌富创意与先审后付、展示量套餐/草稿/诊断、群置顶全群轮播（反而让广告主选 `target_chat`）、频道官方目录/多价格档位（反而让广告主填任意 `target_chat`）。
- **已推进（2026-12-19）**：`0043_ad_keyword_rank.sql` 落地关键词排名样版：`/key 关键词` 查价、1–10 名次库存、后台可配置名次价格台架、24h 锁价待支付、统一订单确认页支付、到期提醒订阅/Bot 任务；`0044_keyword_traffic.sql` 落地统一流量事实（`search_logs.query_norm/search_task_id` 幂等、`ad_events`、`ad_orders.quote_snapshot`）与固定名次搜索投放（`SearchResponse.ranked_ads`、`/r/ad/{order_id}` 点击归因），并移除 `keyword_rank` 的 `ad_campaigns` 竞价影子。仍待实现：动态定价公式与未验证指标、支付时重报价；统一关键词广告匹配（精确/包含关系只参与排序，不另设组合词广告类型或命名分支）与前序空缺递补已落地；关联展现由 `query_norm <> keyword_norm` 的曝光统计；购买关键词自动参与智能推荐为已确认规则；支付后创意复用已落盘的 `ad_orders` 字段并补编辑入口；11–20 扩容为明确不采纳项。
- **未验证项（禁止推断）**：关键词各指标/保护价公式；品牌审核标准/续费是否重审；顶部/底部钱包是否共享、转移规则、扣减时点、轮播算法、展现上限关系、日志粒度；群置顶入池条件、调度公平性、次数是否承诺、实际发送账号、群主分成；频道目录来源/归属、支付后履约/取消置顶、分账；点击追踪/反作弊/退款 SLA；0041 是否已有真实数据。详见 `docs/ads-standard-refactor-plan.md` 第 4 节。
- **处理方向**：先补可观察证据（仅经用户明确授权的最小真实购买观察支付后流程；参考项目只能作为“候选假设”且需标注，不得当作 SOSO 事实）；证据补齐后再设计 0042，每个表/字段/默认值必须回指实测事实或明确的我方决策。在此之前不写迁移、不设默认值、不删 0041 数据；长期保留“唯一订单/账本、不建平行表”的架构约束。

## TD-019 关键词排名统一流量特征与动态定价尚未校准

- **状态**：底座已落地，模型待证据（2026-12-19：0044）
- **位置**：`crates/sousou-core/src/{keyword.rs,ads.rs,keyword_rank.rs}`、`crates/sousou-storage/src/{pg,memory}/*.rs`、`migrations/0044_keyword_traffic.sql`、`docs/ads-standard-refactor-plan.md` §4.1.2/§4.1.6
- **已完成**：统一 `normalize_keyword`；`search_logs` 按 `search_task_id` 幂等并增加 `query_norm`；`traffic_events` 统一记录自然结果/广告曝光与点击（0045 已取代 `ad_events`）；`KeywordTrafficSnapshot` 统一从 `search_logs / traffic_events / ad_orders / ad_inventory_reminders` 聚合；`quote_keyword_rank` 以统一入口产出 `quote_snapshot` 并固化到订单；`keyword_rank` 有效订单以固定名次直投到精确关键词首屏并写曝光；`/r/{token}` 统一记录点击后跳转（0045 已取代 `/r/ad/{order_id}`）。
- **仍待补证/实现**：
  - `keyword_rank` 仍使用后台 10 档 `rank_prices_cents` 台架；动态模型与支付时重报价（24h 只降不涨）待在样本校准后接入 `quote_keyword_rank`。报价窗口已固定为“当日之前完整 7 日”（不含当天），页面有 `pricing_week_*` 快照字段。
  - 只有一套关键词广告候选池/匹配算法：查询词与已购关键词的精确/包含关系只影响排序（精确 > 包含 > 更长匹配优先），不新增“组合词广告”类型、优先级分支或 surface 命名；`ad_events` 保存 `query_norm` 与匹配到的已购 `keyword_norm`，二者不同即计入关联展现；前序空缺由名次紧凑输出递补；购买关键词自动参与智能推荐为已确认规则；具体召回/排序权重页面未给出，未编造，流量入口待接入。
  - 11–20 扩容：SOSO 页面可见，但我方明确不采用该机制，固定 1–10 名，不作为待办。
  - 创意：已复用 `ad_orders.title/target_url/content` 落盘字段，并补上 `update_ad_order_creative` 与 Bot 订单页「编辑创意」入口；Bot 外链经 `/r/{token}` 只可按 `token_bound`（私聊）或 `unknown`（群聊/转发）记录，不能冒充真实点击者；MiniApp 经 `initData` 精确归因。
  - 其余 SOSO 指标（近7日定价有效量、预计月展现、需求保护价/低搜索量限价、分类潜力/购买热度）的公式待样本校准，未验证前不写死。
- **处理方向**：继续以 `docs/soso-ad-standard.md` 实测样本为主证据，先补样本再在唯一 `quote_keyword_rank` 函数内接入模型；不新建平行流量表/定价表/投放路径。

## 二、挂起 / 待外部条件

## TD-008 广告 A/B/C 全广告位权益矩阵与租期投放（挂起）

- **状态**：挂起（2026-12-17，用户决定先推进后续开发，恢复时再统一做）
- **已明确口径**：A/B/C 是**全广告类型通用商业租赁档位**（按时长租用，到期回收），不是关键词广告专属；关键词结果位 A=全站/约定页面随机1位、B=关键词+分类智能推荐随机2–3位、C=仅关键词4–10位 只是该广告位的权益示例。
- **待补全**：全部广告位清单（`top_keyword`、`button_sponsor`、`inline_top`、群内定时广告 `timed_ads`、群内置顶广告 `ad_top`、其他新增类型）及每个 `placement × tier(A/B/C)` 的投放面/位置/匹配范围/频控/轮播/租期/价格；统一数据字段（tier、租期起止）与 slot planner；租期租金 vs 租期内 CPM 计费方式。
- **现有实现差距**：`AdAuctionEngine::select_ads` 仅处理 `top_keyword`/`button_sponsor`，`inline_top` 未接入；无 tier/租期字段、无 1–10 位注入、无统一 slot 规则。

## TD-009 第三方搜索协议号执行器（已接入，待真实账号联调）

- **状态**：实现已落地（2026-12-17），待真实 TG 协议号与目标搜索群/Bot 联调
- **位置**：`crates/sousou-crawler/src/source_adapters/mtproto.rs`、`mtproto_pool/`
- **已实现**：
  - `keyword_collect` 真实执行：executor 租约（支持渠道 `bound_account` 绑定）→ `resolve_username` → 发关键词 → 轮询机器人回复 → 解析 URL/WebView 按钮与文本 `t.me` 链接 → 解析回调按钮并通过 `messages.GetBotCallbackAnswer` 递归翻页到 `max_pages` → 去重落 G 档；超时/失败记录来源 `last_error` 并保留任务重试；FloodWait 回写账号状态。
  - `listener` 账号通过 `stream_updates` 监听已启用搜索群，仅提取非 bot 用户文本关键词入队 `group_listen`（60s 同词去重）。
  - 前台搜索（Bot `send_search` / MiniApp `explain_search` `record_search=true`）异步触发 `own_search` 高优先级任务（1000）；已有 queued 同词任务通过 `boost_collection_task` 提权，不抢占执行中任务；无渠道/无健康 executor 时自动不入队。
  - 搜索时聚合与顺路采集已停用；第三方搜索只作采集适配器。
- **剩余**：真实第三方机器人 UI/翻页按钮文案可能不同，需要真号联调后按 `parser_version` 细化解析；监听外部群时当前以群消息文本本身为关键词（必要时可加清洗规则）；运行中新增 `listener` 角色需重启会话才建立更新流。

## TD-014 风险预警事件自动触发尚未接入风险算法

- **状态**：待适配
- **位置**：`content_reports`（迁移 0033）、`create_moderation_event`、`docs/tech-debt.md`
- **现状**：处置风险已统一承载 `event_type = report | risk_warning`，并支持下架/警告/忽略三种处置；当前仅在演示种子中写入风险预警示例事件。风险分类占比/阈值达到预警条件时自动写入 `risk_warning` 事件的链路尚未实现。
- **处理方向**：在统一风险分类统计任务中调用 `create_moderation_event("risk_warning", None, target, reason, snapshot)`，复用同一处置风险队列与状态机，不新建平行事件表。

## TD-015 子 Bot 渠道收益与查询统计未接结算

- **状态**：部分完成（2026-12-19：遥测与统一收益引擎已就绪；渠道分成未接）
- **发现时间**：2026-12-18
- **位置**：`bot_instances.owner_tg_uid`、`search_logs.bot_username`、`search_tasks.bot_username`、`submission_reviews.source_bot_username`
- **现状**：`search_logs.bot_username` 已改为真实 Bot 用户名（`SearchRequest.bot_username`，profile mode 仍写 `bot_profile` 列）；统一收益引擎（`credit_earning`、`channel_revenue` 类型、`revenue_enabled` 闸门与 `docs/earning-contract.md`）已落地。尚未实现：按 `bot_instances.owner_tg_uid` 将子 Bot 归因的广告实收/渠道收益结算到受益人、`bot_instances.total_queries` 汇总、BOT 列表「渠道收益」列。
- **处理方向**：广告扣费或日结事件带渠道 `bot_username` → 调用 `credit_earning(tx_kind=channel_revenue)`，闸门 `is_active && revenue_enabled`，系统级 BOT（owner 为空）留平台；`total_queries` 从 `search_tasks` 汇总；不新建平行收益表。

## TD-024 teloxide 依赖自维护 fork（Rust-TGBot-API，Bot API 10.x managed_bot）

- **状态**：挂起（等上游合并/发版；当前可编译、577 测试全过）
- **发现时间**：2026-12-28
- **位置**：`Cargo.toml` 的 `teloxide` 依赖、`Cargo.lock`
- **现状**：crates.io 最新 teloxide 0.17 / teloxide-core 0.13（2025-07-11）只到 Bot API 9.x，不认识 `managed_bot` 更新类型（Bot API 10.5 新增）。上游 PR `teloxide/teloxide#1470`（`lapismyt/teloxide:bot-api-10-0`）已实现 `UpdateKind::ManagedBot(ManagedBotUpdated)`、`AllowedUpdate::ManagedBot`、`Update::filter_managed_bot()`、`get_managed_bot_token`，但尚未合并；维护者另有一条 `tba-10.0` 分支也未覆盖 `managed_bot`。PR 还缺 `setMySettings` 的 payload（`managed_bots.rs` 用 teloxide 公开的 `Payload` + `JsonRequest` 扩展点自定义）。
- **2026-12-29 决定**：自建 fork 仓库 **`78725449/Rust-TGBot-API`**（public，MIT，保留原版权）= 上游 `master` + PR #1470 合并（冲突仅 CHANGELOG）；crate 名仍是 `teloxide` / `teloxide-core` / `teloxide-macros`，`Cargo.toml` 以 git rev 固定。同步上游方式：`git fetch upstream master && git merge upstream/master`。
- **处理方向**：上游合并发版后把 `Cargo.toml` 的 git rev 改回 `teloxide = "0.1x"`（并删掉自定义 `SetMySettings`，若上游已提供），`Cargo.lock` 随之回归 crates.io；在那之前用自维护 fork。
- **验证**：`cargo check/nextest/clippy` 全过（577 tests + 34 守卫 + clippy 0 错）。

## 三、已知边界（不修）

## TD-011 Bot 内联结果蓝字链接点击不可观测

- **状态**：已知边界（Bot 原帖不中转）；MiniApp 结果打开已单独上报
- **发现时间**：2026-12-17（2026-12-23 更新）
- **位置**：`sousou-bot` 搜索结果渲染（原生 `<a href="https://t.me/...">`）；`sousou-admin` `feed.js` / `/api/search/result-open`；`traffic_events`
- **现状**：Bot 结果使用 Telegram 原生链接包装，用户点击外链不会回调我们的 Bot，仍不可观测；统一事件写入 `traffic_events`（旧 `search_task_events` 已并入）。MiniApp 普通结果在直开前可上报 `miniapp_result_open`（独立语义，不代表 Telegram 到达）；自然结果仍 `click_observable=false`、不写 `click`。
- **处理方向**：不为 Bot 端外链引入短链/中转页；如未来必须统计 Bot 点击，再评估成本。MiniApp 打开事件仅作观测，不改评分/学习信号。

## TD-016 子 Bot 内打开 MiniApp 的平台级身份方案

- **状态**：已知边界（安全设计）
- **发现时间**：2026-12-18
- **位置**：`crates/sousou-admin/src/lib.rs::webapp_session`、`crates/sousou-bot/src/handlers/bot_launch.rs::launch_bot_runtime`
- **现状**：Telegram `initData` 由打开 MiniApp 的 Bot Token 签名。用户自建子 Bot 的 Token 由用户掌握，若用其验证平台 `/api/webapp/*`，绑定人可伪造任意用户身份访问钱包/订单；因此当前只信任平台自营 Bot Token，且子 Bot 不下发 MiniApp 菜单按钮，MiniApp「我的机器人」由主 Bot 提供。
- **处理方向**：如未来需要子 Bot 内使用 MiniApp，必须增加独立于 Bot Token 的平台账号绑定/会话签发机制（例如主 Bot 登录确认后签发短期会话），绝不可直接加入子 Bot Token 验签集合。

## 四、偶发测试（见 verification-norm §5.3）

## TD-025 两条 CI 偶发测试（crawl_queue / pipeline_golden）（已修：2026-12-30）

- **状态**：✅ 已修（2026-12-30）—— 两条都改了确定性根因，不是加容差/重跑
- **位置**：
  - `crates/sousou-storage/tests/storage_contract/crawl_queue.rs::crawled_channels_are_refreshed_but_dead_ends_are_not`（第 69 行 `requeue_stale_crawls(0, 10_000) >= 1`，postgres 后端）
  - `crates/sousou-server/tests/server_contract/pipeline_golden.rs::golden_search_pipeline_safe_ios_and_next_page`（第 156 行浮点比较）
- **证据（两次 CI 红）**：
  - run `52634383950`（commit `34162f9`）：storage job 该 crawl_queue 用例 FAILED（`[postgres]`；59 passed / 1 failed）。
  - run `52632723397`（commit `6215cc5`）：workspace job 该 pipeline_golden 用例 FAILED（66 passed / 1 failed）。
  - 本地跑 memory 后端 crawl_queue 用例 3/3 通过；`34162f9` 未改 `sousou-storage/tests/`（`git show --name-only` 无 crawl 文件）→ 判为**旧有偶发**，不是该提交改坏。
  - 前次记录（`docs/verification-norm.md` §5.2 例子）：`pipeline_golden` 浮点 `0.916509` vs `0.920115`；同文件 `../full_access_snapshot` 也在更早 CI 失败过。
- **可能原因**：
  - crawl_queue：`requeue_stale_crawls` 是**全局** `UPDATE crawl_submissions ... WHERE processed_at < NOW() - interval` 查询；storage_contract 的其它测试（`crawl_lease.rs`）也在同一 PG 库上并发跑 `requeue_stale_crawls(0, …)` → 抢先将测试刚 finish 的行 requeue 掉，令断言不满足。
  - pipeline_golden：浮点就近比较（无容差）。
- **已修（2026-12-30）**：
  - crawl_queue：在 `storage_contract.rs` 根模块加进程级 `CRAWL_QUEUE_LOCK: tokio::sync::Mutex<()>`，`crawl_queue::crawled_channels_are_refreshed_but_dead_ends_are_not` 与 `crawl_lease::refresh_requeue_resets_indexed_to_shallow_but_retries_failed_full_as_full` 各自 `lock().await` 串行（两测试都跑全局 `requeue_stale_crawls`，同库并发互抢行）。
  - pipeline_golden：真根因是 `sousou-index/src/vector.rs` 的 fallback 余弦排序 `scored.sort_by(|a,b| b.0.total_cmp(&a.0))` 没有 tie-break——`fallback_mem` 是 `DashMap`（遍历顺序不定），**文本完全相同的转载文档** `msg:-3101:1` 与 `msg:-3104:1` 向量分数相等 → `vector_rank` 4/5 互换 → `rrf_base` 差 15×(1/64−1/65)=0.0036058，正好等于 CI 的 `0.920115−0.916509`。已加 `.then_with(|| a.1.doc_id.cmp(&b.1.doc_id))` 确定 tie-break。
  - 验证：本地 `cargo test`/`nextest` 多次（fresh 进程）通过；**修前本地 12 次未复现**，按差值精确匹配判根因。
  - **2026-12-30 又红（第二次）**：run `52674058460`（commit `7080203`）的 `golden_search_pipeline_full_access_snapshot`：`0.896488` vs `0.900093`，**同一个差值 0.0036058**（一个 RRF 名次差）。
    → 上次只修了 vector 侧平局；这次平局在 **lexical** 侧：`msg:-3101:1` 与 `msg:-3104:1` 同文同分，Tantivy `TopDocs::order_by_score()` 对同分文档只按内部 doc 地址排（后台 merge 时机不同 → 名次漂）。
    → `sousou-index/src/lexical.rs::retrieve_split`（非 sharded）改为**取回后按 `(score desc, doc_id asc)` 重排**再赋 `lexical_rank`；sharded 路径（`sharded.rs:210`）本来就有 doc_id tie-break。
  - **2026-12-31 又红（第三条）**：run `52785584774`（commit `7eb45b9`）的 storage job：
    `incremental_sync::checkpoint_gaps_and_sync_change_buffer_roundtrip` 在 `[postgres]` 上
    `delete tombstone retained after apply` `left: 0 / right: 1`（storage 59 passed / 1 failed）。
    → 同文件 `purge_crawl_sync_changes_only_removes_expired_applied_rows` 调
    `purge_crawl_sync_changes(0)`（**全局** DELETE：`applied_at IS NOT NULL AND created_at < now()`），
    把 checkpoint 用例刚 `mark_applied` 的 delete 墓碑顺手删了。
    → 两个用例都套 `crate::CRAWL_QUEUE_LOCK`（同一把 crawl 表串行锁，TD-025 第一次修 crawl_queue 时加的）。



## 五、已关闭归档

## TD-021 能力插件三契约的差距（①声明 / ②窄端口 / ③单向装配）

- **状态**：✅ 主体完成（2026-12-30：① ② ③ ④ ⑤ 全部落地）；剩 ③b（域子 trait 收窄）为 ⏳ 可选、未做
- **位置**：`crates/sousou-bot/src/features/`、`crates/sousou-bot/src/context.rs`、`crates/sousou-bot/src/actions/`
- **背景**：`docs/code-quality-standard.md` §3.6 新增「能力插件三契约」。目标形态：能力 = 声明 + 窄端口 + 中性结果。

| 步骤 | 内容 | 状态 |
|---|---|---|
| ① 组合根 + 登记守卫 | 新建 `crate::compose`（`registry()`/`build_registry()`），`actions/` 不再调 `features::register_all`；守卫 `actions_never_reference_features` + `every_feature_module_is_registered_in_register_all` | ✅ 2026-12-27 |
| ② `Capability` 契约 | `CAPABILITIES: &[Capability { id, register, variables }]` 一张表驱动全部登记（`register_all` 与 `variables()` 都从它来）；删 3 个 dead `entrypoints()`；守卫 `every_feature_module_is_registered_in_register_all` 改为查表 | ✅ 2026-12-27 |
| ③ 窄端口 | `CapabilityContext::storage()` 新增为能力层唯一存储入口；features 里 `ctx.engine()` 从 64 → 2 处（只剩 `search()` / `build_peer_preview_for`）；守卫 `features_do_not_reach_through_engine`（白名单 2 文件，只减不增） | ✅ 2026-12-27 |
| ③b 域子 trait | `StorageRepository` 已拆成 21 个域子 trait（另一窗口 `traits/storage/*`）；trait upcasting 实测可用（rustc 1.100），后续可让 `ctx.storage()` 返回具体域 trait | ⏳ 可选 |
| ④ 中性结果 | `ActionOutcome` 重定形为中性变体（`Notice` / `NoticeThenPage` / `ReplaceText` / `DirectMessage`；删 `Toast` / `ToastThenPage` / `EditText` / `PrivateText` / `EditPromptText`）；投递在 `handlers/action_delivery.rs`；守卫 `features_do_not_produce_telegram_shaped_outcomes` | ✅ 2026-12-30 |
| ⑤ 会话字段抽象 | 2026-12-30 已删旧页面字段（`page_id` / `button_id` / `origin_page_id` / `origin_region_key` + `InteractionPayload` 的 3 个 origin 字段，零读取）。**同日修 flow 路径回归**：`PortCtx` 新增 `message_id` / `reply_to_message_id` / `reply_to_user_id` / `display_name` / `command_args`（纯值，非 TG 对象），`flow_runtime::MessageCtx` 从 `/xxx` 那条 `Message` 提取并逐次填进 `PortCtx` → `EnvArgs`；`command_args` 进 `ActionInput.values["command_args"]`（`/warn 123`、`/s 关键词` 恢复可用）；`/del` 等「回复某条消息」恢复可用。剩 `chat_id` / `in_private_chat` 仍是 session 列（群管定位群要用，保持现状） | ✅ 2026-12-30 |

- **关联**：`docs/code-quality-standard.md` §3.6（能力插件三契约）、`docs/backend-layering-contract.md` §4.7。

## TD-022 代码名里的版本号（v5_runtime / lexical_v5 / MenuDocV5 …）

- **状态**：✅ 已清 + 守卫已加（2026-12-30）
- **依据**：`docs/code-quality-standard.md` §5.4「版本号不许进代码名」——版本只在数据里
  （`schema_version` / 回调前缀 `v5p:` / `LEXICAL_MAPPING_VERSION`），代码名描述「是什么」。
- **已改**：`menu/v5_runtime.rs`→`menu/runtime.rs`、`menu/v5_vars.rs`→`menu/vars.rs`、
  `handle_v5_page`→`handle_menu_page`、`MenuDocV5` 别名→`MenuDoc`、`publish_v5`→`publish_menu_doc`、
  `DocMapping::lexical_v5()`→`lexical()`、`taxonomy_v1()`→`taxonomy()`、
  `tokenize_jieba_v1`/`tokenize_multilingual_v1`→`tokenize_jieba`/`tokenize_multilingual`；
  相关测试名/注释/doc 引用同步。
  2026-12-30 补清：`AnalyzerProfileSpec::jieba_v1()`/`multilingual_v1()`→`jieba()`/`multilingual()`、
  `JiebaV1Analyzer`/`MultilingualV1Analyzer`→`JiebaAnalyzer`/`MultilingualAnalyzer`、
  `ANALYZER_PROFILE_JIEBA_V1`/`ANALYZER_PROFILE_MULTILINGUAL_V1`→`ANALYZER_PROFILE_JIEBA`/`..._MULTILINGUAL`、
  `LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1`→`LEXICAL_MAPPING_VERSION_MULTILINGUAL`。
- **保留（协议/数据字面量）**：`v5p:` 回调前缀、`Uuid::new_v5`、`schema_version: 5`、
  fixture `manual-menu-v5.json`、`LEXICAL_MAPPING_VERSION = 5`、analyzer profile 名（`jieba_v1` 等，数据值）。
- **守卫**：`code_names_do_not_carry_version_suffix`（`core_contract/architecture_layers.rs`）——
  扫全仓 `.rs` 的文件名 + 声明名（`fn/struct/enum/trait/const/static/mod/type/macro_rules!`），
  禁 `_v<digits>` / `_V<digits>` / `v<digits>_…` / PascalCase `V<digits>`；**只查声明名**，
  字符串字面量（数据值）不受限。

## TD-026 变量模板链（`VariableDef` / `ActionBindingMode` / `body_template`）退役（已关闭：2026-12-30）

- **状态**：✅ 已清 + 守卫已加（2026-12-30）
- **背景**：「命令是主体」之后没有「结果区变量模板」——流程是代码声明的（`FlowDef`），
  页面/变量/模板这套「流程藏在数据里」的形状在 §11 步骤 6–10 已被 flow 引擎取代；
  但 `VariableDef` / `VariableTemplate` / `ActionBindingMode` / `OrchestrationCatalog.variables` /
  `features::variables()` / `editor_dynamic_vars` / `PageView.body_template` 还留着，
  无消费者（0 生产者）——是旧模型的化石。
- **已删**：
  - `sousou-core/src/action/variable.rs` 整个文件（`VariableDef` / `VariableField` /
    `VariableTemplate` / `VariableTemplateLayout` / `VariableTemplateTarget` / `VariableInputBinding`）；
  - `OrchestrationCatalog.variables` 字段 + `variable()` + 变量校验块（`variable_producer_*` 等 8 类）；
  - `ActionBindingMode` 枚举 + `ActionDef.binding_mode` 字段（4 变体全指向旧模型：MenuDoc 按钮 /
    变量模板 / 变量生产者）+ `producer_requires_data_output` 校验；53 个动作声明里的字段一并删；
  - `features/mod.rs` 的 `Capability.variables` / `variables()` / `entrypoints()`；
    7 个 feature 的 `variable_defs()` / `variables()`；`ads/variables.rs`、`earn/variables.rs`；
  - `sousou-bot/src/body_vars.rs`（bot 侧门面）；core `body_vars.rs` 的 `BodyVarKind` / `BodyVarSpec` /
    `config_vars` / `config_spec`（只留 `resolve_template` / `template_tokens` 给通知模板）；
  - `PageView.body_template` + `BodyTemplateMeta`；`MenuPreviewVar` + preview 的 `body_template` /
    `body_vars` 字段（admin JS 从未消费）。
- **守卫**：`core_contract::command_contract::no_variable_template_regression`（§6.1 第 17 条）。
- **测试数**：638 → 626（删 12 条变量相关测试：`VariableDef` 往返 / 变量投影 drift / 变量聚合 /
  变量声明登记 / hot+ranking 变量 pin / `producer_requires_data_output` / `editor_dynamic_vars` 等）；
  `core_contract` 40 → 39（删 2 条：`variable_pagination_defaults_to_false_and_roundtrips_true`、
  `producer_binding_requires_data_output`；加 1 条 `no_variable_template_regression`）。
- **备注**：`/adsorder` 原本靠变量模板按钮带 `slot_id`（见 9173c13），已改为 flow 第一步 `Ask(slot_id)`。

### TD-026 续（2026-12-30 同日）：旧形状清尾

同一次检查把「命令是主体」迁移留下的旧形状化石一并清了（全部 0 生产消费者）：

- **「命令入口表」旧形状**：`EntrypointSpec` / `EntryTarget` / `CommandKind` / `OrchestrationCatalog`
  （`action/catalog.rs` 整文件）/ `OrchestrationCatalog.entrypoints` / `features::catalog()` /
  `features::entrypoints()` / `core_contract/stage9_contract.rs`（唯一剩余的 entrypoint 测试）；
  `EntryScope` 保留（`flow::CommandSpec.scope` 与 `start_flow` 校验要用）。
- **`ButtonSpec` 的 page/button 时代字段**：`node_id` / `node_key` / `source_button_id` /
  `source_region_key` / `source_template_key` / `source_row_index` / `preview_action` / `preview_inputs`
  + `with_node_id` / `with_node_key` / `with_menu_source` / `with_preview_action` / `with_preview_inputs`
  （0 调用者、字段恒 `None`；`MenuPreviewButton` 的对应 8 个字段一起删）。
- **page/button 时代类型**：`PageId` / `ButtonId`（`ids.rs` 的 `string_id!` 两块）+ `is_valid_page_id` /
  `is_valid_button_id` + `lib.rs` 的 re-export（0 生产调用者，只剩测试）。
- **守卫**：以上全部并入 `no_page_concept_regression` 的禁词（`pub struct PageId` / `pub struct ButtonId` /
  `pub fn is_valid_page_id` / `pub fn is_valid_button_id` / `pub fn with_menu_source` / `pub fn with_node_id` /
  `pub fn with_node_key` / `pub struct EntrypointSpec` / `pub enum EntryTarget` / `pub enum CommandKind` /
  `pub struct OrchestrationCatalog`）。
- **测试数**：627 → 621（删 6 条：`stage9_contract` 的 entrypoint 测试 1 条、`runtime_catalog_validates_against_registered_actions` 1 条、
  `catalog.rs` 的 2 条、`ids.rs` 的 page/button 断言、`preview` 的字段断言）；`core_contract` 39 → 38。
- **文档**：`code-quality-standard.md` §3.6/§3.8/§10、`AGENTS.md` 迁移号（→0070/0071）、
  `docs/tech-debt.md` 总览表（TD-021/022 移入已关闭）、`alignment-checklist.md` B-01、
  `backend-layering-contract.md` 的 `menu-orchestration-v3.md` 裸路径、`PROJECT_STATE.md` 的变量口径 + 最后更新日期。

## TD-020 代码质量门禁在标准重写中失去落点（G-01..G-12 / 差距表）（已关闭：2026-12-28 全部有落点或判不做）

- **状态**：已关闭（2026-12-28：G-01~G-12 全部有落点或判不做；G-01/G-02 由 `core_contract` 守卫覆盖；G-03「端口方法覆盖」无机器守卫，归 §9 人工自检项——`code-quality-standard.md` §5.3 T5「一个方法至少一条契约测试 / 新增方法四处同改」）
- **位置**：`docs/code-quality-standard.md`（旧版 §6 门禁表 / §7 差距表已在该文重写为「后端架构标准」时被移除）
- **现状**：旧版标准曾登记 12 条门禁（G-01 crate 依赖 / G-02 bot 向上引用 / G-03 端口方法覆盖 / G-04 CI 扩面 /
  G-05 全量测试 / G-06 fmt / G-07 clippy / G-08 JS 语法 / G-09 文件体量 / G-10 函数体量 / G-11 端口域顺序 /
  G-12 工具链固定）与一张差距表。重写后的标准按「不记录现状与差距」原则删了这两节，但**其余项从未被别处接住**：
  - **2026-12-28 收口**：G-04 CI 扩面 ✅（`workspace` job）、G-05 全量测试 ✅、G-08 JS 语法 ✅（全量 21 个）、
    G-12 工具链固定 ✅（`rust-toolchain.toml` 1.100.1 + CI + Docker）；G-06/G-07（fmt/clippy）已宣告不做；
    G-11（端口域顺序）判不做（`docs/alignment-checklist.md` B-02）；G-09/G-10 体量阈值已删（§5.3 改纯概念判定）。
  - 2026-12-27 实测的状态：CI 只有 `payments` / `storage` / `frontend` 三个 job（6 个 crate 不在 CI 编译）、
    CI 只查 2/21 个 JS 文件、没有 `rust-toolchain.toml`、CI 不跑 clippy、仓库不是 rustfmt-clean。
  - 2026-12-28 对账：前两项已补（`.github/workflows/ci.yml` 新增 `workspace` job：`cargo check --workspace --all-targets`
    + `cargo test --workspace` + `core_contract` 34 条架构守卫）。**同日也已补**：`rust-toolchain.toml`（1.100.1）、
    JS 全量 `node --check`（21 个）；clippy 仅保留 §5.3 T4 单 lint 门禁（全量已宣告不做，见「已确认不需要/不建议」）。
  - 2026-12-28：G-09 文件体量守卫（`no_production_file_over_600_lines` + `KNOWN_OVERSIZE_FILES` 白名单 + `PURE_DECLARATION_FILES` 纯声明豁免）已随「标准去掉行数阈值」一并删除；§5.3 改为纯概念判定（拆分三问 T1–T6），不再有体量上限。
- **影响**：这些缺口从「有编号可追踪」变成「口头存在」——没有编号就没法在工单/提交里引用，也容易在下一轮
  优先度排序时被漏掉。
- **处理方向**：二选一。① 把仍然有效的项搬进本文（按 TD 编号）或 `docs/code-quality-standard.md` 之外的
  一份「门禁与差距」小节，保留编号可引用；② 明确宣告这几条**不做**（例如「本项目不做全量 rustfmt/clippy 门禁」），
  从标准里删掉对应措辞。**不要**让「标准里有要求、没人检查、也没有编号追踪」的状态继续。
- **仍待做（2026-12-28 对账）**：端口域顺序守卫（已判不做，见 `docs/alignment-checklist.md` B-02）。
  **2026-12-28 已补**：`rust-toolchain.toml` 固定 1.100.1 + `ci.yml` 3 处 `dtolnay/rust-toolchain@1.100.1`
  + `Dockerfile` `rust:1.100.1-trixie`；`frontend` job 全量 `node --check`（21 个 JS）。
  **已完成**（同日）：CI 扩面（`.github/workflows/ci.yml` 新增 `workspace` job，见 `0ed9a88`）、
  storage 按域拆（`pg/*.rs` / `memory/*.rs`）、algo `pipeline/` 按阶段拆（`7f2ed30`）、
  admin `lib.rs` 拆路由（`ad8ac89`，`routes/` 8 文件，`lib.rs` 227 行）。
- **已确认不需要/不建议**：全量 `cargo fmt`（基线非 clean，会污染 diff）、`cargo clippy -D warnings` 全量
  收敛（**例外的单条已入 CI**：§5.3 T4 的 `too_many_arguments` 一条 lint 已由 `workspace` job 卡住，
  2026-12-28 把 19 个裸写的超参函数都收成 struct 后清零；`#[allow(clippy::too_many_arguments)]`
  也从 24 处清到 0）。
- **2026-12-27 实测的「标准里尚无机器检查的条款」（从标准里搬过来，避免标准记现状）**：
  | 标准条款 | 闸门 | 现状快照（2026-12-27） |
  |---|---|---|
  | §5.3 行数/函数/参数/导出上限 | —（2026-12-28 已删）| 标准不再有数字阈值：§5.3 改为纯概念判定（拆分三问 + T1–T6）。原 600 行守卫与白名单已删。状态快照留在此处供对齐阶段参考：11 个文件 >600 生产行、53 个函数 >120 行、`#[allow(clippy::too_many_arguments)]` 24 处、`StorageRepository` 284 方法 |
  | §3.3 storage 按域拆 `pg/*.rs` + `memory/*.rs` | ❌ 无（目标态）| 已按域拆为 `pg/*.rs` + `memory/*.rs` |
  | §3.5 algo `pipeline/` 按阶段拆 | ❌ 无（目标态）| ✅ 2026-12-28 已拆（`7f2ed30`：`pipeline/` 8 文件）|
  | §3.7 admin `routes/` 拆出 | ❌ 无（目标态）| ✅ 2026-12-28 已拆（`ad8ac89`：`routes/` 8 文件，`lib.rs` 227 行）|
  | §4 跨 crate 只走 `pub use` | ❌ 无 | `pub mod`：core 43 / bot 24 / algo 15 / crawler 15 / index 15 / admin 4；跨 crate 深路径引用 12 处 |
  | §3.8 例外：`golden_video.rs` / 4 crate 无 `tests/` | — | 仍在（标准 §3.8 已按「既有豁免」登记）|
- **关联**：`docs/code-quality-standard.md` §5.3 / §10、`docs/architecture-target.md` §10；2026-12-28 标准删除体量数字阈值（见上方「已删」行）。

## TD-005 群组榜「今日消息数」暂无真实群消息聚合源（已关闭：2026-12-27 C-4 已适配）

- **状态**：✅ 已适配（2026-12-27，C-4）
- **位置**：`console/rankings.rs::today_group_message_counts`（榜单列表 + `recompute_rankings` 两处）、
  `StorageRepository::count_group_messages_since`
- **做法**：Bot 群管在 `handlers/message.rs` 已经按 `group_events(bot_username, chat_id, 'msg:<id>')`
  去重记录了每条群消息 → 现在按 `chat_id + created_at`（北京时间自然日）统计当日真实消息数，
  作为群组榜 `daily_posts`（`daily = clamp(M)` 的分子）代替原先「最近 3 天 `indexed_documents`
  日均帖数」的代理值。
- **回退**：只有接了 Bot 群管、能看见 `msg:*` 事件的群才有计数；缺键的群继续用旧的 3 天文档日均
  代理（不把「未接入」当成 0 条消息，排序不会突然掉底）。
- **配套**：迁移 0067 给 `group_events (chat_id, created_at)` 加索引（避免全表扫描）；
  存储契约测试 `contract_gaps::count_group_messages_since_counts_only_msg_events_after_cutoff`
  （memory + PG 同断言：只数 `msg:*`、无关 chat 不返回、未来 cutoff 为 0、空列表返回空）。
- **仍待后续（可选）**：`today_active`（去重活跃用户数）没有记；群内「活跃用户」仍用
  `peer.active_posters_ratio` 的采集值。权重公式未动。

## TD-002 `ranking_entries` 四榜新列数据字段/聚合查询（已缓解）

- **状态**：已适配（2026-12-16：`admin_list_ranking_entries` 实时 enrich；四榜算法重算已把 `score/title/meta` 固化进 `ranking_entries` 与 `ranking_snapshots`，BOT/人数/受益人/收益功能仍按 target 实时回查）
- **位置**：`ranking_entries`（`0021_ranking_entries.sql` / `RankingEntry`）；`admin_list_ranking_entries`、`public_rankings`
- **现状**：条目只有 `def_key / target / title / kind / sort / pinned / hidden / score / meta`。四榜新列需要的 BOT、人数、质量/活跃、受益人、收益功能、来源频道/群组、类型都需要按 `target` 回查 `tg_peers` / `group_settings` / `indexed_documents` 或写入快照。
- **影响**：四榜页面目前无法直接渲染新列表。
- **处理方向**：后台 `admin_list_ranking_entries` 已实时 enrich（peer、BOT 能力、人数、质量/活跃、受益人、收益功能、视频来源 peer）；后续如需高性能可改为批量查询或固化进 `ranking_snapshots`。

## TD-003 四榜算法/指标口径（已落地）

- **状态**：已落地（2026-12-16）
- **位置**：`crates/sousou-algo/src/rankings.rs`；`console/ranking_recompute.rs::recompute_rankings`；`sousou-server/src/main.rs` 600s 调度
- **现状**：四榜公式与硬门槛按 `docs/ranking-algorithms-design.md` 实现，权重/门槛读取 `ranking_weights`；重算同步 `ranking_entries`（人工条目优先）并写 `ranking_snapshots`；算法条目下架为软隐藏持久化，重算不复活。
- **剩余**：见 TD-006（视频候选窗口 2000 条）；TD-005 群组活跃 `daily_posts` 已用 Bot 群管真实消息数（2026-12-27 C-4）。

## TD-007 新秀榜「首次收录时间」（已关闭：改由 F 档 tier_since 起算）

- **状态**：已解决（2026-12-23 核对：新秀榜由 F 档与 `tier_since` 起算 30 天，不再使用 `peer_first_indexed`）
- **位置**：`StorageRepository::peer_first_indexed`（`MIN(indexed_documents.indexed_at)`）
- **现状**：已通过审核但尚未产出文档的 peer 不进新秀榜；已有历史文档后被审核通过的 peer 以历史文档时间为准，不算新收录。
- **处理方向**：如需把「人工审核通过时间」也计入首次收录，可在 `admission_reviews` 审核通过时补写 `peers.first_indexed_at` 或在 `load_first_indexed` 中合并 `reviewed_at`。

## TD-010 G 档线索按来源关键词可检索（已关闭：不采纳）

- **状态**：已关闭（不采纳：用户明确不需要 G 档线索按来源关键词可检索；采集来源与其它信息来源同级，经统一流程产生关键词）
- **位置**：`sousou-index/src/engine.rs::ingest_peer_clue`、搜索管线
- **现状**：G 档线索以 `peer:<id>` 卡片入统一索引，搜索命中依赖标题/简介文本；任务 payload 记录 `keyword` 仅用于采集列表归因，尚未作为可检索字段参与关键词匹配。真实第三方结果标题/简介通常含关键词，但不保证。
- **处理方向**：不建平行结果表；可在统一资源上维护 `clue_keywords` 或写入可检索的独立文档/字段（去重到 peer），确保按来源关键词命中 G 档并按 `search_tier_rank` 排在 D/E/F 之后。广告 + 已收录优先策略不变。

## TD-013 用户封禁拦截（已解决）

- **状态**：已解决（2026-12-23：Bot 入口与 MiniApp 搜索入口统一读取 `user_bans` 拦截；后台仍记录封禁原因与状态）
- **位置**：`user_bans`（迁移 0032）、`admin_set_user_ban`、用户列表「封禁」
- **现状**：后台可记录封禁原因与状态并在用户列表显示；Bot 搜索、MiniApp 入口、广告投放等链路尚未读取 `user_bans` 做拦截。
- **处理方向**：在统一鉴权/搜索入口读取有效封禁记录；复用同一状态，不另建黑名单副本。

## TD-023 安全词表 / `SafetySentinel` 双份实现（已关闭：2026-12-28 唯一实现）

- **状态**：已解决（2026-12-28）
- **位置**：原 `crates/sousou-algo/src/keywords.rs`、`crates/sousou-algo/src/video_vertical.rs`、
  `crates/sousou-core/src/queries.rs`
- **背景**：安全策略曾是「algo 一份实现 + core 一份**手写等价副本**」：
  - `sousou-algo::keywords`（`KeywordSets` 词表 + `gambling_score`/`fraud_hits`/`find_term` …）
  - `sousou-algo::video_vertical`（`SafetySentinel` / `explicit_minor_age` / `infer_nsfw_content`）
  - `sousou-core::queries` 手写拷贝 `explicit_minor_age` / `infer_nsfw_content` / `is_safe_keyword`
    + 硬编码词表常量 —— **后台改词表（`admin/console/keywords.rs` 写 `app_settings`、
    `sousou-server/src/main.rs` 启动 `replace`）后，core 这份仍读默认值**（热搜/发现过滤用旧词表）。
    这违反了「唯一实现」，且是安全策略分叉。
- **处理（2026-12-28）**：全部统一到 `crates/sousou-core/src/safety.rs`
  （词表 + `SafetySentinel` + `explicit_minor_age` + `infer_nsfw_content` + `is_safe_keyword`；
  `explicit_minor_age` 改为手写扫描以让 core 不依赖 regex，语义与 algo 原实现等价）。
  删除 `sousou-algo/src/keywords.rs`，`video_vertical.rs` 去掉安全实现与转出；
  `admin`/`crawler`/`index`/`server`/`bot` 的引用全部改指 `sousou_core::safety`。
- **守卫**：`stage5_governance::safety_wordlists_and_sentinel_have_a_single_implementation`
  （这些定义只许出现在 core/src/safety.rs）。
- **顺带（A-4）**：handlers 直接写 storage 的 3 处收进 features 写入口
  （`features::system::upsert_user_profile` / `set_document_reactions` / `add_document_reactions`），
  视图层写 helper `result_views::ads::store_keyword_tokens` 挪到 `features::ads::keywords`；
  新增守卫 `handlers_do_not_write_storage_directly`。明细见 `docs/alignment-checklist.md` A-04 / A-05。
