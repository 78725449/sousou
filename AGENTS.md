# AGENTS.md — PJBL（原 maotan / SouSou）

> 本文件是本地调研注解，不属于上游仓库；上游代码保持只读。
> 本目录是 `suoyin/PJBL`（2026-12-13 由 `suoyin/maotan` 改名而来），不是 `suoyin/` 本身。

## 1. 上游仓库来源

| 项 | 值 |
|---|---|
| 上游仓库 | https://github.com/ranyu696/maotan |
| 拉取方式 | `git clone --depth 1`（浅克隆，`.git/shallow` 存在） |
| 基线分支 | `main` |
| 基线 commit | `90d29f668285cc1d0a8b301083c136d040fe99ec` |
| 上游提交 | 2026-12-05 `ranyu696` — `MaoTan: Rust Telegram hybrid search engine bot` |
| 项目名 | 猫探 MaoTan（README）；代码内部名 SouSou，crate 前缀 `sousou-*` |
| 许可证 | AGPL-3.0-only（见 `LICENSE`） |
| 本地目录 | `suoyin/PJBL`（原 `suoyin/maotan`） |
| 说明 | 本 AGENTS.md 为本地新增，上游仓库没有该文件；上游更新时不要覆盖本地注解 |

需要完整历史时：

```bash
git -C suoyin/PJBL fetch --unshallow
```

## 2. 项目初衷：它想解决的五类痛点

1. **Telegram 官方搜索不可用**：只能搜已加入会话或已知用户名的公开频道，番号、字幕片、文件包、长文散落在海量频道与私密群。
2. **资源发现成本高**：用户靠人肉转发和互推找内容，没有统一索引。
3. **搜索流量无法变现**：需要把查询流量转成广告、充值、分成。
4. **群主缺少增长动力**：需要一套“拉 Bot 进群 → 群内搜索 → 赚分成 → 换推广金”的飞轮。
5. **采集与合规风险**：账号易封、内容易跑偏（网赌/诈骗/未成年），需要防封、审核、风控。

产品假设押在**视频垂类**：番号归一化、长片 vs 30 秒引流假片、片源指纹去重、TGCred 反高仿群、白盒排序调试。

## 3. 我们发现的缺陷 → 它们卡住了哪个痛点

### 3.1 六个 P0（会直接导致业务不成立）

| 缺陷 | 对应痛点 | 现状证据 | 为什么痛点没被解决 |
|---|---|---|---|
| 广告点击闭环断裂 | 变现 | 广告按钮是 `InlineKeyboardButton::url`（`sousou-bot/src/render.rs`）；`record_ad_click` 有实现但**全仓库无调用方**；`AD_CLICK_SHARE_RATIO` 只定义未使用；曝光在 `select_ads()` 渲染前就扣费且 `let _ =` 吞错 | 广告主拿不到点击反馈，CTR 恒为 0；点击分成承诺不成立；扣费可被刷、失败可白嫖 |
| UV 分成无上限 | 增长 + 变现 | `pg_redis.rs::record_group_search_uv` 只用 `PFADD` 做“每人每群每天”去重；无每群/每人/全局日上限；实时入账；HLL key 无 TTL | 单账号刷不动，但多账号 Sybil 可规模化套现；2¢/UV ≈ $20 CPM，对比 $1 CPM 广告底价严重倒挂 |
| 索引逐条提交 | 搜索体验 + 稳定 | `sousou-index/src/lexical.rs` 每篇文档 `commit()`；`vector.rs` 每篇一次 `PUT ?wait=true` | 抓 300 条 = 300 次 fsync + 300 次 HTTP，采集规模上不去，索引延迟高 |
| 队列会丢任务 | 稳定 | `enqueue_crawl_task` PG+Redis 双写，`pop_crawl_task` 只读 Redis ZSET；`requeue_stale_crawls` 不覆盖 `queued` | Redis 重启后 PG 里 `queued` 任务永久搁浅；目标一旦入队，雪球无法再次入队 |
| 删除/编辑不对账 | 合规 + 信任 | `web_mirror.rs::crawl_history` 只抓比 `last_crawled_msg_id` 更新的消息；无 tombstone、无文本变更检测 | 频道删帖/改标题/转私密后索引仍保留旧内容 → 死链、侵权、违规内容无法自动下架 |
| 语义召回与评估缺失 | 搜索质量 | 默认 `EMBEDDING_MODE=hybrid_hash`，实测为 Jieba + N-gram FeatureHash；无离线评估集、无 AB、无回归保护 | 22% 的向量权重是词面噪声，搜“中字/中文字幕”等近义查询召回差；12 维权重只能靠手感调 |

### 3.2 其他已确认缺陷（P1/P2）

