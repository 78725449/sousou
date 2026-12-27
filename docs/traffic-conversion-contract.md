# 流量与转化链路契约（草案，2026-12-19）

> 状态：**硬契约已确认（§1–§9）；唯一实现已落地（2026-12-19：0045 + `traffic_tokens` / `traffic_events` + `ActorContext` + `TrafficLinkBuilder`）**。后续接入榜单/广告/增长/互推板块时以本文件为设计基线。
> 证据截图：`../scripts/runtime/2026-12-19-keyword-traffic/hutui-start-conversion.png`（用户提供的互推跳转后机器人页面）。
> 原则：转化必须由真实可观测事件推导；不把点击当加入、不把加入当留存、不对无法观测的行为虚报归因。
> **2026-12-22 修订**：自然搜索结果改为星索式直链（来源名 → 频道/群组 t.me 链接；清洗截断后的标题 → 采集到的内容 t.me 链接），不经 `/r/{token}` 中转、不写自然结果点击事件；“任何渲染外链都有 token”的表述对自然结果不适用（明确 untracked 豁免）。广告点击仍走 `/r/{token}`；Inline 的 `chosen_inline_result` token 保留。
> **2026-12-23 RI-08 修订**：事件语义与漏斗口径拆分——`inline_chosen`、`miniapp_like`、`ad_click` 独立命名；深链点击/到达由 `bot_start` + `surface=deep_link` 观测；自然结果只统计 `surface=search_results` 的 `served/impression` 且 Bot 原帖直链点击不可观测（`click_observable=false`）；MiniApp 客户端在直开前上报独立 `miniapp_result_open`（`surface=miniapp_result`，不中转、不写 `click`、不进入自然结果 `click_rate`）；`doc.clicks / doc.impressions` 仅是内部学习信号，不作为全站 CTR。

## 1. 互推消息实测链路（截图观察）

用户点击互推消息后跳转到机器人，Telegram 实际发送 `/start`，截图中机器人呈现：

1. 顶部引用/来源上下文：`嫩妹研究所 /start`；
2. `🤝 为你推荐` + 目标卡片：
   - 名称：`南京茶屿 | 大圈洋酒`
   - 类型/人数/分类：`📢 频道 · 3.2 K 人 · 成人内容 / 同城约会`
   - 社会证明：`🔥 已有 601 人从这里进入`
3. 引导文案：`👇 点击标题或下方按钮一键进入`
4. 辅助入口区：`🔥 热搜：荣梓杉 颜很高的小少妇被大姐叫来玩3p 精神小妹 复仇者联盟5 黑珍珠 秀禾 齐刘海 黄果`（内容由热搜/推荐数据生成）；
5. 主入口按钮：`👉 进入「南京茶屿 | 大圈洋酒」`；
6. 常驻底部菜单：`🔥 热搜 / 🧭 发现 / 🏠 首页`。

### 1.1 用户给出的深链格式

```text
https://t.me/jiso?start=hutui_-1003102806751_-1001293117323_e3f6aabf
https://t.me/jiso?start=hutui_-1003102806751_-1003738172011_fbb662d6
```

Telegram 标准机制可以确定：`t.me/<bot>?start=<payload>` 会打开机器人私聊，并向机器人投递 `/start <payload>`；payload 可含 `A-Za-z0-9_-`，最长约 64 字节。

从格式可合理辨认：

- `hutui`：互推/推广入口标识；
- 两个 `-100...`：两个 Telegram 超级群/频道 ID（推测分别为来源与目标，未拿到 `@jiso` 源码，不把顺序当已验证事实）；
- 末尾 8 位十六进制：本轮投放/点击/校验 token。

能实现的效果：机器人收到 `/start` 时同时获得**真实 Telegram 用户 ID**与 payload，因此可把「谁从哪个互推位点击进来」绑定到用户；随后展示目标卡片、引导进入目标频道/群组，并在有管理员能力或验证机制时继续确认是否真正加入。

## 2. 参考项目里已有的转化辅助机制

### 2.1 itboy：入群验证 + 深链挑战

- 新成员入群时限制发言，创建 `join_challenges`，发送群内消息并附 URL 按钮：
  `https://t.me/<bot>?start=join_<challenge_id>`。
- 用户点击后进入机器人私聊，机器人处理 `/start join_<challenge>`，校验挑战属于该用户，完成私聊验证后通过 `getChatMember` 核验机器人/用户成员状态，再解除限制；同时处理 `new_chat_members`、`chat_member`、`my_chat_member` 更新。
- 价值：把「入群」和「验证完成」都绑定到精确 `tg_user_id`，是比单纯点击强得多的**已验证入群转化**；对公开频道无法强制限制阅读，但可作为自愿验证/来源归因通道。

### 2.2 tg-directory-bot：专属邀请链接 + chat_member 精确归因

- 为成员生成专属邀请链接并保存 `group_invite_links`；
- 监听 `chat_member` 更新，读取 `ChatMemberUpdated.invite_link`，与数据库中的邀请链接匹配；
- `record_invite_join` 记录首次入群（去重）、记录退出 `record_invite_leave`、统计链接邀请数/剩余数，退出时可扣回邀请积分。
- 价值：在机器人是群/频道管理员时，可做**邀请链接级精确归因 + 留存/退出回收**；不依赖用户主动发 `/start`。

### 2.3 telegram-subscription-saas：一次性邀请 + 入群审批

- 使用 `create_chat_invite_link(member_limit=1, expire_date=...)` 生成一次性邀请链接；
- 使用 `approve_chat_join_request` 处理入群申请。
- 价值：适合需要付费/审核后进入的私有频道/群组，可把支付、申请、批准、入群串成闭环；公开频道/群组需要评估是否启用审批式入口。

### 2.4 本项目已有基础

- `sousou` 已处理 `/start` 深链：`q_` 搜索 token、`a_` 邀请人 ID（`parse_start_referral`）、`join_` 可作为同一解析入口扩展；
- `search_logs`/`ad_events` 已有 `search_task_id`、`query_norm`、`tg_user_id` 等事实字段；
- 已有 `getChatMember`/群管理权限检查、`group_settings.bot_is_admin` 等基础设施，但目前没有完整的「搜索→点击→加入/验证→留存」归因链。

## 3. Telegram 可观测性边界（设计必须遵守）

| 阶段 | 可观测方式 | 是否能拿到用户 ID | 必要条件 / 局限 |
| --- | --- | --- | --- |
| 搜索意图 | `search_logs` + `search_task_id` | 是（Bot/MiniApp） | 首屏只记一次，翻页/筛选不重复计 |
| 展现（自然结果/广告） | 搜索响应组装时写事件 | 是（Bot/MiniApp 上下文） | 同一任务曝光按幂等键去重 |
| 点击结果/广告 | 自有跳转 `/r/...` 或 MiniApp `open_result` | 跳转可绑定发起用户；原生 Bot 外链拿不到 | 原生外链不经我们跳转则不可观测；跳转 token 被转发时只能按 token 归因，不是强证明 |
| 打开机器人 / 验证 | `t.me/<bot>?start=<token>` → `/start <token>` | **是，精确** | payload ≤64 字节；适合作为可观测桥接点 |
| 入群申请 | `chat_join_request` 更新 + `approveChatJoinRequest` | 是 | 需要审批式邀请链接/入口，且机器人有权限 |
| 已加入群/频道 | `chat_member` 更新、`getChatMember`、专属邀请链接 `invite_link` | 是 | 机器人须是目标群/频道管理员并订阅对应 update；公开频道直接订阅无法被普通 Bot 强制验证 |
| 入群验证完成 | `join_<challenge>` 深链 + 验证后 `getChatMember` 核验 | 是 | 群内可限制发言形成强门槛；公开频道只能自愿验证 |
| 内容浏览 | MiniApp/自有页面可精确记录；外链仅记录跳转点击 | 自有页面是；外链只能到点击 | Telegram Bot API 不提供按用户的频道帖子阅读事件；频道 `views` 是聚合数，不能归因到某次搜索 |
| 留存/退出 | `chat_member` 变更 / 周期 `getChatMember` | 是 | 依赖管理员权限；需要去重与退出回收规则 |

