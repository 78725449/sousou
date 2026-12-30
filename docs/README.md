# sousou 文档索引

> 说明：本索引只解决「哪份文档还作数」。历史文档只追加不回写；新口径写新文档并在头部声明覆盖了谁。
> 判定依据均为各文件头部 `> 状态：…` 声明；本索引不发明口径。整理时间：2026-12-30。
> 2026-12-28：阶段 / 迁移记录 16 份已由 `docs/` 根物理移入 `docs/archive/`（内容未改，只改位置）；`docs/` 根只剩现行契约 + 状态台账。
> 2026-12-29：原「未分类 / 待确认」5 份定类 —— 3 份补状态行后并入现行契约（`ranking-algorithms-design` /
> `hot-to-category` / `bot-update-queue-evaluation`），2 份移入 `docs/archive/`（`collaboration-protocol` /
> `rankings-todo`）。「未分类」一节删除。

## 现行契约（以这些为准）

| 文档 | 一句话说明 | 状态 |
|---|---|---|
| [result-region-contract.md](result-region-contract.md) | 结果区局部刷新与菜单交互：`mi:` 令牌、动作绑定、变量分页 | ⛔ 已被 command-subject-contract 取代（2026-12-29） |
| [bot-menu-contract.md](bot-menu-contract.md) | 菜单三层边界；正文留 Stage 8 背景，冲突处让位结果区契约 | ⛔ 已被 command-subject-contract 取代（2026-12-29） |
| [menu-brand-contract.md](menu-brand-contract.md) | 菜单 = 品牌：`menus`/`menu_revisions`/`bot_menu_bindings` 表、解析链、HTTP API、前端五屏状态机 | 🟡 品牌三字段 + 绑定链仍生效（2026-12-27 冻结）；`menu_revisions` 快照已按 command-subject-contract §11 删（2026-12-30） |
| [command-registry-contract.md](command-registry-contract.md) | `commands.rs` 唯一命令声明与投影，旧能力清单命令已删 | ⛔ 已被 command-subject-contract 取代（命令注册表迁到 commands/registry.rs） |
| [command-subject-contract.md](command-subject-contract.md) | **命令是主体**：五概念、流程不可编排（只覆盖话术）、按钮只指命令/外链、白纸存储五张表、启动编排、区分轴=菜单、代码布局、拆除切换顺序 | ✅ 已实施（2026-12-30，§11 步骤 0–10） | 
| [body-template-contract.md](body-template-contract.md) | 页面正文 token 与 `VariableDef.pagination`；来源为 `catalog.variables` | ⛔ 已被 command-subject-contract 取代（页面正文改由 flow 步骤文案）；`VariableDef` / `body_template` / `config_vars` 已退役（2026-12-30），仅剩 `body_vars::resolve_template` 供通知模板 |
| [architecture-target.md](architecture-target.md) | 长期架构与里程碑的唯一总纲，带 ✅/🟡/📋 实现状态图例 | 锁定 2026-12-21，后续增补 |
| [backend-layering-contract.md](backend-layering-contract.md) | 分层职责（层名同 code-quality-standard 的四层；能力插件是 `features/` 切面）、依赖方向、能力声明与插件骨架、bot 模块级依赖图 | 设计冻结，一阶段迁移完成；层名 2026-12-27 对齐 |
| [code-quality-standard.md](code-quality-standard.md) | **后端架构框架（代码布局与设计规范）**：四层模型、默认目录布局、依赖与导入规则、文件内部顺序、按概念拆分（§5.3 拆分三问 + 触发条件，不按行数）、新代码落位决策、反模式 | 框架（默认做法，2026-12-28 转软；只有守卫/CI 卡住的是硬约束） |
| [verification-norm.md](verification-norm.md) | **检查规范**：四个时机、五层检查、判据模板、文档三项检查（链接/交叉引用/冲突）、红灯归因、回报格式、审查姿势 | 现行（2026-12-29 建） |
| [business-pipeline-coordination.md](business-pipeline-coordination.md) | 业务流水线统一骨架，新增/重构/验收的统一检查尺 | 2026-12-23 锁定（AGENTS §3.1） |
| [annotation-contract.md](annotation-contract.md) | 通用标注层，`marks.rs` 只保留 Badge 投影 | 2026-12-22 落盘契约 |
| [adapter-health.md](adapter-health.md) | 适配器健康与熔断，故障隔离单位是单个适配器 | 2026-12-23 已落地 |
| [analyzer-profiles.md](analyzer-profiles.md) | 分词 profile：默认 `jieba_v1`，`multilingual_v1` 仅实验 | 2026-12-23 已落地 |
| [incremental-sync.md](incremental-sync.md) | 增量同步缺口回填与变更缓冲，WebMirror 已接入 | 2026-12-23 已落地 |
| [index-lifecycle.md](index-lifecycle.md) | 到期逻辑删除的 Tantivy 真清理与历史世代裁剪 | 2026-12-23 |
| [index-stats.md](index-stats.md) | 词法索引只读统计与 DB↔索引对账，不参与评分排序 | 2026-12-23 已完成 |
| [trend-metrics.md](trend-metrics.md) | 只读趋势指标与版本化词族注册表，不改排名 | 2026-12-23 已完成 |
| [scoring-experiment.md](scoring-experiment.md) | 短消息打分离线对照；默认 BM25 与评分公式未改 | 2026-12-23 离线实验完成 |
| [remote-indexer.md](remote-indexer.md) | 远端 lexical 写入与 catalog 同步；排序仍在 root | 2026-12-23 |
| [remote-leaf.md](remote-leaf.md) | 远端 leaf 检索 `POST /api/index/leaf/retrieve` 与 split 路由 | 2026-12-23 |
| [physical-splits.md](physical-splits.md) | 单节点多物理 Tantivy shard 与共享 catalog 聚合 | 2026-12-23 |
| [pipeline-ports.md](pipeline-ports.md) | 搜索管线可插拔端口，默认实现与既有 golden 一致 | 2026-12-23 |
| [discover-more-slot-contract.md](discover-more-slot-contract.md) | 发现页推荐位：D4E3F2G1 实体槽位，换一批仅 Bot | 2026-12-19 定义，2026-12-21 更新 |
| [hot-ranking-contract.md](hot-ranking-contract.md) | 热搜榜＝自然热度＋人工干预层，含分类口径 | 已落地（迁移 0027） |
| [hot-to-category.md](hot-to-category.md) | 热搜池 → 分类命中关键词链路与「新热词」桶（补充 `hot-ranking-contract`） | 现行补充（2026-12-29 补状态行） |
| [ranking-board-contract.md](ranking-board-contract.md) | 四榜后台复用运维列表组件与同源字段 | 已落地（2026-12-23 修订） |
| [ranking-algorithms-design.md](ranking-algorithms-design.md) | 四榜公式与门槛口径（第 2 节设计 / 第 7 节已落地实现） | 现行口径（2026-12-29 补状态行） |
| [bot-update-queue-evaluation.md](bot-update-queue-evaluation.md) | Bot 入站更新是否要共享队列的评估（结论：暂不造表，记录触发条件） | 现行决策记录（2026-12-29 补状态行） |
| [earning-contract.md](earning-contract.md) | 单一账本 `wallet_transactions` ＋ `credit_earning` 唯一入口 | 2026-12-19 锁定 |
| [traffic-conversion-contract.md](traffic-conversion-contract.md) | 归因与漏斗事件语义；自然结果星索式直链豁免 token | 硬契约已确认，已落地 |
| [ads-contract.md](ads-contract.md) | 统一订单内核 v1；已声明实测与 SOSO 页面有偏离 | 已知偏离，见 soso-ad-standard |
| [soso-ad-standard.md](soso-ad-standard.md) | 登录态 `@SOSO搜搜` 广告页面实测标准层，开发先对照 | 2026-12-19 实测 |
| [bot-profile-contract.md](bot-profile-contract.md) | 主 Bot 与克隆子 Bot 共用资料模型与校验 | 2026-12-18 锁定 |
| [sub-bot-contract.md](sub-bot-contract.md) | 系统级多 Bot / 用户克隆 Bot 两类口径与受益人 | 2026-12-18 锁定，12-19 收敛 |
| [submission-review-flow.md](submission-review-flow.md) | 收录审核与评级；唯一事实源 `admission_reviews` | 现行（0047） |
| [me-chain.md](me-chain.md) | Bot「我的」七屏链路与 Miniapp「增长」页定位 | 现行（无日期声明） |
| [admin-navigation.md](admin-navigation.md) | 后台一级导航实况，已删采集队列等旧页面 | 2026-12-23 核对 |
| [admin-console-metrics-inventory.md](admin-console-metrics-inventory.md) | 管理后台统计能力总账：来源、真实性、重复与收敛去向 | 2026-12-27 盘点（只登记不改造） |
| [storage-contract-testing.md](storage-contract-testing.md) | 存储契约测试双后端跑法（memory 恒跑 + env-gated PG/Redis，M-14） | 现行（2026-12-27） |

