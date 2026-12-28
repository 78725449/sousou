# Bot 更新共享队列评估（D03）

> 状态：**现行决策记录（评估结论仍有效）**，2026-12-29 补状态行。结论「当前阶段不引入原始 Update 共享队列」
> 仍是现行口径（`docs/architecture-target.md` 与 `bot_launch.rs` 的 S-8 注释都引用本文）；触发条件满足时再实施方案 B。
> 范围：Telegram Bot 入站更新（Update）在多节点下是否需要统一共享队列；与出站通知队列 `bot_jobs`、采集任务队列 `crawl_submissions` 区分。
> 结论：**当前阶段不引入原始 Update 共享队列，保持每个 Bot Token 单一 ingress 直连 teloxide Dispatcher；`notifier` 角色已可独立为共享 `bot_jobs` 消费者。** 记录触发条件，后续需要时再落表。

## 1. 约束与现状

- Telegram Bot API 的 `getUpdates`（或 webhook）对同一 Bot Token 只有一个有效消费者；多个节点同时轮询同一 Token 会争抢更新、offset 互相覆盖、触发 429，并可能丢更新或重复处理。
- 当前 `MultiBotOrchestrator` 在 `ingress` 角色节点轮询更新并直接走 handler；`notifier` 角色节点只启动 `bot_jobs` worker（共享出站队列，已有租约 / dedupe / 重试），不轮询更新、不改 Bot 资料。
- 已经共享的队列与预算：
  - `bot_jobs`：通知模板、延迟删除、关键词排名到期提醒等出站任务；
  - `crawl_submissions` + `TaskLease`：采集目标任务（跨节点领取 / 续约 / 围栏回写）；
  - `discovery_links`：候选来源池；
  - `rate_limit_budgets`：账号租约、cooldown / flood wait、日计数与关键词采集周期互斥；
  - `publish_locks`：索引发布租约；
  - `app_settings`：共享配置与关键词冷却状态。

## 2. 可选方案对比

| 方案 | 做法 | 优点 | 代价 | 结论 |
|---|---|---|---|---|
| A. 单 ingress 直连 Dispatcher（现状） | 每个 Token 只在一个 ingress 节点轮询；`notifier` 可独立消费 `bot_jobs` | 零额外存储 / 延迟；天然按 offset 顺序；与 teloxide 行为一致 | handler 处理能力受单节点限制；节点故障期间更新靠 Telegram 重投等待重启 | ✅ 当前采用 |
| B. 单 ingress 写共享 `bot_updates` 表 + 多 worker 消费 | poller 只落原始 Update JSON 与 offset；worker 租约领取、按 chat 串行、幂等重放 | handler 可水平扩展、可回放、可灰度 | 需要新表 / 迁移、offset 原子推进、大更新体与清理策略、去重键、失败重试与顺序保证、handler 状态外置（PendingInputs 等） | ⏳ 触发条件满足再做 |
| C. 多节点各自 poll 同一 Token | 每个 ingress 自己 getUpdates | 看似简单 | Token 双消费者冲突、重复 / 丢更新、429 | ❌ 不可行 |

## 3. 触发条件（满足任一再实施方案 B）

1. 单 ingress 的更新处理吞吐或 P99 成为瓶颈（监控：pending updates、handler 耗时、429）。
2. 需要多节点处理群消息 / 关键词任务 / Bot 增量，或需要更新级重放 / 回滚。
3. 需要 ingress 零停机滚动且不能接受 Telegram 重投窗口。
4. 业务要求按 chat / 群分片做隔离与公平调度。

## 4. 实施前置（若启动方案 B）

- 迁移新增 `bot_updates(bot_username, update_id, payload JSONB, received_at, state, lease_owner, lease_until, attempts, dedupe_key)` 与每 Bot offset 行；
- 原始 Update 只做一次解析前落盘，按 `(bot_username, chat_id)` 分片串行；`update_id` 唯一约束幂等；
- worker 复用现有 handler 入口（需把 Dispatcher 依赖上下文改成可注入 Update 的处理器）；
- PendingInputs 等进程内会话外置或按用户粘性路由；
- 清理/归档策略与最大积压告警。

## 5. 当前已落地的替代能力

- 角色拆分：`NodeRoleSet` 支持 `ingress`（更新处理）与 `notifier`（出站 job worker）独立部署；`crawler` / `curator` / `indexer` 当前映射到同一采集 worker（流水线尚未拆分），`scheduler` 管周期任务，`searcher` 管 HTTP/API；
- 出站通知已全部走共享 `bot_jobs`，避免每个节点重复发送；
- 账号级并发 / 冷却已由共享 `rate_limit_budgets` 协调，不依赖单进程内存。

> 决策：D03 以“单 ingress + 独立 notifier + 共享任务/预算队列”收口；原始 Update 共享队列完成评估并保留为条件触发设计位，不提前造表。
