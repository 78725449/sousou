# 收录审核与评级流程

> 实现对应迁移 `migrations/0047_admission_review.sql`。唯一审核事实源为 `admission_reviews`；旧 `submission_reviews` / `submission_observation` / 观察期 / 平行采集表已按约定干净重置。

## 1. 前置条件

- 机器人必须已经在目标群组/频道内，并且是管理员。
  - Bot `/submit` 通过 Telegram `get_chat_member` 实时校验。
  - Miniapp 使用 `group_settings.bot_is_admin`（由 `my_chat_member` 事件维护）校验。
- 目标需要有公开 `@username`，才能进入日常采集队列。
- 提交人必须是群主/管理员（Bot 路径实时校验；Miniapp 路径校验 `owner_tg_uid`）。

## 2. 提交入口

| 入口 | 接口/命令 | 行为 |
| --- | --- | --- |
| Bot | `/submit`（群内无参数，或私聊 `@username` / `t.me/username`） | 校验机器人管理员 + 提交人管理员；写 `admission_reviews(flow_status=pending_review)`；以 `owner_submit` 高优入采集队列 |
| Miniapp | `POST /api/webapp/growth/index` `{chat_id}` | 校验 `bot_is_admin` 与 owner；写 `admission_reviews(flow_status=pending_review)` 并队列入采 |

同一 `chat_id` 只保留一条记录；已通过/审核中重复提交直接返回原状态，不重置。

## 3. 审核流水线

`首屏 → 门禁 → 规则初筛 → 可选 AI 复核 → 人工审核（人工优先）→ 全量历史 → 入库`

- 提交后进入 **待审核**（`pending_review`）。
- 规则初筛（`curation::rule_verdict`）不通过 → **未通过**（`rejected`）。
- 规则通过且配置了 AI：
  - AI 通过 → **已通过 + G（浅收录）**：建卡片 + 首屏样本索引（最多 20 条），不抓历史。
  - AI 要求人工判断 → **待评级**（`pending_rating`）。
- 未配置 AI 或 AI 不可用：规则通过也进入 **待审核**，不自动评级。
- 人工审核在 **收录审核** 抽屉中完成：
  - 人工通过 → **已通过**（进入 `stage=full` 采集队列）；频道需有界历史翻页完成、群组需主体档案+活跃指标完成（`CrawlCompletionPolicy`）后才写 **F（全量收录）** 并通知提交人；人工通过本身不写 F、不提前通知。
  - 人工驳回 → **已驳回**（`human_rejected`），驳回理由必填，可推送提交人。
  - 人工结论优先于规则/AI；CSAM 红线不可被人工覆盖，仍按安全策略拒绝/下架。
- 三天审核期是**人工处理窗口/SLA**，不是“观察三天自动通过”。
- 审核结论同时写 `peer_reviews`（`verdict / reason_code / source / note`），`source = rules | ai | admin`；人工操作记入操作日志。

接口：`POST /api/admin/admission-reviews/{id}/review`

## 4. 状态、评级与自然位次

### 4.1 状态列（2026-12-21 收敛）

收录审核只保留**审核流程**状态：`待审核 / 待评级 / 未通过 / 已驳回`。
已通过的行退出审核工作台（归频道群组管）；下架归全局可见性状态（`已索引 / 已隐藏`），不在审核列。

- `pending_review` 待审核
- `pending_rating` 待评级
- `rejected` 未通过（规则/AI 初筛拒绝）
- `human_rejected` 已驳回（人工驳回）
- `approved` 已通过 → 不再出现在审核列表（除非按状态显式筛选）

频道群组与内容索引的状态只有两态：`indexed` 已索引 / `hidden` 已隐藏（索引开关即状态）。
`tg_peers.status`、`indexed_documents.status` 同口径；但主体总开关与单条开关分离：主体关闭做 effective hidden，不覆盖单条状态；主体恢复只恢复单条原为 indexed 的内容；黑名单/下架写 `hidden`。

### 4.2 评级列

只读显示 `D+ / E+ / F+ / G+`（未评级为空）；人工不选择评级。