**结论：**
- 搜索、Bot 内操作、深链 `/start`、管理员群/频道成员变化、验证完成、自有页面内容打开可以做到精确到 `tg_user_id`；
- 第三方公开频道/群组的直接加入、外部内容的实际阅读，在我们不是管理员且用户不走深链/验证时**无法精确判定**；只能用可观测的代理事件，且必须显式标注归因置信级别。

## 4. 建议的统一漏斗事件模型（后续实施）

### 4.1 一条主干、一个事件流

不新建多套统计表；**2026-12-19 已由 0045 落地**：`ad_events` / `search_task_events` 无效写入路径已收敛进统一 `traffic_events`，`search_logs` 保留搜索意图，`ad_orders` 保留交易：

```text
search_logs（搜索意图）
    ↓
traffic_events（append-only 漏斗事实）
  event_type: impression | click | inline_chosen | miniapp_like | miniapp_result_open | ad_click | served | bot_start | join_request | join | verify | leave | content_open
  search_task_id / traffic_token / order_id / campaign_id
  tg_user_id / source_bot / from_chat_id / to_chat_id / target_doc_id / invite_link_id
  query_norm / matched_keyword_norm / surface / meta / created_at
    ↓
按任务/渠道/来源/目标聚合 → 转化率、留存、收益归因
```

- 广告点击、自然结果点击、互推跳转都写同一事件流，只是 `order_id` / `event_type` / `surface` 不同；
- 不把广告点击直接叫“转化”；至少经过 `click → destination_start/join/verify` 才叫转化；
- 事件未观测到时写 null/unknown，不推断补齐。

### 4.1.1 事件语义与口径拆分（RI-08，2026-12-23 锁定）

- **`inline_chosen`**：Telegram `chosen_inline_result`，`surface=inline_query`，目标为 `doc`；仅表示用户在内联结果中选中并发送，不等同于普通结果点击。`/setinline` + `/setinlinefeedback` 未开启时不会产生该事件（`doc.clicks` 仍可能被旧内部学习路径使用，但不属于可观测漏斗）。
- **`miniapp_like`**：MiniApp 显式点赞，`surface=miniapp_like`，目标为 `doc`；只表示点赞偏好，不进入点击率分子。
- **`miniapp_result_open`**：MiniApp 普通结果在调用 `openTelegramLink()` 直开原帖前，由客户端用 `fetch(..., {keepalive:true})` 上报 `/api/search/result-open`；`surface=miniapp_result`，目标为 `doc`。身份取签名 `initData`，`search_task_id` 必须存在且归属当前用户，`doc_id` 必须存在；按 `用户+任务+文档` 幂等。仅表示客户端触发直开意图，**不代表 Telegram 到达、不中转、不写 `click`、不进入自然结果 `click_rate`，也不修改 `doc.clicks` 学习信号**；上报失败静默且不阻塞直开。
- **`ad_click`**：`TrafficPurpose::AdClick` 令牌经 `/r/{token}` 跳转或 MiniApp `/api/traffic/open` 打开；广告曝光取带 `order_id` / `campaign_id` 的 `impression`（`surface=search`），广告点击率只在“广告曝光 → 广告点击”这一口径内计算，不混入自然结果漏斗。
- **深链点击 / 到达**：`/start <token>` 是 Telegram 唯一可观测的深链进入证据，写入 `bot_start` + `surface=deep_link`（附 token / placement）；管理端 `deep_link_click` 汇总该语义，不伪造独立浏览器点击。日报按钮仍额外写 `digest_click_event` 的精确 `click`（`surface=daily_digest`）以区分日报内容点击。
- **自然搜索结果**：`surface=search_results` 的 `served` / `impression` 单独成漏斗；Bot 结果卡是星索式直链，原帖打开由 Telegram 客户端直接完成，服务端不可观测；MiniApp 直开后是否到达 Telegram 同样不可观测，但客户端可在直开前上报 `miniapp_result_open`（独立 `surface=miniapp_result`、`target=doc`、携带 `search_task_id`）。因此自然结果 `click_observable=false`、`click_rate=null`，`miniapp_result_open` 单独聚合、不并入点击率或广告口径。
- **其它泛化 `click`**：`search_callback`（翻页/筛选）、`redirect`（非广告跳转）、`miniapp_open` / `miniapp_webapp_button`、`token_callback` 等各自保留 `surface` 与原始计数，不跨面合并成统一 CTR。
- **内部学习信号**：`record_click` 更新的 `doc.clicks / doc.impressions` 仍服务于现有搜索/质量学习（Inline 选中与 MiniApp 点赞都可能更新 `doc.clicks`），属于混合学习信号；本项不改评分公式，也不把它当作干净的全站 CTR。可观测分析统一使用 `traffic_events` 的 `summarize_traffic_funnel` 结果。

### 4.2 深链 token 设计

- 对外深链统一用短、随机、可过期的 opaque token：`https://t.me/<bot>?start=<token>`；
- 数据库 `traffic_tokens` 统一保存 `token / purpose / creator_tg_uid / bot_username / entry_kind / search_task_id / order_id / campaign_id / source_chat_id / target_kind / target_ref / target_url / meta / expires_at / single_use` 映射（见 §10.2）；
- Bot `/start <token>` 时解析并记录 `bot_start`，避免把来源/目标 ID 直接裸露并拼进 64 字节 payload；
- `hutui_...` 是观察到的外部参考产品深链样式，仅作 Telegram 深链实例；我方协议统一使用 DB opaque token，不实现自包含 payload 兼容，也不信任用户输入形成的跳转目标。

### 4.3 分阶段转化口径

1. **曝光**：搜索结果或广告出现在返回页；
2. **点击**：结果/广告/互推按钮被触发（记录 `traffic_token` 与来源任务）；
3. **到达**：Bot `/start <token>` 或 MiniApp 事件；互推卡片曝光与 CTA 点击分别记录；
4. **进入**：`chat_join_request` / `chat_member join` / 验证后的 `getChatMember` 确认；仅 `bot_start` 不计入已加入；
5. **验证/激活**：完成 `join_<challenge>` 验证、解除群限制、或完成指定动作；
6. **留存/收益**：24h/7d 后仍在群/频道，或发生搜索/购买/广告点击等回收事件。

每个阶段记录归因级别：`exact`（专属链接/挑战/已验证 initData 闭环）、`direct`（本 Bot 内直接操作）、`token_bound`（令牌绑定、可能被转发，需标注不确定性）、`window`（仅时间窗口关联）、`unknown`。不能把 `token_bound/window/unknown` 混入精确转化率。

## 5. 接入我们项目板块的位置（后续设计）

- **Bot 互推/增长页**：复用截图卡片结构（来源上下文、推荐目标、类型/人数/分类、社会证明“N 人从这里进入”、CTA、热搜兜底、底部菜单）；数据从统一流量事件聚合，不单独维护一份计数；
- **榜单/内容索引**：目标卡片的类型/人数/分类直接取 `tg_peers` / 内容索引；点击走统一 `traffic_token`；
- **广告（关键词排名/其他广告）**：曝光/点击继续走同一事件流；关键词排名只保留一套关键词广告候选池与匹配/排序算法，不新增“组合词广告”类型或命名分支；
- **后台运维管理**：后续只在现有报表加转化漏斗视图，不新建第二套订单/统计模型；
- **Bot 群管/频道管理**：使用现有 `group_settings` / 管理员能力保存 `bot_is_admin`、邀请链接/审批配置，不另建平行权限表；
- **验证入口**：统一 `/start <verify_token>`（purpose=`group_verify`，单次使用）或同一 `traffic_tokens` 的 callback challenge，复用 `getChatMember`、`chat_member`、`chat_join_request` 能力。

## 6. 待确认

