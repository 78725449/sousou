# 搜搜 SouSou 发布说明

> 更新时间：2026-12-19
> 当前版本：`v0.1`（内部可用）  
> 当前分支：`main`
> 仓库：`78725449/sousou`（private）  
> 许可证：AGPL-3.0-only

## 1. 开发目标

### 1.1 产品目标

做一个 Telegram 频道、群组、视频与内容的混合索引与搜索系统，同时承担频道/群组的运营增长能力：

- **C 端搜索**：关键词返回频道、群组、视频、图片、音乐、消息、机器人、文件等混合结果。
- **B 端运营**：频道主/群主把运营机器人拉进群或频道，获得收录、群管、增长、榜单与变现能力。
- **平台运营**：后台编排热搜、分类、榜单、收录、广告、财务和采集任务。

### 1.2 运营目标

- 自有收录优先，聚合搜索补量：前期用竞品引擎结果补足搜索结果，后端记录关键词并顺路采集链接，逐步转为自有收录。
- 收录—评级—榜单—曝光形成闭环：收录后进入观察期，达标后进入新秀/频道/群组/视频榜单。
- 运营机器人统一承载：群管、频道管理、搜索、收录申请、增长工具、广告与钱包都在同一 Bot / MiniApp 体系内。

### 1.3 技术目标

- **Rust 单栈**：服务、Bot、采集、后台、支付统一 workspace，降低运行资源与运维复杂度。
- **高并发、低资源**：搜索与 Bot 主链路可水平扩展；采集端允许低配节点分布式接入。
- **可编排、数据驱动**：分类、热搜、榜单、菜单、状态、评级都由后台配置或数据库驱动，不写死版式。
- **单一实现**：后台列表、表单、下拉、筛选、批量条只有一套组件，避免多套实现漂移。
- **基线保护**：默认 `VERTICAL_PROFILE=video`，视频垂类输出不得被泛化改造破坏；`SafetySentinel` 不得弱化。

### 1.4 明确边界

默认不做：MinIO/S3 对象存储、ClickHouse、Vue/Nuxt 前端重写、动态插件热加载、Bot 切 webhook、Meilisearch/ES 替换 Tantivy、提前拆微服务、第二套广告目录/订单表或提现新表（统一广告已落地，详见 `docs/ads-contract.md`）。

## 2. 当前开发阶段

**阶段判断：`v0.1` 内部可用，P1 泛化收尾 + P2 运营后台主骨架成型。**

### 2.1 已具备

