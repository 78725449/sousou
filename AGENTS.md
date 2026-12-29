# AGENTS.md — Sousou（搜搜）

> 本文件是 **sousou 工作仓库** 的约束与约定（不是上游只读副本）。
> 任何 agent / 开发者在本仓库动手前先读完本文件；与根目录 `../AGENTS.md` 冲突时，本文件优先。

> **本文件只写「怎么干活」**：仓库身份、硬约束、构建/测试、协作规则。
> **契约正文不在本文件**：现行口径以 [`docs/README.md`](docs/README.md)「现行契约」表为唯一索引；
> 当前运行基线（Stage 9 结果区 / 菜单三线 / 菜单=品牌）见 `docs/result-region-contract.md`、`docs/menu-brand-contract.md`。
> 2026-12-28 瘦身：原 §11–§18 契约正文逐字迁到 `docs/archive/agents-contracts-2026-12-28.md`。

## 1. 仓库身份

| 项 | 值 |
|---|---|
| 仓库 | https://github.com/78725449/sousou （private） |
| 远端 | `origin` = 78725449/sousou；`upstream` = ranyu696/maotan（原 PJBL 上游，只读） |
| 基线 | `main` @ `308943b`（复制自 `../suoyin/PJBL`） |
| 许可证 | AGPL-3.0-only（见 `LICENSE`）—— 对外提供网络服务须履行 AGPL 义务 |
| 只读参考 | `../suoyin/` 下所有项目一律只读，不要修改 |

## 1.1 用户开发偏好（长期有效，必须遵循）

- **随时以巧思把零散实现统一成优秀架构**：在开发过程中一旦发现前面有杂乱、重复或割裂的实现，应主动停下来提炼统一模型，用一套更干净的架构覆盖并造福已经实现的地方，而不是继续叠加补丁。
- **唯一实现高于兼容旧结构**：设计前提不是“先不破坏现有架构”，而是“先确保架构唯一实现”。如果存在更好的统一方案，应主动重构/替换旧实现与过渡分支，不为兼容旧结构保留第二套实现或并行兼容层。兼容只用于受保护基线（如 video 基线、SafetySentinel）、历史数据迁移和外部协议边界，不能成为继续维护旧架构的理由。
- **对外功能必须带身份与链路 ID（长期契约）**：每个对外入口、命令、按钮、群内功能、MiniApp 操作、互推/跳转都必须从 Telegram 更新或已验证的 initData/深链获取 `tg_user_id`，并携带 `traffic_token` / `search_task_id` 等追踪 ID，统一写入链路事件，保证从入口到后续行为可追溯；不得新增无法取得身份与上下文的裸外链入口。若 Telegram 客观上无法提供用户 ID（如原生外链点击），必须先经过可控桥接（callback、深链 `/start <token>`、MiniApp、`/r/{token}`），或在事件中明确标记 `unknown`，严禁用昵称/用户名模糊匹配冒充真实身份。
- **每次改动先问「能造福哪些既有实现」**：新能力优先做成可复用契约/组件/渲染器，让根欢迎语、节点正文、资料页、Bot/MiniApp/后台预览等共用同一实现；反对堆厚代码与多套并行实现（唯一实现）。
- **交互契约**：文案可编辑、动态数据不可编辑但可内嵌为变量 token；配置变量在系统设置维护；动态变量由后端注册表提供并按页面过滤；具体见 `docs/body-template-contract.md`。

## 2. 第一阶段硬约束：保护视频垂类基线

1. **默认 `VERTICAL_PROFILE=video`**；未配置时走 video。泛化只能新增（`GenericProfile`），不得替换默认、不得改变 video 行为。
2. **任何改动不得改变 video 输出**：同一批查询，`VERTICAL_PROFILE=video` 下排序、过滤、得分拆解须与改造前逐条一致；不一致即回滚该提交。
3. **`SafetySentinel` / 违法红线 / NSFW 判定属于全局安全策略**：任何重构不得删除、弱化或绕过。
4. **视频垂类逻辑（番号归一 `extract_media_codes`、片源指纹 `compute_media_fingerprint`、`evaluate_video_quality`、快捷筛选）只能“委托旧函数”式迁移**到 `VerticalProfile`，不得借重构之名重写算法。
5. 改动前先跑基线：`cargo nextest run --offline --workspace`（或 `cargo test --workspace`）；不绿不动手。

