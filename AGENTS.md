# AGENTS.md — Sousou（搜搜）

> 本文件是 **sousou 工作仓库** 的约束与约定（不是上游只读副本）。
> 任何 agent / 开发者在本仓库动手前先读完本文件；与根目录 `../AGENTS.md` 冲突时，本文件优先。

## 1. 仓库身份

| 项 | 值 |
|---|---|
| 仓库 | https://github.com/78725449/sousou （private） |
| 远端 | `origin` = 78725449/sousou；`upstream` = ranyu696/maotan（原 PJBL 上游，只读） |
| 基线 | `main` @ `308943b`（复制自 `../suoyin/PJBL`） |
| 许可证 | AGPL-3.0-only（见 `LICENSE`）—— 对外提供网络服务须履行 AGPL 义务 |
| 只读参考 | `../suoyin/` 下所有项目一律只读，不要修改 |

## 2. 第一阶段硬约束：保护视频垂类基线

1. **默认 `VERTICAL_PROFILE=video`**；未配置时走 video。泛化只能新增（`GenericProfile`），不得替换默认、不得改变 video 行为。
2. **任何改动不得改变 video 输出**：同一批查询，`VERTICAL_PROFILE=video` 下排序、过滤、得分拆解须与改造前逐条一致；不一致即回滚该提交。
3. **`SafetySentinel` / 违法红线 / NSFW 判定属于全局安全策略**：任何重构不得删除、弱化或绕过。
4. **视频垂类逻辑（番号归一 `extract_media_codes`、片源指纹 `compute_media_fingerprint`、`evaluate_video_quality`、快捷筛选）只能“委托旧函数”式迁移**到 `VerticalProfile`，不得借重构之名重写算法。
5. 改动前先跑基线：`cargo test --workspace`；不绿不动手。

### 迭代节奏（批量编译）与提交前必过

- 迭代期不要每改一行就全量编译：一个逻辑单元（一个文件 / 一组函数）写完再 `cargo check -p <crate>`（只类型检查不链接，最快）。
- 一个改造项（R-xx）涉及的文件全部写完，统一 `cargo test -p <crate>`；跨 crate 改动或提交前再 `cargo test --workspace`。
- 改 `sousou-core` 会触发全 workspace 重编译：尽量把 core 的改动攒成一批，一次编译。
- 不要 `cargo clean`（D 盘空间紧张）；Windows 本地构建用 `CARGO_PROFILE_DEV_DEBUG=0` / `CARGO_PROFILE_TEST_DEBUG=0`，避免 PDB 过大导致 LNK1201/LNK1318。
- 仓库基线在 rustfmt 1.100 下并非全绿：**不要全量 `cargo fmt`**，只格式化本次改动的文件；提交前检查 diff 不夹带无关格式改动。
- 提交前必过：`cargo check --workspace` + `cargo test --workspace` 全绿；涉及支付再跑 `cargo test -p sousou-payments`。

## 3. 架构约定（泛化与扩展）

- 四类扩展契约：`VerticalProfile`（垂类）、`SourceAdapter` / `Resolver`（采集源）、`RankingStage` / `FeatureProvider`（排序阶段）、数据驱动维度（`categories` / `facets` / `quick_filters`）。
- 插件注册用**编译期静态分派 + 配置开关**；不做动态热加载 / WASM 插件（除非明确立项）。
- 索引文档必须写 `profile_version`；新字段走 **additive migration + 双写 + 回填**，不直接删旧列。
- 搜索分页只走 `cursor` + `section`（`own` / `federated` / 未来 `recommend`，用可扩展字符串）；不要用固定页码。
- 服务面不直接调外部；采集面不直接写服务层表（只经队列 / ingest）。
- 权限判定用 `can(user, action, resource)`，不要硬编码“角色”。
- 账本 append-only；所有扣费必须带幂等键（订单号 / `update_id`）。
- 领域事件先写 `outbox` 表，后续再接消息总线。

## 4. 明确不做 / 需明确批准才做（scope guard）

默认**不要**引入：MinIO/S3 对象存储、ClickHouse、Vue/Nuxt 前端重写、动态插件框架、Bot 切 webhook、Meilisearch/ES 替换 Tantivy、提前拆 `collector-control` / `management-service` 微服务、独立广告类型/提现新表（已有 `ad_campaigns` / `wallets` / `withdrawals`）。

新增第三方依赖或新 crate，必须在 commit message 里说明理由；优先复用 workspace 依赖。

## 5. 数据与迁移

