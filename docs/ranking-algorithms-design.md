# 四榜算法设计（参考项目对照 + 建议口径）

> 状态：**现行口径（四榜公式与门槛）**，2026-12-29 补状态行。第 2 节是设计公式，第 7 节是已落地实现
> （`sousou-algo/src/rankings.rs`、`console::recompute_rankings`、600s 调度）；两者冲突以第 7 节为准。
> 目标：频道榜（更新+质量）、群组榜（活跃+在线）、视频榜（内容质量+互动）、新秀榜（收录时间窗+评级）。

## 1. 参考项目里到底有什么

### 1.1 kbindex（重点对照）

- 表结构 `fa_group`：`group_count`（成员数）、`searchcount`（群被搜索次数）、`addtime/updatetime`、`group_status`、`istop`；**没有在线人数、活跃用户、质量分**。
- `fa_keyword`：`sea`（关键词被搜索次数）、`money`（购买金额）。
- `fa_weight`：`payadv`（购买广告排序）、`sort`（人工排序）、`keyword_id/group_id`。
- 搜索排序（`application/api/controller/Group.php`）：
  - 命中关键词：`ORDER BY fa_weight.payadv DESC, fa_weight.sort DESC`（付费+人工优先）；
  - 未命中关键词：`group_nick LIKE '%key%' ORDER BY group_id DESC`（最新优先）。
- 搜索计数：`fa_keyword.sea +1`（每次搜索）；展示时显示 `group_count`（成员数），`Funpages.php` 还展示群 `searchcount`、关键词 `sea/weightcount/weightadv`。
- 结论：**kbindex 的“算法”= 付费权重 + 人工排序 + 最新入库 + 成员数 + 搜索热度**，没有活跃/质量模型。它可以作为“商业排序层（paid/sort）”和“热度计数”的参照，但不足以支撑我们的四个榜。

### 1.2 timi（多维度评分体系，只有 schema 没有实现）

`telegram-bot-services/management-service/migrations/telegram_index_collection.md` 定义：

| 字段 | 权重 |
| --- | --- |
| overall_score | 1.0 |
| popularity_score | 0.3 |
| activity_score | 0.25 |
| content_score | 0.2 |
| relevance_score | 0.15 |
| authority_score | 0.1 |

并预留 `members_count / active_members / online_count / last_activity / message_count / avg_message_per_day / growth_rate / content_quality(1-5)`。
结论：**权重结构可直接借**，但它是空表设计，公式要我们自己补。

### 1.3 itboy / osiris（极简榜）

- itboy `server/internal/app/bot.go`：`SELECT ... FROM ts_resources WHERE status='published' AND type IN('group','channel') AND members>0 ORDER BY members DESC,id DESC LIMIT 10`（纯成员数）。
- osiris `lib/gpindex_common.js`：sortFunc = `member_count / id / title` 的升/降序。
结论：只能作为冷启动兜底，不适合做质量榜。

### 1.4 tg-directory-bot（活跃统计口径可借）

- `storage.py group_speaker_ranking`：按 `group_activity_users` 统计**周期内每人消息数**、`last_seen_at`，按 `period_messages DESC` 排行。
- 群组统计模板展示：`today_messages`（今日消息）、`today_active`（今日活跃用户，按人去重）、`blocked_count`。
- `search_keyword_rankings`：热搜按 `COUNT(*) searches`、`COUNT(DISTINCT user_id) unique_users`、`last_searched_at` 排序。
结论：**“活跃”应是去重活跃用户 + 消息量 + 最近活跃，而不是总成员数**；热搜同理看搜索次数与去重人数。

### 1.5 我们自己的 PJBL/sousou（已有可直接复用的公式）

- `sousou-algo/src/quality.rs::content_quality`：
  - 频道互动 = `log10(views/members)` 归一（1%→0，10%→0.5，100%→1）；
  - 群组互动 = `log10(online/members)` 归一（1%→0.33，5%→0.8，10%→1）；
  - 规模先验 `audience_prior = clamp((log10(members+1)-2)/4, 0, 1)`；
  - 更新：≤7天 1.0 / ≤30天 0.8 / ≤90天 0.5 / ≤180天 0.25 / 更久 0.05；
  - 内容实质率 = `substantive/posts`；
  - 站内 CTR 贝叶斯平滑 `(clicks+1)/(impressions+30)`；
  - 上述已知信号的加权平均；死号/买粉/关键词堆砌封顶 0.15。
