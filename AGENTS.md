# AGENTS.md — Sousou（搜搜）

> 本文件是 **sousou 工作仓库** 的约束与约定（不是上游只读副本）。
> 任何 agent / 开发者在本仓库动手前先读完本文件；与根目录 `../AGENTS.md` 冲突时，本文件优先。

> **Stage 9 结果区契约（2026-12-27 已实施）**：结果区局部刷新、`mi:` 交互令牌、动作绑定方式、变量分页与命令注册化已落地，当前运行口径为 Stage 9；契约 `docs/result-region-contract.md`，实施/验收记录 `docs/stage9-result-region-plan-2026-12-26.md`。
>
> **菜单三线运行基线（2026-12-27 阶段 0–9 已完成）**
> - 三线：命令注册表（`sousou-bot/src/commands.rs`，唯一入口、纯路由） / 动作注册表（唯一 `ActionRegistry` + `features/<domain>/` 原子动作） / 菜单编排（只装配与渲染，不实现业务）。新功能只新增 `features/<domain>/` 动作注册与变量声明，不改菜单编辑器核心。
> - 命令：26 条冻结入口；运行时按 `bot / channel / group` 严格查表（不跨作用域兜底）；别名只参与路由；`published` 只控制 Telegram 命令菜单投影、不阻断路由；Channel + Action 由校验禁止；`message.rs` 只保留统一斜杠分发、群搜索门禁与 `/start` 深链/归因例外。
> - 动作：`ActionRegistry` 当前 53 个原子动作 / 26 条入口 / 19 个变量；动作声明 `binding_mode`（Direct/Template/Producer/Internal），后台只列 Direct；群管 9 条治理动作与成员工具（`/verify /mygroup`）注册化并通过 `GroupModerationPort` 执行；克隆 Token 输入态使用 `ActionPrompt`（`bot.clone.token_input`），旧 `PendingInputs` 已删除。
> - 变量：`VariableDef` 支持 `producer_inputs`、`pagination`、`templates`；结果区由 `page_id + variable_key` 标识，支持 `Data.next_inputs` 分页、区域/正文局部刷新、溢出拒绝而非静默截断；动态变量预设宫格与动态结果页保留。
> - 菜单模型唯一为 `sousou-core/src/menu/contract.rs` 的 `schema_version=5` `MenuDoc`：独立 `PageDoc` + 独立 `ButtonDoc`；绑定仅 `Page { page_id } / Action { action_id } / Url { url } / Variable { variable_key, template_key }`。页面导航/返回/首页/页面入口只允许 `Page` 绑定，禁止 `nav.start` 或导航动作。
> - 数据落 `menus` / `menu_revisions` / `bot_menu_bindings`（一个菜单 = 一个品牌，契约 `docs/menu-brand-contract.md`）；禁止任何默认菜单、默认页面、默认正文模板或 `default_doc`。人工同构 v5 快照为 138 页 / 387 按钮；`publish` 必须 `MenuDoc::validate(catalog)` 零违约。
> - 回调只保留 `v5p:<hash>` 页面、`mi:<token>` MenuDoc 交互令牌、`a:<action_id>[:key=value...]` 动态结果页短载荷、`s:` 搜索会话、`t:` 令牌；`r:` 不再存在；未知令牌/字段直接提示失效，不再静默 Ack。旧 `m:` / `g:` / `s|` / `resolve_action_alias` / `nav.start` 等已清零。
> - 前端唯一入口 `BOT管理 → 菜单编排`；左列 BOT/频道/群组选择器 + 文件夹式虚线树；命令来自 `catalog.entrypoints(kind=menu)`；按钮前缀由绑定推导；手机 9:16 常显；右侧三段无页眉页脚；变量来源仅 `catalog.variables` + `schema.body_vars.config`；预览按钮按服务端稳定来源渲染。
> - 预览与 Bot 共用 `menu/runtime` + `ActionRegistry`（preview 零副作用）；`/api/admin/menus*` 为唯一菜单/品牌目录接口；`result_views/` 只保留结果页/数据展示，状态变更在 `features/`。
> - 当前契约文档：`docs/result-region-contract.md`、`docs/command-registry-contract.md`、`docs/bot-menu-contract.md`、`docs/body-template-contract.md`、`docs/stage9-result-region-plan-2026-12-26.md`、`docs/stage8-contract-cleanup-2026-12-26.md`；旧文档在 `docs/archive/`。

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

> 权威口径是 **`docs/code-quality-standard.md` §3.8「测试布局」**（含例外表）。本节只留速查。

- 集成测试按 crate **每 crate 只有一个测试目标**，形如 `crates/<crate>/tests/<crate>_contract.rs`：
  - `sousou-storage` → `storage_contract`（**例外**：另有 `pg_contract_env.rs` PG-only 门禁）；`sousou-server` → `server_contract`；`sousou-core` → `core_contract`；`sousou-index` → `index_contract`；`sousou-crawler` → `crawler_contract`；`sousou-payments` → `payments_contract`；`sousou-algo` → `golden_video`（仅 1 个文件，⏳ 未合并，收敛方向 `algo_contract/`）。
  - `sousou-admin` / `sousou-bot` / `sousou-bootstrap` / `sousou-agent` 目前没有 `tests/`（测试内联在 `src/**` 的 `#[cfg(test)] mod tests`）。
- **新增测试请加进对应 `tests/<crate>_contract/<name>.rs`，并在 `tests/<crate>_contract.rs` 里追加 `#[path = "..."] mod <name>;`**，不要再新建 `tests/xxx.rs` —— 每个 `tests/*.rs` 都会各自链接一份完整依赖树（20 个文件 = 20 次链接、~2.3GB 产物）。
- 子模块内 `include_str!` / `include_bytes!` 是相对**源文件自身目录**解析的；`sousou-core/tests/fixtures/` 是多个 crate 共用的（`sousou-bot/src/features/mod.rs` 与 docs 都按 `sousou-core/tests/fixtures/...` 引用），**不要移动它**，子模块里用 `../fixtures/...` 引用。
- CI 的存储双后端作业跑 `cargo test -p sousou-storage --test storage_contract`（带 PG + Redis，覆盖全部 20 个契约测试）。

### 运行测试（已装 cargo-nextest）

- 本机已装 `cargo-nextest 0.9.154`（`~/.cargo/bin/cargo-nextest.exe`）。日常跑测试优先用它：
  - `cargo nextest run --offline --workspace`（全量 504 个测试约 **19s**，`cargo test` 约 44s）
  - `cargo nextest run --offline -p sousou-storage`（只测单 crate）
  - 注意：nextest 跑的是**进程级并行**（默认按 CPU 核数），有共享状态或固定端口的测试需用 `--test-threads 1` 或配置文件限定。
- nextest 内部会调用 `cargo metadata --all-features`，因此它比 `cargo test` 需要更多 feature 依赖（缺包时先 `cargo fetch`，网络可用后再 `--offline`）。
- `--doc` 文档测试 nextest 不支持，仍用 `cargo test --doc`。

## 3. 架构约定（泛化与扩展）

- **crate 内部布局与设计规范见 `docs/code-quality-standard.md`（2026-12-27 冻结）**：四层模型、标准目录布局（域型 / 端口型 / 阶段型 / 插件型）、依赖与导入规则、文件内部顺序、体量上限（文件 600 行 / 函数 120 行 / 参数 7）、新代码落位决策、禁止事项。**新增代码按该文落位**。
- 四类扩展契约：`VerticalProfile`（垂类）、`SourceAdapter` / `Resolver`（采集源）、`RankingStage` / `FeatureProvider`（排序阶段）、数据驱动维度（`categories` / `facets` / `quick_filters`）。
- 插件注册用**编译期静态分派 + 配置开关**；不做动态热加载 / WASM 插件（除非明确立项）。
- 索引文档必须写 `profile_version`；新字段走 **additive migration + 双写 + 回填**，不直接删旧列。
- 搜索分页只走 `cursor` + `section`（`own` / `federated` / 未来 `recommend`，用可扩展字符串）；不要用固定页码。
- 服务面不直接调外部；采集面不直接写服务层表（只经队列 / ingest）。
- 权限判定用 `can(user, action, resource)`，不要硬编码“角色”。
- 账本 append-only；所有扣费必须带幂等键（订单号 / `update_id`）。
- 领域事件先写 `outbox` 表，后续再接消息总线。

### 3.1 业务流水线协调原则（2026-12-23 锁定）

> 完整契约、功能落位卡与反模式见 `docs/business-pipeline-coordination.md`。所有新增功能、结构改与重构都必须按本节落位。

- **统一骨架**：`业务对象/事实 → 来源×能力档位 → 采集/采样适配器 → 统一文档/事件 → 门禁/标注 → 派生资产 → 消费者/权限 → 验收`。同一事实只采一次，派生资产只算一次，消费者按权限取用；不复制管线。
- **来源与能力分离**：用户提交/主动采集是来源；`BotAdmin` / `MtprotoResident` / `PublicProfileOnly` 是能力档位。F 条件、刷新策略和可开放功能按能力声明决定，禁止用来源名、`peer_type` 或临时 JSON 反推。
- **唯一事实源**：`IndexedDocument`、`group_events`、`traffic_events`、`annotations`、账本等是事实；群活跃快照、群精华、主题分类投影、增长快照、榜单快照只能是事实的派生结果，不得为每个功能新增 per-chat JSON 计数器或平行表。
- **能力先于显示**：同一派生资产可供收录判定、搜索/榜单、群管、后台、通知、推荐复用；但外部群主/用户功能仅按能力开放（如仅 `BotAdmin` 群开放群管/群精华/发言榜），`MtprotoResident` 只做内部画像，`PublicProfileOnly` 不开放群管。
- **人工优先与可审计**：人工 > 模型 > 规则 > 导入（安全硬红线除外）；派生字段保留 source/version/confidence/时间窗/证据，自动重算与搜索投票不得静默覆盖人工结论。
- **先卡后码**：新功能/调整由**代理**根据用户的业务语言/场景/例子/反例填写“业务目标 / 事实源 / 能力档位 / 流水线阶段 / 派生资产 / 消费者权限 / 不做什么 / 反向验收 / 影响面”，用户只确认或纠正，不要求用户先学架构术语或自己填卡；能加适配器或消费者就不改主干；必须改主干时先改契约/影响面/验收。
- **禁止平行管线**：不允许为新功能复制采集、统计、分类、通知或点击反馈；不得让私密邀请绕过 `curate` / `rule_gate` / `record_admission_result` 直接 `indexed`；不得用 `profile-only` 资料卡直接完成群组 F。
- **反向验收**：新功能必须验证“不满足能力时不能越级”、旧基线（video / 搜索 golden / 星索式直链 / 既有交互）不被破坏，并清理旧逻辑。

## 4. 明确不做 / 需明确批准才做（scope guard）

