# 增量同步：缺口回填与变更缓冲（RI-03）

> 状态：2026-12-23 已落地。实现以 `sousou-core::incremental_sync`、`sousou-crawler::incremental_sync`、`sousou-crawler::scheduler` 与迁移 `0059_crawl_incremental_sync.sql` 为准。
> 范围：仅面向能读取历史/消息序列的通道。当前 **WebMirror 已接入**（刷新发现缺口 → 有界 `?before=` 回填）；Bot API 路径保持原样；群组继续使用既有 `GroupProfile` 策略，不追全量历史。
> 说明：变更缓冲与回放入口已统一；MTProto 的实时删除/编辑 update 监听本轮**未新增**（现有 MTProto 链路只负责私密邀请入群），后续适配器直接调用同一缓冲端口即可，不另建表或平行链路。

## 1. 水位与缺口模型

`CrawlCheckpoint` 在 `newest_cursor` / `oldest_cursor` 之外增加：

```rust
pub pending_gaps: Vec<CrawlGap>, // CrawlGap { low, high }，闭区间
```

- **水位**：`newest_cursor` 为刷新前已见最大 message id。
- **刷新首屏**：拿到首屏可见 message id 后，只有“旧水位之后、首屏最旧消息之前”的区间视为可通过 `?before=` 回填的缺口：
  - `watermark > 0` 且 `min(observed_ids) > watermark + 1` → `CrawlGap { low: watermark + 1, high: min_observed - 1 }`。
  - 首屏内部因删除/服务消息产生的空洞不作为永久缺口反复追补（避免无限重试不可见消息）。
- **持久化**：`pending_gaps` 按 `(low, high)` 排序、去重并合并重叠/相邻区间；中断或跨节点重试从同一 checkpoint 继续。
- **有界回填**：每次刷新最多处理一个缺口切片，预算使用 `CRAWLER_MAX_HISTORY_MESSAGES`（通过 `WebMirrorScraper::crawl_backfill` 传入 `max_messages`，默认 300）。
  - 以 `before = gap.high + 1`、`stop_at = gap.low` 抓取，最多 `max_messages` 条；
  - 根据本轮拿到的最小 message id 收窄缺口：若到达 `gap.low` 则关闭，否则保留 `[gap.low, oldest_fetched - 1]` 等下次刷新继续；
  - 成功但返回空集（区间仅含已删除/不可渲染消息）视为已检查并关闭；
  - 抓取失败向上抛错，不关闭缺口，靠任务重试/租约接管继续。
- **全量阶段**：`stage=full` 成功后清空 `pending_gaps`，继续沿用既有 `CrawlCompletionPolicy`（频道有界历史 / 群组档案+活跃指标）作为 F 完成条件；它不改写 F 完成条件。
- **分页抓取**：`FetchInput::PublicBackfill { username, seed, before_msg_id, stop_at_msg_id, max_messages }` 只在 WebMirror 适配器处理；回填文档与首屏文档按 `doc_id` 合并去重，保留首屏 peer/水位元数据。

## 2. 回填窗口变更缓冲

迁移 `0059_crawl_incremental_sync.sql` 新增 `crawl_sync_changes`：

| 字段 | 说明 |
|---|---|
| `id` | BIGSERIAL；回放顺序（升序） |
| `subject_key` | 主体键（`@username` 小写，与 checkpoint 一致） |
| `doc_id` / `message_id` | 目标文档与源消息 id |
| `kind` | `delete` 或 `edit` |
| `payload` | `delete` 可为空；`edit` 为完整 `IndexedDocument` JSON |
| `dedupe_key` | 唯一键，事件源按稳定身份生成，重试幂等 |
| `created_at` / `applied_at` | 产生时间 / 回放确认时间 |

写入入口：
- 通用存储端口：`StorageRepository::append_crawl_sync_change` / `list_pending_crawl_sync_changes` / `list_crawl_sync_deletions` / `mark_crawl_sync_changes_applied`。
- 采集侧便捷函数：`sousou_crawler::incremental_sync::buffer_subject_delete(...)`（后续 MTProto update 适配器或测试调用）。
优先级与回放：
1. **发布前覆盖**：回填批次入库前读取未应用变更 + 全部删除墓碑（`apply_pending_overlay`），把命中的文档改为 `status=hidden`、`gate_reason=source_deleted`，编辑则替换为 payload 文档；被删除的文档不会以可见状态写入索引。
2. **发布后回放**：发布完成后 `replay_subject_changes` 按 `id` 升序读取未应用变更，经同一个 `SearchEngine::publish_documents_with_checkpoint(..., None, ...)` 发布口应用；已应用变更标记 `applied_at`，循环有限次以接住发布期间新到的变更。
3. **删除优先**：只要主体存在该 `doc_id` 的 delete 墓碑（无论是否已应用），编辑会被跳过，旧回填也无法复活；`RuleDocProcessor` 还会在入库门禁保留既有 `hidden + source_deleted` 行，丢失租约的旧节点再次回填同一 `doc_id` 也只保持隐藏。
4. **数据面保留**：删除/隐藏不物理删行；仍遵守“全量入库、不锁索引开关”的数据面原则。