- 目标群/频道是否都要求我们的 Bot 成为管理员；若不是，未管理目标只能做到“点击/到达”级别，无法证明加入。
- 是否启用审批式邀请链接（join request）来换取精确加入事件。
- `@jiso` 的 `hutui` payload 字段顺序/业务归属未取得源码，本文只将其作为 Telegram 深链模式实例，不把字段猜测当实现契约。
- **已决（2026-12-19）**：`ad_events` 泛化为 `traffic_events`，`search_task_events` 写入路径并入；不保留 `ad_events` + `conversion_events` 并行实现（详见 §10）。

## 7. 分阶段达成条件、转化时序与用户触点（2026-12-19 细化）

原则：每一级都必须同时定义「事实达成条件、观测来源、归因级别、用户触点、摩擦成本、开启开关、排除条件」。不能在代码里把点击、进入机器人、加入、浏览混成一个转化数。

### 7.1 统一流量 token 状态机

一个用户旅程用同一枚 `traffic_token`（由搜索结果、广告、互推、群内功能按钮或验证挑战签发）贯穿：

```text
issued（签发）
  → impression（产生展示）
  → clicked（发生可观测点击）
  → bot_started（通过 t.me bot?start=<token> 进入机器人）
  → join_requested（进入入群审批）
  → joined（成为目标群/频道成员）
  → verified（可选：完成验证挑战且成员状态复核通过）
  → retained_24h / retained_7d（仍为目标成员）
  → disqualified（取消资格：本人/机器人/既有成员/验证前退出等）
```

约束：
- 允许跳级，但必须有事件来源：例如用户直接点原生链接后通过验证深链进入，可只有 `bot_started → joined/verified`，不能伪造 `clicked`；
- `joined` 必须由管理员 Bot 的 `chat_member`、`chat_join_request` 或验证后 `getChatMember` 证明；仅有 `bot_started` 或点击不能算加入；
- `verified` 是可选加强项，只有群/频道管理员主动开启验证时产生；
- 已有成员（加入前已是成员）不计新增转化，记为 `already_member`，不进入转化率分子；
- 事件 append-only；当前状态由事件流派生，不另建平行状态表（如后续需快查可做投影/缓存）。

### 7.2 每级达成条件与用户触点

| 级别 | 事实达成条件 | 观测来源 / 归因 | 用户可见的小功能触点 | 摩擦 | 开关与边界 |
| --- | --- | --- | --- | --- | --- |
| L1 展示 | 结果/广告/互推卡片被返回给用户 | 搜索响应组装写 `impression`；同任务去重 | 搜索结果卡片、目标卡片、相关推荐、互推落地卡 | 无 | 不等于用户真正看见，不能叫点击 |
| L2 点击/打开 | 用户触发我们的链接、MiniApp 入口或 callback | `/r/{token}` 跳转记录；MiniApp `open_result`；callback 记录；原生 Bot 外链不可观测 | 结果标题/“打开/进入”按钮；MiniApp 点击；互推 CTA | 低（一次点击） | 跳转 token 可能被转发，按 token 归因，不冒充强身份；不把点击算加入 |
| L3 到达机器人 | Telegram 投递 `/start <token>` | `handlers` 解析 `/start` payload；精确 `tg_user_id` + `traffic_token` | 互推推荐承接卡（来源上下文/目标卡/人数/分类/社会证明/CTA/热搜兜底） | 低（一次跳转） | 必须由 token 解析来源目标；这是从群外进入我们可观测域的最关键桥 |
| L4 入群申请 | 收到 `chat_join_request`（若启用审批式入口） | `chat_join_request` 更新，记录 user_id + invite_link/chat_id | 私有/权益频道的“申请加入”入口；群组审批式入群 | 中 | 需要管理员 Bot 与审批式邀请链接；公开频道未必可强制审批 |
| L5 已加入 | `chat_member` 新状态为 member/administrator/owner（从 left/banned 等进入），或 join request 批准后成员状态确认 | 管理员 Bot 的 `chat_member` 更新 / `getChatMember`；专属邀请链接 `invite_link` 精确归因 | 群内“搜一搜/热搜/关键词回复/内容导航”等已开启小功能；频道置顶/内容入口按钮 | 中 | 仅管理员权限稳定可得；非管理员只能靠 voluntary `/start` 验证；既有成员排除 |
| L6 已验证（可选） | 用户完成 `join_<challenge>` 验证且 `getChatMember` 确认当前在群/频道 | 挑战表 + callback/私聊答案 + `getChatMember` 复核 | 群欢迎语中的“点击验证”；验证码按钮/私聊挑战；验证后解锁发言/群内功能 | 高（可选激进） | 只能作为群/频道管理功能的选择性开启项；公开频道无法强制阅读前验证；文案先说明原因与收益 |
| L7 留存/后续行为 | 24h/7d 后仍为成员；或之后再次搜索、打开机器人、购买、触发群内功能 | `chat_member` 退出事件 + 周期 `getChatMember` 复查；`search_logs` / `traffic_events` 回流 | 关键词订阅/提醒（候选）、群内热搜/搜索、Bot 发现/推荐、频道内容入口 | 低 | 退出即扣留存；不可观测行为留 unknown；不把时间窗口猜测混入精确留存 |

### 7.3 用户愿意开启的小功能（获取流量的自然触点）

优先通过“用户/群主自己开启的功能”获得可观测事件，而不是强行增加验证：

1. **搜索结果追踪跳转**：用户点结果即走 `/r/{token}`，无感一次跳转；MiniApp 直接 `open_result`。
2. **群内搜索 / 群内热搜 / 关键词回复**：群主按需开启；群成员发关键词或点热搜按钮自然产生搜索与点击事件，同时提升群内搜索使用。
3. **互推承接卡**：群主/频道主选择互推后，点击进入 Bot 落地页，展示来源与目标信息，再 CTA 进入；所有步骤有 token。
4. **频道/内容入口按钮**：在频道内容或 Bot 内容卡中提供“搜同款/更多内容/进入机器人”按钮，用户主动点击才进入可观测域。
5. **入群欢迎 + 可选验证**：群主可选择开启；验证文案明确说明“验证后即可发言/解锁搜索”，用可见权益降低抗拒。
6. **关键词订阅/更新提醒（候选）**：用户主动订阅后产生明确的订阅事件与复访沟通渠道，不强塞给所有人。
7. **发现/推荐位素材**：复用 Bot 已有发现页/热搜/相关结果，按钮链接带 `traffic_token`，不改变页面视觉结构。

### 7.4 摩擦分层与开关策略

- **基础层（默认不打扰）**：跳转追踪 + MiniApp 点击 + 互推落地卡；不增加任何额外动作，拿到展示/点击/到达。
- **运营层（管理员启用）**：群内搜索、热搜按钮、频道内容入口、欢迎语；拿到群内搜索与内容入口交互。
- **加强层（按群/频道显式开启）**：入群审批、专属邀请链接、`chat_member` 管理员观测；拿到加入/退出/留存。
- **激进层（默认关闭，只在确有需要的群/频道开启）**：验证前限制发言、强验证挑战、审批式入口；拿到高置信 `verified`，但接受转化率下降，且必须明示用户原因与解锁收益。
- 任何“强制验证/限制阅读”都不能做成平台全局默认；按群/频道配置，后台统计需标注该群是否开启了哪一层。

### 7.5 归因与防作弊规则

- 精确归因：专属邀请链接 / `traffic_token` / 验证挑战 / 用户 ID 精确匹配；
- 直接归因：同一 Bot 内由点击 token 直接触发 `/start` 或 callback；
- 窗口归因：无 token 时仅能按时间窗口关联，单独统计 `window`，不并入精确转化；
- 明确未知：无管理员权限、无 token、只看到聚合成员数；保持 `unknown`，不猜用户；
- 同一用户同一目标只计首次有效加入；忽略 Bot 自身、管理员账号、既有成员、短时间刷入刷出；
- token 短随机、可过期、可单次使用（入群邀请类）；对外不裸露可伪造的来源/目标 ID。

## 8. 多入口统一主干（2026-12-19 补充）

目标不是只研究互推，而是覆盖所有流量入口的完整链路：**一条事件主干 + 一个 token 系统 + 多个入口适配器**。不为每条路径各建一套表、状态机或报表。