默认**不要**引入：MinIO/S3 对象存储、ClickHouse、Vue/Nuxt 前端重写、动态插件框架、Bot 切 webhook、Meilisearch/ES 替换 Tantivy、提前拆 `collector-control` / `management-service` 微服务、第二套广告目录/订单表或提现新表（统一广告已落地：产品目录 `ad_slots`、订单状态机 `ad_orders`，`ad_campaigns` 仅为搜索投放影子；钱包/提现已有 `wallets` / `withdrawals`）。

新增第三方依赖或新 crate，必须在 commit message 里说明理由；优先复用 workspace 依赖。

## 5. 数据与迁移

- 迁移文件 `migrations/NNNN_*.sql`，编号连续；**当前最新为 `0060_retire_page_menu_kind.sql`，下一个从 `0061` 开始**。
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

- Rust edition 2024 workspace（10 个 crate，含 `sousou-agent`）；`sousou-server` 产出 `sousou` 与 `mtproto-login` 两个 bin。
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
| `sousou-bot` | teloxide handlers + render（多 Bot 矩阵 `MultiBotOrchestrator`）；**admin 只经 `sousou_bot::admin_api` 调它**（§4.10）|
| `sousou-admin` | axum 后台 API + 嵌入 HTML/JS 后台 + `/feed` Mini App |
| `sousou-payments` | EPUSDT / GMPay 支付 |
| `sousou-server` | 组合根：装配 storage / engine / crawler / bot / admin |
| `sousou-bootstrap` | 进程级引导（`ensure_tls_provider`：rustls crypto provider 安装）；core 不持有 TLS/IO 初始化 |
| `sousou-agent` | **独立二进制**（低配采集节点：只依赖 core + reqwest + serde + tokio，不依赖 bot/index/algo）；**不参与 crate 依赖图**（没有任何 crate 依赖它）；禁止引入 axum/tantivy/qdrant/fastembed/ort |

## 9. 改造路线（ID 追踪）

- **P0 基线保护**：R-01 golden tests · R-02 `VERTICAL_PROFILE` 默认 video · R-03 分支 `refactor/generalize`
- **P1 泛化契约（行为不变）**：R-10 `VerticalProfile` trait · R-11 `SearchRequest` 去 `video_filter` 改 `facets` · R-12 管线阶段化 · R-13 索引入口 · R-14 `0008_generalize.sql` · R-15 `categories/facets` · R-16 bot 快捷筛选配置化
- **P2 极搜业务模型**：R-20 `keywords/keyword_targets` · R-21 关键词权重进排序 · R-22 后台关键词/菜单/群管页面 · R-23 群内运营模块 · R-24 统一 `resolve_peer()`（t.me 卡片 → Bot API getChat → MTProto）· R-25 `search_logs` 扩列
- **P3 采集与分布式节点**：R-33 `tasks` 租约 + `collector_nodes` · R-34 `sousou-agent`；第三方搜索仅采集适配器，搜索时聚合已停用。
- **P4 预留扩展缝**：R-40 outbox 事件 · R-41 `profile_version` · R-42 `resource_owner` + 能力权限 · R-43 指标/API 版本化 · R-44 `bot_instances.profile`

## 10. 协作规则

- 功能开发从 `main` 开 `feat/...` 或 `refactor/...`；`main` 只接受已验证提交。
- commit：`<type>(<scope>): <summary>`，scope 用 crate 名或 `R-xx`，例如 `refactor(algo): R-10 introduce VerticalProfile trait`。
- 不改写已推送历史；禁止 `git push --force` 到 `main`。
- 同步上游：`git fetch upstream && git merge upstream/main`，解决冲突时不得覆盖本地约束（`VERTICAL_PROFILE=video` 默认、SafetySentinel 等）。

## 11. 运营后台交付契约（2026-12 阶段）

### 11.1 页面骨架

- **列表页唯一实现 `dataTable(...)`**：禁止在新页面手写 `<table>`、自绘行或第二套勾选/批量条。已有自绘表也必须迁移到 `dataTable`。
- 列表页统一结构：`toolbar → table-modern → bulkbar`。页面级动作（刷新、新建、导出、批量）全部收进首行 `toolbar`，右上角不再单独放刷新。
- 表单页统一 `formCard / form-grid / form-actions`；分区卡片 + 响应式两列 + 吸底操作条。
- 页面不写大标题和说明段落：位置由 `pageBar` 面包屑表达；口径解释放在列头 `infoDot` 的 hover/点击提示里。
- 空态、加载态、错误态必须复用现有组件，不各页自造。

### 11.2 行内控件与批量

- 列表优先行内控件：下拉、开关、输入、状态、评级、操作按钮。能行内解决就不弹窗。
- `selectMenu` 是唯一下拉实现：选项居中、无滚动条、点击外部 / Esc 关闭。
- 勾选后才出现 `bulkbar`；未定稿的批量动作只做基础交互，**不要提前接后端**，等页面需求冻结后逐页接入。
- 类型、状态、分类、评级、能力等必须来自后端字典或 `app_settings`，**禁止在 UI 写死分类/枚举**。
- 数字列用 `num` 右对齐；排序按钮放行末列，不为排序单独改布局。
- **分类选择器全局统一 `.select-menu.select-cat` 132px（`:root` 变量 `--select-cat-w`）**；页面不得单独写分类选择器宽度。

### 11.3 视觉语义

- 单色 chrome；颜色只表达含义（状态、金额方向、评级）。不做渐变、重阴影。
- 状态三色：**已收录绿 / 待审核黄 / 已下架红**。
- 资源档位与广告档位分开：资源生命周期为 **G 浅收录 → F 全量收录·新秀期 → E 新秀期满 → D 预留**；A/B/C 保留给广告档位（按时长租用）。旧 A–E 质量评级不再用于资源展示；颜色：D 灰蓝、E 蓝、F 琥珀、G 灰。
- 内容过滤：🔞 与白点都放在 20×20 同盒子里，垂直对齐。
- 导航图标用内联 SVG，不用 emoji；侧栏一级多子项默认折叠（一次只开一个），单页一级项直接跳转（如「控制中心」）。
- 侧栏可收起为图标栏；折叠状态存 `localStorage` 的 `sousou.admin.nav.collapsed`，移动端不启用折叠。
- 列表不显示「共 N 条」这类统计文案；空态放容器中心。

### 11.4 搜索分析展示

- **控制中心是搜索分析唯一入口**；`#analytics` 作为旧链接自动回落到 `#overview`。
- 时间范围切换放在「近 N 天搜索量」面板标题右侧；KPI、图表、热门词、零结果词共用同一 `days` 数据源。
- 控制中心顺序固定为：待处理 → 搜索分析 KPI → 资金 → 内容与流量 → 后台任务 → 近 N 天搜索量 / 零结果词 / 热门词 → 机器人。
- 搜索分析不再单开子导航，避免同一份数据出现两套视图。

### 11.5 热搜榜与内容分类契约（2026-12-16 锁定）

> 详细契约与验收清单见 `docs/hot-ranking-contract.md`。以后涉及热搜、分类、Bot 热搜/发现页、MiniApp 热搜/发现页的改动，先读该文档。

**热搜榜：自然热度榜 + 人工干预层**

- 热搜词来自真实搜索行为：`search_logs` 按时间窗聚合出的搜索次数；默认按自然热度（搜索次数 DESC）排序。
- 后台允许人工干预：拖拽调整顺序、启用/停用、归类。**人工顺序优先于自然热度**；拖拽后写 `hot_keyword_meta.sort` 落盘。
- 后台热搜榜单列：`拖拽排序 / # 序号 / 热搜词 / 搜索次数 / 内容分类 / 状态开关`（无复选框列），所有列显示区域居中；`#` 只是展示序号，不参与排序计算；内容分类列为只读标签，不再使用选择器；顶部不再提供「新建热搜词」按钮。
- 彻底移除 `pinned / hidden / weight` 三列及其语义；不得以 `discover_weight`、`rank_reason` 等名义重新引入。
- 表格布局与收录列表一致：使用自动表格布局按内容分配列宽，不写死百分比；所有列显示区域居中。
- 状态是 `enabled` 开关：关闭后不对外展示（Bot / MiniApp），后台仍保留，可重新开启。
- 后台热搜榜单顺序 = Bot 热搜按钮顺序（从左到右、从上到下）= MiniApp 热搜列表顺序。三端必须共用同一套排序逻辑，禁止各自排序。
- 未人工编排的新自然词按热度追加在已编排区之后；后台拖拽后进入人工顺序。

**内容分类：人工创建的类别体系**

- 分类是人工创建、排序、启停的频道/群组内容类别，不是自动聚类附属品；**不维护分类关键词词表，也不用词面匹配兜底归类**（`hot_categories.keywords` 仅保留历史字段，不参与归类/展示）；热搜词的分类字段语义是「命中分类」：用户搜索该关键词后，以命中的首条内容所属分类写入 `hot_keyword_meta.category_id`（来源 peer 内容分类优先，命中成人内容且无分类时归入「成人内容」）。**分类页关键词 = 曾经命中该分类内容的搜索关键词，按时间窗搜索次数降序；无命中记录即空态。** 关键词排名广告只能从关键词搜索次数了解曝光，不决定自然命中。
- 后台分类列表：`拖拽排序 / # / 图标 / 名称 / 状态（开关）/ 操作`（无复选框列、无顶部工具栏容器），所有列显示区域居中；顺序写 `hot_categories.sort`，状态写 `enabled`，实时生效；图标/名称列双击行内编辑；操作列位于末尾，以 🗑️ 表情按钮表示；列表底部固定一行居中 `+`，点击后在行内输入新分类图标与名称（✓ 保存 / ✕ 取消）即可新增；列表不限制内部容器高度，随页面自然滚动。
- 分类列表不设复选框列；`#` 序号保留；布局与收录列表一致。
- 后台分类顺序 = Bot 发现页按钮顺序（从左到右、从上到下）= MiniApp 发现页左侧分类导航顺序（从上到下）。
- 预置分类与人工新建分类完全同权：同一套增删改、拖拽、启停逻辑；运行时分类只来自数据库，`BUILTIN_CATEGORIES` 仅用于内存演示/测试播种。
- 删除分类后，关联热搜词的 `category_id` 置空为「未分类」。

**数据模型目标**

- `hot_keyword_meta` 只保留：`keyword / category_id / enabled / sort / created_at / updated_at`。
- `hot_categories` 保持：`id / slug / emoji / name / keywords / sort / enabled / created_at / updated_at`。
- 迁移 `0027` 负责 `hidden → enabled` 数据迁移并删除 `pinned / hidden / weight`，保留 `sort`。

**禁止的旧理解**

