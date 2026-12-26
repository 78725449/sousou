# 主体级索引统计与对账（RI-05）

> 状态：2026-12-23 已完成。范围：**词法索引（Tantivy）**的只读统计与 DB↔索引对账；DB 仍是业务事实源，本能力不替代 catalog，也不参与审核、展示、排序或评分。

## 1. 口径

| 概念 | 口径 |
|---|---|
| `indexed_docs`（索引） | 词法索引中 `is_indexed=1` 的文档数；**包含主体卡片**（`peer:{id}`），不包含 `is_indexed=0` 的隐藏占位。 |
| `indexed_docs`（DB） | `indexed_documents.status = 'indexed'` 的行数；同样包含主体卡片。 |
| `hidden_docs`（DB） | `indexed_documents.status = 'hidden'` 的行数；DB 保留行，索引不把它算作可检索文档。 |
| `latest_post_at` | 最新的**非卡片内容**（`doc_kind NOT IN ('channel','group')`）的 `published_at`；没有非卡片内容时为空。 |
| `latest_message_id` | 最新非卡片内容的 `message_id`，用于展示核对。 |

- 索引侧：先从 `source_peer_id` 倒排词典枚举主体，再用 `Count` 统计 `source_peer_id + is_indexed=1`；最新内容用 `posted_at` fast field 的 `TopDocs` 取 Top-1，只回读该主体的**一条** stored payload 取 `message_id`，不扫全量 stored document。
- DB 侧：`StorageRepository::peer_document_stats` 用 `status` 分组计数，并以 `DISTINCT ON (peer_id) ... ORDER BY published_at DESC, message_id DESC NULLS LAST` 取最新非卡片内容。
- 最新时间漂移按**秒级**比较（与 fast field `posted_at` 粒度一致）；同一秒并列时 `message_id` 可能因并列顺序不同，只用于展示核对，不触发 `latest_mismatch`。

## 2. 端口与适配器

- `sousou-core::index_stats`：
  - `PeerIndexStats` / `PeerDocumentStats` / `PeerIndexReconcile` / `IndexReconcileReport` / `IndexReconcileStatus`；
  - 纯函数 `build_index_reconcile_report`、分片合并 `merge_peer_index_stats`。
- `sousou-index::ports::IndexStatsPort`：
  - `async fn peer_index_stats(&self, peer_ids: Option<&[i64]>) -> Result<Vec<PeerIndexStats>>`；
  - `peer_ids=None` 返回索引内全部主体，`Some(&[])` 返回空，重复 ID 自动去重。
  - `LexicalIndex` 以 `IndexStatsPort` 为 supertrait；`TantivyLexicalIndex`、`ShardedLexicalIndex`（跨分片合并）、`HttpRemoteLexicalIndex`（HTTP 代理）各自实现。
- `StorageRepository::peer_document_stats(Option<&[i64]>)`：Memory / PostgreSQL 双后端实现；不新增迁移。
- `SearchEngine::peer_index_stats` 与 `SearchEngine::reconcile_peer_index`：读端口组合，不改任何持久化状态。
- 内部节点接口：`GET /api/index/lexical/stats?peer_ids=1,2`（`x-leaf-token` 鉴权，缺省或空值返回全部/空集）。
- 管理接口：`GET /api/admin/index/reconcile?peer_id=&only_drift=true&limit=100`（默认 100，最大 1000；返回摘要、`returned`、`truncated`、`items`）。
- Dashboard「主体级词法索引对账」面板：点击「运行对账」才请求，按需只读展示漂移主体。

## 3. 对账判定

| 状态 | 条件 |
|---|---|
| `ok` | 计数相等，且最新非卡片时间一致（或无最新内容且双方均无可索引内容）。 |
| `missing_in_index` | 索引可检索条数 < DB 可索引条数（`index_delta < 0`）。 |
| `extra_in_index` | 索引可检索条数 > DB 可索引条数（`index_delta > 0`）。 |
| `latest_mismatch` | 计数相等，但一方缺少最新内容或最新时间秒级不一致。 |

计数漂移优先于最新时间漂移；报告按 `peer_id` 升序，`drift_peers` 统计非 `ok` 主体数。

## 4. 验证与性能基线

- 功能测试：
  - `sousou-core`：`index_stats::tests`（状态分类、分片合并）。
  - `sousou-storage/tests/storage_contract/index_stats.rs`：DB 计数、隐藏行、卡片排除最新内容、peer 过滤（Memory 必跑；配置 `TEST_DATABASE_URL` + `TEST_REDIS_URL` 时同断言跑 PostgreSQL）。
  - `sousou-index/tests/index_contract/index_stats_contract.rs`：fast field/倒排词典统计、隐藏与卡片语义、分片合并、**隐藏→指数缺失→重建→多余**全链路对账、性能基线。
  - `sousou-server/tests/server_contract/admin_console.rs`：管理对账 HTTP 鉴权、漂移报告与重建恢复。
  - `sousou-server/tests/server_contract/remote_indexer.rs`：真实 HTTP 远端 indexer 的 stats/reconcile 闭环。
- 本地 Windows x86_64 实测基线：2,000 文档装入索引 / 20 主体后，全量主体统计一次约 **8–9 ms**（测试只设 5 秒宽松上限，防止退化为全量 stored 扫描；具体耗时机型而定）。

## 5. 边界与非目标

- 只覆盖词法索引（Tantivy）；向量索引（Qdrant/fallback）统计不在本项内。
- 只读对账，不自动修复、不自动重建、不改变审核/展示/搜索排序；发现漂移后由已有运维/重建流程处理。
- 对账是即时只读视图；发布、隐藏或重建进行中可能观察到短暂过渡漂移，以操作完成后复跑为准。
- 不新增 schema、mapping version 或迁移；默认 `jieba_v1` / `video` 基线 / 评分公式 / 结果卡均不变。
- PostgreSQL 双后端用例在本机未配置测试库时按既有约定跳过，需在配置了测试库的环境执行同一定向测试。