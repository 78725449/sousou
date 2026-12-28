# 统一广告系统契约（2026-12-19）

> ## ⚠️ 标准对齐状态（2026-12-19 实测更新）
>
> 实测登录态 `@SOSO搜搜` 后确认：**本文件当前描述的是“统一订单内核 v1”，与已观察到的 SOSO 页面行为存在明确偏离**。
> 已观察页面差异摘要：关键词排名有 `/key` 查价/1–10名次月价/24h锁价；品牌认证有品牌词/封面/两排按钮/预览/先审后付/3-6-12月套餐；搜索顶部与底部有展示量套餐/广告草稿/总上限/启动/诊断/最近展现入口；群置顶页面写全搜索群轮播（800U/月，30分钟/群/次），不选目标群；频道广告页面为官方审核频道目录+置顶天数/消息广告价格。
> 证据与明确偏离见 **`docs/soso-ad-standard.md`**；未验证事项/禁止推断清单见 **`docs/ads-standard-refactor-plan.md`**。未验证的定价公式、钱包归属、轮播调度、履约、审核续费、分账等不得用猜测补齐；仍不基于 `ad_slots` 通用槽位扩展未验证的产品能力。
> **0042 边界（2026-12-19）**：`0042_ad_order_pending_payment.sql` 只落地用户已确认的订单确认页 + 余额感知支付决策（`pending_payment` 状态），不新增广告产品字段或 SKU。
> **0043 边界（2026-12-19）**：`0043_ad_keyword_rank.sql` 落地首个关键词排名标准样版：名次库存、可配置名次价格台架、24h 锁价待支付、到期提醒；仍不猜定价公式/创意/审核规则。
> **0044 边界（2026-12-19）**：`0044_keyword_traffic.sql` 落地关键词流量事实底座（`search_logs.query_norm/search_task_id`、`ad_events`、`ad_orders.quote_snapshot`）与关键词排名固定名次直投（`SearchResponse.ranked_ads`、`/r/ad/{order_id}` 点击跳转）；`keyword_rank` 不再生成 `ad_campaigns` 竞价影子，但定价仍使用后台 `rank_prices_cents` 台架，不硬编码未验证公式。SOSO 可见“前10名售罄后开放第11–20名”，但我方产品决定不采用该扩容机制，固定 1–10 名，不作为待开发项。
> **0045 更新（2026-12-19）**：`ad_events` 已回填并收敛为 `traffic_events`，`/r/ad/{order_id}` 已由统一 `/r/{token}` 取代；广告曝光/点击与自然结果/互推/群验证共用同一事件主干（用 `order_id` / `campaign_id` / `placement` 区分），`keyword_traffic_snapshot` 已改为读取 `traffic_events`。下文涉及 `ad_events` / `/r/ad/` 的 0044 描述仅作历史记录。

> 参考依据：SOSO 业务目录（6 类广告 + 频道/群变现） + itboy 广告订单状态机（报价快照、容量、审核、投放、到期、幂等退款）。
> 原则：一套目录、一套订单状态机、一套收益引擎；禁止新增平行广告表/第二套审核逻辑。

## 1. 单一模型

| 层 | 表 / 模块 | 职责 |
| --- | --- | --- |
| 产品目录 | `ad_slots`（`sousou-core::ads::AdSlot`） | 唯一广告目录：类型、名称、价格、时长、同时容量、目标群/频道、分成 bps、启停 |
| 购买与生命周期 | `ad_orders`（`AdOrder` / `AdOrderDraft`） | 唯一订单状态机：请求幂等、价格/规则快照、预付费扣款、审核、投放、到期、驳回/退款 |
| 搜索投放影子 | `ad_campaigns`（`prepaid=true, order_id`） | 只服务通用搜索竞价（品牌/顶部/底部），由对应搜索类订单审核通过后生成；`keyword_rank` 不走竞价影子 |
| 关键词流量事实 | `search_logs` + `traffic_events` + `ad_orders.quote_snapshot` | 统一搜索/广告事件与关键词特征快照；广告曝光/点击以 `order_id`/`campaign_id`/`placement` 写入 `traffic_events`；同一 `search_task_id` 搜索与曝光幂等，报价固化特征依据 |
| 搜索竞价 | `sousou-algo::ads::AdAuctionEngine` | 读取 active prepaid 影子，按 `bid × CTR质量 × 匹配度` 选出顶部/底部广告 |
| 收益引擎 | `sousou-core::earning` | `channel_revenue` 唯一入账通道；幂等键 `adrev:order:{id}` |