- 「热搜榜是纯人工编排，与搜索热度无关」——错；自然热度是默认顺序来源。
- 「自然热搜区和运营推荐区分两段」——错；热搜榜只有一张统一序列。
- 「置顶/隐藏/权重是必要字段」——错；靠拖拽、状态开关和分类解决。
- 「预置分类需要运行时兜底」——错；分类只来自数据库。

### 11.6 运维页面契约（2026-12-17 锁定）

- 术语：`渠道` = Bot；`来源` = 用户 / 受益人；`类型` = 频道/群组；`内容` = 视频/图片/音乐/消息/文件；`状态` = 生命周期；`评级` = 频道/群组档位 + 内容条数；`分类` = 内容分类（含风险分类，全部平级）。
- **资源与链接合并展示**：不再保留独立的「资源」「链接」列，内容合并进「类型」「内容」列——对应列同时显示标签与内容。
- **渠道 / 来源 / 类型 / 内容 统一两行展示（2026-12-21 锁定）**：
  - 上行 = 昵称/标题（点击 = 站内落点）：渠道 = Bot 昵称（点 → 本页渠道选择器切该渠道）；来源 = 用户昵称（点 → 本页搜索框搜该 UID）；类型 = [类型图标] 频道/群组标题（点 → 内容索引 `?resource=<id>`）；内容 = [内容图标] 内容标题（暂无站内落点）。
  - 下行 = 用户名/链接（点击 = 站外 t.me 外链）：渠道 = `@bot_username`；来源 = `@username`；类型 = `t.me/username`；内容 = 内容 t.me 链接。
  - 无用户名：上行昵称、下行 UID，两行同为一个站内链接（无外链）；无昵称：上行 UID、下行 `@username` 外链。
  - 用户昵称/@username 来自展示缓存 `tg_users`（Bot 消息/回调/MiniApp 验签顺手写入）；身份唯一事实仍是 `tg_user_id`。
- **处置风险内容列只显示真实内容**：仅当事件 `content_kind` 非空时渲染内容标题与内容链接，否则显示 `—`；不得把频道/群组标题或链接误放入内容列。
- 列表列固定：
  - 用户列表：`渠道 / 来源 / 频道/群组 / 状态 / 近期搜索 / 广告 / 推广金 / 群收益 / 累计收益 / 累计充值 / 当前余额 / 操作`。状态正常时操作 = 封禁，封禁时操作 = 解除；频道/群组数量可点击跳频道群组并按来源筛选。
  - 频道群组：`渠道 / 来源 / 类型 / 人数 / 状态 / 评级 / 分类 / 标记 / 操作（索引开关）`；状态只有 `已索引 / 已隐藏`；去「内容」筛选器；评级 chip 只读不跳。
  - 内容索引（原「内容收录」改名，路由 `#collection-items`）：`渠道 / 来源 / 类型 / 内容 / 状态 / 指标 / 标记 / 操作（索引开关）`；状态只有 `已索引 / 已隐藏`；分类筛选器保留。
  - 收录审核（`#submission-queue`）：`渠道 / 来源 / 类型 / 人数 / 状态 / 评级 / 分类 / 标记 / 查看`；状态只保留审核流程（`待审核/待评级/未通过/已驳回`），已通过退出工作台；类型/分类只读，改到抽屉里编辑；去掉来源选择器。
  - 处置风险（原举报处理 / `#reports`）：`渠道 / 来源 / 类型 / 内容 / 状态 / 原因 / 操作（下架 / 警告 / 忽略）`；同时承载用户举报与风险预警事件，除原因外展示口径一致。
- 顶部工具栏统一：`选择器 → 输入框 → 搜索 → 刷新`；资源/审核/风险页选择器顺序固定为 `渠道 / 来源 / 类型 / 内容 / 状态 / 分类`（无该维度的页面省略）；用户列表为 `渠道 / 状态`；处置风险不含分类选择器。
- 状态选项：用户列表 `全部状态/正常/封禁`；频道群组与内容索引 `全部状态/已索引/已隐藏`；收录审核 `全部状态/待审核/待评级/未通过/已驳回`；处置风险 `全部状态/待处理/已下架/已警告/已忽略`。
- **全局可见性状态（2026-12-21 锁定）**：`tg_peers.status` 与 `indexed_documents.status` 只有 `indexed`（已索引）/ `hidden`（已隐藏）两态；但主体总开关与单条内容开关必须分离：主体关闭只做 effective hidden，不改写单条状态；主体开启只恢复单条原本为 indexed 的内容。黑名单规则/下架 = 写 `hidden`；`admission_reviews.flow_status` 去掉 `down`。
- **标记列（2026-12-21 锁定）**：唯一推导 `sousou_algo::peer_marks` / `document_marks`，前端只渲染 `marks: [{key, emoji, label}]`。主体：🔞成人 / 🎭高仿 / ⚠️低质 / 🚫无效 / 🎰网赌 / 💸诈骗·洗钱 / ⛔涉未成年 / 🚫违法 / 🌐非中文 / 📏规模太小 / 🧭导航刷量 / ♻️重复 / 📢纯广告号 / 🔑关键词堆砌 / 🤔需人工判断（已通过与未通过的行都显示）。内容：🔞成人 / ⛔安全红线 / ⛔涉未成年 / 🎰网赌 / 💸诈骗·洗钱 / 🔑关键词堆砌 / 📢违规广告 / ⚠️低质 / 🎣诱饵短片 / ⏱短视频预览 / ♻️重复（跨频道 simhash ≥3）；由 `document_marks` 按 `DocKind` 分派，视频垂类标记仅对 `Video` 生效。
- 分类全部平级：UI 不区分主题分类 / 风险分类，不分组、不加 kind 文案；风险分类与普通分类共用同一分类字典与筛选。
- 列表表头统一居中；6 选择器页面（频道群组 / 内容收录 / 收录审核 / 处置风险）顶部选择器宽 88px（132 × 2/3）；列表内频道/群组类型只读标签，不再使用行内选择器，统一使用风控审核页的类型标签样式（宽度随内容约 60px；在纵向 `.cell-main` 中必须置于 `.row` 内或 `align-self: flex-start`，避免被 flex stretch 拉宽）。
- 按钮语义：处置风险的下架红、警告黄、忽略绿；收录审核的收录绿、驳回红。红/黄/绿语义按钮统一为描边样式（透明底 + 语义色文字与边框，悬浮时才铺浅色底），不要实心填充。内容收录的指标列按四行展示（转发/表情/评论/浏览）。
- 规则中心顶部容器按钮统一：收录规则为「保存」，下架规则为「下架」，下架规则与命中规则的全量重审按钮统一为「重审」；下架规则顶部搜索输入框与命中规则页一样自适应占满可用空间。
- 状态标签语义：`待审核`、`待处理`统一用黄色（`warn`），`待评级` 用橙色（`orange`）；明暗主题下保持一致，不要误改 `待打款`、`待支付` 等其它状态的既定配色。
- 审核详情抽屉：唯一人工通道，展示基本信息 / AI 初筛产出（可编辑为人工结论）/ 审核操作（收录/驳回 + 类型 + 驳回理由 + 应用）。
- 数据：迁移 `0032` 增加 `source_bot_username`、`snapshot`、`user_bans`；迁移 `0033` 扩展 `content_reports`（`event_type=report|risk_warning`、`snapshot`、状态增加 `warned`）；风险事件统一入口 `create_moderation_event`；风险预警自动触发待接算法（TD-014）。
- 频道群组页面不再保留历史设置 / 恢复 / 详情抽屉；用户封禁当前仅后台记录，搜索拦截待后续接入（TD-013）。

## 11.9 项目状态板

- 当前阶段、本轮范围、未决决策、已知缺口与「下一步」统一记录在仓库根 `PROJECT_STATE.md`；新会话先读它，收尾时更新它。
- 运维管理子导航顺序（2026-12-21 已落地）：`用户列表 / 频道群组 / 收录审核 / 内容索引 / 处置风险 / 规则中心`。

## 11.9.1 内容全量入库、索引开关与封禁拦截（2026-12-21 锁定）

- **后台是数据面**：所有进入入库流程的内容（含安全红线 / 涉未成年 / 网赌 / 诈骗 / 关键词堆砌 / 低质 / 广告）一律写入 `indexed_documents`，不丢弃、不物理删除；`ValueGate` 只决定默认可见性。`GateReason`：`safety_redline` / `csam` / `gambling` / `fraud` / `keyword_stuffing` / `low_value_noise` / `lure_ad` / `promotion` / `cross_posted_ad` → 默认 `hidden` + `gate_reason`，不写全文/向量索引。
- **索引开关不锁死**：后台可把任何隐藏行打开为 `indexed` 并进入索引（`has_vector` 为真时重建向量），也可随时关闭；关闭只从全文/向量移除，DB 行保留。主体总开关控制整体可见性，不覆盖单条开关。
- **安全策略不弱化**：`SafetySentinel` 的检测、默认隐藏、主体级风险累计/转人工与名称/简介硬红线黑名单/下架逻辑保留；保留数据行用于后续特征聚类与风控，不改变前台搜索的二次处理。
- **评分体系保持现状**：本轮不改 `content_quality` / 四榜算法；后续基于主体多维数据再做综合评分。
- **召回过滤提前**：`lexical`/`vector` 取回时先判 `doc.is_indexed()`，隐藏内容不占召回名额；`rebuild_vectors` 只重建 `indexed`。
- **封禁拦截**：`get_user_ban(uid)` 统一闸门 —— Bot 消息/回调入口、MiniApp `explain_search` 入口；封禁/解封通过通知层告知本人。

## 11.10 通知层契约（2026-12-21 锁定）

- **边界**：用户动作 → handler 直接 `send_message`（交互回执，不进通知层）；**系统事件 → 通知层**（审核结果、封禁/解封、提现结果、子 Bot 停用、关键词到期）。
- **唯一实现**：`sousou-bot/src/notify.rs`（模板注册表 + 渲染 + 校验）+ `jobs.rs` 的 `job_kind="notify"` 分支；入队 `jobs::enqueue_notify(storage, bot, uid, template, vars, dedupe_key, buttons)`，落 `bot_jobs`（复用租约/重试）。
- **幂等**：`dedupe_key` 必须是**事件身份**（如 `admission:{id}:approved`、`user_ban:{uid}:{ts}`），重复触发只发一条。
- **重试**：瞬时错误（429/5xx/网络）重试 3 次；**终态错误**（bot blocked by user / chat not found / user deactivated / PEER_ID_INVALID / CHAT_WRITE_FORBIDDEN）直接算完成，不重试。
- **模板可编辑**：默认文案在 `notify::TEMPLATES`，覆盖值存 `app_settings.notify_templates`（JSON map）；系统设置页「通知模板」区块编辑，留空或改回默认 = 恢复内置文案；变量用 `{变量名}`，校验复用 `body_vars`（配置变量全局可用 + 模板声明的动态变量）。
- **接口**：`GET/POST /api/admin/notify-templates`。

