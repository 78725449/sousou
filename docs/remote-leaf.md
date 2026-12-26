# 远端 Leaf 检索契约（B08）

> 更新时间：2026-12-23。对应实现：`crates/sousou-core/src/{traits,config}.rs`、`crates/sousou-index/src/remote_leaf.rs`、`crates/sousou-admin/src/leaf.rs`、`crates/sousou-server/tests/server_contract/remote_leaf.rs`。

## 拓扑与职责

- 每个承载数据并启用 `searcher` 角色的节点运行 HTTP 服务，提供 `POST /api/index/leaf/retrieve` 作为远端 leaf。
- root 节点从共享 catalog 读取所有已发布 split：
  - `split.node_id == 本地 COLLECTOR_NODE_ID` → 本地词法快照；
  - 其他 `node_id` → 按 `SOUSOU_REMOTE_LEAVES` 路由到对应节点的 leaf 接口。
- leaf 只做**本地词法候选召回**，不做特征过滤、评分、广告、槽位、副作用；这些仍由 root 的统一搜索管线完成。
- 远程 leaf 调用失败、超时、未配置或鉴权失败时 fail-open：root 继续使用本地和其他 leaf 的结果，并在日志记录原因。

## 配置

| 环境变量 | 说明 |
|---|---|
| `COLLECTOR_NODE_ID` | 节点身份；root 用它区分本地 split 与远端 split，也是共享 catalog 的 owner key。默认 `node-0`。 |
| `SOUSOU_REMOTE_LEAVES` | root 的远端 leaf 路由表，逗号分隔 `node_id=http://host:port`；非法条目与重复 `node_id` 会被忽略。 |
| `SOUSOU_LEAF_TOKEN` | leaf 接口鉴权 token；未设置时回退 `ADMIN_API_TOKEN`。客户端通过 `x-leaf-token` 发送。 |
| `SOUSOU_NODE_ROLES` | 节点角色；leaf 节点必须包含 `searcher` 才会启动 HTTP 服务。当前采集与索引共用一个 worker，因此需要本地索引的 leaf 节点同时启用 `crawler`/`indexer`/`searcher`。 |

## 接口

`POST /api/index/leaf/retrieve`

请求头：`x-leaf-token: <token>`（为空仅在本地开发配置中放行，与 admin 侧空 token 语义一致）。

请求体 `RemoteLeafCall`：

```json
{
  "leaf": {
    "split_id": "sousou_lexical:00000001",
    "index_name": "sousou_lexical",
    "node_id": "node-1",
    "uri": "...",
    "generation": 1,
    "snapshot_generation": 1
  },
  "query": { "raw_query": "...", "normalized_text": "...", "expanded_terms": [], "extracted_codes": [], "query_vector": null, "inferred_nsfw_intent": false, "user_category_affinity": {}, "forced_peer_username": null, "forced_peer_id": null, "adult_affinity": null },
  "request": { "raw_query": "...", "page_size": 20 },
  "limit": 20
}
```

响应体 `RemoteLeafReply`：

```json
{
  "split_id": "sousou_lexical:00000001",
  "generation": 1,
  "hits": [
    {
      "document": { "doc_id": "msg:-1:1", "title": "...", "body": "...", "url": "https://t.me/..." },
      "lexical_rank": 0,
      "lexical_score": 1.0,
      "vector_rank": null,
      "vector_score": 0.0
    }
  ]
}
```

## 状态码与校验

- `401`：缺少或错误 `x-leaf-token`。
- `400`：`limit` 不在 `1..=2000`，或 `leaf.index_name` 不是 `sousou_lexical`。
- `409`：请求的 split generation 比 leaf 当前本地索引更新（本地目录落后），由 root 按 fail-open 处理。
- `200`：返回候选；`generation` 为 leaf 当前 active split 世代，便于 root 观测。

## 验证

- 端到端：`crates/sousou-server/tests/server_contract/remote_leaf.rs`
  - leaf 节点真实写入文档并启动 axum HTTP 服务；
  - root 读取共享 catalog，把 split 路由到 `HttpRemoteLeafClient`；
  - 断言 root 搜索拿到远端命中；
  - 断言未带 token 返回 401、generation 落后返回 409。
- 单元：`crates/sousou-core/src/config.rs` 覆盖 `SOUSOU_REMOTE_LEAVES` 解析、去重与非法协议过滤。