迁移：`migrations/0041_ad_slots_orders.sql` + `migrations/0042_ad_order_pending_payment.sql` + `migrations/0043_ad_keyword_rank.sql` + `migrations/0044_keyword_traffic.sql` + `migrations/0045_traffic_unified.sql`。

## 2. 六类广告目录

| kind | 中文 | 投放映射 placement | 关键词 | 目标群/频道 |
| --- | --- | --- | --- | --- |
| `keyword_rank` | 关键词排名广告 | 固定名次直投（`ad_orders.rank_position`，无 `ad_campaigns` 影子） | 必填 | 否 |
| `brand_cert` | 品牌认证广告 | `brand` | 必填 | 否 |
| `search_top_carousel` | 搜索结果顶部轮播广告 | `search_top` | 可选（空=全站） | 否 |
| `search_bottom_button` | 搜索结果底部按钮广告 | `button_sponsor` | 可选（空=全站） | 否 |
| `group_pinned_carousel` | 群组置顶轮播广告 | 外部投递（主 Bot 发送 + 置顶） | 否 | 必填 |
| `channel_ad` | 频道广告 | 外部投递（主 Bot 发送） | 否 | 必填 |

- 默认 6 条广告位由迁移/内存种子创建，**初始 `enabled=false`**；后台「营销管理 → 广告位」配置价格/时长/容量/目标/分成后启用。
- `external` 广告位启用前必须有 `target_chat`（数字 chat_id 或 `@username`）；下单时订单快照该目标。
- 搜索类广告关键词非空时，同时容量按「同一 `slot_id` + 同一关键词（小写）」隔离；关键词为空时按广告位整体计数。外部广告按广告位整体计数。

## 3. 订单状态机

```text
pending_payment ──pay（再次校验名额/余额并扣款）──▶ pending_review
pending_review ──approve(search)──▶ active ──ends_at 到期──▶ completed
       │
       ├─approve(external)──▶ dispatching ──自动/人工确认投放──▶ active ──到期──▶ completed
       │                          │  ▲
       │                          ▼  │
       │                    delivery_issue
       │
       ├─reject──▶ rejected（退款已入账）
       └─refund（未投放前，含 dispatching/delivery_issue）──▶ refunded（退款已入账）
```

- 创建订单（`create_ad_order`）：校验广告位启用、表单与当前名额，快照价格/规则，幂等返回；付费订单进入 `pending_payment`，**不扣款、不占名额**；0 元订单直接进入 `pending_review`。
- 支付订单（`pay_ad_order`）：仅订单所有者可操作；`pending_payment` 时再次校验名额与营销余额，余额充足则原子扣款并转 `pending_review`；余额不足返回 `InsufficientBalance`，订单保持 `pending_payment` 以便充值后重试；重复支付/已终结订单幂等返回原订单，不重复扣款。报价/订单过期规则仍待产品确认，不设默认过期。
- `active` / `completed` 不可退款（已实际投放）。搜索类 `active` 自动写 `starts_at=now`、`ends_at=now+duration_days`：除 `keyword_rank` 外的搜索类生成 `ad_campaigns` 影子（`prepaid=true`，曝光不按千次扣钱包，只累计 `impressions/clicks` 用于竞价质量）；`keyword_rank` 直接激活订单并按名次直投。外部类 `active` 需要 `mark_ad_order_delivered`（自动投递成功或人工确认）；`ends_at` 从实际投放时间起算。到期维护 `expire_ad_orders(now)` 将过期 `active` 转 `completed` 并停用关联搜索影子；服务端定时结算循环每 5 分钟调用。驳回/退款写入 `refunded_at`，钱包退款走幂等流水 `adorder:{id}:refund`。

## 4. 幂等与账本