### 8.1 统一维度

每条搜索/流量事实至少带：

- `entry_kind`：统一取 §10.2 的 `EntryKind`：`bot_private` / `own_search_group` / `miniapp` / `inline_query` / `deep_link` / `interpush` / `content_entry` / `group_module` / `menu`（后续扩展同一枚举，不新增平行表）；
- 第三方搜索群通过协议号监听的流量只作为**关键词来源采集**，不进入转化漏斗、不写入 `traffic_events` 的转化链路；搜索群转化只指我们自有、包含我们 Bot 的搜索群，用户在群内用我们的 Bot 搜索；
- `search_task_id`、`traffic_token`（存在时）；
- `tg_user_id`（观测到才写，不制造匿名合并）；
- `bot_username`、`source_group_id`、`source_chat_type`、`query_norm`；
- 目标维度：`target_chat_id`、`target_doc_id`、`campaign_id`、`order_id`（按事件类型可空）；
- `event_type` 与 `attribution_level`。

### 8.2 三条主要入口路径（均为我们自有可控入口）

| 入口路径 | 可观测的搜索 | 可观测的点击 | 可观测的目标加入/验证 | 适配器原则 |
| --- | --- | --- | --- | --- |
| 我们 Bot 内关键词搜索（私聊/群内） | 能：`search_logs`，带 `tg_user_id`、`source_group_id`、`bot_username`、`search_task_id` | 结果链接走统一 `/r/{token}` 或 MiniApp `open_result`；原生 Bot 外链点击不可观测 | 仅当目标群/频道由管理员 Bot 观测或验证深链回来 | 搜索由 Bot 现有 handler 写统一 search 事实；结果渲染统一签发 traffic token |
| 自有搜索群内关键词搜索（将来建立、包含我们 Bot） | 能：群内用户向我们的 Bot 发送关键词，写 `search_logs`，带 `tg_user_id`、`source_group_id`、`bot_username`、`search_task_id`，`entry_kind=search_group_bot_search` | 结果由我们的 Bot 返回，链接统一走 `/r/{token}` 或 callback，可精确追踪点击 | 目标加入由管理员 Bot/验证挑战确认；若目标不在我们管理范围，只能到 click/到达 | 与 Bot 内搜索共用同一搜索/事件/渲染实现，不新增第二套搜索或统计链路；协议号监听第三方搜索群只取关键词，不进入本路径 |
| 群内接收互推 | 互推点击承接后 `/start <token>` 进入 Bot，精确拿到用户与 token | 互推按钮由我们发送/封装时通过 `t.me/<bot>?start=<token>` 或 `/r/{token}` 可观测 | 落地页 CTA 进入目标；目标加入按管理员权限/验证挑战判定 | 发送互推时签 token（source/target/campaign）；Bot `/start` 解析 token，展示统一承接卡，后续事件串同一状态机 |

### 8.3 统一事件与状态推导

所有入口最终写入同一漏斗事实（已由 0045 落为 `traffic_events`）：

```text
search_observed / issued
  → impression
  → clicked（可选；原生直链可以缺失）
  → bot_started
  → join_requested
  → joined
  → verified（可选）
  → retained_24h / retained_7d
  → disqualified（既有成员/自身/Bot/退出等）
```

自有搜索群内搜索由我们的 Bot 返回结果并带 token，可沿同一状态机继续；若目标加入无法由管理员 Bot 或验证挑战观测，链路停在最后一个可观测阶段并标 `unknown`，不能把不可观测的点击/加入补成成功事件。第三方搜索群协议号监听仅用于关键词采集，不进入此状态机。

### 8.4 跨路径归因规则

1. 有 `traffic_token`/专属邀请链接/验证挑战：精确归因到来源、目标、任务；
2. 同一 `tg_user_id` 在本系统内后续发生搜索/加入/购买：按业务规则关联（建议精确 token 优先，其次同用户直接事件，最后才时间窗口）；
3. 无 `tg_user_id` 或无 token 的监听流量：只做聚合观察，不做用户级转化；
4. 同名/昵称模糊匹配不作为成交或转化依据；需要时仅作为人工排查线索并标 `unknown`。

## 9. 对外功能身份与追溯硬契约（2026-12-19 确认）

**每个对外功能都必须获取用户身份 ID，并携带链路追踪 ID；这是功能验收条件，不是可选项。**

### 9.1 两个 ID 缺一不可

1. **用户身份 ID**：`tg_user_id`（Telegram 更新中的 `from.id`、`callback_query.from.id`、已验证 MiniApp `initData`、`/start` 消息的 `from.id`）。
2. **链路追踪 ID**：`traffic_token` / `search_task_id` / `campaign_id` / `order_id` 中至少一个，用于把入口、来源、目标与后续转化关联起来。

每条事件同时写入：`tg_user_id`、`identity_source`、`traffic_token`、`entry_kind`、来源 Bot/群、目标、时间和 `attribution_level`。禁止只记按钮/页面点击而不记用户 ID，也禁止只记用户 ID 而丢失来自哪条链路。

### 9.2 允许的对外入口模式

- Bot 私聊/群内收到消息：记录 `message.from.id`、`message.chat.id`、关键词/命令；
- Bot 内联按钮：使用 **callback 按钮**（Telegram 投递 `callback_query.from.id`），或使用带 token 的深链；
- 深链进入 Bot：`https://t.me/<bot>?start=<token>` → `/start <token>`，同时拿到用户 ID 与 token；
- MiniApp：验证 Telegram `initData` 后使用其中用户 ID，并携当前任务/功能 token；
- 搜索结果/广告/互推外链：统一走 `/r/{token}` 或 MiniApp `open_result`，token 在签发时绑定用户与任务上下文（若 token 被转发，按 token 归因并标记不确定性）；
- 群/频道加入与验证：管理员 Bot 的 `chat_member` / `chat_join_request` / `getChatMember` 或 `start=join_<challenge>` 挑战，必须带用户 ID 与来源 token/邀请链接。

### 9.3 禁止与边界

- 不新增无法获取身份与链路的裸外链/URL 按钮作为关键功能入口；若因外部目标必须直达且 Telegram 不回调，则在事件中写 `identity_unknown` / `attribution_level=unknown`，不得猜测；
- 不以用户名、昵称、头像或模糊匹配代替用户 ID；
- 第三方 Bot 的按钮/群消息不属于我们的更新域，不能伪造为其用户事件；
- 匿名管理员/频道身份只记录 Telegram 给出的身份，不强行还原个人用户 ID；
- 每个新功能开发前先确认：入口从哪个 Telegram update/initData/深链取 ID、token 如何签发、事件写到哪里；未满足不得上线。

## 10. 唯一实现审查与同步改造方案（2026-12-19）

> 本节是 §1–§9 的代码落地审查。取舍标准是**唯一实现优先**：不为旧入口保留第二套解析、跳转或统计实现；兼容只用于历史数据回填和 Telegram 外部协议边界，不长期保留。目标态是：**一个身份入口 + 一个 token 系统 + 一条事件主干 + 一个链接构建器 + 多个入口适配器**。
>
> **落地状态（2026-12-19）**：A–D 批次已实施：`crates/sousou-core/src/traffic.rs`、`migrations/0045_traffic_unified.sql`、PG/memory 存储、`RenderFrame`/`TrafficLinkBuilder`、Bot 统一 `/start` 与搜索/广告/邀请/验证、MiniApp `/api/traffic/open` 与 `/api/webapp/invite-link`、`chat_member`/`chat_join_request`/`my_chat_member` 事件、群验证 token、`/r/{token}`；旧 `ad_events`/`search_task_events` 写入、`/r/ad/{id}`、`/api/search/task-event` 与 `cap|` 已移除；`q_`/`a_` 仅保留 `/start` 只读迁移兜底。后续仅剩后台漏斗报表、邀请链接自动创建 UI、`search_logs` 物化视图化。

### 10.1 审查结论：可复用基座与必须收敛的旧实现

#### 可直接放大的基座