### 迭代节奏（批量编译）与提交前必过

- 迭代期不要每改一行就全量编译：一个逻辑单元（一个文件 / 一组函数）写完再 `cargo check -p <crate>`（只类型检查不链接，最快）。
- 一个改造项（R-xx）涉及的文件全部写完，统一 `cargo test -p <crate>`（或 `cargo nextest run --offline -p <crate>`）；跨 crate 改动或提交前再 `cargo test --workspace`。
- 改 `sousou-core` 会触发全 workspace 重编译：尽量把 core 的改动攒成一批，一次编译。
- 不要 `cargo clean`（D 盘空间紧张）；Windows 本地构建不需要也不应再手工设 `CARGO_PROFILE_DEV_DEBUG=0`（PDB 大小已在 `Cargo.toml` 的 `[profile.dev]/[profile.test]` 中用 `debug = "line-tables-only"` 解决，避免 LNK1201/LNK1318）。
- 仓库基线在 rustfmt 1.100 下并非全绿：**不要全量 `cargo fmt`**，只格式化本次改动的文件；提交前检查 diff 不夹带无关格式改动。
- 提交前必过：`cargo check --workspace` + `cargo test --workspace` 全绿；涉及支付再跑 `cargo test -p sousou-payments`。
- **构建配置**（`.cargo/config.toml` + `Cargo.toml` 的 `[profile.dev]/[profile.test]`）：已设 `rust-lld` 链接器、`debug = "line-tables-only"`、`CARGO_INCREMENTAL=1`，并由 `[env] INCLUDE` 注入 MSVC 头文件路径。不要再手工加 `CARGO_PROFILE_DEV_DEBUG=0` 之类的环境变量（`[profile]` 会覆盖它，且造成往返重编）。

### 测试文件组织（**新增测试务必遵守**）

> 权威口径见 **`docs/code-quality-standard.md` §3.8「测试布局」**（含豁免表），这里只留两句速查。

- 每 crate **只有一个测试目标** `crates/<crate>/tests/<crate>_contract.rs`，子文件放 `<crate>_contract/<域>.rs` 并 `#[path] mod`；不要再新建 `tests/xxx.rs`（每个文件重复链接一遍依赖树）。
- 单测写被测文件底部的 `#[cfg(test)] mod tests`；`sousou-core/tests/fixtures/` 多 crate 共用，**不要移动**。

### 运行测试（已装 cargo-nextest）

- 本机已装 `cargo-nextest 0.9.154`（`~/.cargo/bin/cargo-nextest.exe`）。日常跑测试优先用它：
  - `cargo nextest run --offline --workspace`（全量约 570 个测试，约 20s；`cargo test` 约 44s）
  - `cargo nextest run --offline -p sousou-storage`（只测单 crate）
  - 注意：nextest 跑的是**进程级并行**（默认按 CPU 核数），有共享状态或固定端口的测试需用 `--test-threads 1` 或配置文件限定。
- nextest 内部会调用 `cargo metadata --all-features`，因此它比 `cargo test` 需要更多 feature 依赖（缺包时先 `cargo fetch`，网络可用后再 `--offline`）。
- `--doc` 文档测试 nextest 不支持，仍用 `cargo test --doc`。

## 3. 架构约定（泛化与扩展）

- **crate 内部布局与设计框架见 `docs/code-quality-standard.md`（2026-12-28 转软：默认做法，不是硬规矩）**：四层模型、默认目录布局（域型 / 端口型 / 阶段型 / 插件型）、依赖与导入规则、文件内部顺序、按概念拆分（不按行数）、新代码落位决策、反模式。**新增代码默认按该文落位**；偏离可以，写清理由。**只有守卫测试 / CI 卡住的条目才是硬约束**。
- 四类扩展契约：`VerticalProfile`（垂类）、`SourceAdapter` / `Resolver`（采集源）、`RankingStage` / `FeatureProvider`（排序阶段）、数据驱动维度（`categories` / `facets` / `quick_filters`）。
- 插件注册用**编译期静态分派 + 配置开关**；不做动态热加载 / WASM 插件（除非明确立项）。
- 索引文档必须写 `profile_version`；新字段走 **additive migration + 双写 + 回填**，不直接删旧列。
- 搜索分页只走 `cursor` + `section`（`own` / `federated` / 未来 `recommend`，用可扩展字符串）；不要用固定页码。
- 服务面不直接调外部；采集面不直接写服务层表（只经队列 / ingest）。
- 权限判定用 `can(user, action, resource)`，不要硬编码“角色”。
- 账本 append-only；所有扣费必须带幂等键（订单号 / `update_id`）。
- 领域事件先写 `outbox` 表，后续再接消息总线。

