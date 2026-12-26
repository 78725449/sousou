# 远端 Lexical Indexer 契约（B09）

> 更新时间：2026-12-23。对应实现：`crates/sousou-core/src/{traits,config}.rs`、`crates/sousou-index/src/{ports,remote_indexer,engine}.rs`、`crates/sousou-admin/src/indexer.rs`、`crates/sousou-server/tests/server_contract/remote_indexer.rs`。

## 目标

- 写入端（crawler / writer 节点）通过 `SOUSOU_REMOTE_INDEXER_URL` 把 lexical 写入交给远端 indexer，不在本地打开 Tantivy。
- indexer 节点拥有本地 Tantivy，执行写入/删除后把 `IndexCatalog` 同步到共享 catalog 事实层。
- 搜索排序、过滤、广告、槽位、副作用仍由 root 搜索节点统一负责；indexer 只承担倒排索引写入与本地候选召回所需数据。
- `LexicalIndex` 端口已异步化：HTTP indexer 不阻塞异步运行时线程；本地 `TantivyLexicalIndex` 行为不变。

## 配置

| 环境变量 | 说明 |
|---|---|
| `SOUSOU_REMOTE_INDEXER_URL` | 远端 lexical indexer 基址（例如 `http://node-1:18089`）；空 = 使用本地 Tantivy。 |
| `SOUSOU_LEAF_TOKEN` | 内部节点接口共享 token；indexer 写接口同样使用 `x-leaf-token`，未配置回退 `ADMIN_API_TOKEN`。 |
| `COLLECTOR_NODE_ID` | indexer 的节点身份，用于共享 catalog 的 owner 键。 |

`SearchEngine::initialize` 在配置了 `SOUSOU_REMOTE_INDEXER_URL` 时自动使用 `HttpRemoteLexicalIndex` 作为 `LexicalIndex` port；本地向量/远程 leaf 配置仍可同时生效。indexer 节点必须启用 `searcher` 角色才会启动 HTTP 服务；内部 leaf/indexer 路由共享 32 MiB body limit（支持批量写入）。

## 接口

所有写接口都要求 `x-leaf-token`。

### `POST /api/index/lexical/upsert`

请求体 `RemoteIndexerUpsertRequest`：

```json
{
  "docs": [/* IndexedDocument[] */],
  "projections": [/* DocumentProjection[] */],
  "projected": true
}
```

- `projected=true`：`docs` 与 `projections` 必须等长，按已算好的标注投影写入（入库主链）。
- `projected=false`：只传 `docs`，由 indexer 本地重新计算投影（`upsert_documents` 行为）。
- 成功后返回 `{ "receipt": PublishReceipt | null }`，并把 indexer 当前 catalog 同步到共享事实层；catalog 同步失败返回 500（写入幂等，可由调用方重试）。

### `POST /api/index/lexical/remove`

请求体 `{ "doc_ids": ["msg:-1:1"] }`；立即隐藏并进入删除宽限期，随后同步共享 catalog；返回 `{ "removed": n }`。

### `GET /api/index/lexical/catalog`

返回 indexer 当前 `IndexCatalog`（或 `null`）；写端在发布后再同步共享 catalog 时读取它。

### `GET /api/index/lexical/facets?field=tier`

白名单与后台 `/api/admin/index/facets` 共用 `INDEX_FACET_FIELDS`；返回 `{ "field": "tier", "counts": [["F", 1]] }`。

## 行为与失败语义

- 写端在 `publish_documents_with_checkpoint` 中发送 projected batch；indexer 返回非 2xx 或连接失败时，写端按发布失败处理（记录 `fail_publish`、释放发布锁、不推进 checkpoint）。
- 删除走同一失败语义，避免“DB 已删、索引未删”不一致。
- indexer 写入后同步 catalog 失败返回 500；写端重试时文档写入幂等。
- 本地写入仍走 `TantivyLexicalIndex`；远程与本地只是 `LexicalIndex` 适配器差异。

## 验证

- `crates/sousou-server/tests/server_contract/remote_indexer.rs`：
  - 真实 HTTP indexer 节点接收 writer 的 `ingest_document`；
  - indexer 本地搜索能查到命中；
  - catalog 同步到 writer 的共享 catalog；
  - `takedown_documents` 经 HTTP remove 后 indexer 搜索为空；
  - 未带 token 的 upsert 返回 401。
- `crates/sousou-index/tests/index_contract/port_contract.rs` 与 core 配置单测随异步端口/配置更新通过。