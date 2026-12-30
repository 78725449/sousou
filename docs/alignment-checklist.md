# 对齐清单（框架 ↔ 代码）

> **状态**：现行（2026-12-28 建）。**这是台账，不是标准。**
> 它**只记录** `docs/code-quality-standard.md` 这套框架与当前代码之间的差距：
> **不新增任何约束，不扩大框架的适用范围，不作「必须做到」的承诺。**
> 条目可以缓、可以不做（写清理由标 `❌`）；**其中被守卫 / CI 卡住的（A-01..A-05，2026-12-28 已全部清零）是硬约束**，其余都是参考。
> **作用**：`docs/code-quality-standard.md` 里「要求了、但代码还没做到」的每一件事的**唯一清单**。
> 做对齐类工作前先读本文，**不要临时扫描代码库**。
> 改完一行就把状态改成 ✅（或删行）；新发现的缺口加一行，**不要只在提交说明里写**。
> **§ 引用约定**：本文的 `§x.y` 一律指 `docs/code-quality-standard.md` 的章节（除非当场另点了文档名）。

## 怎么用

- 每行 = 一个可验收的缺口；`状态` 用四个：`⏳ 待做` / `✅ 已做` / `⏸️ 建议不做（待拍板）` / `❌ 不做（写明理由）`。
- **`谁做` 列**：两窗口并行时避免撞车（`任意` / `窗口 A` / `窗口 B`）。
- 改完勾 ✅ 后**不删行**（保留痕迹），下次复核看 ✅ 的行是否还成立。
- 来源优先写**标准条款号**（§x.y）或 **TD 编号**，不写「我觉得」。

## 一、守卫白名单的剩余缺口（`architecture_layers.rs`）

白名单「只减不增」的机制：每条守卫都断言「名单里的违规仍存在」（`stale` 检查），
修好一项忘删就红。**当前全部清零**：

| # | 条款 | 白名单（文件） | 剩余 | 状态 | 谁做 |
|---|---|---|---|---|---|
| A-01 | §5.3 T2 测试块不在文件末尾 | `KNOWN_TEST_MODULE_IN_MIDDLE` | **0** | ✅ 2026-12-28 | — |
| A-02 | §3.6 能力层只用窄端口（不拿 `ctx.engine()`） | `ENGINE_IN_FEATURES_WHITELIST` | **0** | ✅ 2026-12-28 | — |
| A-03 | §5.3 T4 参数 >7（**裸写**，不看 `#[allow]`） | clippy `too_many_arguments` | **0**（原 19） | ✅ 2026-12-28 | — |
| A-04 | §4 A-4 handlers 不直接写 storage | `handlers_do_not_write_storage_directly`（新守卫） | **0**（原 3 处 + 视图层 1 个写 helper） | ✅ 2026-12-28 | — |
| A-05 | 「唯一实现」安全词表 / `SafetySentinel` | `safety_wordlists_and_sentinel_have_a_single_implementation`（新守卫） | **0**（原 2 份：algo + core 副本） | ✅ 2026-12-28 | — |

**已清零（`&[]`，仅留作记录，不要回填）**：`MISSING_MODULE_HEADER`（§5.1）、
`KNOWN_TEST_MODULE_IN_MIDDLE`（§5.3 T2）、`NAME_REPEATS_DIR_WHITELIST`（§5.4）、
`KNOWN_UPWARD_IMPORTS`、`FEATURE_SIBLING_IMPORTS_WHITELIST`（§4）、`TOO_MANY_ARGS_ALLOW_WHITELIST`（§5.3 T4）、
`ENGINE_IN_FEATURES_WHITELIST`（§3.6）。

### A-01 明细（✅ 2026-12-28 已清零，白名单 `&[]`）

7 个文件的测试块已全部挪到文件末尾：`handlers/mod.rs`、`features/system/mod.rs`、
`video_vertical.rs`、`console/mod.rs`、`ads.rs`、`models.rs`、`lexical.rs`。
`KNOWN_TEST_MODULE_IN_MIDDLE` 现为空数组。**不要回填白名单**。

### A-02 明细（✅ 2026-12-28 已清零，白名单 `&[]`）

`CapabilityContext` 加两个窄端口方法（`context.rs`，`#[async_trait]`）：
`search(SearchRequest) -> Result<SearchResponse>`、`build_peer_preview_for(peer_id, BotProfileMode) -> Result<PeerPreviewCard>`，
`BotRuntimeContext` 转发到 `self.engine`。两个能力文件改走窄端口：

| 文件:行 | 原调用 | 现调用 |
|---|---|---|
| `crates/sousou-bot/src/features/search/actions.rs:95` | `env.ctx.engine().build_peer_preview_for(...)` | `env.ctx.build_peer_preview_for(...)` |
| `crates/sousou-bot/src/features/search/service.rs:135` | `ctx.engine().search(req.clone())` | `ctx.search(req.clone())` |

> 这是**代码补**（框架对、代码没做到），不是规则改。

### A-03 明细（✅ 2026-12-28 已清零，clippy 计数 0）