| 基座 | 位置 | 统一架构中的职责 |
| --- | --- | --- |
| `PageView` / `ButtonSpec` / `into_telegram()` | `crates/sousou-bot/src/page_view.rs` | 唯一页面契约；Telegram / MiniApp / 后台编排共用；保持纯展示，不在此处取身份 |
| `BotRuntimeContext` | `crates/sousou-bot/src/context.rs` | Bot 运行环境（`bot_id`、`endpoint`、`public_base_url`、`brand` 等）；承载 `RenderFrame` |
| `WebAppSession` / `verify_init_data` | `crates/sousou-admin/src/webapp_auth.rs`、`lib.rs` | MiniApp 已验证身份来源；升级为 `ActorContext` 构造器 |
| `SearchTask` / `search_tasks` / `search_logs` | `models.rs`、`0031_task_queue_and_group_jobs.sql`、`0044_keyword_traffic.sql` | 搜索任务台账与搜索意图事实；作为搜索任务的唯一上下文 |
| `ad_orders` / `ad_slots` / `quote_keyword_rank` | `core/ads.rs`、`core/keyword_rank.rs` | 广告交易、库存与报价；事件只关联订单/活动，不另建广告点击清单 |
| `group_settings` / `bot_is_admin` / `group_modules` | `storage`、`sousou-bot/src/group_modules.rs` | 群/频道权限与开关；不新建平行权限表 |
| 第三方搜索采集适配器 | `crates/sousou-crawler/src` | 仅产出候选进入主流水线；不进入 `traffic_events` |
| 统一收益引擎 / 子 Bot 受益人 | `core/earning.rs`、`sub_bot.rs` | 只消费订单与归因事实，不重复记录行为事件 |

#### 必须替换/收敛的现状

1. **身份入口分散且不完整**：`handlers/mod.rs`、`callbacks.rs` 各自从 `msg.from` / `q.from` 取用户；`ad_click_redirect`（`crates/sousou-admin/src/lib.rs`）写点击时 `tg_user_id: None`；`webapp_session` 仅返回 `uid + bot_username`；`inline_query`、`chosen_inline_result` 仍是独立入口，没有统一 `ActorContext`。
2. **token 多套并存**：`view_support.rs::query_token` 是关键词确定性哈希，跨用户复用、无归属、无过期；深链存在 `q_`、`a_`、`join_`、`cap|` 多种前缀；广告使用专用 `ad_click_url` + `/r/ad/{order_id}`；`feed.js` 在客户端直接拼 `start=a_${user.id}`。这些都需要收敛为 `traffic_tokens`。
3. **外链/跳转仍在渲染处裸拼**：`result_views/search.rs::render_search_page` 自然结果直接 `<a href=d.url>`、`top_ad` 直接 `ad.target_url`、`render_peer_preview_card` 直接 `https://t.me/{u}`；`result_views/` 多处 `ButtonSpec::url`、`start=q_...`、`me_url`；`menu.rs` 的 `url` / `webapp` / `add_to_group` 节点直接生成 URL；`group_modules.rs` 欢迎按钮直接 `InlineKeyboardButton::url`；`feed.js::openResultLink` 先写 `task-event` 再 `openLink(raw)`；`admin.js` 预览直接 `window.open`。没有统一的链接策略，就无法保证“每个对外入口都带身份与追踪”。
4. **事件流分叉**：当前并行存在 `search_logs`、`ad_events`（仅广告曝光/点击）、`search_task_events`（回调/打开结果）、`record_click` / `record_impressions`（排序信号）。`ad_events` 缺少 `traffic_token`、`identity_source`、`entry_kind`、`attribution_level`；`/api/search/task-event` 接收客户端提交的 `kind/target`；`webapp_like_result` 仅写 `record_click`。这使漏斗、广告点击、任务交互无法共用一条主干。
5. **群/频道加入与验证链路缺失**：Bot dispatcher 只绑定 `my_chat_member`（维护 Bot 是否管理员），未绑定 `chat_member` / `chat_join_request`；`group_modules.rs` 的验证按钮 `cap|chat|user` 不是 token、未写 `verified` 事件；欢迎按钮是裸 URL；没有邀请链接归因/Join Request 处理；`my_chat_member` 只记录了加群结果，未把 `from.id` 记入链路事件。
6. **搜索入口分类重复**：`search_tasks.source_kind` 仅允许 `bot_private|bot_group|miniapp`（DB CHECK），`SearchRequest` 中 `tg_user_id/source_group_id/bot_username/search_task_id` 与事件字段重复；`SearchResponse` 的 `top_ad`/`button_sponsor`/`ranked_ads` 对渲染层的身份字段不统一，导致只有 `keyword_rank` 走了跳转、其他广告仍是裸链。
7. **第三方监听已正确隔离，但容易混淆**：`mtproto_pool/mod.rs::run_listener_stream` 仅从外部搜索群提取文本关键词，调用 `enqueue_keyword_task_storage(..., "group_listen", ...)`；`source_adapters/` 的 `search_group` 是采集渠道配置。这条链路必须继续只写采集任务，不写 `traffic_events`、不计用户转化；文档和 UI 应称“第三方采集渠道”，把“搜索群”专指含我们 Bot 的自有搜索群。

### 10.2 目标架构：四件套 + 一个 RenderFrame

#### 1) `ActorContext`（谁）

在 `crates/sousou-core/src/traffic.rs` 定义为 Telegram 无关的核心结构：

```rust
pub struct ActorContext {
    pub tg_user_id: Option<i64>,       // 真实 Telegram 用户 ID；拿不到时 None + identity_source=Unknown
    pub identity_source: IdentitySource,
    pub bot_id: i64,
    pub bot_username: String,
    pub chat_id: Option<i64>,          // 当前消息/回调/群上下文
    pub chat_type: ChatType,           // private | group | supergroup | channel | unknown
    pub entry_kind: EntryKind,         // 见本节的统一入口枚举
    pub display_name: String,          // 仅展示，绝不作为归因依据
}
```

- 所有适配器在边界构造一次，向下传 `&ActorContext`，禁止在渲染器、能力函数里再次读 `msg.from` / `q.from`。
- **发起者与操作者分开**：`SearchTask.tg_user_id` 记录发起搜索的人；群内搜索结果被其他成员点击时，`traffic_events.tg_user_id` 记录点击者（callback 的真实 `from.id`），两者通过 `search_task_id` 关联，不把点击者误记为发起者。
- 构造位置：
  - Bot 消息：`message.from.id`、`chat.id`、`chat_type`、`bot_id/bot_username`，`entry_kind` 按私聊 / 自有搜索群 / 群模块区分；
  - Bot 回调：`callback_query.from.id`（真实点击者）+ `message.chat`；
  - Bot 深链：`/start` 的 `message.from.id` + 解析出的 `traffic_token`；
  - MiniApp：`verify_init_data` 验证后的 `user.id` + 签名所属 Bot；
  - 群/频道观测：`chat_member` / `chat_join_request` 的目标 `user.id` + `ChatMemberUpdated.from.id`（邀请/审批人）；匿名管理员只记录 Telegram 提供的身份，不强行还原；
  - 预览/测试：`ActorContext::preview()`（固定 uid 88888888）且 `RenderMode::Preview`，禁止写事件。
- 统一入口枚举（`EntryKind`）：`bot_private`、`own_search_group`（自有搜索群，含我们 Bot）、`miniapp`、`inline_query`、`deep_link`、`interpush`、`content_entry`、`group_module`、`menu`、`admin_preview`。`search_tasks.entry_kind` 是其中的搜索子集；不再并存 `source_kind` 另一套分类。

#### 2) `TrafficToken` / `TrafficRef`（从哪里来到哪里去）

只保留一张 `traffic_tokens` 表 + 一个 `TrafficRef` 结构，不再按功能分前缀、分表：