## 11.11 长期架构目标与里程碑决策（2026-12-21 锁定）

> 详细目标、影响面地图与验收清单见 `docs/architecture-target.md`；本节为硬约束摘要。

- **多节点是第一天约束**：当前节点是 `Node 0`，可承担全部角色；任务必须可租约、接口可续传、检查点/索引分片/会话共享；不得把进程内存作为事实源。采集、索引、搜索、推荐都必须按可多节点扩展设计。
- **领域模型 → Pipeline → Adapter**：先固定 Subject / Content / User / ProductSurface / IndexSplit / CrawlCheckpoint 等事实与不变量，再长候选源、过滤、排序、槽位与展示适配器；不为假想需求造平行实现。
- **抄机制与领域抽象，不照搬平台专属实现**：借鉴 Tantivy / Quickwit 的不可变段、DocMapping(stored/indexed/fast)、批提交、快照、检查点、剪枝、split/catalog、root/leaf 多节点契约；借鉴 the-algorithm 的候选源、特征、打分、过滤、槽位、已看/疲劳、游标、用户信号、Product/Mixer Pipeline 抽象；不照搬 follow graph、SimClusters/RealGraph 现成权重、重 ML 模型；多节点/分布式索引/表示学习等能力即使本期不启用，也必须预留领域模型、端口与配置位。
- **F 完成后置**：人工通过只代表进入全量/群组档案采集；频道 F 需有界历史完成，群组 F 需主体档案 + 近期活跃样本 + 活跃指标 + 分类/风险标记完成（不要求全量历史）；只有完成事件后才写 F 并通知，失败保留原状态并暴露原因。
- **发现页口径**：Bot 顶部推荐区是频道/群组/内容结果，实体槽位用 D4E3F2G1 动态补位，换一批仅 Bot；MiniApp 不加顶部实体推荐区/换一批，只做分类 → 个性化关键词排名；关键词排序不套 D/E/F/G。
- **用户画像分层**：`UserPreference`（显式：城市/领域/内容类型/语言/日报订阅）与 `UserBehaviorProfile`（由交通事件/search_tasks 推断、时间衰减）分开；显式优先；城市仅情境软信号；MiniApp 身份必须经 `webapp_session` 验签。
- **日报走通知层**：复用 `notify.rs` + `bot_jobs` + `notify_templates`，作为 DiscoveryEngine 的 Consumer；不新建平行推送/推荐系统。
- **Bot 管理员采集**：被收录频道/群组必须 Bot 管理员并保存权限快照；频道增量靠 `channel_post` + WebMirror/MTProto 对账，群组靠 Bot 增量/近期样本/活跃聚合，不追全量历史；Bot 降权/移除即停止增量采集；Bot API 不提供任意历史或成员枚举。
- **克隆 BOT 后台**：`BOT管理` 下分 `系统BOT / 克隆BOT`；用户列表 `频道/群组/bot` 为三个独立落点；克隆 BOT 列 来源/渠道/类型/人数/功能状态/操作 + 每日增长抽屉；`bot_username` 统一作为渠道身份并进入运维来源渠道选项。
- **影响面先行**：每次冻结契约或评审验收基线，必须按 `docs/architecture-target.md` 第 7 节列出代码/表/接口/UI/测试/文档影响面；未列项视为漏项。

## 12. 已知坑与恢复手册

1. **前端资源是 `include_str!` 嵌入的**：改 `admin.js` / `admin.css` 后必须 `cargo build -p sousou-server` 并重启；浏览器还要 cache-bust（`?v=...`）或开新标签，否则会看到旧界面。
2. **Windows 构建**：`.cargo/config.toml` 已配 `rust-lld` + `[env] INCLUDE`（本机 BuildTools 缺 `Auxiliary\Build\vcvars64.bat`，无需再手工执行 vcvars）；debug 信息由 `Cargo.toml` 的 `[profile.dev]/[profile.test]` 控制，**不需要**再设 `CARGO_PROFILE_DEV_DEBUG=0`。只构建 `-p sousou-server`；不要 `cargo clean`（D 盘空间紧张）。
3. **重启竞态**：服务停机时打开的后台会落到 `data:` 错误页，之后导航可能被浏览器策略拦截；关掉错误页或开新标签，不要在错误页上反复 `goto`。
4. **`node --check` 路径**：在 SuperTG 根目录执行 `node --check sousou\crates\sousou-admin\src\admin\admin.js`；不要在 `sousou` 子目录里用相对路径。
5. **旧文档会过期**：导航、迁移编号、权限说明变更时，同步更新 `docs/admin-navigation.md` 与 `PROJECT_STATE.md`（`docs/release-notes.md` 为 2026-12-19 历史存档，不再追加）；不要只改代码。
5b. **文档分类与覆盖规则**：`docs/README.md` 是文档索引（现行契约 / 阶段记录 / 历史存档 三栏）。**阶段/历史文档只追加，不回写旧数字**——它们记录的是「当时的事实」，改动它们等于伪造决策轨迹；新口径写新文档，并在头部声明「与 X 冲突的以本文为准」。活文档（无日期、头部声明为当前口径）才随代码同步更新。已归档目录是 `docs/archive/`。
6. **迁移编号**：当前最新 `0060_retire_page_menu_kind.sql`，下一个从 `0061` 开始；旧文档里的 0008/0030/0040 等编号已过期。
7. **前端路由**：新增/改名页面必须同步 `SECTIONS`、`NAV_GROUPS`、`pageHead` 面包屑与旧 hash 回落，否则会出现“页面能开但导航不亮/面包屑错位”。

## 13. 协作与交付偏好

- 中文、简洁、先结论后证据；交付时给出改动文件、验证命令、commit。
- 架构优先「可编排、数据驱动、单一实现」；不为一次性需求写第二套组件。
- 先批量改完再统一编译/测试，避免反复编译拖慢进度；提交前至少 `cargo check --workspace`，跨 crate 改动再 `cargo nextest run --offline --workspace`（或 `cargo test --workspace`）。
- 不扩大范围：未明确要求不引入新依赖、不重写前端框架、不拆微服务、不改 video 基线、不弱化 SafetySentinel。
- 参考项目 `../suoyin/` 只读；运行时文件统一放 `../scripts/runtime/<task>/`。
- 用户偏好：页面干净、少说明文字；列表以观察+操作为导向；能行内解决就不弹窗；能配置就不硬编码。
- 协作协议（2026-12-20 锁定）：需求理解、意图复述、点→类举一反三、影响面扫描、边界声明、卡点上报、收尾自检与纠正沉淀，统一遵循 docs/collaboration-protocol.md；该文档是用户沟通偏好与协作方式的权威来源，不能只靠用户重复解释或记住模板。
- 业务意图表达（2026-12-23 锁定）：用户可以用架构/模块/流水线级的抽象意图、一个具体场景、一个正例和一个反例表达；代理负责向下翻译成对象/事实/能力/管线/派生/权限/验收，先复述并替用户补全功能落位卡，用户只需回答对/不对/选哪个。不得要求用户先讲清字段、接口、模块或自己填卡；细节不足时由代理给 2–3 个选项和推荐。
- 搜索/采集演进边界（2026-12-20 锁定）：当前以关键词搜索为主链路先行落地；全局 QueryPlan、全局多路召回、统一候选池、成熟度/飞轮、离线教师蒸馏等长期方案仅存档于 `docs/archive/search-evolution-vision.md`，未经重新评估与确认不得作为当前全局改造实施。
- 第三方搜索采集边界（2026-12-20 锁定）：搜索群 / 第三方 Bot 只作为采集适配器，产出候选链接/用户名并进入 maotan 主流水线（首屏 → 门禁 → 审核 → 历史 → 入库）；不直接进入搜索结果页，当前不做搜索时聚合；不新建平行采集/入库捷径。
- 收录审核与自然位次（2026-12-20 锁定）：风控审核改名收录审核；列表列 渠道/来源/类型/人数/状态/评级/分类/标记/查看（评级只读 D+/E+/F+/G+，原风险列改名标记）；AI 通过只给 G（浅收录），人工确认后进入全量采集，**频道 F 需有界历史完成、群组 F 需主体档案+近期样本+活跃指标完成，完成才写 F 并通知**；F 满 30 天 E，D 预留；搜索与智能推荐自然位次 4D/3E/2F/1G，广告按 G→F→E→D 从低到高扣减，广告占满整页时首页全广告、不做自然位次计算；详见 docs/submission-review-flow.md。

## 14. 四榜列表契约与技术债（2026-12-16 锁定）

- 四榜（新秀/频道/群组/内容）后台列表契约见 `docs/ranking-board-contract.md`；技术债登记见 `docs/tech-debt.md`。原「视频榜单」在后台更名为「内容榜单」（内部路由 `ranking-video` 兼容）。四榜直接复用运维管理页面：新秀/频道/群组 = `renderCollection`（频道群组页，`/api/admin/peers/manage`），内容 = `renderCollectionDocs`（内容索引页，`/api/admin/collection-items`）。四榜列与来源页对齐；状态默认「全部状态」；频道/群组榜单不再提供类型选择器（本身就是单一类型）。
- 榜单限制：状态筛选默认「全部状态」（已索引/已隐藏），关掉开关行立刻变「已隐藏」；新秀榜单额外只显示 `tier=F`；频道榜单固定 `kind=channel`、群组榜单固定 `kind=group`；内容榜单不限制内容类型。四榜列与对应运维页完全一致（新秀/频道/群组 = 渠道/来源/类型/人数/状态/评级/分类/标记/操作；内容 = 渠道/来源/类型/内容/状态/指标/标记/操作），不提供添加按钮。
- 四榜顶部工具栏：新秀/频道/群组榜单为 `渠道 / 来源 / 状态 / 分类`（新秀另带 `类型`）；内容榜单为 `渠道 / 来源 / 类型 / 内容 / 状态 / 分类`；均为选择器 → 搜索输入框 → 搜索 → 刷新；不提供添加按钮。
- 内容分类与命中规则列表不限制内部容器高度（`.table-wrap` 取消 `max-block-size` 限制、`overflow: visible`），随页面自然滚动。
- 旧榜单列表的「收益功能」列已随页面复刻移除；审核风控能力与收益能力统一仍见 `docs/tech-debt.md` TD-001。

## 15. 四榜算法与定时重算契约（2026-12-16 锁定）

