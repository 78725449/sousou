# 搜索管线可插拔端口（B13）

> 更新时间：2026-12-23。实现：`crates/sousou-algo/src/pipeline/`（2026-12-28 按 `code-quality-standard.md` §3.5 拆成 7 阶段目录）。

## 原则

- 默认实现与既有 golden 完全一致；端口只提供替换点，不改变默认算法。
- 端口由 `HomeMixerPipeline` 持有，可通过 builder 或 setter 注入；不需要修改搜索管线核心代码。

## 端口

| 端口 | 默认实现 | 作用 |
|---|---|---|
| `FeatureHydrator` | `DefaultFeatureHydrator`（委托 `FeatureProvider::hydrate`） | 特征水合（主体、黑名单、隐藏内容、已看状态等） |
| `DiversityPolicy` | `DefaultDiversityPolicy`（SimHash/视频指纹折叠 + `debunch_page`） | 候选折叠（`duplicate_of`）与页面重排（`reorder_page`） |
| `Rescorer` | 空列表 | 在基础白盒打分后、分层排序前修改 `RankedHit.score`（可回写 `ScoreBreakdown.final_score`） |

## Builder / Setter

```rust
let pipeline = HomeMixerPipeline::new(storage, None, sources, weights)
    .with_feature_hydrator(Arc::new(MyHydrator))
    .with_diversity_policy(Arc::new(MyDiversityPolicy))
    .with_rescorer(Arc::new(MyRescorer));
```

- `with_*` 用于构造期注入；`set_*` 用于运行期替换。
- 默认未注入任何 rescorer、使用默认 hydrator / diversity，行为与 B13 前一致。

## 调用时序

1. `QueryHydrator` 水合查询（不变）。
2. `gather_candidates` 多路召回（不变）。
3. `self.feature_hydrator.hydrate(...)` → `FeatureBundle`。
4. `FilterPolicy`（保持具体实现）。
5. `ScoringPolicy::rank(..., &self.rescorers)`：
   - 计算原有白盒分数；
   - 依次执行每个 `Rescorer::rescore(&RescoreContext, &mut hit)`；
   - 若 `hit.breakdown` 存在则同步 `final_score`。
6. `SlotPolicy::materialize_with_diversity(..., self.diversity.as_ref())`：
   - 折叠：`DiversityPolicy::duplicate_of` 返回命中下标时增加 `folded_similar_count` 并跳过；
   - 页面构建完成后调用 `DiversityPolicy::reorder_page`（默认 `debunch_page`）。
7. 广告扣减 / 分级配额 / cursor 快照 / side effects 不变。

## 兼容性

- `ScoringPolicy::rank` 签名增加 `rescorers: &[Arc<dyn Rescorer>]`；测试与其他调用点显式传 `&[]`。
- `SlotPolicy::materialize` 旧签名保留为默认多样性 wrapper；管线实际调用 `materialize_with_diversity`。
- 备份搜索管线（`execute_backup`）复用同样注入的 hydrator / diversity / rescorer。

## 验证

`pipeline::tests::pluggable_rescorer_diversity_and_feature_hydrator_keep_default_golden` 覆盖：
- 默认 pipeline 结果顺序不变；
- 注入 `Rescorer` 后命中重排；
- 注入自定义 `DiversityPolicy` 后候选折叠；
- 注入自定义 `FeatureHydrator` 后已看惩罚改变排序。