```text
traffic_tokens(
  token TEXT PRIMARY KEY,              -- 随机 opaque token（16-24 字节 URL-safe，≤64B）
  purpose TEXT NOT NULL,               -- search_intent | result_open | ad_click | interpush | group_join | group_verify | referral | menu_link
  creator_tg_uid BIGINT NOT NULL,      -- 签发时绑定的用户
  bot_id BIGINT NOT NULL DEFAULT 0,
  bot_username TEXT NOT NULL DEFAULT '',
  entry_kind TEXT NOT NULL DEFAULT '',
  search_task_id BIGINT,
  order_id BIGINT,
  campaign_id BIGINT,
  source_chat_id BIGINT,
  target_kind TEXT NOT NULL DEFAULT '',-- search_keyword | doc | ad_order | chat | mini_app | external_url | challenge
  target_ref TEXT NOT NULL DEFAULT '', -- doc_id / order_id / chat_id / keyword 等
  target_url TEXT NOT NULL DEFAULT '', -- 仅服务端保存并校验的最终跳转地址
  meta JSONB NOT NULL DEFAULT '{}',
  expires_at TIMESTAMPTZ,
  single_use BOOLEAN NOT NULL DEFAULT FALSE,
  used_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
)
```

`TrafficRef { traffic_token, search_task_id, order_id, campaign_id }` 是每个事件携带的追踪引用；按 §9.1 至少一个非空。

- **签发形态**：
  - 深链：`https://t.me/<bot>?start=<token>`（payload 只有 token，`purpose` 在数据库里，不裸露来源/目标 ID）；
  - HTTP 跳转：`https://<public_host>/r/<token>`（目标只能从 token 行读取并校验，禁止 client 传目标 URL，避免开放重定向）；
  - Bot 回调：Telegram 已提供真实 `q.from.id`，callback_data 使用短任务/动作引用（如 `s:<search_task_id>:...`、`a:<capability>:<args>`）；需要不透明上下文时用 `t:<token>`，同样从同一张表解析；
  - MiniApp：服务端接口返回 `open_token`，点击时由 MiniApp 调统一 `POST /api/traffic/open`（验证 initData）记录点击并返回目标，再 `openTelegramLink` / `openLink`；不让客户端信任裸 `raw URL` 或自报 `tg_user_id`。
- **生命周期与安全**：
  - `single_use` + `used_at` 原子消费（入群验证、一次性邀请）；普通结果/广告 token 可多次使用但有过期时间；
  - `group_verify` / `referral` 校验 `creator_tg_uid == actor.tg_user_id`；`result_open` / `ad_click` 可被转发，但转发后按 token 归因并标记不确定性；
  - `hutui_...` 是观察到的外部产品深链样式，不是我们的协议；我们不实现自包含 payload 兼容，统一用 DB opaque token。旧 `q_`、`a_`、`join_`、`cap|` 仅在迁移窗口内识别，不再签发，随后删除。
- **关键边界（不能在代码里糊弄）**：

| 点击形态 | 能否拿到真实点击者 | 事件归因级别 |
| --- | --- | --- |
| Bot 内联 callback 按钮 | 能：`callback_query.from.id` | `exact` / `direct` |
| MiniApp 内操作 → `/api/traffic/open` | 能：已验证 `initData` | `exact` |
| 深链 `/start <token>` | 能：`message.from.id` + token | `exact`（到达）/ `direct`（后续回调） |
| Bot URL 按钮 / 正文超链接 → `/r/<token>` | HTTP 层拿不到点击者；私聊中可视为令牌绑定，群聊/转发不可归属到个人 | 私聊 `token_bound`；群聊 `unknown`（只能记到任务/令牌维度，不能猜点击者） |
| Telegram 原生 `t.me/...` 裸外链 | 否 | `unknown`（禁止作为关键入口） |

这决定了：常规搜索结果/广告可用 `/r/<token>`（用户无感的一次跳转）；互推、入群、验证等高价值动作必须走 `/start <token>` 或 callback，由 Telegram 在更新里提供真实 `from.id`。

#### 3) `TrafficEvent`（发生了什么）

在 `crates/sousou-core/src/traffic.rs` 定义，持久化为唯一事件表 `traffic_events`：`ad_events` 经 0045 迁移/改名为 `traffic_events`，`search_task_events` 写入路径并入，**不新建 `conversion_events`**。

```text
traffic_events(
  id BIGSERIAL PRIMARY KEY,
  event_type TEXT NOT NULL,            -- impression | click | served | inline_chosen | miniapp_like | miniapp_result_open | ad_click | bot_start | join_request | joined | verified | left | content_open | not_interested
  occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  received_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  tg_user_id BIGINT,                   -- 观测到的真实用户；无则 NULL
  identity_source TEXT NOT NULL DEFAULT '',
  traffic_token TEXT,
  search_task_id BIGINT,
  order_id BIGINT,
  campaign_id BIGINT,
  entry_kind TEXT NOT NULL DEFAULT '',
  surface TEXT NOT NULL DEFAULT '',    -- search | miniapp | interpush | group_verify | redirect | ...
  bot_username TEXT NOT NULL DEFAULT '',
  source_chat_id BIGINT,
  source_group_id BIGINT,
  target_kind TEXT NOT NULL DEFAULT '',
  target_ref TEXT NOT NULL DEFAULT '',
  target_url TEXT NOT NULL DEFAULT '',
  placement TEXT NOT NULL DEFAULT '',
  rank_position SMALLINT,
  query_norm TEXT NOT NULL DEFAULT '',
  matched_keyword_norm TEXT NOT NULL DEFAULT '',
  attribution_level TEXT NOT NULL DEFAULT 'unknown', -- exact | direct | token_bound | window | unknown
  meta JSONB NOT NULL DEFAULT '{}',
  dedupe_key TEXT
)
```

- **职责边界**：
  - `search_tasks` = 任务状态/聚合/交互的运营台账；`search_logs` = 搜索意图事实（热搜、报价窗口）；`traffic_events` = 搜索之后的一切可观测漏斗事实（曝光/点击/到达/加入/验证/退出等）；`ad_orders` = 交易状态机。
  - `search_logs` 仍只由统一写入入口写（不让别的路径直接写）；后续如要彻底收敛，可把 `search_logs` 变成 `traffic_events`（`search_issued`）的派生视图，但本期不保留第二套并行事件实现。
  - 排序信号 `record_impressions` / `record_click` 也从这条事件流派生/同源写入，不再单独形成一套不可对齐的点击记录。
- **幂等**：事件表只追加；靠 `dedupe_key` 唯一索引 + `ON CONFLICT DO NOTHING` 处理 Telegram 重投、首屏聚合重跑、重复回调；保留 0044 的“同一 search_task + 同一广告曝光只计一次”约束；旧 `search_task_events` 无 actor 的历史数据回填为 `unknown`，不猜用户。
- **广告统一**：所有类型广告（关键词排名、品牌、顶部轮播、底部按钮、群置顶、频道广告）的曝光/点击都写同一事件表，用 `order_id` / `campaign_id` / `placement` / `rank_position` 区分；`keyword_rank` 不再有专属 `AdEvent` 结构和专属跳转路由。

#### 4) `TrafficLinkBuilder` + `RenderFrame`（怎么把入口做对）

在 `crates/sousou-bot/src/page_view.rs` 旁新增 `render_frame.rs`（或放在 core 中但依赖存储 trait 的构造器），所有渲染器统一接收：

```rust
pub struct RenderFrame<'a> {
    pub actor: &'a ActorContext,
    pub trace: TrafficRef,
    pub mode: RenderMode,              // Live | Preview
    pub links: &'a TrafficLinkBuilder, // 唯一 URL/token 出口
}
```