## 状态台账（活文档）

| 文档 | 一句话说明 | 状态 |
|---|---|---|
| [ads-standard-refactor-plan.md](ads-standard-refactor-plan.md) | 广告标准层证据、明确偏离与待验证事项 | 2026-12-19 修订 |
| [tech-debt.md](tech-debt.md) | 未关闭的技术债条目与已关闭归档 | 最后核对 2026-12-30 |
| [alignment-checklist.md](alignment-checklist.md) | 标准 ↔ 代码的对齐清单：A 表（守卫白名单缺口）、B 表（TD-020 收尾项）、业务 TD 索引与「标准改 vs 代码补」判据 | 2026-12-28 建（现行） |
| [bot-api-capability-gaps.md](bot-api-capability-gaps.md) | Bot API 9.4–10.5 能力缺口台账：fork 待补（Rich / Ephemeral / Widget 等）+ 我方接入面（ButtonSpec 缺 style/emoji/disabled、投递出口分散等） | 2026-12-29 建（现行） |
| [env-config-inventory.md](env-config-inventory.md) | 环境变量 / 配置清单统计（105 个 env，87 进 AppConfig、18 在 config.rs 之外） | 统计文档（2026-12-27 生成） |

> 阶段 / 迁移记录（16 份）已于 2026-12-28 物理移入 `docs/archive/`，见下节「历史存档」。

