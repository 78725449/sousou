# AnalyzerProfile 多语言分词适配器（RI-04）

> 状态：2026-12-23 已落地实验 profile 与固定回归集基准。**默认 profile 仍是 `jieba_v1`（mapping v5，行为逐 token 不变）**；`multilingual_v1` 为可选实验 profile（mapping v6，独立派生索引目录），未通过扩展评测前不得切换默认。
> 实现：`sousou-core::index_contract`（profile 描述符/映射绑定）、`sousou-index::{analyzer, analyzer_bench}`、`sousou-index/examples/analyzer_profile_bench.rs`。

## 1. Profile 契约

| 字段 | `jieba_v1`（默认） | `multilingual_v1`（实验） |
|---|---|---|
| `id` | `jieba_v1` | `multilingual_v1` |
| `version` | 1 | 1 |
| `mapping_version` | `5`（`LEXICAL_MAPPING_VERSION`） | `6`（`LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1`） |
| `tokenizer` | `sousou_jieba` | `sousou_multilingual_v1` |
| `experimental` | false | true |

- `AnalyzerProfileSpec` 与 `DocMapping::for_analyzer(profile)` 绑定：mapping 的 `version`、`tokenizer`、`analyzer_profile` 随 profile 一起变化；`DocMapping::lexical_v5()` 仍对应默认 `jieba_v1`。
- `AnalyzerAdapter` 适配器接口：`spec()` 返回 profile 描述符，`tokenize(text)` 返回带归一化偏移与位置的 token。`analyzer_for(spec)` 是编译期注册表入口，未知 id 回退 `jieba_v1`。
- `TantivyAnalyzer` 是 Tantivy `Tokenizer` 适配器；同一 `TantivyLexicalIndex` / `ShardedLexicalIndex` 通过 profile 选择 tokenizer、mapping 版本和索引目录。

## 2. 配置、隔离与回退

- 环境变量：`SOUSOU_ANALYZER_PROFILE`，未设置即 `jieba_v1`。
- 非法值由 `resolve_analyzer_profile` 明确回退默认并返回 `fallback=true`；`active_analyzer_profile()` 取解析结果（不静默启用实验行为）。
- 非默认 profile 使用独立派生目录：`<TANTIVY_INDEX_DIR>.analyzer-multilingual_v1`；默认 profile 保持原目录不变。切换 profile 不会覆盖默认索引。
- 索引是派生数据；切回 `jieba_v1` 直接使用原索引。切到 `multilingual_v1` 时使用独立空目录，存量文档需经 `SearchEngine::rebuild_lexical_from_storage()` 从 DB 回填（当前未提供后台/CLI 自动触发入口；目录 schema 不兼容时仍由启动流程自动重建）。多节点必须设置同一个 profile（mapping version 6 的 split 只会被同 profile 的搜索剪枝命中）。
- `SplitPruneFilter::from_search_request` 使用当前 profile 的 mapping version；`ShardedLexicalIndex` 聚合 catalog 时也读取 active split 的 mapping version，而不是写死默认常量。

## 3. 分词行为

- `jieba_v1`：保留原 `SousouJiebaTokenizer` 行为——`normalize_cjk`（高频繁→简 + ASCII 小写）+ `GLOBAL_JIEBA.cut_for_search`，跳过纯标点/空白 token，偏移保留旧占位语义；现有默认查询与结果不变。
- `multilingual_v1`（纯 Rust 原型，暂不引入 ICU 原生重依赖）：
  1. `NFKD` 分解 + 去掉组合变音符 + Unicode 小写 + `normalize_cjk`（如 `Café → cafe`、`Привет → привет`）；
  2. CJK 连续段同时产出 unigram 与相邻 bigram（如 `人工智能 → 人/人工/工/工智/智/智能/能`），支持词内子串召回；
  3. 非 CJK 按 Unicode 字母/数字连续段切词，保留数字/媒体番号字符语义；标点跳过；
  4. token 位置单调递增；偏移为**归一化文本内字节偏移**（原文字节精确回映尚未实现，属 v1 实验限制）。
- 不在本项引入原生 ICU、动态分析器热加载或新结果卡/摘要 UI。
## 4. 固定回归集对比（可重复）

运行方式：

```powershell
cargo run -p sousou-index --example analyzer_profile_bench
```

脚本在 `../scripts/runtime/ri04-analyzer-profile-bench/` 下创建临时索引目录（运行结束自动清理，可用 `SOUSOU_RUNTIME_DIR` 覆盖输出根），并将 JSON 打印到 stdout；如需归档，重定向至该目录下的 `report.json`。固定 9 篇文档、12 条查询（包含中文子串、繁简、短语、变音符、西里尔大小写、阿拉伯文、番号、混合词）。本地 Windows x86_64 一次运行的指标（延迟随机器波动；召回/MRR/词数为确定性指标）：

| 指标 | `jieba_v1` | `multilingual_v1` |
|---|---:|---:|
| mapping version | 5 | 6 |
| corpus token 数 | 179 | 208 |
| Recall@5（13 个期望命中的合计） | 0.4615 | **1.0000** |
| MRR（12 查询） | 0.5000 | **0.9583** |
| 平均查询延迟（ms，仅本机样本） | 0.389 | 0.444 |
| P95 查询延迟（ms，仅本机样本） | 1.113 | 0.769 |
| 持久化索引体积（bytes，近似） | 21179 | 22181 |

主要差异样例：查询 `工智` / `丽奥`（Jieba 词内子串，默认 0 命中，实验命中）；`cafe` / `francaise` / `resume`（变音符号折叠，默认 0 命中，实验命中）；`привет`（非 ASCII 大小写，默认 0 命中，实验命中）。查询 `"深度学习"` 两边都能命中。
`crates/sousou-index/tests/analyzer_profile_contract.rs` 对上述确定性差异与版本/回退契约做回归断言。

## 5. 结论与决策

- 当前**只新增可选 profile**，不切换默认：默认 `jieba_v1`、video 基线、搜索评分公式、结果卡均未改变。
- 固定小规模回归集显示 `multilingual_v1` 在 CJK 子串、变音符和非 ASCII 大小写召回上明显优于默认；但索引更大、token 更多，延迟需在真实语料规模上复测，不能据此直接上线默认。
- 后续若要引入 ICU 原生实现，必须新建 profile/version（如 `icu_v1` 对应新的 mapping version）并在扩展语料上复跑同一基准；不得原地改写 `multilingual_v1` 的 token 语义。