### 3.1 业务流水线协调原则（2026-12-23 锁定）

> **完整契约（统一骨架、功能落位卡、反模式、收尾清单）见 `docs/business-pipeline-coordination.md`**；
> 该文档是新增功能、结构改与重构的统一检查尺，动手前先读它。

一句话：**同一事实只采一次，派生资产只算一次，消费者按能力与权限取用；不复制管线、不建平行事实源。**
来源与能力（`BotAdmin` / `MtprotoResident` / `PublicProfileOnly`）分开；人工优先于模型/规则；先卡后码；反向验收。

## 4. 明确不做 / 需明确批准才做（scope guard）

默认**不要**引入：MinIO/S3 对象存储、ClickHouse、Vue/Nuxt 前端重写、动态插件框架、Bot 切 webhook、Meilisearch/ES 替换 Tantivy、提前拆 `collector-control` / `management-service` 微服务、第二套广告目录/订单表或提现新表（统一广告已落地：产品目录 `ad_slots`、订单状态机 `ad_orders`，`ad_campaigns` 仅为搜索投放影子；钱包/提现已有 `wallets` / `withdrawals`）。

新增第三方依赖或新 crate，必须在 commit message 里说明理由；优先复用 workspace 依赖。

## 5. 数据与迁移

- 迁移文件 `migrations/NNNN_*.sql`，编号连续；**当前最新为 `0068_document_reactions.sql`，下一个从 `0069` 开始**。
- 只增不删；改类型先加新列 → 双写 → 回填 → 切换读取 → 再清理。
- 时间字段用 `TIMESTAMPTZ`，不要新增 `varchar` 时间。
- 新表带 `created_at` / `updated_at`；资金流水类表只追加。
- 队列任务统一用租约字段（`lease_until / owner_node / attempts`），PostgreSQL 用 `FOR UPDATE SKIP LOCKED`。

## 6. 运行与密钥

- 运行时产物（`data/`、Tantivy 索引、session、日志、测试输出）不入库；本地调试输出放 `../scripts/runtime/<task>/`。
- `.env` 不入库，只维护 `.env.example`。
- 禁止把 token / session 等密钥写进代码、日志与 commit。
- `ADMIN_API_TOKEN`、`PAYMENT_WEBHOOK_SECRET` 必须为随机长串。

## 7. 构建注意

- Rust edition 2024 workspace（11 个 crate，含 `sousou-agent`）；`sousou-server` 产出 `sousou` 与 `mtproto-login` 两个 bin。
- 所有 HTTP 客户端创建前必须先 `sousou_bootstrap::ensure_tls_provider()`（A-6：TLS crypto provider 初始化在 `sousou-bootstrap`，core 不持有该副作用）。
- ONNX 为可选 feature：`sousou-index/local_onnx`，默认不启用；启用时 Docker 基础镜像需 glibc ≥ 2.38（debian trixie）。
- 未来低配采集节点 `sousou-agent` 禁止引入 `axum / tantivy / qdrant / fastembed / ort`。

## 8. Crate 速查