## 历史存档（docs/archive/，不再作数）

已归档，不再作数（仅作留档；现状以 `PROJECT_STATE.md` 与 `docs/architecture-target.md` 为准）：

### 阶段 / 迁移记录（2026-12-28 由 `docs/` 根移入）

| 文档 | 一句话说明 | 状态 |
|---|---|---|
| [stage1-action-registry-wallet-2026-12-26.md](archive/stage1-action-registry-wallet-2026-12-26.md) | 动作运行时、features 骨架与钱包原子动作落地 | 阶段 1 完成 |
| [stage2-progress-2026-12-26.md](archive/stage2-progress-2026-12-26.md) | 动作迁移切片 1：earn/growth/clone 与广告 12 动作 | 阶段 2 进行中（当时） |
| [stage3-v5-runtime-vertical-2026-12-26.md](archive/stage3-v5-runtime-vertical-2026-12-26.md) | v5 MenuDoc 渲染内核与 discover 纵线 | 后端纵线已完成 |
| [stage4-v5-editor-runtime-2026-12-26.md](archive/stage4-v5-editor-runtime-2026-12-26.md) | 编排器、后台 API 与 Bot 运行时切 v5，13 条命令冻结 | 已完成 |
| [stage5-cleanup-migration-audit-2026-12-26.md](archive/stage5-cleanup-migration-audit-2026-12-26.md) | 旧壳清理、持久化迁移与旧符号基线归零 | 已完成 |
| [stage6-optimization-closure-2026-12-26.md](archive/stage6-optimization-closure-2026-12-26.md) | 动态变量数据源管理与工程门禁补齐 | 已完成 |
| [stage7-unified-view-state-2026-12-26.md](archive/stage7-unified-view-state-2026-12-26.md) | 三栏联动统一视图状态机 | 已完成 |
| [stage8-contract-cleanup-2026-12-26.md](archive/stage8-contract-cleanup-2026-12-26.md) | 41 动作 / 13 入口 / 19 变量契约冻结，旧兼容清零 | 已完成 |
| [stage9-result-region-plan-2026-12-26.md](archive/stage9-result-region-plan-2026-12-26.md) | Stage 9 实施目标、分步顺序与验收清单 | 已实施并通过验收 2026-12-27 |
| [menu-contract-freeze-2026-12-26.md](archive/menu-contract-freeze-2026-12-26.md) | 阶段 0 冻结四份可校验契约与旧到新迁移矩阵 | 阶段 0 已完成 |
| [capability-plugin-plan-2026-12-25.md](archive/capability-plugin-plan-2026-12-25.md) | 能力插件方向共识；§13 已在阶段 8 实施 | 定盘已落地，§13 已实施 |
| [capability-migration-inventory-2026-12-24.md](archive/capability-migration-inventory-2026-12-24.md) | 能力归属与迁移清单，含 12-24 快照与 §7 验收 | 一阶段迁移完成 |
| [architecture-gap-audit-2026-12-22.md](archive/architecture-gap-audit-2026-12-22.md) | 对照总纲排查 28 项 GAP 与修复顺序 R0–R5 | 2026-12-22 排查记录 |
| [reference-inspiration-plan-2026-12-23.md](archive/reference-inspiration-plan-2026-12-23.md) | 参考项目启发 RI-01~RI-08 排期与实施记录 | RI-01~RI-08 全部完成 |
| [pipeline-rollout-plan.md](archive/pipeline-rollout-plan.md) | Wave A~D 与 P0-0~P0-8 的执行编排记录 | 已归档（2026-12-23） |
| [release-notes.md](archive/release-notes.md) | 发布说明；菜单种子与模板方案已被去模板化取代 | 历史存档（2026-12-23 标注） |

