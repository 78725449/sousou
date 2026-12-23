# 短消息打分对照实验（RI-07）

> 状态：2026-12-23 离线实验完成。**默认 `ScoringPolicy` / Tantivy BM25 / 字段 boost / 评分公式 / 四榜 / video 基线全部未改**；ConstScore+IDF 仅作为离线候选变体与实验开关，不进入线上搜索。

## 1. 实验开关与范围

- 离线开关：`SOUSOU_SCORING_EXPERIMENT=current_bm25|short_message_const_idf`（未设置默认 `current_bm25`）。
- 开关只决定报告里的 `selected_mode`；报告始终并列输出 BM25 与 ConstScore+IDF 两侧结果，保证对照。
- 非法开关值在示例中显式报错，不静默切换；生产 `SearchEngine`/`ScoringPolicy::rank` 不读取该环境变量。
- 运行：
  ```powershell
  cargo run -p sousou-index --example scoring_experiment
  ```
  输出 JSON；本地样本归档在 `../scripts/runtime/2026-12-23-ri07/ri07-scoring-experiment.json`。

## 2. 两种词法打分口径

| 模式 | 口径 |
|---|---|
| `current_bm25` | 真实 `TantivyLexicalIndex` 默认倒排检索：QueryParser + BM25 + 字段 boost（title 3.0 / peer_title 1.8 / body 1.0），文档按分数降序、同分按 `doc_id`；不经过任何实验改写 |
| `short_message_const_idf` | 候选 ConstScore+IDF：同一固定语料、同一 BM25 候选集合；对查询词唯一 token 逐字段判断是否命中，命中贡献 `IDF(field, term) × field_boost`，不做 tf 饱和或文档长度归一化 |

- IDF 公式与参考项目/既有 BM25 一致：`ln(1 + (N - df + 0.5) / (df + 0.5))`，`N` = 固定语料文档数，`df` = 字段内包含该词的文档数。
- 分词复用当前默认 `normalize_cjk` + `GLOBAL_JIEBA.cut_for_search`；固定实验使用默认 Jieba profile，不切换 AnalyzerProfile。
- ConstScore+IDF 是“每个命中词/字段固定分”的稀疏词法方案，用来观察短消息长度偏差；不是新的生产 ScoringPolicy 实现。

## 3. 固定评测集

- 7 篇文档：短文档（正文 ≤ 120 字符）与长文档（正文 > 120 字符，约 80 次填充片段）混合；标题/主体标题/正文三字段参与打分，字段 boost 同上。
- 4 条固定查询，各自带主期望文档：
  - `rust async tokio` → `rust-async-long`（长文覆盖全部 3 个词；短文只重复命中 `rust`）
  - `tokio runtime` → `tokio-runtime`
  - `rust ownership` → `rust-only-body`
  - `quantum lattice` → `quantum-notes`
- 指标：`Recall@2`（期望文档是否进入 top 2）、`MRR`（首个期望文档名次倒数）、逐查询完整排名、`differences`（两侧 top-k 不同）、`rank_movements`（每个文档名次变化）及短/长文档变化汇总。
- 相同输入重复运行必须得到完全一致的 `ScoringExperimentReport`（无时间戳、分数确定性）。

## 4. 本地样本结果（2026-12-23）

| 指标 | BM25（当前） | ConstScore+IDF（候选） |
|---|---:|---:|
| 文档 / 查询 | 7 / 4 | 7 / 4 |
| Recall@2 | 0.75 | **1.00** |
| MRR | 0.8333 | **1.0000** |
| 与另一侧 top-2 不同的查询 | — | 2 条 |
| 长文档名次提升 | — | 2 次 |
| 短文档名次下降 | — | 3 次 |

代表性差异：

- `rust async tokio`：BM25 前二为 `tokio-runtime`、`rust-short-repeat`，期望长文 `rust-async-long` 排第 3；ConstScore+IDF 前二为 `rust-async-long`、`tokio-runtime`，期望长文排第 1。
- `rust ownership`：两侧第 1 都是 `rust-only-body`，但第 2 不同（BM25 = `rust-short-repeat`，ConstScore+IDF = `rust-async-long`）。
- `tokio runtime` / `quantum lattice`：两侧期望文档均排第 1。

结论（仅限固定小样本）：在该构造下，BM25 的长度归一化使“短文重复单词”压过长文多词覆盖；ConstScore+IDF 修复了这一类排序但会系统性忽视词频与长度信号。**不能据此直接上线**，需在真实查询回放/人工相关性样本上验证后再决定是否成为线上变体。

## 5. 验证

- `sousou-algo::scoring_experiment` 单测：开关解析、固定集短/长文档、ConstScore+IDF 长文多词优先、报告差异与移动统计。
- `sousou-index/tests/scoring_experiment_contract.rs`：真实 Tantivy BM25 + ConstScore+IDF 固定集回归、重复运行一致、Recall@2/MRR 校验、选择开关不改变对照基线。
- 示例运行：默认 `current_bm25` 与环境切换 `short_message_const_idf` 均产出同对照结果。
- 全仓 `cargo check --workspace` / `cargo test --workspace`（跑通后同步）；既有 `pipeline_golden` 与视频回归继续锁定默认排序逐条不变。

## 6. 边界与不做

- 本实验只比较词法检索排序层（BM25 与 ConstScore+IDF）；未运行完整 ScoringPolicy 的 TGCred/质量/CTR/广告/配额融合，不能直接推断最终页面排序。
- 不改 ScoringPolicy::rank、Tantivy schema、QueryParser、BM25 默认打分、字段 boost 或排序公式。
- 不新增生产配置、不把 ConstScore+IDF 接入线上、不改变热搜/榜单/推荐/广告位。
- 固定集是小规模构造样本，只用于对照实验和回归门禁；真实业务相关性结论需后续真实流量回放与标注集验证。
- ConstScore+IDF 的候选公式不做 tf 饱和和长度归一化，这是特性也是风险；是否把它用于短帖范围、如何与长帖/混合结果融合，尚待真实数据结论。