- `sousou-algo/src/tgcred.rs`：
  - `audience_prior` 同上；
  - 群组 `0.45 + 2.5*online_ratio + 2.0*active_posters_ratio`（clamp 0.2..1）；
  - 频道 `0.35 + min(2.2*view_ratio, 0.65)`；买粉阈值 `members≥5000 && views/members<0.008` → 0.15。
- `sousou-algo/src/video_vertical.rs::evaluate_video_quality`：
  - 直链 +0.20；时长 ≥40min +0.45 / ≥15min +0.35 / ≥5min +0.18；体积 ≥500MB +0.12 / ≥120MB +0.08；高清 +0.13；中字 +0.10；
  - 诱饵/短预告判定（<65s 且含 VIP 诱饵词）。
- `sousou-algo/src/pipeline/`（2026-12-28 按 `code-quality-standard.md` §3.5 拆分；原 `pipeline.rs`）：
  - 互动分量 `[ln(views+1)/12 + ln(forwards+1)/10 + ln(members+1)/14]/3`；
  - 新鲜度 `exp(-ln2/half_life * age_hours)`；
  - 贝叶斯 CTR `(clicks+20*0.04)/(impressions+20)`。

## 2. 四榜建议公式（先可解释，后调参）

统一约定：

- 所有子分归一化到 `[0,1]`；
- 先过硬门槛（安全、状态、买粉/僵尸、未成年红线）；
- 排序：`pinned` → 人工 `sort` → 算法 `score`（与现有 `ranking_entries` 架构一致）。

### 2.1 频道榜：更新 + 质量

```
Q = 0.80 * content_quality + 0.20 * tgcred_score      // 质量
U = exp(-ln2 * idle_hours / 72)                        // 更新，半衰期 72h
score = 0.60 * Q + 0.40 * U
```

- 门槛：`peer_type=channel`、`status=active`、非买粉（`members≥5000 && views/members<0.005` 直接剔除）、TGCred 非高仿。
- 加分项（可选）：站内 CTR 已包含在 `content_quality`。
- 参考：kbindex 的“最新优先/付费排序”只保留为人工层；质量层来自我们的 `content_quality`。

### 2.2 群组榜：活跃 + 在线

```
O = clamp((log10(max(online_ratio,1e-4)) + 2.5) / 1.5, 0, 1)   // 1%→0.33, 5%→0.80, 10%→1
P = clamp((log10(max(active_posters_ratio,1e-4)) + 2.0) / 1.5, 0, 1)
A = 0.6 * P + 0.4 * clamp(today_messages / max(members,1) / 0.05, 0, 1)  // 5% 人均日发言=满
score = 0.50 * O + 0.35 * A + 0.15 * exp(-ln2 * idle_hours / 168)        // 最近活跃半衰期 7d
```

- 门槛：`peer_type in (group, forum)`、`members≥50`、非僵尸（`members≥5000 && online_ratio<0.003 && active_posters_ratio<0.002` 剔除）。
- 数据来源：`tg_peers.online_count / member_count / active_posters_ratio / last_message_at`，群内消息计数由 Bot 群管模块按日聚合（参考 tg-directory-bot 的 `today_messages/today_active`）。
- 参考：tg-directory-bot 的去重活跃用户+消息量；timi 的 `activity_score` 权重 0.25。

### 2.3 视频榜：内容质量 + 互动

```
V = evaluate_video_quality(...)                        // 0..1
E = clamp([ln(views+1)/12 + ln(forwards+1)/10 + ln(clicks+1)/8] / 3, 0, 1)
score = 0.60 * V + 0.40 * E
```

- 门槛：`doc_kind=video`、非 `is_bait_clip`、安全审核通过；`is_short_preview` 降权 30% 或直接不入榜（建议 <90s 不入榜）。
- 参考：timi `content_score 0.2 + popularity 0.3`；我们的视频质量与 pipeline 互动公式已实现。
- 后续可加“完播/点击率”作为 E 的权重项，但先不加。

