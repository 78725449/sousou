# 索引生命周期与留存（B11）

> 更新时间：2026-12-23。实现：`sousou-core::index_contract::{RetentionPolicy, IndexJanitorReport}`、`sousou-index::{catalog,lexical,ports,remote_indexer,engine}`、`sousou-admin/src/indexer.rs`、`sousou-server/src/main.rs`。

## 目标

- 把“到期的逻辑删除”真正从 Tantivy 中清理掉，而不是等下一次写入时顺带触发。
- 按策略裁剪 `IndexCatalog.history`，避免历史世代无限累积。
- 本地节点与远端 indexer 走同一个 `LexicalIndex` 端口，不建平行清理实现。

## 领域对象

```rust
pub const DEFAULT_CATALOG_HISTORY_LIMIT: usize = 20;

pub struct RetentionPolicy {
    /// 每个节点保留的 retired split 数量；active split 不计入。
    pub max_catalog_history: usize,
}

pub struct IndexJanitorReport {
    pub purged_deletes: usize,
    pub pruned_history: usize,
    pub remaining_pending_deletes: usize,
    pub remaining_history: usize,
    pub executed_at: Option<DateTime<Utc>>,
}
```

## 端口与实现

- `LexicalIndex::run_janitor(&RetentionPolicy) -> Result<IndexJanitorReport>`。
  - `TantivyLexicalIndex`：先 `purge_expired_deletions()`（只清 `purge_after <= now` 的待删项），再 `LocalIndexCatalog::prune_history(max)`，最后返回剩余计数。
  - `HttpRemoteLexicalIndex`：`POST /api/index/lexical/janitor`，远端 indexer 执行后同步共享 catalog 并返回报告。
- `SearchEngine::run_index_janitor(policy)`：调用 lexical 端口后执行 `sync_shared_catalog_now()`，保证共享 catalog 与本地历史裁剪一致。

## 后台调度

scheduler 角色的节点启动一个周期 worker（`sousou-server/src/main.rs`）：

| 环境变量 | 默认 | 说明 |
|---|---|---|
| `INDEX_JANITOR_INTERVAL_SECS` | `300` | 执行间隔；小于 10 回退默认值。 |
| `INDEX_CATALOG_HISTORY_LIMIT` | `20` | 传入 `RetentionPolicy.max_catalog_history`；小于 1 回退默认值。 |

worker 仅在有回收/裁剪时输出 info 日志；失败 warn 且不阻塞服务。

## 边界与后续

- 物理删除仍受 `is_indexed` 立即隐藏与 `purge_after` 宽限期保护；janitor 不会在宽限期内删除游标仍可能依赖的项。
- catalog 提交路径自身仍保留最近 20 个历史世代作为安全上限；janitor 可进一步按策略裁剪到更小值。
- Tantivy 内部 segment merge 由其 merge policy 负责；B12 已落物理 sharded split，但本批不改变 merge policy，也不实现跨 split 物理 compaction；对象存储仍后续。

## 验证

- `sousou-index/src/catalog.rs::prune_history_keeps_newest_and_persists`
- `sousou-index/src/lexical.rs::janitor_purges_expired_deletes_and_prunes_history`
- `sousou-server/tests/server_contract/remote_indexer.rs` 通过 `writer.run_index_janitor` 验证远端 indexer janitor 端点。