- 四榜评分唯一实现：`crates/sousou-algo/src/rankings.rs`（纯函数 `evaluate_channel/evaluate_group/evaluate_video/evaluate_newcomer` + `grade_of`）；后台与重算都必须调用它，禁止另写一套。
- 权重/门槛唯一来源：`app_settings.ranking_weights`（后台「运维管理 → 规则中心 → 收录规则」）；默认值 `BoardWeights::default()`。
- 统一排序优先级：`pinned` → 人工 `sort`（>0）→ 算法 `score` 降序；算法条目 `sort=0`、`meta.source="algorithm"`；人工条目 `meta.source != "algorithm"` 时算法重算不得覆盖其 title/kind/meta。
- 重算入口唯一：`sousou-admin::console::recompute_rankings(&AdminState)`；HTTP `POST /api/admin/rankings/recompute` 与 `sousou-server/src/main.rs` 的 600s 定时任务共用。
- 重算结果同时写：`ranking_entries`（四榜条目同步，清理过期非 hidden 算法条目）与 `ranking_snapshots`（按最终条目序列生成，供 Bot `/rank` 与 MiniApp `/feed` 读取）。快照字段至少保留 `rank / title / username / member_count / avg_views / score`。
- 下架语义：后台「下架」算法条目 = 写 `hidden=true` + `meta.dismissed`（不是物理删除），后续重算跳过且快照排除；人工条目下架仍为删除。人工重新创建同 target 条目时 `hidden` 默认置 false。
- 视频榜算法条目 `target` 是视频文档 `doc_id`（不是 @username），后台列表按 `get_document(doc_id)` 解析来源频道/群组；旧 peer 目标人工条目仍兼容。
- 已知有界/代理口径登记在 `docs/tech-debt.md` TD-005（群活跃用 3 天文档数代理）、TD-006（视频候选窗口 2000 条）、TD-007（首次收录时间取最早 `indexed_at`）。

### 15.1 四榜三端展示契约（2026-12-16 追加）

- Bot 排行榜 / MiniApp 首页榜单读取 `ranking_snapshots`（`/api/rankings`）顺序与字段，不得各自排序或造数；后台四榜已改为直接复用运维管理页面（见 §14）；MiniApp 内容榜读取 `/api/rankings` 的 `content_boards`（只含 active 内容，总榜 + 5 个子榜）。
- 快照条目必须保留：`rank / title / username / member_count / avg_views / score`；频道/群组/新秀额外带 `grade / activity_at / first_indexed_at`，视频额外带 `doc_id / url / published_at / source_peer_*`。
- MiniApp 首页标签：`🔥热搜 / ⭐新秀 / 📣频道 / 👥群组 / 🎉内容`（不再用 🏆 图标）；`new / channel / group` 映射榜单 key `newcomer / channel / group`；`video` 为内容页：默认「🎉 内容总榜」，下方一行子榜选择器 `🎬 视频 / 🖼️ 图片 / 🎧 音乐 / 💬 聊天 / 📁 文件`（5 个按钮等宽铺满整行），点击切换到对应内容子榜、再次点击已选中的子榜返回总榜；时间筛选在前端按条目时间过滤（today=本地自然日起，其余滚动 3/7/30/90 天；无时间字段的条目保留）；空态居中显示「暂无达标榜单数据」；点击条目跳转搜索。
- MiniApp 搜索结果分类：`全部 / 📣 频道 / 👥 群组 / 🎉 内容`（无机器人选项）；仅当选中「内容」时，第二行显示内容子分类 `🎬 视频 / 🖼️ 图片 / 🎧 音乐 / 💬 聊天 / 📁 文件`（5 个按钮等宽铺满整行）；只选中「内容」不选子分类时为内容总结果（branch=content，无 kind facet）。
- Bot：`menu|rank` 为排行榜总览（固定四榜：`⭐ 新秀榜 / 📣 频道榜 / 👥 群组榜 / 🎉 内容榜`，每榜前 3 + 榜单切换按钮），`rank|<key>` 为单榜详情（前 10 + 前 5 条搜索按钮；回调查询走 `s|<token>|all|all|rel|1|all|0`）；返回按钮 `menu|rank` / `menu|home`。
- Bot 主菜单与菜单编排**当前契约**见 `docs/menu-brand-contract.md`（菜单 = 品牌）、`docs/result-region-contract.md`（Stage 9）与 `docs/bot-menu-contract.md`；`docs/stage4-v5-editor-runtime-2026-12-26.md`、`docs/stage5-cleanup-migration-audit-2026-12-26.md` 是历史阶段记录（不代表当前口径）。唯一事实源是 `MenuDoc`（`menus` / `menu_revisions` 存版本化草稿/发布 JSON；`bot_menu_bindings` 存 BOT → 菜单绑定）；应用代码不保存任何默认菜单或页面正文模板；当前菜单由后台同一 API 显式导入人工同构 v5 快照，`menu/runtime.rs` 统一渲染，`sousou_core::menu::resolve` 是唯一解析链。
- 禁止在 Bot/MiniApp 写死榜单名称、顺序或假数据；频道/群组/新秀榜单定义仍来自 `ranking_defs`；MiniApp 内容子榜数据来自后端 `content_boards`。
- 增长页不再展示「群频道榜」组件（仅保留发现分类），群频道榜只在首页榜单展示。

## 16. 架构偏好与第三方聚合结果落点（2026-12-17）

- **总原则**：不为每个来源/业务概念新建平行表、缓存或第二套搜索管线；优先复用现有资源、索引、过滤、去重、采集升级与分页机制。方案先求“巧”和“少”，不堆模块。
- **普通链接的落点**（作为统一参照）：
  - 待采集目标/链接：`crawl_submissions`（采集队列 `CrawlTask`）。
  - 已采集资源：`tg_peers`（资源本体）+ `indexed_documents` 的 `peer:<id>`（channel/group 搜索卡片，`doc_kind` 为 channel/group）；内容/视频等为同表其他文档。
  - 用户名可确定 `deterministic_peer_id`，同一链接只有一份资源；后续采集就是原地 enrich，不产生第二份。
- **第三方搜索结果 = 普通资源的生命周期变体（F 档 / 线索级），不是独立数据种类**：
  - 第三方搜索到的链接直接落到与已采集链接相同的两张表：`tg_peers` + `peer:<id>` 卡片，复用现有入库、索引、过滤、去重、搜索与后续采集升级逻辑。
  - **禁止**另建“关键词结果表”或把短期关键词快照作为结果复用的主路径。关键词只作为触发采集任务与来源归因，不是结果实体的主键；最多保留一条极小的“关键词采集任务进度”记录（来源、页码/cursor、状态、租约），不存结果副本。
  - 字段语义：`tg_peers.status` 的 `pending` 仍是审核扣留、不可搜索；第三方候选必须先走主流水线与审核，不直接以未评级状态进入搜索结果。
  - 展示权重：F 档低于任意已采集资源；可被搜到，但已采集/自有结果永远排在 F 档之前（F 内部按来源顺序、匹配度、新鲜度）。F 档不参与榜单、质量评级、收录列表默认口径、审核与算法指标；采集成功后同一资源原地升档，自动转入正常权重。
  - 回收/清理：F 档必须有清理或降权策略（长期未被采集/不再被发现的线索不无限堆积），不得把 F 档当成正式收录数据做统计或审核。
  - 开关语义：搜索时聚合与顺路采集已停用；第三方搜索只作采集适配器，产出候选进入主流水线。
- **第三方查询通道**：只能用专用 **MTProto 用户账号**启用/私聊目标搜索 Bot，再转发关键词并解析回复；Bot API 不能 Bot 对 Bot 通信。每个目标 Bot 做来源适配器；每页返回即落资源，同一关键词递归翻完所有页；失败重试一次，再失败回退自有结果。账号池与采集驻留池隔离，限速/健康/熔断。
- **用户体验与分页**：三端同一结果流；广告位占每页条数名额；广告+已采集结果满足整页时立即返回，不等待第三方；不满足时等待所需页；后续页随着 F 档资源落库自然补在后面，不修改已返回页面。所有“已收录/已采集”判断必须使用统一谓词（资源存在且已采集档），不能拿“peer 存在”当已收录。
- **安全**：第三方链接进入同一索引前必须走同一 `SafetySentinel` / 黑名单 / 过滤入口；不得因为来自聚合源而绕开安全与内容过滤。

### 16.2 资源档位、新秀扶持与广告档位（2026-12-17 锁定）

- **统一优先级**：广告档（按租期） > 已收录（D = E，搜索排序完全相同） > 已采集待认领（F） > 未采集关键词线索（G）。用户提交的未采集阶段不进入搜索档位（不可搜，待采集/审核）。
- **G（关键词线索）**：第三方关键词结果，未采集；有关键词可被搜到，最低权重；无受益人=待认领；可在采集管理单条/批量采集。
- **F（已采集待认领）**：G 采集成功后进入；已有基础数据但未认领/受益人缺失；可被搜到，权重高于 G、低于 E/D；不参与新秀榜与榜单。
- **E（已收录·新秀扶持期）**：F 认领后，或用户提交通过 3 天观察/收录门槛后进入；搜索排序与 D 完全相同；自动进入新秀榜扶持 1 个月（30 天）。
- **D（已收录·扶持期满）**：E 满 1 个月后自动升级；搜索排序与 E 完全相同；失去新秀榜扶持；额外流量靠付费广告；仍按原有算法参与频道/群组/视频榜单，不进新秀榜。
- **E→D 定时流转**：以成为 E 的时间为 30 天起算点（不是 G 首次发现时间或文档首次 indexed 时间）；定时任务到期自动 E→D。新秀榜只收“E 且 E 生效未满 30 天”，G/F/D 均不进新秀榜。
- **D/E 搜索同权**：同一套关键词命中与频道/群组权重算法（相关性、质量分、TGCred、互动、新鲜度等），字母差异只表示新秀扶持状态；不得在搜索排序中额外区分 E/D。
- **广告档 A/B/C（按时长租用，适用于所有广告类型）**：广告主购买固定时长，租期内获得对应档位权重与展位，到期自动失效回收。广告 > 已收录 > F > G。广告位占每页条数名额。
- **A/B/C 不是关键词广告专属**：下文关键词广告的 1 / 2–3 / 4–10 位只是该广告类型的权益示例；所有广告类型（`top_keyword` 关键词结果位、`button_sponsor` 底部赞助按钮、`inline_top` 内联置顶、群内定时广告 `timed_ads`、群内置顶广告 `ad_top` 及其他新增类型）都必须有独立的 `placement × tier(A/B/C)` 权益表：投放面、位置/曝光方式、匹配范围、频控/轮播、租期、价格。未定义前不得把关键词位次硬套到其他广告位，也不得只给关键词广告加 tier 字段。
  - A 档：全站/约定页面随机 1 位；
  - B 档：关键词命中 + 分类智能推荐，随机 2–3 位；
  - C 档：仅关键词结果页 4–10 位。
  - 同档内竞价/轮播/预算/频控；广告先占其档位位置，未占位置由已收录自然结果补。
- 第三方链接同样落 `tg_peers` + `peer:<id>` 卡片；不建关键词结果/缓存平行表。

### 16.3 协议号统一调度池契约（2026-12-17）

