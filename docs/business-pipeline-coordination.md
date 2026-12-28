# 业务流水线协调与能力契约（2026-12-23 锁定）

> 定位：把“架构优先”从大框架落到每条业务流水线；作为新增功能、重构、审核与验收的统一检查尺。
> 已登记为项目硬约束：`AGENTS.md` §3.1。
> 状态：本文是规则与契约，不代表下列派生资产均已实现；具体实现进度以 `architecture-target.md` 与状态板为准。

## 1. 一条统一骨架

```text
业务对象 / 事实
  → 来源 × 能力档位
  → 采集 / 采样适配器
  → 统一文档 / 事件（IndexedDocument / group_events / traffic_events / annotations）
  → 门禁 / 标注
  → 派生资产（Snapshot / Highlight / Profile / 统计）
  → 消费者（收录判定 / 搜索 / 榜单 / 群管 / 后台 / 通知 / 推荐）
  → 权限 / 可见面与验收
```

核心原则：**同一事实只采一次；派生资产只算一次；消费者按能力与权限取用；不复制管线、不维护平行事实源。**

## 2. 六个必须分开的概念

1. **来源**与**能力**分开
   - 来源：用户提交、主动发现/采集、导入、相似频道、关键词采集等。
   - 能力：`BotAdmin`、`MtprotoResident`、`PublicProfileOnly`、未来 `BotMember` 等。
   - 不能再用“来源名”“`peer_type`”或某个 JSON 字段反推能力。
2. **事实**与**派生资产**分开
   - 事实流：`IndexedDocument`、`group_events`、`traffic_events`、`annotations`、账本等。
   - 派生资产：群活跃快照、群精华、主题分类投影、增长快照、榜单快照等，只能由事实流派生。
3. **内部运营视图**与**外部群主/用户功能**分开
   - 同一派生资产可多消费者复用；是否可见、可改、可导出由能力与权限决定。
   - 例如：`BotAdmin` 群可向群主开放群管功能；`MtprotoResident` 群只供内部画像；`PublicProfileOnly` 不开放群管。
4. **采集/统计/通知/分类/反馈**是独立能力，不是每个功能各建一套
   - 新功能优先复用 `SourceAdapter` / `FetchAdapter` / `DocProcessor` / `Annotator` / `bot_jobs` / `NotifyEvent` / `traffic_events`。
   - 不能因为新增营销、群管或推荐功能，就再开一条平行采集或计数链路。
5. **策略按能力声明，核心不按 case 分支**
   - 适配器/来源声明能提供：`profile / history / recent_sample / live_stream / admin_actions / member_metrics` 等能力。
   - F 完成条件、刷新频率、可开放功能由能力档位决定，不在调度器里不断增加 `if kind ==` / `if source ==`。
6. **人工优先与可审计**
   - 人工结论 > 模型 > 规则 > 导入（安全硬红线除外）。
   - 派生字段要保留 `source` / `version` / `confidence` / 时间窗 / 证据；自动重算不得静默覆盖人工结论。

## 3. 新增 / 调整功能的固定顺序

1. **先填功能落位卡**（见 §4），用业务语言写清目标、对象、能力、消费者、不做什么与验收。
2. **查既有契约**：先找领域模型、端口、适配器、派生资产、权限模型；能复用就不新建。
3. **判风险与影响面**：按个人协作规则（`~/.codex/AGENTS.md` 的确认卡：现状 → 目标 → 影响面 → 不做什么 → 验收；历史原文见 `docs/archive/collaboration-protocol.md`）；涉及结构改/高风险时先给确认卡。
4. **先改契约/文档，再改代码**：新概念进 `sousou-core` 领域模型或对应 docs；禁止先写临时 JSON/表/分支再补设计。
5. **按能力档位实现**：入口、采集、审核、派生、消费者、权限六段分别落位；不把逻辑塞进一个函数。
6. **反向验收**：验证不满足能力时不能越级（例如 profile-only 不能 F、无 BotAdmin 不能开群管、人工分类不被投票覆盖）。
7. **收尾**：清理旧路/旧字段/旧文案，更新状态板与契约，补回归测试；重复问题升级为检查脚本或规则。