| crate | 职责 |
|---|---|
| `sousou-core` | 模型（`tg_peers` / `indexed_documents` / `SearchRequest` / `ScoreBreakdown`）、配置、trait、领域纯函数（brand/bot_profile/notify_templates/body_vars/queries/search_links/token_crypto）|
| `sousou-storage` | PostgreSQL + Redis（含内存 fallback） |
| `sousou-algo` | 排序管线 `HomeMixerPipeline`、广告、关键词、质量、TGCred、垂类 `video_vertical.rs` |
| `sousou-index` | Tantivy（Jieba/CJK）+ Qdrant 向量 + 引擎 |
| `sousou-crawler` | 三通道采集（`web_mirror` / `mtproto_pool` / 驻留池）、`scheduler`、`curation`、`ai_review` |
| `sousou-bot` | teloxide handlers + render（多 Bot 矩阵 `MultiBotOrchestrator`）；**admin 只经 `sousou_bot::admin_api` 调它**（`docs/backend-layering-contract.md` §4 第 10 条）|
| `sousou-admin` | axum 后台 API + 嵌入 HTML/JS 后台 + `/feed` Mini App |
| `sousou-payments` | EPUSDT / GMPay 支付 |
| `sousou-server` | 组合根：装配 storage / engine / crawler / bot / admin |
| `sousou-bootstrap` | 进程级引导（`ensure_tls_provider`：rustls crypto provider 安装）；core 不持有 TLS/IO 初始化 |
| `sousou-agent` | **独立二进制**（低配采集节点：只依赖 core + reqwest + serde + tokio，不依赖 bot/index/algo）；**不参与 crate 依赖图**（没有任何 crate 依赖它）；禁止引入 axum/tantivy/qdrant/fastembed/ort |

## 9. 改造路线（ID 追踪）

- **P0 基线保护**：R-01 golden tests · R-02 `VERTICAL_PROFILE` 默认 video · R-03 分支 `refactor/generalize`
- **P1 泛化契约（行为不变）**：R-10 `VerticalProfile` trait · R-11 `SearchRequest` 去 `video_filter` 改 `facets` · R-12 管线阶段化 · R-13 索引入口 · R-14 `0008_generalize.sql` · R-15 `categories/facets` · R-16 bot 快捷筛选配置化
- **P2 极搜业务模型**：R-20 `keywords/keyword_targets` · R-21 关键词权重进排序 · R-22 后台关键词/菜单/群管页面 · R-23 群内运营模块 · R-24 ~~统一 `resolve_peer()`~~（2026-12-29 已删：与 `web_mirror` 卡片解析重复、无生产调用者）· R-25 `search_logs` 扩列
- **P3 采集与分布式节点**：R-33 `tasks` 租约 + `collector_nodes` · R-34 `sousou-agent`；第三方搜索仅采集适配器，搜索时聚合已停用。
- **P4 预留扩展缝**：R-40 outbox 事件 · R-41 `profile_version` · R-42 `resource_owner` + 能力权限 · R-43 指标/API 版本化 · R-44 `bot_instances.profile`

## 10. 协作规则

- **对齐类工作先读清单**：`docs/alignment-checklist.md` 是「标准要求了、代码还没做到」的对账台账。做「按标准对齐 / 规范整改」前先看它，**不要临时扫代码库**；改完一行就把状态改掉。**台账不是标准**——它不新增约束，条目可以缓、可以不做。
- **分清「框架改」还是「代码补」**：发现框架说 X、代码做 Y 时，先判断哪边对——框架对 → 列进台账按需要改代码；代码对 → 直接改框架并在台账留一行。**框架是默认做法，不是硬规矩**；只有守卫测试 / CI 卡住的条目才算硬约束。
- **多窗口并行**：`git add` 前先看 `git status` 有没有**别人的**未暂存改动；只 add 自己的路径（不要 `git add -A`）；提交前 `git pull --rebase` 再推。
- 功能开发从 `main` 开 `feat/...` 或 `refactor/...`；`main` 只接受已验证提交。
- commit：`<type>(<scope>): <summary>`，scope 用 crate 名或 `R-xx`，例如 `refactor(algo): R-10 introduce VerticalProfile trait`。
- 不改写已推送历史；禁止 `git push --force` 到 `main`。
- 同步上游：`git fetch upstream && git merge upstream/main`，解决冲突时不得覆盖本地约束（`VERTICAL_PROFILE=video` 默认、SafetySentinel 等）。


## 11. 契约正文 → docs（2026-12-28 瘦身迁出）

`AGENTS.md` 只保留**怎么干活**的规则；契约正文（后台 UI 契约、四榜、协议号池、采集编排、任务管理、Bot 引擎、广告）
已逐字迁到 [`docs/archive/agents-contracts-2026-12-28.md`](docs/archive/agents-contracts-2026-12-28.md)（只读留档）。
**现行口径**以 `docs/README.md` 的「现行契约」为准——那里是唯一索引；动手前按它列的表去读对应契约。