- Rust 2024 workspace，10 个 crate：core / storage / algo / index / crawler / bot / admin / payments / server / agent。
- 搜索与索引基座：Tantivy + Qdrant 向量 + 视频垂类算法 + 多 Bot 矩阵 + MiniApp `/feed`。
- 运营后台：控制中心、热搜管理、榜单管理、运维管理（用户列表 / 频道群组 / 内容收录 / 风控审核 / 处置风险 / 规则中心：收录规则/下架规则/命中规则）、营销管理、财务管理、任务管理、BOT 管理、系统管理。
- 收录闭环：提交申请 → 72 小时观察 → 综合分 ≥ 0.20 且样本 ≥ 10 自动通过；不达标自动驳回；掉管理员立即驳回并私聊通知。
- 群组能力字典：`group_settings.capabilities`，审核风控显示真实能力使用数（x/8）。
- 后台 UI 契约：`dataTable` 单一列表实现、`listShell` 统一骨架、`formCard` 表单契约、`selectMenu` 统一下拉、`bulkbar` 批量条。
- 搜索分析合并进控制中心：KPI、时间范围、搜索量、热门词、零结果词统一数据源；时间范围收进「近 N 天搜索量」面板标题栏。
- 热搜/分类/榜单已数据驱动：分类可增删改、排序同步影响 Bot 与 MiniApp；榜单 UI 与人工下架已具备。
- 四榜算法与定时重算已落地：`sousou-algo/src/rankings.rs` 实现频道（更新+质量）、群组（活跃+在线）、视频（内容质量+互动）、新秀（收录时间窗+评级）评分与硬门槛；`recompute_rankings` 每 600s 同步 `ranking_entries` 与 `ranking_snapshots`，人工条目优先，算法条目下架持久化（软隐藏）。
- 四榜三端展示已接入：MiniApp 首页新秀/频道/群组/视频标签读取 `/api/rankings` 快照（含时间筛选、评级/人数/来源摘要、点击搜索、空态）；Bot 群频道榜改为总览 + 单榜详情（前 5 条直达搜索）；快照补充 `activity_at / first_indexed_at / published_at` 时间字段。
- 资源生命周期档位：`tg_peers.tier`（G 关键词线索 / F 已采集待认领 / E 已收录·新秀扶持 / D 扶持期满）+ `tier_since`；搜索排序已收录 D/E 同权 > F > G；E 满 30 天由重算任务自动毕业为 D；新秀榜只收 E 且 `tier_since` 30 天内；存量资源默认 D；后台资源等级展示改为生命周期档位。
- 热搜榜 / 内容分类契约已落地：迁移 `0027` 移除 `pinned / hidden / weight`，新增 `enabled`；热搜与分类均支持拖拽排序、状态开关、勾选框与序号；三端共用后端顺序；分类选择器全局 120px。
- 协议号角色池与统一租约（迁移 `0029`）：`resident / similar / listener / executor / executor_reserved`；统一 `MtprotoAccountPool` 领取/释放，交互任务优先预留槽且不越过 FloodWait。
- 采集编排主干（迁移 `0030`）：`collection_sources` 渠道配置（搜索群/第三方 Bot）+ `collection_tasks` 统一任务队列（租约、优先级、立即执行、失败重试）；G 档线索入库 `ingest_peer_clue`；后台采集管理改为采集列表/采集队列/渠道配置/采集账号/采集节点；后台 worker `spawn_collection_workers` 随采集开关启动。
- 真实关键词执行器与搜索触发（2026-12-17）：executor 协议号向搜索群/第三方 Bot 发关键词、解析按钮链接并回调翻页；`listener` 账号流式监听搜索群用户关键词；Bot/MiniApp 搜索异步触发 `own_search` 高优先级任务并按 queued 任务提权；`collection_switches` 控制聚合搜索（默认开）与顺路采集（默认关），打开顺路采集自动生成 `link_collect` 子任务；采集列表工具栏提供两个开关。
- 任务管理 / 用户搜索任务（迁移 `0031`，2026-12-17）：`search_tasks` 记录每次 Bot/MiniApp 搜索（来源、用户、关键词、筛选、状态、聚合状态、耗时、结果数、关联采集任务、过期）；`search_task_events` 记录 callback 翻页/筛选与 MiniApp 打开结果；`collection_tasks.search_task_id` 关联派生采集任务；`bot_jobs` 持久化延迟删除并替代进程内 sleep；`group_events` 做群消息去重。
- 群内搜索门禁（2026-12-17）：`group_settings` 增加 `search_enabled / search_max_units / search_rate_per_user_min / search_rate_per_chat_min / admin_exempt`；忽略 bot/匿名/转发/via_bot/编辑消息；长度全角 2/半角 1；管理员豁免；关闭搜索不影响欢迎/验证/屏蔽词。
- 父子 Bot（2026-12-18，12-19 收敛）：迁移 `0038_bot_instances` + `0039_bot_clone_menu` + `0046_clone_bot_home_menu`；系统级多 BOT 由后台「BOT管理 → 添加BOT」手动 Token 添加（受益人为品牌名）；「克隆机器人」固定在根菜单最后一行，系统级 BOT 直达克隆页，用户克隆 BOT 经 `clone_bot` 深链跳主 BOT `/start` 直达克隆页后接收 Token 创建（发送者 uid 即受益人），自动初始化名称/签名并推送使用规则；启动与每次工作前校验资料，违规立即停用并由子 Bot 通知；后台列表列名为「受益人」，用户列表「频道/群组/bot」显示 x/x/x。详见 `docs/sub-bot-contract.md`。
- 统一收益引擎（2026-12-19，迁移 `0040_earning_engine.sql`）：所有用户收益经唯一 `StorageRepository::credit_earning` 写入同一 `wallet_transactions`（append-only、`tx_id` 幂等、`source_ref` + `earning_day`；不建平行收益表、不新增余额桶；`adjust_wallet` 仅限人工调账）。已接入：群搜索 UV 分成（从 `search_tasks` 按北京时间日结，移除搜索热路径发钱）、邀请一级/二级奖励（`/start a_<uid>` 服务端 first-touch `referrals`，两级固化、7 天有效用户窗口）、好友搜索一级/二级返佣（次日结算 + 好友/受益人/全站上限）、昵称/简介奖励迁入 `promo_reward`、新增「关注官方频道」`earn_follow` 页面与 `promo_reward` 奖励。修复 `search_logs.bot_username` 写真实渠道；后台新增「财务管理 → 收益规则」与 `GET/POST /api/admin/earning-rules`、`POST /api/admin/earnings/settle`；服务端每 5 分钟幂等结算。详见 `docs/earning-contract.md`。
- 后台导航（2026-12-17）：`采集管理` 改名 `任务管理`（任务队列 / 采集队列 / 采集列表 / 渠道配置 / 采集账号 / 采集节点）；`收录列表` 改名 `频道群组`，新增 `收录内容`（视频/图片/音乐/消息/机器人/文件，按收录时间倒序）。

### 2.2 尚未完成

- 聚合搜索“广告 + 自有优先 + 第三方去重后补位”的展示融合（开关、任务触发、G 档线索已落，前端融合仍待接）。
- 完整群管能力执行层（入群验证状态机、搜索验证码、欢迎模板/清理、广告拦截/防刷、定时群发、关键词回复、频道 `channel_post` 自动收录）——见 TD-012。
- 批量动作逐页接入（广告订单/举报/采集队列/BOT/提现导出等）。
- 系统设置、权限配置的表单化迁移。
- 采集节点调度、分布式 `sousou-agent` 的生产化。
- 第三方搜索协议号执行器真号联调（TD-009）。
- 财务对账、通知告警、备份恢复、版本发布记录。
- 子 Bot 渠道收益结算（`channel_revenue` 分账、`total_queries` 汇总、BOT 列表收益列，TD-015 剩余部分）与子 Bot 内打开 MiniApp 的独立会话签发（TD-016）。
- SOSO 其余收益源（邀请排行榜/下级/佣金账单/红利计划 UI、小程序提现与自动出款、违规回收反冲）见 TD-017；六类广告位与频道/群组广告变现分账已于 2026-12-19 落地（`docs/ads-contract.md`）。