- **G（浅收录）**：AI 初筛通过；建卡片 + 首屏样本索引，可搜、可进榜，不触发全量历史抓取。
- **F（全量收录）**：人工确认通过后进入全量/群档案采集（`admission_reviews.tier` 此时保持空/G）；**频道 F = 有界历史采集完成；群组 F = 主体档案 + 近期活跃样本 + 活跃指标 + 分类/风险标记完成，不要求全量历史**；完成事件后才写 F 并通知，进入新秀期。
- **E**：F 满 30 天自动升级；具备智能推荐准入门槛。
- **D**：预留；自然流量每页顶级位次扶持。
- 内容只是索引，真正权重来自主体（频道/群组）综合档案；F 是第一个可计算整体档案的层级；内容排序后续基于主体档案混合维度，当前不单独设计内容评分算法。

### 4.3 列表列与抽屉

- 风控审核改名 **收录审核**；列表列：`渠道 / 来源 / 类型 / 人数 / 状态 / 评级 / 分类 / 标记 / 查看`。
- 类型、分类只在抽屉内用选择器修改（列表行内不提供编辑）；评级、标记只读；查看打开抽屉。
- 抽屉为唯一人工通道：基本信息 / AI 初筛产出 / 人工审核 / 审核操作（收录/驳回 + 类型 + 驳回理由 + 应用）。AI 产出预填，人工可改并保存到 `human_result`；纯人工时为空表单。

### 4.4 自然位次与广告扣减

- 搜索与智能推荐每页自然位次（不含广告）暂定 10 个：`4D / 3E / 2F / 1G`，D 在顶部。
- 广告占位按从低到高顺序扣减（`G → F → E → D`），**没有“始终至少保留 1 个 D”的保证**。
- 若广告占满整页，第一页直接全部展示广告，不做自然位次计算；无广告页按 `4D / 3E / 2F / 1G`。
- 配额配置化，不写死。

### 4.5 内容全量入库、索引开关与标记（2026-12-21）

- 管理后台是**数据面**：所有进入入库流程的内容（含安全红线、涉未成年、网赌、诈骗、关键词堆砌、低质、广告）都写 `indexed_documents`，不丢弃、不物理删除；`ValueGate` 只决定默认可见性，未通过时默认 `hidden + gate_reason`，不写全文/向量索引。
- `gate_reason` 取值：`safety_redline` / `csam` / `gambling` / `fraud` / `keyword_stuffing` / `low_value_noise` / `lure_ad` / `promotion` / `cross_posted_ad`。
- **索引开关不锁死**：后台可将任意隐藏行切换为 `indexed` 并写入全文索引（`has_vector` 为真时重建向量），关闭只从索引移除、DB 行保留。
- 标记由 `sousou_algo::document_marks` 按 `DocKind` 分派：通用风险文本标记覆盖所有内容类型；视频垂类标记（诱饵短片/短视频预览）仅对 `Video` 生效。
- `SafetySentinel` 检测、主体级风险累计/转人工及主体名称/简介硬红线黑名单逻辑保留；评分体系（`content_quality`、四榜算法）本轮保持现状，后续再做主体多维交叉评分。

## 5. 通过后的榜单副作用

审核通过后由统一榜单重算（`recompute_rankings`）读取 `tg_peers` 当前状态/评级并生成四榜快照：

- 频道：`channel` +（有视频信号时）`video` +（F 档且在窗口内）`newcomer`
- 群组：`group` +（有视频信号时）`video` +（F 档且在窗口内）`newcomer`
- 新秀榜只收 **F 档** 且在 30 天窗口内；F 满 30 天 → E，不再进新秀榜。

## 6. 算法权重

后台：`运维管理 → 规则中心 → 收录规则`（`GET/POST /api/admin/algorithm-weights`）。

- 四榜权重都要求各分项和为 `1.00`（允许 ±0.05）。
- 另含群组/频道/新秀准入门槛。
- 配置保存到 `app_settings`，不写死在前端或 Rust 常量里；下一次审核/重算立即读取。

## 7. 内容索引

后台：`运维管理 → 内容索引`（`GET /api/admin/collection-items?kind=...`）。

- `kind=all|channel|group|video|photo|music|message|bot|file`
- 频道/群组来自 `tg_peers`；其余来自 `indexed_documents`。
- `music` 映射 `audio`，`message` 映射 `post + article`，便于前端保持统一分类。
