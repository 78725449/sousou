# PROJECT_STATE 已收口计划存档（2026-12-28 瘦身迁出）

> 来源：`PROJECT_STATE.md` 的「下一步修复目标（2026-12-22 架构偏差排查后重排）」与
> 「已确认架构方向（2026-12-26；阶段 0–9 已完成）」两节（逐字保留）。
> 两节内容**已全部完成**（GAP R0–R5 / RI-01~RI-08 / 阶段 0–9），只剩「仍挂起」清单还在状态板里没有迁走。
> 现行状态以 `PROJECT_STATE.md`、`docs/architecture-target.md` 为准。

---

## 下一步修复目标（2026-12-22 架构偏差排查后重排）

> 唯一依据：`docs/architecture-gap-audit-2026-12-22.md`（原 28 项 GAP，已完成）；2026-12-23 起新增 `docs/reference-inspiration-plan-2026-12-23.md`（RI-01~RI-08 全部完成；不改变既有评分/交互基线）。阶段 0–6 状态以总纲 §6 为准；本列表取代旧的阶段 7 清单。

0. **已冻结前提**：`docs/architecture-target.md` 为唯一总纲；唯一实现、不留平行兼容；用户面交互契约与星索式直链不变；评分公式本轮不动。
1. ✅ **R0 · 标注层收口（2026-12-22 已完成，GAP-A01~A07）**：GAP-A01~A07 —— 人工优先守卫；AI / 人工 source 修正与 peer 标注写入；徽章读同一事实源；事实字段移出标注表 + 批量写 + 一次规则计算；投影接入既有过滤 / 分面；人工改标注刷新投影；五类内容适配器 + SubjectProfiler；版本化重打。
2. **R1 · 索引与搜索内核（P0-1→P0-2→P0-3）**：GAP-B01~B05 —— SplitMetadata + 共享 Catalog、IndexWriter / IndexReader 端口；SearchPlan / SearchCoordinator / LeafSearcher 本地 fan-out + 查询快照 + 版本化游标 + 删除宽限期（Bot / MiniApp / 接口一次切换，不留 page 双轨）；按资源分池预算 + QueryCost + QualityFactor（先观测后阈值，不做全局搜索总闸）+ 查询向量 single-flight。**当前进度：B01/B02/B03/B04/B05/B06 全部已完成。**
3. **R2 · 采集适配器与主体增量（业务线，可与 R1 并行）**：GAP-D01~D04 —— `SourceAdapter` + 注册表（现有 WebMirror / MTProto / 用户提交 / 雪球 / 相似频道入 adapter；补关键词采集 / 第三方搜索群 / Bot；清理 admin.js 孤儿标签）；`SubjectCollector` + Bot 管理员权限快照 + `channel_post` / 群消息采集 + F 后增量监听 + 权限丢失停采；共享 `RateLimitBudget` / `TaskLease` 类型化、角色配置化；入库 `DocProcessor` 模块化。**当前进度：D01 数据源与抓取通道、D02、D03、D04 已完成。**
4. **R3 · 策略与反馈（P0-5→P0-6，依赖 R0 / R1）**：GAP-C01~C05 —— Visibility Policy Engine（Allow / Hide / Downrank / Label / AgeGate + reason_codes，SafetySentinel 硬前置）；Served 独立层 + 去重 / 疲劳 / debunch / 探索 / 固定位；MiniApp 发现页与日报回写；发现页显式降级；热词分类不再由首条结果决定。**当前进度：C01、C02、C03、C04、C05 全部已完成。**
5. **R4 · 索引能力与发布可观测（P0-7→P0-8）**：GAP-B06~B07 —— fast field 补全并服务既有筛选 / 分面（不新增 UI）；phrase / exclude / range / facet 聚合；time-to-search、阶段指标、原子发布 + 发布锁。**当前进度：B06 与 B07 全部已完成（fast field/查询与 facet + 发布锁 + 原子 checkpoint/指标 + time-to-search + 后台总览）。**
6. **R5 · 结构债（P1/P2，随改动收口）**：GAP-E01~E05 —— 搜索 / 发现共享 Pipeline / ProductSurface（按真实变体抽象）；SideEffect 异步；大文件分层拆解；通知资格链；文档状态与孤儿文案核对。**当前进度：E01 ProductSurface / 共享配置、E02 SideEffect、E03 大文件分层拆解、E04 通知资格链、E05 文档与孤儿文案均已完成。**
7. **仍挂起（需用户拍板）**：风险预警算法插入点（TD-014）、子 Bot 渠道收益结算（TD-015）、`env` 主 Bot `bot_name` getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。
8. ✅ **参考项目启发后续计划（2026-12-23 采纳；RI-01~RI-08 全部完成）**：按 `docs/reference-inspiration-plan-2026-12-23.md` 执行，建议顺序 RI-01（入口链接归一化/多候选扇出）→ RI-08 ✅（配置核对、事件口径拆分与 MiniApp `miniapp_result_open` 上报均已完成）→ RI-02 ✅（适配器健康与熔断契约，已完成）→ RI-03 ✅（增量同步缺口回填与变更缓冲，已完成）→ RI-04 ✅（AnalyzerProfile 多语言分词适配器，实验 profile 已落地，默认未切换）→ RI-05 ✅（主体级索引统计与对账，只读边界已落地）→ RI-06 ✅（供需趋势指标与 TermGroup 词族，只读分析边界已落地）→ RI-07 ✅（短消息打分对照实验离线完成，默认 ScoringPolicy 未改）。不改变 `video` 基线、默认评分、用户面交互与星索式直链；不重复已有 `bot_jobs`/租约/发布锁/`QueryParser`/共享 catalog/快照游标；普通 Bot 直链不改中转；每项开工前补实际影响面与验收。