## 12. 已知坑与恢复手册

1. **前端资源是 `include_str!` 嵌入的**：改 `admin.js` / `admin.css` 后必须 `cargo build -p sousou-server` 并重启；浏览器还要 cache-bust（`?v=...`）或开新标签，否则会看到旧界面。
2. **Windows 构建**：`.cargo/config.toml` 已配 `rust-lld` + `[env] INCLUDE`（本机 BuildTools 缺 `Auxiliary\Build\vcvars64.bat`，无需再手工执行 vcvars）；debug 信息由 `Cargo.toml` 的 `[profile.dev]/[profile.test]` 控制，**不需要**再设 `CARGO_PROFILE_DEV_DEBUG=0`。只构建 `-p sousou-server`；不要 `cargo clean`（D 盘空间紧张）。
3. **重启竞态**：服务停机时打开的后台会落到 `data:` 错误页，之后导航可能被浏览器策略拦截；关掉错误页或开新标签，不要在错误页上反复 `goto`。
4. **`node --check` 路径**：在 SuperTG 根目录执行 `node --check sousou\crates\sousou-admin\src\admin\admin.js`；不要在 `sousou` 子目录里用相对路径。
5. **旧文档会过期**：导航、迁移编号、权限说明变更时，同步更新 `docs/admin-navigation.md` 与 `PROJECT_STATE.md`（`docs/archive/release-notes.md` 为 2026-12-19 历史存档，不再追加）；不要只改代码。
5b. **文档分类与覆盖规则**：`docs/README.md` 是文档索引（现行契约 / 阶段记录 / 历史存档 三栏）。**阶段/历史文档只追加，不回写旧数字**——它们记录的是「当时的事实」，改动它们等于伪造决策轨迹；新口径写新文档，并在头部声明「与 X 冲突的以本文为准」。活文档（无日期、头部声明为当前口径）才随代码同步更新。已归档目录是 `docs/archive/`。
6. **迁移编号**：当前最新 `0068_document_reactions.sql`，下一个从 `0069` 开始；旧文档里的 0008/0030/0040 等编号已过期。
7. **前端路由**：新增/改名页面必须同步 `SECTIONS`、`NAV_GROUPS`、`pageHead` 面包屑与旧 hash 回落，否则会出现“页面能开但导航不亮/面包屑错位”。

## 13. 协作与交付偏好

- 中文、简洁、先结论后证据；交付时给出改动文件、验证命令、commit。
- 架构优先「可编排、数据驱动、单一实现」；不为一次性需求写第二套组件。
- 先批量改完再统一编译/测试；提交前至少 `cargo check --workspace`，跨 crate 改动再 `cargo nextest run --offline --workspace`。
- 不扩大范围：未明确要求不引入新依赖、不重写前端框架、不拆微服务、不改 video 基线、不弱化 SafetySentinel。
- 参考项目 `../suoyin/` 只读；运行时文件统一放 `../scripts/runtime/<task>/`。
- 用户偏好：页面干净、少说明文字；列表以观察+操作为导向；能行内解决就不弹窗；能配置就不硬编码。
- **协作协议**（历史原文存档：`docs/archive/collaboration-protocol.md`；现行跨项目协作规则见个人 `~/.codex/AGENTS.md`）：需求理解、意图复述、点→类举一反三、影响面扫描、边界声明、卡点上报、收尾自检与纠正沉淀。
- **业务意图表达**：用户可用架构意图 / 场景 / 正例 / 反例表达；代理负责翻译成对象、事实、能力、管线、派生、权限、验收，并替用户补全 `docs/business-pipeline-coordination.md` 的落位卡（用户只回答对/不对/选哪个）。
- **搜索/采集边界**：只走自有索引搜索；第三方搜索只作采集适配器（主流水线 → 审核 → 入库）；长期演进方案存档于 `docs/archive/search-evolution-vision.md`，未经确认不得实施。
- **收录审核与自然位次**：AI 通过只给 G；频道 F 需有界历史完成、群组 F 需主体档案+近期样本+活跃指标完成才写 F 并通知；F→E 满 30 天 → D 预留；自然位次 4D/3E/2F/1G，广告按 G→F→E→D 从低到高扣减。详见 `docs/submission-review-flow.md`。