- **唯一池**：所有 MTProto 协议号统一由 `sousou-crawler::mtproto_pool::MtprotoAccountPool` 调度（本地/内存槽位 + `crawler_accounts` 持久化，迁移 `0029_crawler_account_roles.sql`）；禁止各业务各建账号池/各自轮询账号。
- **角色隔离**（`crawler_accounts.roles`）：
  - `resident`：私密 `+invite` 群加入/驻留采集；
  - `similar`：相似频道推荐查询；
  - `listener`：搜索群被动监听关键词（长持有租约）；
  - `executor`：关键词执行后台账号（发送关键词、翻页解析）；
  - `executor_reserved`：用户搜索交互预留执行槽（只给交互使用，不被后台抢）。
  - 历史空 roles 默认等价 `resident + similar`，保持旧视频采集链路行为。
- **租约语义**：`acquire_lease` 一次只给一个账号发一个 `AccountLease`；同一账号同一时刻最多一个 active lease；任务结束必须 `release_lease`（成功计数 + 按角色写主动冷却）。`acquire_executor_lease(interactive=true)` 优先 `executor_reserved` 再空闲 `executor`；`interactive=false` 只用普通 `executor`；`acquire_listener_lease` 只用 `listener`。
- **优先级与冷却**：交互式用户搜索可越过主动 `cooldown_until`（用已空闲账号/预留账号立即执行），但**永不越过** `flood_wait_until / banned / disabled` 平台硬限制；后台任务遵守主动冷却。同关键词在途/冷却去重（任务层实现）；不抢占正在翻页的任务。
- **采集路由**：公开频道/群优先 `t.me/s` web mirror（0 协议号）；相似频道/私密 invite/私密群内容走对应角色协议号；第三方关键词执行走 executor 池；用户搜索本身和 Bot 管理员提交不消耗协议号（仅当需要第三方补数据时才触发 executor；公开提交走 web mirror，私密提交仍需 resident）。
- **账号角色维护**：`POST /api/crawler/accounts/{id}/roles`（admin token）更新内存池与数据库；后台「采集管理 → 采集账号」展示角色并可配置。`listener` 角色负责搜索群更新流（需在会话加载时具备该角色，运行中新增需重启）。

### 16.4 采集编排契约（2026-12-20 收敛）

- **一条主干 + 配置分支**：不再保留 `collection_tasks` / `collection_sources` 平行采集层；第三方搜索只作为采集适配器，产出候选链接/用户名并进入 maotan 主流水线（首屏 → 门禁 → 审核 → 历史 → 入库），不直接进入搜索结果页。
- **旧任务层已删除**：`keyword_collect` / `link_collect` / `submission_collect`、渠道配置、搜索群监听、后台采集队列页面均不再保留；候选链接/用户名统一进入 `CrawlTask` 主流水线。
- **采集适配器**：搜索群 / 第三方 Bot 只负责产出候选链接或用户名；不直接落搜索卡片、不直接进搜索结果页。
- **结果落盘**：采集到的候选必须走统一主流水线；`tg_peers.tier` 只由审核流程写入（G/F/E/D），空串=未评级；重采集不覆盖已有评级。
- **调度 worker**：只保留 `ThreeChannelCrawler` 主流水线（web mirror / 相似频道 / 私密邀请 / 文章抽取）；不再启动平行采集 worker。
- **搜索群监听**：已删除（`listener` 角色、更新流、`group_listen` 均不再保留）。
- **聚合/顺路采集开关**：已删除（`collection_switches`、搜索时聚合、顺路采集均不再保留）。
- **搜索时聚合已停用**：Bot / MiniApp 只走自有索引搜索；第三方搜索仅采集适配器，不参与搜索响应。
- **顺路采集已停用**：候选采集由独立采集适配器统一进入主流水线，不在搜索热路径触发。
- **后台导航**：任务管理仅保留「任务队列」（用户搜索任务台账）；旧采集队列/采集列表/渠道配置/采集账号/采集节点页面与接口已删除；旧 `#crawler` 重定向到 `#task-queue`。
- **接口**：旧 `collection-*`、`federation/*`、`collection-switches` 接口已删除；采集入口只保留 `/api/admin/seeds` 与收录审核。

### 16.5 任务管理 / 用户搜索任务 / 群内搜索门禁契约（2026-12-17 锁定）

  - **导航**：`采集管理` 改名 `任务管理`，子导航固定为 `任务队列 / 采集队列 / 采集列表 / 渠道配置 / 采集账号 / 采集节点`；`收录管理` 改名 `运维管理`，子导航固定为 `用户列表 / 频道群组 / 内容收录 / 风控审核 / 处置风险 / 规则中心（收录规则 / 下架规则 / 命中规则）`（用户管理与内容治理不再独立成一级导航）。
- **两张任务表语义分离**：`search_tasks` 是**用户搜索任务台账**（Bot 私聊 / 自有搜索群 / MiniApp / inline / deep link），每次新搜索写一条，翻页/筛选/回调只更新同一条并写统一 `traffic_events`（任务时间线是 `traffic_events` 的只读投影；原 `search_task_events` 表已由 0045 回填移除）；它不是 worker 抢租约的队列。旧 `collection_tasks` / `aggregation_state` / `collection_task_id` 已清理。
- **任务字段**：`status = running | done | failed`；记录首屏耗时（`latency_ms`）、结果数、消息 ID、交互次数、revision、过期时间（24h）。不再保留 `aggregation_state`。
- **点击口径**：结果/广告外链统一走 `/r/{token}`（私聊 `token_bound`、群聊/转发 `unknown`，不冒充真实点击者）；MiniApp 点击经 `POST /api/traffic/open`（`initData` 已验证用户，`exact`）；Bot callback 记录真实 `from.id`。旧 `POST /api/search/task-event` 已移除，全部写 `traffic_events`。
- **唯一搜索回调引用**：`s:<search_task_id>:...` 直接按任务 ID 取 `SearchTask.keyword`（翻页/筛选不重复计搜索意图）；私聊校验点击者 `tg_user_id == 任务发起人`，自有搜索群允许同群成员点击（点击者写入事件 actor，任务发起人仍在 `search_tasks.tg_user_id`）。`query_token` 仅保留给广告关键词内部回调与旧消息迁移读取，不再用于搜索深链。
- **群内搜索门禁**（`group_settings`）：`search_enabled`（默认 true）、`search_max_units`（默认 20；半角 1 / 全角 2）、`search_rate_per_user_min`（默认 30）、`search_rate_per_chat_min`（默认 20）、`admin_exempt`（默认 true）。执行顺序：群事件去重 → 群管模块（屏蔽词/欢迎/验证）→ 忽略 bot/匿名/转发/`via_bot`/编辑消息 → `search_enabled` 与 `trigger_mode` → 长度（管理员豁免；超限能删就删）→ 限速（管理员豁免）→ 创建 `search_tasks` → 搜索。关闭搜索不影响欢迎/验证/屏蔽词等群管模块。
- **通用出站任务 `bot_jobs`**：群内搜索消息延迟删除等“稍后执行”动作统一入队（`lease_owner / lease_until / attempts / dedupe_key`，`FOR UPDATE SKIP LOCKED`），每个 Bot 端点一个调度循环；禁止再用进程内 `sleep` 做延迟清理。后续欢迎清理、验证提醒、定时消息复用同一张表。
- **事件去重 `group_events`**：按 `(bot_username, chat_id, event_key)` 唯一，消息键为 `msg:<message_id>`，防止 Telegram 重投导致重复欢迎/验证/搜索。
- **数据库迁移**：统一在 `0031_task_queue_and_group_jobs.sql`；`0047_admission_review.sql` 收敛收录审核与评级。




## 17. Bot 引擎 / 三端适配器契约（2026-12-18 锁定）