- 下单请求幂等：`UNIQUE(owner_tg_uid, request_key)`（`request_key <> ''`）；Bot 下单在开始向导时生成 UUID，提交订单与支付重复点击均幂等。
- 预付费扣款只在 `pay_ad_order` 发生：`wallet_transactions.tx_id = adorder:{order_id}:pay`，`tx_kind=ad_purchase`，`balance_kind=ad`，只扣营销余额（`wallets.ad_balance_cents`）。
- 退款：`tx_id = adorder:{order_id}:refund`，`tx_kind=ad_refund`；已驳回/已退款重复调用直接返回原订单，不重复入账。
- 金额一律整数分；普通广告的 `price_cents`、`duration_days`、`capacity`、`target_chat`、`revenue_share_bps` 均快照自 `ad_slots`，客户端不能改价；关键词排名由统一报价函数生成 `quoted_price_cents` 并固化 `quote_snapshot`（特征快照 + 价格来源），存储层只接受关键词排名的内部报价字段。
- 广告位有订单历史时不可删除（返回 409，请改为停用）；删除只允许无订单的广告位。
- 关键词排名名次占用：`kind=keyword_rank` 的 `pending_review/active` 订单按 `(normalize_keyword(keyword), rank_position)` 独占 1–10 名次；`pending_payment` 不占名次；`create_ad_order` 与 `pay_ad_order` 都校验占用并幂等。名次价格从 `ad_slots.rank_prices_cents`（10 档；空则回退 `price_cents`）快照，不硬编码公式；`quote_snapshot` 保存 `KeywordTrafficSnapshot`、`pricing_day` 与 `pricing_source`。
- 流量事实：`search_logs` 按 `search_task_id` 唯一写入首屏搜索（`query_norm` 由 `normalize_keyword` 统一规范化），`ad_events` 记录曝光/点击，同时保存产生曝光的已购 `keyword_norm` 与用户 `query_norm`（同一 `search_task_id + order_id + rank` 的曝光幂等）。报价使用 `pricing_week_window(now)`：北京时间当日之前完整 7 天，不包含当天；`related_impressions_*` = 曝光中 `query_norm <> keyword_norm` 的部分，不另设“组合词广告”类型或展示 surface 名称。
- 关键词排名投放规则：只有一套关键词广告候选池，所有有效 `keyword_rank` 订单统一参与匹配；按查询词与已购关键词的匹配关系排序（精确匹配 > 查询词包含已购关键词 > 更长匹配优先），同一匹配组内按购买名次升序紧凑输出，实现前序空缺自动递补。匹配方式只是算法排序结果，不参与产品功能命名，也不新增“组合词广告”分支；购买关键词自动参与智能推荐（具体召回/排序权重另定）。
- 创意：不另建创意模型，复用 `ad_orders.title/target_url/content`；`pending_payment/pending_review` 阶段订单所有者可调用 `update_ad_order_creative`（Bot 订单页「✏️ 编辑创意」）修改，不重复扣款。
- 关键词排名 `quote_expires_at = created_at + 24h` 用于报价锁定展示；过期后的自动处理规则仍未确认，当前不运行自动过期任务。

## 5. 频道/群组广告变现

- 分账基数：订单价格；比例：订单快照 `revenue_share_bps`（0–10000）；金额向下取整分：`price_cents * bps / 10000`。
- 受益人：按订单 `target_chat` 匹配 `group_settings`（`chat_id` 直接匹配，或 `chat_username` 忽略大小写匹配 `@username`）的 `owner_tg_uid`。
- 入账：统一收益引擎 `credit_earning`，`tx_kind=channel_revenue`，`tx_id=adrev:order:{order_id}`；同一订单只分账一次。
- 时点：`active` 或 `completed` 均可进入候选；退款只允许在 `active` 之前，因此不存在「已分账又退款」冲突。定时循环调用 `settle_ad_revenues_now`，后台「财务结算」也会触发一次。
- 不新建频道收益表；收益明细自然复用 `wallet_transactions`（`earning` 账户）和收益规则/对账。

## 6. 外部投放适配器

- `sousou-bot::ads_delivery::deliver_ad_message`：与主 Bot 共用 `bot_for_token` 与系统级 BOT Token；发送带「广告」标记的消息，`group_pinned_carousel` 发送后再置顶。
- 审核通过后后台 API 会尝试自动投递主 Bot Token（取 `config.bot_endpoints.first()`）；无 Token 或失败时订单不丢：留在 `dispatching` / 转 `delivery_issue`，后台可人工「确认投放（可填消息 ID）」「标记异常」「退款」。
- 自动投递需要主 Bot 已在目标群/频道且具备发言/置顶权限；权限缺失属于运营配置问题，不伪造成功。

## 7. Bot 与后台入口

