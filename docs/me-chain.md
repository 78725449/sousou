# 我的综合链路（Miniapp + Bot）

## 入口

- Bot 主菜单按钮（menu_items）：热搜 / 发现 / 群频道榜 / 我的 / 帮助 / 赚钱 / 拉群拉频道。
- Miniapp 底部导航：搜索 / 发现 / 管理 / 我的。
- Bot「我的」与 Miniapp「我的」共享同一套用户、钱包、群频道数据（storage）。

## 页面链路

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
│  ├─ 增长报表
│  │  ├─ 累计数据 / 近7天趋势 / 当前带量前三
│  │  ├─ 关闭/开启群周报
│  │  └─ 返回增长台 / 召回提醒 / 返回用户中心
│  ├─ 召回提醒
│  │  ├─ 待召回对象（群组/频道）
│  │  └─ 返回增长台 / 增长报表 / 返回用户中心
│  ├─ 群组管理 / 频道管理
│  ├─ 付费放大 / Botgram变现
│  └─ 返回用户中心
├─ 群组管理 / 频道管理
└─ 返回首页
```

## 现有数据映射

- 余额：`wallet.ad_balance_cents`（营销）、`wallet.earning_balance_cents`（联盟/群主收益）、邀请 0。
- 我的群/频道：`list_group_settings_by_owner(uid)`，按 `chat_type == channel` 分组。
- 待办/诊断/召回：按用户管理的群组与频道派生；未实现指标先显示 0。
- 营销中心平台活跃：Miniapp 读 `/api/metrics`；Bot 读 `query_analytics(30)`。
- 邀请链接：`https://t.me/<bot_username>?start=a_<uid>`。
- 充值：Miniapp `/api/payments/webapp/create` 或既有钱包面板；Bot 复用 `w|recharge|...` / `w|recharge|custom`。
- 增长周报开关：Miniapp localStorage `sousou_weekly_report`；Bot setting `weekly_report:<uid>`。

## 待接入（当前返回占位/提示）

- 自助广告投放、营销优惠码、邀请奖励/佣金/下级/提现/排行榜/红利计划。
- 自动自荐、互推、相似推荐、助力、付费放大、Botgram 变现、群运营周报的真实统计与执行。
- Okpay 付款。
- 后续可接入独立营销/增长数据表与定时任务，页面结构无需重做。
