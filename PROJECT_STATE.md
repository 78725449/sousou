# Project State

> 状态板：当前阶段、本轮范围、未决决策、已知技术债、验证入口、下一步。
> 新会话/新代理接手顺序：个人规则 → 项目 `AGENTS.md` → 本文件 → 最近提交。

## 当前阶段

建设期（后台运营能力收敛 + 数据/状态契约统一）。

## 当前目标

- **长期架构**：见 `docs/architecture-target.md`。以领域模型为根、Pipeline 为执行编排、Adapter 为接入；从 Node 0 开始即按多节点可扩展设计（采集/索引/搜索/推荐/通知）。
- 后台四页（频道群组 / 内容索引 / 收录审核 / 处置风险）与四榜共用同一套状态、标记、单元格契约。
- 全局可见性状态只有两态：`已索引 / 已隐藏`；但主体总开关与单条索引开关分离，主体开关不覆盖单条状态。
- 管理后台是数据面：全量内容入库留痕；索引开关不锁死；四榜/质量评分本轮保持现状。
- 菜单三线（命令/动作/菜单 v5）阶段 0–9 已全部执行完毕（2026-12-27）；2026-12-29/30 又被「命令是主体」取代（见下）。新增功能 = `features/<domain>/` 注册原子动作 + `commands/<cmd>/` 加命令（§7 七步）。
- **Stage 9 结果区局部刷新、交互令牌与动作边界整改已完成（2026-12-27）**：结果区状态/局部刷新、`mi:` 交互令牌、动作 `binding_mode`、`Data.next_inputs` 分页、命令注册化与编辑器单一事实源已落地并通过 workspace 测试/门禁/Playwright 回归；详见 `docs/result-region-contract.md` 与 `docs/archive/stage9-result-region-plan-2026-12-26.md`。

## 已完成（最近）

> 2026-12-28 瘦身：原 159 行 / 52 KB 的逐条流水已整节迁到
> [`docs/archive/project-state-done-2026-12-28.md`](docs/archive/project-state-done-2026-12-28.md)（逐字留档）。
> 逐条细节看 `git log`；本文件只保留「现在是什么状态」。

- **2026-12-27** 菜单三线（命令 / 动作 / 菜单 v5）阶段 0–9 完成；Stage 9 结果区局部刷新、`mi:` 交互令牌、命令 26 条注册。
- **2026-12-27** 菜单 = 品牌落定（`menus` / `bot_menu_bindings`）；解析链唯一实现 `sousou_core::menu::resolve`。
- **2026-12-28** 存储按域拆（`storage/{pg,memory}/*`，21 域）；bot 大文件 5 个按概念拆；admin console 4 个 / crawler 4 个拆；`code-quality-standard` 补「拆分前三问」+「文件名不复述父路径」（标识符前缀不作硬规则，2026-12-28）。
- **2026-12-29/30** 「命令是主体」迁移全量完成（`command-subject-contract.md` §11 步骤 0–10）：`MenuDoc` 页面树 / `menu_revisions` / `PendingActionSessions` / `EntryTarget::Page` 已删；28 条命令走 flow（`commands/registry.rs`）；§13.3 后台接口 + §10 编排页；守卫 12 条 + 4 条新守卫；`ActionOutcome` 重定形中性变体（`Notice` / `NoticeThenPage` / `ReplaceText` / `DirectMessage`）。

## 下一步修复目标

> GAP R0–R5 与 RI-01~RI-08 已全部收口（2026-12-22~23）；逐条记录已迁到
> [`docs/archive/project-state-plans-2026-12-28.md`](docs/archive/project-state-plans-2026-12-28.md)。
> 剩余执行面只在 `docs/tech-debt.md` 与 `docs/architecture-target.md`。

**仍挂起（需用户拍板）**：风险预警算法插入点（TD-014）、子 Bot 渠道收益结算（TD-015）、
`env` 主 Bot `bot_name` getMe 落库、内容级审核（待定）、主体多维交叉评分（后续设计）。

## 已确认架构方向（2026-12-26；阶段 0–9 已完成）

> 展开版已迁到 [`docs/archive/project-state-plans-2026-12-28.md`](docs/archive/project-state-plans-2026-12-28.md)。
> 现行契约以 `docs/README.md` 的「现行契约」为准。