- Bot 营销中心 6 个按钮均指向同一能力 `ads.center`，通过 `args=<kind>` 进入对应类型；无参数为总目录。
- 下单走统一 `InputKind::AdOrderDraft` + `app_settings.ad_order_draft:<uid>` 草稿；逐步收集标题、链接、关键词（按类型）、匹配方式、目标（外部且无默认）、文案（外部），最后「提交订单」调用 `create_ad_order`。
- 订单确认页（`render_ad_order_page`）：显示订单号、广告位/类型、价格与说明、当前营销余额；`pending_payment` 且余额充足显示 `立即支付`（`a:ads.center:pay:<id>`），余额不足显示 `立即充值`（`a:ads.center:recharge:<id>` → 存款方式页 → USDT/Okpay → 返回订单）。`pay_ad_order` 成功后页面显示待审核；余额不足不扣款，充值返回后可继续支付。
- 关键词排名入口：营销中心 `keyword_rank` → 关键词广告首页（`🔥 热门关键词` / `⏳ 7天内到期` / `/key 关键词`）；`/key 关键词` 显示命中分类、昨日/前日直接搜索、昨日/前日关联展现、近7日搜索次数、近7日搜索人数、1–10 名次价格与状态；`立即购买` 创建/复用 24h 锁价 `pending_payment` 订单并进入锁价确认页，再进入统一订单确认页；支付后订单页提供「✏️ 编辑创意」复用 `ad_orders` 字段补全/修改标题与投放链接；已售名次支持订阅/取消到期提醒（`ad_inventory_reminders`，到期任务由 `bot_jobs` 派发）。审核通过后的有效名次订单经统一关键词匹配在搜索首屏以 `ranked_ads` 展示，曝光写 `ad_events`（`query_norm` 与已购 `keyword_norm` 不同时计为 `related_impressions_*`，而不是另一个广告类型）；配置 `PUBLIC_BASE_URL` 时广告链接走统一 `/r/{token}`（写 `traffic_events` 点击并按令牌归因）后 302 到目标；MiniApp 广告/结果点击走 `POST /api/traffic/open`（initData 精确归因）。
- 后台「营销管理」：
  - 字典：`GET /api/admin/ad-options` 返回 6 类 kind 与 8 个订单状态（唯一来源，前端不写死枚举）；关键词排名广告位支持配置 10 档名次月价 `rank_prices_cents`；
  - **广告位**：`GET/POST /api/admin/ad-slots`、`DELETE /api/admin/ad-slots/{id}`；
  - **广告订单**：`GET /api/admin/ad-orders?status=&kind=&q=&owner=`（订单列表/审核/投放/退款同一列表，`#ads-review` 旧入口回落到待审核筛选）；
  - 订单动作：`POST /api/admin/ad-orders/{id}/review|deliver|issue|refund`；
  - 旧 `/api/ads`、`/api/admin/ads*` HTTP 入口与后台「广告定价 / 新建官方广告」已移除；`ad_campaigns` 只作为通用搜索竞价影子（及存量/种子行）由订单或内部维护逻辑读写，不再接受任何独立的新广告创建入口；`keyword_rank` 不生成影子。

## 8. 验收测试

- 单元：`sousou-core` `ads::tests`（目录 6 类、placement 映射、校验、分成取整）。
- 存储双后端：`crates/sousou-storage/tests/storage_contract/ads.rs`（目录 CRUD、待支付/支付幂等与余额感知、容量隔离、驳回/退款幂等、搜索影子不扣钱包、到期停投、外部异常/人工投放、频道分账幂等、账本对账、关键词流量快照/幂等日志/报价快照/固定名次直投）。
- HTTP：`crates/sousou-server/tests/server_contract/admin_console.rs::unified_ad_slots_and_order_lifecycle_http`、`keyword_rank_click_redirect_records_event_and_never_open_redirects`；搜索投放：`integration_search.rs::keyword_rank_active_order_is_delivered_on_exact_search_with_idempotent_events`。
- Bot 渲染/步骤：`crates/sousou-bot/src/features/ads/`（`actions.rs` 的 `slots_and_keyword_queries_return_data` / `order_create_collects_fields_and_preview_confirm_does_not_write` / `order_edit_collects_new_creative_and_saves_on_confirm` 等；原 `ads_center_*` 渲染单测已随动作驱动拆分移出）。
