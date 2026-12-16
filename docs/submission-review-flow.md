# 收录管理流程（审核队列 / 算法权重）

> 实现对应迁移 `migrations/0022_submission_reviews.sql`。目标是让「拉机器人进群/频道 → 设为管理员 → 提交收录 → 自动采集 → 人工审核 → 进入榜单」成为一条可审计、可编排的链路。

## 1. 前置条件

- 机器人必须已经在目标群组/频道内，并且是管理员。
  - Bot `/submit` 通过 Telegram `get_chat_member` 实时校验。
  - Miniapp 使用 `group_settings.bot_is_admin`（由 `my_chat_member` 事件维护）校验。
- 目标需要有公开 `@username`，才能进入日常采集队列。
- 提交人必须是群主/管理员（Bot 路径实时校验；Miniapp 路径校验 `owner_tg_uid`）。

## 2. 提交入口

| 入口 | 接口/命令 | 行为 |
| --- | --- | --- |
| Bot | `/submit`（群内无参数，或私聊 `@username` / `t.me/username`） | 校验机器人管理员 + 提交人管理员；写 `submission_reviews(status=pending)`；以 `owner_submit` 高优入采集队列 |
| Miniapp | `POST /api/groups/apply-indexing` `{chat_id}` | 校验 `bot_is_admin` 与 owner；写审核队列并队列入采 |

同一 `chat_id` 只保留一条申请记录；已通过/审核中重复提交直接返回原状态，不重置。

## 3. 审核队列

后台：`收录管理 → 审核队列`（`GET /api/admin/submission-reviews`）。

- 支持 `status=pending|approved|rejected|all`。
- 通过时可人工矫正：
  - `corrected_kind`: `channel | group | video`
  - `corrected_score`: `0..1`
  - `note`: 审核备注
- 驳回必须填写原因。
- 通过后写入 `peer_reviews`（`source=admin`），并把 peer 状态置为 `active`。

接口：`POST /api/admin/submission-reviews/{id}/review`

## 4. 通过后的榜单副作用

审核通过时按 `ranking_weights`（`app_settings` 键 `ranking_weights`）计算评分，并写入 `ranking_entries`：

- 频道：`channel` +（有视频信号时）`video` + `newcomer`
- 群组：`group` +（有视频信号时）`video` + `newcomer`
- 人工矫正为 `video` 时：`video` +（达到新秀门槛）`newcomer`

条目 `meta` 包含 `source=algorithm`、`submission_id`、`scope=peer/peer_video`、算法分与权重版本。人工条目不会被算法条目覆盖；排序仍保持 `pinned → sort → score`。

## 5. 算法权重

后台：`收录管理 → 算法权重`（`GET/POST /api/admin/algorithm-weights`）。

- 四榜权重都要求各分项和为 `1.00`（允许 ±0.05）。
- 另含群组/频道/新秀准入门槛。
- 配置保存到 `app_settings`，不写死在前端或 Rust 常量里；下一次审核/重算立即读取。

## 6. 收录列表

后台：`收录管理 → 收录列表`（`GET /api/admin/collection-items?kind=...`）。

- `kind=all|channel|group|video|photo|music|message|bot|file`
- 频道/群组来自 `tg_peers`；其余来自 `indexed_documents`。
- `music` 映射 `audio`，`message` 映射 `post + article`，便于前端保持统一分类。