- **命令是主体**（2026-12-29/30，`command-subject-contract.md`）：命令注册表（`commands/registry.rs`，
  28 条）+ 流程骨架（`flows/`，代码真源）+ 动作注册表（`ActionRegistry` + `features/<domain>/` 原子动作）+
  编排三张表（`copy_override` / `nav_button` / `entry`，发布快照 `revision`）。
  新功能 = 加一个命令目录 + 注册表加一行（§7 七步）；屏幕由 flow 现场生成，不再有「页面」。
- **变量口径**：变量模板链（`VariableDef` / `VariableTemplate` / `ActionBindingMode`）已于 2026-12-30 退役（TD-026）；
  流程是代码声明的，不需要「结果区变量模板」。只剩 `core::body_vars` 的文案模板解析（通知模板用）。
- **业务代码落位**：`crates/sousou-bot/src/features/<domain>/`（原子动作 + 自带输入处理器）；
  `actions/` 放通用注册表与待续输入会话；`commands/<cmd>/` 放命令 + flow + copy。
- **存储**：`StorageRepository` 组合 21 个域子 trait（`traits/storage/*.rs`），`pg/` 与 `memory/` 按域同名镜像。

## 未决决策

- 内容级审核是否现在做（涉及 `indexed_documents` 增内容审核状态 / 或复用 `admission_reviews` 之外的新事实源；属结构改，需先给方案）。

> 已确认：榜单默认状态为「全部状态」（非未决）。

## 已知技术债 / 已知缺口（最新核对 2026-12-22）

- ~~审核通过/驳回没有回推提交人~~（已补：通知层）。
- ~~`user_bans` 只写不读~~（已补：Bot/MiniApp 入口统一闸门）。
- 风险预警 `risk_warning` 事件只有种子数据，无算法触发（TD-014）。
- 子 Bot 渠道收益/`total_queries` 未汇总、BOT 列表无渠道收益列（TD-015）。
- `tg_users` 只有用户下次与 Bot/MiniApp 交互才写入昵称；历史用户回退 UID。
- env 主 Bot 的 `bot_name` 为空（渠道昵称列回退 `@username`）。
- 评分体系暂保持现状：`content_quality` / 四榜使用既有算法；主体多维交叉评分待后续设计（用户 2026-12-21 明确本轮不动）。
- 子 Bot 渠道收益分成挂起（TD-015），后续再做。
- 架构缺口：已统一列入 `docs/archive/architecture-gap-audit-2026-12-22.md` 的 28 项 GAP（R0–R5），本文件不再维护第二份架构缺口清单；本节只保留运行类技术债与待拍板项。

## 下一步深研待核

- **命令是主体（2026-12-30 现状）**：新增业务功能 = 在 `features/<domain>/` 注册动作 + 加一个命令目录（`commands/<cmd>/`：`command()` + `flow()` + `copy()`）+ `commands/registry.rs` 加一行。编排只能改「覆盖文案 / 导航按钮 / 入口 / 启动编排」（`/api/admin/menus/{id}/...`，§13.3）；发布前按 flow 的 steps 校验覆盖键（§6 约束 15）。
- **四榜两套消费口径核对**：后台四榜 = 频道群组 / 内容索引数据面直读（`peers/manage`、`collection-items`），Bot/MiniApp = `ranking_snapshots` 算法快照；深研榜单链路时核对状态过滤、只读列与排序定义不漂移，并补一致性验证。
- **拆分**：按 `docs/code-quality-standard.md` §5.3 拆分三问判断（≥2 个可独立命名的概念才拆；**行数不是拆分依据**）。大文件候选见 `docs/tech-debt.md`。

## 验证入口

```bash
cargo check --workspace
cargo test --workspace
node --check crates/sousou-admin/src/admin/admin.js
# 模块化后台还需逐个检查 admin/js/**/*.js（node --experimental-default-type=module --check）
cargo build -p sousou-server   # 前端 include_str! 嵌入，改 admin.js 必须重建并重启
```

本地服务：`PORT=18088 target/debug/sousou.exe`；健康检查 `GET /api/health`；后台接口需 `x-admin-token`。

## 最后更新

2026-12-30
