# 统一收益引擎契约（2026-12-19 锁定）

> 实现：`migrations/0040_earning_engine.sql`、`crates/sousou-core/src/earning.rs`、`StorageRepository::{credit_earning, bind_referral, ...}`、`crates/sousou-admin/src/console/mod.rs`（`/api/admin/earning-rules`、`/api/admin/earnings/settle`）、后台「财务管理 → 收益规则」。
> 目标：用**一套账本 + 一套规则 + 多个事件源**承载 SOSO 采集到的全部用户收益，不再按收益源各写一套发放逻辑。

## 1. 核心原则（不可破坏）

1. **单一账本**：所有用户收益只写 `wallet_transactions`（append-only）并同步更新 `wallets.earning_balance_cents / total_earned_cents`。不新建 `channel_revenues` / `reward_claims` 等平行收益表；`adjust_wallet` 仅用于后台人工调账，不得再被业务奖励借用。
2. **唯一入口**：每笔收益必须经 `StorageRepository::credit_earning(EarningCreditRequest)`；禁止业务层直接 `UPDATE wallets` 或绕过 `tx_id` 幂等键。
3. **类型明确**：收益流水 `tx_kind` 只能是 `EARNING_TX_KINDS`（`promo_reward / invite_reward / search_reward / group_uv_reward / channel_revenue / earning_clawback`）；`source_ref` 记录关联对象（群 ID、好友 uid、任务名、bot username 等），`earning_day` 记录收益归属的北京时间自然日。
4. **归因服务端唯一**：邀请关系来自 `/start a_<uid>` 深链，由服务端 first-touch 写入 `referrals`；不信任客户端参数，禁止自邀，不覆盖已有归属；两级关系直接固化为 `invitee_uid → inviter_uid / grand_uid`。
5. **有效事件门槛**：收益只能由有效事件触发。有效搜索 = `search_tasks` 中 `status='done'`、`result_count > 0`、关键词非空、来源为 `bot_private / bot_group / miniapp`；翻页/空词/无结果/群主本人不计。群搜索 UV 按群 + 用户 + 日去重。
6. **统一时间口径**：所有“自然日 / 次日结算 / 每日上限”使用北京时间（UTC+8）；数据库存 `earning_day DATE`，不依赖数据库时区或写入时间。
7. **上限在事务内**：`credit_earning` 在事务内先查幂等（重复直接返回 `Duplicate`），再锁钱包/全局 advisory lock，校验个人日上限、个人累计上限、全站日上限；超限返回 `Capped`，不写余额与流水。
8. **金额最小单位**：沿用现有钱包精度——**分（0.01 USDT）**，以 `i64` 保存。SOSO 采集到的 4 位小数（如 0.2024）作为运营参考，后台规则以 0.01 为单位配置（0.01 以下按最小分取整）；不为单个收益源提高钱包精度。
9. **不破坏基线**：不改 `VERTICAL_PROFILE=video` 的排序/过滤/输出，不弱化 `SafetySentinel`；搜索热路径不再直接发放奖励（`record_group_search_uv` 已移除）。
10. **可配置且可审计**：规则存 `app_settings.earning_rules`，默认值在 `EarningRules::default()`；修改经后台 API 校验并写操作日志。每个收益事件都有唯一 `tx_id`，可安全重跑。

## 2. 数据模型

- `referrals(invitee_uid PK, inviter_uid, grand_uid?, source_bot_username, created_at)`：两级邀请归因。
- `wallet_transactions` 增量列：
  - `source_ref TEXT NOT NULL DEFAULT ''`：来源引用；
  - `earning_day DATE`：收益归属自然日（北京时间），日上限按此列聚合；
  - `tx_kind` CHECK 扩展收益类型（`promo_reward` 等）。
- `search_tasks`：搜索事件唯一事实源（不改结构；补 `(tg_user_id, created_at)` 与 `(source_group_id, created_at)` 索引）。
- `app_settings`：
  - `earning_rules`：`EarningRules` JSON；
  - `earning_settlement_cursor`：下一个待结北京时间自然日（YYYY-MM-DD）；首次运行初始化为当天，**不追溯历史**。
- 不新增余额桶：`wallets` 仍只有 `ad_balance_cents`（营销）与 `earning_balance_cents`（收益）。「联盟 / 邀请」等展示为 `earning` 流水的衍生分类（按 `tx_kind` 汇总），提现只有一个出口。

## 3. 规则与默认值

`EarningRules` 分为四组（后台「财务管理 → 收益规则」可视化编辑）：