- **品牌变量（禁止硬编码）**：品牌不再是全局设置——**一个菜单 = 一个品牌**（`menus.brand_name` / `official_channel` / `menu_button` 三列，契约 `docs/menu-brand-contract.md`）。Bot 所有页面文案的品牌名/官方频道/菜单按钮文案统一来自 `crates/sousou-bot/src/brand.rs`（= `sousou_core::brand::*`）。解析链唯一实现在 `sousou_core::menu::resolve`：**BOT → `bot_menu_bindings` → 菜单 → 品牌**（系统 BOT 用自己绑定；克隆 BOT 继承父系统 BOT；未绑定回退最早创建的菜单；无菜单则 `Brand::default()`）。`Brand::expand` 支持 `{brand}` `{品牌}` `{channel}` `{频道}`，并对历史文案兼容 `{英文}`/`{latin}` → 品牌名、`{备用}`/`{backup}` → 空串。输入框左下角 BotMenuButton（setChatMenuButton）文案由 `menu_button` 模板经 `Brand::menu_button_text()` 展开（默认 `{品牌}发现`），线上下发、后台预览与编排手机同源，禁止在 Rust / JS 里硬编码品牌按钮文案。**没有进程内品牌快照**（`brand::CURRENT`/`brand::load` 已删）；每个更新入口经 `handlers::live_ctx` 按该 BOT 的菜单解析 `ctx.brand`，后台改绑菜单/改品牌后无需重启 Bot 即生效（Telegram 个人资料/命令菜单在 Bot 重启后刷新）。后台壳层（侧栏品牌、标题）读 `GET /api/admin/brand`（= 主菜单品牌 `primary_brand`）；新增页面文案禁止再写死任何品牌名/频道，也不得保留 maotan 的「热推/番号/刷片」话术。\n- **页面正文变量契约（2026-12-25 去模板化后）**：`body_vars.rs` 只保留配置变量（`{品牌}` `{频道}` 两项）、来自 `features::variables()` 的动态变量目录、单遍解析与校验；不保存任何页面默认正文模板或页面 key 映射。`MenuDoc.start_hint_text`、`PageDoc.body_template` 就是实际持久化模板，空就是空（`start_hint_text` 为空时不发送第二条提示）。`PageView`/`RenderPlan.body_template` 只记录 `key/template/vars`。`GET /api/admin/menus/{id}` 下发全局 `body_vars`，不再下发 `body_templates` 或 `page_template_keys`。编排器使用行内 Token 编辑器（`contenteditable` + 变量胶囊），动态变量是否参与运行时计算由 `PageDoc.inserted_variables` 驱动。
- **编排布局 v3.9（2026-12-18）**：手机屏幕固定 `9:16`（`.phone-screen { height:100%; width:auto; aspect-ratio:9/16; }`），高度利用底部空间 `calc(100vh - 84px)` 并收紧 BOT 页 `.main` 底部 padding 为 24px（无页面滚动）；右侧面板与手机容器等高。实时预览与编排态一致：始终保留用户发出的消息气泡与引用标题（`超级管理员 / 指令`），因为 TG 点击内联按钮只是原地 `editMessageText`，原消息的作者/引用/位置都会保留；点击动态按钮切换页面只是替换 bot 卡片正文与按钮，不会丢失引用标题或跳位（卡片贴底对齐输入栏，`gapBottom` 保持 8px）。
- **编辑器 HTML 识别（2026-12-18，容器原则）**：不得清理 `body_vars.rs` 默认模板与 `pages.rs` 动态输出中的 Telegram HTML 标签。后台编排容器（Token 编辑器）本身识别 `<b>/<strong>/<i>/<em>/<u>/<s>/<del>/<strike>/<code>/<pre>/<blockquote>/<a href>/<br>` 为行内格式 DOM（显示加粗/斜体/等宽/下划线/删除线/链接/换行，不显示标签符号），保存时重新序列化为规范 Telegram HTML（`<b>/<i>/<u>/<s>/<code>/<pre>/<blockquote>/<a href>/<br>`），文本节点自动转义 `& < >`；未知标签按普通文字显示并转义。手机预览与编辑器使用同一套白名单语义，确保后台所见即 TG 所得。
- **编排交互 v3.7（2026-12-18）**：保留模板中的 Telegram HTML 标签（`<b>/<i>/<code>` 是 TG 加粗/等宽的唯一依据，不可删除）；后台手机正文改用白名单 `renderTelegramHtml` 真实渲染成 `<strong>/<em>/<code>/<a>`，与 TG 实际显示一致（不再把标签当纯文本抹掉）。按钮统一「单击 = 执行点击 + 右侧面板同步显示该按钮内容」：编排节点的容器/页面按钮单击直接 `openNode`（进入页面并选中该节点），能力节点单击选中并实时打开能力页，URL 单击打开；彻底移除双击展开约定、手机内文本/按钮双击编辑、右键「编辑按钮文案/编辑当前层文本/编辑菜单文本」以及 `inlineEditButton`/`inlineEditText`。取消独立「模拟预览」模式与空白右栏：点击真实动态按钮或发送消息时直接调用真实后端渲染接口（`menu-preview` / `bot-simulate`，无副作用）并在同一手机内展示「实时页面/消息测试」，右侧面板保持当前编排内容；手机头部提供「↩ 编排」退出实时预览，正文只读且不出现「模拟」字样。BotMenuButton 单击选中编辑（右键可打开 MiniApp）。
- **Bot 资料契约（Bot 资料页与克隆 Bot，2026-12-18）**：`crates/sousou-bot/src/profile.rs` 的 `BotProfile` / `ResolvedBotProfile` 是主 Bot 与未来用户克隆子 Bot 共用的唯一资料模型，详见 `docs/bot-profile-contract.md`。可经 Bot API 设置：名称（`setMyName`）、简介（`setMyShortDescription`）、描述（`setMyDescription`，启动与保存时经 `profile::push_to_token` 推送）；仅 @BotFather 可改：头像、@username、主 Mini App（打开应用）。后台 `GET/POST /api/admin/bot-profile` 存取模板（支持品牌变量），保存后立即向已配置 Token 的 Bot 推送；点击编排手机顶部头像/标题进入手机内 Bot 资料页预览 + 右侧资料编辑面板。克隆 Bot 必须强制设置为平台资料，`ResolvedBotProfile::diff/matches` 是对齐校验入口，供后续推广收益发放与「资料被改后禁用能力」判定复用；不得在克隆流程另写一套资料字段。
- **BOT 与克隆机器人契约（2026-12-19 收敛）**：`BOT管理` 导航下分「菜单编排」与「BOT列表」。系统级多 BOT 由后台「添加BOT」手动填 Token（env 主 BOT 合并展示），受益人是品牌名；「🤖 克隆机器人」固定在根菜单最后一行（迁移 `0046`）：系统级 BOT 点击直达 `me_clone_bot` 克隆页，用户克隆 BOT 点击由交付层改写为主 BOT `/start <clone_bot token>` 深链（`TrafficPurpose::CloneBot`，主 BOT = env 首个主 BOT，否则最早启用的系统级 DB BOT），主 BOT `/start` 验目标后直达克隆页再由用户点击开始，私聊接收 @BotFather Token 创建，发送者 uid 即 `owner_tg_uid`/受益人；用户克隆 BOT 不得通过伪造回调直接打开克隆页；无可回跳系统主 BOT 时克隆入口从该克隆 BOT 的键盘隐藏（不留死按钮）。自动初始化名称（必须含品牌关键词）与签名并推送使用规则；启动与每次工作入口第一步由 `sub_bot::guard_user_bot_profile` 校验资料，违规立即 `is_active=false`、停用收益并用该子 Bot 通知受益人。`BOT列表` 列名为 BOT/受益人/状态(开关)/资料/活跃用户/最后活跃/操作，顶部有渠道/受益人/状态选择器+搜索框+搜索按钮，系统级与用户克隆 BOT 除受益人外视觉与操作一致；用户列表「频道/群组/bot」显示 `频道数/群组数/克隆BOT数`（x/x/x）。共用 `MenuDoc`/`PageView`/`launch_bot_runtime`/`SearchEngine`/钱包；Token 用 `BOT_TOKEN_ENC_KEY` 加密落库；`/api/webapp/*` 仅信任平台自营 Bot Token，子 Bot 不下发 MiniApp 菜单按钮，MiniApp「我的机器人」不提供 Token 绑定（唯一入口是 Bot 对话）。详见 `docs/sub-bot-contract.md`。
- **统一收益引擎契约（2026-12-19 锁定）**：所有用户收益（`promo_reward` 任务奖励、`invite_reward` 邀请奖励、`search_reward` 好友搜索返佣、`group_uv_reward` 群搜索分成、`channel_revenue` 渠道/广告分成、`earning_clawback` 违规回收）只经 `StorageRepository::credit_earning` 写入同一 `wallet_transactions`（append-only，`tx_id` 幂等，`source_ref` + `earning_day` 审计，事务内校验个人日/累计与全站日上限）；不新建平行收益表、不新增余额桶，`adjust_wallet` 仅限后台人工调账。归因在服务端：`/start a_<uid>` first-touch 写 `referrals`（禁止自邀，两级固化）；有效搜索/UV 从 `search_tasks` 聚合（`status=done`、`result_count>0`、非空词、bot_private/bot_group/miniapp；排除翻页/无结果/群主本人）；所有自然日与次日结算统一北京时间（UTC+8），金额最小单位沿用「分」（0.01 USDT），规则存 `app_settings.earning_rules`，后台「财务管理 → 收益规则」可视化修改并提供 `GET/POST /api/admin/earning-rules`、`POST /api/admin/earnings/settle`。搜索热路径不得直接发钱，`record_group_search_uv` 已移除。详见 `docs/earning-contract.md`。
- **唯一能力目录**：`crates/sousou-bot/src/capabilities.rs`。新增任何 Bot/MiniApp 能力必须先登记 `Capability`（id / title / group / status / surfaces / miniapp 策略），再写实现；未实现的能力为 `Planned`，由 `planned_page()` 统一渲染“筹备中”，禁止挂空壳入口。
- **唯一页面契约**：`crates/sousou-core/src/view.rs`（`PageView { title, body, rows, capability }`）；`crates/sousou-bot/src/page_view.rs` 仅为 Telegram 适配扩展。菜单页面统一由 `MenuDoc` + `menu/runtime.rs` 渲染；动态变量通过 `features::variables()` 声明并投影，变量模板只描述数据与动作绑定。中性 `PageView` 仅作为适配器输出与搜索/群设置/事务结果页载体；`pages.rs`、`render.rs` 已退役。
- **三个平级适配器，一套业务**：
  - Telegram 适配器 → 消息正文 + InlineKeyboard；
  - MiniApp 适配器 → 现有主题组件；
  - 后台编排适配器 → 与 Telegram 同构的真实预览，菜单写操作只写 `menus` / `menu_revisions`（绑定写 `bot_menu_bindings`），通过 `MenuDoc` 单一事实源派生。