- 迁移文件 `migrations/NNNN_*.sql`，编号连续；**下一个从 `0008` 开始**。
- 只增不删；改类型先加新列 → 双写 → 回填 → 切换读取 → 再清理。
- 时间字段用 `TIMESTAMPTZ`，不要新增 `varchar` 时间。
- 新表带 `created_at` / `updated_at`；资金流水类表只追加。
- 队列任务统一用租约字段（`lease_until / owner_node / attempts`），PostgreSQL 用 `FOR UPDATE SKIP LOCKED`。

## 6. 运行与密钥

- 运行时产物（`data/`、Tantivy 索引、session、日志、测试输出）不入库；本地调试输出放 `../scripts/runtime/<task>/`。
- `.env` 不入库，只维护 `.env.example`。
- 禁止把 token / session / `BOT_API_BASE` 等密钥写进代码、日志与 commit。
- `ADMIN_API_TOKEN`、`PAYMENT_WEBHOOK_SECRET` 必须为随机长串。

## 7. 构建注意

- Rust edition 2024 workspace（9 个 crate）；`sousou-server` 产出 `sousou` 与 `mtproto-login` 两个 bin。
- 所有 HTTP 客户端创建前必须先 `rustls::crypto::ring::default_provider().install_default()`（见 `crates/sousou-server/src/main.rs`）。
- ONNX 为可选 feature：`sousou-index/local_onnx`，默认不启用；启用时 Docker 基础镜像需 glibc ≥ 2.38（debian trixie）。
- 未来低配采集节点 `sousou-agent` 禁止引入 `axum / tantivy / qdrant / fastembed / ort`。

## 8. Crate 速查

| crate | 职责 |
|---|---|
| `sousou-core` | 模型（`tg_peers` / `indexed_documents` / `SearchRequest` / `ScoreBreakdown`）、配置、trait |
| `sousou-storage` | PostgreSQL + Redis（含内存 fallback） |
| `sousou-algo` | 排序管线 `HomeMixerPipeline`、广告、关键词、质量、TGCred、垂类 `video_vertical.rs` |
| `sousou-index` | Tantivy（Jieba/CJK）+ Qdrant 向量 + 引擎 |
| `sousou-crawler` | 三通道采集（`web_mirror` / `mtproto_pool` / 驻留池）、`scheduler`、`curation`、`ai_review` |
| `sousou-bot` | teloxide handlers + render（多 Bot 矩阵 `MultiBotOrchestrator`） |
| `sousou-admin` | axum 后台 API + 嵌入 HTML/JS 后台 + `/feed` Mini App |
| `sousou-payments` | EPUSDT / GMPay 支付 |
| `sousou-server` | 组合根：装配 storage / engine / crawler / bot / admin |

## 9. 改造路线（ID 追踪）

- **P0 基线保护**：R-01 golden tests · R-02 `VERTICAL_PROFILE` 默认 video · R-03 分支 `refactor/generalize`
- **P1 泛化契约（行为不变）**：R-10 `VerticalProfile` trait · R-11 `SearchRequest` 去 `video_filter` 改 `facets` · R-12 管线阶段化 · R-13 索引入口 · R-14 `0008_generalize.sql` · R-15 `categories/facets` · R-16 bot 快捷筛选配置化
- **P2 极搜业务模型**：R-20 `keywords/keyword_targets` · R-21 关键词权重进排序 · R-22 后台关键词/菜单/群管页面 · R-23 群内运营模块 · R-24 统一 `resolve_peer()`（t.me 卡片 → Bot API getChat → MTProto）· R-25 `search_logs` 扩列
- **P3 聚合与分布式采集**：R-30 `sousou-federation` · R-31 快照表 · R-32 cursor + section 搜索接口 · R-33 `tasks` 租约 + `collector_nodes` · R-34 `sousou-agent` · R-35 拆 `collector-control`
- **P4 预留扩展缝**：R-40 outbox 事件 · R-41 `profile_version` · R-42 `resource_owner` + 能力权限 · R-43 指标/API 版本化 · R-44 `bot_instances.profile`

## 10. 协作规则

- 功能开发从 `main` 开 `feat/...` 或 `refactor/...`；`main` 只接受已验证提交。
- commit：`<type>(<scope>): <summary>`，scope 用 crate 名或 `R-xx`，例如 `refactor(algo): R-10 introduce VerticalProfile trait`。
- 不改写已推送历史；禁止 `git push --force` 到 `main`。
- 同步上游：`git fetch upstream && git merge upstream/main`，解决冲突时不得覆盖本地约束（`VERTICAL_PROFILE=video` 默认、SafetySentinel 等）。