原本 `too_many_arguments_allows_do_not_grow` 只数 `#[allow(clippy::too_many_arguments)]`
源码串 —— 把 allow 清零后仍有 19 个**裸写**的超参函数（8~15 个参数）它看不见。
2026-12-28 把这 19 个全部收成 struct / 直接结构体字面量：

- `menu/runtime.rs` 的 5 个渲染 helper → 一个 `RenderScope` 上下文 + `RenderPageRequest`
- `action_env::env`(13) → `EnvArgs`；`execute_action_message`(8) → `ActionMessageInvocation`
- `send_search`(8) → `SendSearchRequest`；`preview_search_request`(9) → `PreviewSearchArgs`
- `run_sub_bot_supervisor`(10) → `SubBotSupervisorArgs`
- `ActorContext::new`(8) 删掉 → 22 处改结构体字面量
- `ScoringPolicy::rank`(8) → `ScoringRequest`；`SlotPolicy::materialize_with_diversity`(10) → `SlotRequest`
  （顺带删掉 0 调用者的死 wrapper `SlotPolicy::materialize`）；`response_from_pack`(10) → `ResponsePage`
- `ep_aliases`(8) → 收已构造的 `EntrypointSpec`
- `SettingsStore::record_search_log`(8) → `SearchLogRecord`（双后端 + 11 调用点）
- `pipeline_golden.rs` 的 2 个测试夹具（peer/doc）→ `PeerMetrics` / `DocStats`

并补上真正的检查落点：CI `workspace` job 加一条**单 lint** 步骤
`cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::too_many_arguments`
（不是全量 clippy——仓库基线还有数百条风格警告，已宣告不做）。

### A-04 明细（✅ 2026-12-28，handlers 写库收口到 features）

`docs/backend-layering-contract.md` §4.7 第 12 条（2026-12-27 立的 A-4）写着 handlers 不得直接写 storage，
但代码有 3 处没跟上、且没守卫：

- `handlers/message_profile.rs` 的 `storage.upsert_user_profile` → `features::system::upsert_user_profile`
- `handlers/reactions.rs` 的两处 `set_document_reactions` / `add_document_reactions`
  → `features::system::set_document_reactions` / `add_document_reactions`
- 顺带把放在视图层的写 helper `result_views::ads::store_keyword_tokens`（写 `query_tokens`）
  挪到 `features::ads::keywords::store_keyword_tokens`（视图层不写 storage）

补守卫 `handlers_do_not_write_storage_directly`：扫 `handlers/` 生产代码里的 `storage.<写动词>`
（`put_`/`upsert_`/`record_`/`save_`/`delete_`/`insert_`/`set_`/`update_`/`create_`/`remove_`/
`add_`/`incr_`/`complete_`/`finish_`/`replace_` 前缀）；读方法不受限；`tests.rs` 等测试文件排除。

### A-05 明细（✅ 2026-12-28，安全词表 / `SafetySentinel` 唯一实现）

原来是「algo 一份实现 + core 一份**手写等价副本**」：

- `sousou-algo::keywords`（`KeywordSets` 词表、`gambling_score`、`fraud_hits`、`find_term` …）
- `sousou-algo::video_vertical`（`SafetySentinel`、`explicit_minor_age`、`infer_nsfw_content`）
- `sousou-core::queries` 手写拷贝了一份 `explicit_minor_age` / `infer_nsfw_content` / `is_safe_keyword`
  和硬编码词表 —— **管理员在后台改词表后，core 这份还读默认值**（热搜/发现过滤用旧词表）。

2026-12-28 统一到 `crates/sousou-core/src/safety.rs`（唯一实现）：

- 词表 + 风险评分 + `SafetySentinel` + `explicit_minor_age` + `infer_nsfw_content` + `is_safe_keyword`
  全部收进 `sousou_core::safety`；`explicit_minor_age` 改为手写扫描（core 不依赖 regex，语义等价）。
- 删除 `sousou-algo/src/keywords.rs` 与 `video_vertical` 的安全实现，`algo` 不再转出安全符号；
  `admin` / `crawler` / `index` / `server` / `bot` 的引用全部改指 `sousou_core::safety`。
- 守卫 `safety_wordlists_and_sentinel_have_a_single_implementation`（`stage5_governance.rs`）：
  这些定义只许出现在 `core/src/safety.rs`，其它 crate 出现同名 `pub struct/fn/const` 即红。

> ⚠️ **这一节的每一项都是「加约束」的选项，不是义务。**
> 框架是软的；**不为「对齐」而给每条规则都配守卫**——守卫少而准 > 守卫多而弱。
> 下面的 `⏳` 是「还没决定要不要做」，不是「已承诺要做」。