## 3. 已取得里程碑

| 时间 | 里程碑 | 说明 / 证据 |
| --- | --- | --- |
| 2026-12-13 | 新仓库与基线 | 从 `../suoyin/PJBL` 复制出 `sousou`；建立 `refactor/generalize`；视频基线保护写入 AGENTS.md |
| 2026-12-15 | 泛化契约 | `VerticalProfile`、`facets`、维度表、关键词、联邦节点、菜单榜单等迁移落地 |
| 2026-12-16 | 收录观察期 | 72h 观察、E 档阈值 0.20、样本 ≥ 10、掉管理员驳回通知；见 `docs/submission-review-flow.md` |
| 2026-12-16 | 群组能力字典 | `group_settings.capabilities`；审核队列 BOT 列显示 x/8 能力来源 |
| 2026-12-16 | 四榜算法落地 | `rankings.rs` 四榜评分/门槛/权重 + `recompute_rankings` 定时重算 + 算法条目下架持久化；见 `docs/ranking-algorithms-design.md` §7 |
| 2026-12-17 | 资源生命周期档位 | G→F→E→D：搜索同权 D/E、F/G 降级；E 30 天新秀扶持期满自动 D；迁移 `0028_resource_tiers.sql`；新秀榜用 E 档 `tier_since` |
| 2026-12-16 | 后台列表单一化 | 所有列表迁移 `dataTable`；`toolbar → table-modern → bulkbar` 统一骨架 |
| 2026-12-16 | 后台表单契约 | `formCard / form-grid / form-actions` 落地到广告定价、收款通道、收录规则 |
| 2026-12-16 | 控制中心 | 工作台与搜索分析合并为一级直达「控制中心」；侧栏改为可折叠图标栏；搜索时间筛选进入搜索量面板 |
| 2026-12-16 | 文档收口 | AGENTS.md 增补后台契约、已知坑、协作偏好；本发布说明建立 |
| 2026-12-16 | 热搜契约落地 | 迁移 0027；热搜/分类拖拽排序与状态开关；分类选择器全局 120px |
| 2026-12-17 | 协议号角色池 | 迁移 0029；统一租约调度；交互预留 executor_reserved |
| 2026-12-17 | 采集编排主干 | 迁移 0030；渠道配置 + 统一任务队列 + G 档线索入库 + 采集管理五页整改 |
| 2026-12-17 | 关键词执行器与触发链路 | MTProto executor 发词/解析/回调翻页；listener 更新流监听关键词；搜索入口异步触发聚合任务；聚合搜索/顺路采集开关（TD-009 待真号联调） |
| 2026-12-17 | 任务管理与搜索门禁 | 迁移 `0031`：`search_tasks` / `search_task_events` / `bot_jobs` / `group_events`；任务队列页面；收录内容页面；群内搜索开关/长度/限速/豁免/去重；延迟删除持久化 |
| 2026-12-17 | 运维页面重构与处置风险 | `收录内容→内容收录`、`审核风控→风控审核`、`举报处理→处置风险`；资源/链接并入类型/内容；顶部选择器顺序与状态体系统一；迁移 `0033` 支持举报与风险预警事件、警告状态 |
| 2026-12-18/19 | 父子 Bot 与 BOT列表 | 迁移 `0038_bot_instances` + `0039_bot_clone_menu` + `0046_clone_bot_home_menu`；系统级多 BOT 仅由后台「BOT列表 → 添加BOT」创建，用户克隆 BOT 由根菜单最后一行「克隆机器人」在系统 BOT 对话创建（用户克隆 BOT 点击时经 `clone_bot` 深链跳主 BOT `/start` 直达克隆页）；Token 加密（`BOT_TOKEN_ENC_KEY`）、资料守卫/停用通知、收益受益人；BOT列表顶部渠道/受益人/状态筛选+搜索、状态开关、活跃用户、最后活跃；用户列表 x/x/x |
| 2026-12-19 | 统一收益引擎 | 迁移 `0040_earning_engine.sql`：`referrals` 两级邀请归因、账本 `source_ref/earning_day`、`credit_earning` 唯一入账（幂等 + 日/累计/全站上限）；群搜索分成/邀请/好友搜索返佣/昵称简介关注频道任务迁入统一引擎；后台收益规则页与结算 API；`search_logs.bot_username` 修复；见 `docs/earning-contract.md` |
| 2026-12-19 | 统一广告系统 | 迁移 `0041_ad_slots_orders.sql`：`ad_slots` 六类广告产品目录 + `ad_orders` 唯一订单状态机（价格/规则快照、容量、请求幂等、审核、到期、驳回/幂等退款）；搜索订单自动生成预付费 `ad_campaigns` 影子；外部群/频道投递与 `delivery_issue` 人工接管；频道/群组广告分成走 `credit_earning(channel_revenue)`（`adrev:order:{id}` 幂等）；后台「营销管理 → 广告位 / 广告订单」与 Bot 营销中心下单向导；见 `docs/ads-contract.md` |

