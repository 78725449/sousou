# 阶段 2 进展 · 动作迁移切片 1（2026-12-26）

> 状态：阶段 2 进行中。已完成 earn / growth / clone、广告全部 12 个动作（含下单与创意编辑多步流程）以及 submit/report 输入流程；帮助教程、群管、查询/页面动作仍待迁移。

## 已完成

### 新动作

- `features/earn`
  - `earn.share_links.query`（Read/Data）
  - `earn.official_channel.query`（Read/Data）
  - `earn.badge.claim` / `earn.bio.claim` / `earn.follow.claim`（Write）
  - 奖励领取通过 `RewardCheckPort` 读取 Telegram 资料，不直接接触 bot token；预览只做资格/金额校验，不入账。
  - 变量声明：`邀请链接`（`share_links`）与 `官方频道链接`（`official_channel_link`）。
- `features/growth`
  - `me.report.weekly.toggle`
  - `growth.auto_self.toggle`
  - 预览不写设置；真实运行保持原有 `Refresh` 行为。
- `features/clone`
  - `bot.clone.help`（Read/Text）
- `ActionOutcome::Text` 补齐纯文本动作结果；回调侧 `Refresh` 继续重渲染首页，与旧适配器一致。

### 旧路径清理

已删除：

- `capabilities::dispatch` 的 `me.report`、`growth.auto_self`、`earn.badge/bio/follow`、`bot.clone` 分支；
- `capabilities/growth.rs` 的 `action_report` / `action_auto_self` 及已无消费者的旧 growth 设置 helper；
- `capabilities/earn.rs` 的 `action_badge/bio/follow`、`claim_reward`；
- `capabilities/clone.rs` 的 `action_clone_bot`。

旧回调仍可通过 `handlers/action_runtime.rs::resolve_action_alias` 映射到新动作，因此历史菜单消息不失效；旧菜单模块与旧注册表仍待阶段 4/5 迁移。

## 验证

```text
cargo test --offline -p sousou-bot --lib --quiet       105 passed
cargo check --offline --workspace --quiet              passed
```

新增测试覆盖：

- 分享链接与官方频道链接数据结果；
- 奖励资格校验、预览零入账、真实领取路径；
- 周报开关/自动自荐开关的真实写入与预览不写入；
- 系统 BOT / 子 BOT 的克隆帮助提示差异。

## 下一步与发现

1. **广告迁移前补齐契约**：阶段 0 catalog 目前只有 `ads.order.create`、`ads.keyword.view`、`ads.keyword.hot.query`、`ads.keyword.expiring.query`、`ads.slots.query`；但 §13.5.3 的拆分表还要求 `ads.order.view/pay/edit_creative/recharge` 等原子动作（以及关键词报价/购买/提醒）。迁移广告前必须先补齐对应 `ActionDef` 并重新生成 stage0 fixtures/矩阵，避免把分支继续塞进单个动作。
2. 剩余 `capabilities/dispatch` 分支：`ads.keyword`、`ads.center`、`help.support`、`help.cmd_group`、`search.peer`。其中后三者不在新 catalog 中，后续随菜单/旧壳迁移删除或拆分。
3. 继续阶段 2 其余领域：submit/report 输入流程、帮助教程搜索、群管 utility 动作；随后进入阶段 3 完整纵线。


## 广告切片（续）

### 契约扩展

阶段 0 catalog 已扩展为 **52 个动作**，新增：

- `ads.order.view`
- `ads.order.pay`
- `ads.order.edit_creative`
- `ads.order.recharge`
- `ads.keyword.quote`
- `ads.keyword.buy`
- `ads.keyword.reminder.set`

并扩展 `ads.order.create` 的输入字段与 Page 输出；fixtures / 迁移矩阵已重新生成，矩阵仍为 `130 页 / 385 节点 / 236 动作 / 43 命令 / unmapped=0`。

### `features/ads` 已注册动作

- `ads.slots.query`
- `ads.order.view` / `ads.order.pay` / `ads.order.recharge`
- `ads.keyword.hot.query` / `ads.keyword.expiring.query`
- `ads.keyword.view` / `ads.keyword.quote` / `ads.keyword.buy`
- `ads.keyword.reminder.set`

订单支付/关键词报价/提醒均支持 `preview` 零副作用；旧 `ads.center:order/pay/recharge` 回调通过适配层映射到新动作。`ads.center:buy/confirm/cancel/creative` 与 `ads.keyword` 旧 token 回调暂保留旧分发，下一片迁完 `ads.order.create` / `ads.order.edit_creative` 后删除。

### 验证

```text
core: 116 lib + 6 integration passed
bot lib: 108 passed
workspace check: passed
```


## 广告下单 / 创意编辑迁移（续）

已完成：