| # | 条款 / TD | 现状 | 判断 | 状态 |
|---|---|---|---|---|
| B-01 | §5.4「版本号不许进代码名」 | 已改名 + **守卫已加** | `code_names_do_not_carry_version_suffix`（2026-12-30，TD-022 同步） | ✅ 2026-12-30（TD-022） |
| B-02 | §3.3「端口域顺序一致」 | 无守卫（四处 mod 顺序无断言） | 纯可读性、不改行为；建议不做——守卫只能报「顺序不对」，收益太低 | ⏸️ 建议不做 |
| B-03 | TD-020 | 工具链固定 | 本地 / CI / Docker 统一到 `1.100.1` | ✅ 2026-12-28（`rust-toolchain.toml` + `ci.yml` 3 处 + `Dockerfile`） |
| B-04 | TD-020 | CI 只 `node --check` 2/21 个 JS 文件 | 建议做：一行 `find` 覆盖其余 19 个，零新概念 | ✅ 2026-12-28（`frontend` job 全量 `find … node --check`，21 个） |
| B-05 | TD-020 | 没有白名单「总览」 | 本表 + `core_contract` 输出已够看；建议不做 | ⏸️ 建议不做 |

> 判据一句话：**守卫要减少真实的出错概率**。只报「风格不对」的守卫不加——
> 那类事用 review 和本清单管，不要写成测试。

**已关闭（2026-12-28）**：CI 扩面（`workspace` job：`cargo check --workspace --all-targets`
+ `cargo test --workspace` + `core_contract` 34 条守卫）、storage 按域拆、algo `pipeline/` 拆、
admin `routes/` 拆、§3.3 广告域 `ads/` 目录。

## 三、业务技术债（`docs/tech-debt.md` 的 TD 条目，不重复展开）

只列**状态不是「已关闭」**的，详情回 `docs/tech-debt.md`：

| TD | 一句话 | 状态 |
|---|---|---|
| TD-001 | 收录审核 BOT 能力 vs 榜单「收益功能」能力未统一 | ⏳ |
| TD-004 | 榜单「受益人」的收益归属映射未完整实现 | ⏳ |
| TD-006 | 视频榜候选 2000 条有界窗口 | ⏳ |
| TD-012 | itboy 式完整群管能力未接入执行层 | ⏳ |
| TD-017 | SOSO 剩余收益源与广告变现链路 | ⏳ |
| TD-018 | 广告产品模型与 SOSO 实测标准层偏离 | ⏳ |
| TD-019 | 关键词排名统一流量特征与动态定价未校准 | ⏳ |
| TD-021 | 能力插件三契约的 ④中性结果 / ⑤会话字段 两项 | ✅ ④✅（2026-12-30，ActionOutcome 中性化 + 守卫）/ ⑤✅（2026-12-30，PortCtx 带消息上下文 + command_args / reply 恢复） |
| TD-008 / 009 / 014 / 015 | 挂起（需外部条件或用户拍板） | ⏸️ 挂起 |

## 四、框架改 vs 代码补（改对齐时先问这一个问题）

发现「标准说 X、代码做 Y」时，**先判断是哪边对**，再动：

| 判断 | 动作 | 例 |
|---|---|---|
| **框架对，代码没做到** | 列入上面 A / B 表（⏳），按需要改代码 | A-01（T2 7 文件）、A-02（engine 2 文件） |
| **代码对，框架写错了/过时** | 直接改框架 + 在本表留一行「框架改」痕迹 | 2026-12-28 改的 5 处：`models.rs` 无逻辑 / core 不读 env / `engine.rs` 不改 / 行映射不跨域 / §3.3 域粒度 |
| **两边都不对** | 先写一页方案，**问用户**，不开工 | — |

**别**把「框架改」混进代码重构里当理由（反之亦然）——两种都写清是哪一种。

## 五、复核方式（每次对齐类工作开始/结束各跑一次）

```bash
# 白名单当前剩余条数（应只降不升）
cargo nextest run --offline -p sousou-core --test core_contract
# A-01 / A-02 / B-01 / B-02 的现状
grep -n "const KNOWN_TEST_MODULE_IN_MIDDLE" -A 10 crates/sousou-core/tests/core_contract/architecture_layers.rs
grep -n "const ENGINE_IN_FEATURES_WHITELIST" -A 4 crates/sousou-core/tests/core_contract/architecture_layers.rs
# A-03：裸写超参的检查（应 0 命中；CI workspace job 也跑这条）
cargo clippy --offline --workspace --all-targets -- -A clippy::all -D clippy::too_many_arguments
# A-04 / A-05：两条新守卫在 core_contract 里（同上面的守卫跑法即可）
cargo nextest run --offline -p sousou-core --test core_contract handlers_do_not_write_storage_directly
cargo nextest run --offline -p sousou-core --test core_contract safety_wordlists_and_sentinel_have_a_single_implementation
```

## 六、这份清单**不做什么**

- **不加规则**：清单里的一切都必须能在 `code-quality-standard.md` 找到对应条款；找不到的写进 `docs/tech-debt.md`，不在这里发明规矩。
- **不催活**：`⏳` 意思是「还可以做」，不是「今天要做」。没有被指派就不动。
- **不筛人**：没有优先级排序，也没有「必须完成」的总量承诺——做不做由当时的需要和用户拍板决定。

## 最后更新

2026-12-28（建表；A-01..A-05 ✅ —— 4 张白名单清零 + 2 条新守卫；B 节「候选，非必须」；标准转软成框架）
