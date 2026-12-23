# Bot「我的」综合链路 + Miniapp「增长」页

## 入口与定位

- Bot 主菜单：热搜 / 发现 / 群频道榜 / 我的 / 帮助 / 赚钱 / 拉群拉频道。
- Bot「我的」承载完整七屏综合链路（营销中心 / 充值 / 邀请好友 / 增长台 / 增长报表 / 召回提醒）。
- Miniapp 底部导航：搜索 / 发现 / 增长 / 我的。
- Miniapp「我的」保持原有资料/资产/工具页面（不放 Bot 的七屏链路）；「经营工具」容器（营销中心 / Botgram）放在个人工具上方。
- Miniapp 原「管理」页更名为「增长」，顶部新增经营概览容器；旧群频道类型/事项筛选容器已移除，添加到群组/添加到频道按钮置顶。

## Bot 页面链路

```
我的（用户中心）
├─ 营销中心
│  ├─ 广告类型：关键词排名 / 品牌认证 / 搜索顶部轮播 / 搜索底部按钮 / 群置顶轮播 / 频道广告
│  ├─ 充值 → 请选择存款方式 → USDT (TRC20) / Okpay 付款
│  └─ 历史账单 / 营销优惠码
├─ 充值（同上）
├─ 邀请好友
│  ├─ 电报分享 / X 分享（邀请链接 ?start=a_<uid>）
│  ├─ 佣金账单 / 下级列表 / 申请提现 / 今日邀请排行榜
│  └─ 红利计划 1 / 红利计划 2
├─ 增长台
│  ├─ 经营总览 / 经营诊断 / 下一步 / 优先推进对象
│  ├─ 增长报表（累计数据 / 近7天趋势 / 当前带量前三 / 群周报开关）
│  ├─ 召回提醒（待召回对象列表）
│  ├─ 群组管理 / 频道管理
│  └─ 付费放大 / Botgram变现
├─ 群组管理 / 频道管理
└─ 返回首页

帮助（menu|help）
├─ 搜索教程（/s、/so、@bot 关键词、链接查收录）
├─ 收录教程（公开链接 → 管理员 → 群/频道管理 → 提交收录）
├─ 群主管理（群组/频道能力 + /group_settings /stats /submit /report）
├─ 增长曝光（增长台入口 + 付费放大）
├─ 营销中心 / 赚钱
├─ 常用命令（/start /help /wallet /submit /report /recharge /withdraw /newad /group_settings /cancel）
└─ 联系客服（提示 @sousou_vip_bot）/ 官方公告

赚钱（menu|earn）
├─ 奖励总览（邀请好友 / 简介挂链 / 昵称含搜搜 / 关注官方频道）
├─ 一键分享赚 USDT ↗
├─ 邀请好友（同「我的 → 邀请好友」）
├─ 个人简介奖励 / 昵称奖励（轻触复制 + 领取）
└─ 添加到群组 ↗
```

## Miniapp 增长页

- 顶部合并容器（不显示标题）：上方为「添加到群组 / 添加到频道」两个按钮，下方为已管理群组/频道选择器（内部滚动，选中高亮）。
- 下方胶囊页签：`经营概览` / `增长事项 N`（N 随选中对象动态计算）/ `增长报表`。
- 选中群组/频道后：
  - 经营概览展示该对象的成员数、收录状态、管理员、曝光、自动自荐、互推、安全、自动化、公开增长等已生效/进行中状态。
  - 增长事项展示该对象未完成/待配置项（待申请收录、内容索引不可用、未开启反垃圾/入群保护/欢迎消息/快捷菜单/公开收录/互推等）。