| 缺陷 | 对应痛点 | 现状证据 |
|---|---|---|
| 公开群只能抓卡片，MTProto 无历史读取 | 内容覆盖 | `t.me/s/` 对 group 只返回名片；`acquire_public_slot` 是 dead code；无 `messages.getHistory` |
| `/feed` 是假推荐流 | 留存 | `get_feed_timeline` 使用硬编码查询词 + 用户最近查询拼接，无分页/已读抑制/负反馈 |
| 没有公开 Web 搜索页 | 增长/SEO | 只有 `/admin` 后台和 Telegram Mini App，无站外落地页、无 sitemap |
| 管理台安全薄弱 | 运营安全 | 单 token、无 2FA/RBAC/限流；`CorsLayer::permissive()` 覆盖 `/api/admin/*`；默认 token 公开 |
| 充值 webhook 可伪造 | 资金安全 | secret 放在 JSON body，无 HMAC/时间窗；仅靠 tx_hash 幂等 |
| 无 KYC/AML | 合规 | 提现只校验地址格式（TRC20/TON），无制裁名单、无实名、无金额分层 |
| 大量 `let _ =` 吞错 | 可运维性 | 计费、向量写入、UV 发奖、审核落库失败均静默 |
| 无 CI / 无分位指标 / 无告警 | 可运维性 | 无 `.github`；只有 `/api/metrics` 快照与 heartbeat |
| 无媒体缓存、死链 | 内容体验 | 视频只存元数据，播放跳回 Telegram；频道删除即失效 |
| 广告位半成品 | 变现 | `inline_top` 在模型中存在，拍卖只实现 `top_keyword` 与 `button_sponsor` |

## 4. 整改方案与优先级

完整方案见：`docs/maotan-remediation-plan.md`。

建议顺序：**#3 索引批量写 → #4 队列单一事实源 → #2 UV 上限与 T+1 → #1 广告点击归因/频控 → #5 删除对账 → #6 真语义 + 评估集**。

三处需要先拍板的产品决策：

1. UV 收益是否允许提现（决定上限与 KYC 强度）。
2. 广告按曝光还是点击计费（决定跳转域名与归因链路）。
3. 云端 embedding 是否允许上传频道正文（决定默认语义后端）。

## 5. 本地运行

```powershell
powershell -ExecutionPolicy Bypass -File scripts\run-maotan-webui.ps1
```

- 后台：`http://127.0.0.1:8088`，口令默认 `maotan-local-dev-token`
- 运行模式：无 `DATABASE_URL` → 内存存储 + 演示数据；爬虫关闭（`CRAWLER_ENABLED=false`）
- 编译产物与数据：`scripts/runtime/maotan-webui/`（保留原任务目录名）
- 停止：`Stop-Process -Id (Get-Content scripts\runtime\maotan-webui\run.pid)`

## 5.1 支付层（PaymentProvider）

- `crates/sousou-payments`：`PaymentProvider` trait + `PaymentService`；当前实现 `EpUsdtProvider`（GMPay JSON / HMAC-SHA256，非旧版 MD5 EPay）。
- 订单：`payment_orders`（迁移 `0007_payment_orders.sql`）；建单 `POST /api/payments/epusdt/create`（需 `x-admin-token`），回调 `POST /api/payments/epusdt/notify`。
- Bot：`/recharge 金额` 或 `/wallet` 的快捷/自定义按钮创建订单；自定义金额会把当前消息原地变成输入提示。
- Mini App：`/feed` 的「钱包」tab 通过 initData 鉴权展示余额、快捷/自定义充值和最近订单。
- 配置：`PAYMENTS_*` / `EPUSDT_*`，回调地址必须是公网 HTTPS；旧 `/api/payments/usdt-webhook` 默认关闭。
- 上游网关：https://github.com/GMWalletApp/epusdt （AGPL-3.0，自托管）。
- 验证：`cargo test -p sousou-payments`（固定签名向量）+ 本地 mock 端到端（建单/回调/重放/坏签名）。
- 生命周期：同金额 pending 复用；15 分钟过期；后台维护任务每分钟过期/对账（状态 3 过期，状态 2 缺回调只告警）。
- 真实联调经验（来自 jizhang）：只走 GMPay v2 HMAC-SHA256，禁止回退 MD5/旧 API；金额校验用法币 `amount`（误差 ≤0.01），`actual_amount` 是链上币数量；重复回调按订单/ledger 幂等；回调异常必须回滚；回调路径要绕过 Cloudflare WAF/Cache。
- CI：`.github/workflows/ci.yml` 跑支付单测/前端语法检查；storage job 用 Postgres 16 + Redis 7 跑 `payment_orders` 集成测试。

## 6. 修改规则

- 本目录是上游参考副本，**默认只读**；不要直接改业务代码。
- 需要修改时复制到 `scripts/runtime/pjbl-rework/`，在副本上改，并记录差异。
- 运行时文件（日志、索引、session、测试输出）一律放 `scripts/runtime/`，不要写回本目录。
- 本 AGENTS.md 可随调研更新；上游代码保持原样。

## 7. 变更记录

- 2026-12-13：目录由 `suoyin/maotan` 改名为 `suoyin/PJBL`；新增本 AGENTS.md；同步更新根 AGENTS.md、整改方案、调研文档与启动脚本中的路径引用。