## 4. 功能落位卡（每次开发/调整先填）

```text
业务目标：
业务对象 / 事实源：
来源与能力档位：
接入的流水线阶段：
复用的端口 / 适配器 / 既有派生资产：
新增或修改的派生资产：
消费者与各自权限/可见面：
这次不做什么：
验收标准（含反向验收与回归基线）：
影响面（代码/表/接口/UI/测试/文档）：
```

小改可以压缩成几行，但“事实源、能力档位、消费者、权限、不做什么、反向验收”不能缺。

> **填写责任**：本卡由代理根据用户的业务语言、架构意图、具体场景、正例/反例来填写，不要求用户先学架构术语或自己填卡；代理先复述意图并给出 2–3 个可选落位与推荐，用户只需回答“对 / 不对 / 选哪个”。

## 5. 已确认的落点示例（目标口径，未实施部分不得当作现状）

- **群组收录**：`GroupMessageSample` → `GroupActivitySnapshot` + `GroupHighlight`；同一个派生结果供 F 判定、刷新策略、榜单、发现页与群管消费者使用；只有 `BotAdmin` 群开放群管功能；`PublicProfileOnly` 不能凭资料卡完成 F。
- **主题分类**：`TopicAnnotator` 写入统一 `annotations`（`topic_l1` / `topic_l2`、source、confidence、version、evidence）；列表、发现页、热搜词归类从标注投影派生，不再把人工 `hot_category_id` 当唯一分类算法或让首页投票静默覆盖人工分类。
- **增长 / 营销**：业务动作写统一事件（`group_events` / `traffic_events`），由 `GroupGrowthSnapshot` 派生；不在 `group_growth:<chat_id>` 之类 JSON 中为每个新功能增加平行计数器。
- **点击 / 曝光 / 点赞**：统一 `TrafficEvent` 与 surface/可观测面口径；`served`、`impression`、`click`、`inline_chosen`、`miniapp_like`、`ad_click` 分开；不把混合 `clicks / impressions` 当全站 CTR。
- **渠道/群组来源适配器**：`SourceAdapter` / `FetchAdapter` 声明能力集，调度器按 `SubjectAccessMode` 与阶段需求选择通道和策略，不继续在核心增加按类型/来源的硬编码分支。
- **通知**：统一走 `NotifyEvent` + `bot_jobs` + `notify_templates`，群活跃日报、审核结果、营销提醒等只做事件生产者与模板消费者。

## 6. 默认拒绝的反模式

- 为单个新功能再建一套采集、统计、分类、通知或点击事件表。
- 在 `AGENTS` 之外靠 `hot_category_id`、JSON 计数器、人工可改字段作为唯一事实源。
- 用 `peer_type ==` / `source ==` / `if kind ==` 在核心管线堆策略分支，而不声明能力。
- `profile-only` 主体直接标 F；私密邀请群绕过 `curate` / `rule_gate` / `record_admission_result` 直接 `indexed`。
- 用展示名（如“成人内容”）做程序逻辑判断，而不是稳定 key / 能力标记。
- 把人工结论交给自动重算/搜索投票覆盖。
- 未验证的商业化或群管功能默认对用户开启；未经验证就修改默认评分或视频基线。
- 只改当前页面/当前入口，不扫描同类消费者和旧实现。

## 7. 收尾检查清单

- [ ] 是否只新增了适配器/消费者，没有复制主干管线？
- [ ] 事实源是否唯一；派生资产是否从事实流计算而不是手工维护？
- [ ] 来源与能力是否分开；不满足能力时是否正确降级/拒绝？
- [ ] 内部运营与外部用户可见面是否按权限隔离？
- [ ] 人工优先、source/version/confidence/证据是否保留？
- [ ] 旧逻辑、旧字段、旧文案、旧路由是否清理？
- [ ] 是否补充正向与反向测试、golden 回归、文档与状态板同步？