- **MiniApp 品牌与剩余页面（2026-12-18）**：MiniApp 通过公开 `GET /api/brand` 读取同一份品牌配置（`BRAND`），不再写死品牌名；「我的」页已接入真实子页面：邀请中心（专属邀请链接 + 分享 + 收益余额）、任务中心（`GET /api/webapp/tasks`，按 `tg_user_id` 读 `search_tasks`，经 `queries::user_search_tasks`）、我的收藏（本机 `sousou_favorites` 元数据 + 视频卡收藏联动）；移除「即将上线/贴纸库」空壳入口。
- **MiniApp 前两页 UI 冻结 ≠ 能力冻结**：搜索页热榜、发现页（含榜单标签）的既有 UI/交互保持不动（`MiniappPolicy::Frozen`），但底层仍走同一批能力与同一份数据；不得为这两页另写业务实现，只允许专用渲染组件。`crates/sousou-bot/src/queries.rs` 是 Bot 与 MiniApp 共用的只读能力数据层：`/api/hot-keywords`、`/api/discover/categories`、`/api/webapp/growth`、`/api/webapp/me` 必须调用它，禁止在 admin 侧复制热搜/聚类/增长汇总逻辑。
- **命令与导航**：`crates/sousou-bot/src/commands.rs` 是斜杠命令的唯一来源（`CommandKind::Menu/Flow/Utility`，左侧编排树仅消费 `Menu`）；菜单页面与按钮导航唯一来源是 `MenuDoc`（编辑器草稿/发布版本或后台同一 API 显式导入的人工同构快照；应用无默认预设）；`features::variables()` 是动态变量与按钮模板的唯一投影，`capabilities/dispatch.rs` 只执行带副作用的业务动作。旧 maotan 命令已删除，迁移别名不再保留。
- **回调协议**：`m:<menu_hash>:<node>`（菜单树，版本化）、`a:<capability_id>:<args>`（能力动作）、`s:`（搜索会话，保留）、`g:`（群管状态机，保留）。新代码禁止再新增 `me| / earn| / help| / menu| / rank| / p| / w|` 等旧命名空间。菜单节点 `kind=capability` 直接产出 `a:<capability_id>[:<args>]` 回调；`Ready` 走真实实现，`Planned` 由 `capabilities::planned_page()` 统一渲染“筹备中 + 🏠 首页”；后台 API `GET /api/admin/capabilities` 是唯一目录出口，菜单默认种子中未实现的入口均写为 capability 节点（禁止把“即将上线”写进 body_text）。
- **菜单后台校验**：`POST /api/admin/menus/{id}/draft|publish` 解析严格 `MenuDoc`（拒绝未知/旧字段），草稿可保存 WIP，发布前必须 `MenuDoc::validate(catalog)` 零错误；后台编排器与真实 Bot 共用同一套校验与渲染器。
- **命令基线**：菜单/动作命令注册表为 **26 条已注册命令**（Stage 9 现状，见 `docs/command-registry-contract.md`）；旧口径「13 条冻结入口」见 `docs/menu-contract-freeze-2026-12-26.md`（阶段 0 历史记录）。私聊 `/start /help /hotkeys /rank /key /invite /recharge /privacy` + 动作命令 `/submit /report /cancel`，群组 `/config`（admin_only），频道 `/config`；群管治理工具命令仍由 `group_modules.rs` 实时验权并写审计。旧列表（含 `/stickers` 等）已不在命令注册表。补充历史：私聊旧集 `/start /help /hotkeys /rank /key /stickers /invite /submit /recharge /report /privacy /cancel`；群管理旧集 `/config /reload /stats /warn /warns /unwarn /tag /untag /grouptools /poll /quiz /save /guide /guard /mute /unmute /ban /unban /kick /del /report`。未实现命令（`/key /stickers /privacy /msgrank /reload /stats /tag /untag /grouptools /poll /quiz /save /guide /guard`）已登记到 `commands.rs` + Planned 能力，由统一 `planned_page()` 响应（群管理员类命令非管理员静默）。`/help` 进入帮助树节点；命令解析统一走 `command_args()`（兼容 `/cmd@bot`）。
- **模块边界**：`handlers.rs` 只做更新入口；回调分派在 `callbacks.rs`；菜单页面渲染统一在 `menu/runtime.rs`；动作分发统一在 `actions/` 的 `ActionRegistry`；待续输入态在 `input.rs`（仅克隆 Token）与 `actions/session.rs`（动作通用会话，10 分钟 TTL）；不允许在 handlers 里继续堆页面文案与键盘拼装。
- **群管与命令（2026-12-18）**：`group_modules.rs` 执行违禁词/链接清理/转发清理/频道马甲清理/反刷屏/入群验证/欢迎消息；治理命令 `/warn /unwarn /warns /mute /unmute /ban /unban /kick /del` 与 `/s /so /mygroup /verify` 已上线，全部实时验权并写审计。`/config` 为 PageView 面板，与 MiniApp 群组配置共用 `group_settings` + `group_security:<chat>`。`PendingInput` 已覆盖充值/收录/举报三类输入态。
- **搜索时聚合已停用（2026-12-20 锁定）**：Bot / MiniApp 只走自有索引搜索；第三方搜索只作采集适配器，产出候选链接/用户名并进入 maotan 主流水线，不直接进入搜索结果页。旧 `collection::*`、`federation_*`、`/api/federation/snapshot`、`collection-switches` 已删除。
- **后台编排适配器（2026-12-27 菜单 = 品牌）**：`GET /api/admin/menus` 列全部菜单（品牌）；`GET /api/admin/menus/{id}` 下发 `draft_doc/published_doc/revisions` + `catalog(actions/entrypoints/variables)` + 全局 `body_vars` + 品牌；`GET /api/admin/menu-preview` 以 `menu_id` + `mode` + `page_id`（或 `action` 干跑）走唯一 `menu/runtime.rs`；`POST /api/admin/bot-simulate` 与真实 Bot 共用同一套渲染和搜索管线；`POST /api/admin/bot-instances/{username}/menu` 给系统 BOT 绑菜单。后台编辑器六文件拆分在 `views/menu_editor/{state,phone,context,inspector,token_editor}.js`，9:16 手机常显、真实输入栏/键盘折叠/BotMenuButton、三段右侧面板与全局动态变量编辑，保存草稿/发布/回滚只写 `menus`/`menu_revisions`；旧 `menu_items` 写法全部退役。
- **Bot 菜单编排与群/频道设置（2026-12-27 阶段 9 收口）**：当前菜单数据全部来自 MenuDoc 人工同构快照；群组/频道 `/config` 走 `cmd:group:config` / `cmd:channel:config` 入口页（渲染传入真实 `chat_id`）；群设置动态面板与开关由 `group.settings.open/toggle` 动作提供；群管命令/成员工具均由 `commands.rs` 注册到原子动作，经 `GroupModerationPort` 与 `ActionPrompt` 执行；克隆 Token 流程由 `sub_bot` / `clone_bot_flow` 与 `bot.clone.token_input` 承接；`r:` / `nav.start` / `PendingInputs` 已删除。







## 18. 统一广告系统契约（v1 记录；产品模型待按 SOSO 实测证据重构）

> 详细 v1 契约见 `docs/ads-contract.md`；**SOSO 实测广告标准层见 `docs/soso-ad-standard.md`**；**证据清单与未验证事项见 `docs/ads-standard-refactor-plan.md`**。涉及广告目录、下单、审核、投放、退款、频道分成的改动先读这三个文档。
> 流量/转化与互推链路设计见 `docs/traffic-conversion-contract.md`；**§1–§9 是已确认硬契约，§10 是唯一实现同步改造方案**。新入口一律先接入 `ActorContext` + `TrafficToken` + `traffic_events`，不得新增第二套 token/事件/跳转/搜索群实现。
>
> ⚠️ 2026-12-19 实测结论：当前 0041–0043 实现（`ad_slots` 通用槽位 + `ad_orders` + 6 kind，0042 补 `pending_payment`，0043 补关键词排名名次库存/价格台架/提醒）是“统一订单/支付内核 + 首个关键词排名样版”，与已观察页面存在明确偏离：
> - 关键词排名页面存在 `/key 关键词` 查价、1–10 名次月价/已售/到期提醒、24h 锁价确认页、空位递补/智能推荐/组合词补位文案；
> - 品牌认证页面有资质说明、3/6/12 月套餐与赠展示量、品牌词/标题/链接/简介/封面/两排按钮、预览校验、“先提交审核，审核通过后再付款”拦截；
> - 搜索顶部/底部页面有 6 档展示量套餐与购买/转移入口、广告草稿、总展现上限、启动校验、投放诊断、最近展现入口；
> - 群组置顶页面写“所有搜索群轮流置顶、800U/月、每群每次30分钟”，广告主界面不选目标群；
> - 频道广告页面为官方审核频道目录（成员数/ID/链接/NFT 链接）+ 置顶1/3/7/30天或消息广告价格。
>
> **未验证项禁止推断**：关键词定价公式、顶部/底部展示量钱包是否共享/转移规则/扣减/轮播算法、群置顶入池群与调度/分成、频道目录归属与履约、品牌审核续费规则、分账与 SLA 等，详见 `docs/ads-standard-refactor-plan.md` 第 4 节。在未知项补齐前，不猜测未验证的定价公式/履约/审核规则，不把推测写成标准；禁止在旧通用槽位上继续堆未验证字段。
> - `0042_ad_order_pending_payment.sql` 仅新增 `pending_payment` 状态，落地已确认的订单确认页 + 余额感知支付决策。
> - `0043_ad_keyword_rank.sql` 是关键词排名样版；`0044_keyword_traffic.sql` 是历史流量底座（`search_logs.query_norm/search_task_id`、`ad_events`、`ad_orders.quote_snapshot`），其 `ad_events` 与 `/r/ad/{order_id}` 已被 0045 收敛。定价公式仍未验证，名次价格继续由后台配置台架给出（留空回退基础价），不写公式；创意复用 `ad_orders` 已落盘字段并支持支付后编辑；统一关键词广告匹配（精确/包含仅参与排序，不设组合词广告类型或命名分支）与前序空缺递补已落地；关联展现由 `query_norm <> keyword_norm` 的曝光统计；购买关键词自动参与智能推荐为已确认规则（具体召回/排序待明确）；11–20 扩容为明确不采纳项；保护价/预计月展现等公式待样本校准。
> - `0045_traffic_unified.sql`（2026-12-19 已实施）：创建 `traffic_tokens` / `traffic_events`，回填并移除 `ad_events` / `search_task_events`，`search_tasks.source_kind` 迁移为 `entry_kind` + `traffic_token`；Bot / MiniApp / 群验证 / 互推 / 广告 / 搜索统一走 `ActorContext + TrafficToken + TrafficLinkBuilder + traffic_events`；`/r/{token}` 替代 `/r/ad/{id}`，`POST /api/traffic/open` 替代 `/api/search/task-event`；`chat_member` / `chat_join_request` / `my_chat_member` 已入事件流；`q_`/`a_` 仅保留 `/start` 迁移读取兜底（不再签发）。详见 `docs/traffic-conversion-contract.md` §10。

- **唯一目录**：`ad_slots`（6 类：`keyword_rank / brand_cert / search_top_carousel / search_bottom_button / group_pinned_carousel / channel_ad`）是唯一广告产品目录；价格、时长、容量、目标群/频道、分成 bps 均由后台配置并在创建订单时快照。
- **唯一订单状态机**：`ad_orders`；`pending_payment --pay--> pending_review -> active`（搜索类）或 `dispatching -> active`（外部类），`delivery_issue` 为外部投放异常；`rejected/refunded` 仅在未投放前；`completed` 由到期任务收尾。`create_ad_order` 不扣款不占名额，`pay_ad_order` 再次校验名额/余额并幂等扣款；关键词排名以 `(keyword, rank_position)` 占用 1–10 名次，`quote_expires_at` 记录 24h 锁价，到期提醒由 `ad_inventory_reminders` + `bot_jobs` 执行；禁止绕开订单直接改投放状态。
- **搜索投放影子**：除 `keyword_rank` 外的搜索类订单审核通过后由存储层自动插入 `ad_campaigns`（`prepaid=true, order_id`）；预付费曝光不按千次扣钱包，只统计展示/点击；到期停用影子。`keyword_rank` 审核通过直接激活 `ad_orders`，由搜索首屏按名次直投 `ranked_ads`，不生成竞价影子。旧 `/api/ads`、`/api/admin/ads*` HTTP 入口已移除；`ad_campaigns` 仅作为通用搜索竞价影子与存量/种子内部维护。
- **幂等与账本**：下单 `request_key` 唯一；支付 `pay_ad_order` 幂等（已支付/终结订单直接返回）；扣款 `adorder:{id}:pay`（`ad_purchase`）、退款 `adorder:{id}:refund`（`ad_refund`）、频道分成 `adrev:order:{id}`（`channel_revenue`），全部只追加、可重放不重复入账。
- **频道/群变现**：`revenue_share_bps` 从订单快照取，向下取整分，经统一收益引擎 `credit_earning` 入 `earning` 余额；按 `target_chat` 匹配 `group_settings.owner_tg_uid`，不建平行收益表。
- **外部投递**：走主 Bot Token 的 `sousou_bot::ads_delivery`；失败进 `delivery_issue`，后台可人工确认投放/标记异常/退款，不伪造成功。
- **后台页面**：营销管理仅保留「广告位」「广告订单」两页（列表统一 `dataTable` + 顶部工具栏）；`#ads-review`/`#ads` 回落到广告订单待审核筛选，`#ad-pricing` 回落到广告位。Bot 营销中心 6 个按钮统一走 `ads.center` + `args=<kind>`。