## 已确认架构方向（2026-12-26；阶段 0–9 已完成）

- **菜单三层模型定盘**：命令注册表是入口唯一实现（只声明命令作用域与目标，不实现业务）；动作注册表是 API 与业务能力唯一实现（输入/输出/执行器/副作用/必要约束；旧“能力注册表”称谓废弃）；菜单编排 `MenuDoc` 只把动作、变量、页面装配为消息、正文与按钮树。命令和按钮都只是触发器，必须落到同一个动作执行器；API 不直接决定页面与按钮。详见 `docs/capability-plugin-plan-2026-12-25.md` §13。
- **变量与按钮口径**：动态变量是动作输出的投影/模板，不是能力本身；反查要分生产者（哪些动作输出它，决定来源/刷新）和消费者（哪些动作接收它的当前项字段，决定可绑定按钮）。按钮只绑定一个单一效果（一次动作调用或一个编排目标）；返回/退出/页面入口是编排目标关系，不是系统动作。运行时数据只填已声明模板，不运行时注册动作。
- **阶段 0 前历史事实（已整改）**：菜单按钮已能触发 3 条真实输入态（自定义充值金额、申请提现、广告位下单向导）；另有 `/submit`、`/report`、Token 克隆 3 条非菜单输入管线；`system.prompt_input` 只是未接通占位（快照 0 个）；动作并非全是查表，存在写库、支付、订单、余额冻结、外部 API 等副作用；`me.recharge / ads.center / ads.keyword / wallet.withdraw` 仍为多分支大动作，`dispatch.rs` 手写分发、`menu_data.rs` 硬编码映射、`ButtonSource`/`button_registry.rs` 静态分类仍待清理。
- **整改原则**：不重写大爆炸；先动作注册表 + 单条纵线（建议先 `wallet.withdraw`，再 `me.recharge`），再统一输入会话运行时（不设声明式 `input_flow` 字段）、命令/动作对齐、变量/按钮绑定、预览切换，逐块删旧分支；旧路径不长期并存。
- **代码组织与存储规范（2026-12-26 已确认）**：业务代码按领域统一放 `crates/sousou-bot/src/features/<domain>/`，同域放命令入口、原子动作、变量投影、数据读取与动作自带输入处理器；通用动作注册表和待续输入会话放 `actions/`，通用菜单引擎放 `menu/`；菜单实例只存数据库 `MenuDoc`（`bot_menus` / `bot_menu_revisions`），不在模块目录写默认菜单或页面（不建 `features/*/menu.rs`）。详见 `docs/capability-plugin-plan-2026-12-25.md` §13.4。
- **三线治理执行方案（2026-12-26 已落盘；2026-12-27 已完成）**：命令线唯一入口、纯路由；动作线唯一 `ActionRegistry` + 原子动作，拆分 `me.recharge / ads.center / ads.keyword / wallet.withdraw` 等；菜单线只做绑定与渲染，删除 `menu_data / button_registry` 及 `ActionVerb`/`ButtonSource` 冗余；旧壳 `catalog.rs / dispatch.rs / menu_data.rs / menu/modules/ / button_registry.rs / PromptSpec / InputKind / PromptInput` 按纵线迁完即删，并加结构门禁与持久化迁移。详见 `docs/capability-plugin-plan-2026-12-25.md` §13.5。
- **前端菜单编排整改方案（2026-12-26 已落盘；2026-12-27 已完成）**：严格按 §13.5 三线契约整改；一命令一消息页由手机右键“引用回复”创建，追加回复为运行时响应不入左树；每页 `📄正文` 与按钮同级，按钮前缀固定 `页面· / 动作· / 变量· / 链接·`；右侧为 `按钮名 + 触发（页面/动作/链接）+ 同名选择器`，动作选定即完成触发、无第二层参数，变量仅由手机右键 `内联变量` 创建；页面可多引用/互指、不可自指，跨命令页面引用只按显式页面目标导航无隐式返回栈，左树遇环停止展开并可点击聚焦；删除旧 `button_registry`/`node.source`/`ActionVerb` 分支。详见 `docs/capability-plugin-plan-2026-12-25.md` §13.6。
- **阶段 0 契约冻结与复核完成（2026-12-26）**：新增 `sousou-core/src/ids.rs`、`src/action/{mod,entrypoint,variable,catalog}.rs`、`src/menu/contract.rs` 与 Stage-0 fixtures / 迁移矩阵；覆盖旧 130 页 / 385 节点 / 236 动作 / 43 命令 / 19 变量模板 / 61 页面变量，`unmapped=0`；复核补齐 `VariableTemplate.label_field`、变量字段类型/模板输入来源校验、变量按钮必须落在已插入该变量的页面；契约测试 `action::` 11、`menu::contract` 5、`stage0_contracts` 6、核心 116 lib 全通过，`cargo check --workspace` 通过；结论：无阻塞契约缺口。详见 `docs/menu-contract-freeze-2026-12-26.md`。下一步进入阶段 1（ActionRegistry + features 骨架 + `features/wallet` 纵线；最低骨架已建立，尚未注册 handler）。

