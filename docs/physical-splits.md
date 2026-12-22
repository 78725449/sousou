# 物理 IndexSplit / Sharded Lexical（B12）

> 更新时间：2026-12-23。实现：`sousou-core::index_contract`、`sousou-index::{catalog,lexical,sharded,engine}`、`sousou-algo::pipeline`、`sousou-storage`、`sousou-admin::leaf`。

## 目标

- 一个节点可以在本地运行 N 个**独立物理 Tantivy 目录**（shard），每个 shard 拥有自己的 `catalog.json`、独立世代和独立 `IndexSplit`。
- 共享 catalog 聚合一个节点所有 shard 的 active split，`SearchPlan` 看到的是真正的多物理 split，而不是单目录的逻辑世代。
- 查询可按 `split_id` 只扫描对应物理 shard，也可以整源 fan-out 合并；远程 leaf 同样使用 `split_id` 路由到远端 shard。
- 默认 `SOUSOU_LEXICAL_SHARDS=1`，完全保持原有单目录行为，当前 Node 0 不需要改配置。

## 配置

| 环境变量 | 默认 | 说明 |
|---|---|---|
| `SOUSOU_LEXICAL_SHARDS` | `1` | 每个节点的本地物理 shard 数；限制在 `1..=64`。`1` 走原 `TantivyLexicalIndex`；大于 1 走 `ShardedLexicalIndex`。 |

目录布局（`TANTIVY_INDEX_DIR=./data/tantivy_index`，2 个 shard）：

```text
data/tantivy_index/
├── shard-0/   # 独立 Tantivy index + catalog.json
└── shard-1/   # 独立 Tantivy index + catalog.json
```

## 数据契约

- `IndexSplit.shard_id`：`Some("shard-0")` / `None`（旧单目录）。
- `IndexSplit.split_id`：
  - 单目录：`sousou_lexical:<generation:08>`
  - 分片：`sousou_lexical:shard-<i>:<generation:08>`
- `IndexCatalog.active_splits`：节点所有 active 物理 split（serde default，兼容旧 catalog）；`active_split` 仍保留为第一个 shard（兼容旧读取方）。
- `StorageRepository::list_shared_index_splits` 展开 `active_splits` + `active_split`，按 `(split_id, node_id)` 去重。

## 写入与删除

- 文档按 `FNV-1a(doc_id) % shard_count` 路由到唯一 shard；同一批文档按 shard 分组，每组一次提交。
- `takedown/remove` 遍历全部 shard，避免 shard 数配置变化导致遗留副本；删除宽限期和 pending delete 语义与单目录一致。
- `catalog_snapshot()` 聚合各 shard 的 active split、doc_count、pending deletes；`facet_counts` 与 `run_janitor` 同理按 shard 汇总。
- `PublishReceipt.generation` 取所有 shard 中最大 generation，`doc_count` 为各 shard 之和。

## 查询路由

- 本地 catalog 计划：`PinnedSearchCoordinator::gather_catalog_with_plan` 对每个本地 split 调用 `CandidateSnapshot::retrieve_split(split_id, ...)`；`ShardedLexicalSnapshot` 解析 `split_id` 中的 `shard-i`，只查该物理 shard。
- 远程 leaf：`POST /api/index/leaf/retrieve` 携带 `leaf.split_id`，leaf 侧调用 `SearchEngine::retrieve_local_leaf_for_split`；generation 校验按匹配 split 的 generation 比较（不是只看第一个 shard）。
- 没有共享 catalog 的兼容回退：整源 `retrieve` 会查询全部 shard 并按 `doc_id` 合并、按 lexical_score 重排并重新赋全局 lexical_rank。
- 测试用 `search_engine_initialize_wires_configured_shards` 验证 `SearchEngine::initialize` 依据配置启用 shard 并落盘 `shard-0/shard-1`。

## 边界 / 后续

- 修改 `SOUSOU_LEXICAL_SHARDS` 后旧数据的 hash 归属会变化：删除跨 shard 安全，但完整重分布需要重建派生索引；本轮不提供在线 reshard。
- 不实现跨 shard compaction / merge 调度；每个 shard 内 Tantivy merge policy 继续生效。
- URI 仍为本地目录；对象存储/远程物理 split 文件尚未实现。

## 验证

- `crates/sousou-index/tests/sharded_split.rs`
  - `sharded_index_publishes_physical_splits_and_merges_queries`：2 个 shard 发布 2 个独立 `IndexSplit`、共享 catalog 聚合、全量合并 8 条命中、split 级只扫描单 shard、跨 shard takedown。
  - `search_engine_initialize_wires_configured_shards`：`AppConfig.lexical_shards = 2` 初始化后落盘两个 shard 目录并发布 2 个 active split。
- `cargo test -p sousou-index --test sharded_split` 与 `cargo test --workspace` 全通过。