- `TrafficLinkBuilder` 唯一负责签发 token 与生成 URL：`search_deep_link(keyword, entry_kind)`、`result_redirect(doc_id, target_url, query_norm)`、`ad_redirect(order_id, target_url, placement, rank)`、`bot_landing(purpose, target)`、`mini_app_open(...)`、`verify_challenge(chat_id, uid)`、`invite_link(chat_id, ...)`。
- **所有渲染器的 `ButtonSpec::url` / `InlineKeyboardButton::url` / `<a href>` 必须来自 `links`**；`ButtonSpec::url` 的直接使用改为 `links.untracked(url, reason)`（仅支付跳转、后台页面等非流量入口，集中登记）或 builder 返回的 tracked link。`render_search_page` / `render_peer_preview_card` 的 HTML 链接用 `links` 生成；`menu.rs` 的 `url` / `webapp` 配置节点经 `menu_link` 包裹；`group_modules.rs` 的欢迎按钮同样处理。
- **`RenderMode::Preview`**：后台编排和测试预览返回同形页面但不写 token/事件，防止污染真实统计；`RenderMode::Live` 才落库。`PageView` 仍是纯数据，`into_telegram()` 不变。
- **唯一搜索回调**：`s:<qid>:...` 改用 `search_task_id`（不再依赖全局 `query_token` 映射；`handle_search` 通过 `get_search_task` 取关键词并校验任务），`/start` 的关键词搜索 deep link 用 `purpose=search_intent` 的 `traffic_token`；这样可删除 `put_query_token` 在用户搜索链路中的用途。
- **菜单/排序统一**：`menu.rs` 的 `add_to_group`/`add_to_channel` 不能带 token（Telegram 限制）；点击本身记为未知，但 Bot 收到 `my_chat_member` 时用 `upd.from.id` + `chat.id` 写 `bot_added` 事件，补上可观测的身份与上下文。

### 10.3 数据层收敛（`migrations/0045_traffic_unified.sql`）

1. `ADD COLUMN IF NOT EXISTS query_norm` 等幂等补列：若某环境已跑过旧版 `0044`，0045 必须自带补列（不改已发布的 0044）。
2. 创建 `traffic_tokens`（含索引：`purpose`、`search_task_id`、`expires_at` 部分索引）。
3. 创建 `traffic_events`；从现有 `ad_events` 回填（`event_type`、`order_id`、`campaign_id`、`slot_id`、`keyword_norm`、`query_norm`、`placement`、`rank_position`、`surface`、`tg_user_id`、`bot_username`、`source_group_id`、`search_task_id`、`created_at`），缺失 `identity_source` 标 `legacy`、`attribution_level='unknown'`；若 `search_task_events` 有历史数据，按 `meta.legacy_source='search_task_events'` 回填，不虚构 actor；然后停止旧写入路径并删除/归档旧表（过渡期最多保留只读视图，不作为写入源）。
4. `search_tasks` 增加 `traffic_token`，并把 `source_kind` 迁移为统一 `entry_kind`（回填 `bot_private` → 私聊、`bot_group` → 自有搜索群、`miniapp` → MiniApp；随后删除旧 CHECK/旧列，更新 `memory/` / `pg/` / `admin/js/` / `console/` 的查询与展示）。新增 `entry_kind` 值（如 `own_search_group`、`deep_link`、`interpush`、`inline_query`），采用 Rust 枚举单一来源。
5. 索引：`(event_type, created_at)`、`(search_task_id, event_type)`、`(order_id, event_type)`、`(tg_user_id, created_at)`、`(traffic_token)`、`(target_kind, target_ref)`、`(bot_username, created_at)`；`dedupe_key` 唯一部分索引。
6. `StorageRepository` 收敛：`record_ad_events` → `record_traffic_events`；新增 `create_traffic_tokens` / `get_traffic_token` / `consume_traffic_token`（原子）/ `list_traffic_events`；`record_search_task_event` 删除或仅作为 `record_traffic_events` 的同义内部调用，不再有独立表；`keyword_traffic_snapshot` 从 `traffic_events` 读取广告曝光/点击与关联展现；`record_click` / `record_impressions` 与事件流对齐或改为派生。
7. PG 与 memory 双端同契约测试；跑真实 PG 的 `TEST_DATABASE_URL` 迁移测试，覆盖 0044 已应用/未应用两种情况。

### 10.4 同步修改清单（按模块）

| 模块/文件 | 必须同步的改动 | 验收点 |
| --- | --- | --- |
| `crates/sousou-core/src/traffic.rs`（新增）+ `lib.rs` | `ActorContext`、`IdentitySource`、`EntryKind`、`TrafficPurpose`、`TrafficToken`、`TrafficRef`、`TrafficEvent`、`AttributionLevel`、`RenderMode`、`LinkIntent`；纯类型与校验，放 core | 无 Telegram 依赖；所有入口复用同一枚举 |
| `crates/sousou-core/src/models.rs` | `SearchRequest` 增加 `entry_kind` / `traffic_token` / `identity_source`；`SearchTask` 对齐 `entry_kind`/`traffic_token`；保证 `SearchResponse` 的每种广告都带 `order_id`（或 `campaign_id`）与 `doc_id`；`RankedAdSlot` 统一引用 | 事件可定位到具体 result/ad；不靠标题猜 |
| `crates/sousou-core/src/traits/` | 替换/新增 10.3 的 storage 方法；去掉 `record_ad_events` 旧接口 | 编译失败会暴露所有旧调用点，彻底清理 |
| `crates/sousou-algo/src/pipeline.rs` | 搜索写入 `search_logs`（统一入口）+ `traffic_events` 的 `impression`；所有广告（含 `top_ad`/`button_sponsor`/`ranked_ads`）走统一事件写入；不在这里拼 URL/token；`search_task_id` 幂等 | 重跑聚合不重复写曝光；自然与广告同一事件格式 |
| `crates/sousou-bot/src/handlers/` | 边界构造 `ActorContext`；`/start` 统一 token dispatcher（search/interpush/verify/referral）；dispatcher 新增 `filter_chat_member`、`filter_chat_join_request`；`send_search` 接受 `RenderFrame`；`handle_inline_query` / `handle_chosen_inline_result` 纳入同一身份/事件；`handle_my_chat_member` 写 `bot_added` | 所有消息/callback/deep-link 入口都有统一 actor；无 token 时显式 unknown |
| `crates/sousou-bot/src/callbacks.rs` | 顶部 `handle_callback` 构造 ActorContext；`s:` 改用 `search_task_id`；`cap\|` 替换为 token challenge；需要追踪的点击写 `traffic_events`；删除旧前缀解析 | 群内他人点击记录真实点击者；翻页/筛选不再靠全局 query token |
| `crates/sousou-bot/src/page_view.rs` + 新 `render_frame.rs` | `RenderFrame`、`TrafficLinkBuilder`；`PageView` 保持纯展示；`ButtonSpec::url` 限制为 builder / `untracked(reason)`；`into_telegram()` 不变 | 编排预览与真实渲染同源；预览零写库 |
| `crates/sousou-bot/src/result_views/` | 删除 `ad_click_url`；`render_search_page` 的自然结果、`ranked_ads`、`top_ad`、`button_sponsor` 全部经 `RenderFrame.links`；`render_peer_preview_card` 链接同样处理；`query_token` 从用户搜索链路移除 | 渲染代码搜不到裸 `d.url` / `target_url` 外链 |
| `crates/sousou-bot/src/menu/` / `result_views/` / `features/` / `discover_more.rs` | 所有 `ButtonSpec::url`、`start=q_...`、`me_url`、热点/发现关键词深链、邀请链接、菜单 `url`/`webapp`/`add_to_group` 全部经 builder；邀请链接只能由服务端签发（MiniApp 调 API 获取，不在 JS 拼 `a_`） | 无裸外链入口；`add_to_group` 由 `my_chat_member` 补记身份 |
| `crates/sousou-bot/src/group_modules.rs` | 欢迎语按钮经 builder；验证挑战使用 `traffic_tokens`（purpose=group_verify, single_use）替代 `cap\|chat\|user`；验证成功写 `verified`；入群/验证/解除限制的状态仍由现有 `group_settings` 控制 | 可选开关不影响默认体验；video 基线与 SafetySentinel 不动 |
| `crates/sousou-admin/src/webapp_auth.rs` / `lib.rs` / `console/` | `webapp_session` → `ActorContext`（含 `identity_source=TelegramInitData`）；`/r/ad/{id}` 改为 `/r/{token}`；`/api/search/explain` 返回 `traffic_token`/open token 并校验 task 归属；`/api/search/task-event`、`/api/search/like` 写入统一事件；用户 API 不从 body 取 `tg_user_id`；admin 预览固定 uid 88888888 + Preview | MiniApp 点击可精确归因；HTTP 跳转不再记录 `tg_user_id: None`；旧跳转/事件接口移除 |
| `crates/sousou-admin/src/feed.js` / `admin/admin.js` | `openResultLink` 改走服务端 token/`/api/traffic/open`；邀请链接不拼 `a_${id}`；搜索响应消费 `open_token`；`admin.js` 仅改预览与数据展示，预览不写事件 | MiniApp 不再依赖客户端提交目标；预览无副作用 |
| `crates/sousou-crawler/src/mtproto_pool/` / `source_adapters/` | 保持第三方搜索群监听只入 `keyword_collect`；清理“搜索群”歧义命名/注释；不接 `traffic_events`、不记录用户 ID | 采集域与搜索转化域边界清晰；无耦合 |
| 测试与文档 | `crates/sousou-server/tests/*`、`crates/sousou-storage/tests/*` 补 token 过期/单次/重定向校验、chat_member/join_request、预览零事件、群聊点击身份边界；更新 `docs/ads-contract.md`、`docs/tech-debt.md`、`docs/archive/release-notes.md`、`AGENTS.md` 指针 | 核心契约有回归；PG 迁移实测通过 |