### 2.4 新秀榜：收录时间窗 + 评级

```
T = clamp(1 - age_days / 30, 0, 1)                    // 30 天窗口，线性衰减
R = 0.70 * content_quality + 0.30 * tgcred_score      // 评级
score = 0.40 * T + 0.60 * R
```

- 门槛：仅 `tg_peers.tier = F`（全量收录·新秀扶持期）且 `tier_since`（进入 F 的时间）在 30 天窗口内；`members≥50`（群）/`members≥100`（频道）；E 已毕业、G 关键词线索、D 均不入新秀榜。
- 排序并列时按 `tier_since DESC`；F 满 30 天后由 `expire_newcomer_tiers` 自动升为 E。
- 参考：kbindex 的“最新入库”（`group_id DESC`）+ timi 的 `authority_score`。

## 3. 算法输出与现有架构的衔接

- 计算任务读取 `tg_peers`、`content_stats`、`search_logs`、`indexed_documents` 的统计字段；
- 写入两种结果：
  1. `ranking_entries.score`（对已经存在的榜单条目；包括人工创建的条目）；
  2. `ranking_snapshots.items`（完整榜单快照，供 Bot `/rank`、Miniapp 首页、公开 API 使用）。
- 排序优先级保持：`pinned` → 手动 `sort` → `score`。
- 建议新增字段（实施算法时一并做）：`ranking_entries.source`（manual/algorithm）、`computed_at`，以区分人工条目与算法产出；迁移编号从 `0022` 开始。
- 刷新频率建议：频道/群组每 6 小时，视频每 1 小时，新秀每日一次；安全下架立即剔除。

## 4. 反作弊与冷启动

- 买粉频道：`members≥5000 && views/members<0.005` → 封顶/剔除（已有）。
- 僵尸群：`members≥5000 && online_ratio<0.003 && active_posters_ratio<0.002` → 剔除（已有）。
- 关键词堆砌简介：`is_keyword_stuffed` → 质量封顶（已有）。
- 视频诱饵：`is_bait_clip` 直接剔除；短预告降权。
- 新秀：低于门槛不展示；同一运营者短时间内批量入库的相似频道可加“同指纹去重”（`operator_fingerprint` 已存在）。
- 冷启动：若某榜无算法数据，先展示人工条目（现有 `ranking_entries`）；若仍为空，返回空态而不是假数据。

## 5. 参考文件索引

- kbindex：`index.sql`（fa_group/fa_keyword/fa_weight）、`application/api/controller/Group.php`、`application/api/controller/Keyword.php`、`public/bot/app/controller/Funpages.php`
- timi：`telegram-bot-services/management-service/migrations/telegram_index_collection.md`
- itboy：`server/internal/app/bot.go`
- osiris：`lib/gpindex_common.js`
- tg-directory-bot：`tg_directory_bot/storage.py`（group_speaker_ranking / search_keyword_rankings）、`templates/groups.html`
- 我们自己的算法：`crates/sousou-algo/src/quality.rs`、`tgcred.rs`、`video_vertical.rs`、`pipeline/`

## 6. 已落地（0022 收录管理）

- 权重配置存 `app_settings.ranking_weights`，后台「运维管理 → 规则中心 → 收录规则」可改四榜分项权重与准入门槛。
- 审核通过时按当前权重计算 `ranking_entries.score`，并用 `meta.source=algorithm`、`submission_id`、`scope=peer/peer_video` 标识来源；人工条目不会被覆盖。
- `migrations/0047_admission_review.sql` 收敛为 `admission_reviews` 唯一审核事实源与 `group_settings.bot_is_admin`。

## 7. 已落地（2026-12-16：四榜评分 + 定时重算）

- **算法文件**：`sousou/crates/sousou-algo/src/rankings.rs`（纯函数 + 单元测试）
  - `evaluate_channel` / `evaluate_group` / `evaluate_video` / `evaluate_newcomer` 返回 `BoardEval { score, qualified }`。
  - **2026-12-17 起资源展示档位改为生命周期**：G（浅收录）/ F（全量收录·新秀扶持 30 天）/ E（新秀期满·智能推荐准入）/ D（预留·顶级位次扶持）。原 A–E 质量评级停用，A/B/C 预留给广告档位；数值 `score` 继续用于榜内排序。
  - 权重与门槛来自 `app_settings.ranking_weights`（后台「运维管理 → 规则中心 → 收录规则」仍可调）；默认值与 0021 种子一致。
