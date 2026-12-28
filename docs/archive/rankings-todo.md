# 首页排行榜（记账 / TODO）

> 状态：**历史存档（2026-12-29 由 `docs/` 根移入）**。本文是 2026-12-16 的首页排行榜 TODO 记账；
> 待办已全部 `[x]`，TD-002 / TD-003 已关闭。现行口径见 `docs/ranking-board-contract.md` 与
> `docs/ranking-algorithms-design.md`。

## 首页容器

搜索框下方容器恢复为 5 个入口，顺序与标题：

1. 🔥热搜
2. ⭐新秀
3. 🏆频道
4. 🏆群组
5. 🏆视频

热搜时间窗（今天 / 近三天 / 近七天 / 近一月 / 近三月）收敛到「🔥 正在发生」卡片标题右侧的单按钮下拉容器中。

## 榜单与显示条件（待实现）

- 🏆 频道排行榜：频道更新且数据达标。
- 🏆 群组排行榜：群组活跃度数据达标。
- 🏆 视频排行榜：所属群组/频道的数据达标。
- ⭐ 新秀排行榜：新秀评级达标（具体口径待定）。

「达标」由后续评级算法定义；排行榜定时根据真实数据计算并刷新快照，未达标的对象不上榜。

## 当前实现状态

- 首页 5 个标签及卡片标题已恢复：频道/群组/视频/新秀分别显示 🏆 频道排行榜 / 🏆 群组排行榜 / 🏆 视频排行榜 / ⭐ 新秀排行榜。
- 后台新增一级导航 **榜单管理**（与热搜管理平级；新秀榜 / 群组榜 / 频道榜 / 视频榜）：可人工创建条目、上下调整排序、置顶/隐藏、删除；数据落在 `ranking_entries`（迁移 `0021_ranking_entries.sql`）。
- 公开 `GET /api/rankings` 会在每个榜单的 `entries` 字段附带人工条目（隐藏的不返回），供 Miniapp 在算法落地前展示。
- 默认排序规则（架构已定）：`pinned` 优先 → 手动 `sort`（>0）→ 算法 `score` 降序。算法后置：由计算任务写入 `ranking_entries.score` 与 `ranking_snapshots.items`。
- 评级算法、达标阈值、定时计算任务已落地（2026-12-16，见 `ranking-algorithms-design.md` 第 7 节）；四榜后台列表由 `recompute_rankings` 同步算法条目。

## 算法口径（已设计，待实现）

四榜的指标口径、参考项目对照与可落地公式见 [`ranking-algorithms-design.md`](../ranking-algorithms-design.md)：
频道榜（更新+质量）、群组榜（活跃+在线）、视频榜（内容质量+互动）、新秀榜（收录时间窗+评级）。

## 待办（挂起）

- [x] 调研参考项目里的频道/群组/视频评级、活跃度、质量分算法，确定口径。
- [x] 定义四类榜单的达标阈值、时间衰减与防刷规则（`sousou-algo/src/rankings.rs`）。
- [x] 定时任务（600s）与手动重算：写 `ranking_entries.score` + `ranking_snapshots`（`console::recompute_rankings`）。
- [x] 首页榜单标签读取快照数据并替换当前空态（`/api/rankings` 快照已由算法产出）。
- [x] 新秀榜对象：窗口内首次收录（`MIN(indexed_at)`）的频道/群组；窗口 30 天（可配 `window_days`）。
- [x] Bot 端群频道榜与首页榜单共用同一份 `ranking_snapshots` 数据。

## 可复用的现有基础

- 表：`ranking_defs`、`ranking_snapshots`（`0017_menu_rankings.sql`）与 `ranking_entries`（`0021_ranking_entries.sql`）。
- 接口：`GET /api/rankings`、管理后台榜单重算接口。
- 现有指标占位：`most_active`、`hot_updating`、`new_quality`，仅基于 `tg_peers` 的简单排序，尚未实现达标评级与视频榜。
## 四榜后台列表列契约（2026-12-16 设计锁定）

见 [`ranking-board-contract.md`](../ranking-board-contract.md)：通用列为 资源 / BOT / 人数 / 质量（频道）或活跃（群组）/ 受益人 / 收益功能；新秀榜资源后增加类型（频道/群组），视频榜资源后增加来源频道/群组。

相关能力适配技术债见 [`tech-debt.md`](../tech-debt.md)（TD-001 审核队列 BOT 能力与榜单收益功能未统一；TD-002 榜单新列缺少 enrich；TD-003 四榜算法未落地；TD-004 受益人映射待确认）。