关键提交：

- `8f59459` 收录列表改为 `dataTable`，后台列表实现单一化
- `38ba27f` 控制中心合并搜索分析并重构侧栏导航
- `1192bf0` 搜索时间范围移入搜索量面板

## 4. 本阶段交付清单

### 4.1 控制中心

- 待处理、搜索分析 KPI、资金、内容与流量、后台任务、搜索明细、机器人。
- 时间范围：近 1 天 / 近 7 天 / 近 30 天，位于「近 N 天搜索量」面板标题右侧。
- `#analytics` 旧链接回落到控制中心，不再保留独立分析页。

### 4.2 收录与审核

- 收录列表：类型、状态、分类、内容过滤、拉新推送均可行内修改；状态只读；支持勾选与基础批量条。
- 风控审核：状态（全部/待采集/观察期/待审核/已收录/已驳回/已下架）+ 渠道/来源/类型/内容/状态/分类筛选与搜索；TGCred/质量、收录快照与逐日详情抽屉。
- 内容收录：资源与链接合并进类型/内容列；支持渠道/来源/类型/内容/状态/分类筛选。
- 处置风险：合并用户举报与风险预警事件，列固定为渠道/来源/类型/内容/状态/原因/操作；操作支持下架、警告、忽略。
- 收录规则：A–E 评级阈值、观察期、自动通过/驳回规则。
- 观察期：提交人、资源、类型、BOT 权限、人数、三天数据、成人内容、操作。

### 4.3 热搜、分类与榜单

- 热搜榜单：创建、排序、分类、置顶/隐藏/加权。
- 内容分类：创建、删除、排序；Bot 与 MiniApp 同步。
- 四榜：新秀/群组/频道/视频，人工创建与排序；默认算法后置。

### 4.4 后台 UI 系统

- `dataTable`：列渲染可返回任意行内控件；行勾选、全选、批量条、行末排序。
- `listShell`：页面动作与 tabs 收进首行工具条，列表统一 `table-modern`。
- `formCard`：分区卡片、响应式两列、吸底操作条。
- 视觉语义：状态绿/黄/红；评级 A 橙、B 紫、C 青、D 灰蓝、E 蓝；内容过滤 🔞 / 白点 20×20 对齐。
- 页面不写大标题/说明段；口径用列头 `infoDot`；空态居中；不显示「共 N 条」。

## 5. 下一步计划

### P0（下一阶段立即做）

1. **批量动作逐页接入**：广告订单、举报处理、采集队列、BOT 管理、提现导出。
2. **系统设置 / 权限配置表单化**：从只读 panel 迁移到 `formCard`。
3. **聚合搜索 + 顺路采集**：搜索默认聚合；自有结果优先、广告最前、聚合去重后补位；视觉上不分区的统一列表；开关可配置。
4. **收录规则与四榜算法**：先把评级阈值、样本门槛、榜单权重跑通，再接入定时重算。
5. **采集节点生产化**：任务租约、节点心跳、能力路由、低配 `sousou-agent`。

### P1（随后）

6. 用户自建子 Bot：名称/头像可定制，能力由后端统一提供。
7. 财务对账、收款通道扩展、提现导出与退款/争议。
8. 通知告警、备份恢复、发布记录与回滚点。
9. 用户画像与增长自动化：自荐、互推、召回、充值买量补数据。

### P2（中期）

10. 联邦快照与 `cursor + section` 搜索接口。
11. 榜单/热搜的离线计算与实时增量结合。
12. 内容治理与反滥用：命中规则、自动下架、审计闭环。

## 6. 风险与约束

- **前端资源嵌入**：`admin.js/admin.css` 通过 `include_str!` 编译进二进制，改完必须重新构建并 cache-bust。
- **旧链接**：`#analytics` 已回落控制中心；外部系统若依赖独立分析页需改链接。
- **迁移编号**：当前最新 `0041_ad_slots_orders.sql`，下一个 `0042`；旧文档中的 0008/0026 等编号已过期。
- **视频基线**：任何泛化改动不得改变 `VERTICAL_PROFILE=video` 输出；`SafetySentinel` 不可弱化。
- **生产前置（2026-12-19 锁定）**：
  - **`BOT_TOKEN_ENC_KEY`**：子 Bot Token 静态加密主密钥（AES 替代方案 `v1:` 认证加密）；生产环境必须固定配置并做密钥备份（64 位 hex 或强口令），只放服务端环境变量/密钥管理，禁止入 Git/前端/日志。**密钥丢失或更换会导致已有 `bot_instances.token_cipher` 无法解密，必须重新录入 Token**。
  - **`ADMIN_API_TOKEN`**：后台当前为**单管理员口令模式**。访问后台页面后在登录框输入管理口令，前端对 `/api/admin/*` 请求携带 `x-admin-token`；不是 Telegram 账号登录。生产必须替换默认 `sousou-admin-dev-token` 为强随机值，并通过 HTTPS/反向代理、VPN/内网或 IP 白名单保护后台入口。
  - 父子 Bot 的 `BOT_TOKEN_ENC_KEY` 与后台登录无关；两者不可复用同一密钥。
  - 默认 `ADMIN_API_TOKEN` 必须替换；内存 fallback 仅用于演示，重启会丢数据；上线前必须接 PostgreSQL/Redis 并做备份。