- 无对象时显示空态；默认选中第一个对象，切换对象保留当前页签。
- 页面下方保留发现分类组件；群频道榜已从增长页移除，只在首页榜单展示。
- 经营工具（营销中心 / Botgram）位于 Miniapp「我的」页个人工具上方。
- 选中群组后，经营概览下方展示群设置选项网格（安全治理/入群管理/欢迎消息/快捷菜单/关键词回复/定时消息/积分签到/抽奖/搜索与收益/收录与推广/群统计/设置权限/群资料/返回群组列表），开启为绿色、关闭为深色。
- 未配置安全策略时增长事项包含「安全配置」待办；经营概览下方提供快捷策略：稳健守群 / 严格反广告 / 拉新活跃，调用 `POST /api/groups/security-policy` 应用并持久化 `group_security:<chat_id>` 设置。
- `增长报表` 页签：资产统计（群组/频道/收录/自荐/互推）、经营诊断（待提交收录、可开启自荐、互推、助力、待召回）、近 7 天趋势、当前带量前三、召回提醒列表（点「去处理」切换对象并跳到增长事项）。
- 选中频道时在页签下方追加「频道运营」折叠容器（曝光与转化 / 内容运营 / 增长推广 / 广告变现 / 基础与权限），与群组配置同构、读写状态独立。

## 数据映射

- 余额：`wallet.ad_balance_cents`（营销）、`wallet.earning_balance_cents`（收益总额：含群主搜索分成 + 邀请/搜索返佣 + 推广任务奖励）。「奖励余额」= 账本中 `promo_reward + invite_reward + search_reward` 合计（`earning_totals_by_kind` 衍生，不设独立钱包桶）；「今日预估收益」按当天 `search_tasks` 与当前收益规则实时估算，次日结算。
- 我的群/频道：`list_group_settings_by_owner(uid)`，按 `chat_type == channel` 分组；`/api/groups/mine` 额外返回成员/在线/曝光、收录状态、welcome/captcha/shield/timed_ads/menu/public_index 等状态字段，供经营概览与增长事项使用。
- 营销中心平台活跃：Bot 读 `query_analytics(30)`；Miniapp 营销工具提示前往 Bot。
- 邀请链接：`https://t.me/<bot_username>?start=a_<uid>`。私聊 `/start a_<uid>` 由服务端 first-touch 写入 `referrals`（禁止自邀、不覆盖已有归属、已有搜索历史的老用户不归因）；一级/二级奖励与好友搜索返佣由统一收益引擎按北京时间日结，规则见 `docs/earning-contract.md`。
- 充值：Bot 复用 `w|recharge|...` / `w|recharge|custom`。
- 增长周报开关：Bot setting `weekly_report:<uid>`。
- 增长开关与累计：Bot setting `group_growth:<chat_id>`（`self_recommend` / `mutual_push` / `self_recommend_interval_days`（默认 1）/ `self_sent` / `self_score` / `mutual_sent` / `mutual_click` / `similar_out` / `similar_in` / `assist` / `share_search`），Bot 增长台/报表/召回与 `/api/groups/mine` 共用该数据。
- 增长开关写入：Miniapp `POST /api/groups/growth-toggle {chat_id,key,value}`（仅群主），Bot「为…开启自荐」按钮同样写 `group_growth:<chat_id>`。
- 推广任务奖励（昵称 / 简介 / 关注官方频道）：领取时用 Bot API `getChat`（昵称含品牌名或简介含邀请链接/品牌名）或 `getChatMember`（关注官方频道）校验，按北京时间每日一次；首次与后续随机金额由 `EarningRules` 配置（默认 0.50 / 0.01–0.05，关注频道 0.30 / 0.01–0.03）。统一经 `credit_earning` 写入 `promo_reward`（幂等键 `promo:<uid>:<kind>:<day>`，`source_ref=<kind>`），不再走 `adjust_wallet`；`earn_follow` 页面展示真实奖励余额与当前规则金额。

## 待接入占位

- 自助广告投放（6 类广告位与频道/群组变现分账）、营销优惠码、邀请佣金账单/下级列表/排行榜/红利计划、小程序提现页与自动出款。
- 已落地（2026-12-19）：统一收益引擎（`docs/earning-contract.md`）、邀请归因、邀请一级/二级奖励、好友搜索一级/二级返佣、关注官方频道奖励、群搜索分成日结（从 `search_tasks` 聚合）、昵称/简介奖励迁入统一账本。
- 自动自荐/互推的“真实执行”（定时发送、换量任务）；相似推荐、助力、搜索分享的日级趋势仍待采集管线回填（当前累计值可写 `group_growth:<chat_id>`，近 7 天趋势维持占位）。
- 付费放大、Botgram 变现、群运营周报的真实统计与执行。
- Okpay 付款。
- 后续可接入独立营销/增长数据表与定时任务，页面结构无需重做。