- `invite`：邀请一次性奖励（一级/二级）、有效用户窗口（默认 7 天）、好友搜索返佣开关/单次 L1/L2、单好友每日上限、单受益人每日上限、单受益人累计上限、全站每日搜索返佣上限、全站每日邀请奖励上限。
- `promo`：昵称 / 简介任务开关、首次奖励（默认 0.50 USDT）、后续每日随机范围（默认 0.01–0.05 USDT）。
- `follow_channel`：关注官方频道开关、首次奖励（默认 0.30 USDT）、每日随机范围（默认 0.01–0.03 USDT）。
- `group_uv`：群搜索分成开关、每独立搜索用户分成（默认 0.02 USDT）、单群/全站每日上限（0 = 不限制）。

默认值以 `EarningRules::default()` 为准；后台可随时调整，保存即生效（已按旧规则入账的流水不重算）。

## 4. 入账与结算流程

- **幂等键**：`promo:{uid}:{kind}:{day}`、`invite:l{1|2}:{beneficiary}:{invitee}`、`search:l{1|2}:{beneficiary}:{invitee}:{day}`、`uv:{group_id}:{day}`、广告分成 `adrev:order:{order_id}`（`channel_revenue`）、渠道分成 `channel_revenue:{bot}:{event}`。
- **即时领取**：昵称 / 简介 / 关注官方频道。先校验 Telegram 状态（`getChat` / `getChatMember`），按历史 `promo_reward` 次数决定首次/日常金额，写 `promo_reward`；重复点击返回「今日已领取」。
- **邀请一次性奖励**：被邀请人在绑定后 `valid_within_days` 内至少完成一次有效搜索 → 一级、二级各发一次；结算任务每轮幂等扫描。
- **日结搜索收益**：每 5 分钟后台任务调用 `settle_earnings_now`：
  1. 按游标补结已结束的每个北京时间自然日（仅首次初始化之后的日子；日切后保留 15 分钟宽限，避免漏掉跨零点才完成的搜索任务）；
  2. 每个自然日从 `search_tasks` 聚合：群 UV 分成（`group_uv_reward`）+ 好友搜索返佣（`search_reward`，先按单个好友日上限截断，再由 `credit_earning` 施加受益人日/累计上限与全站日上限）；
  3. 游标推进到当天；全部幂等（`tx_id` 唯一），可重复运行。
- **管理员手动结算**：`POST /api/admin/earnings/settle { day? }` 可强制结算指定已完成自然日或运行自动结算，结果写操作日志。
- **展示与提现**：邀请页显示真实 `奖励余额`（`promo_reward + invite_reward + search_reward` 流水合计）、`今日预估收益`（按当天有效搜索与当前规则估算，次日结算）与群主收益余额；提现继续走现有冻结/审核流。
- **后续收益源接入方式**：新增收益源只需新增 `tx_kind`/事件源 + 规则 + 调用 `credit_earning`，不新增余额桶与平行表。已预留 `channel_revenue`（子 Bot / 广告渠道分成）与 `earning_clawback`（违规回收反冲）。

## 5. 与 SOSO 收益源的对应

| SOSO 采集收益源 | 当前实现 |
| --- | --- |
| 群搜索收益 | ✅ `group_uv_reward` 日结（按群独立用户） |
| 昵称 / 简介奖励 | ✅ `promo_reward`（统一引擎） |
| 关注官方频道奖励 | ✅ `earn_follow` 页面 + `promo_reward` |
| 邀请一级 / 二级奖励 | ✅ `referrals` + `invite_reward` |
| 好友搜索一级 / 二级返佣 | ✅ `search_reward` 日结 + 上限 |
| 收益提现 / 兑换推广金 | ✅ 既有冻结审核 / 1:1 swap |
| 频道 / 群置顶广告变现、6 类广告位 | ✅ `ad_slots` + `ad_orders` + `adrev:order:{id}` → `channel_revenue`（见 `docs/ads-contract.md`） |
| 子 Bot 渠道收益分成 | ⏳ TD-015 后续（`channel_revenue`，闸门 `is_active && revenue_enabled`） |
| 邀请排行榜 / 下级列表 / 佣金账单 / 红利计划 | ⏳ 数据可从 `referrals` 与账本衍生，后续接 UI |
| 群增长（自荐 / 互推 / 助力 / 分享） | ⏳ 流量权益，非直接现金；真实执行仍见 TD-001 |

## 6. 边界与已知约束

- 钱包精度为分，0.01 USDT 以下的 SOSO 活动金额只能按最小分取整；如需 6 位小数精度须单独立项整体迁移钱包单位（不建议局部加币种）。
- 首次运行结算不追溯历史；迁移 `0040` 会把历史 `promo:*` 流水归一为 `promo_reward`。
- 搜索返佣不做跨账号/女巫识别；当前依靠有效搜索门槛、日/累计上限、提现人工复核；后续可接风险分类与封禁回收（`earning_clawback`）。
- 群组/频道主未在 Bot 中登记 `owner_tg_uid` 或为 0 时不产生分成。
- 本契约优先于 `docs/me-chain.md` 中旧的「邀请 0 / 奖励走 admin_credit」描述；旧描述已同步更新。