- **AGPL**：对外提供网络服务须履行 AGPL 源码开放义务。

## 7. 验证与发布

```bash
# 1. 类型检查（提交前最低要求）
cd sousou
cargo check --workspace

# 2. 全量测试（跨 crate 改动 / 发布前）
cargo test --workspace

# 3. 后台前端语法检查（在 SuperTG 根目录执行）
node --check sousou/crates/sousou-admin/src/admin/admin.js

# 4. 构建服务
cmd /c 'call "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul && set "CARGO_PROFILE_DEV_DEBUG=0" && cargo build -p sousou-server'
```

发布检查清单：

- [ ] `cargo check --workspace` 通过
- [ ] `cargo test --workspace` 通过
- [ ] 后台 JS 语法检查通过
- [ ] `ADMIN_API_TOKEN`、`PAYMENT_WEBHOOK_SECRET` 已替换为随机长串；后台入口已加 HTTPS/VPN/IP 限制
- [ ] `BOT_TOKEN_ENC_KEY` 已在服务端固定配置并备份（更换/丢失会导致旧 Bot Token 无法解密）
- [ ] PostgreSQL / Redis / 索引卷已挂载并验证重启不丢数据
- [ ] 迁移编号连续、无重复
- [ ] 视频基线回归通过
- [ ] 发布说明与 AGENTS.md 已同步

## 8. 版本记录

### v0.1 — 2026-12-16（内部可用）

- 完成控制中心、收录观察期、群组能力字典、后台列表/表单统一、侧栏折叠与搜索分析合并。
- 明确后台 UI 契约、已知坑与协作偏好。
- 聚合搜索、榜单算法、批量动作、采集节点生产化仍后置。

### v0.2 — 计划中

进入条件：

- 批量动作至少覆盖广告订单、举报、采集队列。
- 聚合搜索与顺路采集可开关，且自有/聚合去重排序稳定。
- 四榜算法与收录规则可配置并定时重算。
- 系统设置/权限配置完成表单化。

## 2026-12-19 Managed Bots 自动开启与快捷创建自动绑定

- 新增 `crates/sousou-bot/src/managed_bots.rs`：`enable_management_mode`（Bot API 10.5 `setMySettings { can_manage_bots: true }`）、`fetch_managed_bot_token`（`getManagedBotToken`）、`parse_managed_bot_update` 与 `ManagedBotPolling` 原始长轮询监听器（显式 `allowed_updates` 含 `managed_bot`，保留 teloxide 对其它更新的解析；不支持时自动回退）。
- 系统级 BOT 初始化（`configure_bot_profile`）、后台添加系统 BOT（`bind_bot_instance(System)`）与同步系统 BOT 资料时自动开启 Bot Management Mode，无需再在 @BotFather MiniApp 手动设置。
- 系统级 BOT 改用 `ManagedBotPolling` 分发；`managed_bot` 更新自动执行 `getManagedBotToken` → `bind_bot_instance(UserClone)` → `send_clone_success`，快捷创建后可自动完成绑定；手动转发 BotFather Token 消息的兜底路径保持有效。
- 单元测试：`managed_bots` 解析/URL 构造测试，`sousou-bot` 共 79 项通过。

## 2026-12-19 克隆机器人页文案与嵌套修复

- `body_vars.rs::me_clone_bot` 改为参考版文案（`➕ 克隆{品牌}机器人：` + 4 条说明 + 快捷创建 + BotFather 手动步骤 + 头像提示）；新增 5 个动态链接变量：`快捷创建`（`https://t.me/newbot/<当前Bot>/bot`）、`BotFather链接`、`新建机器人命令`（`?start=newbot`）、`当前Bot链接`、`头像命令`（`?start=setuserpic`），由 `sub_bot::clone_bot_page_vars` 统一生成。
- 修复克隆页嵌套：移除 `开始克隆` 按钮与第二层 `clone_bot_prompt` 提示页（旧 `a:bot.clone:start` 回到同一页），克隆页只保留菜单的返回行。
- 私聊转发 @BotFather 的 Token 消息/粘贴纯 Token 自动识别进入 `clone_bot_flow`（`looks_like_bot_token_submission`），无需 PendingInput；消息仍立即删除。快捷创建为 Telegram Managed Bots 链接，需在 BotFather Mini App 为当前 Bot 开启 Bot Management Mode。

## 2026-12-19 Bot 群频道榜重构与内容榜同源