- 契约旧版：[bot-menu-contract-pre-stage8.md](archive/bot-menu-contract-pre-stage8.md)（Stage 8 前 v5 菜单，含旧静态分类）、[bot-menu-contract-pre-v3.md](archive/bot-menu-contract-pre-v3.md)（`menu_items` 时代）、[body-template-contract-pre-stage8.md](archive/body-template-contract-pre-stage8.md)（去模板化前旧字段）、[command-registry-contract-pre-stage8.md](archive/command-registry-contract-pre-stage8.md)（2026-12-25 定盘）。
- 设计过程记录：[menu-orchestration-v3.md](archive/menu-orchestration-v3.md)、[menu-orchestration-v3-implementation-plan.md](archive/menu-orchestration-v3-implementation-plan.md)、[menu-orchestration-v4.md](archive/menu-orchestration-v4.md)（前端契约已被 §13.6 替代）、[menu-v5-manual-blueprint.md](archive/menu-v5-manual-blueprint.md)（人工同构与旧菜单清理收口）。
- 审计/蓝图：[drift-review-2026-12-22.md](archive/drift-review-2026-12-22.md)（防漂移复盘）、[reference-essence-audit-2026-12-22.md](archive/reference-essence-audit-2026-12-22.md)（三遍参考项目审计）、[search-evolution-vision.md](archive/search-evolution-vision.md)（长期演进蓝图，非实施承诺）。
- 2026-12-29 由「未分类」定类后归档：[collaboration-protocol.md](archive/collaboration-protocol.md)（协作协议原文，2026-12-23 已标历史存档）、[rankings-todo.md](archive/rankings-todo.md)（首页排行榜 TODO 记账；待办已全部 `[x]`，TD-002/TD-003 已关闭）。
- 2026-12-28 规则/状态板瘦身（逐字迁出，只读留档）：[agents-contracts-2026-12-28.md](archive/agents-contracts-2026-12-28.md)（`AGENTS.md` 原 §11–§18 契约正文）、[project-state-done-2026-12-28.md](archive/project-state-done-2026-12-28.md)（`PROJECT_STATE.md` 原「已完成（最近）」159 行流水）、[project-state-plans-2026-12-28.md](archive/project-state-plans-2026-12-28.md)（原「下一步修复目标」与「已确认架构方向」两节）。

## 覆盖关系速查（最新口径）

- **`command-subject-contract.md`（2026-12-29/30 已实施，§11 步骤 0–10 全完成）覆盖以下全部**：`bot-menu-contract.md`（`ButtonBinding::Page` / `MenuDoc` 页面树）、`command-registry-contract.md`（命令表迁 `commands/registry.rs`）、`body-template-contract.md`（页面正文改 flow 步骤文案）、`result-region-contract.md`（结果区 / `mi:` 令牌保留但不再由 MenuDoc 驱动）；`menu-brand-contract.md` 只剩品牌三字段 + 绑定链有效（`menu_revisions` 已删）。
- `result-region-contract.md`（Stage 9, 2026-12-27）覆盖 `bot-menu-contract.md` 旧口径：`r:` 刷新 / `a:` 直拼长载荷 / 41 动作 13 入口 / 旧导航语义。
- `docs/archive/stage9-result-region-plan-2026-12-26.md` 是 Stage 9 实施与验收记录，不改变契约边界。
- `command-registry-contract.md`、`body-template-contract.md` 已改标「Stage 9 当前口径」，与 `result-region-contract.md` 配套。
- `ads-contract.md` 自述与实测有明确偏离；以 `soso-ad-standard.md` + `ads-standard-refactor-plan.md` 为准，未验证项不得猜测补齐。
- `architecture-target.md` 是唯一总纲；`business-pipeline-coordination.md` 已登记为 `AGENTS.md` §3.1 硬约束。
- `docs/archive/capability-plugin-plan-2026-12-25.md` §13 最新验收口径指向 `docs/archive/stage8-contract-cleanup-2026-12-26.md`；`docs/archive/pipeline-rollout-plan.md` 已归档，现状以总纲 / GAP 审计 / `PROJECT_STATE.md` 为准。