### 10.5 端到端入口链路（统一收敛后）

| 入口 | ActorContext 来源 | trace | 链接/交互策略 | 可观测阶段 |
| --- | --- | --- | --- | --- |
| Bot 私聊搜索 | `message.from.id`（`TelegramMessage`） | `search_task_id`（首屏新建）；关键词深链为 `traffic_token` | 结果/广告用 `/r/{token}`；翻页/筛选 callback + `search_task_id` | search → impression → click/token_bound → bot_start（若转投/互推） |
| 自有搜索群（含我们 Bot） | 群消息 `message.from.id` + `chat.id`（`own_search_group`） | `search_task_id` + `source_group_id` | 与 Bot 私聊共用 `send_search`/`render_search_page`；群内点击优先 callback（真实点击者） | search → impression → 真实 actor click；目标加入需管理员观测/验证 |
| MiniApp 搜索 | `verify_init_data` → `ActorContext`（`TelegramInitData`） | `/api/search/explain` 的 `task_id` + `traffic_token` | 服务端返回 `open_token`，客户端调 `/api/traffic/open` 记录并返回目标 | search → impression → exact click（`initData`） |
| 互推/推荐位 | 用户点击第 1 层入口后 `/start <token>` 的 `message.from.id` | `traffic_token`（purpose=interpush）+ 来源/目标 campaign | `/start` 统一 dispatch → 同一 `PageView` 承接卡；CTA 再签 token；不单独计数表 | click → bot_start → impression（卡片）→ click（CTA）→ joined/verified（若可观测） |
| 克隆入口（用户克隆 BOT → 主 BOT） | 用户点击克隆入口后打开主 BOT `/start <token>` 的 `message.from.id` | `traffic_token`（purpose=clone_bot）+ 源渠道 `bot_username` | 交付层签发 `https://t.me/<main_bot>?start=<token>`；主 BOT `/start` 验目标后直达 `me_clone_bot`；不再二次包装 `/r/{token}` | click（源头按钮）→ bot_start（主 BOT）→ 克隆页展示 → 开始克隆；`target_ref=主 BOT` |
| 群/频道加入与验证 | `chat_member` / `chat_join_request` / `/start <verify_token>` 的真实用户 | `traffic_token`（purpose=group_join/group_verify）+ 邀请链接/`chat_id` | Bot 为管理员时被动观测；`createChatInviteLink` 名称/URL 匹配；验证用单次 token + `getChatMember` 复核 | join_request → joined → verified；退出记 left；无权限保持 unknown |
| 第三方搜索采集适配器 | 无 | 不进入 `traffic_events`；候选统一进入主流水线 | 不直接进搜索结果页；不参与转化漏斗，不计用户/点击 |

### 10.6 实施顺序与验收（建议四个批次）

1. **批次 A：核心与存储**
   - 新增 `sousou-core/src/traffic.rs`、`migrations/0045_traffic_unified.sql`；PG/memory 双端实现 `traffic_tokens` / `traffic_events` 与迁移测试（含 0044 已应用场景）。
   - 验收：`cargo check --workspace`、`cargo test --workspace`、`TEST_DATABASE_URL=... cargo test -p sousou-storage`；旧 `ad_events` 写入点编译报错并全部迁移。
2. **批次 B：身份与链接闭环**
   - `ActorContext` 接入 Bot 消息/回调/深链/MiniApp；`/start` 统一 dispatcher；`/r/{token}`；`RenderFrame` + `TrafficLinkBuilder`；`result_views/search.rs::render_search_page`/`result_views/`/`menu/`/`discover_more.rs`/`feed.js` 全部改走 builder；移除 `q_`/`a_`/`join_`/`cap|`/`/r/ad` 的签发与旧分支（只留迁移读取窗口或直接删除）。
   - 验收：任何渲染外链都有 token（或有明确的 `untracked` 豁免）；广告/自然结果点击按身份边界写入事件；预览零写库；现有搜索/视频基线回归通过。
3. **批次 C：群/频道观测、验证与互推**
   - dispatcher 增加 `chat_member`、`chat_join_request`；邀请链接/审批/验证 token；`group_settings` 开关；互推承接卡；自有搜索群 `entry_kind` 全链路。
   - 验收：测试账号在开启管理能力的群/频道完成 join_request/join/verify/leave 事件；无权限时仅记录未知且不伪造；第三方监听无任何 `traffic_events` 写入。
4. **批次 D：收敛清理与漏斗视图**
   - 移除 `search_task_events` / `ad_events` 旧写入与遗留接口；`keyword_traffic_snapshot`、热搜、后台任务队列改用新事件字段；后台/报表只读 `traffic_events` 聚合；更新文档与 tech-debt。
   - 验收：全仓检索不到 `ad_click_url`、`/r/ad/`、`record_ad_events`、`/api/search/task-event`、`cap|`、新签发的 `start=q_` / `start=a_` 等旧实现（`/start` 的迁移只读兜底、迁移 SQL 与测试样例除外）；转化漏斗可解释每一阶段。

### 10.7 红线与待确认

**红线**

- 第三方搜索群协议号监听只进采集域，不写转化事件、不计用户；自有搜索群与 Bot 私聊/MiniApp 共用同一搜索/渲染/事件实现。
- 不允许新增第二套 token/事件/跳转/搜索群分支；旧实现不是“长期兼容”，只允许一次性数据迁移。
- 不在 HTTP 跳转或客户端 body 中冒充用户身份；群聊/转发场景拿不到真实点击者时写 `unknown` / `token_bound`，不做昵称或模糊匹配。
- 不在后台编排预览里写事件或签发真实 token；不弱化 `SafetySentinel` / video 基线。

**已确认的默认决策（2026-12-19 用户确认并落地）**

1. 常规结果/广告外链用 `/r/{token}`（私聊 `token_bound`、群聊/转发 `unknown`）；互推/验证/入群等高价值动作走 `/start <token>` 取得真实用户身份。
2. Bot 为管理员的群/频道被动 `chat_member` / `chat_join_request` 观测已接入；邀请链接/审批/强验证按群/频道显式开关（验证已接入 `captcha_enabled` 路径，邀请链接 token helper 已就绪）。
3. `search_tasks.source_kind` 已在 0045 直接迁移为 `entry_kind`，不再保留双分类。
4. `search_logs` 本期保留为搜索意图事实（单一写入入口）；`traffic_events` 是唯一漏斗事件表；后续可将 `search_logs` 变为派生视图。
5. 后续非阻塞项：后台转化漏斗报表；群/频道邀请链接自动创建与管理 UI；`search_logs` 物化视图化；`q_`/`a_` 迁移读取窗口在下一次数据清理后删除。