- `pages.rs` 新增统一 `render_rank_page` / `RankPageState`：群频道榜（`ranking_index`）与指定榜单（`ranking_board`）共用一套页面；四榜 tab 同一行、默认新秀榜；选中内容榜显示内容总榜，五类内容子榜行向上展开在四榜 tab 上方；末行 `最新（综合两态）· 过滤 · 下一页（仅确有下一页）· 返回首页`。回调 `a:ranking.board:<board>:<sub>:<sort>:<minor>:<page>`，后台编排能力预览可实时切换。
- 新增 `sousou-core/src/content_boards.rs`：`build_content_boards` 与 `content_lifecycle_status` 收口 Admin `/api/rankings` 与 Bot 内容榜为唯一实现；内容榜只取已收录 active 内容，每页 10 条、单榜上限 50 条；综合按浏览/转发，最新按发布时间；过滤排除 NSFW。
- 搜索关键词结果页控制行在 `过滤` 后追加条件 `下一页` 与 `🏠 返回首页`。
- 赚钱首页移除重复的动态分享 URL 行，仅保留菜单树 `一键分享赚 USDT → earn_share`。

## 2026-12-19 克隆入口置底与跨 BOT 深链

- 迁移 `0046_clone_bot_home_menu.sql`：将「克隆机器人」从「我的」子菜单迁至根菜单最后一行（`slot=4, sort=10`），并清理旧子节点/重复根节点；`memory.rs` 默认种子同步。
- 新增 `TrafficPurpose::CloneBot`（`clone_bot`）与 `TrafficLinkBuilder::clone_bot_deep_link`：用户克隆 BOT 的根/子菜单克隆入口在 `render_frame::page_parts_tracked` 交付层被改写为主 BOT `https://t.me/<main_bot>?start=<token>`；`wrap_url` 保留已签发的跨 BOT 深链，不再包 `/r/{token}`；主 BOT `/start` 校验目标后直接渲染 `me_clone_bot` 克隆页。
- 新增 `sub_bot::platform_bot_directory` 与 `BotRuntimeContext::platform_bot_directory()`：环境变量首个主 BOT 优先，否则最早创建且启用的系统级 DB BOT；env + DB 系统 BOT 运行时实时汇总，统一用于克隆冲突校验与克隆入口回跳目标。

## 2026-12-19 统一流量主干（traffic_tokens / traffic_events）

- 迁移 `0045_traffic_unified.sql`：新增 `traffic_tokens` 与 `traffic_events`，回填并移除旧 `ad_events` / `search_task_events`；`search_tasks.source_kind` 迁移为 `entry_kind` 并增加 `traffic_token`。
- 新增 `crates/sousou-core/src/traffic.rs`：`ActorContext`、`EntryKind`、`TrafficToken`、`TrafficRef`、`TrafficEvent`、`TrafficLinkBuilder` 作为唯一身份/令牌/事件/链接主干。
- Bot：`/start` 统一 token dispatcher（搜索/互推/验证/邀请）；`/r/{token}` 统一跳转；所有 PageView 交付层统一包装外链/深链；`s:<search_task_id>` 搜索回调；`chat_member`、`chat_join_request`、`my_chat_member` 写入 `traffic_events`；群验证改用单次 `group_verify` token。
- MiniApp/Admin：`/api/traffic/open`（initData 验证后记录精确点击并返回服务端目标）； `/api/webapp/invite-link` 服务端签发 referral token；搜索响应返回 `tracked` 令牌映射；移除 `/api/search/task-event` 与 `/r/ad/{id}`。
- 采集域保持隔离：第三方搜索群监听仍只入 `keyword_collect`，不写 `traffic_events`。
- 回归：`cargo test --workspace` 通过；新增 `crates/sousou-storage/tests/traffic.rs` 与 `render_frame` 单元测试。

## 2026-12-19 父子 BOT / BOT列表与运维安全契约（务必保留）

- **系统级多 BOT 唯一入口**：后台 `BOT管理 → BOT列表 → 添加BOT`（手动填 Token + 名称）。环境变量 `TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG` 的主 BOT 作为启动引导与只读行合并展示；不再从其他页面或 MiniApp 添加系统 BOT。
- **用户克隆 BOT 唯一入口**：根菜单最后一行 `🤖 克隆机器人`（迁移 `0046`）。系统级 BOT 点击直达克隆页；用户克隆 BOT 点击经统一 `clone_bot` 深链跳主 BOT `/start` 直达克隆页，再由用户点击开始。发送 Token 的 Telegram 用户即 `owner_tg_uid` / 受益人，自动初始化名称（必须含品牌关键词）、简介/描述并推送使用规则；Token 消息立即删除；每用户最多 3 个。
- **BOT列表表单契约**：顶部容器为 渠道 / 受益人 / 状态 选择器 + 搜索框 + 搜索 + 添加BOT + 刷新；列表列为 BOT / 受益人 / 状态（开关）/ 资料 / 活跃用户（近 7 天去重搜索用户）/ 最后活跃（最后处理更新或搜索任务时间）/ 操作。后台添加的系统级 BOT 与用户克隆 BOT 除「受益人」列外视觉与操作一致（系统级=品牌名，用户克隆=用户 uid）。
- **资料守卫**：用户克隆 BOT 启动与每次工作入口第一步校验名称/签名/描述；违规立即 `is_active=false`、暂停收益，并用该子 BOT 通知受益人。
- **职责解耦**：添加系统级 BOT 只写一条 `bot_instances`（`owner_tg_uid=NULL`）并推资料，由 supervisor 每 20 秒读取并复用同一 `launch_bot_runtime`（菜单/PageView/搜索/钱包共用）；无按 BOT 硬编码、无需重启或改环境变量。同一 `bot_username` 禁止同时作为环境变量主 BOT 与后台系统 BOT，禁止把用户已克隆 BOT 再加入系统 BOT，避免重复 polling。
- **登录与密钥**：后台是 `ADMIN_API_TOKEN` 单管理员口令（`x-admin-token`，非 Telegram 登录）；`BOT_TOKEN_ENC_KEY` 是子 BOT Token 静态加密密钥（`v1:` 认证加密）。两者独立，生产必须在服务端固定配置并限制后台访问，密钥丢失/更换需重新录入所有子 BOT Token。

