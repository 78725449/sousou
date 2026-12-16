# 技术债清单（Tech Debt Register）

> 记录已知但暂缓的适配项；每条包含 ID、状态、影响、后续处理方向。

## TD-001 审核队列 BOT 能力 vs 榜单「收益功能」能力未统一

- **状态**：待适配（后期补齐）；当前「收益功能」列先复用 `submission_capabilities()` 并按 key 临时筛选 5 项（自荐/定时广告/置顶广告/互推/助力）
- **发现时间**：2026-12-16
- **位置**：收录管理 → 审核队列 BOT 列（`console.rs::submission_capabilities`）；榜单管理 → 四榜「BOT 列」与「收益功能列」（`crates/sousou-admin/src/admin/admin.js`）
- **现状**：
  - 审核队列 BOT 列下方挂的是机器人能力（当前 8 项：群内搜索、自荐、定时广告、欢迎语、入群验证、置顶广告、互推、助力），来源 `group_settings.capabilities` + `self_promo_enabled` + `timed_ads` + `welcome_config` + `captcha_enabled`。
  - 榜单管理的 BOT 列沿用同一能力展示，同时新增「收益功能」列，需要列出所有能为其带来收入的功能开启情况。
  - 两套语义（机器人能力 / 变现能力）目前没有统一的能力字典、字段映射和收益功能清单。
- **影响**：四榜「BOT」「收益功能」列无法可靠区分运营能力与变现能力；可能出现同一能力重复或遗漏。
- **处理方向**：
  1. 抽出统一能力字典（key / 名称 / 类别：机器人能力 / 变现能力 / 增长能力）。
  2. 明确「收益功能」清单（如自荐、互推、置顶广告、定时广告、助力、拉新推送等）与收益归因字段。
  3. 审核队列与四榜共用同一能力接口，不再各写一份列表。
- **关联契约**：`docs/ranking-board-contract.md`

## TD-002 `ranking_entries` 缺少四榜新列的数据字段/聚合查询

- **状态**：后台列表已适配（2026-12-16：`admin_list_ranking_entries` 按 target 实时回查 peer/settings 并 enrich）；快照/公开榜单仍未固化，后续按需补齐
- **位置**：`ranking_entries`（`0021_ranking_entries.sql` / `RankingEntry`）；`admin_list_ranking_entries`、`public_rankings`
- **现状**：条目只有 `def_key / target / title / kind / sort / pinned / hidden / score / meta`。四榜新列需要的 BOT、人数、质量/活跃、受益人、收益功能、来源频道/群组、类型都需要按 `target` 回查 `tg_peers` / `group_settings` / `indexed_documents` 或写入快照。
- **影响**：四榜页面目前无法直接渲染新列表。
- **处理方向**：后台 `admin_list_ranking_entries` 已实时 enrich（peer、BOT 能力、人数、质量/活跃、受益人、收益功能、视频来源 peer）；后续如需高性能可改为批量查询或固化进 `ranking_snapshots`。

## TD-003 四榜算法/指标口径尚未落地

- **状态**：待适配（算法后置）
- **位置**：`console.rs::recompute_rankings_admin`、`ranking_defs.metric`
- **现状**：当前 `ranking_defs` 种子 `metric = manual`，`recompute_rankings_admin` 只有简单排序（most_active/hot_updating/default）；四榜口径（频道：更新+质量；群组：活跃+在线；视频：内容质量+互动；新秀：收录时间窗+评级）只在 `docs/ranking-algorithms-design.md` 设计，未实现与定时调度。
- **影响**：质量 / 活跃列与榜单默认排序无法自动产出，只能依赖人工条目。
- **处理方向**：按 `docs/ranking-algorithms-design.md` 实现评分与定时重算，并把结果写入 `ranking_entries.score` 与 `ranking_snapshots.items`。

## TD-004 榜单「受益人」的收益归属映射未完整实现

- **状态**：待确认/待适配
- **位置**：`group_settings.owner_tg_uid`、提交收录人 `submitted_by`
- **现状**：频道主/群主字段存在（`owner_tg_uid`），但收益归属（如提交人、群主、互推受益人）在不同榜单类型下口径尚未最终确认；视频榜需通过来源频道/群组映射受益人。
- **处理方向**：确认受益人优先级（频道主/群主 > 提交人？）并在榜单 enrichment 中统一输出。