- `ads.order.create`：动作自身 input handler 逐步收集 `title → url → keyword → match_mode → target_chat/content → confirm`；确认页用动作按钮提交，草稿写入动作状态存储，兼容旧 `ad_order_draft:{uid}`。
- `ads.order.edit_creative`：动作自身 input handler 收集新标题与链接，确认后调用 `update_ad_order_creative`，不重复扣款。
- 旧回调 `ads.center:buy / creative / confirm / cancel` 全部映射到新动作；`ads.keyword:view/buy/quote/remind/unremind` 通过异步 token → keyword 桥接映射到新关键词动作。
- 已归档旧 `handlers/ad_order.rs` 到 `scripts/runtime/2026-12-26-stage2/legacy/handlers-ad_order.rs`，从 `handlers` 模块移除。
- 已删除旧 `PromptSpec`、`ActionOutcome::Prompt`、`InputKind::AdOrderDraft`、`action_keyword` / `action_center` 大动作和旧 `ads.center` dispatch 分支；仅保留旧 `ads.keyword:busy` 纯提示兜底，等待旧页面迁移后归零。
- `features/ads` 已声明并投影三个变量：`广告位`、`广告关键词`、`到期关键词`。

当前 `features/ads` 注册全部 12 个广告动作：

`slots.query`、`order.create/view/pay/recharge/edit_creative`、`keyword.hot.query/expiring.query/view/quote/buy/reminder.set`。

验证更新：

```text
core: 116 lib + 6 integration passed
bot lib: 109 passed
workspace check: passed
```


## 提交 / 举报迁移（续）

- 新增 `features/submission`：`submit.create` 使用通用 `PendingActionSession`，通过 `ChannelOpsPort` 做只读 Telegram 群资料/管理员核验，通过后写入 `admission_reviews` 并入采集队列；预览不写库。
- 新增 `features/report`：`report.create` 使用通用输入会话，解析 `目标 原因` 后写入 `content_reports`；预览不写库。
- `/submit`、`/report` 已改为直接调用对应动作；旧 `handlers/flows.rs` 已归档到 `scripts/runtime/2026-12-26-stage2/legacy/handlers-flows.rs` 并从模块移除。
- 已删除 `InputKind::SubmitTarget` / `InputKind::ReportTarget` 及 `message.rs` 对应旧输入分支；`InputKind` 目前仅剩克隆 Token 流程。
- `features::catalog` 已投影 `submit` / `report` 两个 flow 入口。
- 阶段 0 fixtures 已为 `submit.create` / `report.create` 补充输入字段并重新生成，`unmapped=0`。

验证更新：

```text
core: 116 lib + 6 integration passed
bot lib: 107 passed
workspace check: passed
```


## 全部冻结动作注册与定义对齐（续）

阶段 0 catalog 的 **52 个动作现已全部注册到唯一 `ActionRegistry`**，并补上机械门禁：

- 新增 `features/hot`：`hot.keywords.query` + 5 个时间窗 Page 动作；
- 新增 `features/discover`：分类/分类关键词查询与打开、推荐位查询、换一批；
- 新增 `features/assets`：群组/频道资产列表与资产打开；
- 新增 `features/ranking`：榜单条目查询、跳转与 7 个固定视图动作；
- 新增 `features/search`：`search.query`；
- 新增 `features/help`：`help.tutorial.search_movie`；
- `features/system` 增加 `view.refresh`。

新增测试 `every_frozen_catalog_action_definition_is_registered_without_drift`：逐项比较 registry 里的 `ActionDef` 与 stage0 fixture（id、标题、描述、输入字段/来源、输出契约、effect），当前 52/52 完全一致。

### 剩余工作

- 变量声明与页面正文投影尚未全部迁入 features（当前 catalog 变量只投影了 wallet / earn / ads）；
- 旧 `capabilities`、`menu_data`、`menu/modules`、`button_registry` 仍在旧菜单渲染路径中；
- `ads.keyword:busy` 小兜底与 `help.support/cmd_group`、`search.peer` 等旧入口待页面迁移后删除；
- 阶段 3 纵线、阶段 4 前端与阶段 5 持久化/旧壳清零尚未开始。


## 变量投影补齐（续）

阶段 0 fixture 的 **13 个变量**已全部在 `features/*` 声明并由 `features::catalog` 投影：

- `热搜词列表`
- `分类`
- `分类关键词`
- `充值金额`
- `广告位`
- `广告关键词`
- `到期关键词`
- `邀请链接`
- `官方频道链接`
- `群组资产列表`
- `频道资产列表`
- `推荐位`
- `榜单条目`

新增测试 `every_frozen_catalog_variable_is_projected_without_drift`，逐字段比较运行时投影与 fixture，当前 13/13 完全一致；并修正了首次门禁暴露的描述字段漂移。

当前机械门禁同时锁定：

- 52/52 个 `ActionDef` 注册且逐字段一致；
- 13/13 个 `VariableDef` 投影且逐字段一致；
- 运行时 `OrchestrationCatalog::validate()` 通过。