## 3. 多节点租约围栏

- `upsert_crawl_checkpoint(checkpoint, lease)` 与 `finalize_publish(..., lease)` 接受可选 `TaskLease`；传入时要求 `crawl_submissions` 同 `task_id + owner_node + attempts` 且处于 `processing`、租约未过期。
- 旧节点被接管或租约过期后，checkpoint / 发布 checkpoint 回写会被拒绝（`finalize_publish` 返回错误；`upsert` 返回 `false`），不能越权推进水位；文档写入仍按 `doc_id` 幂等 upsert，同一条不会重复成行。
- `publish_documents_with_checkpoint` 新增 `lease: Option<&TaskLease>`；无租约的直接后台抓取（如手工触发）传 `None`。

## 4. 测试与验收

- core：`incremental_sync` 纯函数单测（缺口检测、合并/收窄、删除墓碑压过编辑、批次隐藏）。
- storage：`crates/sousou-storage/tests/storage_contract/incremental_sync.rs`（Memory 必跑；设置 `TEST_DATABASE_URL` + `TEST_REDIS_URL` 时同一套断言跑 PostgreSQL）；覆盖缺口 JSON 往返、变更缓冲去重/排序/标记应用、删除墓碑保留、陈旧租约拒绝 checkpoint 与 finalize。
- crawler：
  - `crates/sousou-crawler/tests/crawler_contract/incremental_sync.rs`：模拟首屏 `106..110` + 水位 `100` → 触发 `101..105` 有界回填；回填 fetch 期间写入删除缓冲，发布后目标文档保持 `hidden/source_deleted`、不进入搜索、旧回填不复活；发布后的新删除也能被回放。
  - `web_mirror` 本地 HTTP 测试：验证显式 `?before=121`、切片预算 5、剩余缺口 `101..115`。
- 全仓 `cargo check --workspace`、`cargo test --workspace` 通过；Bot API 采集路径无行为变化（`sousou-bot::collector::archive_incoming_message` 未改）。

## 5. 已知边界与后续

- MTProto 实时 update 监听（C-1，已接入）：`MtprotoAccountPool::load_session` 把 `sender_pool.updates` 流交给
  `client.stream_updates(...)`（`mtproto_pool.rs::spawn_update_listener`）：
  - `Update::MessageDeleted`（`UpdateDeleteChannelMessages`）→ `crawl_sync_changes` 写删除缓冲
    （`doc_id = msg:<peer_id>:<msg_id>`、`dedupe_key = mtproto:delete:<channel_id>:<msg_id>`），下次发布/回放时按删除墓碑隐藏；
  - `Update::MessageEdited` → update 只带消息片段，无法重建完整 `IndexedDocument`，改为把该主体重新入队做一次刷新采集；
  - update 只带真实 `channel_id`，用会话缓存 `PeerRef` / `resolve_peer` 反查公开用户名（私密群无公开用户名，不在增量同步范围内）；
    同一 `channel_id` 的解析结果进程内缓存。
- `crawl_sync_changes` TTL 清理（C-2，已接入）：`StorageRepository::purge_crawl_sync_changes(older_than_days)`
  只删「`applied_at IS NOT NULL` 且 `created_at` 超过 TTL」的行（未应用变更绝不清理，否则事件丢失）；
  TTL 由 `CRAWL_SYNC_CHANGES_TTL_DAYS`（默认 30 天）配置，挂在既有 `index_janitor_interval_secs` 的
  janitor 循环里（`sousou-server` 5.0.2），无需新循环。
- `crawl_sync_changes` 当前保留墓碑与历史变更用于防复活与审计，尚未设置 TTL 清理；后续可作为索引/数据留存 janitor 的一项配置化清理任务。
- 单次刷新只处理一个缺口切片；超大缺口需跨多个刷新周期逐步补齐（每周期受 `CRAWLER_MAX_HISTORY_MESSAGES` 约束）。
- 首屏内部不可见消息的永久空洞不做反复追补；这是 WebMirror 的历史/可见序列限制，不是缺失回填。