- **实际公式口径**（与第 2 节一致，按可配置权重执行）：
  - 频道：`Q=(1-tgcred_share)*content_quality + tgcred_share*tgcred`，`U=exp(-ln2*idle/72h)`，`score=quality*Q+freshness*U`；gate：channel / active / 非高仿 / 成员 ≥ `channel_min_members` / `content_quality≥0.20` / 综合 ≥0.20。
  - 群组：`O` 在线率对数归一，`P` 活跃发言占比对数归一，`M=daily_posts/members/0.05`，`A=0.6P+0.4M`，`score=online*O+activity*A+freshness*U`；gate：group|forum / active / 非高仿 / 成员 ≥ `group_min_members` / 非僵尸群（成员≥5000 且在线<0.3% 且活跃发言<0.2%）/ 综合 ≥0.20。
  - 视频：`V=evaluate_video_quality`，`E=(ln(views+1)/12+ln(forwards+1)/10+ln(clicks+1)/8)/3`，`score=quality*V+engagement*E`；`is_short_preview`（<90s）综合分 ×0.7；gate：video / 非 `is_bait_clip` / 来源 peer active 非高仿且内容质量 ≥0.20 / 综合 ≥0.20。
  - 新秀：`T=clamp(1-age_days/window_days)`（从进入 F 档的 `tier_since` 起算），`R=(1-tgcred_share)*content_quality+tgcred_share*tgcred`，`score=recency*T+quality*R`；gate：F 档且在窗口内 / channel|group|forum / 已索引 / 非高仿 / 成员 ≥ `newcomer_min_members` / `content_quality≥0.20` / 综合 ≥0.20。
  - 群组 `daily_posts` 用 Bot 群管 `group_events` 的「今日真实消息数」（`count_group_messages_since`，C-4）；未接入群管/无计数时回退最近 3 天 `peer_window_stats.posts / 3` 的代理。
  - 频道/群组/视频榜只允许已评级档（G/F/E/D）；空评级（未收录）不进入任何算法榜单。新秀榜只收 F 档且在 30 天窗口内。
- **重算与落盘**：`sousou-admin::console::recompute_rankings(&AdminState)`
  1. 先执行 `expire_newcomer_tiers`（F 满 30 天自动 E）；读取 `tg_peers`、`peer_content_stats`、`peer_window_stats(3d)`、最近 2000 条视频文档（有界候选窗口，TD-006）。新秀不再读取 `peer_first_indexed`。
  2. 对四榜分别评分、排序（`score DESC`，并列按指标分量/时间/ID）。
  3. 同步 `ranking_entries`：`meta.source="algorithm"` 的条目 upsert score/title/meta；**人工条目（非 algorithm）保持原样**；不再在榜上的非 hidden 算法条目被清理。
  4. 生成 `ranking_snapshots.items`：按最终条目顺序（pinned → 人工 sort → 算法 score）输出；快照与后台四榜列表都排除 `hidden` 条目。
  5. 每条包含 `rank / title / username / member_count / avg_views / score / grade ...`，视频条目额外含 `doc_id / url / source_peer_*`，保持 Bot `/rank` 与 MiniApp `feed.js` 兼容。
- **下架持久化**：后台「下架」算法条目写 `hidden=true` + `meta.dismissed`（软下架），后续重算跳过它并在快照中排除；人工条目仍是直接删除。人工重新创建同 target 条目会清除 hidden。
- **调度**：`sousou-server/src/main.rs` 在后台维护任务中每 600 秒调用 `recompute_rankings`（启动后立即首跑）；HTTP 手动入口 `POST /api/admin/rankings/recompute` 与定时任务共用同一函数。
- **测试**：`sousou-algo` 单元测试覆盖四榜公式/门槛/权重变化；`sousou-server/tests/server_contract/admin_console.rs::ranking_algorithms_populate_four_boards_and_takedown_persists` 覆盖演示生态四榜生成、视频诱饵剔除、下架持久化与重算不复活。