## 2026-12-18 编排工作台 v3（同源模拟输入 / 紧凑面板 / Bot 资料契约）
- v3.10（2026-12-18）：修复实时预览点击按钮后丢失「超级管理员 / 指令」引用标题的问题——实时预览保留发出的消息与引用块（与 TG 原地编辑消息一致），只替换正文与按钮，画面不跳动。
- v3.9（2026-12-18）：模拟手机屏幕改为严格 9:16 并增高（充分利用底部空间、右侧面板同高、页面无外层滚动）；修复点击按钮进入实时预览后内容跳到顶部的问题（卡片贴底对齐输入栏，不再跳动）。
- v3.8（2026-12-18）：编排 Token 编辑器识别 Telegram HTML 标签并渲染为行内格式（加粗/斜体/等宽/链接/换行），保存时序列化回规范标签并转义文本，后台编辑/手机预览/TG 实际显示一致；不清理模板中的 `<b>/<i>/<code>`。
- v3.7（2026-12-18）：保留 Telegram HTML 标签并让后台手机预览按 TG 白名单真实渲染加粗/斜体/等宽/链接；按钮统一「单击=执行点击 + 右侧显示按钮内容」，移除双击旧约定、双击编辑文本与右键编辑文案菜单项；取消独立「模拟预览」模式，动态按钮与消息直接调用真实后端渲染在同一手机内以「实时页面/消息测试」展示，右侧面板保持编排内容。
- v3.6（2026-12-18）：动态变量选择器恢复为「＋ 动态变量」弹出列表（定义名 + 说明）；页面正文内动态变量胶囊完整显示该变量当前页面的全部内容（保留换行、不截断省略、自适应多行高度）。
- v3.5（2026-12-18）：页面正文统一为行内 Token 模板（`body_vars.rs` 配置/动态变量注册表 + 默认模板 + `PageView.body_template` 单遍渲染 + 保存作用域校验）；配置变量 token/色块显示实际配置内容（未配置显示变量名），动态变量显示当前页面实时内容并用 `<select>` 选择器按定义名插入；`/start` 拆分为根欢迎语与输入框提示两条消息（`bot_menu_root_text` + `bot_menu_start_hint`），根面板改为两条消息编辑器并移除重复展开预览；全部 builtin/特殊页正文改为模板驱动，动态页编辑不再整段覆盖动态数据。
- v3.4（2026-12-18）：按钮标题/触发方式 1:1 等宽；动作目标说明内嵌为选择器选中项后的浅色文本（下拉列表仍只显示名称），移除下方说明卡；Bot 资料页按对话页同构逻辑重写（仅可编辑的 Bot 名称/简介/描述，变量高亮编辑器 + 色块 + 字符计数 + 恢复默认 + 700ms 自动保存，移除重复标题与只读徽章）。
- v3.3（2026-12-18）：模拟输入框 `/` 命令补全（同 TG 左对齐列表 + 键盘导航）、任意输入自动折叠 ReplyKeyboard；手机与面板全高利用（`calc(100vh - 132px)`，无页面滚动）、手机 450px、滚轮滚动修复；右侧面板不翻页、编辑器弹性填满、标题与触发方式同行、动作目标全宽可搜索下拉；预览身份固定 `88888888` 并移除 UID 输入；左下角 BotMenuButton 可选中编辑/双击打开，不再显示静态「左下角按钮」行。

- 编排工作台 v3：`GET /api/admin/orchestration-schema` 新增 `reply_keyboard` / `commands` / `input_field_placeholder` / `menu_button_text`；新增 `POST /api/admin/bot-simulate`，在模拟手机内直接输入 `/start`、`/help`、已注册命令、ReplyKeyboard 按钮文本或关键词，走与线上 Bot 同一 `PageView` + `SearchEngine` 返回真实页面。
- 模拟手机输入栏与 Telegram 客户端同构：左侧 BotMenuButton（品牌模板 `brand_menu_button`，默认 `{英文}发现`）+ 附件，右侧合并态 3 个按钮（展开键盘 / 表情 / 麦克风），展开态隐藏表情只留收起键盘 / 麦克风；展开显示 ReplyKeyboardMarkup 行（🏠 首页 / 🧭 发现 / 👤 我的）；Bot `/start` 同步发送该常驻键盘与 `🔍 输入关键词搜索...` 占位符。
- 右侧面板紧凑限高同屏：按钮图标+文案合并为单输入框；移除底部操作区与「可见性与状态」，启停/可见范围改由手机右键菜单；页面正文回显当前真实内容（内置正文只读回显、编辑即覆盖、可恢复内置）；变量色块与正文高亮同色且显示中文 `{品牌}/{英文}/{频道}/{备用}`；长说明统一改为正圆 `?` 按钮（点击弹出、点别处/Esc 消失）。
- Bot 资料契约：新增 `sousou_bot::profile::{BotProfile, ResolvedBotProfile}`、`/api/admin/bot-profile` 与 `profile::push_to_token`（`setMyName` / `setMyShortDescription` / `setMyDescription`）；启动与后台保存统一推送并支持品牌变量。点击手机顶部头像/标题进入 Bot 资料页预览与右侧编辑（名称/简介/描述 + 只读边界）；`ResolvedBotProfile::diff/matches` 作为后续用户克隆 Bot 强制资料对齐、收益发放与改资料后能力禁用的统一入口。详见 `docs/bot-profile-contract.md`。
- 品牌菜单按钮并入品牌配置：新增 `brand_menu_button`（默认 `{英文}发现`），线上 `setChatMenuButton`、预览与编排手机统一经 `Brand::menu_button_text()` 展开，不再硬编码「SouSou发现 / SOSO发现」。

## 2026-12-18 Bot 多级菜单树与手机预览设计器
- `menu_items` 升级为菜单树（迁移 `0035_menu_tree.sql`：`parent_id` + `body_text`），支持任意层级的自定义子菜单与内置动态页混排。
- Bot 新增 `menu|node|<id>` 通用节点渲染；「我的 / 帮助 / 赚钱」预置静态层级迁入菜单树，动态数据页保留内置渲染器；旧回调（`menu|me`、`me|overview` 等）优先解析到树节点。
- 后台「BOT管理」重做为仿手机屏幕的菜单设计器（深色 Telegram 视觉）：无顶部工具栏；消息卡片顶部显示「超级管理员」引用块（内联导航引用不变，下条打开更新为按钮文案）；文本区在上/按钮区在下，每行最多 5 个按钮、行数不限；左键单击选中/双击打开，右键按钮、文本、空白区域均弹出完整能力菜单（编辑文案/菜单文本、右侧/下方/内部创建、打开此层、返回/回根、删除），编辑失焦自动保存；右侧面板无折叠项、全部平铺（点击后模式、点击行为、条件字段、可见范围、启用）；长按拖拽入行（空行独占、已有行共享宽度）；新增根欢迎语编辑（`/api/admin/menu-root`）与群组管理/频道管理快捷动作；Bot 运行时支持 new_message 发送新消息与 url 直接跳转。
- 键盘模型切换为参考项目（kbindex/SOSO）双层结构：静态导航全部由 `menu_items` 树驱动，渲染器只保留动态数据按钮；`render_menu_node` 合并「动态按钮行 + 树子节点行 + 自动 🔙 返回」；移除全部硬编码静态键盘与返回按钮；补齐帮助子页/增长台/邀请好友/群组频道管理的树种子。
- 菜单设计器改为真实预览：
  - 新增 `GET /api/admin/menu-preview`（根菜单 / `?node_id=`），直接调用 Bot 的 `start_fixed_rows` / `configured_menu_rows` / `render_menu_node` 生成文本与完整键盘；
  - 手机屏幕展示真实欢迎语、真实固定入口按钮（拉我进群 / 试试内联搜索 / WebApp，只读）与真实节点按钮（含返回）；
  - 头部改为真实 Bot 用户名，移除虚构月活 / 时间 / 底部标签 / 提示气泡。
- 接口校验补齐：builtin page 白名单、父子循环检测、外链 https 校验；内存 fallback 同步预置完整菜单树并级联删除。

## 2026-12-17 Bot 菜单编排与榜单收口
- 清理旧版榜单定义（`0034_bot_menu_rank_cleanup.sql`），Bot 排行榜固定四榜：`⭐ 新秀榜 / 📣 频道榜 / 👥 群组榜 / 🎉 内容榜`，内容榜标题统一为「内容榜」。
- 后台「BOT管理」接入 `menu_items` 菜单编排：状态筛选、搜索、刷新、添加/编辑/删除、拖拽排序、行内启停；编辑项支持直达指定榜单（`kind=ranking_board`）。
- Bot 主菜单默认种子更新为 `🔥热搜 / 🧭发现 / 🏆排行榜 / 👤我的 / 🤝帮助 / 🎁赚钱 / ➕添加到群组 / ➕添加到频道`；内存 fallback 同样内置默认菜单。
- 契约文档：`docs/bot-menu-contract.md`。

## 2026-12-17 协议号统一调度池
- `crawler_accounts` 新增角色（`resident/similar/listener/executor/executor_reserved`）与 `cooldown_until`（迁移 `0029_crawler_account_roles.sql`），历史账号默认 `resident+similar`。
- `MtprotoAccountPool` 统一租约调度：单账号单任务互斥、角色过滤、交互搜索预留池优先、后台任务遵守主动冷却、FloodWait/Banned 硬限制优先；相似频道与私密群采集改走同一租约接口。
- 后台「采集账号」展示角色并支持 `POST /api/crawler/accounts/{id}/roles` 配置角色。


